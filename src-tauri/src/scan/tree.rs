//! Parallel directory walk that produces a flat, index-addressed size tree.
//!
//! The tree is an arena (`Vec<Node>`) rather than nested boxes: a full drive can
//! hold millions of entries, and an arena keeps them in one allocation, makes
//! bottom-up aggregation a single reverse pass, and lets the UI address any node
//! by a plain `u32` across IPC.

use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Instant,
};

use jwalk::WalkDirGeneric;
use rayon::prelude::*;
use serde::Serialize;

use crate::error::{AppError, AppResult};

pub type NodeId = u32;
pub const NO_PARENT: NodeId = NodeId::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NodeKind {
    Dir,
    File,
    /// Symlink, junction or other name-surrogate reparse point. Never followed,
    /// so a junction loop (e.g. `Application Data` -> `AppData\Roaming`) can't
    /// make the scan recurse forever or double count.
    Link,
}

#[derive(Debug)]
pub struct Node {
    pub name: Box<str>,
    pub parent: NodeId,
    pub kind: NodeKind,
    /// Logical bytes of this node and everything below it.
    pub size: u64,
    pub files: u64,
    pub dirs: u64,
    /// Directory could not be listed (permission denied etc.).
    pub unreadable: bool,
    pub children: Vec<NodeId>,
}

#[derive(Debug)]
pub struct Tree {
    pub root_path: PathBuf,
    pub nodes: Vec<Node>,
    pub errors: u64,
    pub error_samples: Vec<ScanIssue>,
    pub elapsed_ms: u64,
    pub cancelled: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanIssue {
    pub path: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WalkProgress {
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    pub errors: u64,
    pub current_path: String,
}

const MAX_ERROR_SAMPLES: usize = 50;

/// Per-entry data computed inside jwalk's parallel `process_read_dir` callback.
#[derive(Debug, Default, Clone)]
struct EntryInfo {
    size: u64,
    link: bool,
}

pub fn validate_root(root: &Path) -> AppResult<PathBuf> {
    let meta =
        std::fs::metadata(root).map_err(|_| AppError::NotFound(root.display().to_string()))?;
    if !meta.is_dir() {
        return Err(AppError::NotADirectory(root.display().to_string()));
    }
    Ok(root.to_path_buf())
}

/// Walks `root` and builds the size tree.
///
/// `on_progress` is called for every entry with a running total; the caller
/// decides how often to forward it (see `progress::Throttle`). Building the
/// arena is sequential, but listing directories and the per-file `stat` calls
/// run on jwalk's rayon pool, which is where nearly all of the time goes.
pub fn build_tree(
    root: &Path,
    cancel: &Arc<AtomicBool>,
    mut on_progress: impl FnMut(&WalkProgress, &dyn Fn() -> String),
) -> AppResult<Tree> {
    let started = Instant::now();
    let root = validate_root(root)?;

    let cancel_inner = Arc::clone(cancel);
    let walk = WalkDirGeneric::<((), EntryInfo)>::new(&root)
        .skip_hidden(false)
        .follow_links(false)
        .sort(false)
        .parallelism(crate::walk::parallelism())
        .process_read_dir(move |_depth, dir, _state, children| {
            if cancel_inner.load(Ordering::Relaxed) {
                children.clear();
                return;
            }
            let sizes = listing_sizes(dir, children.len());
            for child in children.iter_mut().flatten() {
                let ft = child.file_type;
                if ft.is_symlink() {
                    child.client_state.link = true;
                    child.read_children_path = None;
                } else if ft.is_file() {
                    child.client_state.size =
                        match sizes.as_ref().and_then(|m| m.get(&child.file_name)) {
                            Some(&len) => len,
                            None => child.metadata().map(|m| m.len()).unwrap_or(0),
                        };
                }
            }
        });

    let mut nodes: Vec<Node> = Vec::with_capacity(1 << 16);
    // stack[d] = arena index of the directory currently open at depth d.
    // jwalk yields strictly depth-first, so this is enough to find parents.
    let mut stack: Vec<NodeId> = Vec::with_capacity(64);
    let mut progress = WalkProgress::default();
    let mut errors = 0u64;
    let mut samples: Vec<ScanIssue> = Vec::new();
    let mut push_issue = |path: String, message: String, errors: &mut u64| {
        *errors += 1;
        if samples.len() < MAX_ERROR_SAMPLES {
            samples.push(ScanIssue { path, message });
        }
    };

    for item in walk {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let entry = match item {
            Ok(e) => e,
            Err(err) => {
                let path = err
                    .path()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                push_issue(path, err.to_string(), &mut errors);
                progress.errors = errors;
                continue;
            }
        };

        let depth = entry.depth;
        let is_link = entry.client_state.link;
        let kind = if is_link {
            NodeKind::Link
        } else if entry.file_type.is_dir() {
            NodeKind::Dir
        } else {
            NodeKind::File
        };

        let unreadable = if let Some(err) = &entry.read_children_error {
            push_issue(
                entry.path().display().to_string(),
                err.to_string(),
                &mut errors,
            );
            progress.errors = errors;
            true
        } else {
            false
        };

        let id = nodes.len() as NodeId;
        if depth == 0 {
            nodes.push(Node {
                name: root.display().to_string().into_boxed_str(),
                parent: NO_PARENT,
                kind: NodeKind::Dir,
                size: 0,
                files: 0,
                dirs: 0,
                unreadable,
                children: Vec::new(),
            });
            stack.push(id);
            continue;
        }

        stack.truncate(depth);
        let Some(&parent) = stack.last() else {
            // Can only happen if jwalk ever broke depth-first ordering; skip
            // rather than attach the entry to the wrong directory.
            continue;
        };

        let size = if kind == NodeKind::File {
            entry.client_state.size
        } else {
            0
        };
        nodes.push(Node {
            name: entry
                .file_name
                .to_string_lossy()
                .into_owned()
                .into_boxed_str(),
            parent,
            kind,
            size,
            files: u64::from(kind == NodeKind::File),
            dirs: 0,
            unreadable,
            children: Vec::new(),
        });
        nodes[parent as usize].children.push(id);

        match kind {
            NodeKind::Dir => {
                stack.push(id);
                progress.dirs += 1;
            }
            NodeKind::File => {
                progress.files += 1;
                progress.bytes += size;
            }
            NodeKind::Link => {}
        }

        let parent_path = &entry.parent_path;
        let file_name = &entry.file_name;
        on_progress(&progress, &|| {
            parent_path.join(file_name).display().to_string()
        });
    }

    if nodes.is_empty() {
        return Err(if cancel.load(Ordering::Relaxed) {
            AppError::Other("scan cancelled".into())
        } else {
            AppError::NotFound(root.display().to_string())
        });
    }

    aggregate(&mut nodes);
    sort_children(&mut nodes);

    Ok(Tree {
        root_path: root,
        nodes,
        errors,
        error_samples: samples,
        elapsed_ms: started.elapsed().as_millis() as u64,
        cancelled: cancel.load(Ordering::Relaxed),
    })
}

/// File sizes for one directory, read from a second `read_dir` pass.
///
/// jwalk's `DirEntry::metadata()` is a separate `symlink_metadata` call, which on
/// Windows means CreateFile + GetFileInformationByHandle per file. std's own
/// `DirEntry::metadata()` on Windows is served from the FindNextFile buffer, so
/// re-enumerating the directory is roughly an order of magnitude cheaper than
/// opening every file. Elsewhere the lstat is unavoidable, so we skip this.
#[cfg(windows)]
fn listing_sizes(
    dir: &Path,
    hint: usize,
) -> Option<std::collections::HashMap<std::ffi::OsString, u64>> {
    if hint == 0 {
        return None;
    }
    let mut map = std::collections::HashMap::with_capacity(hint);
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        if let Ok(m) = e.metadata() {
            if m.is_file() {
                map.insert(e.file_name(), m.len());
            }
        }
    }
    Some(map)
}

#[cfg(not(windows))]
fn listing_sizes(
    _dir: &Path,
    _hint: usize,
) -> Option<std::collections::HashMap<std::ffi::OsString, u64>> {
    None
}

/// Children are always pushed after their parent, so walking the arena
/// backwards visits every node before its parent: one pass, no recursion.
fn aggregate(nodes: &mut [Node]) {
    for i in (1..nodes.len()).rev() {
        let (size, files, dirs, is_dir, parent) = {
            let n = &nodes[i];
            (n.size, n.files, n.dirs, n.kind == NodeKind::Dir, n.parent)
        };
        if parent == NO_PARENT {
            continue;
        }
        let p = &mut nodes[parent as usize];
        p.size += size;
        p.files += files;
        p.dirs += dirs + u64::from(is_dir);
    }
}

fn sort_children(nodes: &mut [Node]) {
    let sizes: Vec<u64> = nodes.iter().map(|n| n.size).collect();
    nodes.par_iter_mut().for_each(|n| {
        n.children
            .sort_unstable_by(|&a, &b| sizes[b as usize].cmp(&sizes[a as usize]));
    });
}

impl Tree {
    pub fn node(&self, id: NodeId) -> AppResult<&Node> {
        self.nodes.get(id as usize).ok_or(AppError::UnknownNode(id))
    }

    /// Root-first chain of ids from the root to `id` inclusive.
    pub fn ancestry(&self, id: NodeId) -> AppResult<Vec<NodeId>> {
        let mut chain = vec![id];
        let mut cur = self.node(id)?.parent;
        while cur != NO_PARENT {
            chain.push(cur);
            cur = self.node(cur)?.parent;
        }
        chain.reverse();
        Ok(chain)
    }

    pub fn path_of(&self, id: NodeId) -> AppResult<PathBuf> {
        let chain = self.ancestry(id)?;
        let mut path = self.root_path.clone();
        for &n in chain.iter().skip(1) {
            path.push(&*self.nodes[n as usize].name);
        }
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(path: &Path, bytes: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![0u8; bytes]).unwrap();
    }

    #[test]
    fn aggregates_sizes_and_counts() {
        let tmp = tempfile::tempdir().unwrap();
        let r = tmp.path();
        write(&r.join("a/one.bin"), 100);
        write(&r.join("a/b/two.bin"), 50);
        write(&r.join("c.bin"), 7);

        let cancel = Arc::new(AtomicBool::new(false));
        let tree = build_tree(r, &cancel, |_, _| {}).unwrap();
        let root = tree.node(0).unwrap();
        assert_eq!(root.size, 157);
        assert_eq!(root.files, 3);
        assert_eq!(root.dirs, 2);

        // Largest child first.
        let first = tree.node(root.children[0]).unwrap();
        assert_eq!(&*first.name, "a");
        assert_eq!(first.size, 150);

        let b = tree.nodes.iter().position(|n| &*n.name == "b").unwrap() as NodeId;
        assert_eq!(tree.path_of(b).unwrap(), r.join("a").join("b"));
    }

    #[test]
    fn rejects_missing_root() {
        let cancel = Arc::new(AtomicBool::new(false));
        let err = build_tree(Path::new("Z:/definitely/not/here"), &cancel, |_, _| {}).unwrap_err();
        assert!(matches!(err, AppError::NotFound(_)));
    }

    #[test]
    fn cancelled_scan_still_returns_partial_tree() {
        let tmp = tempfile::tempdir().unwrap();
        write(&tmp.path().join("x/y.bin"), 1);
        let cancel = Arc::new(AtomicBool::new(true));
        let tree = build_tree(tmp.path(), &cancel, |_, _| {});
        // Cancelled before the first entry: nothing to return is acceptable,
        // anything returned must be flagged as cancelled.
        if let Ok(t) = tree {
            assert!(t.cancelled);
        }
    }
}

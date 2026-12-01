//! Executes (or simulates) deletion of discovered targets.

use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Mutex,
    },
};

use rayon::prelude::*;
use serde::Serialize;

use super::{
    discover::FileTarget,
    safety::{self, Guard},
};
use crate::error::FailureKind;

const MAX_FAILURES: usize = 300;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    pub path: String,
    pub kind: FailureKind,
    pub message: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FailureCounts {
    pub in_use: u64,
    pub permission_denied: u64,
    pub not_found: u64,
    pub protected: u64,
    pub other: u64,
}

impl FailureCounts {
    fn bump(&mut self, kind: FailureKind) {
        match kind {
            FailureKind::InUse => self.in_use += 1,
            FailureKind::PermissionDenied => self.permission_denied += 1,
            FailureKind::NotFound => self.not_found += 1,
            FailureKind::Protected => self.protected += 1,
            FailureKind::Other => self.other += 1,
        }
    }

    pub fn total(&self) -> u64 {
        self.in_use + self.permission_denied + self.not_found + self.protected + self.other
    }
}

/// Thread-safe accumulator shared by all rayon workers of one clean run.
#[derive(Default)]
pub struct Sink {
    pub files: AtomicU64,
    pub bytes: AtomicU64,
    pub processed: AtomicU64,
    pub dirs_removed: AtomicU64,
    failures: Mutex<(Vec<Failure>, FailureCounts)>,
}

impl Sink {
    pub fn fail(&self, path: &Path, kind: FailureKind, message: impl Into<String>) {
        let mut g = self.failures.lock().expect("failure lock");
        g.1.bump(kind);
        if g.0.len() < MAX_FAILURES {
            g.0.push(Failure {
                path: path.display().to_string(),
                kind,
                message: message.into(),
            });
        }
    }

    pub fn take_failures(&self) -> (Vec<Failure>, FailureCounts) {
        std::mem::take(&mut *self.failures.lock().expect("failure lock"))
    }

    pub fn failure_total(&self) -> u64 {
        self.failures.lock().expect("failure lock").1.total()
    }
}

/// Per-target result, used to build the per-rule breakdown.
#[derive(Debug, Default, Clone, Copy)]
pub struct Outcome {
    pub files: u64,
    pub bytes: u64,
    pub failed: u64,
}

fn remove_file_robust(p: &Path) -> io::Result<()> {
    match fs::remove_file(p) {
        // DeleteFileW refuses read-only files with ERROR_ACCESS_DENIED, which is
        // common for files extracted from archives or copied off optical media.
        // Clearing the attribute is part of "delete", not a permission bypass.
        #[cfg(windows)]
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            let meta = fs::symlink_metadata(p)?;
            let mut perm = meta.permissions();
            if !perm.readonly() {
                return Err(e);
            }
            #[allow(clippy::permissions_set_readonly_false)]
            perm.set_readonly(false);
            fs::set_permissions(p, perm)?;
            fs::remove_file(p)
        }
        r => r,
    }
}

/// Deletes (or with `dry_run`, only re-validates) every file of a target.
pub fn run_target(
    target: &FileTarget,
    guard: &Guard,
    dry_run: bool,
    cancel: &AtomicBool,
    sink: &Sink,
    tick: &(dyn Fn() + Sync),
) -> Outcome {
    if let Err(why) = guard.check_root(&target.root, target.remove_root) {
        for (p, _) in &target.files {
            sink.fail(p, FailureKind::Protected, why.clone());
        }
        return Outcome {
            failed: target.files.len() as u64,
            ..Default::default()
        };
    }

    // Check each distinct parent directory once for reparse points, instead of
    // re-walking the ancestry for every one of possibly 100k files.
    let parents: HashSet<PathBuf> = target
        .files
        .iter()
        .filter_map(|(p, _)| p.parent().map(Path::to_path_buf))
        .collect();
    let tainted: HashSet<PathBuf> = parents
        .par_iter()
        .filter(|d| safety::has_reparse_ancestor(&target.root, d))
        .cloned()
        .collect();

    let files = AtomicU64::new(0);
    let bytes = AtomicU64::new(0);
    let failed = AtomicU64::new(0);

    target.files.par_iter().for_each(|(path, size)| {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        sink.processed.fetch_add(1, Ordering::Relaxed);
        tick();

        let reject = |kind: FailureKind, msg: String| {
            failed.fetch_add(1, Ordering::Relaxed);
            sink.fail(path, kind, msg);
        };

        if let Err(why) = guard.check_file(&target.root, path) {
            return reject(FailureKind::Protected, why);
        }
        if path.parent().is_some_and(|p| tainted.contains(p)) {
            return reject(
                FailureKind::Protected,
                "a parent folder is a link or junction".into(),
            );
        }
        match fs::symlink_metadata(path) {
            Ok(m) if m.is_dir() => {
                return reject(FailureKind::Protected, "path is now a directory".into());
            }
            Ok(_) => {}
            // Already gone (an app cleaned up after itself): nothing to free and
            // not worth alarming the user about in a dry run.
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if !dry_run {
                    sink.fail(path, FailureKind::NotFound, "already removed");
                }
                return;
            }
            Err(e) => return reject(FailureKind::from_io(&e), e.to_string()),
        }

        if !dry_run {
            if let Err(e) = remove_file_robust(path) {
                return reject(FailureKind::from_io(&e), e.to_string());
            }
        }
        files.fetch_add(1, Ordering::Relaxed);
        bytes.fetch_add(*size, Ordering::Relaxed);
        sink.files.fetch_add(1, Ordering::Relaxed);
        sink.bytes.fetch_add(*size, Ordering::Relaxed);
    });

    if !dry_run && !cancel.load(Ordering::Relaxed) {
        let removed = if target.remove_root {
            let mut n = prune_all_empty(&target.root);
            if fs::remove_dir(&target.root).is_ok() {
                n += 1;
            }
            n
        } else {
            prune_emptied(&target.root, &parents)
        };
        sink.dirs_removed.fetch_add(removed, Ordering::Relaxed);
    }

    Outcome {
        files: files.into_inner(),
        bytes: bytes.into_inner(),
        failed: failed.into_inner(),
    }
}

/// Removes directories that held deleted files and are now empty, climbing
/// toward (but never removing) `root`. Folders we never put files in are left
/// alone even if empty: an app may expect `%TEMP%\Foo` to exist.
fn prune_emptied(root: &Path, dirs: &HashSet<PathBuf>) -> u64 {
    let mut ordered: Vec<&PathBuf> = dirs.iter().collect();
    ordered.sort_unstable_by_key(|d| std::cmp::Reverse(d.components().count()));
    let root_n = safety::norm(root);
    let mut removed = 0;
    for dir in ordered {
        let mut cur: &Path = dir;
        while safety::is_strictly_within(&safety::norm(cur), &root_n) {
            // remove_dir only succeeds on empty dirs, and fails without following
            // junctions, so this can never take out anything with content.
            if fs::remove_dir(cur).is_err() {
                break;
            }
            removed += 1;
            match cur.parent() {
                Some(p) => cur = p,
                None => break,
            }
        }
    }
    removed
}

/// Post-order removal of every empty directory under `dir` (artifact folders,
/// which are going away entirely). `file_type()` comes from the directory
/// listing and reports junctions as symlinks, so links are never descended.
fn prune_all_empty(dir: &Path) -> u64 {
    let mut removed = 0;
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                let p = e.path();
                removed += prune_all_empty(&p);
                if fs::remove_dir(&p).is_ok() {
                    removed += 1;
                }
            }
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(root: &Path, remove_root: bool) -> FileTarget {
        let mut files = Vec::new();
        for e in std::fs::read_dir(root).unwrap().flatten() {
            if e.path().is_dir() {
                for f in std::fs::read_dir(e.path()).unwrap().flatten() {
                    files.push((f.path(), f.metadata().unwrap().len()));
                }
            } else {
                files.push((e.path(), e.metadata().unwrap().len()));
            }
        }
        FileTarget {
            root: root.to_path_buf(),
            remove_root,
            files,
        }
    }

    fn setup() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("cache");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::create_dir_all(root.join("keep-empty")).unwrap();
        std::fs::write(root.join("a.tmp"), vec![0; 10]).unwrap();
        std::fs::write(root.join("sub/b.tmp"), vec![0; 5]).unwrap();
        tmp
    }

    #[test]
    fn dry_run_touches_nothing() {
        let tmp = setup();
        let root = tmp.path().join("cache");
        let sink = Sink::default();
        let out = run_target(
            &target(&root, false),
            &Guard::from_env(),
            true,
            &AtomicBool::new(false),
            &sink,
            &|| {},
        );
        assert_eq!(out.files, 2);
        assert_eq!(out.bytes, 15);
        assert!(root.join("a.tmp").exists());
    }

    #[test]
    fn deletes_files_and_emptied_dirs_only() {
        let tmp = setup();
        let root = tmp.path().join("cache");
        let sink = Sink::default();
        let out = run_target(
            &target(&root, false),
            &Guard::from_env(),
            false,
            &AtomicBool::new(false),
            &sink,
            &|| {},
        );
        assert_eq!(out.files, 2);
        assert_eq!(out.failed, 0);
        assert!(root.exists(), "root of a contents target is kept");
        assert!(!root.join("sub").exists(), "emptied dir pruned");
        assert!(root.join("keep-empty").exists(), "untouched empty dir kept");
    }

    #[test]
    fn artifact_root_is_removed() {
        let tmp = setup();
        let root = tmp.path().join("cache");
        let sink = Sink::default();
        run_target(
            &target(&root, true),
            &Guard::from_env(),
            false,
            &AtomicBool::new(false),
            &sink,
            &|| {},
        );
        assert!(!root.exists());
    }

    #[test]
    fn files_outside_root_are_rejected() {
        let tmp = setup();
        let root = tmp.path().join("cache");
        let outside = tmp.path().join("precious.txt");
        std::fs::write(&outside, "x").unwrap();
        let t = FileTarget {
            root: root.clone(),
            remove_root: false,
            files: vec![(outside.clone(), 1)],
        };
        let sink = Sink::default();
        let out = run_target(
            &t,
            &Guard::from_env(),
            false,
            &AtomicBool::new(false),
            &sink,
            &|| {},
        );
        assert_eq!(out.failed, 1);
        assert!(outside.exists());
        assert_eq!(sink.take_failures().1.protected, 1);
    }
}

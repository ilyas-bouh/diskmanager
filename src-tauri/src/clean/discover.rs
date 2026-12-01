//! Turns rules into concrete deletion targets without touching anything.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, SystemTime},
};

use jwalk::WalkDirGeneric;
use serde::Serialize;

use super::{
    rules::{Rule, Source, ARTIFACT_DIRS},
    safety::{self, Guard},
};
use crate::scan::tree::ScanIssue;

/// One directory whose matching files will be deleted.
#[derive(Debug, Clone)]
pub struct FileTarget {
    pub root: PathBuf,
    /// Also remove `root` once empty (artifact folders), as opposed to only
    /// emptying it (temp/cache folders that apps expect to exist).
    pub remove_root: bool,
    pub files: Vec<(PathBuf, u64)>,
}

#[derive(Debug, Clone)]
pub enum Target {
    Files(FileTarget),
    RecycleBin { bytes: u64, items: u64 },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sample {
    pub path: String,
    pub size: u64,
}

#[derive(Debug, Default, Clone)]
pub struct Findings {
    pub targets: Vec<Target>,
    pub bytes: u64,
    pub files: u64,
    /// Files skipped because they were too new or did not match.
    pub skipped_recent: u64,
    pub issues: Vec<ScanIssue>,
    pub issue_count: u64,
    pub samples: Vec<Sample>,
    /// At least one configured location exists on this machine.
    pub present: bool,
}

const MAX_ISSUES: usize = 12;
const MAX_SAMPLES: usize = 8;

impl Findings {
    fn issue(&mut self, path: &Path, message: impl Into<String>) {
        self.issue_count += 1;
        if self.issues.len() < MAX_ISSUES {
            self.issues.push(ScanIssue {
                path: path.display().to_string(),
                message: message.into(),
            });
        }
    }
}

/// Expands `%VAR%` and a leading `~`. Returns None if a variable is unset, so a
/// missing `%TEMP%` can never collapse into a relative path or a drive root.
pub fn expand_vars(pattern: &str) -> Option<PathBuf> {
    let mut out = String::with_capacity(pattern.len() + 32);
    let mut rest = pattern;
    if let Some(r) = rest.strip_prefix('~') {
        let home = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .ok()?;
        if home.is_empty() {
            return None;
        }
        out.push_str(&home);
        rest = r;
    }
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let end = after.find('%')?;
        out.push_str(&lookup_var(&after[..end])?);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    let p = PathBuf::from(out);
    p.is_absolute().then_some(p)
}

/// Environment lookup with fallbacks for variables that are commonly unset but
/// have a well-defined default location.
fn lookup_var(name: &str) -> Option<String> {
    let home = || {
        std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .ok()
    };
    std::env::var(name)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| match name {
            "CARGO_HOME" => home().map(|h| format!("{h}{}.cargo", std::path::MAIN_SEPARATOR)),
            "TEMP" | "TMPDIR" => Some(std::env::temp_dir().display().to_string()),
            "WINDIR" => std::env::var("SystemRoot").ok(),
            _ => None,
        })
}

/// Minimal glob supporting `*` and `?`, case-insensitive (file names on
/// Windows and macOS are). Enough for `thumbcache_*.db`; no need for a crate.
pub fn glob_match(pattern: &str, name: &str) -> bool {
    fn rec(p: &[u8], n: &[u8]) -> bool {
        match (p.first(), n.first()) {
            (None, None) => true,
            (Some(b'*'), _) => rec(&p[1..], n) || (!n.is_empty() && rec(p, &n[1..])),
            (Some(b'?'), Some(_)) => rec(&p[1..], &n[1..]),
            (Some(a), Some(b)) if a.eq_ignore_ascii_case(b) => rec(&p[1..], &n[1..]),
            _ => false,
        }
    }
    rec(pattern.as_bytes(), name.as_bytes())
}

/// Expands `*` path segments against the filesystem; returns existing dirs.
pub fn expand_pattern(pattern: &str) -> Vec<PathBuf> {
    let Some(path) = expand_vars(pattern) else {
        return Vec::new();
    };
    let mut current: Vec<PathBuf> = vec![PathBuf::new()];
    for comp in path.components() {
        let seg = comp.as_os_str().to_string_lossy();
        if seg.contains('*') || seg.contains('?') {
            let mut next = Vec::new();
            for base in &current {
                let Ok(rd) = std::fs::read_dir(base) else {
                    continue;
                };
                for e in rd.flatten() {
                    let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
                    if is_dir && glob_match(&seg, &e.file_name().to_string_lossy()) {
                        next.push(e.path());
                    }
                }
            }
            current = next;
        } else {
            for base in &mut current {
                base.push(comp);
            }
        }
    }
    current.retain(|p| p.is_dir() && !safety::is_reparse(p));
    current
}

/// Walks one root and records the files a rule would delete.
fn collect_files(
    root: &Path,
    globs: &[&str],
    min_age: Duration,
    recursive: bool,
    cancel: &AtomicBool,
    findings: &mut Findings,
) -> FileTarget {
    let now = SystemTime::now();
    let mut target = FileTarget {
        root: root.to_path_buf(),
        remove_root: false,
        files: Vec::new(),
    };
    let mut by_child: HashMap<PathBuf, u64> = HashMap::new();

    let walk = WalkDirGeneric::<((), Option<(u64, Option<SystemTime>)>)>::new(root)
        .parallelism(crate::walk::parallelism())
        .skip_hidden(false)
        .follow_links(false)
        .max_depth(if recursive { usize::MAX } else { 1 })
        .process_read_dir(|_, _, _, children| {
            for c in children.iter_mut().flatten() {
                if c.file_type.is_symlink() {
                    // Never descend into links; the link file itself is left alone.
                    c.read_children_path = None;
                } else if c.file_type.is_file() {
                    c.client_state = c.metadata().ok().map(|m| (m.len(), m.modified().ok()));
                }
            }
        });

    for item in walk {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let entry = match item {
            Ok(e) => e,
            Err(err) => {
                let p = err
                    .path()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| root.to_path_buf());
                findings.issue(&p, err.to_string());
                continue;
            }
        };
        if let Some(err) = &entry.read_children_error {
            findings.issue(&entry.path(), err.to_string());
        }
        let Some((size, modified)) = entry.client_state else {
            continue;
        };
        let name = entry.file_name.to_string_lossy();
        if !globs.is_empty() && !globs.iter().any(|g| glob_match(g, &name)) {
            continue;
        }
        if !min_age.is_zero() {
            // Unknown modification time counts as "too new": err on keeping.
            let old_enough = modified
                .and_then(|m| now.duration_since(m).ok())
                .is_some_and(|age| age >= min_age);
            if !old_enough {
                findings.skipped_recent += 1;
                continue;
            }
        }
        let path = entry.path();
        if let Ok(rel) = path.strip_prefix(root) {
            if let Some(first) = rel.components().next() {
                *by_child.entry(root.join(first)).or_default() += size;
            }
        }
        findings.bytes += size;
        findings.files += 1;
        target.files.push((path, size));
    }

    for (path, size) in by_child {
        findings.samples.push(Sample {
            path: path.display().to_string(),
            size,
        });
    }
    target
}

fn finalize_samples(f: &mut Findings) {
    f.samples
        .sort_unstable_by_key(|s| std::cmp::Reverse(s.size));
    f.samples.truncate(MAX_SAMPLES);
}

pub fn discover(
    rule: &Rule,
    artifact_roots: &[PathBuf],
    guard: &Guard,
    cancel: &Arc<AtomicBool>,
) -> Findings {
    let mut f = Findings::default();
    match &rule.source {
        Source::Contents {
            roots,
            globs,
            min_age_hours,
            recursive,
        } => {
            let min_age = Duration::from_secs(u64::from(*min_age_hours) * 3600);
            let mut seen: Vec<String> = Vec::new();
            for pattern in roots.iter() {
                for root in expand_pattern(pattern) {
                    // %TMPDIR% and /tmp, or two env vars, can name the same dir.
                    let key = safety::norm(&root);
                    if seen.contains(&key) {
                        continue;
                    }
                    seen.push(key);
                    f.present = true;
                    if let Err(why) = guard.check_root(&root, false) {
                        f.issue(&root, why);
                        continue;
                    }
                    let t = collect_files(&root, globs, min_age, *recursive, cancel, &mut f);
                    if !t.files.is_empty() {
                        f.targets.push(Target::Files(t));
                    }
                }
            }
        }
        Source::ProjectArtifacts => {
            f.present = !artifact_roots.is_empty();
            for root in artifact_roots {
                for dir in find_artifact_dirs(root, cancel, &mut f) {
                    if let Err(why) = guard.check_root(&dir, true) {
                        f.issue(&dir, why);
                        continue;
                    }
                    let before = f.bytes;
                    let samples_before = f.samples.len();
                    let mut t = collect_files(&dir, &[], Duration::ZERO, true, cancel, &mut f);
                    // Report the artifact folder itself, not its first-level children.
                    f.samples.truncate(samples_before);
                    f.samples.push(Sample {
                        path: dir.display().to_string(),
                        size: f.bytes - before,
                    });
                    t.remove_root = true;
                    f.targets.push(Target::Files(t));
                }
            }
        }
        Source::RecycleBin => match crate::platform::recycle_bin_query() {
            Ok((bytes, items)) => {
                f.present = true;
                f.bytes = bytes;
                f.files = items;
                if items > 0 {
                    f.targets.push(Target::RecycleBin { bytes, items });
                }
            }
            Err(e) => f.issue(Path::new("Recycle Bin"), e.to_string()),
        },
    }
    finalize_samples(&mut f);
    f
}

/// Finds artifact folders under `root`, without descending into them (a
/// node_modules tree can be 100k+ files we would otherwise walk twice).
fn find_artifact_dirs(root: &Path, cancel: &Arc<AtomicBool>, f: &mut Findings) -> Vec<PathBuf> {
    let cancel_inner = Arc::clone(cancel);
    let walk = WalkDirGeneric::<((), bool)>::new(root)
        .parallelism(crate::walk::parallelism())
        .skip_hidden(false)
        .follow_links(false)
        .process_read_dir(move |_, dir, _, children| {
            if cancel_inner.load(Ordering::Relaxed) {
                children.clear();
                return;
            }
            // Sibling names are needed for the marker check (package.json etc.).
            let siblings: Vec<String> = children
                .iter()
                .flatten()
                .filter(|c| c.file_type.is_file())
                .map(|c| c.file_name.to_string_lossy().to_lowercase())
                .collect();
            for c in children.iter_mut().flatten() {
                if !c.file_type.is_dir() {
                    c.read_children_path = None;
                    continue;
                }
                let name = c.file_name.to_string_lossy();
                let hit = ARTIFACT_DIRS.iter().any(|(n, markers)| {
                    name.eq_ignore_ascii_case(n)
                        && (markers.is_empty()
                            || markers.iter().any(|m| siblings.iter().any(|s| s == m)))
                });
                if hit {
                    c.client_state = true;
                    c.read_children_path = None;
                }
            }
            let _ = dir;
        });

    let mut out = Vec::new();
    for item in walk {
        match item {
            Ok(e) if e.client_state => out.push(e.path()),
            Ok(e) => {
                if let Some(err) = &e.read_children_error {
                    f.issue(&e.path(), err.to_string());
                }
            }
            Err(err) => {
                let p = err
                    .path()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| root.to_path_buf());
                f.issue(&p, err.to_string());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob_basics() {
        assert!(glob_match("thumbcache_*.db", "thumbcache_1024.db"));
        assert!(glob_match("*.LOG", "cbs.log"));
        assert!(!glob_match("*.log", "cbs.log.bak"));
        assert!(glob_match("a?c", "abc"));
    }

    #[test]
    fn unset_variable_yields_nothing() {
        assert!(expand_vars("%DISKMANAGER_SURELY_UNSET_VAR%\\x").is_none());
    }

    #[test]
    fn finds_marked_artifacts_only() {
        let tmp = tempfile::tempdir().unwrap();
        let r = tmp.path();
        std::fs::create_dir_all(r.join("web/node_modules/lib")).unwrap();
        std::fs::write(r.join("web/package.json"), "{}").unwrap();
        std::fs::write(r.join("web/node_modules/lib/index.js"), "x").unwrap();
        // `target` without Cargo.toml must be left alone.
        std::fs::create_dir_all(r.join("notes/target")).unwrap();
        std::fs::write(r.join("notes/target/keep.txt"), "x").unwrap();

        let rule = super::super::rules::find("project-artifacts").unwrap();
        let guard = Guard::from_env();
        let f = discover(
            &rule,
            &[r.to_path_buf()],
            &guard,
            &Arc::new(AtomicBool::new(false)),
        );
        assert_eq!(f.targets.len(), 1);
        assert_eq!(f.files, 1);
        match &f.targets[0] {
            Target::Files(t) => {
                assert!(t.remove_root);
                assert!(t.root.ends_with("node_modules"));
            }
            Target::RecycleBin { .. } => panic!("unexpected"),
        }
    }
}

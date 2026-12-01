//! Last line of defence before anything is deleted.
//!
//! Rules already point at narrow locations, but paths come from environment
//! variables, glob expansion and user-picked folders, any of which can resolve
//! somewhere surprising (an empty `%TEMP%`, a redirected profile, a junction).
//! Every deletion target and every file is re-checked here at delete time.

use std::path::{Component, Path, PathBuf};

pub struct Guard {
    /// Never deleted, and never the root of a deletion (nor their ancestors).
    critical: Vec<String>,
    /// Nothing inside these is ever deleted.
    deny_within: Vec<String>,
    /// Windows directory: everything inside is denied except `windows_allow`.
    windir: Option<String>,
    windows_allow: Vec<String>,
}

/// Case-folded, separator-normalised form used for every comparison.
/// Windows paths are case-insensitive, and `\\?\` prefixes from canonicalize
/// would otherwise defeat simple prefix checks.
pub fn norm(p: &Path) -> String {
    let mut s = p.to_string_lossy().replace('/', "\\");
    if let Some(rest) = s.strip_prefix("\\\\?\\UNC\\") {
        s = format!("\\\\{rest}");
    } else if let Some(rest) = s.strip_prefix("\\\\?\\") {
        s = rest.to_string();
    }
    while s.len() > 1 && s.ends_with('\\') && !s.ends_with(":\\") {
        s.pop();
    }
    if cfg!(windows) {
        s.to_lowercase()
    } else {
        s
    }
}

/// True when `child` is strictly below `parent`.
pub fn is_strictly_within(child: &str, parent: &str) -> bool {
    if child.len() <= parent.len() || !child.starts_with(parent) {
        return false;
    }
    parent.ends_with('\\') || child.as_bytes()[parent.len()] == b'\\'
}

fn is_within_or_eq(child: &str, parent: &str) -> bool {
    child == parent || is_strictly_within(child, parent)
}

fn is_fs_root(p: &Path) -> bool {
    let mut comps = p.components().filter(|c| !matches!(c, Component::CurDir));
    matches!(
        (comps.next(), comps.next(), comps.next()),
        (Some(Component::Prefix(_)), Some(Component::RootDir), None)
            | (Some(Component::Prefix(_)), None, None)
            | (Some(Component::RootDir), None, None)
    )
}

fn env_path(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

impl Guard {
    pub fn from_env() -> Self {
        let mut critical: Vec<PathBuf> = Vec::new();
        let mut deny: Vec<PathBuf> = Vec::new();
        let mut allow: Vec<PathBuf> = Vec::new();
        let windir = env_path("WINDIR").or_else(|| env_path("SystemRoot"));

        for v in [
            "WINDIR",
            "SystemRoot",
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramW6432",
            "ProgramData",
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
            "PUBLIC",
            "OneDrive",
            "HOME",
            "TEMP",
            "TMP",
        ] {
            critical.extend(env_path(v));
        }
        if let Some(home) = env_path("USERPROFILE").or_else(|| env_path("HOME")) {
            for sub in [
                "Desktop",
                "Documents",
                "Downloads",
                "Pictures",
                "Music",
                "Videos",
                "OneDrive",
                "Library",
                ".ssh",
            ] {
                critical.push(home.join(sub));
            }
            deny.push(home.join(".ssh"));
            deny.push(home.join(".gnupg"));
        }
        for v in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
            deny.extend(env_path(v));
        }
        if let Some(w) = &windir {
            allow.extend([
                w.join("Temp"),
                w.join("SoftwareDistribution").join("Download"),
                w.join("Logs"),
                w.join("Panther"),
                w.join("Minidump"),
                w.join("MEMORY.DMP"),
                w.join(r"ServiceProfiles\NetworkService\AppData\Local\Microsoft\Windows\DeliveryOptimization\Cache"),
            ]);
        }
        #[cfg(not(windows))]
        for p in [
            "/bin",
            "/sbin",
            "/usr",
            "/etc",
            "/lib",
            "/lib64",
            "/boot",
            "/System",
            "/Library",
            "/Applications",
            "/private/var/db",
        ] {
            deny.push(PathBuf::from(p));
            critical.push(PathBuf::from(p));
        }

        Self {
            critical: critical.iter().map(|p| norm(p)).collect(),
            deny_within: deny.iter().map(|p| norm(p)).collect(),
            windir: windir.as_deref().map(norm),
            windows_allow: allow.iter().map(|p| norm(p)).collect(),
        }
    }

    /// Validates a directory whose contents (and possibly itself) will be removed.
    pub fn check_root(&self, root: &Path, removes_itself: bool) -> Result<(), String> {
        if !root.is_absolute() {
            return Err(format!("{} is not an absolute path", root.display()));
        }
        if is_fs_root(root) {
            return Err(format!("{} is a drive root", root.display()));
        }
        let r = norm(root);
        for c in &self.critical {
            // Deleting a critical folder's ancestor would delete the folder too.
            // Its *contents* are fine to target only if it isn't the root itself
            // being removed, e.g. %TEMP% contents yes, %TEMP% itself no.
            if is_strictly_within(c, &r) || (removes_itself && &r == c) {
                return Err(format!(
                    "{} contains or is a protected folder",
                    root.display()
                ));
            }
        }
        // When only the contents go, each file is location-checked on its own in
        // `check_file`; checking the root here would wrongly reject e.g. %WINDIR%
        // as a root for MEMORY.DMP, which is an explicitly allowed file in it.
        if removes_itself {
            self.check_location(&r)
                .map_err(|why| format!("{}: {why}", root.display()))?;
        }
        Ok(())
    }

    /// Validates a single file before deletion. `root` is the target it was
    /// discovered under; anything that escaped it (symlink games, `..`) fails.
    pub fn check_file(&self, root: &Path, file: &Path) -> Result<(), String> {
        let (r, f) = (norm(root), norm(file));
        if !is_strictly_within(&f, &r) {
            return Err("outside of its cleaning root".into());
        }
        if file.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err("path contains '..'".into());
        }
        self.check_location(&f)
    }

    fn check_location(&self, p: &str) -> Result<(), String> {
        if let Some(d) = self.deny_within.iter().find(|d| is_within_or_eq(p, d)) {
            return Err(format!("inside protected location {d}"));
        }
        if let Some(w) = &self.windir {
            if is_within_or_eq(p, w) && !self.windows_allow.iter().any(|a| is_within_or_eq(p, a)) {
                return Err("inside the Windows directory".into());
            }
        }
        Ok(())
    }
}

/// True if any directory from `root` down to `dir` (inclusive) is a symlink,
/// junction or other reparse point. Checked right before deleting so that a
/// folder swapped for a junction after discovery can't redirect deletions.
pub fn has_reparse_ancestor(root: &Path, dir: &Path) -> bool {
    let Ok(rel) = dir.strip_prefix(root) else {
        return true;
    };
    let mut cur = root.to_path_buf();
    if is_reparse(&cur) {
        return true;
    }
    for c in rel.components() {
        cur.push(c);
        if is_reparse(&cur) {
            return true;
        }
    }
    false
}

pub fn is_reparse(p: &Path) -> bool {
    match std::fs::symlink_metadata(p) {
        Ok(m) => {
            if m.file_type().is_symlink() {
                return true;
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
                m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
            }
            #[cfg(not(windows))]
            false
        }
        // Missing is not a reparse point; the delete will report NotFound.
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guard() -> Guard {
        Guard {
            critical: vec![
                norm(Path::new(r"C:\Users\me")),
                norm(Path::new(r"C:\Users\me\AppData\Local\Temp")),
            ],
            deny_within: vec![norm(Path::new(r"C:\Program Files"))],
            windir: Some(norm(Path::new(r"C:\Windows"))),
            windows_allow: vec![norm(Path::new(r"C:\Windows\Temp"))],
        }
    }

    #[test]
    fn prefix_check_respects_component_boundaries() {
        assert!(is_strictly_within(r"c:\temp\a", r"c:\temp"));
        assert!(!is_strictly_within(r"c:\temporary", r"c:\temp"));
        assert!(!is_strictly_within(r"c:\temp", r"c:\temp"));
    }

    #[cfg(windows)]
    #[test]
    fn windows_paths() {
        let g = guard();
        assert!(g.check_root(Path::new(r"C:\"), false).is_err());
        assert!(
            g.check_root(Path::new(r"C:\Users"), false).is_err(),
            "ancestor of profile"
        );
        assert!(g
            .check_root(Path::new(r"C:\Users\me\AppData\Local\Temp"), false)
            .is_ok());
        assert!(g
            .check_root(Path::new(r"C:\Users\me\AppData\Local\Temp"), true)
            .is_err());
        assert!(g.check_root(Path::new(r"C:\Windows\Temp"), false).is_ok());
        assert!(g
            .check_root(Path::new(r"C:\Windows\System32"), true)
            .is_err());
        assert!(g
            .check_root(Path::new(r"C:\Program Files\App\cache"), true)
            .is_err());

        let win = Path::new(r"C:\Windows");
        assert!(g
            .check_file(win, Path::new(r"C:\Windows\System32\kernel32.dll"))
            .is_err());
        assert!(g
            .check_file(
                Path::new(r"C:\Program Files\App"),
                Path::new(r"C:\Program Files\App\c.tmp")
            )
            .is_err());

        let root = Path::new(r"C:\Windows\Temp");
        assert!(g
            .check_file(root, Path::new(r"c:\windows\temp\x.tmp"))
            .is_ok());
        assert!(g
            .check_file(root, Path::new(r"C:\Windows\Temp\..\System32\x.dll"))
            .is_err());
        assert!(g
            .check_file(root, Path::new(r"C:\Windows\Tempest\x"))
            .is_err());
    }

    #[cfg(windows)]
    #[test]
    fn verbatim_prefix_is_normalised() {
        assert_eq!(norm(Path::new(r"\\?\C:\Foo\")), r"c:\foo");
        assert_eq!(norm(Path::new(r"C:\")), r"c:\");
    }

    #[test]
    fn detects_symlinked_ancestor() {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real");
        std::fs::create_dir_all(real.join("sub")).unwrap();
        assert!(!has_reparse_ancestor(tmp.path(), &real.join("sub")));

        let link = tmp.path().join("link");
        #[cfg(windows)]
        let made = std::os::windows::fs::symlink_dir(&real, &link).is_ok();
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(&real, &link).is_ok();
        // Creating symlinks on Windows needs Developer Mode or admin; skip if unavailable.
        if made {
            assert!(has_reparse_ancestor(tmp.path(), &link.join("sub")));
        }
    }
}

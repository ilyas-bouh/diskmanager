//! Built-in catalogue of cleanable locations.
//!
//! Rules are data, not code: each one names where to look and how risky it is.
//! Paths use `%VAR%` placeholders (or `~` on Unix) and may contain `*` segments,
//! e.g. one per browser profile. Anything not listed here is never touched,
//! except build artifacts inside folders the user explicitly picks.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Risk {
    /// Regenerated automatically, no user-visible effect.
    Safe,
    /// Regenerated, but costs something: re-downloads, slower first start,
    /// lost diagnostics, or items the user might still want.
    Moderate,
    /// Can break builds or lose work if misused. Requires explicit opt-in per run.
    Expert,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Category {
    Temp,
    Cache,
    Browser,
    Logs,
    CrashDumps,
    Updates,
    Developer,
    BuildArtifacts,
    RecycleBin,
}

#[derive(Debug, Clone)]
pub enum Source {
    /// Files below each root (the roots themselves are kept).
    Contents {
        roots: &'static [&'static str],
        /// File-name globs; empty means every file.
        globs: &'static [&'static str],
        /// Skip files modified more recently than this. Guards against
        /// deleting temp files that a running installer or app still needs.
        min_age_hours: u32,
        recursive: bool,
    },
    /// Rebuildable project folders (node_modules, target, ...) under roots the
    /// user selects for this scan.
    ProjectArtifacts,
    /// The OS recycle bin, handled through the shell API on Windows.
    RecycleBin,
}

#[derive(Debug, Clone)]
pub struct Rule {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub category: Category,
    pub risk: Risk,
    pub needs_admin: bool,
    pub source: Source,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub category: Category,
    pub risk: Risk,
    pub needs_admin: bool,
    pub needs_roots: bool,
}

impl From<&Rule> for RuleInfo {
    fn from(r: &Rule) -> Self {
        Self {
            id: r.id.into(),
            name: r.name.into(),
            description: r.description.into(),
            category: r.category,
            risk: r.risk,
            needs_admin: r.needs_admin,
            needs_roots: matches!(r.source, Source::ProjectArtifacts),
        }
    }
}

/// Folder names treated as build output, with the sibling file that must exist
/// for the match to count. The marker check is what keeps a folder that just
/// happens to be called `target` in a photo library from being offered up.
pub const ARTIFACT_DIRS: &[(&str, &[&str])] = &[
    ("node_modules", &["package.json"]),
    ("target", &["cargo.toml"]),
    (".next", &["package.json"]),
    (".nuxt", &["package.json"]),
    (".svelte-kit", &["package.json"]),
    (".parcel-cache", &["package.json"]),
    (".turbo", &["package.json", "turbo.json"]),
    (
        ".gradle",
        &[
            "build.gradle",
            "build.gradle.kts",
            "settings.gradle",
            "settings.gradle.kts",
        ],
    ),
    ("__pycache__", &[]),
    (".pytest_cache", &[]),
    (".mypy_cache", &[]),
    (".ruff_cache", &[]),
];

const fn contents(roots: &'static [&'static str], min_age_hours: u32) -> Source {
    Source::Contents {
        roots,
        globs: &[],
        min_age_hours,
        recursive: true,
    }
}

#[cfg(windows)]
pub fn builtin() -> Vec<Rule> {
    use Category::*;
    use Risk::*;
    vec![
        Rule {
            id: "user-temp",
            name: "User temporary files",
            description: "Scratch files apps leave in your %TEMP% folder. Files touched in the last 24 hours are skipped.",
            category: Temp,
            risk: Safe,
            needs_admin: false,
            source: contents(&["%TEMP%"], 24),
        },
        Rule {
            id: "windows-temp",
            name: "Windows temporary files",
            description: "System-wide temp folder used by installers and services. Files from the last 24 hours are skipped.",
            category: Temp,
            risk: Safe,
            needs_admin: true,
            source: contents(&["%WINDIR%\\Temp"], 24),
        },
        Rule {
            id: "inet-cache",
            name: "Internet cache",
            description: "WinINet cache shared by Windows components and many desktop apps.",
            category: Cache,
            risk: Safe,
            needs_admin: false,
            source: contents(&["%LOCALAPPDATA%\\Microsoft\\Windows\\INetCache"], 0),
        },
        Rule {
            id: "shader-cache",
            name: "GPU shader caches",
            description: "DirectX, NVIDIA and AMD compiled shaders. Games rebuild them on next launch.",
            category: Cache,
            risk: Safe,
            needs_admin: false,
            source: contents(
                &[
                    "%LOCALAPPDATA%\\D3DSCache",
                    "%LOCALAPPDATA%\\NVIDIA\\DXCache",
                    "%LOCALAPPDATA%\\NVIDIA\\GLCache",
                    "%LOCALAPPDATA%\\AMD\\DxCache",
                    "%LOCALAPPDATA%\\AMD\\DxcCache",
                ],
                0,
            ),
        },
        Rule {
            id: "thumbnail-cache",
            name: "Thumbnail cache",
            description: "Explorer thumbnail databases. Rebuilt on demand; some stay locked while Explorer runs.",
            category: Cache,
            risk: Moderate,
            needs_admin: false,
            source: Source::Contents {
                roots: &["%LOCALAPPDATA%\\Microsoft\\Windows\\Explorer"],
                globs: &["thumbcache_*.db"],
                min_age_hours: 0,
                recursive: false,
            },
        },
        Rule {
            id: "chromium-cache",
            name: "Chrome / Edge / Brave cache",
            description: "HTTP, code and GPU caches for every profile. History, cookies and passwords are not touched. Close the browser first.",
            category: Browser,
            risk: Safe,
            needs_admin: false,
            source: contents(
                &[
                    "%LOCALAPPDATA%\\Google\\Chrome\\User Data\\*\\Cache",
                    "%LOCALAPPDATA%\\Google\\Chrome\\User Data\\*\\Code Cache",
                    "%LOCALAPPDATA%\\Google\\Chrome\\User Data\\*\\GPUCache",
                    "%LOCALAPPDATA%\\Microsoft\\Edge\\User Data\\*\\Cache",
                    "%LOCALAPPDATA%\\Microsoft\\Edge\\User Data\\*\\Code Cache",
                    "%LOCALAPPDATA%\\Microsoft\\Edge\\User Data\\*\\GPUCache",
                    "%LOCALAPPDATA%\\BraveSoftware\\Brave-Browser\\User Data\\*\\Cache",
                    "%LOCALAPPDATA%\\BraveSoftware\\Brave-Browser\\User Data\\*\\Code Cache",
                    "%LOCALAPPDATA%\\BraveSoftware\\Brave-Browser\\User Data\\*\\GPUCache",
                ],
                0,
            ),
        },
        Rule {
            id: "firefox-cache",
            name: "Firefox cache",
            description: "cache2 folder of every Firefox profile. Bookmarks and logins live elsewhere.",
            category: Browser,
            risk: Safe,
            needs_admin: false,
            source: contents(&["%LOCALAPPDATA%\\Mozilla\\Firefox\\Profiles\\*\\cache2"], 0),
        },
        Rule {
            id: "crash-dumps",
            name: "Application crash dumps",
            description: "Dumps and error reports written when your apps crash.",
            category: CrashDumps,
            risk: Safe,
            needs_admin: false,
            source: contents(
                &[
                    "%LOCALAPPDATA%\\CrashDumps",
                    "%LOCALAPPDATA%\\Microsoft\\Windows\\WER\\ReportArchive",
                    "%LOCALAPPDATA%\\Microsoft\\Windows\\WER\\ReportQueue",
                ],
                0,
            ),
        },
        Rule {
            id: "system-error-reports",
            name: "System error reports",
            description: "Machine-wide Windows Error Reporting queue and archive.",
            category: CrashDumps,
            risk: Safe,
            needs_admin: true,
            source: contents(
                &[
                    "%PROGRAMDATA%\\Microsoft\\Windows\\WER\\ReportArchive",
                    "%PROGRAMDATA%\\Microsoft\\Windows\\WER\\ReportQueue",
                ],
                0,
            ),
        },
        Rule {
            id: "system-minidumps",
            name: "Kernel crash dumps",
            description: "Blue-screen minidumps and MEMORY.DMP. Keep them if you are troubleshooting crashes.",
            category: CrashDumps,
            risk: Moderate,
            needs_admin: true,
            source: Source::Contents {
                roots: &["%WINDIR%\\Minidump", "%WINDIR%"],
                globs: &["*.dmp"],
                min_age_hours: 0,
                // Non-recursive so the %WINDIR% root only ever matches
                // MEMORY.DMP sitting directly in it.
                recursive: false,
            },
        },
        Rule {
            id: "windows-update-cache",
            name: "Windows Update downloads",
            description: "Already-installed update packages. Avoid while an update is in progress.",
            category: Updates,
            risk: Moderate,
            needs_admin: true,
            source: contents(&["%WINDIR%\\SoftwareDistribution\\Download"], 72),
        },
        Rule {
            id: "delivery-optimization",
            name: "Delivery Optimization cache",
            description: "Update pieces cached for peer-to-peer sharing.",
            category: Updates,
            risk: Safe,
            needs_admin: true,
            source: contents(
                &["%WINDIR%\\ServiceProfiles\\NetworkService\\AppData\\Local\\Microsoft\\Windows\\DeliveryOptimization\\Cache"],
                0,
            ),
        },
        Rule {
            id: "windows-logs",
            name: "Windows setup & servicing logs",
            description: "CBS, DISM and setup logs older than a week.",
            category: Logs,
            risk: Moderate,
            needs_admin: true,
            source: Source::Contents {
                roots: &["%WINDIR%\\Logs\\CBS", "%WINDIR%\\Logs\\DISM", "%WINDIR%\\Panther"],
                globs: &["*.log", "*.cab", "*.etl"],
                min_age_hours: 24 * 7,
                recursive: true,
            },
        },
        Rule {
            id: "package-caches",
            name: "Package manager caches",
            description: "npm, Yarn, pip, NuGet and Cargo download caches. Packages are re-downloaded on demand.",
            category: Developer,
            risk: Moderate,
            needs_admin: false,
            source: contents(
                &[
                    "%LOCALAPPDATA%\\npm-cache\\_cacache",
                    "%LOCALAPPDATA%\\Yarn\\Cache",
                    "%LOCALAPPDATA%\\pip\\Cache",
                    "%LOCALAPPDATA%\\NuGet\\v3-cache",
                    "%LOCALAPPDATA%\\NuGet\\plugins-cache",
                    "%CARGO_HOME%\\registry\\cache",
                ],
                0,
            ),
        },
        Rule {
            id: "recycle-bin",
            name: "Recycle Bin",
            description: "Permanently removes everything in the Recycle Bin on all drives.",
            category: RecycleBin,
            risk: Moderate,
            needs_admin: false,
            source: Source::RecycleBin,
        },
        Rule {
            id: "project-artifacts",
            name: "Project build artifacts",
            description: "node_modules, Rust target, __pycache__ and similar folders inside folders you choose. Projects need a reinstall or rebuild afterwards.",
            category: BuildArtifacts,
            risk: Expert,
            needs_admin: false,
            source: Source::ProjectArtifacts,
        },
    ]
}

#[cfg(not(windows))]
pub fn builtin() -> Vec<Rule> {
    use Category::*;
    use Risk::*;
    vec![
        Rule {
            id: "user-temp",
            name: "Temporary files",
            description: "Your files in the system temp directory older than one day.",
            category: Temp,
            risk: Safe,
            needs_admin: false,
            source: contents(&["%TMPDIR%", "/tmp"], 24),
        },
        Rule {
            id: "user-cache",
            name: "Application caches",
            description: "~/.cache (Linux) and ~/Library/Caches (macOS).",
            category: Cache,
            risk: Moderate,
            needs_admin: false,
            source: contents(&["~/.cache", "~/Library/Caches"], 24),
        },
        Rule {
            id: "user-logs",
            name: "Application logs",
            description: "~/Library/Logs older than a week.",
            category: Logs,
            risk: Safe,
            needs_admin: false,
            source: contents(&["~/Library/Logs"], 24 * 7),
        },
        Rule {
            id: "package-caches",
            name: "Package manager caches",
            description: "npm, Cargo and pip download caches.",
            category: Developer,
            risk: Moderate,
            needs_admin: false,
            source: contents(&["~/.npm/_cacache", "%CARGO_HOME%/registry/cache", "~/.cache/pip"], 0),
        },
        Rule {
            id: "recycle-bin",
            name: "Trash",
            description: "Permanently removes items in the Trash.",
            category: RecycleBin,
            risk: Moderate,
            needs_admin: false,
            source: contents(&["~/.local/share/Trash/files", "~/.local/share/Trash/info", "~/.Trash"], 0),
        },
        Rule {
            id: "project-artifacts",
            name: "Project build artifacts",
            description: "node_modules, Rust target, __pycache__ and similar folders inside folders you choose.",
            category: BuildArtifacts,
            risk: Expert,
            needs_admin: false,
            source: Source::ProjectArtifacts,
        },
    ]
}

#[cfg(test)]
pub fn find(id: &str) -> Option<Rule> {
    builtin().into_iter().find(|r| r.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_ids_are_unique() {
        let rules = builtin();
        let mut ids: Vec<_> = rules.iter().map(|r| r.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), rules.len());
    }

    #[test]
    fn artifacts_are_expert_only() {
        assert_eq!(find("project-artifacts").unwrap().risk, Risk::Expert);
    }

    #[test]
    fn artifact_markers_are_lowercase() {
        // discover.rs compares against lower-cased sibling names.
        for (_, markers) in ARTIFACT_DIRS {
            for m in *markers {
                assert_eq!(*m, m.to_lowercase());
            }
        }
    }
}

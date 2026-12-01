use serde::Serialize;

/// Errors returned from commands. Serialized as `{ kind, message }` so the
/// frontend can branch on `kind` without string matching on messages.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("path not found: {0}")]
    NotFound(String),
    #[error("not a directory: {0}")]
    NotADirectory(String),
    #[error("unknown scan id {0}; it may have been released")]
    UnknownScan(u64),
    #[error("unknown node id {0}")]
    UnknownNode(u32),
    #[error("refusing to touch protected location: {0}")]
    Protected(String),
    #[error("operation needs administrator rights: {0}")]
    NeedsElevation(String),
    #[error("elevation was cancelled or failed: {0}")]
    ElevationFailed(String),
    // Only constructed by the non-Windows fallbacks in platform.rs.
    #[cfg_attr(windows, allow(dead_code))]
    #[error("not supported on this platform: {0}")]
    Unsupported(String),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Other(String),
}

impl AppError {
    fn kind(&self) -> &'static str {
        match self {
            Self::NotFound(_) => "notFound",
            Self::NotADirectory(_) => "notADirectory",
            Self::UnknownScan(_) => "unknownScan",
            Self::UnknownNode(_) => "unknownNode",
            Self::Protected(_) => "protected",
            Self::NeedsElevation(_) => "needsElevation",
            Self::ElevationFailed(_) => "elevationFailed",
            Self::Unsupported(_) => "unsupported",
            Self::Io(_) => "io",
            Self::Other(_) => "other",
        }
    }
}

impl Serialize for AppError {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = s.serialize_struct("AppError", 2)?;
        st.serialize_field("kind", self.kind())?;
        st.serialize_field("message", &self.to_string())?;
        st.end()
    }
}

pub type AppResult<T> = Result<T, AppError>;

/// Classification of a per-file failure during cleaning. Kept separate from
/// `AppError` because these are collected into a report, not returned early.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FailureKind {
    /// Another process holds the file open (sharing / lock violation).
    InUse,
    PermissionDenied,
    /// Already gone by the time we got to it. Usually harmless.
    NotFound,
    /// Rejected by the safety guard, nothing was attempted.
    Protected,
    Other,
}

impl FailureKind {
    pub fn from_io(err: &std::io::Error) -> Self {
        // Raw Win32 codes are checked first: ERROR_SHARING_VIOLATION (32) and
        // ERROR_LOCK_VIOLATION (33) both surface as ErrorKind::Other / Uncategorized,
        // which would otherwise hide the most common reason a temp file survives.
        #[cfg(windows)]
        if let Some(code) = err.raw_os_error() {
            match code {
                32 | 33 => return Self::InUse,
                5 => return Self::PermissionDenied,
                2 | 3 => return Self::NotFound,
                _ => {}
            }
        }
        match err.kind() {
            std::io::ErrorKind::NotFound => Self::NotFound,
            std::io::ErrorKind::PermissionDenied => Self::PermissionDenied,
            _ => Self::Other,
        }
    }
}

/// Owned, cloneable copy of an `AppError` for event payloads (`emit` needs
/// `Clone`, and `io::Error` isn't). Serializes to the same `{ kind, message }`.
#[derive(Debug, Clone, Serialize)]
pub struct ErrorPayload {
    pub kind: &'static str,
    pub message: String,
}

impl From<AppError> for ErrorPayload {
    fn from(e: AppError) -> Self {
        Self {
            kind: e.kind(),
            message: e.to_string(),
        }
    }
}

use serde::Serialize;
use std::fmt;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", content = "message", rename_all = "snake_case")]
pub enum AppError {
    Io(String),
    Serialization(String),
    InvalidFolderName(String),
    PathEscape(String),
    RuleNotFound(String),
    DuplicateRule(String),
    InvalidRule(String),
    FileNotFound(String),
    FileLocked(String),
    UndoConflict(String),
    HistoryEntryNotFound(String),
    Watcher(String),
    StateLock(String),
    InvalidMascotConfig(String),
}

impl AppError {
    pub fn io(context: &str, err: std::io::Error) -> Self {
        Self::Io(format!("{context}: {err}"))
    }

    pub fn is_os_lock_error(err: &std::io::Error) -> bool {
        matches!(err.raw_os_error(), Some(32) | Some(33))
    }

    pub fn file_locked(path: &Path) -> Self {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| path.display().to_string());
        Self::FileLocked(format!(
            "{name} is open in another program. Close it, then retry."
        ))
    }

    pub fn io_or_locked(context: &str, path: &Path, err: std::io::Error) -> Self {
        if Self::is_os_lock_error(&err) {
            Self::file_locked(path)
        } else {
            Self::io(context, err)
        }
    }

    pub fn path_escape(path: &Path) -> Self {
        Self::PathEscape(format!(
            "Refused path outside configured I-Ligpit roots: {}",
            path.display()
        ))
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(m)
            | Self::Serialization(m)
            | Self::InvalidFolderName(m)
            | Self::PathEscape(m)
            | Self::RuleNotFound(m)
            | Self::DuplicateRule(m)
            | Self::InvalidRule(m)
            | Self::FileNotFound(m)
            | Self::FileLocked(m)
            | Self::UndoConflict(m)
            | Self::HistoryEntryNotFound(m)
            | Self::Watcher(m)
            | Self::StateLock(m)
            | Self::InvalidMascotConfig(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for AppError {}

impl From<serde_json::Error> for AppError {
    fn from(err: serde_json::Error) -> Self {
        Self::Serialization(err.to_string())
    }
}

pub type AppResult<T> = Result<T, AppError>;

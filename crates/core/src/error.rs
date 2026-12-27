use serde::Serialize;
use std::path::{Path, PathBuf};

/// Stable, translatable failure categories. Front ends show `error.<code>` from the locale files
/// and keep `detail` (technical, untranslated) behind a disclosure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    NotFound,
    PermissionDenied,
    Unsupported,
    Corrupt,
    PasswordRequired,
    WrongPassword,
    Cancelled,
    DiskFull,
    InvalidParam,
    InvalidInput,
    MissingComponent,
    TooLarge,
    /// The requested constraint (usually a maximum size) cannot be met.
    Unreachable,
    Network,
    Timeout,
    NothingToDo,
    Internal,
}

#[derive(Debug, Clone, thiserror::Error, Serialize)]
#[error("{code:?}: {detail}")]
pub struct Error {
    pub code: ErrorCode,
    pub detail: String,
    /// Parameter at fault, when `code` is `InvalidParam`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub param: Option<String>,
    /// File at fault, when a tool that takes several at once fails because of one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    pub fn new(code: ErrorCode, detail: impl Into<String>) -> Self {
        Self { code, detail: detail.into(), param: None, file: None }
    }
    pub fn param(key: &str, detail: impl Into<String>) -> Self {
        Self { code: ErrorCode::InvalidParam, detail: detail.into(), param: Some(key.into()), file: None }
    }
    pub fn input(detail: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidInput, detail)
    }
    pub fn corrupt(detail: impl std::fmt::Display) -> Self {
        Self::new(ErrorCode::Corrupt, detail.to_string())
    }
    pub fn unsupported(detail: impl Into<String>) -> Self {
        Self::new(ErrorCode::Unsupported, detail)
    }
    pub fn internal(detail: impl std::fmt::Display) -> Self {
        Self::new(ErrorCode::Internal, detail.to_string())
    }
    pub fn cancelled() -> Self {
        Self::new(ErrorCode::Cancelled, "cancelled")
    }
    /// Says which of several files the problem is in.
    pub fn about(mut self, path: &Path) -> Self {
        if self.file.is_none() && !self.is_cancelled() {
            self.detail = format!("{}: {}", path.file_name().unwrap_or_default().to_string_lossy(), self.detail);
            self.file = Some(path.into());
        }
        self
    }
    pub fn is_cancelled(&self) -> bool {
        self.code == ErrorCode::Cancelled
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        use std::io::ErrorKind as K;
        let code = match e.kind() {
            K::NotFound => ErrorCode::NotFound,
            K::PermissionDenied | K::ReadOnlyFilesystem => ErrorCode::PermissionDenied,
            K::StorageFull | K::QuotaExceeded => ErrorCode::DiskFull,
            K::InvalidData | K::UnexpectedEof => ErrorCode::Corrupt,
            K::TimedOut => ErrorCode::Timeout,
            // ERROR_SHARING_VIOLATION / ERROR_LOCK_VIOLATION: the file is open in another program.
            _ if cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33)) => ErrorCode::PermissionDenied,
            _ => ErrorCode::Internal,
        };
        Self::new(code, e.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self::input(e.to_string())
    }
}

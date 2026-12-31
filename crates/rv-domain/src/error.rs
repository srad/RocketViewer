use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum AppError {
    #[error("file not found: {0}")]
    FileNotFound(PathBuf),
    #[error("unsupported or unrecognized media format: {0}")]
    UnsupportedFormat(String),
    #[error("failed to decode media '{path}': {reason}")]
    DecodeFailed { path: PathBuf, reason: String },
    #[error("failed to encode image as '{format}': {reason}")]
    EncodeFailed { format: String, reason: String },
    #[error("format '{0}' cannot be overwritten directly; save a copy instead")]
    FormatNotEncodable(String),
    #[error("target file is read-only: {0}")]
    ReadOnlyTarget(PathBuf),
    #[error("invalid edit operation: {0}")]
    InvalidEdit(String),
    #[error("I/O error on '{path}': {reason}")]
    Io { path: PathBuf, reason: String },
    #[error("storage error: {0}")]
    Storage(String),
    #[error("OS action '{action}' failed: {reason}")]
    OsActionFailed { action: String, reason: String },
    #[error("localization error: {0}")]
    Localization(String),
    #[error("render error: {0}")]
    Render(String),
}

impl AppError {
    pub fn i18n_key(&self) -> &'static str {
        match self {
            Self::FileNotFound(_) => "err-file-not-found",
            Self::UnsupportedFormat(_) => "err-unsupported-format",
            Self::DecodeFailed { .. } => "err-decode-failed",
            Self::EncodeFailed { .. } => "err-encode-failed",
            Self::FormatNotEncodable(_) => "err-format-not-encodable",
            Self::ReadOnlyTarget(_) => "err-read-only-target",
            Self::InvalidEdit(_) => "err-invalid-edit",
            Self::Io { .. } => "err-io",
            Self::Storage(_) => "err-storage",
            Self::OsActionFailed { .. } => "err-os-action-failed",
            Self::Localization(_) => "err-localization",
            Self::Render(_) => "err-render",
        }
    }
}

pub type DomainResult<T> = Result<T, AppError>;

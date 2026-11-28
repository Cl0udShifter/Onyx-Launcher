use serde::{Deserialize, Serialize};
use specta::Type;
use thiserror::Error;

pub type CoreResult<T> = Result<T, CoreError>;

#[derive(Debug, Error, Serialize, Deserialize, Type)]
#[serde(tag = "code", content = "details", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CoreError {
    #[error("validation failed: {message}")]
    Validation { field: Option<String>, message: String },

    #[error("resource not found: {entity} ({id})")]
    NotFound { entity: String, id: String },

    #[error("conflict: {message}")]
    Conflict { message: String },

    #[error("authentication failed: {message}")]
    Auth { kind: String, message: String },

    #[error("network error: {message}")]
    Network { status: Option<u16>, message: String },

    #[error("checksum mismatch for {path}")]
    ChecksumMismatch {
        path: String,
        expected: String,
        actual: String,
    },

    #[error("storage error: {message}")]
    Storage { message: String },

    #[error("java runtime error: {message}")]
    Java { message: String },

    #[error("launch failed at step {step}: {message}")]
    Launch { step: String, message: String },

    #[error("operation cancelled")]
    Cancelled,
}

use serde::{Deserialize, Serialize};
use specta::Type;
use thiserror::Error;

pub type CoreResult<T> = Result<T, CoreError>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "type", content = "data", rename_all = "camelCase")]
pub enum AuthErrorKind {
    MsaCancelled,
    DeviceCodeExpired,
    InvalidGrant,
    XErr {
        #[specta(type = f64)]
        code: i64,
    },
    NoEntitlement,
    ProfileNotFound,
    OfflineFallback,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "type", content = "data", rename_all = "camelCase")]
pub enum JavaErrorKind {
    NotFound,
    IncompatibleMajor { required: Vec<u32>, found: u32 },
    ValidationTimeout,
    InvalidBinary,
}

#[derive(Debug, Error, Serialize, Deserialize, Type)]
#[serde(tag = "code", content = "details", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CoreError {
    #[error("validation failed: {message}")]
    Validation {
        field: Option<String>,
        message: String,
    },

    #[error("resource not found: {entity} ({id})")]
    NotFound { entity: String, id: String },

    #[error("conflict: {message}")]
    Conflict { message: String },

    #[error("authentication failed: {message}")]
    Auth {
        kind: AuthErrorKind,
        message: String,
    },

    #[error("network error: {message}")]
    Network {
        status: Option<u16>,
        #[serde(rename = "retryAfterSecs")]
        #[specta(type = Option<f64>)]
        retry_after_secs: Option<u64>,
        message: String,
    },

    #[error("checksum mismatch for {path}")]
    ChecksumMismatch {
        path: String,
        expected: String,
        actual: String,
    },

    #[error("storage error: {message}")]
    Storage { message: String },

    #[error("java runtime error: {message}")]
    Java {
        kind: JavaErrorKind,
        message: String,
    },

    #[error("launch failed at step {step}: {message}")]
    Launch {
        step: String,
        #[serde(rename = "exitCode")]
        exit_code: Option<i32>,
        message: String,
    },

    #[error("operation cancelled")]
    Cancelled,
}

impl CoreError {
    pub fn validation(field: impl Into<Option<String>>, message: impl Into<String>) -> Self {
        Self::Validation {
            field: field.into(),
            message: message.into(),
        }
    }

    pub fn not_found(entity: impl Into<String>, id: impl Into<String>) -> Self {
        Self::NotFound {
            entity: entity.into(),
            id: id.into(),
        }
    }

    pub fn storage(message: impl Into<String>) -> Self {
        Self::Storage {
            message: message.into(),
        }
    }

    pub fn network(status: Option<u16>, message: impl Into<String>) -> Self {
        Self::Network {
            status,
            retry_after_secs: None,
            message: message.into(),
        }
    }
}

impl From<std::io::Error> for CoreError {
    fn from(err: std::io::Error) -> Self {
        Self::Storage {
            message: err.to_string(),
        }
    }
}

impl From<serde_json::Error> for CoreError {
    fn from(err: serde_json::Error) -> Self {
        Self::Storage {
            message: format!("json serialization error: {err}"),
        }
    }
}

impl From<rusqlite::Error> for CoreError {
    fn from(err: rusqlite::Error) -> Self {
        Self::Storage {
            message: format!("sqlite error: {err}"),
        }
    }
}

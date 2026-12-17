use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("Invalid bot ID '{id}': {reason}")]
    InvalidBotId { id: String, reason: String },

    #[error("Bot '{0}' was not found")]
    BotNotFound(String),

    #[error("Bot '{0}' already exists")]
    BotAlreadyExists(String),

    #[error("Validation error: {0}")]
    Validation(String),

    #[error("Invalid JSON in {file}: {message}")]
    InvalidJson { file: String, message: String },

    #[error("Provider error ({provider}): {message}")]
    Provider { provider: String, message: String },

    #[error("Generation cancelled by user")]
    Cancelled,

    #[error("File I/O error at '{path}': {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorPayload {
    pub code: String,
    pub message: String,
    pub details: Option<String>,
}

impl From<CoreError> for ErrorPayload {
    fn from(err: CoreError) -> Self {
        let (code, details) = match &err {
            CoreError::InvalidBotId { id, reason } => (
                "INVALID_BOT_ID".to_string(),
                Some(format!("id={id}; {reason}")),
            ),
            CoreError::BotNotFound(id) => ("BOT_NOT_FOUND".to_string(), Some(id.clone())),
            CoreError::BotAlreadyExists(id) => {
                ("BOT_ALREADY_EXISTS".to_string(), Some(id.clone()))
            }
            CoreError::Validation(msg) => ("VALIDATION_ERROR".to_string(), Some(msg.clone())),
            CoreError::InvalidJson { file, message } => (
                "INVALID_JSON".to_string(),
                Some(format!("{file}: {message}")),
            ),
            CoreError::Provider { provider, message } => (
                "PROVIDER_ERROR".to_string(),
                Some(format!("{provider}: {message}")),
            ),
            CoreError::Cancelled => ("CANCELLED".to_string(), None),
            CoreError::Io { path, source } => (
                "IO_ERROR".to_string(),
                Some(format!("{path}: {source}")),
            ),
        };

        Self {
            code,
            message: err.to_string(),
            details,
        }
    }
}

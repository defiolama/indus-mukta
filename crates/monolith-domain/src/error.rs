//! 统一错误类型

use thiserror::Error;

#[derive(Debug, Error)]
pub enum DomainError {
    #[error("entity not found: {0}")]
    NotFound(String),

    #[error("validation error: {0}")]
    Validation(String),

    #[error("invalid enum value '{value}' for {kind}")]
    InvalidEnum { kind: String, value: String },

    #[error("conflict: {0}")]
    Conflict(String),
}

pub type DomainResult<T> = Result<T, DomainError>;

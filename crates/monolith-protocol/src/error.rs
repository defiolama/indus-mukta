//! IPC 错误码
//!
//! 稳定错误码，前端根据 code 做不同展示

use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum IpcErrorCode {
    #[error("not found")]
    NotFound,
    #[error("validation failed")]
    Validation,
    #[error("unauthorized")]
    Unauthorized,
    #[error("provider error")]
    ProviderError,
    #[error("credential error")]
    CredentialError,
    #[error("database error")]
    Database,
    #[error("internal error")]
    Internal,
    #[error("cancelled")]
    Cancelled,
    #[error("interrupted")]
    Interrupted,
}

impl IpcErrorCode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::NotFound => "NOT_FOUND",
            Self::Validation => "VALIDATION",
            Self::Unauthorized => "UNAUTHORIZED",
            Self::ProviderError => "PROVIDER_ERROR",
            Self::CredentialError => "CREDENTIAL_ERROR",
            Self::Database => "DATABASE",
            Self::Internal => "INTERNAL",
            Self::Cancelled => "CANCELLED",
            Self::Interrupted => "INTERRUPTED",
        }
    }
}

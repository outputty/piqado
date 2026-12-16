use thiserror::Error;

use crate::board::BoardError;

/// Domain-level errors independent of storage, transport, or UI adapters.
#[derive(Debug, Error)]
pub enum DomainError {
    #[error("{entity} '{id}' not found")]
    NotFound { entity: &'static str, id: String },

    #[error("session '{session_id}' is read-only")]
    ReadOnlySession { session_id: String },

    #[error("validation error: {0}")]
    Validation(String),

    #[error("conflict: {0}")]
    Conflict(String),

    #[error(transparent)]
    Board(#[from] BoardError),

    #[error("storage error: {0}")]
    Storage(String),
}

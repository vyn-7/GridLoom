use std::fmt;

use gridloom_core::persistence::PersistenceError;
use serde::Serialize;

/// Safe, serializable error returned by an application action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppError {
    pub code: &'static str,
    pub message: String,
}

impl AppError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn database_unavailable() -> Self {
        Self::new(
            "database_unavailable",
            "The local database is unavailable. Restart GridLoom or check that the app data folder is writable.",
        )
    }

    pub fn internal_state() -> Self {
        Self::new(
            "internal_error",
            "GridLoom's local state is unavailable. Restart the application.",
        )
    }

    pub fn not_found(what: &'static str) -> Self {
        Self::new("not_found", what)
    }

    pub fn invalid_input(message: impl Into<String>) -> Self {
        Self::new("invalid_input", message)
    }

    /// Map persistence errors to short, non-sensitive user-facing messages.
    pub fn from_persistence(error: PersistenceError) -> Self {
        match error {
            PersistenceError::InvalidInput(message) => {
                Self::new("invalid_input", message.to_string())
            }
            PersistenceError::NotFound(_) => Self::new(
                "not_found",
                "The requested project or scan no longer exists.",
            ),
            PersistenceError::InvalidTransition { .. } => {
                Self::new("invalid_state", "That scan has already finished.")
            }
            PersistenceError::UnsupportedSchema { .. } => Self::new(
                "database_error",
                "The local database was created by a newer version of GridLoom and cannot be opened safely.",
            ),
            PersistenceError::Sqlite(_)
            | PersistenceError::Configuration(_)
            | PersistenceError::InvalidReport(_)
            | PersistenceError::InvalidStoredData(_) => Self::new(
                "database_error",
                "The local database operation failed. The stored data may be damaged or the app data folder may not be writable.",
            ),
        }
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for AppError {}

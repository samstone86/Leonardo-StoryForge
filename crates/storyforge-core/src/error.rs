//! Error types for the `storyforge-core` library.

use std::path::{Path, PathBuf};

use leonardo_core::MediaError;

use crate::schema::ValidationReport;

/// Convenient result alias using [`StoryforgeError`].
pub type Result<T> = std::result::Result<T, StoryforgeError>;

/// Structured errors produced by `storyforge-core`.
#[derive(Debug, thiserror::Error)]
pub enum StoryforgeError {
    /// Filesystem I/O failure associated with a specific path.
    #[error("I/O error at '{}': {source}", path.display())]
    Io {
        /// Path that caused the I/O failure.
        path: PathBuf,
        /// Underlying OS I/O error.
        #[source]
        source: std::io::Error,
    },

    /// JSON serialization or deserialization failure.
    #[error("JSON error ({context}): {source}")]
    Json {
        /// Human-readable context describing what was being serialized or parsed.
        context: String,
        /// Underlying `serde_json` error.
        #[source]
        source: serde_json::Error,
    },

    /// Error propagated from `leonardo-core`.
    #[error(transparent)]
    Media(#[from] MediaError),

    /// Storyboard validation failed with one or more structured error issues.
    #[error("Storyboard validation failed with {} issue(s)", report.issues.len())]
    ValidationFailed {
        /// Full structured validation report.
        report: ValidationReport,
    },

    /// Required Whisper model could not be located on disk.
    #[error("Whisper model not found: {0}")]
    ModelNotFound(String),

    /// Requested target item (e.g. a named short) was not found.
    #[error("Not found: {0}")]
    NotFound(String),

    /// Invalid user or API argument.
    #[error("Invalid input: {0}")]
    InvalidInput(String),

    /// FFmpeg or rendering pipeline failure.
    #[error("Render failed: {0}")]
    RenderFailed(String),

    /// Operation was cooperatively cancelled.
    #[error("Operation cancelled")]
    Cancelled,
}

impl StoryforgeError {
    /// Constructs a [`StoryforgeError::Io`] from a path and `std::io::Error`.
    pub fn io(path: impl AsRef<Path>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.as_ref().to_path_buf(),
            source,
        }
    }

    /// Constructs a [`StoryforgeError::Json`] from a context description and `serde_json::Error`.
    pub fn json(context: impl Into<String>, source: serde_json::Error) -> Self {
        Self::Json {
            context: context.into(),
            source,
        }
    }

    /// Returns `true` if this error represents cooperative cancellation.
    pub fn is_cancelled(&self) -> bool {
        matches!(self, Self::Cancelled | Self::Media(MediaError::Cancelled))
    }
}

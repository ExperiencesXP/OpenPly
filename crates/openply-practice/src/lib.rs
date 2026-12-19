//! Practice training: curated endgames, exact tablebase judging, repertoire drills and progress.

pub mod conversion;
pub mod lessons;
pub mod maia;
pub mod repertoire;
pub mod session;
pub mod store;
pub mod strength;
pub mod tablebase;

#[derive(Debug, thiserror::Error)]
pub enum PracticeError {
    #[error("invalid input: {0}")]
    Invalid(String),
    #[error("tablebase: {0}")]
    Tablebase(String),
    #[error("archive: {0}")]
    Archive(#[from] rusqlite::Error),
    #[error("archive: {0}")]
    Core(#[from] openply_core::CoreError),
    #[error("data: {0}")]
    Json(#[from] serde_json::Error),
    #[error("grading: {0}")]
    Grading(String),
}

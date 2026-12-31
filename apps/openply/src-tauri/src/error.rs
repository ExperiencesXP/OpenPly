//! Errors the command surface returns. Tauri serializes the failure into the `invoke`
//! rejection, so every variant renders as one human-readable line the UI can show as-is.

use openply_analysis::GradeError;
use openply_core::CoreError;
use openply_engine::EngineError;
use openply_engine::trust::EngineFileError;
use openply_import::ImportError;
use openply_link::manifest::InstallError;
use serde::{Serialize, Serializer};

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("archive error: {0}")]
    Archive(String),
    #[error("game not found: {0}")]
    GameNotFound(String),
    #[error("game {0} has not been analysed yet")]
    NotAnalysed(String),
    #[error("settings: {0}")]
    Settings(String),
    #[error("engine: {0}")]
    Engine(String),
    #[error("import: {0}")]
    Import(String),
    /// A chess site gave no answer: already a sentence for the user.
    #[error("{0}")]
    Unreachable(String),
    #[error("Ply Link host: {0}")]
    Link(String),
    #[error("grading failed: {0}")]
    Grading(String),
    #[error("opening explorer: {0}")]
    Explorer(String),
    #[error("updater: {0}")]
    Update(String),
    #[error("invalid input: {0}")]
    Invalid(String),
    #[error("Coach AI: {0}")]
    CoachAi(String),
}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl From<CoreError> for AppError {
    fn from(error: CoreError) -> AppError {
        match error {
            CoreError::NotFound(id) => AppError::GameNotFound(id),
            CoreError::Invalid(reason) => AppError::Invalid(reason),
            other => AppError::Archive(other.to_string()),
        }
    }
}

impl From<EngineError> for AppError {
    fn from(error: EngineError) -> AppError {
        AppError::Engine(error.to_string())
    }
}

impl From<EngineFileError> for AppError {
    fn from(error: EngineFileError) -> AppError {
        match error {
            EngineFileError::Invalid(reason) => AppError::Invalid(reason),
            EngineFileError::Engine(reason) => AppError::Engine(reason),
            EngineFileError::Io(error) => error.into(),
        }
    }
}

impl From<ImportError> for AppError {
    fn from(error: ImportError) -> AppError {
        match error {
            ImportError::Unreachable(error) => AppError::Unreachable(error.to_string()),
            other => AppError::Import(other.to_string()),
        }
    }
}

impl From<GradeError> for AppError {
    fn from(error: GradeError) -> AppError {
        AppError::Grading(error.to_string())
    }
}

impl From<InstallError> for AppError {
    fn from(error: InstallError) -> AppError {
        AppError::Link(error.to_string())
    }
}

impl From<std::io::Error> for AppError {
    fn from(error: std::io::Error) -> AppError {
        AppError::Archive(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_game_reads_as_not_found() {
        let error = AppError::from(CoreError::NotFound("chesscom:1".into()));
        assert_eq!(error.to_string(), "game not found: chesscom:1");
    }

    #[test]
    fn every_error_serializes_to_one_string() {
        let json = serde_json::to_string(&AppError::NotAnalysed("lichess:abc".into())).unwrap();
        assert_eq!(json, "\"game lichess:abc has not been analysed yet\"");
    }

    #[test]
    fn a_site_that_cannot_be_reached_reads_as_a_plain_sentence() {
        let error = AppError::from(ImportError::Unreachable(openply_import::net::Unreachable {
            service: "Chess.com",
            reason: openply_import::net::Reason::Other,
            detail: "api.chess.com: client error (Connect)".into(),
        }));
        assert_eq!(
            error.to_string(),
            "Chess.com could not be reached. Try again in a few minutes."
        );
    }
}

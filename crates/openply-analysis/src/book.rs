//! Opening book: the CC0 `lichess-org/chess-openings` dataset (ECO, name, PGN), vendored under
//! `data/openings/` with its licence notice, compiled into a position -> opening map.

use openply_core::Opening;

pub struct OpeningBook {
    _private: (),
}

impl OpeningBook {
    /// The bundled book (built once, cached).
    pub fn bundled() -> &'static OpeningBook {
        unimplemented!("lane G")
    }

    /// Opening for a position (EPD key: first four FEN fields), if it is a named book position.
    pub fn lookup(&self, fen: &str) -> Option<&Opening> {
        let _ = fen;
        unimplemented!("lane G")
    }

    /// Whether the position after a move is still in the book.
    pub fn contains(&self, fen: &str) -> bool {
        self.lookup(fen).is_some()
    }
}

//! Opening-book maintenance for existing archives.
//!
//! Game imports classify from positions, but archives written before the embedded book existed
//! carry empty names (not necessarily NULL). A version on each record makes the upgrade lazy:
//! only missing or older classifications are recomputed when the desktop shell opens the archive.

use openply_analysis::book::{OPENING_BOOK_VERSION, OpeningBook};
use openply_core::archive::Archive;
use openply_core::{Opening, Result};

/// Reclassify games whose stored opening came from another book revision. Returns the number of
/// records changed, including unnamed positions the first time they receive a version marker.
pub fn recompute_openings(archive: &Archive) -> Result<usize> {
    let book = OpeningBook::bundled();
    let ids: Vec<_> = archive
        .list_games(&Default::default())?
        .into_iter()
        .map(|summary| summary.id)
        .collect();
    let mut changed = 0usize;
    for id in ids {
        let Some(game) = archive.get_game(&id)? else {
            continue;
        };
        if game
            .opening
            .as_ref()
            .and_then(|opening| opening.book_version.as_deref())
            == Some(OPENING_BOOK_VERSION)
        {
            continue;
        }
        let opening = book
            .classify(&game.initial_fen, &game.moves)
            .unwrap_or_else(|| {
                Opening::new(None, String::new(), Some(0))
                    .with_book_version(OPENING_BOOK_VERSION)
            });
        if archive.set_opening(&id, Some(opening))? {
            changed += 1;
        }
    }
    Ok(changed)
}

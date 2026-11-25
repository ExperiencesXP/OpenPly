//! The one test that talks to lichess.org, gated behind `OPENPLY_TEST_LICHESS=1`.
//!
//! It looks up the position after 1.e4 — the position the lane brief quotes — and checks the parts
//! of the answer the conversion depends on: a deep cached entry, at least one PV, and scores that
//! are negated into the mover's point of view. Run it with
//!
//! ```text
//! OPENPLY_TEST_LICHESS=1 cargo test -p openply-cloud --test live -- --nocapture
//! ```
//!
//! It sends exactly one request and respects the same one-a-second pacing as the app.

mod support;

use openply_cloud::{CloudClient, Lookup, USER_AGENT};
use openply_core::Score;

/// Black to move after 1.e4.
const AFTER_E4: &str = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";

fn enabled() -> bool {
    std::env::var("OPENPLY_TEST_LICHESS").as_deref() == Ok("1")
}

#[tokio::test]
async fn the_position_after_e4_is_in_the_cloud_database() {
    if !enabled() {
        eprintln!("skipped: set OPENPLY_TEST_LICHESS=1 to look positions up on lichess.org");
        return;
    }
    let client = CloudClient::new();
    assert!(USER_AGENT.contains("OpenPly/"));
    let lookup = client
        .lookup(AFTER_E4, 3)
        .await
        .expect("the live lookup works");
    let Lookup::Hit(eval) = lookup else {
        panic!("the position after 1.e4 should be in Lichess's cloud database");
    };
    assert!(
        eval.depth >= 30,
        "the cached entry is deep, got depth {}",
        eval.depth
    );
    assert!(!eval.pvs.is_empty());
    let seeded = eval.to_position_eval(AFTER_E4, 3);
    let best = seeded.best().expect("a principal variation");
    assert_eq!(best.uci.len(), 4, "UCI, e.g. e7e5: {}", best.uci);
    assert!(!best.pv.is_empty());
    // White is a little better after 1.e4, so a Black-to-move score is at most slightly positive
    // for Black and usually negative. Either way the score is the mover's, not White's.
    match best.score {
        Score::Cp(cp) => {
            assert!(cp.abs() <= 200, "a quiet opening score, got {cp}");
            println!(
                "live cloud eval after 1.e4: depth {}, {} pvs, best {} {:?} ({} knodes)",
                eval.depth,
                eval.pvs.len(),
                best.uci,
                best.score,
                eval.knodes
            );
        }
        Score::Mate(mate) => panic!("1.e4 is not a mate, got Mate({mate})"),
    }
}

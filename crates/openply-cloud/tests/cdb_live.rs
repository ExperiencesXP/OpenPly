//! One opt-in CDB contract probe. Normal tests never contact the provider.

use openply_cloud::{CdbClient, Lookup};
use openply_core::{Backend, Score};

const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

#[tokio::test]
async fn the_start_position_has_a_real_cdb_depth() {
    if std::env::var("OPENPLY_TEST_CDB").as_deref() != Ok("1") {
        eprintln!("skipped: set OPENPLY_TEST_CDB=1 to look up one position on chessdb.cn");
        return;
    }
    let client = CdbClient::new();
    let Lookup::Hit(eval) = client.lookup(START, 1).await.expect("live CDB querypv") else {
        panic!("CDB should know the start position");
    };
    assert!(
        eval.depth >= 20,
        "expected a deep cached entry, got {}",
        eval.depth
    );
    let converted = eval.to_position_eval(START, 1);
    assert_eq!(converted.source, Some(Backend::Cdb));
    let best = converted.best().expect("a principal variation");
    match best.score {
        Score::Cp(cp) => assert!(cp.abs() < 200, "quiet opening score: {cp}"),
        Score::Mate(mate) => panic!("the start position is not mate: {mate}"),
    }
    println!(
        "live CDB start position: depth {}, best {} {:?}",
        eval.depth, best.uci, best.score
    );
}

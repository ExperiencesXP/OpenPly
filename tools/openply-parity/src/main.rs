//! `openply-parity`: import chess.com-labelled games into a parity corpus, evaluate them with the
//! local engine and report OpenPly's agreement (spec/parity/README.md). Lane: parity-ingest.

#[tokio::main]
async fn main() {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    if let Err(error) = openply_parity::run(args).await {
        eprintln!("openply-parity: {error}");
        std::process::exit(1);
    }
}

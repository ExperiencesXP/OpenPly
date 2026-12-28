//! `openply-mcp`: speaks MCP on stdin/stdout. An MCP client starts it; stdout carries protocol
//! messages only, and the log goes to stderr.

use std::path::PathBuf;
use std::sync::Arc;

use openply_mcp::engine::Stockfish;
use openply_mcp::server::Server;
use rmcp::ServiceExt;
use tracing_subscriber::EnvFilter;

/// Path of the engine to use, for clients that set variables more easily than arguments.
const ENGINE_ENV: &str = "OPENPLY_ENGINE";

const USAGE: &str = "\
openply-mcp - annotates finished chess games for AI agents, over MCP on stdin/stdout

usage:
  openply-mcp [options]    started by an MCP client such as Claude Code, Claude Desktop or Codex

options:
  --library            also let the agent list and read the games in your OpenPly library (read-only)
  --engine <path>      the Stockfish to use (or set OPENPLY_ENGINE); default: the one OpenPly uses
  --threads <number>   engine threads; default: OpenPly's setting, else 2
  --version            the version
  --help               this text
";

#[derive(Debug, Default, PartialEq)]
struct Options {
    library: bool,
    engine: Option<PathBuf>,
    threads: Option<u16>,
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut options = Options::default();
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--library" => options.library = true,
            "--engine" => options.engine = Some(value()?.into()),
            "--threads" => {
                options.threads = Some(
                    value()?
                        .parse()
                        .ok()
                        .filter(|threads| *threads > 0)
                        .ok_or("--threads needs a number from 1")?,
                );
            }
            other => return Err(format!("unknown option {other}; see --help")),
        }
    }
    Ok(options)
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print!("{USAGE}");
        return;
    }
    if args.iter().any(|arg| arg == "--version") {
        println!("openply-mcp {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let options = parse(args.into_iter()).unwrap_or_else(|error| fail(&error));
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .with_env_filter(
            // The SDK logs whole messages below "warn"; games stay out of the log.
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,rmcp=warn")),
        )
        .init();

    let engine = options.engine.or_else(|| {
        std::env::var_os(ENGINE_ENV)
            .filter(|path| !path.is_empty())
            .map(Into::into)
    });
    let server = Server::new(
        openply_core::paths::default_data_dir(),
        options.library,
        Arc::new(Stockfish::new(engine, options.threads)),
    );
    let running = match server.serve(rmcp::transport::stdio()).await {
        Ok(running) => running,
        Err(error) => fail(&format!("the client did not start an MCP session: {error}")),
    };
    if let Err(error) = running.waiting().await {
        fail(&format!("the server stopped: {error}"));
    }
}

fn fail(message: &str) -> ! {
    eprintln!("openply-mcp: {message}");
    std::process::exit(1);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(args: &[&str]) -> Result<Options, String> {
        parse(args.iter().map(ToString::to_string))
    }

    #[test]
    fn the_library_is_off_unless_asked_for() {
        assert_eq!(options(&[]).unwrap(), Options::default());
        assert!(!options(&["--threads", "4"]).unwrap().library);
        assert!(options(&["--library"]).unwrap().library);
    }

    #[test]
    fn mistakes_in_the_options_are_named() {
        for (args, reason) in [
            (&["--libary"][..], "unknown option --libary"),
            (&["--engine"][..], "--engine needs a value"),
            (&["--threads", "0"][..], "from 1"),
        ] {
            let error = options(args).unwrap_err();
            assert!(error.contains(reason), "{error}");
        }
    }
}

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use crate::eval::{EvalOptions, eval_corpus};
use crate::import::import_corpus;
use crate::report::{render_report, report_corpus};

pub const USAGE: &str = "Usage:\n  openply-parity import INPUT_DIR --out CORPUS_ROOT [--force]\n  openply-parity eval CORPUS_ROOT [--depth N] [--multipv N] [--threads N] [--engine PATH] [--force]\n  openply-parity report CORPUS_ROOT [--csv FILE] [--json FILE]\n";

pub async fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), String> {
    let args = args.into_iter().collect::<Vec<_>>();
    if args.len() == 1 && is_help(&args[0]) {
        print!("{USAGE}");
        return Ok(());
    }
    let Some(command) = args.first().and_then(|arg| arg.to_str()) else {
        return Err(format!("missing subcommand\n{USAGE}"));
    };
    let rest = &args[1..];
    if rest.iter().any(|arg| is_help(arg)) {
        print!("{USAGE}");
        return Ok(());
    }
    match command {
        "import" => import_command(rest),
        "eval" => eval_command(rest).await,
        "report" => report_command(rest),
        _ => Err(format!("unknown subcommand {command:?}\n{USAGE}")),
    }
}

fn import_command(args: &[OsString]) -> Result<(), String> {
    let mut input = None;
    let mut out = None;
    let mut force = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].to_str() {
            Some("--force") => force = true,
            Some("--out") => {
                index += 1;
                out = Some(PathBuf::from(value(args, index, "--out")?));
            }
            Some(flag) if flag.starts_with("--") => {
                return Err(format!("unknown import option {flag}"));
            }
            _ if input.is_none() => input = Some(PathBuf::from(&args[index])),
            _ => return Err("import accepts exactly one INPUT_DIR".to_string()),
        }
        index += 1;
    }
    let input = input.ok_or_else(|| "import requires INPUT_DIR".to_string())?;
    let out = out.ok_or_else(|| "import requires --out CORPUS_ROOT".to_string())?;
    let summary = import_corpus(&input, &out, force)?;
    println!("game\tplies\tlabelled plies\twarnings");
    for row in &summary.rows {
        println!(
            "{}\t{}\t{}\t{}",
            row.game,
            row.plies,
            row.labelled_plies,
            row.warnings.len()
        );
        for warning in &row.warnings {
            println!("warning {}: {warning}", row.game);
        }
    }
    for warning in &summary.warnings {
        println!("warning: {warning}");
    }
    println!(
        "Imported {} game(s) to {}",
        summary.rows.len(),
        out.display()
    );
    Ok(())
}

async fn eval_command(args: &[OsString]) -> Result<(), String> {
    let mut root = None;
    let mut options = EvalOptions::default();
    let mut index = 0;
    while index < args.len() {
        match args[index].to_str() {
            Some("--force") => options.force = true,
            Some("--depth") => {
                index += 1;
                options.depth = Some(number(value(args, index, "--depth")?, "--depth")?);
            }
            Some("--multipv") => {
                index += 1;
                options.multipv = Some(number(value(args, index, "--multipv")?, "--multipv")?);
            }
            Some("--threads") => {
                index += 1;
                options.threads = number(value(args, index, "--threads")?, "--threads")?;
            }
            Some("--engine") => {
                index += 1;
                options.engine = Some(PathBuf::from(value(args, index, "--engine")?));
            }
            Some(flag) if flag.starts_with("--") => {
                return Err(format!("unknown eval option {flag}"));
            }
            _ if root.is_none() => root = Some(PathBuf::from(&args[index])),
            _ => return Err("eval accepts exactly one CORPUS_ROOT".to_string()),
        }
        index += 1;
    }
    let root = root.ok_or_else(|| "eval requires CORPUS_ROOT".to_string())?;
    let summary = eval_corpus(&root, &options).await?;
    for row in summary.rows {
        println!("eval-summary {}: {}", row.game, row.status);
    }
    Ok(())
}

fn report_command(args: &[OsString]) -> Result<(), String> {
    let mut root = None;
    let mut csv = None;
    let mut json = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].to_str() {
            Some("--csv") => {
                index += 1;
                csv = Some(PathBuf::from(value(args, index, "--csv")?));
            }
            Some("--json") => {
                index += 1;
                json = Some(PathBuf::from(value(args, index, "--json")?));
            }
            Some(flag) if flag.starts_with("--") => {
                return Err(format!("unknown report option {flag}"));
            }
            _ if root.is_none() => root = Some(PathBuf::from(&args[index])),
            _ => return Err("report accepts exactly one CORPUS_ROOT".to_string()),
        }
        index += 1;
    }
    let root = root.ok_or_else(|| "report requires CORPUS_ROOT".to_string())?;
    let report = report_corpus(&root, csv.as_deref(), json.as_deref())?;
    print!("{}", render_report(&report));
    Ok(())
}

fn value(args: &[OsString], index: usize, flag: &str) -> Result<OsString, String> {
    args.get(index)
        .cloned()
        .ok_or_else(|| format!("{flag} requires a value"))
}

fn number<T: std::str::FromStr>(value: OsString, flag: &str) -> Result<T, String> {
    value
        .to_str()
        .ok_or_else(|| format!("{flag} must be an integer"))?
        .parse()
        .map_err(|_| format!("{flag} must be an integer"))
}

fn is_help(arg: &OsStr) -> bool {
    arg == "--help" || arg == "-h" || arg == "help"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rejects_more_than_two_engine_threads_before_touching_a_corpus() {
        let args = ["eval", "does-not-exist", "--threads", "3"]
            .into_iter()
            .map(OsString::from)
            .collect::<Vec<_>>();
        let error = run(args).await.expect_err("thread cap");
        assert!(error.contains("--threads must be 1 or 2"), "{error}");
    }

    #[test]
    fn unknown_options_are_rejected() {
        let args = ["report", "corpus", "--unknown"]
            .into_iter()
            .map(OsString::from)
            .collect::<Vec<_>>();
        let error = report_command(&args[1..]).expect_err("unknown option");
        assert!(error.contains("unknown report option"), "{error}");
    }
}

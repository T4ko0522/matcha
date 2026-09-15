use std::io::{self, BufRead, Write};
use std::path::PathBuf;

use anyhow::Context;
use warabi_reranker_cli::{WarabiScorer, process_line};

fn main() -> anyhow::Result<()> {
    let model_dir = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .context("usage: warabi-reranker-cli MODEL_DIR")?;
    let scorer = WarabiScorer::load(&model_dir)?;
    let stdin = io::stdin();
    let mut stdout = io::BufWriter::new(io::stdout().lock());
    for line in stdin.lock().lines() {
        let line = line.context("failed to read score request")?;
        if line.trim().is_empty() {
            continue;
        }
        writeln!(stdout, "{}", process_line(&line, &scorer)?)?;
        stdout.flush()?;
    }
    Ok(())
}

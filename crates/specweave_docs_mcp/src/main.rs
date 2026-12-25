//! `specweave-docs-mcp --index <path>`: serves the documentation index of SpecWeave over MCP,
//! one JSON-RPC message per line on stdin and stdout. Diagnostics go to stderr, since stdout
//! belongs to the protocol. `docs_extract` uses the local reranker from the `models` folder
//! next to the index, when SpecWeave has downloaded it.

use std::{
    io::{BufRead as _, Write as _},
    path::PathBuf,
};

use anyhow::{Context as _, Result, bail};
use specweave_docs::{Index, rerank::models_directory};
use specweave_docs_mcp::Server;

fn main() -> Result<()> {
    let index_path = index_path(std::env::args().skip(1))?;
    let index = Index::open(&index_path)
        .with_context(|| format!("opening the documentation index {}", index_path.display()))?;
    let server = Server::new(index, models_directory(&index_path));

    let stdin = std::io::stdin().lock();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lines() {
        let line = line.context("reading stdin")?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(response) = server.handle(&line) {
            serde_json::to_writer(&mut stdout, &response).context("writing stdout")?;
            stdout.write_all(b"\n").context("writing stdout")?;
            stdout.flush().context("writing stdout")?;
        }
    }
    Ok(())
}

fn index_path(mut arguments: impl Iterator<Item = String>) -> Result<PathBuf> {
    match (
        arguments.next().as_deref(),
        arguments.next(),
        arguments.next(),
    ) {
        (Some("--index"), Some(path), None) => Ok(PathBuf::from(path)),
        _ => bail!("usage: specweave-docs-mcp --index <path of the SpecWeave documentation index>"),
    }
}

//! `specweave-docs-mcp --index <path> [--refs <path> | --refs-all <path>]...`: serves the
//! documentation index of SpecWeave, and the indexes of its code libraries, over MCP, one
//! JSON-RPC message per line on stdin and stdout. Of a library given with `--refs` only the
//! permissive code is served, of one given with `--refs-all` all of it: SpecWeave chooses by the
//! role of the agent that starts the server. Diagnostics go to stderr, since stdout belongs to the protocol.
//! `docs_extract` uses the local models from the `models` folder next to the index, when
//! SpecWeave has downloaded it.

use std::{
    io::{BufRead as _, Write as _},
    path::PathBuf,
};

use anyhow::{Context as _, Result, bail};
use specweave_docs::{
    Index,
    llm::models_directory,
    refs::{CodeIndex, LicenseClass},
};
use specweave_docs_mcp::Server;

fn main() -> Result<()> {
    let (index_path, refs_paths) = arguments(std::env::args().skip(1))?;
    let index = Index::open(&index_path)
        .with_context(|| format!("opening the documentation index {}", index_path.display()))?;
    let refs = refs_paths
        .iter()
        .map(|(path, class)| {
            CodeIndex::open(path)
                .map(|index| (index, *class))
                .with_context(|| format!("opening the code index {}", path.display()))
        })
        .collect::<Result<Vec<_>>>()?;
    let server = Server::new(index, models_directory(&index_path)).with_code_indexes(refs);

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

const USAGE: &str = "usage: specweave-docs-mcp --index <path of the SpecWeave documentation index> [--refs <path of a code index, permissive code only> | --refs-all <path of a code index, all its code>]...";

/// The code indexes of the command line, each with the class of code it may serve.
type CodeIndexPaths = Vec<(PathBuf, LicenseClass)>;

/// The documentation index and the code indexes named on the command line.
fn arguments(mut arguments: impl Iterator<Item = String>) -> Result<(PathBuf, CodeIndexPaths)> {
    let index = match (arguments.next().as_deref(), arguments.next()) {
        (Some("--index"), Some(path)) => PathBuf::from(path),
        _ => bail!(USAGE),
    };
    let mut refs = Vec::new();
    while let Some(flag) = arguments.next() {
        match (flag.as_str(), arguments.next()) {
            ("--refs", Some(path)) => refs.push((PathBuf::from(path), LicenseClass::Permissive)),
            ("--refs-all", Some(path)) => refs.push((PathBuf::from(path), LicenseClass::Copyleft)),
            _ => bail!(USAGE),
        }
    }
    Ok((index, refs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn parse(line: &str) -> Result<(PathBuf, CodeIndexPaths)> {
        arguments(line.split_whitespace().map(str::to_string))
    }

    #[test]
    fn reads_the_documentation_index_and_the_code_indexes() {
        assert_eq!(
            parse("--index docs.db").expect("arguments"),
            (PathBuf::from("docs.db"), vec![])
        );
        assert_eq!(
            parse("--index docs.db --refs a.db --refs-all b.db").expect("arguments"),
            (
                PathBuf::from("docs.db"),
                vec![
                    (PathBuf::from("a.db"), LicenseClass::Permissive),
                    (PathBuf::from("b.db"), LicenseClass::Copyleft),
                ]
            )
        );
        for wrong in [
            "",
            "--refs a.db",
            "--index",
            "--index docs.db --refs",
            "--index docs.db --refs-all",
            "--index docs.db x y",
        ] {
            assert!(parse(wrong).is_err(), "{wrong:?}");
        }
    }
}

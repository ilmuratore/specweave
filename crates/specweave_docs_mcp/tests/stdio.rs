use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};

use serde_json::{Value, json};

fn exchange(stdin: &mut impl Write, stdout: &mut impl BufRead, message: Value) -> Value {
    writeln!(stdin, "{message}").expect("writing request");
    let mut line = String::new();
    stdout.read_line(&mut line).expect("reading response");
    serde_json::from_str(&line).expect("response is JSON")
}
use specweave_docs::{Index, Library};

#[test]
#[allow(clippy::disallowed_methods, reason = "the test starts the server binary itself")]
fn serves_the_index_over_stdio() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let root = directory.path().join("library");
    std::fs::create_dir_all(root.join("torven/docs")).expect("mirror");
    std::fs::write(
        root.join("catalog.json"),
        r#"{"schema": 1, "documents": []}"#,
    )
    .expect("catalog");
    std::fs::write(
        root.join("torven/SOURCE.json"),
        r#"{"commit": "b751f918c5aa94267231620208e5ab920bd3822c", "date": "2026-12-24"}"#,
    )
    .expect("source");
    std::fs::write(
        root.join("torven/docs/INDEX.md"),
        "# Indice\n\nLa biblioteca di Torven.\n",
    )
    .expect("document");
    let index_path = directory.path().join("index.db");
    {
        let index = Index::open(&index_path).expect("index");
        let library = Library::load(&root).expect("library");
        index
            .update(&library, None, &|| false, &mut |_| {})
            .expect("update");
    }

    let mut child = Command::new(env!("CARGO_BIN_EXE_specweave-docs-mcp"))
        .arg("--index")
        .arg(&index_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("starting the server");
    let mut stdin = child.stdin.take().expect("stdin");
    let mut stdout = BufReader::new(child.stdout.take().expect("stdout"));
    let initialize = exchange(
        &mut stdin,
        &mut stdout,
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } }
        }),
    );
    assert_eq!(initialize["result"]["serverInfo"]["name"], "specweave-docs");
    writeln!(
        stdin,
        r#"{{"jsonrpc": "2.0", "method": "notifications/initialized"}}"#
    )
    .expect("writing notification");

    let search = exchange(
        &mut stdin,
        &mut stdout,
        json!({
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": { "name": "docs_search", "arguments": { "query": "biblioteca" } }
        }),
    );
    assert_eq!(
        search["id"], 2,
        "the notification produced no response line"
    );
    let text = search["result"]["content"][0]["text"]
        .as_str()
        .expect("text");
    assert!(text.starts_with("1. `docs/INDEX.md` §Indice (torven b751f91)"));

    drop(stdin);
    let status = child.wait().expect("waiting for the server");
    assert!(
        status.success(),
        "the server exits cleanly when stdin closes"
    );
}

#[test]
#[allow(clippy::disallowed_methods, reason = "the test starts the server binary itself")]
fn rejects_missing_arguments() {
    let output = Command::new(env!("CARGO_BIN_EXE_specweave-docs-mcp"))
        .output()
        .expect("running the server");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("usage: specweave-docs-mcp --index"));
}

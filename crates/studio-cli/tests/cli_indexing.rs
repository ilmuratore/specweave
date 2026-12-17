use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

struct Sandbox(PathBuf);

impl Sandbox {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!("specweave-cli-test-{nonce}"));
        fs::create_dir_all(&path).expect("create test sandbox");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_specweave"))
}

#[test]
fn clean_cli_initializes_indexes_searches_and_verifies_synthetic_library() {
    let sandbox = Sandbox::new();
    let library = sandbox.path().join("library");
    fs::create_dir_all(&library).expect("create synthetic library");
    fs::write(
        library.join("fixture.md"),
        "# Synthetic fixture\nINVLPGB and x2APIC reference text.\n",
    )
    .expect("write synthetic document");
    let database = sandbox.path().join("studio.sqlite3");
    let cache = sandbox.path().join("cache.json");

    let init = cli()
        .args(["--database"])
        .arg(&database)
        .arg("init")
        .output()
        .expect("run init");
    assert!(
        init.status.success(),
        "{}",
        String::from_utf8_lossy(&init.stderr)
    );

    let index = cli()
        .arg("--database")
        .arg(&database)
        .arg("index")
        .arg(&library)
        .arg("--library")
        .arg("synthetic-library")
        .arg("--cache")
        .arg(&cache)
        .output()
        .expect("run index");
    assert!(
        index.status.success(),
        "{}",
        String::from_utf8_lossy(&index.stderr)
    );
    let index_json = String::from_utf8(index.stdout).expect("index JSON is UTF-8");
    assert!(
        index_json.contains("\"indexed\": 1") && index_json.contains("\"failures\": []"),
        "{index_json}"
    );

    let search = cli()
        .arg("--database")
        .arg(&database)
        .args(["studio-search", "INVLPGB", "--json"])
        .output()
        .expect("run search");
    assert!(
        search.status.success(),
        "{}",
        String::from_utf8_lossy(&search.stderr)
    );
    let search_json = String::from_utf8(search.stdout).expect("search JSON is UTF-8");
    assert!(search_json.contains("fixture.md"), "{search_json}");
    assert!(search_json.contains("INVLPGB"), "{search_json}");

    let verify = cli()
        .arg("--database")
        .arg(&database)
        .args(["studio-verify", "--json"])
        .output()
        .expect("run verification");
    assert!(
        verify.status.success(),
        "{}",
        String::from_utf8_lossy(&verify.stderr)
    );
    let verify_json = String::from_utf8(verify.stdout).expect("verification JSON is UTF-8");
    assert!(
        verify_json.contains("\"integrity_check\": \"ok\""),
        "{verify_json}"
    );
    assert!(
        verify_json.contains("\"foreign_key_violations\": 0"),
        "{verify_json}"
    );
}

#[test]
fn validate_manifest_cli_reports_a_synthetic_file_without_database_access() {
    let sandbox = Sandbox::new();
    let library = sandbox.path().join("library");
    fs::create_dir_all(&library).expect("create synthetic library");
    fs::write(library.join("guide.txt"), b"abc").expect("write synthetic document");
    let manifest = sandbox.path().join("manifest.json");
    fs::write(
        &manifest,
        serde_json::json!({
            "schema_version": 1,
            "release": {
                "id": "fixture-release",
                "title": "Synthetic release",
                "published": null,
                "notes": {
                    "added_document_ids": ["fixture-guide"],
                    "updated_document_ids": [],
                    "removed_document_ids": [],
                    "replaced_document_ids": [],
                    "summary": null
                },
                "entries": [{
                    "id": "fixture-guide",
                    "title": "Synthetic guide",
                    "producer": "Fixture producer",
                    "category": "Fixture",
                    "family": null,
                    "architecture": null,
                    "version": null,
                    "revision": "1",
                    "published": null,
                    "file_name": "guide.txt",
                    "relative_path": "guide.txt",
                    "sha256": "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
                    "publication_url": null,
                    "license": null,
                    "restrictions": null,
                    "state": "added",
                    "replaces": [],
                    "previous_entry_ids": []
                }],
                "code_repositories": [],
                "distribution": {
                    "full_package_url": null,
                    "incremental_package_urls": []
                }
            }
        })
        .to_string(),
    )
    .expect("write synthetic manifest");

    let result = cli()
        .arg("validate-manifest")
        .arg("--manifest")
        .arg(manifest)
        .arg("--root")
        .arg(library)
        .arg("--json")
        .output()
        .expect("run manifest validator");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).expect("JSON report");
    assert_eq!(report["valid_and_current"][0], "fixture-guide");
    assert!(String::from_utf8_lossy(&result.stdout).contains("does not authenticate the producer"));
}

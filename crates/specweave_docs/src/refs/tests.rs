use super::*;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use tempfile::TempDir;

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const OTHER_COMMIT: &str = "89abcdef0123456789abcdef0123456789abcdef";

fn entry(id: &str, license: &str, class: &str) -> Value {
    json!({
        "id": id,
        "project": "Example",
        "url": "https://example.org/example.git",
        "commit": COMMIT,
        "paths": ["drivers/bus"],
        "license": license,
        "class": class,
    })
}

fn library(entries: Vec<Value>) -> TempDir {
    let directory = TempDir::new().expect("temporary directory");
    write(
        &directory,
        "catalog.json",
        &json!({"schema": 1, "kind": "code", "name": "refs", "entries": entries}).to_string(),
    );
    directory
}

fn write(directory: &TempDir, relative: &str, text: &str) {
    let path = directory.path().join(relative);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("creating folders");
    std::fs::write(path, text).expect("writing file");
}

fn reasons(library: &CodeLibrary) -> Vec<(String, String)> {
    library
        .rejected()
        .iter()
        .map(|rejected| (rejected.id.clone(), rejected.reason.clone()))
        .collect()
}

#[test]
fn license_expressions_have_a_class() {
    let permissive = Some(LicenseClass::Permissive);
    let copyleft = Some(LicenseClass::Copyleft);
    assert_eq!(license_class("MIT"), permissive);
    assert_eq!(license_class("bsd-2-clause-patent"), permissive);
    assert_eq!(license_class("GPL-2.0"), copyleft);
    assert_eq!(license_class("GPL-2.0+"), copyleft);
    assert_eq!(license_class("MPL-2.0"), copyleft);
    assert_eq!(license_class("GPL-2.0 OR MIT"), permissive);
    assert_eq!(license_class("(GPL-2.0+ or BSD-3-Clause)"), permissive);
    assert_eq!(license_class("MIT AND GPL-2.0-only"), copyleft);
    assert_eq!(license_class("Apache-2.0 AND MIT"), permissive);
    assert_eq!(license_class("GPL-2.0 WITH Linux-syscall-note"), copyleft);
    assert_eq!(
        license_class("(GPL-2.0 WITH Linux-syscall-note) OR Linux-OpenIB"),
        permissive
    );
    assert_eq!(license_class("MIT OR (GPL-2.0 AND LGPL-2.1)"), permissive);
    assert_eq!(license_class("GPL-2.0 AND (MIT OR BSD-3-Clause)"), copyleft);
}

#[test]
fn unknown_or_malformed_expressions_have_no_class() {
    for expression in [
        "",
        "Proprietary",
        "MIT OR Proprietary",
        "MIT OR",
        "OR MIT",
        "(MIT",
        "MIT)",
        "MIT WITH",
        "MIT MIT",
        "MIT WITH (",
    ] {
        assert_eq!(license_class(expression), None, "{expression:?}");
    }
}

#[test]
fn a_valid_catalog_lists_its_entries() {
    let directory = library(vec![
        entry("edk2-xhci", "BSD-2-Clause-Patent", "permissive"),
        // A permissive license may be declared copyleft: it is stricter.
        entry("strict", "MIT", "copyleft"),
        entry("linux-usb", "GPL-2.0-only", "copyleft"),
    ]);
    let library = CodeLibrary::load(directory.path()).expect("loading");
    assert_eq!(library.name(), "refs");
    assert_eq!(library.rejected(), &[]);
    assert_eq!(
        library
            .entries()
            .iter()
            .map(|entry| (entry.id.as_str(), entry.class))
            .collect::<Vec<_>>(),
        vec![
            ("edk2-xhci", LicenseClass::Permissive),
            ("strict", LicenseClass::Copyleft),
            ("linux-usb", LicenseClass::Copyleft),
        ]
    );
    assert_eq!(
        library.entry_dir(&library.entries()[0]),
        directory.path().join("sources").join("edk2-xhci")
    );
}

#[test]
fn entries_that_cannot_be_indexed_are_rejected_with_the_reason() {
    let mut no_class = entry("no-class", "MIT", "permissive");
    no_class.as_object_mut().expect("object").remove("class");
    let mut short_commit = entry("short-commit", "MIT", "permissive");
    short_commit["commit"] = json!("0123456");
    let mut upper_commit = entry("upper-commit", "MIT", "permissive");
    upper_commit["commit"] = json!(COMMIT.to_ascii_uppercase());
    let mut absolute = entry("absolute", "MIT", "permissive");
    absolute["paths"] = json!(["/etc"]);
    let mut outside = entry("outside", "MIT", "permissive");
    outside["paths"] = json!(["drivers/../.."]);
    let mut twice = entry("twice", "MIT", "permissive");
    twice["paths"] = json!(["a", "a"]);
    let mut no_paths = entry("no-paths", "MIT", "permissive");
    no_paths["paths"] = json!([]);
    let mut plain_http = entry("plain-http", "MIT", "permissive");
    plain_http["url"] = json!("http://example.org/example.git");

    let directory = library(vec![
        no_class,
        entry("unknown", "Proprietary", "permissive"),
        entry("gpl-as-permissive", "GPL-2.0", "permissive"),
        entry("bad-class", "MIT", "public-domain"),
        short_commit,
        upper_commit,
        absolute,
        outside,
        twice,
        no_paths,
        plain_http,
        entry("Upper", "MIT", "permissive"),
        entry("ok", "MIT", "permissive"),
    ]);
    let library = CodeLibrary::load(directory.path()).expect("loading");
    assert_eq!(
        library
            .entries()
            .iter()
            .map(|entry| entry.id.as_str())
            .collect::<Vec<_>>(),
        vec!["ok"]
    );
    let reasons = reasons(&library);
    let reason_of = |id: &str| {
        reasons
            .iter()
            .find(|(rejected, _)| rejected == id)
            .map(|(_, reason)| reason.as_str())
            .unwrap_or_else(|| panic!("{id} not rejected"))
    };
    assert_eq!(reasons.len(), 12);
    assert_eq!(reason_of("no-class"), "no license class");
    assert_eq!(
        reason_of("unknown"),
        "license Proprietary is not recognized"
    );
    assert_eq!(
        reason_of("gpl-as-permissive"),
        "class permissive, but license GPL-2.0 is copyleft"
    );
    assert!(reason_of("bad-class").starts_with("class public-domain"));
    assert!(reason_of("short-commit").starts_with("commit 0123456 "));
    assert!(reason_of("upper-commit").contains("40 lowercase"));
    assert!(reason_of("absolute").starts_with("path /etc "));
    assert!(reason_of("outside").starts_with("path drivers/../.. "));
    assert_eq!(reason_of("twice"), "path a is listed twice");
    assert_eq!(reason_of("no-paths"), "no paths");
    assert!(reason_of("plain-http").starts_with("url http://"));
    assert!(reason_of("Upper").starts_with("id \"Upper\""));
}

#[test]
fn a_malformed_catalog_is_an_error() {
    let duplicate = library(vec![
        entry("same", "MIT", "permissive"),
        entry("same", "GPL-2.0", "copyleft"),
    ]);
    let error = CodeLibrary::load(duplicate.path()).expect_err("duplicate id");
    assert!(error.to_string().contains("duplicate id same"), "{error}");

    let not_code = TempDir::new().expect("temporary directory");
    write(
        &not_code,
        "catalog.json",
        &json!({"schema": 1, "name": "docs", "entries": []}).to_string(),
    );
    let error = CodeLibrary::load(not_code.path()).expect_err("no kind");
    assert!(error.to_string().contains("not a code library"), "{error}");

    let old_schema = TempDir::new().expect("temporary directory");
    write(
        &old_schema,
        "catalog.json",
        &json!({"schema": 2, "kind": "code", "name": "refs", "entries": []}).to_string(),
    );
    let error = CodeLibrary::load(old_schema.path()).expect_err("schema");
    assert!(error.to_string().contains("schema 2"), "{error}");
}

#[test]
fn a_code_catalog_is_not_a_documentation_library() {
    let directory = library(vec![entry("ok", "MIT", "permissive")]);
    let error = crate::Library::load(directory.path()).expect_err("code catalog");
    assert!(error.to_string().contains("of kind \"code\""), "{error}");
}

/// Writes the copy of `id` as `script/sync-refs` leaves it: detached at `commit`.
fn download(directory: &TempDir, id: &str, commit: &str, files: &[(&str, &str)]) {
    write(
        directory,
        &format!("sources/{id}/.git/HEAD"),
        &format!("{commit}\n"),
    );
    for (path, text) in files {
        write(directory, &format!("sources/{id}/{path}"), text);
    }
}

#[test]
fn checking_a_copy_reports_what_is_wrong() {
    let directory = library(vec![
        entry("missing", "MIT", "permissive"),
        entry("stale", "MIT", "permissive"),
        entry("mixed", "BSD-2-Clause", "permissive"),
        entry("gpl", "GPL-2.0-only", "copyleft"),
    ]);
    download(&directory, "stale", OTHER_COMMIT, &[]);
    download(
        &directory,
        "mixed",
        COMMIT,
        &[
            ("drivers/bus/plain.c", "int plain;\n"),
            (
                "drivers/bus/bsd.c",
                "/* SPDX-License-Identifier: BSD-2-Clause */\nint bsd;\n",
            ),
            (
                "drivers/bus/dual.c",
                "// SPDX-License-Identifier: GPL-2.0 OR MIT\nint dual;\n",
            ),
            (
                "drivers/bus/gpl.c",
                "// SPDX-License-Identifier: GPL-2.0-only\nint gpl;\n",
            ),
            (
                "drivers/bus/odd.c",
                "# SPDX-License-Identifier: Custom-License\n",
            ),
            // Git internals of the copy are not part of the entry.
            (
                "drivers/bus/.git/notes",
                "SPDX-License-Identifier: GPL-2.0\n",
            ),
        ],
    );
    download(
        &directory,
        "gpl",
        COMMIT,
        &[(
            "drivers/bus/core.c",
            "// SPDX-License-Identifier: GPL-2.0-only\n",
        )],
    );
    let library = CodeLibrary::load(directory.path()).expect("loading");
    let check = |id: &str| {
        let entry = library
            .entries()
            .iter()
            .find(|entry| entry.id == id)
            .expect("entry");
        library.check(entry).expect("checking")
    };

    assert_eq!(check("missing").problems, vec![EntryProblem::NotDownloaded]);
    assert_eq!(
        check("stale").problems,
        vec![
            EntryProblem::WrongCommit {
                expected: COMMIT.to_string(),
                actual: OTHER_COMMIT.to_string(),
            },
            EntryProblem::PathMissing("drivers/bus".to_string()),
        ]
    );
    assert_eq!(
        check("mixed"),
        EntryCheck {
            files: 5,
            tagged: 4,
            problems: vec![
                EntryProblem::FileLicense {
                    path: "drivers/bus/gpl.c".to_string(),
                    license: "GPL-2.0-only".to_string(),
                },
                EntryProblem::FileLicense {
                    path: "drivers/bus/odd.c".to_string(),
                    license: "Custom-License".to_string(),
                },
            ],
        }
    );
    // In a copyleft entry nothing is hidden from the roles that may read it, so file licenses
    // are not problems.
    assert_eq!(
        check("gpl"),
        EntryCheck {
            files: 1,
            tagged: 1,
            problems: vec![],
        }
    );
}

#[test]
fn a_copy_in_a_git_worktree_is_found_through_its_gitdir_file() {
    let directory = library(vec![entry("worktree", "MIT", "permissive")]);
    write(
        &directory,
        "sources/worktree/.git",
        "gitdir: ../../git-dirs/worktree\n",
    );
    write(&directory, "git-dirs/worktree/HEAD", &format!("{COMMIT}\n"));
    write(&directory, "sources/worktree/drivers/bus/a.c", "int a;\n");
    let library = CodeLibrary::load(directory.path()).expect("loading");
    let check = library.check(&library.entries()[0]).expect("checking");
    assert_eq!(check.problems, vec![]);
    assert_eq!(check.files, 1);
}

use super::*;
use crate::{refs::CodeLibrary, tools};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use tempfile::TempDir;

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const NEW_COMMIT: &str = "89abcdef0123456789abcdef0123456789abcdef";

const XHCI_C: &str = "\
// SPDX-License-Identifier: BSD-2-Clause
#include \"xhci.h\"

/* Allocates the command ring of the controller. */
int
xhci_ring_alloc(struct xhci_ring *ring)
{
    ring->cycle = 1;
    return 0;
}

EFI_STATUS
XhcCreateUsbHc(void)
{
    return xhci_ring_alloc(0);
}
";

const GPL_C: &str = "\
// SPDX-License-Identifier: GPL-2.0-only
int xhci_ring_alloc_gpl(void) { return 0; }
";

fn entry(id: &str, license: &str, class: &str, paths: &[&str]) -> Value {
    json!({
        "id": id,
        "project": format!("Project {id}"),
        "url": "https://example.org/example.git",
        "commit": COMMIT,
        "paths": paths,
        "license": license,
        "class": class,
    })
}

struct TestLibrary {
    directory: TempDir,
}

impl TestLibrary {
    fn new(entries: Vec<Value>) -> Self {
        let library = Self {
            directory: TempDir::new().expect("temporary directory"),
        };
        library.catalog(entries);
        library
    }

    fn catalog(&self, entries: Vec<Value>) {
        self.write(
            "catalog.json",
            json!({"schema": 1, "kind": "code", "name": "refs", "entries": entries})
                .to_string()
                .as_bytes(),
        );
    }

    fn write(&self, relative: &str, bytes: &[u8]) {
        let path = self.directory.path().join(relative);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("creating folders");
        std::fs::write(path, bytes).expect("writing file");
    }

    /// The copy of `id` as `script/sync-refs` leaves it.
    fn download(&self, id: &str, commit: &str, files: &[(&str, &str)]) {
        self.write(
            &format!("sources/{id}/.git/HEAD"),
            format!("{commit}\n").as_bytes(),
        );
        for (path, text) in files {
            self.write(&format!("sources/{id}/{path}"), text.as_bytes());
        }
    }

    fn load(&self) -> CodeLibrary {
        CodeLibrary::load(self.directory.path()).expect("loading the library")
    }
}

fn update(index: &CodeIndex, library: &CodeLibrary) -> CodeUpdateReport {
    index
        .update(library, &|| false, &mut |_| {})
        .expect("updating the index")
}

fn search(index: &CodeIndex, text: &str, max_class: LicenseClass) -> Vec<(String, Option<String>)> {
    index
        .search(&CodeQuery {
            text: text.to_string(),
            entry: None,
            max_class,
            limit: 10,
            any_word: false,
        })
        .expect("searching")
        .into_iter()
        .map(|hit| (hit.entry, hit.name))
        .collect()
}

/// A permissive entry with one copyleft file, and a copyleft entry.
fn mixed_library() -> TestLibrary {
    let library = TestLibrary::new(vec![
        entry("bsd-xhci", "BSD-2-Clause", "permissive", &["usb"]),
        entry("gpl-xhci", "GPL-2.0-only", "copyleft", &["drivers/usb"]),
    ]);
    library.download(
        "bsd-xhci",
        COMMIT,
        &[("usb/xhci.c", XHCI_C), ("usb/contrib/gpl.c", GPL_C)],
    );
    library.download("gpl-xhci", COMMIT, &[("drivers/usb/core.c", GPL_C)]);
    library
}

#[test]
fn entries_are_indexed_once_and_found_by_name_words_and_text() {
    let library = mixed_library();
    let code = library.load();
    let index = CodeIndex::open_in_memory().expect("index");
    assert_eq!(
        update(&index, &code),
        CodeUpdateReport {
            indexed: 2,
            ..Default::default()
        }
    );
    let status = index.status().expect("status");
    assert_eq!(
        (status.entries, status.files, status.problems.len()),
        (2, 3, 0)
    );
    assert_eq!(
        update(&index, &code),
        CodeUpdateReport {
            unchanged: 2,
            ..Default::default()
        }
    );

    let copyleft = LicenseClass::Copyleft;
    // By name: the function itself comes before the one that calls it.
    let by_name = search(&index, "xhci_ring_alloc", copyleft);
    assert_eq!(
        by_name.first(),
        Some(&("bsd-xhci".to_string(), Some("xhci_ring_alloc".to_string())))
    );
    // By the words of a camel case name, and by the words of a comment.
    assert_eq!(
        search(&index, "create usb", copyleft),
        vec![("bsd-xhci".to_string(), Some("XhcCreateUsbHc".to_string()))]
    );
    assert_eq!(
        search(&index, "command ring controller", copyleft),
        vec![("bsd-xhci".to_string(), Some("xhci_ring_alloc".to_string()))]
    );

    let hit = index
        .search(&CodeQuery {
            text: "XhcCreateUsbHc".to_string(),
            entry: Some("bsd-xhci".to_string()),
            max_class: copyleft,
            limit: 5,
            any_word: false,
        })
        .expect("searching")
        .remove(0);
    assert_eq!(
        hit.citation(),
        format!("bsd-xhci@{COMMIT}:usb/xhci.c:12-16")
    );
    assert_eq!(
        (hit.kind.as_str(), hit.class),
        ("function", LicenseClass::Permissive)
    );
    assert!(hit.snippet.contains('\u{2}'), "{}", hit.snippet);
}

#[test]
fn readers_limited_to_permissive_code_never_see_copyleft_files() {
    let library = mixed_library();
    let index = CodeIndex::open_in_memory().expect("index");
    update(&index, &library.load());

    let permissive = LicenseClass::Permissive;
    // The copyleft entry, and the copyleft file of the permissive entry, are both hidden.
    assert_eq!(search(&index, "xhci_ring_alloc_gpl", permissive), vec![]);
    assert_eq!(
        search(&index, "xhci_ring_alloc_gpl", LicenseClass::Copyleft).len(),
        2
    );
    assert_eq!(
        index
            .read("bsd-xhci", "usb/contrib/gpl.c", 1, None, permissive)
            .expect("reading"),
        None
    );
    assert_eq!(
        index
            .read("gpl-xhci", "drivers/usb/core.c", 1, None, permissive)
            .expect("reading"),
        None
    );
    // The tools say the same for a hidden file as for one that does not exist.
    let hidden = tools::refs_read(
        &[(&index, permissive)],
        "gpl-xhci",
        "drivers/usb/core.c",
        1,
        None,
    )
    .expect_err("hidden");
    let missing = tools::refs_read(
        &[(&index, permissive)],
        "gpl-xhci",
        "drivers/usb/none.c",
        1,
        None,
    )
    .expect_err("missing");
    assert_eq!(
        hidden.to_string().replace("core.c", "X"),
        missing.to_string().replace("none.c", "X")
    );
    let listing = tools::refs_search(&[(&index, permissive)], "xhci_ring_alloc_gpl", None, None)
        .expect("searching");
    assert_eq!(listing, "No code for “xhci_ring_alloc_gpl”.");
}

#[test]
fn reading_returns_the_piece_of_a_line_or_the_lines_asked() {
    let library = mixed_library();
    let index = CodeIndex::open_in_memory().expect("index");
    update(&index, &library.load());

    let piece = index
        .read("bsd-xhci", "usb/xhci.c", 8, None, LicenseClass::Permissive)
        .expect("reading")
        .expect("indexed");
    // A line inside a function gives the whole function, with the comment before it.
    assert_eq!((piece.start_line, piece.end_line, piece.lines), (4, 10, 16));
    assert_eq!(
        piece.enclosing,
        Some((
            "function".to_string(),
            Some("xhci_ring_alloc".to_string()),
            4,
            10
        ))
    );
    assert!(
        piece
            .text
            .starts_with("/* Allocates the command ring of the controller. */\nint\n"),
        "{}",
        piece.text
    );
    assert!(piece.text.ends_with("    return 0;\n}"), "{}", piece.text);

    let asked = index
        .read(
            "bsd-xhci",
            "usb/xhci.c",
            2,
            Some(99),
            LicenseClass::Permissive,
        )
        .expect("reading")
        .expect("indexed");
    assert_eq!((asked.start_line, asked.end_line), (2, 16));
    assert_eq!(asked.enclosing, None);

    let text = tools::refs_read(
        &[(&index, LicenseClass::Permissive)],
        "bsd-xhci",
        "usb/xhci.c",
        4,
        None,
    )
    .expect("reading");
    assert!(
        text.starts_with(&format!(
            "`bsd-xhci@{COMMIT}:usb/xhci.c:4-10`\nProject bsd-xhci, permissive code; lines 4–10 of 16, in function `xhci_ring_alloc` (lines 4–10)\n\n"
        )),
        "{text}"
    );
    assert!(
        text.contains(" 6 | xhci_ring_alloc(struct xhci_ring *ring)\n"),
        "{text}"
    );
    assert!(
        text.ends_with("[continues: read from line 11 for up to 6 more lines]\n"),
        "{text}"
    );
}

#[test]
fn reads_are_limited_in_length() {
    let library = TestLibrary::new(vec![entry("long", "MIT", "permissive", &["big.txt"])]);
    let text: String = (1..=1000).map(|line| format!("line {line}\n")).collect();
    library.download("long", COMMIT, &[("big.txt", &text)]);
    let index = CodeIndex::open_in_memory().expect("index");
    update(&index, &library.load());
    let excerpt = index
        .read("long", "big.txt", 10, Some(1000), LicenseClass::Permissive)
        .expect("reading")
        .expect("indexed");
    assert_eq!(
        (excerpt.start_line, excerpt.end_line),
        (10, 10 + MAX_READ_LINES - 1)
    );
}

#[test]
fn an_entry_whose_copy_is_not_at_the_catalog_commit_leaves_the_index() {
    let library = mixed_library();
    let index = CodeIndex::open_in_memory().expect("index");
    update(&index, &library.load());

    let mut moved = entry("bsd-xhci", "BSD-2-Clause", "permissive", &["usb"]);
    moved["commit"] = json!(NEW_COMMIT);
    library.catalog(vec![
        moved,
        entry("gpl-xhci", "GPL-2.0-only", "copyleft", &["drivers/usb"]),
        entry("unknown", "Proprietary", "permissive", &["x"]),
    ]);
    let report = update(&index, &library.load());
    assert_eq!(
        report,
        CodeUpdateReport {
            unchanged: 1,
            problems: 2,
            ..Default::default()
        }
    );
    let status = index.status().expect("status");
    assert_eq!(status.entries, 1);
    assert_eq!(
        status.problems,
        vec![
            (
                "bsd-xhci".to_string(),
                format!("at commit {COMMIT}, the catalog says {NEW_COMMIT}: run script/sync-refs")
            ),
            (
                "unknown".to_string(),
                "license Proprietary is not recognized".to_string()
            ),
        ]
    );
    assert_eq!(
        search(&index, "XhcCreateUsbHc", LicenseClass::Copyleft),
        vec![]
    );

    // Once synchronized, the entry comes back; entries that leave the catalog leave the index.
    library.download("bsd-xhci", NEW_COMMIT, &[]);
    library.catalog(vec![{
        let mut moved = entry("bsd-xhci", "BSD-2-Clause", "permissive", &["usb"]);
        moved["commit"] = json!(NEW_COMMIT);
        moved
    }]);
    let report = update(&index, &library.load());
    assert_eq!(
        report,
        CodeUpdateReport {
            indexed: 1,
            removed: 1,
            ..Default::default()
        }
    );
    let status = index.status().expect("status");
    assert_eq!((status.entries, status.problems.len()), (1, 0));
    assert_eq!(
        search(&index, "XhcCreateUsbHc", LicenseClass::Permissive)
            .first()
            .map(|(entry, _)| entry.as_str()),
        Some("bsd-xhci")
    );
}

#[test]
fn binary_large_and_non_utf8_files_are_left_out() {
    let library = TestLibrary::new(vec![entry("files", "MIT", "permissive", &["src"])]);
    library.download("files", COMMIT, &[("src/ok.c", "int ok;\n")]);
    library.write("sources/files/src/blob.bin", b"\x7fELF\x00\x01");
    library.write("sources/files/src/latin1.txt", b"caf\xe9\n");
    library.write(
        "sources/files/src/huge.txt",
        &vec![b'a'; (MAX_FILE_BYTES + 1) as usize],
    );
    let index = CodeIndex::open_in_memory().expect("index");
    update(&index, &library.load());
    assert_eq!(index.status().expect("status").files, 1);
}

#[test]
fn a_cancelled_update_keeps_the_entries_already_indexed() {
    let library = mixed_library();
    let index = CodeIndex::open_in_memory().expect("index");
    let calls = std::cell::Cell::new(0);
    let report = index
        .update(
            &library.load(),
            &|| {
                calls.set(calls.get() + 1);
                calls.get() > 3
            },
            &mut |_| {},
        )
        .expect("updating");
    assert!(report.cancelled);
    assert_eq!(index.status().expect("status").entries, report.indexed);
    let report = update(&index, &library.load());
    assert_eq!(report.indexed + report.unchanged, 2);
}

#[test]
fn the_tools_search_and_read_several_libraries_together() {
    let first = mixed_library();
    let second = TestLibrary::new(vec![entry("redox-xhci", "MIT", "permissive", &["xhcid"])]);
    second.download(
        "redox-xhci",
        COMMIT,
        &[(
            "xhcid/ring.rs",
            "/// Allocates a ring.\npub fn xhci_ring_alloc() {}\n\npub fn other() { xhci_ring_alloc(); }\n",
        )],
    );
    let first_index = CodeIndex::open_in_memory().expect("index");
    update(&first_index, &first.load());
    let second_index = CodeIndex::open_in_memory().expect("index");
    update(&second_index, &second.load());
    let indexes = [
        (&first_index, LicenseClass::Permissive),
        (&second_index, LicenseClass::Permissive),
    ];

    let listing =
        tools::refs_search(&indexes, "xhci_ring_alloc", None, Some(3)).expect("searching");
    let entries: Vec<&str> = listing
        .lines()
        .filter_map(|line| line.split_once("entry `"))
        .map(|(_, rest)| rest.split('`').next().unwrap_or_default())
        .collect();
    // The two functions named exactly as the query come first, from both libraries.
    assert_eq!(entries.len(), 3, "{listing}");
    assert!(
        listing
            .lines()
            .nth(1)
            .is_some_and(|line| line.contains("function `xhci_ring_alloc`")),
        "{listing}"
    );
    assert!(
        entries[..2].contains(&"bsd-xhci") && entries[..2].contains(&"redox-xhci"),
        "{listing}"
    );

    let read = tools::refs_read(&indexes, "redox-xhci", "xhcid/ring.rs", 2, None).expect("reading");
    assert!(
        read.starts_with(&format!("`redox-xhci@{COMMIT}:xhcid/ring.rs:1-2`")),
        "{read}"
    );
}

#[test]
fn each_library_has_its_own_limit_for_the_same_reader() {
    let first = mixed_library();
    let first_index = CodeIndex::open_in_memory().expect("index");
    update(&first_index, &first.load());
    let second = TestLibrary::new(vec![entry(
        "other-gpl",
        "GPL-2.0-only",
        "copyleft",
        &["src"],
    )]);
    second.download("other-gpl", COMMIT, &[("src/core.c", GPL_C)]);
    let second_index = CodeIndex::open_in_memory().expect("index");
    update(&second_index, &second.load());

    // All of the first library, only the permissive code of the second.
    let indexes = [
        (&first_index, LicenseClass::Copyleft),
        (&second_index, LicenseClass::Permissive),
    ];
    let listing =
        tools::refs_search(&indexes, "xhci_ring_alloc_gpl", None, None).expect("searching");
    assert!(listing.contains("entry `gpl-xhci`"), "{listing}");
    assert!(!listing.contains("other-gpl"), "{listing}");
    assert!(
        tools::refs_read(&indexes, "other-gpl", "src/core.c", 1, None).is_err(),
        "the copyleft code of the second library is hidden"
    );
}

#[test]
fn the_contamination_check_cites_the_reference_without_its_text() {
    let library = TestLibrary::new(vec![entry(
        "gpl-ring",
        "GPL-2.0-only",
        "copyleft",
        &["src"],
    )]);
    let reference = "\
static int ring_expand(struct xhci_hcd *xhci, struct xhci_ring *ring, unsigned int slot)
{
    struct xhci_segment *segment = ring->last_seg;
    int index;

    for (index = 0; index < ring->num_segs; index++) {
        if (segment->trbs[TRBS_PER_SEGMENT - 1].link.control & LINK_TOGGLE)
            ring->cycle_state ^= 1;
        segment = segment->next;
    }
    return 0;
}
";
    library.download("gpl-ring", COMMIT, &[("src/ring.c", reference)]);
    let index = CodeIndex::open_in_memory().expect("index");
    update(&index, &library.load());

    let specification = "---\nkind: specification\nsources: [gpl-ring@0123456]\nreview: pending\n---\n# Ring\n\n```c\nint x;\n```\n";
    let candidates = vec![
        ("new/ring.c".to_string(), format!("// mine\n{reference}")),
        ("docs/ring.md".to_string(), specification.to_string()),
    ];
    let report = tools::refs_compare(&[(&index, LicenseClass::Copyleft)], &candidates, None)
        .expect("comparing");
    assert!(
        report.contains(&format!(
            "- verbatim, lines 2–11 ↔ `gpl-ring@{COMMIT}:src/ring.c:1-10`"
        )),
        "{report}"
    );
    assert!(
        report.contains("## `docs/ring.md` (specification)"),
        "{report}"
    );
    assert!(
        report.contains("- entries: `gpl-ring` (1 matches, "),
        "{report}"
    );
    assert!(report.contains("`review` is `pending`"), "{report}");
    assert!(report.contains("code blocks start at lines 8"), "{report}");
    assert!(
        report.contains("- `TRBS_PER_SEGMENT`: `gpl-ring@"),
        "{report}"
    );
    // The report carries no line of the reference code.
    assert!(!report.contains("cycle_state"), "{report}");

    // A reader limited to permissive code has nothing to compare with here.
    let permissive = tools::refs_compare(&[(&index, LicenseClass::Permissive)], &candidates, None)
        .expect("comparing");
    assert!(
        permissive.starts_with("No reference code to compare with"),
        "{permissive}"
    );
}

#[test]
fn compared_files_are_read_relative_to_the_project() {
    let directory = TempDir::new().expect("temporary directory");
    std::fs::write(directory.path().join("a.c"), "int a;\n").expect("file");
    let files =
        tools::read_compared_files(&["a.c".to_string()], Some(directory.path())).expect("reading");
    assert_eq!(files, vec![("a.c".to_string(), "int a;\n".to_string())]);
    assert!(tools::read_compared_files(&[], Some(directory.path())).is_err());
    assert!(
        tools::read_compared_files(&["missing.c".to_string()], Some(directory.path())).is_err()
    );
}

#[test]
fn a_description_finds_the_pieces_with_some_of_its_words() {
    let library = mixed_library();
    let index = CodeIndex::open_in_memory().expect("index");
    update(&index, &library.load());
    let indexes = [(&index, LicenseClass::Permissive)];
    // No piece has all these words; the one with most of them comes first.
    let listing = tools::refs_search(
        &indexes,
        "allocate command ring of controller shadow stack",
        None,
        None,
    )
    .expect("searching");
    assert!(
        listing.starts_with("No piece has all the words of “allocate command ring of controller shadow stack”; these have some of them, the best first.\n1. "),
        "{listing}"
    );
    assert!(listing.contains("function `xhci_ring_alloc`"), "{listing}");
    assert_eq!(
        tools::refs_search(&indexes, "nothing matches here", None, None).expect("searching"),
        "No code for “nothing matches here”."
    );
}

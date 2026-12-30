use super::*;
use gpui::TestAppContext;
use specweave_docs::{refs::LicenseClass, tools};

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

/// A code library at `root` named `name`, with one downloaded entry `id`.
fn code_library(root: &Path, name: &str, id: &str, function: &str) {
    let catalog = serde_json::json!({
        "schema": 1, "kind": "code", "name": name,
        "entries": [{
            "id": id, "project": id, "url": "https://example.org/x.git", "commit": COMMIT,
            "paths": ["src"], "license": "MIT", "class": "permissive",
        }],
    });
    let copy = root.join("sources").join(id);
    std::fs::create_dir_all(copy.join(".git")).expect("copy");
    std::fs::create_dir_all(copy.join("src")).expect("copy");
    std::fs::write(root.join("catalog.json"), catalog.to_string()).expect("catalog");
    std::fs::write(copy.join(".git/HEAD"), COMMIT).expect("head");
    std::fs::write(
        copy.join("src/ring.c"),
        format!("int {function}(void)\n{{\n    return 0;\n}}\n"),
    )
    .expect("file");
}

async fn wait_until_idle(store: &Entity<RefsStore>, cx: &mut TestAppContext) {
    // Indexing runs on a thread of its own, which wakes the test from outside.
    cx.executor().allow_parking();
    for _ in 0..500 {
        cx.run_until_parked();
        let done = store.read_with(cx, |store, _| {
            store.state() == &RefsState::Idle && store.libraries().len() == store.roots().len()
        });
        if done {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the code libraries were not indexed in time");
}

#[gpui::test]
async fn indexes_the_configured_code_libraries_and_reads_them_together(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().expect("temporary directory");
    let first = directory.path().join("first");
    let second = directory.path().join("second");
    let clash = directory.path().join("clash");
    code_library(&first, "first", "alpha", "alpha_ring_init");
    code_library(&second, "second", "beta", "beta_ring_init");
    // An entry id already used by the first library makes this one unsearchable.
    code_library(&clash, "clash", "alpha", "clash_ring_init");
    let roots: Vec<String> = [&first, &second, &clash]
        .iter()
        .map(|root| root.to_string_lossy().into_owned())
        .collect();
    let index_dir = directory.path().join("data");
    cx.update(|cx| {
        let mut settings = SettingsStore::test(cx);
        settings
            .set_user_settings(
                &serde_json::json!({ "specweave": { "docs": { "code_libraries": roots } } })
                    .to_string(),
                cx,
            )
            .expect("user settings");
        cx.set_global(settings);
        init(index_dir.clone(), cx);
    });
    let store = cx.update(|cx| RefsStore::global(cx));
    wait_until_idle(&store, cx).await;

    store.read_with(cx, |store, _| {
        // The library that cannot be searched is given to no agent, and has no index.
        assert_eq!(
            store.searchable(),
            vec![
                ("first".to_string(), code_index_file(&index_dir, &first)),
                ("second".to_string(), code_index_file(&index_dir, &second)),
            ]
        );
        assert!(!code_index_file(&index_dir, &clash).exists());
        let libraries = store.libraries();
        assert_eq!(libraries[0].name.as_deref(), Some("first"));
        assert_eq!((libraries[0].status.entries, libraries[0].error.as_deref()), (1, None));
        assert_eq!((libraries[1].status.entries, libraries[1].error.as_deref()), (1, None));
        assert_eq!(
            libraries[2].error.as_deref(),
            Some("entry `alpha` is also in the code library `first`: ids must be unique across the libraries")
        );
    });

    let both = vec![
        ("first".to_string(), LicenseClass::Permissive),
        ("second".to_string(), LicenseClass::Copyleft),
        ("clash".to_string(), LicenseClass::Copyleft),
    ];
    let search = store.read_with(cx, |store, cx| {
        store.read_indexes(&both, cx, |indexes| {
            assert_eq!(
                indexes.iter().map(|(_, class)| *class).collect::<Vec<_>>(),
                vec![LicenseClass::Permissive, LicenseClass::Copyleft]
            );
            tools::refs_search(indexes, "ring init", None, None)
        })
    });
    let listing = search.await.expect("search");
    assert!(listing.contains("function `alpha_ring_init`"), "{listing}");
    assert!(listing.contains("function `beta_ring_init`"), "{listing}");
    assert!(!listing.contains("clash_ring_init"), "{listing}");

    // Only the libraries the reader may use are searched.
    let only_second = vec![("second".to_string(), LicenseClass::Permissive)];
    let search = store.read_with(cx, |store, cx| {
        store.read_indexes(&only_second, cx, |indexes| {
            tools::refs_search(indexes, "ring init", None, None)
        })
    });
    let listing = search.await.expect("search");
    assert!(!listing.contains("alpha_ring_init"), "{listing}");
    let none = store.read_with(cx, |store, cx| store.read_indexes(&[], cx, |_| Ok(())));
    let error = none.await.expect_err("no library open");
    assert!(
        error.to_string().contains("no code library is open to you"),
        "{error}"
    );
}

#[gpui::test]
async fn without_code_libraries_there_is_nothing_to_read(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().expect("temporary directory");
    cx.update(|cx| {
        let settings = SettingsStore::test(cx);
        cx.set_global(settings);
        assert!(RefsStore::try_global(cx).is_none());
        init(directory.path().to_path_buf(), cx);
        assert!(RefsStore::global(cx).read(cx).searchable().is_empty());
    });
    let store = cx.update(|cx| RefsStore::global(cx));
    let read = store.read_with(cx, |store, cx| store.read_indexes(&[], cx, |_| Ok(())));
    let error = read.await.expect_err("no library");
    assert!(
        error.to_string().contains("no code library is configured"),
        "{error}"
    );
}

#[gpui::test]
async fn plugins_add_code_libraries_and_the_panel_finds_their_files(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().expect("temporary directory");
    let settings_library = directory.path().join("settings");
    let plugin_library = directory.path().join("plugin/refs");
    code_library(
        &settings_library,
        "settings-refs",
        "alpha",
        "alpha_ring_init",
    );
    code_library(&plugin_library, "plugin-refs", "gamma", "gamma_ring_init");
    let root = settings_library.to_string_lossy().into_owned();
    cx.update(|cx| {
        let mut settings = SettingsStore::test(cx);
        settings
            .set_user_settings(
                &serde_json::json!({ "specweave": { "docs": { "code_libraries": [root] } } })
                    .to_string(),
                cx,
            )
            .expect("user settings");
        cx.set_global(settings);
        init(directory.path().join("data"), cx);
    });
    let store = cx.update(|cx| RefsStore::global(cx));
    wait_until_idle(&store, cx).await;

    store.update(cx, |store, cx| {
        store.add_plugin_roots(vec![plugin_library.clone()], cx);
        // Adding the same folder again changes nothing.
        store.add_plugin_roots(vec![plugin_library.clone()], cx);
    });
    wait_until_idle(&store, cx).await;
    store.read_with(cx, |store, _| {
        assert_eq!(
            store.roots(),
            [settings_library.clone(), plugin_library.clone()]
        );
        assert_eq!(
            store
                .searchable()
                .into_iter()
                .map(|(name, _)| name)
                .collect::<Vec<_>>(),
            vec!["settings-refs", "plugin-refs"]
        );
    });

    let access = vec![("plugin-refs".to_string(), LicenseClass::Permissive)];
    let search = store.read_with(cx, |store, cx| {
        store.search(&access, "ring init".to_string(), 10, cx)
    });
    let hits = search.await.expect("search");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].hit.name.as_deref(), Some("gamma_ring_init"));
    assert_eq!(
        hits[0].file,
        plugin_library.join("sources/gamma/src/ring.c")
    );
    assert!(hits[0].file.is_file());
}

#[gpui::test]
async fn the_indexes_of_the_last_update_serve_while_the_next_one_runs(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().expect("temporary directory");
    let library = directory.path().join("refs");
    code_library(&library, "refs", "alpha", "alpha_ring_init");
    let root = library.to_string_lossy().into_owned();
    let index_dir = directory.path().join("data");
    cx.update(|cx| {
        let mut settings = SettingsStore::test(cx);
        settings
            .set_user_settings(
                &serde_json::json!({ "specweave": { "docs": { "code_libraries": [root] } } })
                    .to_string(),
                cx,
            )
            .expect("user settings");
        cx.set_global(settings);
        init(index_dir.clone(), cx);
    });
    let store = cx.update(|cx| RefsStore::global(cx));
    wait_until_idle(&store, cx).await;

    // As when SpecWeave starts again: before the new update has run, the library is searchable.
    cx.update(|cx| init(index_dir.clone(), cx));
    let store = cx.update(|cx| RefsStore::global(cx));
    store.read_with(cx, |store, _| {
        assert_eq!(store.state(), &RefsState::Idle);
        assert_eq!(
            store.searchable(),
            vec![("refs".to_string(), code_index_file(&index_dir, &library))]
        );
        assert_eq!(store.libraries()[0].status.entries, 1);
    });
    let access = vec![("refs".to_string(), LicenseClass::Permissive)];
    let search = store.read_with(cx, |store, cx| {
        store.search(&access, "alpha_ring_init".to_string(), 5, cx)
    });
    assert_eq!(search.await.expect("search").len(), 1);
    wait_until_idle(&store, cx).await;
}

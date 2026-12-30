use super::*;
use pretty_assertions::assert_eq;
use tempfile::TempDir;

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    std::fs::write(path, text).expect("file");
}

/// A repository with a project file naming `plugins`, as `.specweave/project.md`.
fn project(root: &Path, plugins: &[&str]) -> Project {
    let list = plugins
        .iter()
        .map(|plugin| format!("\"{plugin}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let source = format!("---\nschema: 2\nname: Example\nplugins: [{list}]\n---\n");
    write(root, ".specweave/project.md", &source);
    Project::load(root).expect("load").expect("project")
}

const MANIFEST: &str = r#"{
  "schema": 1,
  "name": "drivers",
  "version": "0.1.0",
  "skills": "skills",
  "tasks": "tasks.json",
  "code_libraries": ["refs"],
  "mcp_servers": [
    { "name": "serial-log", "command": "bin/serial-log", "args": ["--follow"], "libraries": false },
    { "name": "register-maps", "command": "python3", "args": ["${plugin}/maps.py"], "env": { "MODE": "read", "DATA": "${plugin}/data" }, "libraries": true }
  ]
}"#;

fn plugin_folder(root: &Path, folder: &str, manifest: &str) {
    write(root, &format!("{folder}/plugin.json"), manifest);
    write(
        root,
        &format!("{folder}/skills/boot/SKILL.md"),
        "---\nname: boot\n---\n",
    );
    write(root, &format!("{folder}/tasks.json"), "[]");
    write(root, &format!("{folder}/bin/serial-log"), "");
    write(root, &format!("{folder}/refs/catalog.json"), "{}");
}

#[test]
fn a_plugin_lists_its_skills_servers_and_tasks() {
    let directory = TempDir::new().expect("temporary directory");
    plugin_folder(directory.path(), "plugins/drivers", MANIFEST);
    let plugin = Plugin::load(&directory.path().join("plugins/drivers")).expect("plugin");
    let folder = directory.path().join("plugins/drivers");
    assert_eq!(plugin.name, "drivers");
    assert_eq!(plugin.skills, Some(folder.join("skills")));
    assert_eq!(plugin.tasks, Some(folder.join("tasks.json")));
    assert_eq!(plugin.code_libraries, vec![folder.join("refs")]);
    assert_eq!(
        plugin.mcp_servers,
        vec![
            PluginServer {
                name: "serial-log".into(),
                command: folder.join("bin/serial-log"),
                args: vec!["--follow".into()],
                env: BTreeMap::new(),
                libraries: false,
            },
            PluginServer {
                name: "register-maps".into(),
                // A bare program name is looked up on the PATH; `${plugin}` is the plugin folder.
                command: PathBuf::from("python3"),
                args: vec![format!("{}/maps.py", folder.display())],
                env: BTreeMap::from([
                    ("DATA".to_string(), format!("{}/data", folder.display())),
                    ("MODE".to_string(), "read".to_string()),
                ]),
                libraries: true,
            },
        ]
    );
}

#[test]
fn invalid_plugins_are_explained() {
    let directory = TempDir::new().expect("temporary directory");
    let error = |manifest: &str| {
        write(directory.path(), "bad/plugin.json", manifest);
        format!(
            "{:#}",
            Plugin::load(&directory.path().join("bad")).expect_err("invalid")
        )
    };
    assert!(
        error(r#"{"schema": 2, "name": "x", "version": "1"}"#)
            .contains("schema 2 is not supported")
    );
    assert!(
        error(r#"{"schema": 1, "name": "X Y", "version": "1"}"#)
            .contains("must use only lowercase")
    );
    assert!(
        error(r#"{"schema": 1, "name": "x", "version": "1", "colour": "red"}"#)
            .contains("unknown field")
    );
    assert!(
        error(r#"{"schema": 1, "name": "x", "version": "1", "skills": "../elsewhere"}"#)
            .contains("must be a path inside the plugin")
    );
    assert!(
        error(r#"{"schema": 1, "name": "x", "version": "1", "tasks": "missing.json"}"#)
            .contains("does not exist")
    );
    std::fs::create_dir_all(directory.path().join("bad/empty")).expect("folder");
    assert!(
        error(r#"{"schema": 1, "name": "x", "version": "1", "code_libraries": ["empty"]}"#)
            .contains("has no catalog.json")
    );
    assert!(error(r#"{"schema": 1, "name": "x", "version": "1", "mcp_servers": [{"name": "specweave-docs", "command": "x"}]}"#).contains("not a name an MCP server"));
    assert!(error(r#"{"schema": 1, "name": "x", "version": "1", "mcp_servers": [{"name": "a", "command": "x"}, {"name": "a", "command": "y"}]}"#).contains("listed twice"));
    assert!(error(r#"{"schema": 1, "name": "x", "version": "1", "mcp_servers": [{"name": "a", "command": "bin/none"}]}"#).contains("does not exist"));
}

#[test]
fn the_plugins_of_a_project_are_read_from_its_repository() {
    let directory = TempDir::new().expect("temporary directory");
    let root = directory.path();
    plugin_folder(root, "plugins/drivers", MANIFEST);
    // Same name as the first: left out.
    plugin_folder(root, "plugins/copy", MANIFEST);
    // Another name, but an MCP server named as one of the first: left out.
    plugin_folder(
        root,
        "plugins/clash",
        r#"{"schema": 1, "name": "clash", "version": "1", "mcp_servers": [{"name": "serial-log", "command": "x"}]}"#,
    );
    let outside = TempDir::new().expect("temporary directory");
    plugin_folder(
        outside.path(),
        "private",
        r#"{"schema": 1, "name": "private", "version": "1"}"#,
    );
    let absolute = outside
        .path()
        .join("private")
        .to_string_lossy()
        .into_owned();
    let project = project(
        root,
        &[
            "plugins/drivers",
            "plugins/copy",
            "plugins/clash",
            "plugins/none",
            &absolute,
        ],
    );

    let (plugins, problems) = load_plugins(&project);
    assert_eq!(
        plugins
            .iter()
            .map(|plugin| plugin.name.as_str())
            .collect::<Vec<_>>(),
        vec!["drivers", "private"]
    );
    assert_eq!(problems.len(), 3, "{problems:?}");
    assert!(problems[0].contains("another plugin is already named `drivers`"));
    assert!(problems[1].contains("MCP server `serial-log` is also in plugin `drivers`"));
    assert!(problems[2].starts_with("Plugin `plugins/none`"));
}

#[test]
fn plugins_need_schema_2() {
    let error = Project::parse(
        "---\nschema: 1\nname: X\nplugins: [a]\n---\n",
        PathBuf::from("p.md"),
    )
    .expect_err("schema 1");
    assert!(format!("{error:#}").contains("`plugins` needs schema 2"));
}

#[test]
fn the_example_plugin_of_specweave_is_valid() {
    let folder = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/specweave/modelli/plugin-esempio"
    ));
    let plugin = Plugin::load(folder).expect("example plugin");
    assert_eq!(plugin.name, "esempio");
    assert!(plugin.skills.is_some() && plugin.tasks.is_some());
    assert_eq!(plugin.mcp_servers.len(), 1);
    assert!(plugin.mcp_servers[0].libraries);
    assert!(plugin.mcp_servers[0].args[0].ends_with("plugin-esempio/server.py"));
}

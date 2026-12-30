//! The plugins of a project: folders with a `plugin.json`, named in `plugins` of the project
//! file, that add what a project or a kind of work needs without changing SpecWeave: skills for
//! the roles, MCP servers for the agents, tasks and code libraries. A plugin stays where the project keeps it,
//! even in a private repository; SpecWeave reads it from there.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

use crate::Project;

/// The file that describes a plugin, at the top of its folder.
pub const PLUGIN_FILE: &str = "plugin.json";
const PLUGIN_SCHEMA: u32 = 1;
/// Written in the arguments and environment of an MCP server, it stands for the folder of the
/// plugin: agents start servers in their own folder, not the plugin's.
pub const PLUGIN_PLACEHOLDER: &str = "${plugin}";
/// The MCP server of SpecWeave itself, which no plugin may replace.
const RESERVED_SERVER: &str = "specweave-docs";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plugin {
    pub name: String,
    pub version: String,
    /// The folder of the plugin.
    pub directory: PathBuf,
    /// The folder of its skills, each in a folder of its own with a `SKILL.md`.
    pub skills: Option<PathBuf>,
    pub mcp_servers: Vec<PluginServer>,
    /// Its tasks, in the format of Zed's `tasks.json`.
    pub tasks: Option<PathBuf>,
    /// The folders of the code libraries it brings, each with a `catalog.json` of kind `code`.
    pub code_libraries: Vec<PathBuf>,
}

/// An MCP server of a plugin, which external agents start as a child process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginServer {
    /// The name the agents know the server by.
    pub name: String,
    /// The program: inside the plugin folder when given as a path, else looked up on the `PATH`.
    pub command: PathBuf,
    /// The arguments, with [`PLUGIN_PLACEHOLDER`] replaced by the folder of the plugin.
    pub args: Vec<String>,
    /// The environment, with [`PLUGIN_PLACEHOLDER`] replaced by the folder of the plugin.
    pub env: BTreeMap<String, String>,
    /// Whether the server reads the code libraries: it then receives, for each agent, the same
    /// `--refs` and `--refs-all` arguments that the role of that agent allows, and no others.
    pub libraries: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    schema: u32,
    name: String,
    version: String,
    #[serde(default)]
    skills: Option<String>,
    #[serde(default)]
    mcp_servers: Vec<ManifestServer>,
    #[serde(default)]
    tasks: Option<String>,
    #[serde(default)]
    code_libraries: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestServer {
    name: String,
    command: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    libraries: bool,
}

impl Plugin {
    /// Reads the plugin in `directory`, checking that what it names is there.
    pub fn load(directory: &Path) -> Result<Self> {
        let path = directory.join(PLUGIN_FILE);
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let manifest: Manifest =
            serde_json::from_str(&text).with_context(|| format!("reading {}", path.display()))?;
        if manifest.schema != PLUGIN_SCHEMA {
            bail!(
                "{}: schema {} is not supported (expected {PLUGIN_SCHEMA})",
                path.display(),
                manifest.schema
            );
        }
        if !is_valid_name(&manifest.name) {
            bail!(
                "{}: name `{}` must use only lowercase letters, digits, `-` and `_`",
                path.display(),
                manifest.name
            );
        }
        let inside = |relative: &str, what: &str| -> Result<PathBuf> {
            let relative_path = Path::new(relative);
            if relative_path.is_absolute()
                || relative_path
                    .components()
                    .any(|component| !matches!(component, std::path::Component::Normal(_)))
            {
                bail!(
                    "{}: {what} `{relative}` must be a path inside the plugin",
                    path.display()
                );
            }
            let full = directory.join(relative_path);
            if !full.exists() {
                bail!("{}: {what} `{relative}` does not exist", path.display());
            }
            Ok(full)
        };
        let skills = manifest
            .skills
            .as_deref()
            .map(|skills| inside(skills, "skills"))
            .transpose()?;
        let tasks = manifest
            .tasks
            .as_deref()
            .map(|tasks| inside(tasks, "tasks"))
            .transpose()?;
        let code_libraries = manifest
            .code_libraries
            .iter()
            .map(|library| {
                let folder = inside(library, "code library")?;
                if !folder.join("catalog.json").is_file() {
                    bail!(
                        "{}: code library `{library}` has no catalog.json",
                        path.display()
                    );
                }
                Ok(folder)
            })
            .collect::<Result<Vec<_>>>()?;
        let mut names = std::collections::BTreeSet::new();
        let mut mcp_servers = Vec::new();
        for server in manifest.mcp_servers {
            if !is_valid_name(&server.name) || server.name == RESERVED_SERVER {
                bail!(
                    "{}: `{}` is not a name an MCP server of a plugin may have",
                    path.display(),
                    server.name
                );
            }
            if !names.insert(server.name.clone()) {
                bail!(
                    "{}: MCP server `{}` is listed twice",
                    path.display(),
                    server.name
                );
            }
            let command = if server.command.contains(['/', '\\']) {
                inside(&server.command, "command")?
            } else {
                PathBuf::from(&server.command)
            };
            let folder = directory.to_string_lossy();
            let expand = |text: &str| text.replace(PLUGIN_PLACEHOLDER, &folder);
            mcp_servers.push(PluginServer {
                name: server.name,
                command,
                args: server
                    .args
                    .iter()
                    .map(|argument| expand(argument))
                    .collect(),
                env: server
                    .env
                    .iter()
                    .map(|(name, value)| (name.clone(), expand(value)))
                    .collect(),
                libraries: server.libraries,
            });
        }
        Ok(Self {
            name: manifest.name,
            version: manifest.version,
            directory: directory.to_path_buf(),
            skills,
            mcp_servers,
            tasks,
            code_libraries,
        })
    }
}

/// The plugins of `project` that could be read, and what is wrong with the others. A plugin
/// path is relative to the repository of the project file, or absolute. Two plugins with the
/// same name, or with MCP servers of the same name, keep the first.
pub fn load_plugins(project: &Project) -> (Vec<Plugin>, Vec<String>) {
    let root = project
        .path
        .parent()
        .and_then(Path::parent)
        .unwrap_or(Path::new("."));
    let mut plugins: Vec<Plugin> = Vec::new();
    let mut problems = Vec::new();
    for entry in &project.plugins {
        let directory = root.join(entry);
        let plugin = match Plugin::load(&directory) {
            Ok(plugin) => plugin,
            Err(error) => {
                problems.push(format!("Plugin `{entry}`: {error:#}"));
                continue;
            }
        };
        if plugins.iter().any(|other| other.name == plugin.name) {
            problems.push(format!(
                "Plugin `{entry}`: another plugin is already named `{}`; it is left out.",
                plugin.name
            ));
            continue;
        }
        let clash = plugin.mcp_servers.iter().find_map(|server| {
            plugins.iter().find_map(|other| {
                other
                    .mcp_servers
                    .iter()
                    .any(|theirs| theirs.name == server.name)
                    .then(|| (server.name.clone(), other.name.clone()))
            })
        });
        if let Some((server, other)) = clash {
            problems.push(format!(
                "Plugin `{}`: MCP server `{server}` is also in plugin `{other}`; the plugin is left out.",
                plugin.name
            ));
            continue;
        }
        plugins.push(plugin);
    }
    (plugins, problems)
}

fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
        })
}

#[cfg(test)]
mod tests;

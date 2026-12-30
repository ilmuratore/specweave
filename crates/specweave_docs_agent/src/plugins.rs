//! The MCP servers of a project's plugins, added to the session of each external agent. A server
//! that reads the code libraries receives the indexes the role of that agent allows, as the
//! server of SpecWeave does: a plugin never sees more than the agent that uses it.

use context_server::ContextServerCommand;
use gpui::{App, Entity};
use project::Project;
use specweave_project::{Plugin, load_plugins};

use crate::access::{code_libraries_for, project_file, with_code_arguments};

/// The servers of the plugins of `project` for the agent with id `agent`, by name.
pub(crate) fn plugin_servers(
    agent: &str,
    project: &Entity<Project>,
    cx: &App,
) -> Vec<(String, ContextServerCommand)> {
    let project_file = match project_file(project, cx) {
        Ok(Some(project_file)) => project_file,
        Ok(None) => return Vec::new(),
        Err(error) => {
            log::warn!("{error:#}: the plugins' MCP servers are not started");
            return Vec::new();
        }
    };
    let (plugins, problems) = load_plugins(&project_file);
    for problem in problems {
        log::warn!("{problem}");
    }
    let needs_libraries = plugins
        .iter()
        .any(|plugin| plugin.mcp_servers.iter().any(|server| server.libraries));
    let libraries = if needs_libraries {
        code_libraries_for(agent, project, cx)
    } else {
        Vec::new()
    };
    commands(&plugins, &libraries)
}

/// The command of each server of `plugins`, the code `libraries` added to those that read them.
fn commands(
    plugins: &[Plugin],
    libraries: &[(
        String,
        std::path::PathBuf,
        specweave_docs::refs::LicenseClass,
    )],
) -> Vec<(String, ContextServerCommand)> {
    plugins
        .iter()
        .flat_map(|plugin| &plugin.mcp_servers)
        .map(|server| {
            let args = if server.libraries {
                with_code_arguments(&server.args, libraries)
            } else {
                server.args.clone()
            };
            let command = ContextServerCommand {
                path: server.command.clone(),
                args,
                env: (!server.env.is_empty()).then(|| {
                    server
                        .env
                        .iter()
                        .map(|(name, value)| (name.clone(), value.clone()))
                        .collect()
                }),
                timeout: None,
            };
            (server.name.clone(), command)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use specweave_docs::refs::LicenseClass;
    use specweave_project::PluginServer;
    use std::{collections::BTreeMap, path::PathBuf};

    fn server(name: &str, libraries: bool) -> PluginServer {
        PluginServer {
            name: name.into(),
            command: PathBuf::from("/plugins/drivers/bin/server"),
            args: vec!["--verbose".into()],
            env: BTreeMap::from([("MODE".to_string(), "read".to_string())]),
            libraries,
        }
    }

    #[test]
    fn only_servers_that_read_the_libraries_receive_them() {
        let plugin = Plugin {
            name: "drivers".into(),
            version: "0.1.0".into(),
            directory: PathBuf::from("/plugins/drivers"),
            skills: None,
            mcp_servers: vec![server("serial-log", false), server("register-maps", true)],
            tasks: None,
            code_libraries: Vec::new(),
        };
        let libraries = vec![(
            "refs".to_string(),
            PathBuf::from("refs.db"),
            LicenseClass::Permissive,
        )];
        let commands = commands(&[plugin], &libraries);
        assert_eq!(commands.len(), 2);
        assert_eq!(commands[0].0, "serial-log");
        assert_eq!(commands[0].1.args, ["--verbose"]);
        assert_eq!(commands[1].1.args, ["--verbose", "--refs", "refs.db"]);
        assert_eq!(
            commands[1]
                .1
                .env
                .as_ref()
                .and_then(|env| env.get("MODE"))
                .map(String::as_str),
            Some("read")
        );
    }
}

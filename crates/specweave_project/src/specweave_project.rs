//! The project file of SpecWeave, `.specweave/project.md` in the repository a workspace opens.
//! SpecWeave reads it, not the agents: its YAML header names the documentation library and
//! the role of each agent, and its text is the context SpecWeave gives every agent at the
//! start of its conversation. The file points to the project's rules and state instead of
//! repeating them.
//!
//! Schema 2 adds the libraries: the project's, by name, and those each role may read, so that the
//! agent that implements never receives copyleft code it must not see (clean room).

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

mod plugins;
mod skills;

pub use plugins::{PLUGIN_FILE, PLUGIN_PLACEHOLDER, Plugin, PluginServer, load_plugins};
pub use skills::{MARKER_FILE, SkillsReport, agent_skills_directory, sync_skills};

/// Where the project file sits in a repository.
pub const PROJECT_FILE: &str = ".specweave/project.md";
/// The newest schema; schema 1 has no libraries and stays valid.
const SCHEMA: u32 = 2;
/// The suffix of a library a role may read only the permissive code of.
const PERMISSIVE_SUFFIX: &str = ":permissive";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    /// The file the project was read from.
    pub path: PathBuf,
    pub name: String,
    /// The `name` in `catalog.json` of the documentation library the project uses.
    pub library: Option<String>,
    /// The libraries of the project by the `name` in their catalogs, documents and code; when
    /// given, other code libraries configured in SpecWeave are not used for this project.
    pub libraries: Option<Vec<String>>,
    /// The folders of the project's plugins, relative to its repository or absolute.
    pub plugins: Vec<String>,
    /// Each role by name, such as `reviewer` or `implementer`.
    pub roles: BTreeMap<String, Role>,
    /// What every agent is told about the project, in Markdown.
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Role {
    /// The id of the agent that has the role, such as `claude-acp` or `codex-acp`.
    pub agent: String,
    /// The model, among those the agent offers.
    #[serde(default)]
    pub model: Option<String>,
    /// The reasoning level, among those the agent offers.
    #[serde(default)]
    pub effort: Option<String>,
    /// The code libraries the role may read, by name, each with `:permissive` when the role may
    /// read only their permissive code. A role without the field reads no code library.
    #[serde(default)]
    pub libraries: Option<Vec<String>>,
}

/// What an agent may read of a code library.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CodeAccess {
    None,
    /// Only the permissive code.
    Permissive,
    /// All of it, copyleft code included.
    All,
}

/// What the agent with id `agent` may read of the code library named `library`, under the
/// project file `project`. Without a project file, or for an agent without a role, only the
/// permissive code: copyleft code takes an explicit choice in a role. A role without libraries
/// reads none, and a library the project does not list is read by no one.
pub fn code_access(project: Option<&Project>, agent: &str, library: &str) -> CodeAccess {
    let Some(project) = project else {
        return CodeAccess::Permissive;
    };
    if let Some(libraries) = &project.libraries
        && !libraries.iter().any(|name| name == library)
    {
        return CodeAccess::None;
    }
    let Some((_, role)) = project.role_of(agent) else {
        return CodeAccess::Permissive;
    };
    role.libraries
        .iter()
        .flatten()
        .find_map(|entry| match entry.strip_suffix(PERMISSIVE_SUFFIX) {
            Some(name) if name == library => Some(CodeAccess::Permissive),
            None if entry == library => Some(CodeAccess::All),
            _ => None,
        })
        .unwrap_or(CodeAccess::None)
}

/// The first of `libraries` of which the agent `from` may read more code than the agent `to`:
/// a conversation of `from` may hold that code, so it must not pass to `to`. Only a reviewed
/// document passes then (clean room).
pub fn wider_code_access<'a>(
    project: Option<&Project>,
    from: &str,
    to: &str,
    libraries: &'a [String],
) -> Option<&'a str> {
    libraries
        .iter()
        .find(|library| code_access(project, from, library) > code_access(project, to, library))
        .map(String::as_str)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    schema: u32,
    name: String,
    #[serde(default)]
    library: Option<String>,
    #[serde(default)]
    libraries: Option<Vec<String>>,
    #[serde(default)]
    plugins: Option<Vec<String>>,
    #[serde(default)]
    roles: BTreeMap<String, Role>,
}

impl Project {
    /// Reads the project file of the repository at `root`, if it has one.
    pub fn load(root: &Path) -> Result<Option<Self>> {
        let path = root.join(PROJECT_FILE);
        let source = match std::fs::read_to_string(&path) {
            Ok(source) => source,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(error).with_context(|| format!("reading {}", path.display()));
            }
        };
        Self::parse(&source, path.clone())
            .with_context(|| format!("reading {}", path.display()))
            .map(Some)
    }

    pub fn parse(source: &str, path: PathBuf) -> Result<Self> {
        let source = source.strip_prefix('\u{feff}').unwrap_or(source);
        let rest = source
            .strip_prefix("---\n")
            .or_else(|| source.strip_prefix("---\r\n"))
            .context("the file does not start with a YAML header between `---` lines")?;
        let (yaml, text) = split_header(rest).context("the YAML header has no closing `---`")?;
        let header: Header = serde_yaml::from_str(yaml).context("reading the YAML header")?;
        if !(1..=SCHEMA).contains(&header.schema) {
            bail!(
                "schema {} is not supported (expected 1 to {SCHEMA})",
                header.schema
            );
        }
        let uses_libraries = header.libraries.is_some()
            || header.roles.values().any(|role| role.libraries.is_some());
        if uses_libraries && header.schema < 2 {
            bail!("`libraries` needs schema 2");
        }
        if header.plugins.is_some() && header.schema < 2 {
            bail!("`plugins` needs schema 2");
        }
        if let Some(libraries) = &header.libraries {
            let mut seen = std::collections::BTreeSet::new();
            for library in libraries {
                if library.trim().is_empty() || library.contains(':') {
                    bail!("library `{library}` is not a valid name");
                }
                if !seen.insert(library.as_str()) {
                    bail!("library `{library}` is listed twice");
                }
            }
        }
        for (role, settings) in &header.roles {
            let mut seen = std::collections::BTreeSet::new();
            for entry in settings.libraries.iter().flatten() {
                let name = entry.strip_suffix(PERMISSIVE_SUFFIX).unwrap_or(entry);
                if name.trim().is_empty() || name.contains(':') {
                    bail!(
                        "role `{role}`: `{entry}` is neither a library name nor a name with `{PERMISSIVE_SUFFIX}`"
                    );
                }
                if !seen.insert(name) {
                    bail!("role `{role}` lists library `{name}` twice");
                }
                if let Some(libraries) = &header.libraries
                    && !libraries.iter().any(|library| library == name)
                {
                    bail!("role `{role}` reads library `{name}`, which `libraries` does not list");
                }
            }
        }
        if header.name.trim().is_empty() {
            bail!("`name` is empty");
        }
        let mut agents = BTreeMap::new();
        for (role, settings) in &header.roles {
            if settings.agent.trim().is_empty() {
                bail!("role `{role}` has no agent");
            }
            if let Some(other) = agents.insert(settings.agent.as_str(), role.as_str()) {
                bail!(
                    "agent `{}` has two roles, `{other}` and `{role}`",
                    settings.agent
                );
            }
        }
        Ok(Self {
            path,
            name: header.name,
            library: header.library,
            libraries: header.libraries,
            plugins: header.plugins.unwrap_or_default(),
            roles: header.roles,
            text: text.trim().to_string(),
        })
    }

    /// The role of the agent with id `agent`, with its name.
    pub fn role_of(&self, agent: &str) -> Option<(&str, &Role)> {
        self.roles
            .iter()
            .find(|(_, role)| role.agent == agent)
            .map(|(name, role)| (name.as_str(), role))
    }

    /// What the agent with id `agent` is given at the start of its conversation: who it is,
    /// who it works with, and the text of the project file. `names` turns agent ids into the
    /// names the maintainer sees.
    pub fn context_for(&self, agent: &str, names: &dyn Fn(&str) -> String) -> String {
        let describe = |role: &Role| {
            let mut description = names(&role.agent);
            let details: Vec<&str> = [role.model.as_deref(), role.effort.as_deref()]
                .into_iter()
                .flatten()
                .collect();
            if !details.is_empty() {
                description.push_str(&format!(" ({})", details.join(", ")));
            }
            description
        };
        let mut context = format!("# Project {}\n\n", self.name);
        match self.role_of(agent) {
            Some((name, role)) => context.push_str(&format!(
                "You are the **{name}** of this project: {}.\n",
                describe(role)
            )),
            None => context.push_str("You have no role in this project's file.\n"),
        }
        let others: Vec<String> = self
            .roles
            .iter()
            .filter(|(_, role)| role.agent != agent)
            .map(|(name, role)| format!("- {name}: {}", describe(role)))
            .collect();
        if !others.is_empty() {
            context.push_str(&format!(
                "\nYou work with:\n{}\n\nThe maintainer passes messages between you.\n",
                others.join("\n")
            ));
        }
        if let Some(library) = &self.library {
            context.push_str(&format!(
                "\nDocumentation library: `{library}`, through the `docs_` tools of SpecWeave.\n"
            ));
        }
        if let Some((_, role)) = self.role_of(agent)
            && let Some(libraries) = &role.libraries
            && !libraries.is_empty()
        {
            let described: Vec<String> = libraries
                .iter()
                .map(|entry| match entry.strip_suffix(PERMISSIVE_SUFFIX) {
                    Some(name) => format!("`{name}` (permissive code only)"),
                    None => format!("`{entry}`"),
                })
                .collect();
            context.push_str(&format!(
                "Code libraries you may read: {}, through the `refs_` tools of SpecWeave.\n",
                described.join(", ")
            ));
        }
        if !self.text.is_empty() {
            context.push('\n');
            context.push_str(&self.text);
            context.push('\n');
        }
        context
    }
}

/// The YAML header and the text after the line that closes it.
pub(crate) fn split_header(rest: &str) -> Option<(&str, &str)> {
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end_matches(['\r', '\n']) == "---" {
            return Some((&rest[..offset], &rest[offset + line.len()..]));
        }
        offset += line.len();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    const TORVEN: &str = "---\nschema: 1\nname: Torven\nlibrary: torven-docs\nroles:\n  reviewer:\n    agent: claude-acp\n    model: opus-5.5\n    effort: medium\n  implementer:\n    agent: codex-acp\n    model: 6.2-sol\n    effort: high\n---\n\nRules: `docs/governance/GOVERNANCE.md`.\n\n## Reviewer\n\nReviews every change.\n";

    fn names(agent: &str) -> String {
        match agent {
            "claude-acp" => "Claude Agent".into(),
            "codex-acp" => "Codex".into(),
            other => other.into(),
        }
    }

    #[test]
    fn reads_the_header_and_the_text() {
        let project = Project::parse(TORVEN, PathBuf::from(PROJECT_FILE)).expect("project");
        assert_eq!(project.name, "Torven");
        assert_eq!(project.library.as_deref(), Some("torven-docs"));
        assert_eq!(
            project.role_of("codex-acp"),
            Some((
                "implementer",
                &Role {
                    agent: "codex-acp".into(),
                    model: Some("6.2-sol".into()),
                    effort: Some("high".into()),
                    libraries: None,
                }
            ))
        );
        assert_eq!(
            project.text,
            "Rules: `docs/governance/GOVERNANCE.md`.\n\n## Reviewer\n\nReviews every change."
        );
        let windows = TORVEN.replace('\n', "\r\n");
        let from_windows = Project::parse(&windows, PathBuf::from(PROJECT_FILE)).expect("project");
        assert_eq!(from_windows.roles, project.roles);
    }

    #[test]
    fn each_agent_learns_its_role_and_its_partners() {
        let project = Project::parse(TORVEN, PathBuf::from(PROJECT_FILE)).expect("project");
        assert_eq!(
            project.context_for("codex-acp", &names),
            "# Project Torven\n\nYou are the **implementer** of this project: Codex (6.2-sol, high).\n\nYou work with:\n- reviewer: Claude Agent (opus-5.5, medium)\n\nThe maintainer passes messages between you.\n\nDocumentation library: `torven-docs`, through the `docs_` tools of SpecWeave.\n\nRules: `docs/governance/GOVERNANCE.md`.\n\n## Reviewer\n\nReviews every change.\n"
        );
        assert!(
            project
                .context_for("gemini", &names)
                .starts_with("# Project Torven\n\nYou have no role in this project's file.\n")
        );
    }

    #[test]
    fn invalid_files_are_explained() {
        let error = |source: &str| {
            format!(
                "{:#}",
                Project::parse(source, PathBuf::from(PROJECT_FILE)).expect_err("invalid")
            )
        };
        assert!(error("schema: 1\n").contains("does not start with a YAML header"));
        assert!(error("---\nschema: 1\nname: X\n").contains("no closing"));
        assert!(error("---\nschema: 3\nname: X\n---\n").contains("schema 3 is not supported"));
        assert!(error("---\nschema: 1\nname: X\ncolour: red\n---\n").contains("unknown field"));
        assert!(error(
            "---\nschema: 1\nname: X\nroles:\n  a:\n    agent: codex-acp\n  b:\n    agent: codex-acp\n---\n"
        )
        .contains("agent `codex-acp` has two roles"));
    }

    const CLEAN_ROOM: &str = "---\nschema: 2\nname: Example\nlibrary: docs\nlibraries: [docs, refs, vendor]\nroles:\n  analyst:\n    agent: claude-acp\n    libraries: [refs, vendor]\n  implementer:\n    agent: codex-acp\n    libraries: [\"refs:permissive\"]\n  reviewer:\n    agent: gemini\n---\n";

    #[test]
    fn roles_read_the_code_libraries_they_list() {
        let project = Project::parse(CLEAN_ROOM, PathBuf::from(PROJECT_FILE)).expect("project");
        let access = |agent: &str, library: &str| code_access(Some(&project), agent, library);
        assert_eq!(access("claude-acp", "refs"), CodeAccess::All);
        assert_eq!(access("claude-acp", "vendor"), CodeAccess::All);
        assert_eq!(access("codex-acp", "refs"), CodeAccess::Permissive);
        assert_eq!(access("codex-acp", "vendor"), CodeAccess::None);
        // A role without libraries reads no code library.
        assert_eq!(access("gemini", "refs"), CodeAccess::None);
        // An agent without a role reads the permissive code of the project's libraries.
        assert_eq!(access("other", "refs"), CodeAccess::Permissive);
        // A library the project does not list is read by no one.
        assert_eq!(access("claude-acp", "elsewhere"), CodeAccess::None);
        assert_eq!(access("other", "elsewhere"), CodeAccess::None);
        // Without a project file, the permissive code of every library.
        assert_eq!(
            code_access(None, "claude-acp", "elsewhere"),
            CodeAccess::Permissive
        );

        let schema_one = Project::parse(TORVEN, PathBuf::from(PROJECT_FILE)).expect("project");
        assert_eq!(
            code_access(Some(&schema_one), "codex-acp", "refs"),
            CodeAccess::None
        );
        assert_eq!(
            code_access(Some(&schema_one), "other", "refs"),
            CodeAccess::Permissive
        );
    }

    #[test]
    fn a_conversation_does_not_pass_to_an_agent_that_reads_less_code() {
        let project = Project::parse(CLEAN_ROOM, PathBuf::from(PROJECT_FILE)).expect("project");
        let libraries = vec!["refs".to_string(), "vendor".to_string()];
        let wider = |from: &str, to: &str| wider_code_access(Some(&project), from, to, &libraries);
        assert_eq!(wider("claude-acp", "codex-acp"), Some("refs"));
        assert_eq!(wider("claude-acp", "gemini"), Some("refs"));
        assert_eq!(wider("codex-acp", "claude-acp"), None);
        assert_eq!(wider("codex-acp", "gemini"), Some("refs"));
        // An agent without a role reads the permissive code, like `codex-acp` here.
        assert_eq!(wider("codex-acp", "other"), None);
        assert_eq!(
            wider_code_access(None, "claude-acp", "codex-acp", &libraries),
            None
        );
    }

    #[test]
    fn each_agent_learns_the_code_libraries_it_may_read() {
        let project = Project::parse(CLEAN_ROOM, PathBuf::from(PROJECT_FILE)).expect("project");
        assert!(project.context_for("codex-acp", &names).contains(
            "Code libraries you may read: `refs` (permissive code only), through the `refs_` tools of SpecWeave.\n"
        ));
        assert!(
            project
                .context_for("claude-acp", &names)
                .contains("Code libraries you may read: `refs`, `vendor`,")
        );
        assert!(
            !project
                .context_for("gemini", &names)
                .contains("Code libraries")
        );
    }

    #[test]
    fn invalid_libraries_are_explained() {
        let error = |header: &str| {
            format!(
                "{:#}",
                Project::parse(&format!("---\n{header}---\n"), PathBuf::from(PROJECT_FILE))
                    .expect_err("invalid")
            )
        };
        assert!(error("schema: 1\nname: X\nlibraries: [refs]\n").contains("needs schema 2"));
        assert!(
            error("schema: 1\nname: X\nroles:\n  a:\n    agent: x\n    libraries: [refs]\n")
                .contains("needs schema 2")
        );
        assert!(error("schema: 2\nname: X\nlibraries: [refs, refs]\n").contains("listed twice"));
        assert!(error("schema: 2\nname: X\nlibraries: [\"a:b\"]\n").contains("not a valid name"));
        assert!(error(
            "schema: 2\nname: X\nroles:\n  a:\n    agent: x\n    libraries: [\"refs:copyleft\"]\n"
        )
        .contains("neither a library name"));
        assert!(error(
            "schema: 2\nname: X\nroles:\n  a:\n    agent: x\n    libraries: [refs, \"refs:permissive\"]\n"
        )
        .contains("lists library `refs` twice"));
        assert!(error(
            "schema: 2\nname: X\nlibraries: [docs]\nroles:\n  a:\n    agent: x\n    libraries: [refs]\n"
        )
        .contains("which `libraries` does not list"));
    }

    #[test]
    fn a_repository_without_the_file_has_no_project() {
        let directory = tempfile::tempdir().expect("temporary directory");
        assert_eq!(Project::load(directory.path()).expect("load"), None);
        std::fs::create_dir_all(directory.path().join(".specweave")).expect("folder");
        std::fs::write(directory.path().join(PROJECT_FILE), TORVEN).expect("file");
        let project = Project::load(directory.path())
            .expect("load")
            .expect("project");
        assert_eq!(project.path, directory.path().join(PROJECT_FILE));
    }
}

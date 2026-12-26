//! The project file of SpecWeave, `.specweave/project.md` in the repository a workspace opens.
//! SpecWeave reads it, not the agents: its YAML header names the documentation library and
//! the role of each agent, and its text is the context SpecWeave gives every agent at the
//! start of its conversation. The file points to the project's rules and state instead of
//! repeating them.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

mod skills;

pub use skills::{MARKER_FILE, SkillsReport, agent_skills_directory, sync_skills};

/// Where the project file sits in a repository.
pub const PROJECT_FILE: &str = ".specweave/project.md";
const SCHEMA: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    /// The file the project was read from.
    pub path: PathBuf,
    pub name: String,
    /// The `name` in `catalog.json` of the documentation library the project uses.
    pub library: Option<String>,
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
    /// The skills of the role, by folder name in the `skills/` folder of the library.
    #[serde(default)]
    pub skills: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    schema: u32,
    name: String,
    #[serde(default)]
    library: Option<String>,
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
        if header.schema != SCHEMA {
            bail!(
                "schema {} is not supported (expected {SCHEMA})",
                header.schema
            );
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
        if !self.text.is_empty() {
            context.push('\n');
            context.push_str(&self.text);
            context.push('\n');
        }
        context
    }
}

/// The YAML header and the text after the line that closes it.
fn split_header(rest: &str) -> Option<(&str, &str)> {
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
                    skills: Vec::new(),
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
        assert!(error("---\nschema: 2\nname: X\n---\n").contains("schema 2 is not supported"));
        assert!(error("---\nschema: 1\nname: X\ncolour: red\n---\n").contains("unknown field"));
        assert!(error(
            "---\nschema: 1\nname: X\nroles:\n  a:\n    agent: codex-acp\n  b:\n    agent: codex-acp\n---\n"
        )
        .contains("agent `codex-acp` has two roles"));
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

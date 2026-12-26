//! The skills of a project: `SKILL.md` folders in the `skills/` folder of its documentation
//! library, copied into the folder where the agent of each role reads its personal skills.
//! Each copy carries a marker file, so that only copies SpecWeave made are updated or removed.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result};
use sha2::{Digest as _, Sha256};

use crate::Project;

/// The file that marks a skill folder as copied by SpecWeave.
pub const MARKER_FILE: &str = ".specweave";
const SKILL_FILE: &str = "SKILL.md";

/// The folder where the agent with id `agent` reads personal skills, under `home`. Found by
/// trying each agent inside SpecWeave: Claude Agent reads `~/.claude/skills`; Codex reads the
/// standard `~/.agents/skills`, which the built-in agent reads as well.
pub fn agent_skills_directory(agent: &str, home: &Path) -> Option<PathBuf> {
    match agent {
        "claude-acp" => Some(home.join(".claude").join("skills")),
        "codex-acp" => Some(home.join(".agents").join("skills")),
        _ => None,
    }
}

/// What [`sync_skills`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SkillsReport {
    /// Skills copied, each with the folder it went to.
    pub installed: Vec<(String, PathBuf)>,
    /// Copies removed because no role lists them any more.
    pub removed: Vec<PathBuf>,
    /// What could not be done, to tell the maintainer.
    pub problems: Vec<String>,
}

impl SkillsReport {
    pub fn is_empty(&self) -> bool {
        self.installed.is_empty() && self.removed.is_empty() && self.problems.is_empty()
    }
}

/// Copies the skills each role of `project` lists, from `library_skills`, into the folder of
/// the agent of the role under `home`, replacing the copies SpecWeave made before, and removes
/// the copies of this project that no role lists any more. Folders without the marker are never
/// touched.
pub fn sync_skills(project: &Project, library_skills: &Path, home: &Path) -> Result<SkillsReport> {
    let mut report = SkillsReport::default();
    let mut wanted: BTreeMap<PathBuf, Vec<&str>> = BTreeMap::new();
    for (role_name, role) in &project.roles {
        if role.skills.is_empty() {
            continue;
        }
        let Some(directory) = agent_skills_directory(&role.agent, home) else {
            report.problems.push(format!(
                "Role `{role_name}`: SpecWeave does not know where agent `{}` reads skills.",
                role.agent
            ));
            continue;
        };
        wanted
            .entry(directory)
            .or_default()
            .extend(role.skills.iter().map(String::as_str));
    }
    for directory in known_directories(home) {
        wanted.entry(directory).or_default();
    }

    let owner = format!("project: {}", project.name);
    for (directory, skills) in &wanted {
        for &skill in skills {
            let source = library_skills.join(skill);
            if !source.join(SKILL_FILE).is_file() {
                report.problems.push(format!(
                    "Skill `{skill}` is not in {}.",
                    library_skills.display()
                ));
                continue;
            }
            let target = directory.join(skill);
            let existing = marker_of(&target);
            if target.exists()
                && !existing
                    .as_deref()
                    .is_some_and(|marker| owned_by(marker, &owner))
            {
                report.problems.push(format!(
                    "{} is not a copy SpecWeave made for this project: it is left as it is.",
                    target.display()
                ));
                continue;
            }
            let content =
                fingerprint(&source).with_context(|| format!("reading skill `{skill}`"))?;
            let marker = format!("{owner}\ncontent: {content}\n");
            if existing.as_deref() == Some(marker.as_str()) {
                continue;
            }
            copy_skill(&source, &target, &marker)
                .with_context(|| format!("copying skill `{skill}` to {}", target.display()))?;
            report
                .installed
                .push((skill.to_string(), directory.clone()));
        }
        let Ok(entries) = std::fs::read_dir(directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let listed = skills.iter().any(|skill| name == **skill);
            let ours = marker_of(&path).is_some_and(|marker| owned_by(&marker, &owner));
            if !listed && ours {
                std::fs::remove_dir_all(&path)
                    .with_context(|| format!("removing {}", path.display()))?;
                report.removed.push(path);
            }
        }
    }
    Ok(report)
}

fn known_directories(home: &Path) -> Vec<PathBuf> {
    ["claude-acp", "codex-acp"]
        .into_iter()
        .filter_map(|agent| agent_skills_directory(agent, home))
        .collect()
}

/// The marker of a skill folder copied by SpecWeave: the project it belongs to and the
/// fingerprint of the content it was copied with.
fn marker_of(directory: &Path) -> Option<String> {
    std::fs::read_to_string(directory.join(MARKER_FILE)).ok()
}

fn owned_by(marker: &str, owner: &str) -> bool {
    marker.lines().next() == Some(owner)
}

/// The SHA-256 of the relative paths and contents of the files of a skill, in path order.
fn fingerprint(source: &Path) -> Result<String> {
    fn collect(root: &Path, directory: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
        for entry in std::fs::read_dir(directory)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                collect(root, &entry.path(), files)?;
            } else if kind.is_file() {
                files.push(entry.path().strip_prefix(root)?.to_path_buf());
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    collect(source, source, &mut files)?;
    files.sort();
    let mut hasher = Sha256::new();
    for file in files {
        hasher.update(file.to_string_lossy().replace('\\', "/").as_bytes());
        hasher.update([0]);
        hasher.update(std::fs::read(source.join(&file))?);
        hasher.update([0]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// Replaces `target` with a copy of `source` and its marker.
fn copy_skill(source: &Path, target: &Path, marker: &str) -> Result<()> {
    if target.exists() {
        std::fs::remove_dir_all(target)?;
    }
    copy_directory(source, target)?;
    std::fs::write(target.join(MARKER_FILE), marker)?;
    Ok(())
}

/// Copies the files and folders of `source`; links are not followed.
fn copy_directory(source: &Path, target: &Path) -> Result<()> {
    std::fs::create_dir_all(target)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let destination = target.join(entry.file_name());
        if kind.is_dir() {
            copy_directory(&entry.path(), &destination)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), &destination)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn project(skills_for_reviewer: &str) -> Project {
        let source = format!(
            "---\nschema: 1\nname: Torven\nroles:\n  reviewer:\n    agent: claude-acp\n    skills: [{skills_for_reviewer}]\n  implementer:\n    agent: codex-acp\n    skills: [verify]\n---\n"
        );
        Project::parse(&source, PathBuf::from(".specweave/project.md")).expect("project")
    }

    fn write_skill(root: &Path, name: &str, body: &str) {
        let directory = root.join(name);
        std::fs::create_dir_all(directory.join("references")).expect("skill folder");
        std::fs::write(directory.join(SKILL_FILE), body).expect("skill");
        std::fs::write(directory.join("references").join("notes.md"), "notes").expect("reference");
    }

    #[test]
    fn skills_go_to_the_folder_of_each_agent_and_follow_the_project() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let library = directory.path().join("library/skills");
        let home = directory.path().join("home");
        write_skill(&library, "review", "v1");
        write_skill(&library, "sources", "sources");
        write_skill(&library, "verify", "verify");
        // A skill of the maintainer, with the name of a project skill, is left alone.
        let claude = home.join(".claude/skills");
        std::fs::create_dir_all(claude.join("sources")).expect("own skill");
        std::fs::write(claude.join("sources").join(SKILL_FILE), "mine").expect("own skill");

        let report =
            sync_skills(&project("review, sources, missing"), &library, &home).expect("sync");
        let codex = home.join(".agents/skills");
        // Folders in path order: `.agents` before `.claude`.
        assert_eq!(
            report.installed,
            vec![
                ("verify".to_string(), codex.clone()),
                ("review".to_string(), claude.clone()),
            ]
        );
        assert_eq!(report.problems.len(), 2, "{:?}", report.problems);
        assert!(report.problems[0].contains("sources"));
        assert!(report.problems[1].contains("`missing` is not in"));
        assert_eq!(
            std::fs::read_to_string(claude.join("review").join(SKILL_FILE)).expect("copy"),
            "v1"
        );
        assert_eq!(
            std::fs::read_to_string(claude.join("review/references/notes.md")).expect("copy"),
            "notes"
        );
        assert_eq!(
            std::fs::read_to_string(claude.join("sources").join(SKILL_FILE)).expect("own"),
            "mine"
        );

        // An unchanged skill is not copied again.
        let report = sync_skills(&project("review"), &library, &home).expect("sync");
        assert_eq!(report.installed, Vec::new());

        // A new version replaces the copy; a skill no role lists any more goes.
        write_skill(&library, "review", "v2");
        let report = sync_skills(&project("review"), &library, &home).expect("sync");
        assert_eq!(
            report.installed,
            vec![("review".to_string(), claude.clone())]
        );
        assert_eq!(
            std::fs::read_to_string(claude.join("review").join(SKILL_FILE)).expect("copy"),
            "v2"
        );
        let report = sync_skills(&project(""), &library, &home).expect("sync");
        assert_eq!(report.removed, vec![claude.join("review")]);
        assert!(!claude.join("review").exists());
        assert!(claude.join("sources").exists());
        assert!(codex.join("verify").exists());
    }

    #[test]
    fn copies_of_other_projects_stay() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let library = directory.path().join("library/skills");
        let home = directory.path().join("home");
        write_skill(&library, "review", "ours");
        let other = home.join(".claude/skills/review");
        std::fs::create_dir_all(&other).expect("other copy");
        std::fs::write(other.join(SKILL_FILE), "theirs").expect("skill");
        std::fs::write(other.join(MARKER_FILE), "project: Other\n").expect("marker");
        let report = sync_skills(&project("review"), &library, &home).expect("sync");
        assert!(
            report
                .problems
                .iter()
                .any(|problem| problem.contains("not a copy SpecWeave made for this project")),
            "{:?}",
            report.problems
        );
        sync_skills(&project(""), &library, &home).expect("sync");
        assert_eq!(
            std::fs::read_to_string(other.join(SKILL_FILE)).expect("theirs"),
            "theirs"
        );
    }

    #[test]
    fn agents_without_a_known_folder_are_reported() {
        let source =
            "---\nschema: 1\nname: X\nroles:\n  helper:\n    agent: gemini\n    skills: [a]\n---\n";
        let project = Project::parse(source, PathBuf::from("p.md")).expect("project");
        let directory = tempfile::tempdir().expect("temporary directory");
        let report = sync_skills(&project, directory.path(), directory.path()).expect("sync");
        assert_eq!(
            report.problems,
            vec![
                "Role `helper`: SpecWeave does not know where agent `gemini` reads skills."
                    .to_string()
            ]
        );
    }
}

//! The skills of a project: `SKILL.md` folders in the `skills/` folder of its documentation
//! library and in the skills folders of its plugins, each naming the roles it is for in `metadata.roles` of its YAML header, copied into
//! the folder where the agent of each role reads its personal skills. Each copy carries a marker
//! file, so that only copies SpecWeave made are updated or removed.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result};
use sha2::{Digest as _, Sha256};

use serde::Deserialize;

use crate::{Project, split_header};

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

/// Copies each skill of `library_skills` into the folder of the agent of every role of
/// `project` the skill names, under `home`, replacing the copies SpecWeave made before, and
/// removes the copies of this project that no skill assigns any more. Folders without the
/// marker, or with the marker of another project, are never touched.
pub fn sync_skills(project: &Project, sources: &[PathBuf], home: &Path) -> Result<SkillsReport> {
    let mut report = SkillsReport::default();
    let mut wanted: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
    for directory in known_directories(home) {
        wanted.entry(directory).or_default();
    }
    // Each skill by name with the folder it comes from: the first of `sources` that has it.
    let mut found: BTreeMap<String, (PathBuf, Vec<String>)> = BTreeMap::new();
    for source in sources {
        for (skill, roles) in library_skills_with_roles(source, &mut report)? {
            match found.get(&skill) {
                Some((first, _)) => report.problems.push(format!(
                    "Skill `{skill}` is both in {} and in {}: the first is used.",
                    first.display(),
                    source.display()
                )),
                None => {
                    found.insert(skill, (source.clone(), roles));
                }
            }
        }
    }
    let mut unknown_agents = Vec::new();
    for (skill, (_, roles)) in &found {
        let skill = skill.clone();
        let roles = roles.clone();
        for role_name in roles {
            // A role the project does not have means the skill is not for this project.
            let Some(role) = project.roles.get(&role_name) else {
                continue;
            };
            let Some(directory) = agent_skills_directory(&role.agent, home) else {
                if !unknown_agents.contains(&role_name) {
                    report.problems.push(format!(
                        "Role `{role_name}`: SpecWeave does not know where agent `{}` reads skills.",
                        role.agent
                    ));
                    unknown_agents.push(role_name);
                }
                continue;
            };
            let skills = wanted.entry(directory).or_default();
            if !skills.contains(&skill) {
                skills.push(skill.clone());
            }
        }
    }

    let owner = format!("project: {}", project.name);
    for (directory, skills) in &wanted {
        for skill in skills {
            let Some((origin, _)) = found.get(skill) else {
                continue;
            };
            let source = origin.join(skill);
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
            report.installed.push((skill.clone(), directory.clone()));
        }
        let Ok(entries) = std::fs::read_dir(directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let listed = skills.iter().any(|skill| name == skill.as_str());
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

#[derive(Deserialize)]
struct SkillHeader {
    #[serde(default)]
    metadata: SkillMetadata,
}

#[derive(Default, Deserialize)]
struct SkillMetadata {
    /// The roles the skill is for, such as `reviewer` or `implementer`.
    #[serde(default)]
    roles: Vec<String>,
}

/// The skills of the library, by folder name, with the roles each names; a library without a
/// `skills` folder has none. A skill whose header cannot be read is reported.
fn library_skills_with_roles(
    library_skills: &Path,
    report: &mut SkillsReport,
) -> Result<Vec<(String, Vec<String>)>> {
    let Ok(entries) = std::fs::read_dir(library_skills) else {
        return Ok(Vec::new());
    };
    let mut skills = Vec::new();
    for entry in entries {
        let entry = entry?;
        let skill_file = entry.path().join(SKILL_FILE);
        if !entry.file_type()?.is_dir() || !skill_file.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let source = std::fs::read_to_string(&skill_file)
            .with_context(|| format!("reading {}", skill_file.display()))?;
        let header = source
            .strip_prefix("---\n")
            .or_else(|| source.strip_prefix("---\r\n"))
            .and_then(split_header)
            .map(|(yaml, _)| serde_yaml::from_str::<SkillHeader>(yaml));
        match header {
            Some(Ok(header)) => skills.push((name, header.metadata.roles)),
            Some(Err(error)) => report.problems.push(format!(
                "Skill `{name}`: its header cannot be read ({error})."
            )),
            None => report
                .problems
                .push(format!("Skill `{name}`: SKILL.md has no YAML header.")),
        }
    }
    skills.sort();
    Ok(skills)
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

    fn project() -> Project {
        let source = "---\nschema: 1\nname: Torven\nroles:\n  reviewer:\n    agent: claude-acp\n  implementer:\n    agent: codex-acp\n---\n";
        Project::parse(source, PathBuf::from(".specweave/project.md")).expect("project")
    }

    fn write_skill(root: &Path, name: &str, roles: &str, body: &str) {
        let directory = root.join(name);
        std::fs::create_dir_all(directory.join("references")).expect("skill folder");
        std::fs::write(
            directory.join(SKILL_FILE),
            format!("---\nname: {name}\ndescription: >\n  A skill.\nmetadata:\n  roles: [{roles}]\n---\n\n{body}\n"),
        )
        .expect("skill");
        std::fs::write(directory.join("references").join("notes.md"), "notes").expect("reference");
    }

    fn body(path: &Path) -> String {
        let text = std::fs::read_to_string(path.join(SKILL_FILE)).expect("skill");
        text.lines().last().unwrap_or_default().to_string()
    }

    #[test]
    fn skills_go_to_the_agents_of_the_roles_they_name() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let library = directory.path().join("library/skills");
        let home = directory.path().join("home");
        write_skill(&library, "review", "reviewer", "v1");
        write_skill(&library, "sources", "reviewer, implementer", "sources");
        write_skill(&library, "verify", "implementer", "verify");
        write_skill(&library, "elsewhere", "designer", "for another project");
        // A skill of the maintainer, with the name of a project skill, is left alone.
        let claude = home.join(".claude/skills");
        let codex = home.join(".agents/skills");
        std::fs::create_dir_all(codex.join("verify")).expect("own skill");
        std::fs::write(codex.join("verify").join(SKILL_FILE), "mine").expect("own skill");

        let report = sync_skills(&project(), std::slice::from_ref(&library), &home).expect("sync");
        // Folders in path order: `.agents` before `.claude`.
        assert_eq!(
            report.installed,
            vec![
                ("sources".to_string(), codex.clone()),
                ("review".to_string(), claude.clone()),
                ("sources".to_string(), claude.clone()),
            ]
        );
        assert_eq!(report.problems.len(), 1, "{:?}", report.problems);
        assert!(report.problems[0].contains("verify"));
        assert_eq!(body(&claude.join("review")), "v1");
        assert_eq!(
            std::fs::read_to_string(claude.join("review/references/notes.md")).expect("copy"),
            "notes"
        );
        assert_eq!(
            std::fs::read_to_string(codex.join("verify").join(SKILL_FILE)).expect("own"),
            "mine"
        );
        assert!(!claude.join("elsewhere").exists());

        // An unchanged skill is not copied again.
        let report = sync_skills(&project(), std::slice::from_ref(&library), &home).expect("sync");
        assert_eq!(report.installed, Vec::new());

        // A new version replaces the copy; a skill assigned to no role of the project goes.
        write_skill(&library, "review", "reviewer", "v2");
        let report = sync_skills(&project(), std::slice::from_ref(&library), &home).expect("sync");
        assert_eq!(
            report.installed,
            vec![("review".to_string(), claude.clone())]
        );
        assert_eq!(body(&claude.join("review")), "v2");
        write_skill(&library, "review", "", "v2");
        let report = sync_skills(&project(), std::slice::from_ref(&library), &home).expect("sync");
        assert_eq!(report.removed, vec![claude.join("review")]);
        assert!(claude.join("sources").exists());
    }

    #[test]
    fn copies_of_other_projects_stay() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let library = directory.path().join("library/skills");
        let home = directory.path().join("home");
        write_skill(&library, "review", "reviewer", "ours");
        let other = home.join(".claude/skills/review");
        std::fs::create_dir_all(&other).expect("other copy");
        std::fs::write(other.join(SKILL_FILE), "theirs").expect("skill");
        std::fs::write(other.join(MARKER_FILE), "project: Other\n").expect("marker");
        let report = sync_skills(&project(), std::slice::from_ref(&library), &home).expect("sync");
        assert!(
            report
                .problems
                .iter()
                .any(|problem| problem.contains("not a copy SpecWeave made for this project")),
            "{:?}",
            report.problems
        );
        write_skill(&library, "review", "", "ours");
        sync_skills(&project(), std::slice::from_ref(&library), &home).expect("sync");
        assert_eq!(
            std::fs::read_to_string(other.join(SKILL_FILE)).expect("theirs"),
            "theirs"
        );
    }

    #[test]
    fn unreadable_skills_and_unknown_agents_are_reported() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let library = directory.path().join("skills");
        std::fs::create_dir_all(library.join("plain")).expect("folder");
        std::fs::write(library.join("plain").join(SKILL_FILE), "no header").expect("skill");
        write_skill(&library, "helper", "helper", "help");
        let source = "---\nschema: 1\nname: X\nroles:\n  helper:\n    agent: gemini\n---\n";
        let project = Project::parse(source, PathBuf::from("p.md")).expect("project");
        let report =
            sync_skills(&project, std::slice::from_ref(&library), directory.path()).expect("sync");
        assert_eq!(
            report.problems,
            vec![
                "Skill `plain`: SKILL.md has no YAML header.".to_string(),
                "Role `helper`: SpecWeave does not know where agent `gemini` reads skills."
                    .to_string(),
            ]
        );
        assert_eq!(
            sync_skills(&project, &[directory.path().join("none")], directory.path())
                .expect("sync"),
            SkillsReport::default()
        );
    }
}

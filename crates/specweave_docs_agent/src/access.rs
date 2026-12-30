//! Which code libraries each agent may read, and how much of each: from its role in the
//! project file of the workspace (`specweave_project::code_access`). The built-in agent gets
//! tools limited to them; an external agent gets the MCP server with only their indexes.

use std::path::PathBuf;

use gpui::{App, Entity};
use project::Project;
use specweave_docs::refs::LicenseClass;
use specweave_docs_ui::RefsStore;
use specweave_project::CodeAccess;

/// The argument of a code index of which the server may serve only the permissive code.
pub(crate) const REFS_ARGUMENT: &str = "--refs";
/// The argument of a code index of which the server may serve all the code.
pub(crate) const REFS_ALL_ARGUMENT: &str = "--refs-all";

/// The project file of the first folder of `project`. An invalid file is an error: the caller
/// gives no code library then, since a typo must not widen what an agent reads.
pub(crate) fn project_file(
    project: &Entity<Project>,
    cx: &App,
) -> anyhow::Result<Option<specweave_project::Project>> {
    let root = project
        .read(cx)
        .visible_worktrees(cx)
        .next()
        .map(|worktree| worktree.read(cx).abs_path().to_path_buf());
    match root {
        Some(root) => specweave_project::Project::load(&root),
        None => Ok(None),
    }
}

/// The searchable code libraries that `agent` may read in `project`, by name, with their index
/// files and the least strict class of code it may see in each.
pub(crate) fn code_libraries_for(
    agent: &str,
    project: &Entity<Project>,
    cx: &App,
) -> Vec<(String, PathBuf, LicenseClass)> {
    let Some(store) = RefsStore::try_global(cx) else {
        return Vec::new();
    };
    let searchable = store.read(cx).searchable();
    if searchable.is_empty() {
        return Vec::new();
    }
    let project_file = match project_file(project, cx) {
        Ok(project_file) => project_file,
        Err(error) => {
            log::warn!("{error:#}: no code library is given to the agents");
            return Vec::new();
        }
    };
    searchable
        .into_iter()
        .filter_map(|(name, index)| {
            let class = class_of(specweave_project::code_access(
                project_file.as_ref(),
                agent,
                &name,
            ))?;
            Some((name, index, class))
        })
        .collect()
}

fn class_of(access: CodeAccess) -> Option<LicenseClass> {
    match access {
        CodeAccess::None => None,
        CodeAccess::Permissive => Some(LicenseClass::Permissive),
        CodeAccess::All => Some(LicenseClass::Copyleft),
    }
}

/// `arguments` of the MCP server with the code indexes of `libraries` in place of any it had.
pub(crate) fn with_code_arguments(
    arguments: &[String],
    libraries: &[(String, PathBuf, LicenseClass)],
) -> Vec<String> {
    let mut result = Vec::with_capacity(arguments.len() + libraries.len() * 2);
    let mut arguments = arguments.iter();
    while let Some(argument) = arguments.next() {
        if argument == REFS_ARGUMENT || argument == REFS_ALL_ARGUMENT {
            arguments.next();
        } else {
            result.push(argument.clone());
        }
    }
    for (_, index, class) in libraries {
        result.push(
            match class {
                LicenseClass::Permissive => REFS_ARGUMENT,
                LicenseClass::Copyleft => REFS_ALL_ARGUMENT,
            }
            .to_string(),
        );
        result.push(index.to_string_lossy().into_owned());
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_receives_each_library_with_the_code_it_may_serve() {
        let arguments: Vec<String> = ["--index", "docs.db", "--refs", "stale.db"]
            .map(str::to_string)
            .to_vec();
        let libraries = vec![
            (
                "refs".to_string(),
                PathBuf::from("refs.db"),
                LicenseClass::Copyleft,
            ),
            (
                "vendor".to_string(),
                PathBuf::from("vendor.db"),
                LicenseClass::Permissive,
            ),
        ];
        assert_eq!(
            with_code_arguments(&arguments, &libraries),
            [
                "--index",
                "docs.db",
                "--refs-all",
                "refs.db",
                "--refs",
                "vendor.db"
            ]
        );
        // With no library, only the documentation index remains.
        assert_eq!(with_code_arguments(&arguments, &[]), ["--index", "docs.db"]);
    }

    #[test]
    fn access_turns_into_the_classes_of_code() {
        assert_eq!(class_of(CodeAccess::None), None);
        assert_eq!(
            class_of(CodeAccess::Permissive),
            Some(LicenseClass::Permissive)
        );
        assert_eq!(class_of(CodeAccess::All), Some(LicenseClass::Copyleft));
    }
}

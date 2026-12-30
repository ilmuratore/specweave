//! Code reference libraries: source code of other projects, pinned to a commit, with the class of
//! its license. The catalog says what each entry is; `script/sync-refs` downloads the entries into
//! `sources/<id>`, [`CodeLibrary::check`] verifies what was downloaded and [`CodeIndex`] makes it
//! searchable.

mod chunks;
pub mod contamination;
mod index;
mod licenses;

use std::{
    collections::HashSet,
    fs::File,
    io::Read as _,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

pub use index::{
    CodeExcerpt, CodeHit, CodeIndex, CodeIndexStatus, CodeQuery, CodeUpdateProgress,
    CodeUpdateReport, IndexedCodeFile, MAX_READ_LINES, code_citation,
};
pub use licenses::{LicenseClass, license_class};

use crate::library::library_path;

const CATALOG_FILE: &str = "catalog.json";
const CATALOG_SCHEMA: u32 = 1;
const CATALOG_KIND: &str = "code";
/// Where `script/sync-refs` puts the entries, one folder per id.
pub const SOURCES_DIR: &str = "sources";
const SPDX_TAG: &str = "SPDX-License-Identifier:";
/// The license tag is looked for in the head of each file, as the SPDX convention places it there.
const SPDX_HEAD_BYTES: usize = 4096;

/// A code reference library: its catalog and the entries that can be indexed.
#[derive(Debug)]
pub struct CodeLibrary {
    root: PathBuf,
    name: String,
    entries: Vec<CodeEntry>,
    rejected: Vec<RejectedEntry>,
}

/// One project, or part of a project, of the library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeEntry {
    pub id: String,
    pub project: String,
    pub url: String,
    pub commit: String,
    /// Files and folders of the project that the entry covers, relative to its root.
    pub paths: Vec<String>,
    /// The SPDX license expression of the entry.
    pub license: String,
    /// The class declared in the catalog, never less strict than the license.
    pub class: LicenseClass,
}

/// An entry of the catalog that is not indexed, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RejectedEntry {
    pub id: String,
    pub reason: String,
}

/// What is wrong with the downloaded copy of an entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EntryProblem {
    /// `sources/<id>` does not exist: `script/sync-refs` has not been run.
    NotDownloaded,
    /// The copy is not at the commit of the catalog.
    WrongCommit { expected: String, actual: String },
    /// A path of the entry is not in the copy.
    PathMissing(String),
    /// A file of a permissive entry declares a license that is copyleft or not recognized.
    FileLicense { path: String, license: String },
}

impl std::fmt::Display for EntryProblem {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EntryProblem::NotDownloaded => {
                write!(formatter, "not downloaded: run script/sync-refs")
            }
            EntryProblem::WrongCommit { expected, actual } => write!(
                formatter,
                "at commit {actual}, the catalog says {expected}: run script/sync-refs"
            ),
            EntryProblem::PathMissing(path) => write!(formatter, "{path} is not in the copy"),
            EntryProblem::FileLicense { path, license } => write!(
                formatter,
                "{path} declares {license}, which is not permissive"
            ),
        }
    }
}

/// The result of checking the downloaded copy of an entry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EntryCheck {
    /// Files of the entry that were read.
    pub files: usize,
    /// Files with an `SPDX-License-Identifier` tag.
    pub tagged: usize,
    pub problems: Vec<EntryProblem>,
}

#[derive(Deserialize)]
struct Catalog {
    schema: u32,
    kind: Option<String>,
    name: String,
    entries: Vec<CatalogEntry>,
}

#[derive(Deserialize)]
struct CatalogEntry {
    id: String,
    project: String,
    url: String,
    commit: String,
    paths: Vec<String>,
    license: String,
    class: Option<String>,
}

impl CodeLibrary {
    /// Reads `catalog.json` of `root`. A malformed catalog is an error; an entry that cannot be
    /// indexed is listed in [`CodeLibrary::rejected`] with the reason.
    pub fn load(root: &Path) -> Result<Self> {
        let catalog_path = root.join(CATALOG_FILE);
        let text = std::fs::read_to_string(&catalog_path)
            .with_context(|| format!("reading {}", catalog_path.display()))?;
        let catalog: Catalog = serde_json::from_str(&text)
            .with_context(|| format!("parsing {}", catalog_path.display()))?;
        if catalog.schema != CATALOG_SCHEMA {
            bail!(
                "{} has schema {}, expected {CATALOG_SCHEMA}",
                catalog_path.display(),
                catalog.schema
            );
        }
        if catalog.kind.as_deref() != Some(CATALOG_KIND) {
            bail!(
                "{} is not a code library: its kind must be \"{CATALOG_KIND}\"",
                catalog_path.display()
            );
        }
        if catalog.name.trim().is_empty() {
            bail!("{} has no name", catalog_path.display());
        }

        let mut ids = HashSet::new();
        let mut entries = Vec::new();
        let mut rejected = Vec::new();
        for entry in catalog.entries {
            if !ids.insert(entry.id.clone()) {
                bail!("{}: duplicate id {}", catalog_path.display(), entry.id);
            }
            let id = entry.id.clone();
            match validate(entry) {
                Ok(entry) => entries.push(entry),
                Err(reason) => rejected.push(RejectedEntry { id, reason }),
            }
        }
        Ok(Self {
            root: root.to_path_buf(),
            name: catalog.name,
            entries,
            rejected,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The name of the library, as the project file names it.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The entries that can be indexed.
    pub fn entries(&self) -> &[CodeEntry] {
        &self.entries
    }

    pub fn rejected(&self) -> &[RejectedEntry] {
        &self.rejected
    }

    /// The folder where `script/sync-refs` downloads `entry`.
    pub fn entry_dir(&self, entry: &CodeEntry) -> PathBuf {
        self.root.join(SOURCES_DIR).join(&entry.id)
    }

    /// Checks the downloaded copy of `entry`: the commit, its paths and, for a permissive entry,
    /// the license each file declares. A file without a tag takes the license of the entry.
    pub fn check(&self, entry: &CodeEntry) -> Result<EntryCheck> {
        let directory = self.entry_dir(entry);
        let mut check = EntryCheck::default();
        if !directory.is_dir() {
            check.problems.push(EntryProblem::NotDownloaded);
            return Ok(check);
        }
        let actual = head_commit(&directory)?;
        if actual != entry.commit {
            check.problems.push(EntryProblem::WrongCommit {
                expected: entry.commit.clone(),
                actual,
            });
        }
        for path in &entry.paths {
            if !library_path(&directory, path)?.exists() {
                check.problems.push(EntryProblem::PathMissing(path.clone()));
            }
        }
        for file in self.entry_files(entry)? {
            check.files += 1;
            let Some(license) = file_license(&file)? else {
                continue;
            };
            check.tagged += 1;
            if entry.class == LicenseClass::Permissive
                && license_class(&license) != Some(LicenseClass::Permissive)
            {
                check.problems.push(EntryProblem::FileLicense {
                    path: display_path(&directory, &file),
                    license,
                });
            }
        }
        Ok(check)
    }

    /// The files under the paths of `entry` in its copy, sorted and each once, without the git
    /// internals of the copy. Paths that are missing contribute nothing.
    fn entry_files(&self, entry: &CodeEntry) -> Result<Vec<PathBuf>> {
        let directory = self.entry_dir(entry);
        let mut files = Vec::new();
        for path in &entry.paths {
            let full = library_path(&directory, path)?;
            if full.exists() {
                collect_files(&full, &mut files)?;
            }
        }
        files.sort();
        files.dedup();
        Ok(files)
    }
}

fn validate(entry: CatalogEntry) -> std::result::Result<CodeEntry, String> {
    if !is_valid_id(&entry.id) {
        return Err(format!(
            "id {:?} must use only lowercase letters, digits, '-', '_' and '.'",
            entry.id
        ));
    }
    if !(entry.url.starts_with("https://") || entry.url.starts_with("file://")) {
        return Err(format!(
            "url {} must start with https:// or file://",
            entry.url
        ));
    }
    if !is_full_commit(&entry.commit) {
        return Err(format!(
            "commit {} must be 40 lowercase hexadecimal digits",
            entry.commit
        ));
    }
    if entry.paths.is_empty() {
        return Err("no paths".to_string());
    }
    let mut seen = HashSet::new();
    for path in &entry.paths {
        if library_path(Path::new(""), path).is_err() {
            return Err(format!(
                "path {path} must be relative and inside the project"
            ));
        }
        if !seen.insert(path.as_str()) {
            return Err(format!("path {path} is listed twice"));
        }
    }
    let Some(license) = license_class(&entry.license) else {
        return Err(format!("license {} is not recognized", entry.license));
    };
    let class = match entry.class.as_deref() {
        None => return Err("no license class".to_string()),
        Some("permissive") => LicenseClass::Permissive,
        Some("copyleft") => LicenseClass::Copyleft,
        Some(other) => {
            return Err(format!(
                "class {other} is neither \"permissive\" nor \"copyleft\""
            ));
        }
    };
    // Declaring a permissive license copyleft is stricter, and allowed; the reverse is not.
    if class == LicenseClass::Permissive && license == LicenseClass::Copyleft {
        return Err(format!(
            "class permissive, but license {} is copyleft",
            entry.license
        ));
    }
    Ok(CodeEntry {
        id: entry.id,
        project: entry.project,
        url: entry.url,
        commit: entry.commit,
        paths: entry.paths,
        license: entry.license,
        class,
    })
}

fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('.')
        && id.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_' | b'.')
        })
}

fn is_full_commit(commit: &str) -> bool {
    commit.len() == 40
        && commit
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// The commit checked out in `directory`. `script/sync-refs` leaves the copy detached, so HEAD
/// holds the commit itself; a branch is reported as such.
fn head_commit(directory: &Path) -> Result<String> {
    let dot_git = directory.join(".git");
    let git_dir = if dot_git.is_file() {
        let text = std::fs::read_to_string(&dot_git)
            .with_context(|| format!("reading {}", dot_git.display()))?;
        let target = text
            .trim()
            .strip_prefix("gitdir:")
            .with_context(|| format!("{} does not name a git directory", dot_git.display()))?
            .trim();
        directory.join(target)
    } else {
        dot_git
    };
    let head_path = git_dir.join("HEAD");
    let head = std::fs::read_to_string(&head_path)
        .with_context(|| format!("reading {}", head_path.display()))?;
    Ok(head.trim().to_string())
}

fn collect_files(path: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let metadata =
        std::fs::symlink_metadata(path).with_context(|| format!("reading {}", path.display()))?;
    if metadata.is_file() {
        out.push(path.to_path_buf());
    } else if metadata.is_dir() {
        for entry in
            std::fs::read_dir(path).with_context(|| format!("reading {}", path.display()))?
        {
            let entry = entry.with_context(|| format!("reading {}", path.display()))?;
            if entry.file_name() == ".git" {
                continue;
            }
            collect_files(&entry.path(), out)?;
        }
    }
    // Symbolic links are not followed: they could lead outside the entry.
    Ok(())
}

/// The license expression of the `SPDX-License-Identifier` tag in the head of `path`, if any.
fn file_license(path: &Path) -> Result<Option<String>> {
    let mut head = Vec::with_capacity(SPDX_HEAD_BYTES);
    File::open(path)
        .with_context(|| format!("opening {}", path.display()))?
        .take(SPDX_HEAD_BYTES as u64)
        .read_to_end(&mut head)
        .with_context(|| format!("reading {}", path.display()))?;
    let head = String::from_utf8_lossy(&head);
    Ok(head.lines().find_map(|line| {
        let (_, rest) = line.split_once(SPDX_TAG)?;
        let expression = rest
            .trim()
            .trim_end_matches("*/")
            .trim_end_matches("-->")
            .trim();
        (!expression.is_empty()).then(|| expression.to_string())
    }))
}

fn display_path(directory: &Path, file: &Path) -> String {
    file.strip_prefix(directory)
        .unwrap_or(file)
        .to_string_lossy()
        .replace('\\', "/")
}

#[cfg(test)]
mod tests;

use std::{
    collections::HashSet,
    fs::File,
    io::{Read as _, Seek as _, SeekFrom},
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};

const CATALOG_FILE: &str = "catalog.json";
const CATALOG_SCHEMA: u32 = 1;
const MIRROR_DIR: &str = "torven";
const MIRROR_SOURCE_FILE: &str = "SOURCE.json";
const MIRROR_DOCS_DIR: &str = "docs";
const LFS_POINTER_PREFIX: &[u8] = b"version https://git-lfs.github.com/spec/v1";
const LFS_POINTER_MAX_BYTES: u64 = 1024;

/// A local clone of `torven-docs`: the PDF catalog and the mirror of Torven's documentation.
#[derive(Debug)]
pub struct Library {
    root: PathBuf,
    sources: Vec<Source>,
    mirror: Option<Mirror>,
}

/// The commit of the Torven repository that the documentation mirror was copied from.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Mirror {
    pub commit: String,
    pub date: String,
}

impl Mirror {
    pub fn short_commit(&self) -> &str {
        self.commit.get(..7).unwrap_or(&self.commit)
    }
}

/// One document of the library, as the catalog or the mirror describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// The catalog id of a PDF, or the path of a mirrored file relative to the Torven repository.
    pub key: String,
    pub kind: SourceKind,
    pub title: String,
    /// The catalog revision of a PDF, or the short mirror commit of a Markdown file.
    pub revision: String,
    pub path: PathBuf,
    /// The SHA-256 recorded in the catalog; mirrored files have none.
    pub expected_sha256: Option<String>,
    pub vendor: Option<String>,
    pub set: Option<String>,
    pub document_kind: Option<String>,
    pub relevance: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
    Pdf,
    Markdown,
}

impl SourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SourceKind::Pdf => "pdf",
            SourceKind::Markdown => "markdown",
        }
    }
}

/// Why a document of the library cannot be indexed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileProblem {
    Missing,
    /// The file is a Git LFS pointer: `git lfs pull` has not been run.
    LfsPointer,
    Sha256Mismatch {
        expected: String,
        actual: String,
    },
}

impl std::fmt::Display for FileProblem {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FileProblem::Missing => write!(formatter, "file missing"),
            FileProblem::LfsPointer => {
                write!(
                    formatter,
                    "Git LFS pointer: run `git lfs pull` in the library"
                )
            }
            FileProblem::Sha256Mismatch { expected, actual } => {
                write!(
                    formatter,
                    "SHA-256 {actual} differs from the catalog ({expected})"
                )
            }
        }
    }
}

#[derive(Deserialize)]
struct Catalog {
    schema: u32,
    documents: Vec<CatalogEntry>,
}

#[derive(Deserialize)]
struct CatalogEntry {
    id: String,
    title: String,
    revision: String,
    path: String,
    sha256: String,
    vendor: Option<String>,
    set: Option<String>,
    kind: Option<String>,
    relevance: Option<String>,
}

impl Library {
    /// Reads `catalog.json` and, if present, the documentation mirror of `root`.
    pub fn load(root: &Path) -> Result<Self> {
        let catalog_path = root.join(CATALOG_FILE);
        let catalog_text = std::fs::read_to_string(&catalog_path)
            .with_context(|| format!("reading {}", catalog_path.display()))?;
        let catalog: Catalog = serde_json::from_str(&catalog_text)
            .with_context(|| format!("parsing {}", catalog_path.display()))?;
        if catalog.schema != CATALOG_SCHEMA {
            bail!(
                "{} has schema {}, expected {CATALOG_SCHEMA}",
                catalog_path.display(),
                catalog.schema
            );
        }

        let mut keys = HashSet::new();
        let mut sources = Vec::with_capacity(catalog.documents.len());
        for entry in catalog.documents {
            if !keys.insert(entry.id.clone()) {
                bail!("{}: duplicate id {}", catalog_path.display(), entry.id);
            }
            let path = library_path(root, &entry.path)
                .with_context(|| format!("{}: document {}", catalog_path.display(), entry.id))?;
            sources.push(Source {
                key: entry.id,
                kind: SourceKind::Pdf,
                title: entry.title,
                revision: entry.revision,
                path,
                expected_sha256: Some(entry.sha256.to_ascii_lowercase()),
                vendor: entry.vendor,
                set: entry.set,
                document_kind: entry.kind,
                relevance: entry.relevance,
            });
        }

        let mirror = load_mirror(root)?;
        if let Some(mirror) = &mirror {
            let docs = root.join(MIRROR_DIR).join(MIRROR_DOCS_DIR);
            let mut markdown = Vec::new();
            collect_markdown(&docs, &mut markdown)?;
            markdown.sort();
            for path in markdown {
                let relative = path
                    .strip_prefix(root.join(MIRROR_DIR))
                    .context("mirrored file outside the mirror")?;
                let key = relative
                    .to_str()
                    .with_context(|| format!("{} is not valid UTF-8", path.display()))?
                    .replace('\\', "/");
                sources.push(Source {
                    title: key.clone(),
                    key,
                    kind: SourceKind::Markdown,
                    revision: mirror.short_commit().to_string(),
                    path,
                    expected_sha256: None,
                    vendor: Some("Torven".to_string()),
                    set: None,
                    document_kind: Some("torven-doc".to_string()),
                    relevance: Some("target".to_string()),
                });
            }
        }

        Ok(Self {
            root: root.to_path_buf(),
            sources,
            mirror,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn sources(&self) -> &[Source] {
        &self.sources
    }

    pub fn mirror(&self) -> Option<&Mirror> {
        self.mirror.as_ref()
    }
}

/// Checks a PDF of the catalog before indexing and returns its SHA-256.
pub fn verify_file(source: &Source) -> Result<std::result::Result<String, FileProblem>> {
    let mut file = match File::open(&source.path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Err(FileProblem::Missing));
        }
        Err(error) => {
            return Err(error).with_context(|| format!("opening {}", source.path.display()));
        }
    };
    let length = file
        .metadata()
        .with_context(|| format!("reading metadata of {}", source.path.display()))?
        .len();
    if length <= LFS_POINTER_MAX_BYTES {
        let mut head = Vec::new();
        file.read_to_end(&mut head)
            .with_context(|| format!("reading {}", source.path.display()))?;
        if head.starts_with(LFS_POINTER_PREFIX) {
            return Ok(Err(FileProblem::LfsPointer));
        }
        file.seek(SeekFrom::Start(0))
            .with_context(|| format!("reading {}", source.path.display()))?;
    }

    let actual =
        sha256_of(&mut file).with_context(|| format!("hashing {}", source.path.display()))?;
    match &source.expected_sha256 {
        Some(expected) if *expected != actual => Ok(Err(FileProblem::Sha256Mismatch {
            expected: expected.clone(),
            actual,
        })),
        _ => Ok(Ok(actual)),
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn sha256_of(reader: &mut impl std::io::Read) -> std::io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Resolves a catalog path, refusing absolute paths and paths that leave the library.
fn library_path(root: &Path, relative: &str) -> Result<PathBuf> {
    let relative = Path::new(relative);
    if relative.is_absolute()
        || relative
            .components()
            .any(|component| !matches!(component, std::path::Component::Normal(_)))
    {
        bail!(
            "path {} must be relative and inside the library",
            relative.display()
        );
    }
    Ok(root.join(relative))
}

fn load_mirror(root: &Path) -> Result<Option<Mirror>> {
    let path = root.join(MIRROR_DIR).join(MIRROR_SOURCE_FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("reading {}", path.display())),
    };
    let mirror =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    Ok(Some(mirror))
}

fn collect_markdown(directory: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(error).with_context(|| format!("reading {}", directory.display()));
        }
    };
    for entry in entries {
        let entry = entry.with_context(|| format!("reading {}", directory.display()))?;
        let file_type = entry
            .file_type()
            .with_context(|| format!("reading {}", entry.path().display()))?;
        let path = entry.path();
        if file_type.is_dir() {
            collect_markdown(&path, out)?;
        } else if file_type.is_file() && path.extension().is_some_and(|extension| extension == "md")
        {
            out.push(path);
        }
    }
    Ok(())
}

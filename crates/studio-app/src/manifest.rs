//! Versioned, maintainer-curated library release manifests.
//!
//! SHA-256 confirms that local bytes match the manifest entry; it does not prove who produced
//! those bytes or whether the document is technically current.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{self, Read},
    path::{Component, Path, PathBuf},
};

pub const MANIFEST_SCHEMA_VERSION: u32 = 1;
const HASH_BUFFER_BYTES: usize = 128 * 1024;
const MAX_PDF_PARSER_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LibraryReleaseManifest {
    pub schema_version: u32,
    pub release: LibraryRelease,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LibraryRelease {
    pub id: String,
    pub title: String,
    pub published: Option<String>,
    pub notes: ReleaseNotes,
    pub entries: Vec<ManifestEntry>,
    #[serde(default)]
    pub code_repositories: Vec<CodeRepositoryRelease>,
    #[serde(default)]
    pub distribution: DistributionLinks,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct ReleaseNotes {
    #[serde(default)]
    pub added_document_ids: Vec<String>,
    #[serde(default)]
    pub updated_document_ids: Vec<String>,
    #[serde(default)]
    pub removed_document_ids: Vec<String>,
    #[serde(default)]
    pub replaced_document_ids: Vec<String>,
    #[serde(default)]
    pub summary: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ManifestEntry {
    pub id: String,
    pub title: String,
    pub producer: String,
    pub category: String,
    #[serde(default)]
    pub family: Option<String>,
    #[serde(default)]
    pub architecture: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub revision: Option<String>,
    #[serde(default)]
    pub published: Option<String>,
    #[serde(default)]
    pub file_name: Option<String>,
    #[serde(default)]
    pub relative_path: Option<PathBuf>,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub publication_url: Option<String>,
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub restrictions: Option<String>,
    pub state: ManifestEntryState,
    #[serde(default)]
    pub replaces: Vec<String>,
    #[serde(default)]
    pub previous_entry_ids: Vec<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ManifestEntryState {
    Added,
    Updated,
    Removed,
    Replaced,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CodeRepositoryRelease {
    pub url: String,
    #[serde(default)]
    pub commit: Option<String>,
    #[serde(default)]
    pub committed: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct DistributionLinks {
    #[serde(default)]
    pub full_package_url: Option<String>,
    #[serde(default)]
    pub incremental_package_urls: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ManifestValidationReport {
    pub manifest_id: String,
    pub schema_version: u32,
    pub valid_and_current: Vec<String>,
    pub updated: Vec<String>,
    pub missing: Vec<String>,
    pub hash_mismatches: Vec<String>,
    pub revision_mismatches: Vec<ManifestRevisionMismatch>,
    pub invalid_files: Vec<ManifestFileIssue>,
    pub removed: Vec<String>,
    pub replaced: Vec<String>,
    pub manifest_errors: Vec<String>,
    pub integrity_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ManifestRevisionMismatch {
    pub entry_id: String,
    pub previous_revision: Option<String>,
    pub current_revision: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ManifestFileIssue {
    pub entry_id: String,
    pub path: Option<PathBuf>,
    pub reason: String,
}

impl ManifestValidationReport {
    pub fn is_valid(&self) -> bool {
        self.manifest_errors.is_empty()
            && self.missing.is_empty()
            && self.hash_mismatches.is_empty()
            && self.revision_mismatches.is_empty()
            && self.invalid_files.is_empty()
    }
}

pub fn load_manifest(path: &Path) -> Result<LibraryReleaseManifest, String> {
    let bytes = std::fs::read(path)
        .map_err(|error| format!("could not read manifest {}: {error}", path.display()))?;
    let manifest: LibraryReleaseManifest = serde_json::from_slice(&bytes)
        .map_err(|error| format!("invalid manifest {}: {error}", path.display()))?;
    Ok(manifest)
}

pub fn validate_manifest_directory(
    root: &Path,
    manifest: &LibraryReleaseManifest,
) -> ManifestValidationReport {
    validate_manifest_directory_against(root, manifest, None)
}

pub fn validate_manifest_directory_against(
    root: &Path,
    manifest: &LibraryReleaseManifest,
    previous: Option<&LibraryReleaseManifest>,
) -> ManifestValidationReport {
    let mut report = ManifestValidationReport {
        manifest_id: manifest.release.id.clone(),
        schema_version: manifest.schema_version,
        valid_and_current: Vec::new(),
        updated: Vec::new(),
        missing: Vec::new(),
        hash_mismatches: Vec::new(),
        revision_mismatches: compare_revisions(manifest, previous),
        invalid_files: Vec::new(),
        removed: Vec::new(),
        replaced: Vec::new(),
        manifest_errors: validate_manifest_structure(manifest),
        integrity_note: "SHA-256 confirms the file bytes match this manifest; it does not authenticate the producer.".into(),
    };
    if !report.manifest_errors.is_empty() {
        return report;
    }

    let canonical_root = match root.canonicalize() {
        Ok(path) => Some(path),
        Err(error) => {
            report.manifest_errors.push(format!(
                "library root {} is not accessible: {error}",
                root.display()
            ));
            None
        }
    };
    let Some(canonical_root) = canonical_root else {
        return report;
    };

    for entry in &manifest.release.entries {
        match entry.state {
            ManifestEntryState::Removed => {
                report.removed.push(entry.id.clone());
                continue;
            }
            ManifestEntryState::Replaced => {
                report.replaced.push(entry.id.clone());
                continue;
            }
            ManifestEntryState::Added | ManifestEntryState::Updated => {}
        }
        let relative = entry.relative_path.as_deref().expect("structure checked");
        let path = canonical_root.join(relative);
        let canonical_path = match path.canonicalize() {
            Ok(path) if path.starts_with(&canonical_root) && path.is_file() => path,
            Ok(_) => {
                report.invalid_files.push(issue(
                    entry,
                    "resolved path is outside the library root or is not a regular file",
                ));
                continue;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                report.missing.push(entry.id.clone());
                continue;
            }
            Err(error) => {
                report
                    .invalid_files
                    .push(issue(entry, &format!("could not access file: {error}")));
                continue;
            }
        };
        if entry.file_name.as_deref() != canonical_path.file_name().and_then(|name| name.to_str()) {
            report.invalid_files.push(issue(
                entry,
                "file_name does not match the file at relative_path",
            ));
            continue;
        }
        if is_pdf_entry(entry) {
            match validate_pdf(&canonical_path) {
                Ok(()) => {}
                Err(reason) => {
                    report.invalid_files.push(issue(entry, &reason));
                    continue;
                }
            }
        }
        let expected_hash = entry.sha256.as_deref().expect("structure checked");
        match sha256_file(&canonical_path) {
            Ok(actual_hash) if actual_hash.eq_ignore_ascii_case(expected_hash) => {
                if entry.state == ManifestEntryState::Updated {
                    report.updated.push(entry.id.clone());
                } else {
                    report.valid_and_current.push(entry.id.clone());
                }
            }
            Ok(_) => report.hash_mismatches.push(entry.id.clone()),
            Err(error) => report
                .invalid_files
                .push(issue(entry, &format!("could not hash file: {error}"))),
        }
    }
    report
}

fn compare_revisions(
    current: &LibraryReleaseManifest,
    previous: Option<&LibraryReleaseManifest>,
) -> Vec<ManifestRevisionMismatch> {
    let Some(previous) = previous else {
        return Vec::new();
    };
    let previous_by_id = previous
        .release
        .entries
        .iter()
        .map(|entry| (entry.id.as_str(), entry))
        .collect::<BTreeMap<_, _>>();
    current
        .release
        .entries
        .iter()
        .filter_map(|entry| {
            let old = previous_by_id.get(entry.id.as_str())?;
            let changed = entry.version != old.version || entry.revision != old.revision;
            let expected_update = entry.state == ManifestEntryState::Updated;
            let reason = if expected_update && !changed {
                Some("entry is marked updated but its version and revision did not change")
            } else if changed && !expected_update && entry.state != ManifestEntryState::Replaced {
                Some("version or revision changed but entry is not marked updated")
            } else {
                None
            }?;
            Some(ManifestRevisionMismatch {
                entry_id: entry.id.clone(),
                previous_revision: old.revision.clone().or(old.version.clone()),
                current_revision: entry.revision.clone().or(entry.version.clone()),
                reason: reason.into(),
            })
        })
        .collect()
}

pub fn validate_manifest_structure(manifest: &LibraryReleaseManifest) -> Vec<String> {
    let mut errors = Vec::new();
    if manifest.schema_version != MANIFEST_SCHEMA_VERSION {
        errors.push(format!(
            "unsupported manifest schema_version {}; supported version is {}",
            manifest.schema_version, MANIFEST_SCHEMA_VERSION
        ));
    }
    if manifest.release.id.trim().is_empty() || manifest.release.title.trim().is_empty() {
        errors.push("release id and title must be non-empty".into());
    }
    let mut ids = BTreeSet::new();
    for entry in &manifest.release.entries {
        if entry.id.trim().is_empty() || !ids.insert(entry.id.as_str()) {
            errors.push(format!("entry ID is empty or duplicated: {:?}", entry.id));
        }
        for (field, value) in [
            ("title", entry.title.as_str()),
            ("producer", entry.producer.as_str()),
            ("category", entry.category.as_str()),
        ] {
            if value.trim().is_empty() {
                errors.push(format!("entry {} has an empty {field}", entry.id));
            }
        }
        match entry.state {
            ManifestEntryState::Removed | ManifestEntryState::Replaced => {
                if entry.state == ManifestEntryState::Replaced && entry.replaces.is_empty() {
                    errors.push(format!(
                        "replaced entry {} must reference at least one previous entry",
                        entry.id
                    ));
                }
            }
            ManifestEntryState::Added | ManifestEntryState::Updated => {
                let Some(relative) = entry.relative_path.as_deref() else {
                    errors.push(format!("entry {} is missing relative_path", entry.id));
                    continue;
                };
                if !safe_relative_path(relative) {
                    errors.push(format!("entry {} has an unsafe relative_path", entry.id));
                }
                if entry.file_name.as_deref().is_none_or(str::is_empty) {
                    errors.push(format!("entry {} is missing file_name", entry.id));
                }
                if entry.sha256.as_deref().is_none_or(|hash| !is_sha256(hash)) {
                    errors.push(format!("entry {} has an invalid SHA-256", entry.id));
                }
            }
        }
    }
    for entry in &manifest.release.entries {
        for previous in entry.replaces.iter().chain(&entry.previous_entry_ids) {
            if !ids.contains(previous.as_str()) {
                errors.push(format!(
                    "entry {} references unknown previous entry {}",
                    entry.id, previous
                ));
            }
        }
    }
    let entries_by_id = manifest
        .release
        .entries
        .iter()
        .map(|entry| (entry.id.as_str(), entry))
        .collect::<BTreeMap<_, _>>();
    for entry in &manifest.release.entries {
        if entry.state == ManifestEntryState::Updated
            && entry.previous_entry_ids.iter().any(|previous_id| {
                entries_by_id
                    .get(previous_id.as_str())
                    .is_some_and(|previous| {
                        entry.version == previous.version && entry.revision == previous.revision
                    })
            })
        {
            errors.push(format!(
                "updated entry {} has the same version and revision as a referenced previous entry",
                entry.id
            ));
        }
    }
    let states = manifest
        .release
        .entries
        .iter()
        .map(|entry| (entry.id.as_str(), entry.state))
        .collect::<BTreeMap<_, _>>();
    for (state, ids) in [
        (
            ManifestEntryState::Added,
            &manifest.release.notes.added_document_ids,
        ),
        (
            ManifestEntryState::Updated,
            &manifest.release.notes.updated_document_ids,
        ),
        (
            ManifestEntryState::Removed,
            &manifest.release.notes.removed_document_ids,
        ),
        (
            ManifestEntryState::Replaced,
            &manifest.release.notes.replaced_document_ids,
        ),
    ] {
        let mut noted = BTreeSet::new();
        for id in ids {
            if !noted.insert(id.as_str()) {
                errors.push(format!("release notes list duplicate document ID {id}"));
            }
            if states.get(id.as_str()) != Some(&state) {
                errors.push(format!(
                    "release notes list {id} under a state that does not match its entry"
                ));
            }
        }
        for (id, actual_state) in &states {
            if *actual_state == state && !noted.contains(id) {
                errors.push(format!(
                    "entry {id} is missing from release notes for state {state:?}"
                ));
            }
        }
    }
    errors
}

fn validate_pdf(path: &Path) -> Result<(), String> {
    let mut file = File::open(path).map_err(|error| format!("could not open PDF: {error}"))?;
    let mut signature = [0; 5];
    file.read_exact(&mut signature)
        .map_err(|_| "file does not contain a complete PDF signature".to_owned())?;
    if &signature != b"%PDF-" {
        return Err("file extension says PDF but the PDF signature is missing".into());
    }
    studio_indexer::parsers::parse_path(path, "pdf", MAX_PDF_PARSER_BYTES)
        .map(|_| ())
        .map_err(|error| format!("PDF parser rejected file: {error}"))
}

fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0; HASH_BUFFER_BYTES];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
    }
    Ok(format!("{:x}", digest.finalize()))
}

fn safe_relative_path(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && path
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
}

fn is_pdf_entry(entry: &ManifestEntry) -> bool {
    entry
        .file_name
        .as_deref()
        .is_some_and(|name| name.to_ascii_lowercase().ends_with(".pdf"))
        || entry
            .relative_path
            .as_deref()
            .and_then(Path::extension)
            .is_some_and(|extension| extension.to_string_lossy().eq_ignore_ascii_case("pdf"))
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn issue(entry: &ManifestEntry, reason: &str) -> ManifestFileIssue {
    ManifestFileIssue {
        entry_id: entry.id.clone(),
        path: entry.relative_path.clone(),
        reason: reason.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::dictionary;

    fn temp_dir() -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "specweave-manifest-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn manifest(entry: ManifestEntry) -> LibraryReleaseManifest {
        let mut notes = ReleaseNotes::default();
        match entry.state {
            ManifestEntryState::Added => notes.added_document_ids.push(entry.id.clone()),
            ManifestEntryState::Updated => notes.updated_document_ids.push(entry.id.clone()),
            ManifestEntryState::Removed => notes.removed_document_ids.push(entry.id.clone()),
            ManifestEntryState::Replaced => notes.replaced_document_ids.push(entry.id.clone()),
        }
        LibraryReleaseManifest {
            schema_version: MANIFEST_SCHEMA_VERSION,
            release: LibraryRelease {
                id: "synthetic-release".into(),
                title: "Synthetic library release".into(),
                published: None,
                notes,
                entries: vec![entry],
                code_repositories: vec![CodeRepositoryRelease {
                    url: "https://example.invalid/repository".into(),
                    commit: Some("0123456789abcdef".into()),
                    committed: Some("2026-01-02".into()),
                }],
                distribution: DistributionLinks::default(),
            },
        }
    }

    fn entry(path: &str, file_name: &str, hash: &str, state: ManifestEntryState) -> ManifestEntry {
        ManifestEntry {
            id: "synthetic-doc".into(),
            title: "Synthetic document".into(),
            producer: "Synthetic Producer".into(),
            category: "Architecture".into(),
            family: Some("Example".into()),
            architecture: Some("x86-64".into()),
            version: None,
            revision: Some("1".into()),
            published: Some("2026-01-01".into()),
            file_name: Some(file_name.into()),
            relative_path: Some(PathBuf::from(path)),
            sha256: Some(hash.into()),
            publication_url: Some("https://example.invalid/publication".into()),
            license: Some("Synthetic test license".into()),
            restrictions: None,
            state,
            replaces: Vec::new(),
            previous_entry_ids: Vec::new(),
        }
    }

    fn pdf_bytes() -> Vec<u8> {
        let mut document = lopdf::Document::with_version("1.7");
        let pages_id = document.new_object_id();
        let page_id = document.new_object_id();
        let content_id = document.add_object(lopdf::Stream::new(
            lopdf::dictionary! {},
            b"BT /F1 12 Tf (synthetic PDF) Tj ET".to_vec(),
        ));
        let font_id = document.add_object(lopdf::dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica"
        });
        let resources_id = document
            .add_object(lopdf::dictionary! { "Font" => lopdf::dictionary! { "F1" => font_id } });
        document.objects.insert(
            page_id,
            lopdf::Object::Dictionary(lopdf::dictionary! {
                "Type" => "Page", "Parent" => pages_id, "MediaBox" => vec![0.into(), 0.into(), 300.into(), 300.into()],
                "Contents" => content_id, "Resources" => resources_id,
            }),
        );
        document.objects.insert(
            pages_id,
            lopdf::dictionary! { "Type" => "Pages", "Kids" => vec![page_id.into()], "Count" => 1 }
                .into(),
        );
        let catalog_id =
            document.add_object(lopdf::dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        document.trailer.set("Root", catalog_id);
        let mut bytes = Vec::new();
        document.save_to(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn validates_pdf_signature_parser_and_manifest_hash_together() {
        let root = temp_dir();
        let bytes = pdf_bytes();
        std::fs::write(root.join("manual.pdf"), &bytes).unwrap();
        let hash = format!("{:x}", Sha256::digest(&bytes));
        let report = validate_manifest_directory(
            &root,
            &manifest(entry(
                "manual.pdf",
                "manual.pdf",
                &hash,
                ManifestEntryState::Added,
            )),
        );
        assert_eq!(report.valid_and_current, ["synthetic-doc"]);
        assert!(report.invalid_files.is_empty());
        assert!(report.is_valid());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn rejects_html_saved_as_pdf_even_when_manifest_hash_matches() {
        let root = temp_dir();
        let bytes = b"<html>not a PDF</html>";
        std::fs::write(root.join("manual.pdf"), bytes).unwrap();
        let hash = format!("{:x}", Sha256::digest(bytes));
        let report = validate_manifest_directory(
            &root,
            &manifest(entry(
                "manual.pdf",
                "manual.pdf",
                &hash,
                ManifestEntryState::Added,
            )),
        );
        assert!(report.valid_and_current.is_empty());
        assert!(report.invalid_files[0].reason.contains("signature"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn reports_missing_hash_mismatch_removed_and_replaced_entries() {
        let root = temp_dir();
        std::fs::write(root.join("present.txt"), b"wrong bytes").unwrap();
        std::fs::write(root.join("new.txt"), b"new document").unwrap();
        let mut missing = entry(
            "missing.txt",
            "missing.txt",
            &"a".repeat(64),
            ManifestEntryState::Added,
        );
        missing.id = "missing-doc".into();
        let mut changed = entry(
            "present.txt",
            "present.txt",
            &"b".repeat(64),
            ManifestEntryState::Updated,
        );
        changed.id = "changed-doc".into();
        changed.revision = Some("2".into());
        changed.previous_entry_ids.push("old-doc".into());
        let mut old = entry("", "", "", ManifestEntryState::Replaced);
        old.id = "old-doc".into();
        old.replaces.push("new-doc".into());
        let mut new = entry(
            "new.txt",
            "new.txt",
            &format!("{:x}", Sha256::digest(b"new document")),
            ManifestEntryState::Added,
        );
        new.id = "new-doc".into();
        new.previous_entry_ids.push("old-doc".into());
        let mut value = manifest(missing.clone());
        value.release.entries = vec![missing, changed, old, new];
        value.release.notes.added_document_ids = vec!["missing-doc".into(), "new-doc".into()];
        value.release.notes.updated_document_ids = vec!["changed-doc".into()];
        value.release.notes.replaced_document_ids = vec!["old-doc".into()];
        let report = validate_manifest_directory(&root, &value);
        assert!(report.missing.contains(&"missing-doc".into()));
        assert!(report.hash_mismatches.contains(&"changed-doc".into()));
        assert!(report.replaced.contains(&"old-doc".into()));
        assert!(report.valid_and_current.contains(&"new-doc".into()));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn rejects_traversal_and_keeps_distribution_links_optional() {
        let entry = entry(
            "../escape.pdf",
            "escape.pdf",
            &"c".repeat(64),
            ManifestEntryState::Added,
        );
        let value = manifest(entry);
        assert!(
            validate_manifest_structure(&value)
                .iter()
                .any(|error| error.contains("unsafe relative_path"))
        );
        assert_eq!(value.release.distribution.full_package_url, None);
        assert!(
            value
                .release
                .distribution
                .incremental_package_urls
                .is_empty()
        );
    }

    #[test]
    fn compares_revisions_only_against_an_explicit_previous_manifest() {
        let previous_entry = entry(
            "manual.pdf",
            "manual.pdf",
            &"a".repeat(64),
            ManifestEntryState::Added,
        );
        let previous = manifest(previous_entry.clone());
        let mut current_entry = previous_entry.clone();
        current_entry.state = ManifestEntryState::Updated;
        current_entry.version = Some("2".into());
        current_entry.revision = Some("2".into());
        let current = manifest(current_entry.clone());
        assert!(
            validate_manifest_directory_against(Path::new("."), &current, None)
                .revision_mismatches
                .is_empty()
        );
        assert!(
            validate_manifest_directory_against(Path::new("."), &current, Some(&previous))
                .revision_mismatches
                .is_empty()
        );

        current_entry.version = previous_entry.version;
        current_entry.revision = previous_entry.revision;
        let unchanged_but_updated = manifest(current_entry);
        let mismatch = validate_manifest_directory_against(
            Path::new("."),
            &unchanged_but_updated,
            Some(&previous),
        );
        assert_eq!(mismatch.revision_mismatches.len(), 1);
        assert!(
            mismatch.revision_mismatches[0]
                .reason
                .contains("did not change")
        );
    }

    #[test]
    fn serializes_and_loads_versioned_manifest_without_fabricated_distribution_urls() {
        let root = temp_dir();
        let value = manifest(entry(
            "manual.pdf",
            "manual.pdf",
            &"d".repeat(64),
            ManifestEntryState::Added,
        ));
        let path = root.join("manifest.json");
        std::fs::write(&path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
        assert_eq!(load_manifest(&path).unwrap(), value);
        let _ = std::fs::remove_dir_all(root);
    }
}

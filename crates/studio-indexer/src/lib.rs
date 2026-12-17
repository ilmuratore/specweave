use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    time::UNIX_EPOCH,
};
use studio_core::{CancellationToken, Result, StudioError};
use studio_database::studio::{IndexChunk, IndexDocument, IndexPage, StudioStore};

pub mod parsers;

pub const SCANNER_SCHEMA_VERSION: u32 = 2;
pub const DEFAULT_MAX_FILES: usize = 1_000_000;
pub const DEFAULT_MAX_DEPTH: usize = 32;
pub const DEFAULT_MAX_TEXT_BYTES: u64 = 16 * 1024 * 1024;
pub const DEFAULT_EXCLUDED_DIRECTORIES: &[&str] = &[
    ".git",
    "target",
    ".specweave",
    "node_modules",
    "__pycache__",
    "_audit",
    "audit",
    "reports",
    "logs",
    "cache",
    "backups",
    "downloads",
    "quarantine",
    ".vendor",
    ".dependency-bootstrap",
    "dist",
    "build",
    "bin",
    "obj",
];
pub const DEFAULT_EXCLUDED_EXTENSIONS: &[&str] = &[
    "exe", "dll", "sys", "so", "dylib", "obj", "lib", "pdb", "class", "jar", "bin", "elf", "pe",
];
const HASH_BUFFER_BYTES: usize = 128 * 1024;
const CHUNK_BYTES: usize = 4096;

#[derive(Debug, Clone)]
pub struct ScanConfig {
    pub root: PathBuf,
    pub cache_path: PathBuf,
    pub max_files: usize,
    pub max_depth: usize,
    pub max_text_bytes: u64,
    pub excluded_directories: HashSet<String>,
    pub excluded_extensions: HashSet<String>,
}

impl ScanConfig {
    pub fn new(root: impl Into<PathBuf>, cache_path: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            cache_path: cache_path.into(),
            max_files: DEFAULT_MAX_FILES,
            max_depth: DEFAULT_MAX_DEPTH,
            max_text_bytes: DEFAULT_MAX_TEXT_BYTES,
            excluded_directories: DEFAULT_EXCLUDED_DIRECTORIES
                .iter()
                .map(|name| (*name).to_owned())
                .collect(),
            excluded_extensions: DEFAULT_EXCLUDED_EXTENSIONS
                .iter()
                .map(|extension| (*extension).to_owned())
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum ParserSupport {
    Supported { parser: String, version: String },
    Unsupported { reason: String },
    LimitExceeded { reason: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileRecord {
    pub relative_path: String,
    pub original_name: String,
    pub format: String,
    pub size_bytes: u64,
    pub modified_unix_ns: Option<u128>,
    pub sha256: String,
    pub document_id: String,
    pub parser: ParserSupport,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Modified { previous_sha256: String },
    Unchanged,
    Moved { previous_path: String },
    Removed { previous_sha256: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScannedFile {
    pub record: FileRecord,
    pub change: ChangeKind,
    pub duplicate_of: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScanSummary {
    pub total_files: usize,
    pub hashed_files: usize,
    pub resumed_checkpoint_files: usize,
    pub added: usize,
    pub modified: usize,
    pub unchanged: usize,
    pub moved: usize,
    pub duplicate_files: usize,
    pub removed: usize,
    pub unsupported: usize,
    pub bytes_hashed: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScanReport {
    pub schema_version: u32,
    pub root: String,
    pub files: Vec<ScannedFile>,
    pub removed_paths: Vec<String>,
    pub summary: ScanSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Cache {
    schema_version: u32,
    root: String,
    entries: BTreeMap<String, FileRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Pending {
    schema_version: u32,
    root: String,
    scanned: BTreeMap<String, FileRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanProgress {
    pub completed: usize,
    pub total: usize,
    pub relative_path: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum IndexPhase {
    Scanning,
    Indexing,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IndexProgress {
    pub phase: IndexPhase,
    pub completed: usize,
    pub total: usize,
    pub relative_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DocumentFailure {
    pub relative_path: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IndexOperationReport {
    pub scan: ScanReport,
    pub indexed: usize,
    pub relocated: usize,
    pub existing_or_duplicate: usize,
    pub unsupported: usize,
    pub failures: Vec<DocumentFailure>,
}

pub fn scan(
    config: &ScanConfig,
    cancellation: &CancellationToken,
    mut progress: impl FnMut(ScanProgress),
) -> Result<ScanReport> {
    if config.max_files == 0 || config.max_depth == 0 {
        return Err(StudioError(
            "I limiti di scansione devono essere maggiori di zero".into(),
        ));
    }
    let root = config.root.canonicalize()?;
    if !root.is_dir() {
        return Err(StudioError(
            "La radice della scansione non è una directory".into(),
        ));
    }
    let root_text = root.to_string_lossy().replace('\\', "/");
    let mut paths = Vec::new();
    collect_files(&root, &root, 0, config, &mut paths, cancellation)?;
    paths.sort();
    if paths.len() > config.max_files {
        return Err(StudioError(format!(
            "Numero file oltre il limite configurato: {} > {}",
            paths.len(),
            config.max_files
        )));
    }

    let cache_path = config.cache_path.clone();
    let pending_path = sidecar_path(&cache_path, "pending");
    let previous = if cache_path.exists() {
        let value = read_json::<Cache>(&cache_path)?;
        if value.schema_version != SCANNER_SCHEMA_VERSION {
            return Err(StudioError(format!(
                "Versione cache {} non supportata; versione richiesta {}",
                value.schema_version, SCANNER_SCHEMA_VERSION
            )));
        }
        Some(value)
    } else {
        None
    };
    let old_entries = previous
        .filter(|value| value.root == root_text)
        .map(|value| value.entries)
        .unwrap_or_default();
    let pending_cache = if pending_path.exists() {
        let value = read_json::<Pending>(&pending_path)?;
        if value.schema_version != SCANNER_SCHEMA_VERSION {
            return Err(StudioError(format!(
                "Versione checkpoint {} non supportata; versione richiesta {}",
                value.schema_version, SCANNER_SCHEMA_VERSION
            )));
        }
        Some(value)
    } else {
        None
    };
    let mut pending = pending_cache
        .filter(|value| value.root == root_text)
        .unwrap_or(Pending {
            schema_version: SCANNER_SCHEMA_VERSION,
            root: root_text.clone(),
            scanned: BTreeMap::new(),
        });
    let active_paths: HashSet<_> = paths
        .iter()
        .map(|path| to_relative(&root, path))
        .collect::<Result<_>>()?;
    pending
        .scanned
        .retain(|path, _| active_paths.contains(path));
    let mut hashed_files = 0usize;
    let mut resumed_checkpoint_files = 0usize;
    let mut bytes_hashed = 0u64;
    let total = paths.len();

    for (index, absolute) in paths.iter().enumerate() {
        if cancellation.is_cancelled() {
            write_json_atomic(&pending_path, &pending)?;
            return Err(StudioError("SCANNING_CANCELLED_CHECKPOINT_SAVED".into()));
        }
        let relative = to_relative(&root, absolute)?;
        let metadata = fs::metadata(absolute)?;
        let size = metadata.len();
        let modified = modified_ns(&metadata);
        let checkpoint = pending
            .scanned
            .get(&relative)
            .filter(|entry| entry.size_bytes == size && entry.modified_unix_ns == modified);
        let checkpoint_id = checkpoint.map(|record| record.document_id.clone());
        if checkpoint.is_some() {
            resumed_checkpoint_files += 1;
        }
        let (sha256, bytes) = hash_file(absolute, cancellation)?;
        hashed_files += 1;
        bytes_hashed = bytes_hashed.saturating_add(bytes);
        let old_id = find_unique_old_identity(&old_entries, &sha256, &relative).or(checkpoint_id);
        let id = old_id.unwrap_or_else(|| document_id(&relative));
        let format = detect_format(absolute, &sha256)?;
        let record = FileRecord {
            relative_path: relative.clone(),
            original_name: absolute
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
            format: format.clone(),
            size_bytes: size,
            modified_unix_ns: modified,
            sha256,
            document_id: id,
            parser: parser_support(absolute, &format, size, config.max_text_bytes),
        };
        pending.scanned.insert(relative.clone(), record.clone());
        write_json_atomic(&pending_path, &pending)?;
        progress(ScanProgress {
            completed: index + 1,
            total,
            relative_path: relative,
        });
    }

    let current_paths: HashSet<_> = pending.scanned.keys().cloned().collect();
    let mut moved_old_paths = HashSet::new();
    let mut files = Vec::with_capacity(pending.scanned.len());
    let mut ids_by_hash: HashMap<String, String> = HashMap::new();
    for (path, record) in &pending.scanned {
        let change = match old_entries.get(path) {
            Some(old) if old.sha256 == record.sha256 => ChangeKind::Unchanged,
            Some(old) => ChangeKind::Modified {
                previous_sha256: old.sha256.clone(),
            },
            None => {
                let old_matches: Vec<_> = old_entries
                    .values()
                    .filter(|old| old.sha256 == record.sha256 && old.relative_path != *path)
                    .collect();
                if let [old] = old_matches.as_slice()
                    && !current_paths.contains(&old.relative_path)
                {
                    moved_old_paths.insert(old.relative_path.clone());
                    ChangeKind::Moved {
                        previous_path: old.relative_path.clone(),
                    }
                } else {
                    ChangeKind::Added
                }
            }
        };
        let duplicate_of = ids_by_hash.get(&record.sha256).cloned();
        if duplicate_of.is_none() {
            ids_by_hash.insert(record.sha256.clone(), path.clone());
        }
        files.push(ScannedFile {
            record: record.clone(),
            change,
            duplicate_of,
        });
    }
    let mut removed_paths: Vec<_> = old_entries
        .values()
        .filter(|old| {
            !current_paths.contains(&old.relative_path)
                && !moved_old_paths.contains(&old.relative_path)
        })
        .map(|old| old.relative_path.clone())
        .collect();
    removed_paths.sort();
    let mut summary = ScanSummary {
        total_files: files.len(),
        hashed_files,
        resumed_checkpoint_files,
        added: 0,
        modified: 0,
        unchanged: 0,
        moved: 0,
        duplicate_files: 0,
        removed: removed_paths.len(),
        unsupported: 0,
        bytes_hashed,
    };
    for file in &files {
        match file.change {
            ChangeKind::Added => summary.added += 1,
            ChangeKind::Modified { .. } => summary.modified += 1,
            ChangeKind::Unchanged => summary.unchanged += 1,
            ChangeKind::Moved { .. } => summary.moved += 1,
            ChangeKind::Removed { .. } => summary.removed += 1,
        }
        if file.duplicate_of.is_some() {
            summary.duplicate_files += 1;
        }
        if !matches!(file.record.parser, ParserSupport::Supported { .. }) {
            summary.unsupported += 1;
        }
    }
    write_json_atomic(
        &cache_path,
        &Cache {
            schema_version: SCANNER_SCHEMA_VERSION,
            root: root_text.clone(),
            entries: pending.scanned.clone(),
        },
    )?;
    if pending_path.exists() {
        fs::remove_file(pending_path)?;
    }
    Ok(ScanReport {
        schema_version: SCANNER_SCHEMA_VERSION,
        root: root_text,
        files,
        removed_paths,
        summary,
    })
}

pub fn to_index_document(
    root: &Path,
    library_id: &str,
    record: &FileRecord,
    max_text_bytes: u64,
) -> Result<Option<IndexDocument>> {
    let indexed_id = scoped_document_id(library_id, &record.document_id);
    if !matches!(record.parser, ParserSupport::Supported { .. }) {
        return Ok(None);
    }
    if record.size_bytes > max_text_bytes {
        return Ok(None);
    }
    let path = root.join(&record.relative_path);
    let (actual_sha256, actual_size) = hash_file(&path, &CancellationToken::default())?;
    if actual_size != record.size_bytes {
        return Err(StudioError(
            "Il file è cambiato dopo la scansione; ripetere l'indicizzazione".into(),
        ));
    }
    if actual_sha256 != record.sha256 {
        return Err(StudioError(
            "File modificato dopo la scansione; ripetere l'indicizzazione".into(),
        ));
    }
    let parsed = if record.format.eq_ignore_ascii_case("zip") {
        parsers::parse_path(&path, &record.format, max_text_bytes)?
    } else {
        let bytes = fs::read(&path)?;
        parsers::parse_bytes(
            &record.original_name,
            &record.format,
            &bytes,
            max_text_bytes,
        )?
    };
    let mut pages = Vec::new();
    let mut chunks = Vec::new();
    let mut ordinal = 0usize;
    for parsed_page in parsed.pages {
        let chunks_for_page = text_chunks(&parsed_page.text);
        if chunks_for_page.is_empty() {
            pages.push(IndexPage {
                physical_page: parsed_page.physical_page,
                printed_page: parsed_page.printed_page,
                section: parsed_page.section,
                locator: Some(parsed_page.locator),
                text: String::new(),
            });
            continue;
        }
        for (start, end) in chunks_for_page {
            let locator = if source_language(&record.format).is_some() {
                let line_start = parsed_page.text[..start]
                    .bytes()
                    .filter(|byte| *byte == b'\n')
                    .count()
                    + 1;
                let line_end = (line_start
                    + parsed_page.text[start..end]
                        .bytes()
                        .filter(|byte| *byte == b'\n')
                        .count())
                .max(line_start);
                format!(
                    "{}#lines:{line_start}-{line_end}#text:{start}-{end}",
                    parsed_page.locator
                )
            } else {
                format!("{}#text:{start}-{end}", parsed_page.locator)
            };
            let excerpt = &parsed_page.text[start..end];
            let label = format!("sw:{}:{}:{ordinal}", indexed_id, &record.sha256[..12]);
            pages.push(IndexPage {
                physical_page: parsed_page.physical_page,
                printed_page: parsed_page.printed_page.clone(),
                section: parsed_page.section.clone(),
                locator: Some(locator.clone()),
                text: excerpt.to_owned(),
            });
            chunks.push(IndexChunk {
                id: format!("{}:{}:{ordinal}", indexed_id, &record.sha256[..12]),
                label,
                locator,
                text: excerpt.to_owned(),
            });
            ordinal += 1;
        }
    }
    let title = Path::new(&record.original_name)
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let source_type = if source_language(&record.format).is_some() {
        "SOURCE_CODE"
    } else {
        "SOURCE_DOCUMENT"
    };
    let document_type = if source_type == "SOURCE_CODE" {
        "source_file"
    } else {
        "technical_document"
    };
    Ok(Some(IndexDocument {
        id: indexed_id,
        library_id: library_id.into(),
        path: record.relative_path.clone(),
        name: record.original_name.clone(),
        format: record.format.clone(),
        source_type: source_type.into(),
        document_type: document_type.into(),
        sha256: record.sha256.clone(),
        size_bytes: record.size_bytes,
        title,
        producer: None,
        revision: None,
        published: None,
        metadata_json: Some(
            serde_json::to_string(&serde_json::json!({
                "parser": parsed.metadata,
                "language": source_language(&record.format),
                "indexing_state": parsed.metadata.state
            }))
            .map_err(|error| StudioError(error.to_string()))?,
        ),
        pages,
        chunks,
    }))
}

/// Indexes one explicitly selected regular file without rescanning a library root.
/// `stable_identity` identifies a logical source across content revisions; the revision SHA256
/// remains immutable in the database, and older revisions are not redirected.
pub fn index_specific_file(
    store: &StudioStore,
    root: &Path,
    library_id: &str,
    relative_path: &str,
    stable_identity: &str,
    max_text_bytes: u64,
    cancellation: &CancellationToken,
) -> Result<(String, bool)> {
    if cancellation.is_cancelled() {
        return Err(StudioError("INDEXING_CANCELLED".into()));
    }
    let root = root.canonicalize()?;
    let relative = Path::new(relative_path);
    if relative.is_absolute()
        || relative.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(StudioError(
            "Percorso relativo di indicizzazione non sicuro".into(),
        ));
    }
    let absolute = root.join(relative);
    let metadata = fs::symlink_metadata(&absolute)?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(StudioError(
            "Il documento deve essere un file regolare non simbolico".into(),
        ));
    }
    let absolute = absolute.canonicalize()?;
    if !absolute.starts_with(&root) {
        return Err(StudioError(
            "Il documento da indicizzare esce dalla radice".into(),
        ));
    }
    if metadata.len() > max_text_bytes {
        return Err(StudioError(format!(
            "Il documento supera il limite di indicizzazione di {max_text_bytes} byte"
        )));
    }
    let (sha256, size_bytes) = hash_file(&absolute, cancellation)?;
    let format = detect_format(&absolute, &sha256)?;
    let parser = parser_support(&absolute, &format, size_bytes, max_text_bytes);
    let record = FileRecord {
        relative_path: relative_path.replace('\\', "/"),
        original_name: absolute
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("document")
            .to_owned(),
        format,
        size_bytes,
        modified_unix_ns: modified_ns(&metadata),
        sha256,
        document_id: document_id(stable_identity),
        parser,
    };
    let Some(document) = to_index_document(&root, library_id, &record, max_text_bytes)? else {
        return Err(StudioError(
            "Parser non supportato per il documento acquisito".into(),
        ));
    };
    if cancellation.is_cancelled() {
        return Err(StudioError("INDEXING_CANCELLED".into()));
    }
    store.index_document(&document)
}

/// Shared CLI/desktop indexing workflow. A document write is transactional; cancellation keeps
/// successfully written revisions and the scanner checkpoint so a later run can resume.
pub fn index_library(
    store: &StudioStore,
    config: &ScanConfig,
    library_id: &str,
    cancellation: &CancellationToken,
    mut progress: impl FnMut(IndexProgress),
) -> Result<IndexOperationReport> {
    let scan_report = scan(config, cancellation, |item| {
        progress(IndexProgress {
            phase: IndexPhase::Scanning,
            completed: item.completed,
            total: item.total,
            relative_path: item.relative_path,
        });
    })?;
    let total = scan_report.files.len();
    let mut report = IndexOperationReport {
        scan: scan_report,
        indexed: 0,
        relocated: 0,
        existing_or_duplicate: 0,
        unsupported: 0,
        failures: Vec::new(),
    };
    for (index, entry) in report.scan.files.iter().enumerate() {
        if cancellation.is_cancelled() {
            return Err(StudioError(
                "Indexing cancelled; completed document transactions are preserved and the scan checkpoint can resume.".into(),
            ));
        }
        let indexed_id = scoped_document_id(library_id, &entry.record.document_id);
        let revision_exists = store.has_revision(&indexed_id, &entry.record.sha256)?;
        let moved = matches!(entry.change, ChangeKind::Moved { .. });
        if entry.duplicate_of.is_some() || (revision_exists && !moved) {
            report.existing_or_duplicate += 1;
        } else {
            match to_index_document(
                &config.root,
                library_id,
                &entry.record,
                config.max_text_bytes,
            ) {
                Ok(Some(document)) => match store.index_document(&document) {
                    Ok((_, true)) => report.relocated += 1,
                    Ok((_, false)) => report.indexed += 1,
                    Err(error) => report.failures.push(DocumentFailure {
                        relative_path: entry.record.relative_path.clone(),
                        error: error.to_string(),
                    }),
                },
                Ok(None) => report.unsupported += 1,
                Err(error) => report.failures.push(DocumentFailure {
                    relative_path: entry.record.relative_path.clone(),
                    error: error.to_string(),
                }),
            }
        }
        progress(IndexProgress {
            phase: IndexPhase::Indexing,
            completed: index + 1,
            total,
            relative_path: entry.record.relative_path.clone(),
        });
    }
    Ok(report)
}

fn collect_files(
    root: &Path,
    directory: &Path,
    depth: usize,
    config: &ScanConfig,
    output: &mut Vec<PathBuf>,
    cancellation: &CancellationToken,
) -> Result<()> {
    if cancellation.is_cancelled() {
        return Err(StudioError("SCANNING_CANCELLED_CHECKPOINT_SAVED".into()));
    }
    if depth > config.max_depth {
        return Err(StudioError(format!(
            "Profondità archivio/directory oltre il limite: {}",
            config.max_depth
        )));
    }
    let mut entries: Vec<_> = fs::read_dir(directory)?.collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if kind.is_dir() {
            if config.excluded_directories.contains(name.as_ref()) {
                continue;
            }
            collect_files(root, &entry.path(), depth + 1, config, output, cancellation)?;
        } else if kind.is_file() {
            if entry
                .path()
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| {
                    config
                        .excluded_extensions
                        .contains(&extension.to_ascii_lowercase())
                })
            {
                continue;
            }
            output.push(entry.path());
            if output.len() > config.max_files {
                return Err(StudioError(format!(
                    "Numero file oltre il limite configurato ({})",
                    config.max_files
                )));
            }
        }
    }
    let _ = root;
    Ok(())
}

fn to_relative(root: &Path, path: &Path) -> Result<String> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| StudioError("Percorso fuori dalla radice di scansione".into()))?;
    if relative.components().any(|component| {
        matches!(
            component,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    }) {
        return Err(StudioError("Percorso relativo non sicuro".into()));
    }
    Ok(relative.to_string_lossy().replace('\\', "/"))
}

fn hash_file(path: &Path, cancellation: &CancellationToken) -> Result<(String, u64)> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; HASH_BUFFER_BYTES];
    let mut count = 0u64;
    loop {
        if cancellation.is_cancelled() {
            return Err(StudioError("SCANNING_CANCELLED_CHECKPOINT_SAVED".into()));
        }
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        count = count.saturating_add(read as u64);
    }
    let hash = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok((hash, count))
}

fn detect_format(path: &Path, sha256: &str) -> Result<String> {
    let mut file = File::open(path)?;
    let mut signature = [0u8; 8];
    let count = file.read(&mut signature)?;
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    let filename = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let bytes = &signature[..count];
    Ok(if filename == "makefile" || filename == "gnumakefile" {
        "makefile".into()
    } else if filename == "cmakelists.txt" {
        "cmake".into()
    } else if bytes.starts_with(b"%PDF-") {
        "pdf".into()
    } else if bytes.starts_with(b"PK\x03\x04") {
        if ext == "xlsx" {
            "xlsx".into()
        } else {
            "zip".into()
        }
    } else if bytes.starts_with(b"MZ") {
        "pe".into()
    } else if bytes.starts_with(b"\x7fELF") {
        "elf".into()
    } else if bytes.starts_with(b"SQLite format 3\0") {
        "sqlite".into()
    } else if !ext.is_empty() {
        ext
    } else {
        format!("unknown-{}", &sha256[..8])
    })
}

fn parser_support(_path: &Path, format: &str, size: u64, max_text_bytes: u64) -> ParserSupport {
    let ext = format.to_ascii_lowercase();
    if matches!(
        ext.as_str(),
        "txt"
            | "md"
            | "markdown"
            | "rs"
            | "c"
            | "h"
            | "cc"
            | "cpp"
            | "hpp"
            | "asm"
            | "s"
            | "toml"
            | "json"
            | "xml"
            | "yaml"
            | "yml"
            | "csv"
            | "ps1"
            | "py"
            | "sh"
            | "bat"
            | "js"
            | "ts"
            | "go"
            | "java"
            | "cs"
            | "css"
            | "sql"
            | "lua"
            | "rb"
            | "php"
            | "swift"
            | "kt"
            | "dart"
            | "zig"
            | "ex"
            | "exs"
            | "html"
            | "htm"
            | "makefile"
            | "cmake"
            | "pdf"
            | "zip"
            | "xlsx"
            | "xls"
            | "xlsb"
            | "ods"
    ) {
        if size <= max_text_bytes {
            let parser = match ext.as_str() {
                "pdf" => "lopdf",
                "zip" => "zip",
                "xlsx" | "xls" | "xlsb" | "ods" => "calamine",
                "html" | "htm" => "scraper",
                "xml" => "quick-xml",
                "json" => "serde_json",
                "csv" => "csv-rfc4180",
                _ => "utf8-text",
            };
            ParserSupport::Supported {
                parser: parser.into(),
                version: match parser {
                    "lopdf" => "0.48.0",
                    "zip" => "9.9.0",
                    "calamine" => "0.40.0",
                    "scraper" => "0.27.0",
                    "quick-xml" => "0.42.0",
                    _ => "1",
                }
                .into(),
            }
        } else {
            ParserSupport::LimitExceeded {
                reason: format!("testo oltre il limite di {} byte", max_text_bytes),
            }
        }
    } else {
        let reason = match ext.as_str() {
            "7z" | "rar" | "tar" | "gz" => {
                "formato archivio non supportato; contenuto non eseguito"
            }
            _ => "formato senza parser registrato",
        };
        ParserSupport::Unsupported {
            reason: reason.into(),
        }
    }
}

fn text_chunks(text: &str) -> Vec<(usize, usize)> {
    let mut chunks = Vec::new();
    let mut start = 0usize;
    while start < text.len() {
        let mut end = (start + CHUNK_BYTES).min(text.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        if end == start {
            end = text[start..]
                .char_indices()
                .nth(1)
                .map(|(index, _)| start + index)
                .unwrap_or(text.len());
        }
        chunks.push((start, end));
        start = end;
    }
    chunks
}

fn source_language(format: &str) -> Option<&'static str> {
    Some(match format.to_ascii_lowercase().as_str() {
        "rs" => "Rust",
        "c" | "h" => "C",
        "cc" | "cpp" | "hpp" => "C++",
        "asm" | "s" => "Assembly",
        "ps1" => "PowerShell",
        "py" => "Python",
        "sh" | "bat" => "Shell",
        "js" => "JavaScript",
        "ts" => "TypeScript",
        "go" => "Go",
        "java" => "Java",
        "cs" => "C#",
        "css" => "CSS",
        "sql" => "SQL",
        "lua" => "Lua",
        "rb" => "Ruby",
        "php" => "PHP",
        "swift" => "Swift",
        "kt" => "Kotlin",
        "dart" => "Dart",
        "zig" => "Zig",
        "ex" | "exs" => "Elixir",
        "cmake" | "makefile" => "Build script",
        _ => return None,
    })
}

fn document_id(relative: &str) -> String {
    let hash = Sha256::digest(relative.as_bytes());
    format!(
        "file-{}",
        hash.iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    )
}

fn scoped_document_id(library_id: &str, file_id: &str) -> String {
    if library_id == "local-library" {
        return file_id.to_owned();
    }
    let mut hasher = Sha256::new();
    hasher.update(library_id.as_bytes());
    hasher.update([0]);
    hasher.update(file_id.as_bytes());
    format!(
        "file-{}",
        hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    )
}

fn find_unique_old_identity(
    old: &BTreeMap<String, FileRecord>,
    hash: &str,
    path: &str,
) -> Option<String> {
    let matches: Vec<_> = old
        .values()
        .filter(|entry| entry.sha256 == hash && entry.relative_path != path)
        .collect();
    (matches.len() == 1).then(|| matches[0].document_id.clone())
}

fn modified_ns(metadata: &fs::Metadata) -> Option<u128> {
    metadata
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|value| value.as_nanos())
}

fn sidecar_path(path: &Path, suffix: &str) -> PathBuf {
    let mut value = path.as_os_str().to_os_string();
    value.push(format!(".{suffix}.json"));
    PathBuf::from(value)
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T> {
    let bytes = fs::read(path)?;
    serde_json::from_slice(&bytes).map_err(|error| StudioError(error.to_string()))
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut temp = path.as_os_str().to_os_string();
    temp.push(format!(".tmp-{}", std::process::id()));
    let temp = PathBuf::from(temp);
    let bytes = serde_json::to_vec_pretty(value).map_err(|error| StudioError(error.to_string()))?;
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(&temp)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    fs::rename(&temp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(1);

    fn temp_dir(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "specweave-indexer-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn incremental_hash_cache_move_and_text_indexing() {
        let temp = temp_dir("incremental");
        let root = temp.join("library");
        fs::create_dir_all(root.join("nested")).unwrap();
        fs::write(
            root.join("nested/doc.md"),
            "# Heading\nA synthetic specification paragraph.",
        )
        .unwrap();
        fs::write(
            root.join("nested/copy.md"),
            "# Heading\nA synthetic specification paragraph.",
        )
        .unwrap();
        fs::write(root.join("nested/move.txt"), "A unique synthetic file.").unwrap();
        let cache = temp.join("cache/scan.json");
        let config = ScanConfig::new(&root, &cache);
        let first = scan(&config, &CancellationToken::default(), |_| {}).unwrap();
        assert_eq!(first.summary.total_files, 3);
        assert_eq!(first.summary.duplicate_files, 1);
        let text_record = first
            .files
            .iter()
            .find(|file| file.record.original_name == "doc.md")
            .unwrap();
        let indexed = to_index_document(
            &root,
            "library-one",
            &text_record.record,
            DEFAULT_MAX_TEXT_BYTES,
        )
        .unwrap()
        .unwrap();
        assert_eq!(indexed.pages[0].section.as_deref(), Some("Heading"));
        assert_eq!(indexed.source_type, "SOURCE_DOCUMENT");
        let database_path = temp.join("studio.sqlite3");
        let store = studio_database::studio::StudioStore::create_empty(&database_path).unwrap();
        let (first_revision, existed) = store.index_document(&indexed).unwrap();
        assert!(!existed);
        assert!(store.has_revision(&indexed.id, &indexed.sha256).unwrap());
        assert_eq!(store.search("synthetic", 5).unwrap().len(), 1);
        let source_path = root.join("nested/module.rs");
        fs::write(&source_path, "pub fn synthetic_kernel_api() {}\n").unwrap();
        let after_add = scan(&config, &CancellationToken::default(), |_| {}).unwrap();
        let source_record = after_add
            .files
            .iter()
            .find(|file| file.record.original_name == "module.rs")
            .unwrap();
        let source_doc = to_index_document(
            &root,
            "library-one",
            &source_record.record,
            DEFAULT_MAX_TEXT_BYTES,
        )
        .unwrap()
        .unwrap();
        assert_eq!(source_doc.source_type, "SOURCE_CODE");
        store.index_document(&source_doc).unwrap();
        let source_types = store.list_documents(100, 0).unwrap();
        assert_eq!(source_types.len(), 2);
        assert!(source_types.iter().any(|document| {
            document.source_type.as_deref() == Some("SOURCE_CODE")
                && document.doc_type.as_deref() == Some("source_file")
        }));
        assert!(source_types.iter().any(|document| {
            document.source_type.as_deref() == Some("SOURCE_DOCUMENT")
                && document.doc_type.as_deref() == Some("technical_document")
        }));
        let second = scan(&config, &CancellationToken::default(), |_| {}).unwrap();
        assert_eq!(second.summary.unchanged, 4);
        fs::rename(
            root.join("nested/move.txt"),
            root.join("nested/renamed.txt"),
        )
        .unwrap();
        let moved = scan(&config, &CancellationToken::default(), |_| {}).unwrap();
        assert_eq!(moved.summary.moved, 1);
        assert_eq!(moved.summary.removed, 0);
        let old_move_id = second
            .files
            .iter()
            .find(|file| file.record.original_name == "move.txt")
            .unwrap()
            .record
            .document_id
            .clone();
        let new_move_id = moved
            .files
            .iter()
            .find(|file| file.record.original_name == "renamed.txt")
            .unwrap()
            .record
            .document_id
            .clone();
        assert_eq!(old_move_id, new_move_id);
        let modified_path = root.join("nested/doc.md");
        fs::write(&modified_path, "# Heading\nA changed synthetic paragraph.").unwrap();
        let modified = scan(&config, &CancellationToken::default(), |_| {}).unwrap();
        let changed_record = modified
            .files
            .iter()
            .find(|file| file.record.original_name == "doc.md")
            .unwrap();
        assert!(matches!(changed_record.change, ChangeKind::Modified { .. }));
        let changed_doc = to_index_document(
            &root,
            "library-one",
            &changed_record.record,
            DEFAULT_MAX_TEXT_BYTES,
        )
        .unwrap()
        .unwrap();
        store.index_document(&changed_doc).unwrap();
        assert!(store.has_revision(&indexed.id, &indexed.sha256).unwrap());
        assert!(
            store
                .has_revision(&changed_doc.id, &changed_doc.sha256)
                .unwrap()
        );
        assert_eq!(store.counts().unwrap().revisions, 3);
        assert_ne!(
            first_revision,
            format!("{}:{}", changed_doc.id, &changed_doc.sha256[..12])
        );
        fs::remove_file(root.join("nested/copy.md")).unwrap();
        let removed = scan(&config, &CancellationToken::default(), |_| {}).unwrap();
        assert_eq!(removed.summary.removed, 1);
        assert_eq!(removed.removed_paths, vec!["nested/copy.md"]);
        fs::rename(root.join("nested/doc.md"), root.join("nested/renamed.md")).unwrap();
        let renamed = scan(&config, &CancellationToken::default(), |_| {}).unwrap();
        let moved_doc = renamed
            .files
            .iter()
            .find(|file| file.record.original_name == "renamed.md")
            .unwrap();
        assert!(matches!(moved_doc.change, ChangeKind::Moved { .. }));
        let moved_input = to_index_document(
            &root,
            "library-one",
            &moved_doc.record,
            DEFAULT_MAX_TEXT_BYTES,
        )
        .unwrap()
        .unwrap();
        store.index_document(&moved_input).unwrap();
        let renamed_hit = store.search("changed synthetic", 5).unwrap();
        assert_eq!(renamed_hit[0].path, "nested/renamed.md");
        assert_eq!(store.counts().unwrap().revisions, 3);
        drop(store);
        fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn cancellation_keeps_resumable_checkpoint() {
        let temp = temp_dir("cancel");
        let root = temp.join("library");
        fs::create_dir_all(&root).unwrap();
        for index in 0..4 {
            fs::write(
                root.join(format!("{index}.txt")),
                format!("fixture {index}"),
            )
            .unwrap();
        }
        let config = ScanConfig::new(&root, temp.join("cache/scan.json"));
        let token = CancellationToken::default();
        let cancelled = scan(&config, &token, |_| token.cancel());
        assert!(cancelled.unwrap_err().0.contains("CANCELLED"));
        assert!(sidecar_path(&config.cache_path, "pending").exists());
        let resumed = scan(&config, &CancellationToken::default(), |_| {}).unwrap();
        assert_eq!(resumed.summary.total_files, 4);
        assert!(resumed.summary.resumed_checkpoint_files >= 1);
        assert!(!sidecar_path(&config.cache_path, "pending").exists());
        fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn duplicate_content_does_not_create_an_ambiguous_move_identity() {
        let temp = temp_dir("ambiguous-move");
        let root = temp.join("library");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("a.txt"), "duplicate fixture").unwrap();
        fs::write(root.join("b.txt"), "duplicate fixture").unwrap();
        let config = ScanConfig::new(&root, temp.join("cache/scan.json"));
        let first = scan(&config, &CancellationToken::default(), |_| {}).unwrap();
        let old_id = first
            .files
            .iter()
            .find(|file| file.record.original_name == "a.txt")
            .unwrap()
            .record
            .document_id
            .clone();
        fs::rename(root.join("a.txt"), root.join("c.txt")).unwrap();
        let next = scan(&config, &CancellationToken::default(), |_| {}).unwrap();
        let renamed = next
            .files
            .iter()
            .find(|file| file.record.original_name == "c.txt")
            .unwrap();
        assert_eq!(renamed.change, ChangeKind::Added);
        assert_ne!(renamed.record.document_id, old_id);
        fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn recognized_parsers_reject_invalid_pdf_archive_and_text_payloads() {
        let temp = temp_dir("limits");
        let root = temp.join("library");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("manual.pdf"), b"%PDF-1.7 fake fixture").unwrap();
        fs::write(root.join("unread.zip"), b"PK\x03\x04unread fixture").unwrap();
        fs::write(root.join("invalid.txt"), [0xff, 0xfe, 0x00]).unwrap();
        let mut config = ScanConfig::new(&root, temp.join("cache/scan.json"));
        config.max_text_bytes = 1024;
        let report = scan(&config, &CancellationToken::default(), |_| {}).unwrap();
        let pdf = report
            .files
            .iter()
            .find(|file| file.record.original_name == "manual.pdf")
            .unwrap();
        assert_eq!(pdf.record.format, "pdf");
        assert!(matches!(
            pdf.record.parser,
            ParserSupport::Supported { ref parser, .. } if parser == "lopdf"
        ));
        assert!(
            to_index_document(&root, "library-one", &pdf.record, DEFAULT_MAX_TEXT_BYTES).is_err()
        );
        let zip = report
            .files
            .iter()
            .find(|file| file.record.format == "zip")
            .unwrap();
        assert!(
            matches!(zip.record.parser, ParserSupport::Supported { ref parser, .. } if parser == "zip")
        );
        assert!(
            to_index_document(&root, "library-one", &zip.record, DEFAULT_MAX_TEXT_BYTES).is_err()
        );
        let invalid = report
            .files
            .iter()
            .find(|file| file.record.original_name == "invalid.txt")
            .unwrap();
        assert!(matches!(
            invalid.record.parser,
            ParserSupport::Supported { .. }
        ));
        assert!(
            to_index_document(
                &root,
                "library-one",
                &invalid.record,
                DEFAULT_MAX_TEXT_BYTES
            )
            .is_err()
        );
        fs::remove_dir_all(temp).unwrap();
    }
}

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum SourceScope {
    Library,
    Workspace,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum SourceStatus {
    Unverified,
    Verified,
    Outdated,
    Partial,
    Invalid,
    Unsupported,
    Missing,
    Unreachable,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OfficialSource {
    pub id: String,
    pub producer: String,
    pub category: String,
    pub architecture: String,
    pub publication_url: String,
    pub download_url: Option<String>,
    pub document_id: Option<String>,
    pub revision: Option<String>,
    pub publication_date: Option<String>,
    pub sha256: Option<String>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub last_checked_unix: Option<u64>,
    pub license: Option<String>,
    pub restrictions: Option<String>,
    pub authenticity_status: SourceStatus,
    pub update_status: SourceStatus,
    pub scope: SourceScope,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StagedCandidate {
    pub source_id: String,
    pub staged_path: PathBuf,
    pub size_bytes: u64,
    pub sha256: String,
    pub format: String,
    pub integrity: SourceStatus,
    pub authenticity: SourceStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceError {
    Io(String),
    InvalidUrl,
    DuplicateId,
    SourceNotFound,
    TooLarge(u64),
    UnsupportedFormat,
    InvalidUtf8,
    NetworkUnsupported,
}
impl std::fmt::Display for SourceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "source registry I/O error: {e}"),
            Self::InvalidUrl => write!(f, "official source must use a valid HTTPS URL"),
            Self::DuplicateId => write!(f, "source ID already exists"),
            Self::SourceNotFound => write!(f, "source ID was not found"),
            Self::TooLarge(limit) => {
                write!(f, "candidate exceeds configured limit of {limit} bytes")
            }
            Self::UnsupportedFormat => {
                write!(f, "candidate format or signature is unsupported or invalid")
            }
            Self::InvalidUtf8 => write!(f, "text candidate is not valid UTF-8"),
            Self::NetworkUnsupported => write!(
                f,
                "HTTPS checks and downloads are unavailable: no HTTP/TLS client is present in the locked vendored dependencies"
            ),
        }
    }
}
impl std::error::Error for SourceError {}
impl From<std::io::Error> for SourceError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value.to_string())
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct RegistryData {
    schema_version: u32,
    sources: Vec<OfficialSource>,
}

#[derive(Debug)]
pub struct OfficialSourceRegistry {
    path: PathBuf,
    data: RegistryData,
}

impl OfficialSourceRegistry {
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, SourceError> {
        let path = path.into();
        let data = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|error| SourceError::Io(format!("invalid registry JSON: {error}")))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => RegistryData {
                schema_version: 1,
                sources: vec![],
            },
            Err(error) => return Err(error.into()),
        };
        if data.schema_version != 1 {
            return Err(SourceError::Io(format!(
                "unsupported source registry schema {}",
                data.schema_version
            )));
        }
        Ok(Self { path, data })
    }

    pub fn records(&self) -> &[OfficialSource] {
        &self.data.sources
    }

    pub fn register(&mut self, source: OfficialSource) -> Result<(), SourceError> {
        if source.id.trim().is_empty() || source.producer.trim().is_empty() {
            return Err(SourceError::InvalidUrl);
        }
        validate_https_url(&source.publication_url)?;
        if let Some(url) = source.download_url.as_deref() {
            validate_https_url(url)?;
        }
        if self
            .data
            .sources
            .iter()
            .any(|existing| existing.id == source.id)
        {
            return Err(SourceError::DuplicateId);
        }
        self.data.sources.push(source);
        self.data.sources.sort_by(|left, right| {
            left.producer
                .to_lowercase()
                .cmp(&right.producer.to_lowercase())
                .then_with(|| left.id.cmp(&right.id))
        });
        self.save()
    }

    /// Records that network verification was attempted but cannot be performed by this build.
    /// It deliberately does not mark the source authentic or current.
    pub fn check_network(&mut self, id: &str) -> Result<(), SourceError> {
        let source = self
            .data
            .sources
            .iter_mut()
            .find(|source| source.id == id)
            .ok_or(SourceError::SourceNotFound)?;
        source.last_checked_unix = Some(now_unix());
        source.update_status = SourceStatus::Unsupported;
        source.last_error = Some(SourceError::NetworkUnsupported.to_string());
        self.save()
    }

    /// Validates and copies a maintainer-provided local candidate to staging. This proves only
    /// byte-level consistency and format recognition, never publisher authenticity.
    pub fn stage_local_candidate(
        &mut self,
        id: &str,
        input: &Path,
        staging_root: &Path,
        max_bytes: u64,
    ) -> Result<StagedCandidate, SourceError> {
        if !self.data.sources.iter().any(|source| source.id == id) {
            return Err(SourceError::SourceNotFound);
        }
        let metadata = fs::metadata(input)?;
        if !metadata.is_file() || metadata.len() > max_bytes {
            return Err(SourceError::TooLarge(max_bytes));
        }
        fs::create_dir_all(staging_root)?;
        let mut source_file = File::open(input)?;
        let name = input.file_name().ok_or(SourceError::UnsupportedFormat)?;
        let output = staging_root.join(name);
        if output.exists() {
            return Err(SourceError::Io("staging destination already exists".into()));
        }
        let temp = staging_root.join(format!(
            ".{}.stage-{}.tmp",
            name.to_string_lossy(),
            std::process::id()
        ));
        let mut destination = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        let copied = copy_hash_limited(&mut source_file, &mut destination, max_bytes);
        let (sha256, size_bytes, first) = match copied {
            Ok(result) => result,
            Err(error) => {
                drop(destination);
                let _ = fs::remove_file(&temp);
                return Err(error);
            }
        };
        if let Err(error) = destination.sync_all() {
            drop(destination);
            let _ = fs::remove_file(&temp);
            return Err(error.into());
        }
        drop(destination);
        let format = match detect_format(name, &first) {
            Ok(format) => format,
            Err(error) => {
                let _ = fs::remove_file(&temp);
                return Err(error);
            }
        };
        if let Err(error) = fs::rename(&temp, &output) {
            let _ = fs::remove_file(temp);
            return Err(error.into());
        }
        let (staged_hash, staged_size) = hash_file(&output, max_bytes)?;
        if staged_hash != sha256 || staged_size != size_bytes {
            let _ = fs::remove_file(&output);
            return Err(SourceError::Io(
                "staged candidate hash does not match streamed source hash".into(),
            ));
        }
        let source = self
            .data
            .sources
            .iter_mut()
            .find(|source| source.id == id)
            .ok_or(SourceError::SourceNotFound)?;
        source.sha256 = Some(sha256.clone());
        source.update_status = SourceStatus::Partial;
        source.last_error = Some(
            "Local candidate staged; online publisher and current revision remain unverified."
                .into(),
        );
        self.save()?;
        Ok(StagedCandidate {
            source_id: id.into(),
            staged_path: output,
            size_bytes,
            sha256,
            format,
            integrity: SourceStatus::Verified,
            authenticity: SourceStatus::Unverified,
        })
    }

    fn save(&self) -> Result<(), SourceError> {
        let parent = self.path.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;
        let bytes = serde_json::to_vec_pretty(&self.data)
            .map_err(|error| SourceError::Io(error.to_string()))?;
        let temp = parent.join(format!(".source-registry-{}.tmp", std::process::id()));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        if self.path.exists() {
            let backup = parent.join(format!(".source-registry-{}.bak", std::process::id()));
            fs::rename(&self.path, &backup)?;
            if let Err(error) = fs::rename(&temp, &self.path) {
                let _ = fs::rename(&backup, &self.path);
                let _ = fs::remove_file(&temp);
                return Err(error.into());
            }
            fs::remove_file(backup)?;
        } else {
            fs::rename(&temp, &self.path)?;
        }
        Ok(())
    }
}

fn validate_https_url(value: &str) -> Result<(), SourceError> {
    let Some(rest) = value.strip_prefix("https://") else {
        return Err(SourceError::InvalidUrl);
    };
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') || authority.chars().any(char::is_whitespace)
    {
        return Err(SourceError::InvalidUrl);
    }
    Ok(())
}

fn copy_hash_limited(
    reader: &mut impl Read,
    writer: &mut impl Write,
    limit: u64,
) -> Result<(String, u64, Vec<u8>), SourceError> {
    let mut hasher = Sha256::new();
    let mut total = 0u64;
    let mut buffer = [0u8; 64 * 1024];
    let mut first = Vec::new();
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        total = total.saturating_add(read as u64);
        if total > limit {
            return Err(SourceError::TooLarge(limit));
        }
        if first.len() < 16 {
            first.extend_from_slice(&buffer[..read.min(16 - first.len())]);
        }
        hasher.update(&buffer[..read]);
        writer.write_all(&buffer[..read])?;
    }
    let sha = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok((sha, total, first))
}

fn hash_file(path: &Path, limit: u64) -> Result<(String, u64), SourceError> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut total = 0u64;
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        total = total.saturating_add(read as u64);
        if total > limit {
            return Err(SourceError::TooLarge(limit));
        }
        hasher.update(&buffer[..read]);
    }
    Ok((
        hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
        total,
    ))
}

fn detect_format(name: &std::ffi::OsStr, signature: &[u8]) -> Result<String, SourceError> {
    let extension = Path::new(name)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let format = if signature.starts_with(b"%PDF-") && extension == "pdf" {
        "pdf"
    } else if signature.starts_with(b"PK\x03\x04")
        && matches!(extension.as_str(), "zip" | "xlsx" | "docx")
    {
        extension.as_str()
    } else if matches!(
        extension.as_str(),
        "txt" | "md" | "html" | "xml" | "json" | "csv"
    ) {
        "text"
    } else {
        return Err(SourceError::UnsupportedFormat);
    };
    if format == "text" && std::str::from_utf8(signature).is_err() {
        return Err(SourceError::InvalidUtf8);
    }
    Ok(format.into())
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    fn temp() -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "specweave-sources-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }
    fn record() -> OfficialSource {
        OfficialSource {
            id: "vendor-doc-1".into(),
            producer: "Example Vendor".into(),
            category: "CPU".into(),
            architecture: "x86_64".into(),
            publication_url: "https://vendor.invalid/spec".into(),
            download_url: Some("https://vendor.invalid/spec.pdf".into()),
            document_id: None,
            revision: None,
            publication_date: None,
            sha256: None,
            etag: None,
            last_modified: None,
            last_checked_unix: None,
            license: None,
            restrictions: None,
            authenticity_status: SourceStatus::Unverified,
            update_status: SourceStatus::Unverified,
            scope: SourceScope::Library,
            last_error: None,
        }
    }
    #[test]
    fn registry_persists_unverified_source_and_records_network_limitation() {
        let root = temp();
        let path = root.join("sources.json");
        let mut registry = OfficialSourceRegistry::open(&path).unwrap();
        registry.register(record()).unwrap();
        registry.check_network("vendor-doc-1").unwrap();
        let reopened = OfficialSourceRegistry::open(&path).unwrap();
        assert_eq!(
            reopened.records()[0].authenticity_status,
            SourceStatus::Unverified
        );
        assert_eq!(
            reopened.records()[0].update_status,
            SourceStatus::Unsupported
        );
        let _ = fs::remove_dir_all(root);
    }
    #[test]
    fn local_candidate_is_staged_with_hash_but_never_authenticated() {
        let root = temp();
        let input = root.join("manual.pdf");
        fs::write(&input, b"%PDF-1.7 synthetic").unwrap();
        let path = root.join("sources.json");
        let mut registry = OfficialSourceRegistry::open(path).unwrap();
        registry.register(record()).unwrap();
        let candidate = registry
            .stage_local_candidate("vendor-doc-1", &input, &root.join("stage"), 1024)
            .unwrap();
        assert_eq!(candidate.authenticity, SourceStatus::Unverified);
        assert_eq!(candidate.integrity, SourceStatus::Verified);
        assert_eq!(
            fs::read(candidate.staged_path).unwrap(),
            b"%PDF-1.7 synthetic"
        );
        let _ = fs::remove_dir_all(root);
    }
}

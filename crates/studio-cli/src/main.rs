use clap::{Parser, Subcommand};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    time::{SystemTime, UNIX_EPOCH},
};
use studio_core::{InventorySummary, Result, StudioError};
use studio_database::{Database, backup_to, studio::StudioStore};
use studio_indexer::{DEFAULT_MAX_TEXT_BYTES, ScanConfig, scan, to_index_document};
use studio_search::{fts_query, search_documents};
use studio_workspace::inspect_git_workspace;

#[derive(Debug, Parser)]
#[command(
    name = "specweave",
    about = "Local-first knowledge and engineering workspace",
    version
)]
struct Cli {
    #[arg(
        long,
        global = true,
        value_name = "FILE",
        help = "Studio SQLite database"
    )]
    database: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    Init,
    MigrateLegacy {
        source: PathBuf,
        destination: PathBuf,
    },
    StudioVerify {
        #[arg(long)]
        json: bool,
    },
    StudioSearch {
        query: String,
        #[arg(long, default_value_t = 5)]
        limit: u64,
        #[arg(long)]
        json: bool,
    },
    StudioShow {
        label: String,
        #[arg(long)]
        json: bool,
    },
    StudioBackup {
        destination: PathBuf,
    },
    StudioRestore {
        backup: PathBuf,
        destination: PathBuf,
    },
    Status {
        #[arg(long)]
        json: bool,
    },
    Inventory {
        #[arg(long)]
        json: bool,
    },
    Search {
        query: String,
        #[arg(long, default_value_t = 5)]
        limit: u64,
        #[arg(long)]
        json: bool,
    },
    Show {
        reference: String,
        #[arg(long)]
        json: bool,
    },
    WorkspaceStatus {
        path: PathBuf,
        #[arg(long)]
        json: bool,
    },
    Index {
        root: PathBuf,
        #[arg(long)]
        library: String,
        #[arg(long)]
        cache: PathBuf,
        #[arg(long, default_value_t = DEFAULT_MAX_TEXT_BYTES)]
        max_text_bytes: u64,
    },
    Snapshot {
        source: PathBuf,
        destination: PathBuf,
        #[arg(
            long,
            help = "Verifica e annota una copia esistente senza sovrascriverla"
        )]
        resume: bool,
    },
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("studio: {error}");
            ExitCode::from(2)
        }
    }
}

fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Command::Init => {
            let path = cli
                .database
                .ok_or_else(|| StudioError("specificare --database <studio.sqlite3>".into()))?;
            let store = StudioStore::create_empty(&path)?;
            println!(
                "Database creato: {} (schema {})",
                path.display(),
                store.schema_version()?
            );
        }
        Command::MigrateLegacy {
            source,
            destination,
        } => {
            let result = StudioStore::migrate_legacy(&source, &destination)?;
            println!(
                "Migrazione Studio completata: documenti={} revisioni={} pagine={} chunk={} label={} FTS={} simboli={} SHA256-unici={}",
                result.documents,
                result.revisions,
                result.pages,
                result.chunks,
                result.labels,
                result.indexed_chunks,
                result.symbols,
                result.blob_hashes,
            );
        }
        Command::StudioVerify { json } => {
            let database = open_studio_database(cli.database)?;
            let counts = database.counts()?;
            let integrity = database.integrity_check()?;
            let foreign_key_violations = database.foreign_key_violations()?;
            if json {
                #[derive(Serialize)]
                struct Verification {
                    schema_version: u64,
                    integrity_check: String,
                    foreign_key_violations: u64,
                    counts: studio_database::studio::MigrationCounts,
                }
                println!(
                    "{}",
                    serde_json::to_string_pretty(&Verification {
                        schema_version: database.schema_version()?,
                        integrity_check: integrity,
                        foreign_key_violations,
                        counts,
                    })
                    .map_err(json_error)?
                );
            } else {
                println!(
                    "Schema {} Â· integrity={} Â· violazioni FK={}",
                    database.schema_version()?,
                    integrity,
                    foreign_key_violations
                );
                println!(
                    "Documenti {} Â· revisioni {} Â· pagine {} Â· chunk {} Â· FTS {} Â· SHA256 unici {}",
                    counts.documents,
                    counts.revisions,
                    counts.pages,
                    counts.chunks,
                    counts.indexed_chunks,
                    counts.blob_hashes
                );
            }
        }
        Command::StudioSearch { query, limit, json } => {
            let database = open_studio_database(cli.database)?;
            let hits = match fts_query(&query) {
                Some(terms) => database.search(&terms, limit)?,
                None => Vec::new(),
            };
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&hits).map_err(json_error)?
                );
            } else if hits.is_empty() {
                println!("Nessun risultato FTS5 per: {query}");
            } else {
                for hit in hits {
                    println!(
                        "{}\n  {} Â· {}\n  {} Â· revisione {}\n  SHA256 {}\n  {}\n  {}\n",
                        hit.stable_label,
                        hit.title,
                        hit.path,
                        hit.producer,
                        hit.revision.as_deref().unwrap_or("UNKNOWN"),
                        hit.sha256.as_deref().unwrap_or("UNKNOWN"),
                        hit.locator,
                        hit.snippet
                    );
                }
            }
        }
        Command::StudioShow { label, json } => {
            let database = open_studio_database(cli.database)?;
            let view = database
                .show_label(&label)?
                .ok_or_else(|| StudioError(format!("Label Studio non trovata: {label}")))?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&view).map_err(json_error)?
                );
            } else {
                print_document(&view.metadata);
                println!(
                    "Label: {}\nRiferimento: {}",
                    view.stored_label, view.locator
                );
                for page in &view.pages {
                    println!(
                        "Pagina fisica: {} Â· stampata: {} Â· sezione: {}",
                        page.physical_page
                            .map_or_else(|| "UNKNOWN".into(), |n| n.to_string()),
                        page.printed_page.as_deref().unwrap_or("UNKNOWN"),
                        page.section.as_deref().unwrap_or("UNKNOWN")
                    );
                }
                println!("\n{}", view.excerpt);
            }
        }
        Command::StudioBackup { destination } => {
            open_studio_database(cli.database)?.backup_to(destination)?;
        }
        Command::StudioRestore {
            backup,
            destination,
        } => {
            StudioStore::restore_to(backup, destination)?;
        }
        Command::WorkspaceStatus { path, json } => {
            let status = inspect_git_workspace(path)?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&status).map_err(json_error)?
                );
            } else {
                print_workspace_status(&status);
            }
        }
        Command::Index {
            root,
            library,
            cache,
            max_text_bytes,
        } => {
            let database_path = cli
                .database
                .ok_or_else(|| StudioError("specificare --database <studio.sqlite3>".into()))?;
            let store = StudioStore::open_read_write(database_path)?;
            let mut config = ScanConfig::new(&root, &cache);
            config.max_text_bytes = max_text_bytes;
            let report = scan(
                &config,
                &studio_core::CancellationToken::default(),
                |progress| {
                    if progress.completed == progress.total || progress.completed % 100 == 0 {
                        eprintln!(
                            "Scansione {}/{}: {}",
                            progress.completed, progress.total, progress.relative_path
                        );
                    }
                },
            )?;
            let mut indexed = 0u64;
            let mut relocated = 0u64;
            let mut already_indexed_or_duplicate = 0u64;
            let mut unsupported_text = 0u64;
            let mut failed = Vec::new();
            for entry in &report.files {
                let revision_exists =
                    store.has_revision(&entry.record.document_id, &entry.record.sha256)?;
                let moved = matches!(entry.change, studio_indexer::ChangeKind::Moved { .. });
                if entry.duplicate_of.is_some() || (revision_exists && !moved) {
                    already_indexed_or_duplicate += 1;
                    continue;
                }
                match to_index_document(&root, &library, &entry.record, max_text_bytes) {
                    Ok(Some(document)) => match store.index_document(&document) {
                        Ok((_, true)) => relocated += 1,
                        Ok((_, false)) => indexed += 1,
                        Err(error) => {
                            failed.push(format!("{}: {error}", entry.record.relative_path))
                        }
                    },
                    Ok(None) => unsupported_text += 1,
                    Err(error) => failed.push(format!("{}: {error}", entry.record.relative_path)),
                }
            }
            #[derive(Serialize)]
            struct IndexOutcome<'a> {
                scan: &'a studio_indexer::ScanSummary,
                indexed_text_documents: u64,
                existing_revisions_relocated: u64,
                already_indexed_or_duplicate: u64,
                unsupported_text: u64,
                failed_documents: &'a [String],
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&IndexOutcome {
                    scan: &report.summary,
                    indexed_text_documents: indexed,
                    existing_revisions_relocated: relocated,
                    already_indexed_or_duplicate,
                    unsupported_text,
                    failed_documents: &failed
                })
                .map_err(json_error)?
            );
        }
        Command::Snapshot {
            source,
            destination,
            resume,
        } => snapshot(&source, &destination, resume)?,
        Command::Status { json } => {
            let database = open_database(cli.database)?;
            let summary = database.inventory_summary()?;
            let fts5 = database.fts5_available();
            let integrity = database.integrity_check()?;
            if json {
                #[derive(Serialize)]
                struct Status<'a> {
                    database: &'a str,
                    inventory: InventorySummary,
                    fts5: bool,
                    integrity_check: String,
                }
                let path = database.path().display().to_string();
                println!(
                    "{}",
                    serde_json::to_string_pretty(&Status {
                        database: &path,
                        inventory: summary,
                        fts5,
                        integrity_check: integrity
                    })
                    .map_err(json_error)?
                );
            } else {
                println!("Database: {}", database.path().display());
                println!(
                    "SQLite: {} Â· FTS5: {} Â· sola lettura: {}",
                    Database::sqlite_version(),
                    if fts5 {
                        "disponibile"
                    } else {
                        "non disponibile"
                    },
                    database.is_read_only()? == Some(true)
                );
                println!(
                    "Schema applicativo: {} Â· Integrity check: {}",
                    summary.schema_version.as_deref().unwrap_or("UNKNOWN"),
                    integrity
                );
                print_summary(&summary);
            }
        }
        Command::Inventory { json } => {
            let database = open_database(cli.database)?;
            let summary = database.inventory_summary()?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&summary).map_err(json_error)?
                );
            } else {
                print_summary(&summary);
                println!("\nFonti tecniche (documenti):");
                let rows = database.query("SELECT id,path,title,producer,revision,format,size_bytes,sha256 FROM documents WHERE source_type='SOURCE_DOCUMENT' ORDER BY path", &[])?;
                for row in rows {
                    println!(
                        "{}\t{}\t{}\t{}\t{}\t{} bytes\t{}",
                        row.text(2).unwrap_or("UNKNOWN"),
                        row.text(1).unwrap_or(""),
                        row.text(3).unwrap_or("UNKNOWN"),
                        row.text(4).unwrap_or("UNKNOWN"),
                        row.text(5).unwrap_or("UNKNOWN"),
                        row.number(6).unwrap_or(0),
                        row.text(7).unwrap_or("UNKNOWN")
                    );
                }
            }
        }
        Command::Search { query, limit, json } => {
            let database = open_database(cli.database)?;
            let hits = search_documents(&database, &query, limit)?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&hits).map_err(json_error)?
                );
            } else if hits.is_empty() {
                println!("Nessun risultato FTS5 per: {query}");
            } else {
                for hit in hits {
                    println!(
                        "{}\n  {} Â· {}\n  {} Â· revisione {}\n  SHA256 {}\n  {}\n",
                        hit.stable_label,
                        hit.title,
                        hit.path,
                        hit.producer,
                        hit.revision.as_deref().unwrap_or("UNKNOWN"),
                        hit.sha256.as_deref().unwrap_or("UNKNOWN"),
                        hit.locator
                    );
                    println!("  {}\n", hit.snippet);
                }
            }
        }
        Command::Show { reference, json } => {
            let database = open_database(cli.database)?;
            if let Some(view) = database.document_by_label(&reference)? {
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&view).map_err(json_error)?
                    );
                } else {
                    print_document(&view.metadata);
                    println!(
                        "Label: {}\nEtichetta database: {}\nRiferimento: {}",
                        reference, view.stored_label, view.locator
                    );
                    for page in view.pages {
                        println!(
                            "Pagina fisica: {} Â· stampata: {} Â· sezione: {} Â· locator: {}",
                            page.physical_page
                                .map_or_else(|| "UNKNOWN".into(), |n| n.to_string()),
                            page.printed_page.as_deref().unwrap_or("UNKNOWN"),
                            page.section.as_deref().unwrap_or("UNKNOWN"),
                            page.locator
                        );
                    }
                    println!("\n{}", view.excerpt);
                }
            } else if let Some(document) = database.document(&reference)? {
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&document).map_err(json_error)?
                    );
                } else {
                    print_document(&document);
                }
            } else {
                return Err(StudioError(format!(
                    "Documento o label non trovato: {reference}"
                )));
            }
        }
    }
    Ok(())
}

fn open_database(path: Option<PathBuf>) -> Result<Database> {
    let path = path.ok_or_else(|| StudioError("specificare --database <file.sqlite3>".into()))?;
    Database::open_read_only(path)
}

fn open_studio_database(path: Option<PathBuf>) -> Result<StudioStore> {
    let path = path.ok_or_else(|| StudioError("specificare --database <studio.sqlite3>".into()))?;
    StudioStore::open_read_only(path)
}

fn print_summary(summary: &InventorySummary) {
    println!(
        "SQLite {} Â· sola lettura: {} Â· schema {}",
        summary.sqlite_version,
        summary.database_read_only,
        summary.schema_version.as_deref().unwrap_or("UNKNOWN")
    );
    println!(
        "Record: {} Â· fonti tecniche: {} Â· byte fonte: {} Â· pagine: {} Â· chunk: {}",
        summary.records, summary.technical_sources, summary.bytes, summary.pages, summary.chunks
    );
    for source in &summary.source_types {
        println!(
            "  {}: {} record Â· {} byte",
            source.source_type, source.count, source.bytes
        );
    }
}

fn print_document(document: &studio_core::DocumentMetadata) {
    println!(
        "Titolo: {}\nID: {}\nPercorso: {}\nFormato: {}\nProduttore: {}\nPublication ID: {}\nRevisione: {}\nData: {}\nArchitettura: {}\nSHA256: {}\nByte: {}\nTipo fonte: {}\nLicenza/restrizioni: {} / {}\nStato: {}\nMetadati JSON: {}",
        document.title,
        document.id,
        document.path,
        value(&document.format),
        document.producer,
        value(&document.publication_id),
        value(&document.revision),
        value(&document.published),
        value(&document.architecture),
        value(&document.sha256),
        document
            .size_bytes
            .map_or_else(|| "UNKNOWN".into(), |n| n.to_string()),
        value(&document.source_type),
        value(&document.license),
        value(&document.restrictions),
        value(&document.status),
        value(&document.metadata_json)
    );
}

fn value(value: &Option<String>) -> &str {
    value.as_deref().unwrap_or("UNKNOWN")
}

fn print_workspace_status(status: &studio_core::WorkspaceStatus) {
    println!(
        "Repository: {}\nBranch: {}\nHEAD: {}\nOrigin: {}\nUpstream: {}\nAhead/behind: {}/{}",
        status.root,
        status.branch,
        status.head_sha,
        status.origin.as_deref().unwrap_or("UNKNOWN"),
        status.upstream.as_deref().unwrap_or("UNKNOWN"),
        status
            .ahead
            .map_or_else(|| "UNKNOWN".into(), |n| n.to_string()),
        status
            .behind
            .map_or_else(|| "UNKNOWN".into(), |n| n.to_string())
    );
    print_paths("Modificati", &status.modified);
    print_paths("Staged", &status.staged);
    print_paths("Non tracciati", &status.untracked);
}

fn print_paths(label: &str, paths: &[String]) {
    println!("{label} ({}):", paths.len());
    for path in paths {
        println!("  {path}");
    }
}

#[derive(Serialize)]
struct SnapshotManifest<'a> {
    source: &'a str,
    snapshot: &'a str,
    method: &'static str,
    sqlite_version: String,
    sha256: String,
    bytes: u64,
    created_unix_utc: u64,
    integrity_check: String,
}

fn snapshot(source: &Path, destination: &Path, resume: bool) -> Result<()> {
    let manifest_path = PathBuf::from(format!("{}.manifest.json", destination.display()));
    if manifest_path.exists() {
        return Err(StudioError(format!(
            "Il manifest del backup esiste giÃ : {}",
            manifest_path.display()
        )));
    }
    let existing = destination.exists();
    let method = if existing {
        if !resume {
            return Err(StudioError(
                "La destinazione esiste giÃ ; usare --resume per verificarla senza sovrascriverla"
                    .into(),
            ));
        }
        "verified_existing_copy"
    } else {
        let _ = backup_to(source, destination)?;
        "sqlite3_backup_online"
    };
    let source_db = Database::open_read_only(source)?;
    let database = Database::open_read_only(destination)?;
    let integrity = database.integrity_check()?;
    let source_integrity = source_db.integrity_check()?;
    if integrity != "ok" || source_integrity != "ok" {
        return Err(StudioError(format!(
            "quick_check non ok: sorgente={source_integrity}, snapshot={integrity}"
        )));
    }
    if !databases_match(&source_db, &database)? {
        return Err(StudioError("Lo snapshot non corrisponde logicamente al database sorgente; il manifest non Ã¨ stato scritto".into()));
    }
    drop(database);
    drop(source_db);
    let hash = sha256_file(destination)?;
    let bytes = fs::metadata(destination)?.len();
    let created_unix_utc = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| StudioError(error.to_string()))?
        .as_secs();
    let source_path = source.to_string_lossy().into_owned();
    let snapshot_path = destination.to_string_lossy().into_owned();
    let manifest = SnapshotManifest {
        source: &source_path,
        snapshot: &snapshot_path,
        method,
        sqlite_version: Database::sqlite_version(),
        sha256: hash,
        bytes,
        created_unix_utc,
        integrity_check: integrity,
    };
    let bytes = serde_json::to_vec_pretty(&manifest).map_err(json_error)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&manifest_path)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    println!(
        "Snapshot coerente: {}\nMetodo: {}\nByte: {}\nSHA256: {}\nIntegrity check: {}\nManifest: {}",
        destination.display(),
        manifest.method,
        manifest.bytes,
        manifest.sha256,
        manifest.integrity_check,
        manifest_path.display()
    );
    Ok(())
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path)?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    Ok(format!("{:x}", digest.finalize()))
}

fn databases_match(source: &Database, copy: &Database) -> Result<bool> {
    if source.inventory_summary()? != copy.inventory_summary()? {
        return Ok(false);
    }
    for sql in [
        "SELECT id,sha256 FROM documents ORDER BY id",
        "SELECT label FROM chunks ORDER BY label",
        "SELECT label FROM content_fts ORDER BY label",
        "SELECT key,value FROM meta ORDER BY key",
    ] {
        let left = source.query(sql, &[])?;
        let right = copy.query(sql, &[])?;
        if left != right {
            return Ok(false);
        }
    }
    Ok(true)
}

fn json_error(error: serde_json::Error) -> StudioError {
    StudioError(error.to_string())
}

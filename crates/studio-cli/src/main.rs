use clap::{Parser, Subcommand};
use serde::Serialize;
use std::{path::PathBuf, process::ExitCode};
use studio_app::{
    CancellationToken, CoverageQuery, DEFAULT_MAX_TEXT_BYTES, ScanConfig, StudioApplication,
};
use studio_core::{DocumentMetadata, Result, StudioError};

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
    #[command(name = "status", alias = "studio-verify")]
    Status {
        #[arg(long)]
        json: bool,
    },
    Inventory {
        #[arg(long)]
        json: bool,
        #[arg(long, default_value_t = 500)]
        limit: u64,
        #[arg(long, default_value_t = 0)]
        offset: u64,
    },
    #[command(name = "search", alias = "studio-search")]
    Search {
        query: String,
        #[arg(long, default_value_t = 5)]
        limit: u64,
        #[arg(long)]
        json: bool,
    },
    #[command(name = "show", alias = "studio-show")]
    Show {
        reference: String,
        #[arg(long)]
        json: bool,
    },
    #[command(name = "backup", alias = "studio-backup")]
    Backup {
        destination: PathBuf,
    },
    #[command(name = "restore", alias = "studio-restore")]
    Restore {
        backup: PathBuf,
        destination: PathBuf,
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
    AuditLibrary {
        root: PathBuf,
        #[arg(long)]
        cache: PathBuf,
    },
    Catalogs {
        #[arg(long)]
        registry: PathBuf,
    },
    DiscoverCatalog {
        #[arg(long)]
        registry: PathBuf,
        catalog_id: String,
    },
    CatalogCoverage {
        #[arg(long)]
        registry: PathBuf,
        #[arg(long)]
        producer: Option<String>,
        #[arg(long)]
        category: Option<String>,
        #[arg(long)]
        device_family: Option<String>,
        #[arg(long)]
        workspace_id: Option<String>,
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
            let path = required_database(cli.database)?;
            let application = StudioApplication::initialize(&path)?;
            println!(
                "Database Studio inizializzato: {}",
                application.database_path()?.display()
            );
        }
        Command::MigrateLegacy {
            source,
            destination,
        } => {
            let counts = StudioApplication::migrate_legacy(source, destination)?;
            println!(
                "Migrazione isolata completata: documenti={} revisioni={} pagine={} chunk={} label={} FTS={} simboli={} SHA256-unici={}",
                counts.documents,
                counts.revisions,
                counts.pages,
                counts.chunks,
                counts.labels,
                counts.indexed_chunks,
                counts.symbols,
                counts.blob_hashes,
            );
        }
        Command::Status { json } => {
            let application = connect(cli.database)?;
            let inventory = application.statistics()?;
            let verification = application.verify()?;
            #[derive(Serialize)]
            struct Status<'a> {
                database: &'a str,
                inventory: studio_core::InventorySummary,
                schema_version: u64,
                integrity_check: String,
                foreign_key_violations: u64,
            }
            let path = application.database_path()?.display().to_string();
            let status = Status {
                database: &path,
                inventory,
                schema_version: verification.schema_version,
                integrity_check: verification.integrity_check,
                foreign_key_violations: verification.foreign_key_violations,
            };
            if json {
                print_json(&status)?;
            } else {
                println!("Database: {}", status.database);
                print_inventory(&status.inventory);
                println!(
                    "Schema {} · integrity={} · violazioni FK={}",
                    status.schema_version, status.integrity_check, status.foreign_key_violations
                );
            }
        }
        Command::Inventory {
            json,
            limit,
            offset,
        } => {
            let application = connect(cli.database)?;
            let summary = application.statistics()?;
            let documents = application.documents(limit, offset)?;
            if json {
                #[derive(Serialize)]
                struct Inventory {
                    summary: studio_core::InventorySummary,
                    documents: Vec<DocumentMetadata>,
                    limit: u64,
                    offset: u64,
                }
                print_json(&Inventory {
                    summary,
                    documents,
                    limit: limit.clamp(1, 1000),
                    offset,
                })?;
            } else {
                print_inventory(&summary);
                println!("\nDocumenti ({}):", documents.len());
                for document in documents {
                    println!(
                        "{}\t{}\t{}\t{}\t{}\t{} bytes\t{}",
                        document.title,
                        document.path,
                        document.producer,
                        optional(&document.revision),
                        optional(&document.format),
                        document.size_bytes.unwrap_or(0),
                        optional(&document.sha256)
                    );
                }
            }
        }
        Command::Search { query, limit, json } => {
            let application = connect(cli.database)?;
            let hits = application.search(&query, limit)?;
            if json {
                print_json(&hits)?;
            } else if hits.is_empty() {
                println!("Nessun risultato FTS5 per: {query}");
            } else {
                for hit in hits {
                    println!(
                        "{}\n  {} · {}\n  {} · revisione {}\n  SHA256 {}\n  {}\n  {}\n",
                        hit.stable_label,
                        hit.title,
                        hit.path,
                        hit.producer,
                        optional(&hit.revision),
                        optional(&hit.sha256),
                        hit.locator,
                        hit.snippet
                    );
                }
            }
        }
        Command::Show { reference, json } => {
            let application = connect(cli.database)?;
            if let Some(view) = application.resolve_label(&reference)? {
                if json {
                    print_json(&view)?;
                } else {
                    print_document(&view.metadata);
                    println!(
                        "Label: {}\nRiferimento: {}",
                        view.stored_label, view.locator
                    );
                    for page in &view.pages {
                        println!(
                            "Pagina fisica: {} · stampata: {} · sezione: {}",
                            page.physical_page
                                .map_or_else(|| "UNKNOWN".into(), |n| n.to_string()),
                            optional(&page.printed_page),
                            optional(&page.section)
                        );
                    }
                    println!("\n{}", view.excerpt);
                }
            } else if let Some(document) = application.document(&reference)? {
                if json {
                    print_json(&document)?;
                } else {
                    print_document(&document);
                }
            } else {
                return Err(StudioError(format!(
                    "Documento o label non trovato: {reference}"
                )));
            }
        }
        Command::Backup { destination } => connect(cli.database)?.backup(destination)?,
        Command::Restore {
            backup,
            destination,
        } => StudioApplication::restore(backup, destination)?,
        Command::WorkspaceStatus { path, json } => {
            let application = StudioApplication::default();
            let status = application.workspace_status(path)?;
            if json {
                print_json(&status)?;
            } else {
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
        }
        Command::Index {
            root,
            library,
            cache,
            max_text_bytes,
        } => {
            let application = connect(cli.database)?;
            let mut config = ScanConfig::new(root, cache);
            config.max_text_bytes = max_text_bytes;
            let report = application.index_library(
                &config,
                &library,
                &CancellationToken::default(),
                |progress| {
                    if progress.completed == progress.total || progress.completed % 100 == 0 {
                        eprintln!(
                            "{:?} {}/{}: {}",
                            progress.phase,
                            progress.completed,
                            progress.total,
                            progress.relative_path
                        );
                    }
                },
            )?;
            print_json(&report)?;
        }
        Command::AuditLibrary { root, cache } => {
            let application = connect(cli.database)?;
            let config = ScanConfig::new(root, cache);
            let report = application.audit_library(&config, &CancellationToken::default())?;
            print_json(&report)?;
        }
        Command::Catalogs { registry } => {
            print_json(
                &StudioApplication::official_catalogs(registry)
                    .map_err(|error| StudioError(error.to_string()))?,
            )?;
        }
        Command::DiscoverCatalog {
            registry,
            catalog_id,
        } => {
            let database = required_database(cli.database)?;
            let report = StudioApplication::discover_official_catalog(
                registry,
                &catalog_id,
                database,
                &studio_app::AcquisitionPolicy::default(),
            )
            .map_err(|error| StudioError(error.to_string()))?;
            print_json(&report)?;
        }
        Command::CatalogCoverage {
            registry,
            producer,
            category,
            device_family,
            workspace_id,
        } => {
            let report = StudioApplication::official_catalog_coverage(
                registry,
                CoverageQuery {
                    producer,
                    category,
                    architecture: None,
                    device_family,
                    workspace_id,
                    excluded_candidate_ids: Vec::new(),
                },
            )
            .map_err(|error| StudioError(error.to_string()))?;
            print_json(&report)?;
        }
    }
    Ok(())
}

fn required_database(path: Option<PathBuf>) -> Result<PathBuf> {
    path.ok_or_else(|| StudioError("specificare --database <studio.sqlite3>".into()))
}

fn connect(path: Option<PathBuf>) -> Result<StudioApplication> {
    StudioApplication::connect(required_database(path)?)
}

fn print_inventory(summary: &studio_core::InventorySummary) {
    println!(
        "SQLite {} · sola lettura: {} · schema {}",
        summary.sqlite_version,
        summary.database_read_only,
        summary.schema_version.as_deref().unwrap_or("UNKNOWN")
    );
    println!(
        "Record: {} · fonti tecniche: {} · byte fonte: {} · pagine: {} · chunk: {}",
        summary.records, summary.technical_sources, summary.bytes, summary.pages, summary.chunks
    );
    for source in &summary.source_types {
        println!(
            "  {}: {} record · {} byte",
            source.source_type, source.count, source.bytes
        );
    }
}

fn print_document(document: &DocumentMetadata) {
    println!(
        "Titolo: {}\nID: {}\nPercorso: {}\nFormato: {}\nProduttore: {}\nPublication ID: {}\nRevisione: {}\nData: {}\nArchitettura: {}\nSHA256: {}\nByte: {}\nTipo fonte: {}\nLicenza/restrizioni: {} / {}\nStato: {}\nMetadati JSON: {}",
        document.title,
        document.id,
        document.path,
        optional(&document.format),
        document.producer,
        optional(&document.publication_id),
        optional(&document.revision),
        optional(&document.published),
        optional(&document.architecture),
        optional(&document.sha256),
        document
            .size_bytes
            .map_or_else(|| "UNKNOWN".into(), |n| n.to_string()),
        optional(&document.source_type),
        optional(&document.license),
        optional(&document.restrictions),
        optional(&document.status),
        optional(&document.metadata_json)
    );
}

fn optional(value: &Option<String>) -> &str {
    value.as_deref().unwrap_or("UNKNOWN")
}

fn print_paths(label: &str, paths: &[String]) {
    println!("{label} ({}):", paths.len());
    for path in paths {
        println!("  {path}");
    }
}

fn print_json(value: &impl Serialize) -> Result<()> {
    println!(
        "{}",
        serde_json::to_string_pretty(value).map_err(|error| StudioError(error.to_string()))?
    );
    Ok(())
}

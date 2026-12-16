use pdfium_render::prelude::{PdfRenderConfig, Pdfium};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

pub const MAX_PAGE_WIDTH: u16 = 3200;
pub const MAX_PAGE_HEIGHT: u16 = 3600;
pub const MAX_PAGE_PIXELS: u64 = 8_640_000;

#[derive(Debug)]
pub struct RenderedPage {
    pub request_id: u64,
    pub path: PathBuf,
    pub expected_sha256: String,
    pub page: u32,
    pub page_count: u32,
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

#[derive(Debug)]
pub struct RenderFailure {
    pub request_id: u64,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfOutlineEntry {
    pub title: String,
    pub depth: usize,
    pub page: Option<u32>,
}

#[derive(Debug)]
pub struct PdfOutline {
    pub request_id: u64,
    pub path: PathBuf,
    pub sha256: String,
    pub page_count: u32,
    pub entries: Vec<PdfOutlineEntry>,
}

#[derive(Debug)]
pub enum RenderEvent {
    Page(RenderedPage),
    Outline(PdfOutline),
    Error(RenderFailure),
}

enum Command {
    Render {
        request_id: u64,
        path: PathBuf,
        expected_sha256: String,
        page: u32,
        target_width: u16,
    },
    ReadOutline {
        request_id: u64,
        path: PathBuf,
        expected_sha256: String,
    },
    Stop,
}

pub struct PdfRenderService {
    sender: Sender<Command>,
    events: Receiver<RenderEvent>,
}

impl PdfRenderService {
    pub fn start(library_path: PathBuf) -> Self {
        let (sender, commands) = mpsc::channel();
        let (events_tx, events) = mpsc::channel();
        thread::Builder::new()
            .name("specweave-pdf-renderer".into())
            .spawn(move || run_renderer(library_path, commands, events_tx))
            .expect("PDF renderer worker thread could not be created");
        Self { sender, events }
    }

    pub fn request_page(
        &self,
        request_id: u64,
        path: PathBuf,
        expected_sha256: String,
        page: u32,
        target_width: u16,
    ) -> Result<(), String> {
        self.sender
            .send(Command::Render {
                request_id,
                path,
                expected_sha256,
                page,
                target_width: target_width.clamp(320, MAX_PAGE_WIDTH),
            })
            .map_err(|error| error.to_string())
    }

    pub fn try_recv(&self) -> Result<RenderEvent, mpsc::TryRecvError> {
        self.events.try_recv()
    }

    pub fn request_outline(
        &self,
        request_id: u64,
        path: PathBuf,
        expected_sha256: String,
    ) -> Result<(), String> {
        self.sender
            .send(Command::ReadOutline {
                request_id,
                path,
                expected_sha256,
            })
            .map_err(|error| error.to_string())
    }
}

impl Drop for PdfRenderService {
    fn drop(&mut self) {
        let _ = self.sender.send(Command::Stop);
    }
}

fn run_renderer(library_path: PathBuf, commands: Receiver<Command>, events: Sender<RenderEvent>) {
    let engine = library_path
        .canonicalize()
        .map_err(|error| format!("PDFium runtime path is not a readable absolute file: {error}"))
        .and_then(|path| {
            Pdfium::bind_to_library(&path)
                .map_err(|error| format!("PDFium load failed from {}: {error}", path.display()))
        })
        .map(Pdfium::new);
    while let Ok(command) = commands.recv() {
        match command {
            Command::Stop => break,
            Command::Render {
                request_id,
                path,
                expected_sha256,
                page,
                target_width,
            } => {
                let rendered = engine
                    .as_ref()
                    .map_err(|error| error.clone())
                    .and_then(|pdfium| {
                        render_page(pdfium, &path, &expected_sha256, page, target_width)
                    });
                let event = match rendered {
                    Ok(mut result) => {
                        result.request_id = request_id;
                        RenderEvent::Page(result)
                    }
                    Err(message) => RenderEvent::Error(RenderFailure {
                        request_id,
                        message,
                    }),
                };
                if events.send(event).is_err() {
                    break;
                }
            }
            Command::ReadOutline {
                request_id,
                path,
                expected_sha256,
            } => {
                let result = read_outline(&engine, &path, &expected_sha256, request_id);
                let event = match result {
                    Ok(outline) => RenderEvent::Outline(outline),
                    Err(message) => RenderEvent::Error(RenderFailure {
                        request_id,
                        message,
                    }),
                };
                if events.send(event).is_err() {
                    break;
                }
            }
        }
    }
}

fn read_outline(
    engine: &Result<Pdfium, String>,
    path: &Path,
    expected_sha256: &str,
    request_id: u64,
) -> Result<PdfOutline, String> {
    if !path.is_absolute() {
        return Err("PDF path must be absolute and canonicalized by the library service".into());
    }
    let actual_sha256 = hash_file(path)?;
    if !expected_sha256.is_empty() && !actual_sha256.eq_ignore_ascii_case(expected_sha256) {
        return Err(format!(
            "PDF revision hash mismatch: expected {expected_sha256}, found {actual_sha256}"
        ));
    }
    let pdfium = engine.as_ref().map_err(Clone::clone)?;
    let document = pdfium
        .load_pdf_from_file(path, None)
        .map_err(|error| format!("PDF open failed: {error}"))?;
    let page_count = document.pages().len() as u32;
    let entries = document
        .bookmarks()
        .iter()
        .filter_map(|bookmark| {
            let title = bookmark.title()?;
            let mut depth = 0;
            let mut parent = bookmark.parent();
            while let Some(current) = parent {
                depth += 1;
                if depth >= 64 {
                    break;
                }
                parent = current.parent();
            }
            let page = bookmark
                .destination()
                .and_then(|destination| destination.page_index().ok())
                .map(|index| index as u32 + 1);
            Some(PdfOutlineEntry { title, depth, page })
        })
        .collect();
    Ok(PdfOutline {
        request_id,
        path: path.to_path_buf(),
        sha256: actual_sha256,
        page_count,
        entries,
    })
}

fn render_page(
    pdfium: &Pdfium,
    path: &Path,
    expected_sha256: &str,
    page_number: u32,
    target_width: u16,
) -> Result<RenderedPage, String> {
    if !path.is_absolute() {
        return Err("PDF path must be absolute and canonicalized by the library service".into());
    }
    let actual_sha256 = hash_file(path)?;
    if !expected_sha256.is_empty() && !actual_sha256.eq_ignore_ascii_case(expected_sha256) {
        return Err(format!(
            "PDF revision hash mismatch: expected {expected_sha256}, found {actual_sha256}"
        ));
    }
    let document = pdfium
        .load_pdf_from_file(path, None)
        .map_err(|error| format!("PDF open failed: {error}"))?;
    let page_count = document.pages().len();
    if page_number == 0 || page_number > page_count as u32 {
        return Err(format!(
            "Physical page {page_number} is outside 1..={page_count}"
        ));
    }
    let page = document
        .pages()
        .get((page_number - 1) as i32)
        .map_err(|error| format!("PDF page load failed: {error}"))?;
    let bitmap = page
        .render_with_config(
            &PdfRenderConfig::new()
                .set_target_width(i32::from(target_width))
                .set_maximum_height(i32::from(MAX_PAGE_HEIGHT)),
        )
        .map_err(|error| format!("PDF page render failed: {error}"))?;
    let image = bitmap
        .as_image()
        .map_err(|error| format!("PDF bitmap conversion failed: {error}"))?
        .to_rgba8();
    let width = image.width() as usize;
    let height = image.height() as usize;
    if (width as u64).saturating_mul(height as u64) > MAX_PAGE_PIXELS {
        return Err("Rendered page exceeded the pixel safety limit".into());
    }
    Ok(RenderedPage {
        request_id: 0,
        path: path.to_path_buf(),
        expected_sha256: actual_sha256,
        page: page_number,
        page_count: page_count as u32,
        width,
        height,
        rgba: image.into_raw(),
    })
}

pub fn hash_file(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|error| error.to_string())?;
    let mut hasher = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let count = file.read(&mut buffer).map_err(|error| error.to_string())?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires PDFium runtime configured through SPECWEAVE_TEST_PDFIUM"]
    fn renders_synthetic_pdf_and_reads_native_bookmark_outline() {
        use lopdf::{
            Document, Object, Stream,
            content::{Content, Operation},
            dictionary,
        };
        let runtime = std::env::var_os("SPECWEAVE_TEST_PDFIUM").expect("set PDFium runtime path");
        let root =
            std::env::temp_dir().join(format!("specweave-pdf-render-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("synthetic.pdf");
        let mut document = Document::with_version("1.5");
        let pages_id = document.new_object_id();
        let font = document.add_object(
            dictionary! {"Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Courier"},
        );
        let resources = document.add_object(dictionary! {"Font" => dictionary! {"F1" => font}});
        let content = Content {
            operations: vec![
                Operation::new("BT", vec![]),
                Operation::new("Tf", vec!["F1".into(), 12.into()]),
                Operation::new("Td", vec![20.into(), 20.into()]),
                Operation::new("Tj", vec![lopdf::Object::string_literal("Synthetic PDF")]),
                Operation::new("ET", vec![]),
            ],
        };
        let stream = document.add_object(Stream::new(dictionary! {}, content.encode().unwrap()));
        let page = document.add_object(dictionary! {"Type" => "Page", "Parent" => pages_id, "Contents" => stream, "Resources" => resources, "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()]});
        document.objects.insert(
            pages_id,
            lopdf::Object::Dictionary(
                dictionary! {"Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1},
            ),
        );
        let outlines_id = document.new_object_id();
        let chapter = document.add_object(dictionary! {
            "Title" => lopdf::Object::string_literal("Chapter One"),
            "Parent" => outlines_id,
            "Dest" => vec![page.into(), "Fit".into()],
        });
        let subsection = document.add_object(dictionary! {
            "Title" => lopdf::Object::string_literal("Section One"),
            "Parent" => chapter,
            "Dest" => vec![page.into(), "Fit".into()],
        });
        if let Ok(Object::Dictionary(chapter_dictionary)) = document.get_object_mut(chapter) {
            chapter_dictionary.set("First", subsection);
            chapter_dictionary.set("Last", subsection);
            chapter_dictionary.set("Count", 1);
        }
        let outlines = dictionary! {
            "Type" => "Outlines",
            "First" => chapter,
            "Last" => chapter,
            "Count" => 1,
        };
        document
            .objects
            .insert(outlines_id, Object::Dictionary(outlines));
        let catalog = document.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
            "Outlines" => outlines_id,
        });
        document.trailer.set("Root", catalog);
        document.save(&path).unwrap();
        let hash = hash_file(&path).unwrap();
        let pdfium = Pdfium::new(Pdfium::bind_to_library(PathBuf::from(runtime)).unwrap());
        let result = render_page(&pdfium, &path, &hash, 1, 640).unwrap();
        assert_eq!(result.page_count, 1);
        assert!(result.width > 0 && result.height > 0 && !result.rgba.is_empty());
        let outline = read_outline(&Ok(pdfium), &path, &hash, 42).unwrap();
        assert_eq!(outline.request_id, 42);
        assert_eq!(outline.page_count, 1);
        assert_eq!(outline.entries.len(), 2);
        assert_eq!(outline.entries[0].title, "Chapter One");
        assert_eq!(outline.entries[0].depth, 0);
        assert_eq!(outline.entries[0].page, Some(1));
        assert_eq!(outline.entries[1].title, "Section One");
        assert_eq!(outline.entries[1].depth, 1);
        let _ = std::fs::remove_dir_all(root);
    }
}

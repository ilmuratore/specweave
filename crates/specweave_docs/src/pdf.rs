use std::{
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

use anyhow::{Context as _, Result, anyhow};
use pdfium_render::prelude::{
    PdfBitmapFormat, PdfBookmark, PdfDocument, PdfRenderConfig, Pdfium, PdfiumError,
};

/// Malformed outlines can be cyclic or very deep; these bounds keep the walk finite.
const MAX_BOOKMARK_DEPTH: u16 = 16;
const MAX_BOOKMARKS: usize = 100_000;

/// PDFium, loaded from a dynamic library shipped next to SpecWeave.
///
/// Create one per process and share it: dropping an instance shuts the library down for
/// every other instance.
pub struct PdfEngine {
    pdfium: Pdfium,
    /// PDFium is not thread-safe: `pdfium-render` serializes single calls, but documents used
    /// from several threads at once still crash it, so each whole operation holds this lock.
    operation: Mutex<()>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bookmark {
    pub title: String,
    /// 1-based page number.
    pub page: u32,
    /// 1 for top-level bookmarks.
    pub level: u16,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ExtractedPdf {
    /// Text of each page; index 0 is page 1.
    pub pages: Vec<String>,
    pub bookmarks: Vec<Bookmark>,
}

/// A rendered page in BGRA order, 4 bytes per pixel.
pub struct RenderedPage {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl PdfEngine {
    /// Loads PDFium from the first of `directories` that contains it.
    pub fn load(directories: &[PathBuf]) -> Result<Self> {
        let mut errors = Vec::new();
        for directory in directories {
            let library = Pdfium::pdfium_platform_library_name_at_path(directory);
            match Pdfium::bind_to_library(&library) {
                Ok(bindings) => {
                    return Ok(Self {
                        pdfium: Pdfium::new(bindings),
                        operation: Mutex::new(()),
                    });
                }
                Err(error) => errors.push(format!("{}: {error}", library.display())),
            }
        }
        Err(anyhow!("PDFium not found ({})", errors.join("; ")))
    }

    pub fn extract(
        &self,
        path: &Path,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<ExtractedPdf>> {
        let _operation = self.lock();
        let document = self.open(path)?;
        let mut pages = Vec::new();
        for page in document.pages().iter() {
            if cancelled() {
                return Ok(None);
            }
            let text = page
                .text()
                .map_err(|error| pdfium_error(error, path))?
                .all();
            pages.push(text);
        }
        let mut bookmarks = Vec::new();
        collect_bookmarks(document.bookmarks().root(), 1, &mut bookmarks);
        Ok(Some(ExtractedPdf { pages, bookmarks }))
    }

    /// Renders 1-based `page` scaled to `width` pixels.
    pub fn render(&self, path: &Path, page: u32, width: u32) -> Result<RenderedPage> {
        let _operation = self.lock();
        let document = self.open(path)?;
        let index = page
            .checked_sub(1)
            .and_then(|index| u16::try_from(index).ok())
            .with_context(|| format!("page {page} is out of range"))?;
        let page_handle = document
            .pages()
            .get(index)
            .map_err(|error| pdfium_error(error, path))?;
        let width = i32::try_from(width).context("render width is out of range")?;
        let config = PdfRenderConfig::new()
            .set_target_width(width)
            .set_format(PdfBitmapFormat::BGRA)
            .render_form_data(true);
        let bitmap = page_handle
            .render_with_config(&config)
            .map_err(|error| pdfium_error(error, path))?;
        Ok(RenderedPage {
            width: u32::try_from(bitmap.width()).context("negative bitmap width")?,
            height: u32::try_from(bitmap.height()).context("negative bitmap height")?,
            bgra: bitmap.as_raw_bytes(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, ()> {
        // The lock guards no data, so a panic in another operation leaves nothing inconsistent.
        self.operation
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn open(&self, path: &Path) -> Result<PdfDocument<'_>> {
        self.pdfium
            .load_pdf_from_file(path, None)
            .map_err(|error| pdfium_error(error, path))
    }
}

fn collect_bookmarks(first: Option<PdfBookmark<'_>>, level: u16, out: &mut Vec<Bookmark>) {
    let mut node = first;
    while let Some(bookmark) = node {
        if out.len() >= MAX_BOOKMARKS {
            return;
        }
        // Bookmarks point to their page either directly or through a "GoTo" action.
        let page = bookmark
            .destination()
            .and_then(|destination| destination.page_index().ok())
            .or_else(|| {
                let action = bookmark.action()?;
                let local = action.as_local_destination_action()?;
                local.destination().ok()?.page_index().ok()
            })
            .and_then(|index| u32::from(index).checked_add(1));
        if let (Some(title), Some(page)) = (bookmark.title(), page) {
            let title = title.trim().to_string();
            if !title.is_empty() {
                out.push(Bookmark { title, page, level });
            }
        }
        if level < MAX_BOOKMARK_DEPTH {
            collect_bookmarks(bookmark.first_child(), level + 1, out);
        }
        node = bookmark.next_sibling();
    }
}

fn pdfium_error(error: PdfiumError, path: &Path) -> anyhow::Error {
    anyhow!("PDFium could not read {}: {error}", path.display())
}

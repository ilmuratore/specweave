use std::{
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

use anyhow::{Context as _, Result, anyhow};

use crate::paragraphs::{PageLayout, TextRun};
use pdfium_render::prelude::{
    PdfBitmapFormat, PdfBookmark, PdfDocument, PdfPageText, PdfRenderConfig, Pdfium, PdfiumError,
};

use crate::paragraphs::BROKEN_WORD;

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

#[derive(Debug, PartialEq)]
pub struct ExtractedPdf {
    /// Text of each page; index 0 is page 1.
    pub pages: Vec<String>,
    /// Position of the text of each page, to rebuild its paragraphs.
    pub layouts: Vec<PageLayout>,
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
        let mut layouts = Vec::new();
        for page in document.pages().iter() {
            if cancelled() {
                return Ok(None);
            }
            let text = page.text().map_err(|error| pdfium_error(error, path))?;
            layouts.push(PageLayout {
                height: page.height().value,
                runs: text_runs(&text),
            });
            pages.push(text.all().replace(BROKEN_WORD, "-\r\n"));
        }
        let mut bookmarks = Vec::new();
        collect_bookmarks(document.bookmarks().root(), 1, &mut bookmarks);
        Ok(Some(ExtractedPdf {
            pages,
            layouts,
            bookmarks,
        }))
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

/// The text of a page as runs of characters between the line breaks PDFium finds, in its
/// reading order. The characters are those of [`PdfPageText::all`], so the runs keep the text
/// exactly; white space does not count towards their bounds.
fn text_runs(text: &PdfPageText<'_>) -> Vec<TextRun> {
    let mut runs = Vec::new();
    let mut current: Option<TextRun> = None;
    for character in text.chars().iter() {
        let Some(unicode) = character.unicode_char() else {
            continue;
        };
        if unicode == '\r' || unicode == '\n' {
            runs.extend(current.take());
            continue;
        }
        if unicode == BROKEN_WORD {
            if let Some(mut run) = current.take() {
                run.text.push(BROKEN_WORD);
                runs.push(run);
            }
            continue;
        }
        let bounds = (!unicode.is_whitespace())
            .then(|| character.tight_bounds().ok())
            .flatten()
            .filter(|bounds| bounds.width().value > 0. || bounds.height().value > 0.);
        match (&mut current, bounds) {
            (Some(run), bounds) => {
                if let Some(bounds) = bounds {
                    run.left = run.left.min(bounds.left().value);
                    run.right = run.right.max(bounds.right().value);
                    run.top = run.top.max(bounds.top().value);
                    run.bottom = run.bottom.min(bounds.bottom().value);
                }
                run.text.push(unicode);
            }
            (None, Some(bounds)) => {
                current = Some(TextRun {
                    left: bounds.left().value,
                    right: bounds.right().value,
                    top: bounds.top().value,
                    bottom: bounds.bottom().value,
                    text: unicode.to_string(),
                });
            }
            // Leading white space of a run carries no text.
            (None, None) => {}
        }
    }
    runs.extend(current);
    runs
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

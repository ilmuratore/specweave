use std::{path::PathBuf, sync::Arc, time::Duration};

use editor::Editor;
use gpui::{
    Anchor, App, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, Focusable, ImageFrame,
    ImageSource, KeyBinding, Render, RenderImage, SharedString, Task, WeakEntity, Window, img, px,
};
use specweave_docs::{Bookmark, SourceKind, citation, tools::Language};
use text::Point;
use ui::{
    Button, ContextMenu, IconButton, IconName, Label, LabelSize, PopoverMenu, Tooltip, prelude::*,
};
use util::ResultExt as _;
use workspace::{
    OpenOptions, Workspace,
    item::{Item, ItemEvent},
};

use crate::{CopyCitation, DocsStore, NextPage, PreviousPage, ZoomIn, ZoomOut};

/// The action that offers a text to the agent the maintainer chooses (`specweave_agents`).
pub const SEND_TO_AGENT_ACTION: &str = "project::SendResponseToAgent";

const BASE_WIDTH: f32 = 816.;
const MIN_ZOOM: f32 = 0.5;
const MAX_ZOOM: f32 = 3.;
const ZOOM_STEP: f32 = 1.25;
/// Renders wait for the window to settle, so that holding a key does not queue many pages.
const RENDER_DELAY: Duration = Duration::from_millis(30);

pub(crate) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("right", NextPage, Some("DocsReader")),
        KeyBinding::new("pagedown", NextPage, Some("DocsReader")),
        KeyBinding::new("left", PreviousPage, Some("DocsReader")),
        KeyBinding::new("pageup", PreviousPage, Some("DocsReader")),
        KeyBinding::new("ctrl-=", ZoomIn, Some("DocsReader")),
        KeyBinding::new("ctrl--", ZoomOut, Some("DocsReader")),
    ]);
}

/// Opens the PDF with catalog id `key` at `page`, reusing a reader already showing it.
pub(crate) fn open(
    workspace: &mut Workspace,
    key: String,
    page: u32,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let existing = workspace
        .items_of_type::<DocsReader>(cx)
        .find(|reader| reader.read(cx).key == key);
    if let Some(reader) = existing {
        workspace.activate_item(&reader, true, true, window, cx);
        reader.update(cx, |reader, cx| reader.go_to(page, cx));
        return;
    }
    let reader = cx.new(|cx| DocsReader::new(key, page, cx));
    workspace.add_item_to_active_pane(Box::new(reader), None, true, window, cx);
}

/// Opens a mirrored Markdown file in the editor, at the heading of `section`.
pub(crate) fn open_markdown(
    workspace: Entity<Workspace>,
    path: PathBuf,
    section: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    let heading_row = section.and_then(|section| {
        let text = std::fs::read_to_string(&path).log_err()?;
        text.lines().position(|line| {
            let line = line.trim_start();
            line.starts_with('#') && line.trim_start_matches('#').trim() == section
        })
    });
    let row = heading_row.and_then(|row| u32::try_from(row).ok());
    open_at_row(workspace, path, row, window, cx);
}

/// Opens `path` in an editor, with the cursor on `row` (counted from 0) if given.
pub(crate) fn open_at_row(
    workspace: Entity<Workspace>,
    path: PathBuf,
    row: Option<u32>,
    window: &mut Window,
    cx: &mut App,
) {
    let open = workspace.update(cx, |workspace, cx| {
        workspace.open_abs_path(path, OpenOptions::default(), window, cx)
    });
    window
        .spawn(cx, async move |cx| {
            let item = open.await?;
            if let (Some(row), Some(editor)) = (row, item.downcast::<Editor>()) {
                editor.update_in(cx, |editor, window, cx| {
                    editor.go_to_singleton_buffer_point(Point::new(row, 0), window, cx);
                })?;
            }
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
}

pub struct DocsReader {
    key: String,
    title: SharedString,
    revision: String,
    pages: u32,
    page: u32,
    section: Option<String>,
    zoom: f32,
    bookmarks: Vec<Bookmark>,
    show_bookmarks: bool,
    image: Option<Arc<RenderImage>>,
    image_size: (f32, f32),
    error: Option<SharedString>,
    store: Entity<DocsStore>,
    focus_handle: FocusHandle,
    render_task: Task<()>,
    page_task: Task<()>,
    _load_task: Task<()>,
}

impl DocsReader {
    fn new(key: String, page: u32, cx: &mut Context<Self>) -> Self {
        let store = DocsStore::global(cx);
        let document = store.read(cx).document(key.clone(), cx);
        let bookmarks = store.read(cx).bookmarks(key.clone(), cx);
        let load_task = cx.spawn(async move |reader: WeakEntity<Self>, cx| {
            let document = document.await;
            let bookmarks = bookmarks.await;
            reader
                .update(cx, |reader, cx| {
                    match document {
                        Ok(Some(document)) => {
                            reader.title = document.title.into();
                            reader.revision = document.revision;
                            reader.pages = document.pages;
                        }
                        Ok(None) => {
                            reader.error = Some(format!("{} is not indexed", reader.key).into())
                        }
                        Err(error) => reader.error = Some(format!("{error:#}").into()),
                    }
                    reader.bookmarks = bookmarks.log_err().unwrap_or_default();
                    let page = reader.page;
                    reader.go_to(page, cx);
                })
                .log_err();
        });
        Self {
            title: key.clone().into(),
            key,
            revision: String::new(),
            pages: 0,
            page: page.max(1),
            section: None,
            zoom: 1.,
            bookmarks: Vec::new(),
            show_bookmarks: false,
            image: None,
            image_size: (0., 0.),
            error: None,
            store,
            focus_handle: cx.focus_handle(),
            render_task: Task::ready(()),
            page_task: Task::ready(()),
            _load_task: load_task,
        }
    }

    fn go_to(&mut self, page: u32, cx: &mut Context<Self>) {
        self.page = if self.pages == 0 {
            page.max(1)
        } else {
            page.clamp(1, self.pages)
        };
        let section = self.store.read(cx).page(self.key.clone(), self.page, cx);
        self.page_task = cx.spawn(async move |reader, cx| {
            let section = section
                .await
                .log_err()
                .flatten()
                .and_then(|page| page.section);
            reader
                .update(cx, |reader, cx| {
                    reader.section = section;
                    cx.notify();
                })
                .log_err();
        });
        self.render_page(cx);
        cx.notify();
    }

    fn render_page(&mut self, cx: &mut Context<Self>) {
        if self.pages == 0 {
            return;
        }
        let key = self.key.clone();
        let page = self.page;
        let width = BASE_WIDTH * self.zoom;
        self.render_task = cx.spawn(async move |reader, cx| {
            cx.background_executor().timer(RENDER_DELAY).await;
            let Ok(render) = reader.update(cx, |reader, cx| {
                let scale = cx
                    .active_window()
                    .and_then(|window| window.update(cx, |_, window, _| window.scale_factor()).ok())
                    .unwrap_or(1.);
                // Truncating is fine: the size is a whole number of device pixels.
                let device_width = (width * scale).round() as u32;
                (
                    reader.store.read(cx).render(&key, page, device_width, cx),
                    scale,
                )
            }) else {
                return;
            };
            let (render, scale) = render;
            let rendered = render.await.and_then(|rendered| {
                let frame = ImageFrame::from_bgra(
                    rendered.width,
                    rendered.height,
                    rendered.bgra,
                    Duration::ZERO,
                )?;
                Ok((
                    Arc::new(RenderImage::from_frames([frame])),
                    rendered.width as f32 / scale,
                    rendered.height as f32 / scale,
                ))
            });
            reader
                .update(cx, |reader, cx| {
                    match rendered {
                        Ok((image, width, height)) => {
                            if let Some(previous) = reader.image.replace(image) {
                                cx.drop_image(previous, None);
                            }
                            reader.image_size = (width, height);
                            reader.error = None;
                        }
                        Err(error) => reader.error = Some(format!("{error:#}").into()),
                    }
                    cx.notify();
                })
                .log_err();
        });
    }

    fn citation(&self) -> String {
        citation(
            SourceKind::Pdf,
            &self.key,
            &self.revision,
            self.section.as_deref(),
            self.page,
        )
    }

    fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        self.render_page(cx);
        cx.notify();
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let page = self.page;
        h_flex()
            .gap_1()
            .p_1()
            .border_b_1()
            .border_color(cx.theme().colors().border)
            .child(
                IconButton::new("bookmarks", IconName::ListTree)
                    .toggle_state(self.show_bookmarks)
                    .tooltip(Tooltip::text("Bookmarks"))
                    .on_click(cx.listener(|reader, _, _, cx| {
                        reader.show_bookmarks = !reader.show_bookmarks;
                        cx.notify();
                    })),
            )
            .child(
                IconButton::new("previous-page", IconName::ChevronLeft)
                    .disabled(page <= 1)
                    .tooltip(Tooltip::text("Previous page"))
                    .on_click(cx.listener(|reader, _, _, cx| {
                        reader.go_to(reader.page.saturating_sub(1), cx)
                    })),
            )
            .child(Label::new(format!("{} / {}", self.page, self.pages)).size(LabelSize::Small))
            .child(
                IconButton::new("next-page", IconName::ChevronRight)
                    .disabled(page >= self.pages)
                    .tooltip(Tooltip::text("Next page"))
                    .on_click(cx.listener(|reader, _, _, cx| reader.go_to(reader.page + 1, cx))),
            )
            .child(
                IconButton::new("zoom-out", IconName::Dash)
                    .tooltip(Tooltip::text("Zoom out"))
                    .on_click(
                        cx.listener(|reader, _, _, cx| {
                            reader.set_zoom(reader.zoom / ZOOM_STEP, cx)
                        }),
                    ),
            )
            .child(Label::new(format!("{:.0}%", self.zoom * 100.)).size(LabelSize::Small))
            .child(
                IconButton::new("zoom-in", IconName::Plus)
                    .tooltip(Tooltip::text("Zoom in"))
                    .on_click(
                        cx.listener(|reader, _, _, cx| {
                            reader.set_zoom(reader.zoom * ZOOM_STEP, cx)
                        }),
                    ),
            )
            .child(div().flex_1())
            .child(
                Label::new(self.section.clone().unwrap_or_default())
                    .size(LabelSize::Small)
                    .color(Color::Muted)
                    .truncate(),
            )
            .child(self.render_translate_menu(cx))
            .child(
                Button::new("copy-citation", "Copy Citation")
                    .label_size(LabelSize::Small)
                    .on_click(cx.listener(|reader, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(reader.citation()));
                    })),
            )
    }

    /// The menu of languages: the chosen one sends the page, with the translation rules, to the
    /// agent the maintainer picks, next to the original.
    fn render_translate_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let reader = cx.entity().downgrade();
        PopoverMenu::new("translate-page")
            .trigger_with_tooltip(
                Button::new("translate-page-button", "Translate").label_size(LabelSize::Small),
                Tooltip::text("Translate this page with an agent, next to the original"),
            )
            .anchor(Anchor::TopRight)
            .menu(move |window, cx| {
                let reader = reader.clone();
                Some(ContextMenu::build(window, cx, move |mut menu, _, _| {
                    for language in Language::ALL {
                        let reader = reader.clone();
                        menu = menu.entry(language.native_name(), None, move |window, cx| {
                            reader
                                .update(cx, |reader, cx| reader.translate(language, window, cx))
                                .ok();
                        });
                    }
                    menu
                }))
            })
    }

    fn translate(&mut self, language: Language, window: &mut Window, cx: &mut Context<Self>) {
        let request =
            self.store
                .read(cx)
                .translation_request(self.key.clone(), self.page, language, cx);
        cx.spawn_in(window, async move |_, cx| {
            let text = request.await?;
            cx.update(|window, cx| {
                // The agent chooser is in a crate that depends on this one: the action is built
                // by name.
                let action = cx.build_action(
                    SEND_TO_AGENT_ACTION,
                    Some(serde_json::json!({ "text": text })),
                )?;
                window.dispatch_action(action, cx);
                anyhow::Ok(())
            })?
        })
        .detach_and_log_err(cx);
    }

    fn render_bookmarks(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .id("docs-bookmarks")
            .w(px(280.))
            .h_full()
            .overflow_y_scroll()
            .border_r_1()
            .border_color(cx.theme().colors().border)
            .p_1()
            .children(self.bookmarks.iter().enumerate().map(|(index, bookmark)| {
                let page = bookmark.page;
                let indent = f32::from(bookmark.level.saturating_sub(1).min(8)) * 12.;
                div()
                    .id(("docs-bookmark", index))
                    .pl(px(indent))
                    .py_0p5()
                    .rounded_sm()
                    .cursor_pointer()
                    .when(page == self.page, |row| {
                        row.bg(cx.theme().colors().element_selected)
                    })
                    .hover(|style| style.bg(cx.theme().colors().element_hover))
                    .on_click(cx.listener(move |reader, _, _, cx| reader.go_to(page, cx)))
                    .child(
                        Label::new(bookmark.title.clone())
                            .size(LabelSize::Small)
                            .truncate(),
                    )
            }))
    }
}

impl EventEmitter<ItemEvent> for DocsReader {}

impl Focusable for DocsReader {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Item for DocsReader {
    type Event = ItemEvent;

    fn tab_content_text(&self, _detail: usize, _cx: &App) -> SharedString {
        self.title.clone()
    }

    fn tab_tooltip_text(&self, _: &App) -> Option<SharedString> {
        Some(format!("{} rev. {}", self.key, self.revision).into())
    }

    fn tab_icon(&self, _window: &Window, _cx: &App) -> Option<Icon> {
        Some(Icon::new(IconName::Book))
    }

    fn show_toolbar(&self) -> bool {
        false
    }

    fn to_item_events(event: &Self::Event, f: &mut dyn FnMut(ItemEvent)) {
        f(*event)
    }
}

impl Render for DocsReader {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = match (&self.image, &self.error) {
            (_, Some(error)) => div()
                .p_4()
                .child(Label::new(error.clone()).color(Color::Error)),
            (Some(image), None) => div().p_4().child(
                img(ImageSource::Render(image.clone()))
                    .w(px(self.image_size.0))
                    .h(px(self.image_size.1)),
            ),
            (None, None) => div()
                .p_4()
                .child(Label::new("Loading…").color(Color::Muted)),
        };
        v_flex()
            .key_context("DocsReader")
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(cx.theme().colors().editor_background)
            .on_action(cx.listener(|reader, _: &NextPage, _, cx| reader.go_to(reader.page + 1, cx)))
            .on_action(cx.listener(|reader, _: &PreviousPage, _, cx| {
                reader.go_to(reader.page.saturating_sub(1), cx)
            }))
            .on_action(
                cx.listener(|reader, _: &ZoomIn, _, cx| {
                    reader.set_zoom(reader.zoom * ZOOM_STEP, cx)
                }),
            )
            .on_action(cx.listener(|reader, _: &ZoomOut, _, cx| {
                reader.set_zoom(reader.zoom / ZOOM_STEP, cx)
            }))
            .on_action(cx.listener(|reader, _: &CopyCitation, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(reader.citation()));
            }))
            .child(self.render_toolbar(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .when(self.show_bookmarks, |row| {
                        row.child(self.render_bookmarks(cx))
                    })
                    .child(
                        div()
                            .id("docs-page")
                            .flex_1()
                            .h_full()
                            .overflow_scroll()
                            .flex()
                            .justify_center()
                            .child(page),
                    ),
            )
    }
}

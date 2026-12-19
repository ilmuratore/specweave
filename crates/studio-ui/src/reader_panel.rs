use super::*;

pub(crate) fn reader_panel(ui: &mut egui::Ui, state: &mut StudioState) {
    ui.heading(if state.english {
        "Reference reader"
    } else {
        "Lettore dei riferimenti"
    });
    let Some(hit) = state.selected.clone() else {
        ui.label(if state.english {
            "Select a search result to inspect its source reference."
        } else {
            "Seleziona un risultato per consultare il riferimento."
        });
        return;
    };
    if hit.path.to_ascii_lowercase().ends_with(".pdf") && ui.ui_contains_pointer() {
        let (control, scroll) =
            ui.input(|input| (input.modifiers.ctrl, input.smooth_scroll_delta.y));
        if control && scroll.abs() > f32::EPSILON {
            state.pdf_zoom =
                (state.pdf_zoom * if scroll > 0.0 { 1.1 } else { 0.9 }).clamp(0.5, 4.0);
            state.pdf_fit_width = false;
            state.pdf_fit_page = false;
            state.settings.pdf_zoom = state.pdf_zoom;
            state.save_settings();
        }
    }
    if let Some(renderer) = &state.pdf_renderer {
        loop {
            match renderer.try_recv() {
                Ok(RenderEvent::Page(page))
                    if state.pdf_active_request == Some(page.request_id) =>
                {
                    if page.height > 0 {
                        state.pdf_page_aspect_ratio = page.width as f32 / page.height as f32;
                    }
                    let image = egui::ColorImage::from_rgba_unmultiplied(
                        [page.width, page.height],
                        &page.rgba,
                    );
                    let texture =
                        ui.ctx()
                            .load_texture("pdf-page", image, egui::TextureOptions::LINEAR);
                    state.pdf_page_count = Some(page.page_count);
                    if let Some(key) = state.pdf_pending_key.take().filter(|key| {
                        key.path == page.path
                            && key.sha256 == page.expected_sha256
                            && key.page == page.page
                    }) {
                        state.pdf_cache.push_front(PdfTexture {
                            key,
                            page_count: page.page_count,
                            texture,
                        });
                        state.pdf_cache.truncate(2);
                    }
                    state.pdf_active_request = None;
                    state.pdf_error = None;
                }
                Ok(RenderEvent::Outline(outline))
                    if state
                        .pdf_outline_pending
                        .as_ref()
                        .is_some_and(|(id, path, sha)| {
                            *id == outline.request_id
                                && *path == outline.path
                                && *sha == outline.sha256
                        }) =>
                {
                    state.pdf_page_count = Some(outline.page_count);
                    state.pdf_outline = outline.entries;
                    state.pdf_outline_key = Some((outline.path, outline.sha256));
                    state.pdf_outline_pending = None;
                    state.pdf_outline_error = None;
                }
                Ok(RenderEvent::Error(error))
                    if state.pdf_active_request == Some(error.request_id) =>
                {
                    state.pdf_error = Some(error.message);
                    state.pdf_active_request = None;
                    state.pdf_pending_key = None;
                }
                Ok(RenderEvent::Error(error))
                    if state
                        .pdf_outline_pending
                        .as_ref()
                        .is_some_and(|(id, _, _)| *id == error.request_id) =>
                {
                    state.pdf_outline_error = Some(error.message);
                    state.pdf_outline_pending = None;
                }
                Ok(_) => {}
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
    }
    ui.label(format!(
        "{} - {}",
        hit.title,
        hit.revision.as_deref().unwrap_or("UNKNOWN")
    ));
    ui.monospace(format!(
        "{} - SHA256 {}",
        hit.path,
        hit.sha256.as_deref().unwrap_or("UNKNOWN")
    ));
    ui.monospace(format!("Label: {}", hit.stable_label));
    if hit.source_type == "SOURCE_CODE"
        && ui
            .button(if state.english {
                "Open source in editor"
            } else {
                "Apri sorgente nell'editor"
            })
            .clicked()
    {
        state.open_search_hit(&hit);
    }
    if state.application.is_some() {
        state.request_resolve_label(&hit.stable_label);
        let source_path = state.reader_resolved_source_path.clone();
        let resolved: Option<Result<Option<DocumentView>, String>> = if state.reader_resolved_ready
        {
            if let Some(error) = &state.reader_resolved_error {
                Some(Err(error.clone()))
            } else {
                Some(Ok(state.reader_resolved_document.clone()))
            }
        } else {
            None
        };
        if resolved.is_none() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(if state.english {
                    "Resolving reference…"
                } else {
                    "Risoluzione riferimento…"
                });
            });
        }
        if let Some(result) = resolved {
            match result {
                Ok(Some(document)) => {
                    ui.label(format!("{} - {:?}", document.locator, document.pages));
                    if hit.path.to_ascii_lowercase().ends_with(".pdf") {
                        if let Some(path) = source_path
                            .as_ref()
                            .and_then(|path| path.canonicalize().ok())
                        {
                            let sha = hit.sha256.clone().unwrap_or_default();
                            let outline_key = (path.clone(), sha.clone());
                            if state.pdf_outline_key.as_ref() != Some(&outline_key)
                                && state.pdf_outline_pending.as_ref().is_none_or(
                                    |(_, pending_path, pending_sha)| {
                                        pending_path != &path || pending_sha != &sha
                                    },
                                )
                            {
                                if state.pdf_renderer.is_none() {
                                    state.pdf_renderer = Some(PdfRenderService::start(
                                        PathBuf::from(&state.settings.pdfium_path),
                                    ));
                                }
                                state.pdf_request_id = state.pdf_request_id.wrapping_add(1);
                                let request_id = state.pdf_request_id;
                                state.pdf_outline_request_id = request_id;
                                if let Some(renderer) = &state.pdf_renderer {
                                    match renderer.request_outline(
                                        request_id,
                                        path.clone(),
                                        sha.clone(),
                                    ) {
                                        Ok(()) => {
                                            state.pdf_outline_pending =
                                                Some((request_id, path.clone(), sha.clone()));
                                            state.pdf_outline_error = None;
                                        }
                                        Err(error) => state.pdf_outline_error = Some(error),
                                    }
                                }
                            }
                            if state.pdf_outline_key.as_ref() == Some(&outline_key) {
                                ui.collapsing("Document outline", |ui| {
                                    if state.pdf_outline.is_empty() {
                                        ui.weak("This PDF has no navigable native bookmarks.");
                                    }
                                    for entry in state.pdf_outline.clone() {
                                        ui.horizontal(|ui| {
                                            ui.add_space((entry.depth.min(12) * 14) as f32);
                                            let label = entry.title;
                                            if let Some(page) = entry.page {
                                                if ui
                                                    .button(format!("{label}  ·  p. {page}"))
                                                    .clicked()
                                                {
                                                    state.pdf_page = page;
                                                    state
                                                        .settings
                                                        .pdf_last_pages
                                                        .insert(hit.document_id.clone(), page);
                                                    state.save_settings();
                                                }
                                            } else {
                                                ui.label(label);
                                            }
                                        });
                                    }
                                });
                            } else if let Some(error) = &state.pdf_outline_error {
                                ui.colored_label(egui::Color32::LIGHT_RED, error);
                            } else {
                                ui.weak("Loading PDF bookmarks…");
                            }
                        }
                        let mut page_changed = false;
                        let initial_zoom = state.pdf_zoom;
                        ui.horizontal(|ui| {
                            if ui.button("◀").clicked() {
                                state.pdf_page = state.pdf_page.saturating_sub(1).max(1);
                                page_changed = true;
                            }
                            let mut page = state.pdf_page;
                            ui.add(
                                egui::DragValue::new(&mut page)
                                    .range(1..=state.pdf_page_count.unwrap_or(u32::MAX)),
                            );
                            if page != state.pdf_page {
                                state.pdf_page =
                                    page.max(1).min(state.pdf_page_count.unwrap_or(u32::MAX));
                                page_changed = true;
                            }
                            ui.label(format!(
                                "Page {} / {}",
                                state.pdf_page,
                                state
                                    .pdf_page_count
                                    .map_or_else(|| "—".to_owned(), |count| count.to_string())
                            ));
                            if ui.button("▶").clicked() {
                                state.pdf_page = state
                                    .pdf_page
                                    .saturating_add(1)
                                    .min(state.pdf_page_count.unwrap_or(u32::MAX));
                                page_changed = true;
                            }
                            if ui.button("−").clicked() {
                                state.pdf_zoom = (state.pdf_zoom / 1.15).clamp(0.5, 4.0);
                                state.pdf_fit_width = false;
                                state.pdf_fit_page = false;
                            }
                            if ui.button("+").clicked() {
                                state.pdf_zoom = (state.pdf_zoom * 1.15).clamp(0.5, 4.0);
                                state.pdf_fit_width = false;
                                state.pdf_fit_page = false;
                            }
                            let mut zoom_percent = (state.pdf_zoom * 100.0).round() as u16;
                            if ui
                                .add(
                                    egui::DragValue::new(&mut zoom_percent)
                                        .range(50..=400)
                                        .suffix("%"),
                                )
                                .changed()
                            {
                                state.pdf_zoom = f32::from(zoom_percent) / 100.0;
                                state.pdf_fit_width = false;
                                state.pdf_fit_page = false;
                            }
                            egui::ComboBox::from_id_salt("pdf-zoom-presets")
                                .selected_text("Preset")
                                .show_ui(ui, |ui| {
                                    for percent in PDF_ZOOM_PRESETS {
                                        if ui.button(format!("{percent}%")).clicked() {
                                            state.pdf_zoom = f32::from(percent) / 100.0;
                                            state.pdf_fit_width = false;
                                            state.pdf_fit_page = false;
                                        }
                                    }
                                });
                            if ui
                                .button(if state.english {
                                    "Fit width"
                                } else {
                                    "Adatta larghezza"
                                })
                                .clicked()
                            {
                                state.pdf_fit_width = true;
                                state.pdf_fit_page = false;
                            }
                            if ui.button("Fit page").clicked() {
                                state.pdf_fit_page = true;
                                state.pdf_fit_width = false;
                            }
                            if ui.button("Fullscreen").clicked() {
                                state.pdf_fullscreen = !state.pdf_fullscreen;
                                ui.ctx()
                                    .send_viewport_cmd(egui::ViewportCommand::Fullscreen(
                                        state.pdf_fullscreen,
                                    ));
                            }
                            ui.checkbox(
                                &mut state.pdf_show_indexed_text,
                                if state.english {
                                    "Indexed text"
                                } else {
                                    "Testo indicizzato"
                                },
                            );
                        });
                        if page_changed {
                            state
                                .settings
                                .pdf_last_pages
                                .insert(hit.document_id.clone(), state.pdf_page);
                            state.save_settings();
                        }
                        state.settings.pdf_zoom = state.pdf_zoom;
                        if (state.pdf_zoom - initial_zoom).abs() > f32::EPSILON {
                            state.save_settings();
                        }
                        if !state.pdf_show_indexed_text {
                            let absolute = source_path
                                .as_ref()
                                .and_then(|path| path.canonicalize().ok());
                            if let Some(path) = absolute {
                                let pixels_per_point = ui.ctx().pixels_per_point().max(1.0);
                                let logical_width = if state.pdf_fit_width {
                                    ui.available_width().max(320.0)
                                } else if state.pdf_fit_page {
                                    (ui.available_height().max(320.0) * state.pdf_page_aspect_ratio)
                                        .min(ui.available_width().max(320.0))
                                } else {
                                    900.0 * state.pdf_zoom
                                };
                                let width = pdf_render_width(logical_width, pixels_per_point);
                                let key = PdfCacheKey {
                                    path: path.clone(),
                                    sha256: hit.sha256.clone().unwrap_or_default(),
                                    page: state.pdf_page,
                                    width,
                                };
                                let cached = state.pdf_cache.iter().position(|item| {
                                    item.key.path == key.path
                                        && item.key.sha256 == key.sha256
                                        && item.key.page == key.page
                                        && item.key.width == key.width
                                });
                                if cached.is_none()
                                    && state.pdf_pending_key.as_ref().is_none_or(|pending| {
                                        pending.path != key.path
                                            || pending.page != key.page
                                            || pending.width != key.width
                                            || pending.sha256 != key.sha256
                                    })
                                {
                                    if state.pdf_renderer.is_none() {
                                        state.pdf_renderer = Some(PdfRenderService::start(
                                            PathBuf::from(&state.settings.pdfium_path),
                                        ));
                                    }
                                    state.pdf_request_id = state.pdf_request_id.wrapping_add(1);
                                    if let Some(renderer) = &state.pdf_renderer {
                                        match renderer.request_page(
                                            state.pdf_request_id,
                                            path,
                                            key.sha256.clone(),
                                            key.page,
                                            key.width,
                                        ) {
                                            Ok(()) => {
                                                state.pdf_active_request =
                                                    Some(state.pdf_request_id);
                                                state.pdf_pending_key = Some(key);
                                                state.pdf_error = None;
                                            }
                                            Err(error) => state.pdf_error = Some(error),
                                        }
                                    }
                                }
                                if let Some(index) = cached {
                                    let item = &state.pdf_cache[index];
                                    state.pdf_page_count = Some(item.page_count);
                                    ui.image(&item.texture);
                                } else if let Some(error) = &state.pdf_error {
                                    ui.colored_label(egui::Color32::LIGHT_RED, error);
                                } else {
                                    ui.spinner();
                                }
                            } else {
                                ui.weak(if state.english {
                                    "PDF source is unavailable in this library root."
                                } else {
                                    "PDF non presente nella biblioteca selezionata."
                                });
                            }
                        }
                    }
                    if !hit.path.to_ascii_lowercase().ends_with(".pdf")
                        || state.pdf_show_indexed_text
                    {
                        egui::ScrollArea::both().show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(document.excerpt)
                                    .size(f32::from(state.settings.reader_font_size)),
                            );
                        });
                    }
                }
                Ok(None) => {
                    ui.label("Riferimento persistente non risolto nel database.");
                }
                Err(error) => {
                    ui.colored_label(egui::Color32::LIGHT_RED, error);
                }
            }
        }
    }
    if ui
        .button(if state.english {
            "Copy persistent label"
        } else {
            "Copia label persistente"
        })
        .clicked()
    {
        ui.ctx().copy_text(hit.stable_label.clone());
    }
}

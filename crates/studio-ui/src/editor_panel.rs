use super::*;

pub(crate) fn editor_panel(ui: &mut egui::Ui, state: &mut StudioState) {
    let find_focus_requested = state.editor_focus == Some(EditorCommand::Find);
    if find_focus_requested {
        state.editor_focus = None;
    }
    state.editor_text_has_focus = false;
    ui.heading(if state.english {
        "Project editor"
    } else {
        "Editor progetto"
    });
    if let Some(error) = &state.editor_error {
        ui.colored_label(egui::Color32::LIGHT_RED, error);
    }
    if let Some(view) = state.large_log_view.clone() {
        ui.label(format!(
            "{} · {} bytes{}",
            view.path.display(),
            view.size_bytes,
            if view.truncated { " · tail view" } else { "" }
        ));
        if ui
            .button(if state.english {
                "Close log view"
            } else {
                "Chiudi log"
            })
            .clicked()
        {
            state.large_log_view = None;
        }
        egui::ScrollArea::both().show(ui, |ui| {
            ui.label(
                egui::RichText::new(&view.text)
                    .monospace()
                    .size(f32::from(state.settings.editor_font_size)),
            );
        });
        return;
    }
    if state.editor_documents.is_empty() {
        ui.label(if state.english {
            "Open a file from the workspace explorer."
        } else {
            "Apri un file dall'esploratore del workspace."
        });
        return;
    }
    ui.horizontal_wrapped(|ui| {
        for index in 0..state.editor_documents.len() {
            let document = &state.editor_documents[index];
            let mut title = editor_tab_caption(document);
            if document.is_dirty() {
                title.push('●');
            }
            if ui
                .selectable_label(state.active_editor == Some(index), title)
                .on_hover_text(document.path.display().to_string())
                .clicked()
            {
                state.active_editor = Some(index);
            }
            if ui.small_button("×").on_hover_text("Close tab").clicked() {
                if editor_tab_requires_confirmation(document) {
                    state.pending_close_editor = Some(index);
                } else {
                    close_editor_tab(state, index);
                }
            }
        }
    });
    let Some(index) = state
        .active_editor
        .filter(|index| *index < state.editor_documents.len())
    else {
        return;
    };
    let mut save_requested =
        ui.input(|input| input.modifiers.command && input.key_pressed(egui::Key::S));
    let document = &mut state.editor_documents[index];
    if document.has_external_change() {
        ui.colored_label(
            egui::Color32::YELLOW,
            if state.english {
                "File changed outside the editor. Saving is disabled until you reopen it."
            } else {
                "File modificato esternamente. Salvataggio rifiutato; riapri il file per acquisire le modifiche."
            },
        );
    }
    if document.is_read_only() {
        ui.colored_label(
            egui::Color32::YELLOW,
            if state.english {
                "Mixed line endings: viewing is safe. Choose a conversion before editing or saving."
            } else {
                "Terminatori misti: la consultazione è sicura. Scegli una conversione prima di modificare o salvare."
            },
        );
        ui.horizontal(|ui| {
            if ui.button("Convert to LF…").clicked() {
                document.convert_mixed_line_endings(LineEnding::Lf);
            }
            if ui.button("Convert to CRLF…").clicked() {
                document.convert_mixed_line_endings(LineEnding::CrLf);
            }
        });
    }
    ui.horizontal(|ui| {
        if ui
            .button(if state.english {
                "Save (Ctrl+S)"
            } else {
                "Salva (Ctrl+S)"
            })
            .clicked()
        {
            save_requested = true;
        }
        ui.label(format!(
            "{} · {} lines",
            document.language,
            document.line_count()
        ));
    });
    ui.horizontal(|ui| {
        ui.label("Find");
        let find = ui.add_sized(
            [150.0, 24.0],
            egui::TextEdit::singleline(&mut state.editor_find).id_salt("editor-find"),
        );
        if find_focus_requested {
            find.request_focus();
        }
        if ui.button("Next").clicked() {
            state.editor_selection_query = state.editor_find.clone();
            let from = state.goto_offset.unwrap_or(0);
            state.goto_offset = document
                .find(&state.editor_find, from.saturating_add(1))
                .or_else(|| document.find(&state.editor_find, 0));
        }
        ui.label("Replace");
        ui.add_sized(
            [150.0, 24.0],
            egui::TextEdit::singleline(&mut state.editor_replace),
        );
        if ui
            .add_enabled(!document.is_read_only(), egui::Button::new("Replace all"))
            .clicked()
        {
            document.replace_all(&state.editor_find, &state.editor_replace);
        }
        ui.label("Go to line");
        ui.add_sized(
            [60.0, 24.0],
            egui::TextEdit::singleline(&mut state.editor_goto_line),
        );
        if ui.button("Go").clicked()
            && let Ok(line) = state.editor_goto_line.parse::<usize>()
        {
            match document.offset_of_line(line) {
                Ok(offset) => state.goto_offset = Some(offset),
                Err(error) => state.editor_error = Some(error.to_string()),
            }
        }
    });
    let line_count = document.line_count();
    let editor_read_only = document.is_read_only();
    let editor_font_size = f32::from(state.settings.editor_font_size.clamp(10, 32));
    egui::ScrollArea::vertical()
        .id_salt("editor-lines")
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    for line in 1..=line_count {
                        let mut label = egui::RichText::new(line.to_string())
                            .size(editor_font_size)
                            .monospace()
                            .color(egui::Color32::GRAY);
                        if state
                            .editor_position
                            .is_some_and(|(current, _)| current == line)
                        {
                            label = label.background_color(if ui.visuals().dark_mode {
                                egui::Color32::from_gray(52)
                            } else {
                                egui::Color32::from_gray(225)
                            });
                        }
                        ui.label(label);
                    }
                });
                let mut layouter = syntax_layouter(
                    document.language.clone(),
                    editor_font_size,
                    state.editor_position.map(|(line, _)| line),
                );
                let editor_id = ui.make_persistent_id(("source-editor", &document.relative_path));
                let mut output = egui::TextEdit::multiline(&mut document.text)
                    .id(editor_id)
                    .font(egui::FontId::monospace(editor_font_size))
                    .code_editor()
                    .desired_width(f32::INFINITY)
                    .desired_rows(32)
                    .interactive(!editor_read_only)
                    .layouter(&mut layouter)
                    .show(ui);
                state.editor_text_has_focus = output.response.has_focus();
                if let Some(byte_offset) = state.goto_offset.take() {
                    let char_offset = document
                        .text
                        .get(..byte_offset)
                        .unwrap_or("")
                        .chars()
                        .count();
                    let cursor = egui::text::CCursor::new(char_offset);
                    output
                        .state
                        .cursor
                        .set_char_range(Some(egui::text::CCursorRange::one(cursor)));
                    output.state.store(ui.ctx(), editor_id);
                    output.response.request_focus();
                }
                if let Some(range) = output.cursor_range {
                    let cursor: usize = range.primary.index.into();
                    let before: String = document.text.chars().take(cursor).collect();
                    state.editor_position = Some((
                        before.matches('\n').count() + 1,
                        before
                            .rsplit('\n')
                            .next()
                            .unwrap_or_default()
                            .chars()
                            .count()
                            + 1,
                    ));
                    let range = range.as_sorted_char_range();
                    let start: usize = range.start.into();
                    let end: usize = range.end.into();
                    let selected: String = document
                        .text
                        .chars()
                        .skip(start)
                        .take(end.saturating_sub(start))
                        .collect();
                    if !selected.trim().is_empty() {
                        state.editor_selection_query = selected;
                    }
                }
            });
        });
    if save_requested {
        match document.save() {
            Ok(()) => state.editor_error = None,
            Err(error) => state.editor_error = Some(error.to_string()),
        }
    }
    if !state.editor_selection_query.is_empty() {
        ui.label(format!(
            "Selected-text documentation query: {}",
            state.editor_selection_query
        ));
        if ui
            .button(if state.english {
                "Search technical references"
            } else {
                "Cerca riferimenti tecnici"
            })
            .clicked()
        {
            state.query = state.editor_selection_query.clone();
            state.run_search();
            state.requested_pane = Some(Pane::Search);
        }
    }
    if let Some(close_index) = state.pending_close_editor {
        let mut choice: Option<Option<bool>> = None;
        egui::Window::new(if state.english {
            "Unsaved changes"
        } else {
            "Modifiche non salvate"
        })
        .collapsible(false)
        .resizable(false)
        .show(ui.ctx(), |ui| {
            ui.label(if state.english {
                "Save changes before closing this tab?"
            } else {
                "Salvare le modifiche prima di chiudere la scheda?"
            });
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() {
                    choice = Some(Some(true));
                }
                if ui.button("Discard").clicked() {
                    choice = Some(Some(false));
                }
                if ui.button("Cancel").clicked() {
                    choice = Some(None);
                }
            });
        });
        if let Some(choice) = choice {
            state.pending_close_editor = None;
            if choice == Some(true) {
                if let Some(document) = state.editor_documents.get_mut(close_index) {
                    match document.save() {
                        Ok(()) => close_editor_tab(state, close_index),
                        Err(error) => state.editor_error = Some(error.to_string()),
                    }
                }
            } else if choice == Some(false) {
                close_editor_tab(state, close_index);
            }
        }
    }
}

fn close_editor_tab(state: &mut StudioState, index: usize) {
    if index < state.editor_documents.len() {
        state.editor_documents.remove(index);
        state.active_editor = if state.editor_documents.is_empty() {
            None
        } else {
            Some(index.min(state.editor_documents.len() - 1))
        };
    }
}

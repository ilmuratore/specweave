use super::*;

pub(crate) fn terminal_panel(ui: &mut egui::Ui, state: &mut StudioState) {
    ui.horizontal(|ui| {
        ui.strong(if state.english {
            "TERMINAL"
        } else {
            "TERMINALE"
        });
        egui::ComboBox::from_id_salt("terminal-shell")
            .selected_text(
                state
                    .terminal_shells
                    .get(state.terminal_shell_index)
                    .map_or("No shell found", |shell| shell.name.as_str()),
            )
            .show_ui(ui, |ui| {
                for (index, shell) in state.terminal_shells.iter().enumerate() {
                    ui.selectable_value(&mut state.terminal_shell_index, index, &shell.name)
                        .on_hover_text(shell.executable.display().to_string());
                }
            });
        if ui
            .add_enabled(
                !state.terminal_shells.is_empty(),
                egui::Button::new(if state.english {
                    "New session"
                } else {
                    "Nuova sessione"
                }),
            )
            .clicked()
        {
            state.start_terminal();
        }
    });
    if cfg!(windows)
        && !state
            .terminal_shells
            .iter()
            .any(|shell| shell.name == "PowerShell 7 (pwsh)")
        && let Some(message) = pwsh_unavailable_message(&state.terminal_shells, state.english)
    {
        ui.weak(message);
    }
    if let Some(error) = &state.terminal_error {
        ui.colored_label(egui::Color32::LIGHT_RED, error);
    }
    let session_ids = state.terminal_manager.session_ids();
    if !session_ids.is_empty() {
        ui.horizontal(|ui| {
            for id in session_ids.iter().copied() {
                let status = state
                    .terminal_status
                    .get(&id)
                    .map_or("Starting…", String::as_str);
                let mut rename_to = None;
                let mut request_rename = false;
                if state.terminal_rename == Some(id) {
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut state.terminal_rename_buffer)
                            .desired_width(130.0)
                            .id_salt(("terminal-session-name", id)),
                    );
                    if response.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter))
                    {
                        rename_to = Some(normalize_terminal_session_name(
                            id,
                            &state.terminal_rename_buffer,
                        ));
                    }
                } else {
                    let name = state
                        .terminal_names
                        .get(&id)
                        .map(String::as_str)
                        .unwrap_or("Terminal");
                    if ui
                        .selectable_label(
                            state.terminal_selected == Some(id),
                            format!("{name} · {status}"),
                        )
                        .clicked()
                    {
                        state.terminal_selected = Some(id);
                        state.terminal_scrollback_offset = 0;
                        state.terminal_surface_focus = Some(id);
                    }
                    request_rename = ui
                        .small_button(if state.english { "Rename" } else { "Rinomina" })
                        .on_hover_text(if state.english {
                            "Rename terminal session"
                        } else {
                            "Rinomina sessione terminale"
                        })
                        .clicked();
                }
                if let Some(name) = rename_to {
                    state.terminal_names.insert(id, name);
                    state.terminal_rename = None;
                    state.terminal_rename_buffer.clear();
                } else if request_rename {
                    state.terminal_rename = Some(id);
                    state.terminal_rename_buffer = state
                        .terminal_names
                        .get(&id)
                        .cloned()
                        .unwrap_or_else(|| format!("Session {id}"));
                }
                if ui
                    .small_button("×")
                    .on_hover_text("Close session")
                    .clicked()
                {
                    state.terminal_manager.close_session(id);
                    state.terminal_status.remove(&id);
                    state.terminal_names.remove(&id);
                    state.terminal_session_shells.remove(&id);
                    state.terminal_last_sizes.remove(&id);
                    if state.terminal_rename == Some(id) {
                        state.terminal_rename = None;
                        state.terminal_rename_buffer.clear();
                    }
                    if state.terminal_selected == Some(id) {
                        state.terminal_selected =
                            state.terminal_manager.session_ids().last().copied();
                    }
                }
            }
        });
    }
    let Some(id) = state.terminal_selected else {
        ui.weak(if state.english {
            "Select a shell and start an interactive PTY session."
        } else {
            "Scegli una shell e avvia una sessione PTY interattiva."
        });
        return;
    };
    let Some(mut snapshot) = state.terminal_manager.snapshot(id) else {
        ui.weak("Terminal session is no longer available.");
        return;
    };
    ui.horizontal(|ui| {
        if ui.small_button("↑ Scrollback").clicked() {
            state.terminal_scrollback_offset = state
                .terminal_scrollback_offset
                .saturating_add(1)
                .min(snapshot.scrollback_rows);
            let _ = state
                .terminal_manager
                .set_scrollback(id, state.terminal_scrollback_offset);
        }
        if ui.small_button("Live").clicked() {
            state.terminal_scrollback_offset = 0;
            let _ = state.terminal_manager.set_scrollback(id, 0);
        }
        if ui
            .small_button(if state.english {
                "Copy output"
            } else {
                "Copia output"
            })
            .clicked()
        {
            ui.ctx().copy_text(snapshot.plain_text());
        }
        ui.label(format!(
            "{}×{} · scrollback {}/{}",
            snapshot.columns, snapshot.rows, snapshot.scrollback_offset, snapshot.scrollback_rows
        ));
        if ui
            .add(
                egui::Slider::new(&mut state.settings.terminal_font_size, 10..=30)
                    .text(if state.english { "Font" } else { "Carattere" }),
            )
            .changed()
        {
            state.save_settings();
        }
        if ui
            .small_button("Ctrl+C")
            .on_hover_text(if state.english {
                "Interrupt the foreground command"
            } else {
                "Interrompi il comando in primo piano"
            })
            .clicked()
            && let Err(error) = state.terminal_manager.send_interrupt(id)
        {
            state.terminal_error = Some(error);
        }
    });
    let offset = state
        .terminal_scrollback_offset
        .min(snapshot.scrollback_rows);
    if offset != snapshot.scrollback_offset {
        state.terminal_scrollback_offset = offset;
        let _ = state.terminal_manager.set_scrollback(id, offset);
        if let Some(updated) = state.terminal_manager.snapshot(id) {
            snapshot = updated;
        }
    }
    let font_size = f32::from(state.settings.terminal_font_size.clamp(10, 30));
    let available = ui.available_size();
    let scale = ui.ctx().pixels_per_point().max(1.0);
    let size = TerminalSize {
        columns: (available.x / (font_size * 0.62))
            .floor()
            .clamp(20.0, 500.0) as u16,
        rows: (available.y / (font_size * 1.35)).floor().clamp(5.0, 200.0) as u16,
        pixel_width: (font_size * 0.62 * scale).round() as u16,
        pixel_height: (font_size * 1.35 * scale).round() as u16,
    };
    if state.terminal_last_sizes.get(&id) != Some(&size) {
        match state.terminal_manager.resize(id, size) {
            Ok(()) => {
                state.terminal_last_sizes.insert(id, size);
            }
            Err(error) => state.terminal_error = Some(error),
        }
    }
    let output = egui::ScrollArea::both()
        .auto_shrink([false, false])
        .max_height(ui.available_height().max(40.0))
        .show(ui, |ui| {
            for (row_index, row) in snapshot.cells.iter().enumerate() {
                let mut job = egui::text::LayoutJob::default();
                for (column_index, cell) in row.iter().enumerate() {
                    let cursor = state.terminal_scrollback_offset == 0
                        && row_index == usize::from(snapshot.cursor_row)
                        && column_index == usize::from(snapshot.cursor_column);
                    let mut foreground =
                        terminal_egui_color(cell.foreground, ui.visuals().text_color());
                    let mut background =
                        terminal_egui_color(cell.background, egui::Color32::TRANSPARENT);
                    if cell.inverse ^ cursor {
                        std::mem::swap(&mut foreground, &mut background);
                    }
                    if cell.dim {
                        foreground = foreground.gamma_multiply(0.65);
                    }
                    let format = egui::TextFormat {
                        font_id: egui::FontId::monospace(font_size),
                        color: foreground,
                        background,
                        italics: cell.italic,
                        underline: if cell.underline {
                            egui::Stroke::new(1.0, foreground)
                        } else {
                            egui::Stroke::NONE
                        },
                        ..Default::default()
                    };
                    job.append(&cell.text, 0.0, format);
                }
                ui.label(job);
            }
        });
    let running = state
        .terminal_status
        .get(&id)
        .map(String::as_str)
        .is_some_and(|status| terminal_session_accepts_input(Some(status)));
    let surface = ui.interact(
        output.inner_rect,
        ui.make_persistent_id(("terminal-surface", id)),
        if running {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    if surface.clicked() || state.terminal_surface_focus == Some(id) {
        surface.request_focus();
        if surface.has_focus() {
            state.terminal_surface_focus = None;
        }
    }
    if running && surface.has_focus() {
        let events = ui.input(|input| input.events.clone());
        for action in terminal_input_actions(&events) {
            let result = match action {
                TerminalInputAction::Bytes(bytes) => state.terminal_manager.send_input(id, bytes),
                TerminalInputAction::Interrupt => state.terminal_manager.send_interrupt(id),
                TerminalInputAction::RejectedPaste => {
                    state.terminal_error = Some(
                        "Paste blocked: terminal accepts one line without control characters."
                            .into(),
                    );
                    continue;
                }
            };
            if let Err(error) = result {
                state.terminal_error = Some(error);
            }
        }
    }
}

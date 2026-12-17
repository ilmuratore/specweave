use super::*;

impl StudioTabViewer<'_> {
    pub(super) fn settings(&mut self, ui: &mut egui::Ui) {
        ui.heading(if self.state.english {
            "Portable settings"
        } else {
            "Impostazioni portable"
        });
        ui.label(if self.state.english {
            "Paths are local and editable; no system directory is imposed."
        } else {
            "I percorsi sono locali e modificabili; non e imposta una cartella di sistema."
        });
        ui.horizontal(|ui| {
            path_setting(
                ui,
                if self.state.english {
                    "Library"
                } else {
                    "Biblioteca"
                },
                &mut self.state.settings.library_root,
            );
            if ui
                .button(if self.state.english {
                    "Browse…"
                } else {
                    "Sfoglia…"
                })
                .clicked()
                && let Some(path) = rfd::FileDialog::new().pick_folder()
            {
                self.state.settings.library_root = path.to_string_lossy().into_owned();
            }
        });
        ui.horizontal(|ui| {
            path_setting(ui, "Database", &mut self.state.settings.database_path);
            if ui
                .button(if self.state.english {
                    "Browse…"
                } else {
                    "Sfoglia…"
                })
                .clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("SQLite", &["sqlite3", "db"])
                    .pick_file()
            {
                self.state.settings.database_path = path.to_string_lossy().into_owned();
            }
        });
        ui.horizontal(|ui| {
            path_setting(ui, "Workspace", &mut self.state.settings.workspace_path);
            if ui
                .button(if self.state.english {
                    "Browse…"
                } else {
                    "Sfoglia…"
                })
                .clicked()
                && let Some(path) = rfd::FileDialog::new().pick_folder()
            {
                self.state.settings.workspace_path = path.to_string_lossy().into_owned();
                self.state.choose_workspace_root();
                self.state.refresh_tree();
                self.state.inspect_workspace();
            }
        });
        ui.horizontal(|ui| {
            path_setting(ui, "PDFium DLL", &mut self.state.settings.pdfium_path);
            if ui
                .button(if self.state.english {
                    "Browse…"
                } else {
                    "Sfoglia…"
                })
                .clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("PDFium runtime", &["dll"])
                    .pick_file()
            {
                self.state.settings.pdfium_path = path.to_string_lossy().into_owned();
                self.state.pdf_renderer = None;
            }
        });
        if ui
            .button(if self.state.english {
                "Choose backup destination"
            } else {
                "Scegli destinazione backup"
            })
            .clicked()
            && let Some(path) = rfd::FileDialog::new()
                .set_file_name("specweave-backup.sqlite3")
                .save_file()
            && let Some(application) = &self.state.application
        {
            self.state.settings_message = Some(match application.backup(&path) {
                Ok(()) => format!("Backup verified: {}", path.display()),
                Err(error) => error.to_string(),
            });
        }
        ui.horizontal(|ui| {
            if ui
                .button(if self.state.english {
                    "Connect database"
                } else {
                    "Connetti database"
                })
                .clicked()
            {
                self.state.connect_database();
            }
            if ui
                .button(if self.state.english {
                    "Initialize clean database"
                } else {
                    "Inizializza database pulito"
                })
                .clicked()
                && !Path::new(&self.state.settings.database_path).exists()
            {
                match StudioApplication::initialize(&self.state.settings.database_path) {
                    Ok(application) => {
                        self.state.application = Some(application);
                        self.state.database_summary = self
                            .state
                            .application
                            .as_ref()
                            .and_then(|app| app.statistics().ok());
                        self.state.database_error = None;
                        self.state.results.clear();
                        self.state.selected = None;
                    }
                    Err(error) => self.state.database_error = Some(error.to_string()),
                }
            }
        });
        path_setting(
            ui,
            if self.state.english {
                "Excluded directory names (comma separated)"
            } else {
                "Directory escluse (separate da virgola)"
            },
            &mut self.state.settings.excluded_directories,
        );
        path_setting(
            ui,
            if self.state.english {
                "Excluded binary extensions"
            } else {
                "Estensioni binarie escluse"
            },
            &mut self.state.settings.excluded_extensions,
        );
        ui.add(
            egui::Slider::new(&mut self.state.settings.source_download_limit_mib, 1..=2048).text(
                if self.state.english {
                    "Maximum official-source download (MiB)"
                } else {
                    "Download massimo fonte ufficiale (MiB)"
                },
            ),
        );
        ui.add(
            egui::Slider::new(
                &mut self.state.settings.source_check_interval_hours,
                0..=720,
            )
            .text(if self.state.english {
                "Periodic source checks in hours (0 disables)"
            } else {
                "Controlli periodici fonti in ore (0 disabilita)"
            }),
        );
        ui.weak(if self.state.english {
            "Scheduled downloads run only for sources explicitly authorized above. No automatic discovery is performed."
        } else {
            "I download pianificati sono eseguiti solo per fonti autorizzate esplicitamente. Non viene eseguita discovery automatica."
        });
        ui.horizontal(|ui| {
            ui.label(if self.state.english {
                "Maximum parser input (bytes)"
            } else {
                "Limite input parser (byte)"
            });
            ui.add(
                egui::DragValue::new(&mut self.state.settings.max_text_bytes)
                    .range(1..=1_073_741_824),
            );
        });
        ui.horizontal(|ui| {
            ui.label(if self.state.english {
                "Terminal scrollback rows"
            } else {
                "Righe scrollback terminale"
            });
            if ui
                .add(egui::Slider::new(
                    &mut self.state.settings.terminal_scrollback_rows,
                    100..=50_000,
                ))
                .changed()
            {
                self.state
                    .terminal_manager
                    .set_max_scrollback_rows(self.state.settings.terminal_scrollback_rows as usize);
            }
        });
        if ui
            .button(if self.state.english {
                "Save settings"
            } else {
                "Salva impostazioni"
            })
            .clicked()
        {
            self.state.save_settings();
        }
        if let Some(message) = &self.state.settings_message {
            ui.label(message);
        }
        ui.separator();
        ui.heading(if self.state.english {
            "Appearance and accessibility"
        } else {
            "Aspetto e accessibilità"
        });
        ui.horizontal(|ui| {
            ui.label(if self.state.english {
                "Interface scale"
            } else {
                "Scala interfaccia"
            });
            egui::ComboBox::from_id_salt("ui-scale")
                .selected_text(format!("{}%", self.state.settings.ui_scale_percent))
                .show_ui(ui, |ui| {
                    for scale in [100, 125, 150, 175, 200] {
                        ui.selectable_value(
                            &mut self.state.settings.ui_scale_percent,
                            scale,
                            format!("{scale}%"),
                        );
                    }
                });
        });
        ui.add(
            egui::Slider::new(&mut self.state.settings.font_size, 12..=32).text(
                if self.state.english {
                    "Interface font"
                } else {
                    "Carattere interfaccia"
                },
            ),
        );
        ui.add(
            egui::Slider::new(&mut self.state.settings.editor_font_size, 10..=32).text(
                if self.state.english {
                    "Editor font"
                } else {
                    "Carattere editor"
                },
            ),
        );
        ui.add(
            egui::Slider::new(&mut self.state.settings.reader_font_size, 10..=36).text(
                if self.state.english {
                    "Reader font"
                } else {
                    "Carattere lettore"
                },
            ),
        );
        ui.checkbox(
            &mut self.state.settings.high_contrast,
            if self.state.english {
                "High contrast text"
            } else {
                "Testo ad alto contrasto"
            },
        );
        ui.checkbox(
            &mut self.state.settings.large_controls,
            if self.state.english {
                "Large controls (minimum 44 px target height)"
            } else {
                "Controlli grandi (altezza minima 44 px)"
            },
        );
        if ui
            .button(if self.state.english {
                "Reset appearance"
            } else {
                "Ripristina aspetto"
            })
            .clicked()
        {
            self.state.settings.ui_scale_percent = default_ui_scale();
            self.state.settings.font_size = default_font_size();
            self.state.settings.editor_font_size = default_editor_font_size();
            self.state.settings.reader_font_size = default_reader_font_size();
            self.state.settings.high_contrast = false;
            self.state.settings.large_controls = false;
        }
        ui.separator();
        ui.label(if self.state.english {
            "Parser states"
        } else {
            "Stati parser"
        });
        ui.label(if self.state.english {
            "PDF: text extraction and PDFium rendering when a compatible runtime is configured; OCR, protected files and selectable PDF text are unsupported. ZIP: bounded member text parsing; nested archives are partial. XLSX: values and formulas, without formula recalculation."
        } else {
            "PDF: estrazione testo e rendering PDFium se è configurato un runtime compatibile; OCR, file protetti e selezione del testo PDF non sono supportati. ZIP: parsing limitato dei file interni; archivi annidati parziali. XLSX: valori e formule senza ricalcolo."
        });
    }
}

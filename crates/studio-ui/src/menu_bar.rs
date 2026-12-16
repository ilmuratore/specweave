#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    OpenWorkspace,
    OpenFile,
    Save,
    CloseFile,
    Find,
    Replace,
    GoToLine,
    ResetLayout,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    RefreshExplorer,
    IndexWorkspace,
    TerminalNew,
    TerminalToggle,
    About,
    Pane(&'static str),
}

pub fn show(ui: &mut eframe::egui::Ui, english: bool) -> Vec<MenuAction> {
    let mut actions = Vec::new();
    ui.horizontal(|ui| {
        ui.menu_button("File", |ui| {
            if ui
                .button(if english {
                    "Open workspace…"
                } else {
                    "Apri workspace…"
                })
                .clicked()
            {
                actions.push(MenuAction::OpenWorkspace);
                ui.close();
            }
            if ui
                .button(if english {
                    "Open file…"
                } else {
                    "Apri file…"
                })
                .clicked()
            {
                actions.push(MenuAction::OpenFile);
                ui.close();
            }
            if ui
                .button(if english {
                    "Save active file  Ctrl+S"
                } else {
                    "Salva file attivo  Ctrl+S"
                })
                .clicked()
            {
                actions.push(MenuAction::Save);
                ui.close();
            }
            if ui
                .button(if english {
                    "Close active file tab"
                } else {
                    "Chiudi scheda file attiva"
                })
                .clicked()
            {
                actions.push(MenuAction::CloseFile);
                ui.close();
            }
        });
        ui.menu_button(if english { "Edit" } else { "Modifica" }, |ui| {
            if ui.button(if english { "Find" } else { "Trova" }).clicked() {
                actions.push(MenuAction::Find);
                ui.close();
            }
            if ui
                .button(if english { "Replace" } else { "Sostituisci" })
                .clicked()
            {
                actions.push(MenuAction::Replace);
                ui.close();
            }
            if ui
                .button(if english {
                    "Go to line"
                } else {
                    "Vai alla riga"
                })
                .clicked()
            {
                actions.push(MenuAction::GoToLine);
                ui.close();
            }
        });
        ui.menu_button(if english { "View" } else { "Visualizza" }, |ui| {
            if ui
                .button(if english {
                    "Zoom in  Ctrl++"
                } else {
                    "Ingrandisci  Ctrl++"
                })
                .clicked()
            {
                actions.push(MenuAction::ZoomIn);
                ui.close();
            }
            if ui
                .button(if english {
                    "Zoom out  Ctrl+-"
                } else {
                    "Riduci  Ctrl+-"
                })
                .clicked()
            {
                actions.push(MenuAction::ZoomOut);
                ui.close();
            }
            if ui
                .button(if english {
                    "Reset zoom  Ctrl+0"
                } else {
                    "Ripristina zoom  Ctrl+0"
                })
                .clicked()
            {
                actions.push(MenuAction::ZoomReset);
                ui.close();
            }
            ui.separator();
            if ui
                .button(if english {
                    "Reset default layout"
                } else {
                    "Ripristina layout predefinito"
                })
                .clicked()
            {
                actions.push(MenuAction::ResetLayout);
                ui.close();
            }
            if ui
                .button(if english {
                    "Refresh project explorer"
                } else {
                    "Aggiorna esploratore"
                })
                .clicked()
            {
                actions.push(MenuAction::RefreshExplorer);
                ui.close();
            }
        });
        ui.menu_button(if english { "Project" } else { "Progetto" }, |ui| {
            if ui
                .button(if english {
                    "Open / select workspace"
                } else {
                    "Apri / seleziona workspace"
                })
                .clicked()
            {
                actions.push(MenuAction::OpenWorkspace);
                ui.close();
            }
            if ui
                .button(if english {
                    "Index workspace sources"
                } else {
                    "Indicizza sorgenti workspace"
                })
                .clicked()
            {
                actions.push(MenuAction::IndexWorkspace);
                ui.close();
            }
        });
        ui.menu_button(if english { "Terminal" } else { "Terminale" }, |ui| {
            if ui
                .button(if english {
                    "New terminal"
                } else {
                    "Nuovo terminale"
                })
                .clicked()
            {
                actions.push(MenuAction::TerminalNew);
                ui.close();
            }
            if ui
                .button(if english {
                    "Show / hide panel"
                } else {
                    "Mostra / nascondi pannello"
                })
                .clicked()
            {
                actions.push(MenuAction::TerminalToggle);
                ui.close();
            }
        });
        ui.menu_button(if english { "Windows" } else { "Finestre" }, |ui| {
            for (id, title) in [
                (
                    "Dashboard",
                    if english { "Dashboard" } else { "Panoramica" },
                ),
                ("Library", if english { "Library" } else { "Biblioteca" }),
                ("Search", if english { "Search" } else { "Ricerca" }),
                ("Reader", if english { "Reader" } else { "Lettore" }),
                ("Archives", if english { "Archives" } else { "Archivi" }),
                ("Workspace", if english { "Workspace" } else { "Progetto" }),
                ("Editor", if english { "Editor" } else { "Codice" }),
                ("Tasks", if english { "Tasks" } else { "Attività" }),
                (
                    "Settings",
                    if english { "Settings" } else { "Impostazioni" },
                ),
                ("Sources", if english { "Sources" } else { "Fonti" }),
                (
                    "VersionControl",
                    if english {
                        "Version control"
                    } else {
                        "Controllo versione"
                    },
                ),
            ] {
                if ui.button(title).clicked() {
                    actions.push(MenuAction::Pane(id));
                    ui.close();
                }
            }
        });
        ui.menu_button(if english { "Help" } else { "Aiuto" }, |ui| {
            if ui
                .button(if english {
                    "About SpecWeave Studio"
                } else {
                    "Informazioni su SpecWeave Studio"
                })
                .clicked()
            {
                actions.push(MenuAction::About);
                ui.close();
            }
        });
    });
    actions
}

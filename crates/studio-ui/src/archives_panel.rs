use super::*;

pub(crate) fn archives_panel(ui: &mut egui::Ui, state: &mut StudioState) {
    ui.heading(if state.english {
        "Archive and repository explorer"
    } else {
        "Archivi e repository"
    });
    ui.label(if state.english {
        "ZIP entries are inspected in memory with path and expansion limits. Nested archives and binary members remain unextracted."
    } else {
        "Le voci ZIP sono ispezionate in memoria con limiti di percorso ed espansione. Archivi annidati e file binari non vengono estratti."
    });
    if state.application.is_some() {
        if let Some(error) = &state.library_archives_error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        } else {
            for archive in &state.library_archives {
                ui.label(format!(
                    "{}: {} files, {} bytes",
                    archive.format, archive.documents, archive.bytes
                ));
            }
        }
    }
    ui.weak("Git repositories are inspected separately from archive snapshots; ZIP metadata is not treated as Git history.");
}

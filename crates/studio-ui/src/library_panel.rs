use super::*;

pub(crate) fn library_panel(ui: &mut egui::Ui, state: &mut StudioState) {
    ui.heading(if state.english {
        "Documents"
    } else {
        "Documenti"
    });
    ui.horizontal(|ui| {
        ui.label(format!("Root: {}", state.settings.library_root));
        if ui
            .button(if state.english { "Refresh" } else { "Aggiorna" })
            .clicked()
        {
            state.refresh_library();
        }
    });
    if state.application.is_none() {
        ui.label("Database non connesso");
        return;
    }
    if let Some(error) = &state.library_documents_error {
        ui.colored_label(egui::Color32::LIGHT_RED, error);
        return;
    }
    if state.active_library_snapshot_operation.is_some() && state.library_documents.is_empty() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(if state.english {
                "Loading documents…"
            } else {
                "Caricamento documenti…"
            });
        });
        return;
    }
    let mut open_document_id = None;
    egui::ScrollArea::both().show(ui, |ui| {
        egui::Grid::new("library-table")
            .striped(true)
            .show(ui, |ui| {
                for header in [
                    "Titolo",
                    "Ente",
                    "Revisione",
                    "Percorso",
                    "SHA256",
                    "Byte",
                    "Stato",
                ] {
                    ui.strong(header);
                }
                ui.end_row();
                for document in &state.library_documents {
                    let title = format!("{}  ·  {}", document.title, document.path);
                    let response = ui.selectable_label(false, title);
                    if response.clicked() {
                        open_document_id = Some(document.id.clone());
                    }
                    ui.end_row();
                    for value in [
                        document.producer.as_str(),
                        document.revision.as_deref().unwrap_or("UNKNOWN"),
                        document.path.as_str(),
                        document.sha256.as_deref().unwrap_or("UNKNOWN"),
                    ] {
                        ui.label(value);
                    }
                    ui.label(
                        document
                            .size_bytes
                            .map_or_else(|| "0".into(), |value| value.to_string()),
                    );
                    ui.label(document.status.as_deref().unwrap_or("UNKNOWN"));
                    ui.end_row();
                }
            });
    });
    if let Some(document_id) = open_document_id {
        state.request_first_document_reference(&document_id);
    }
}

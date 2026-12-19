use super::*;

pub(crate) fn search_panel(ui: &mut egui::Ui, state: &mut StudioState) {
    ui.heading(if state.english {
        "Knowledge search"
    } else {
        "Ricerca nella knowledge base"
    });
    ui.horizontal(|ui| {
        ui.add_sized([420.0, 26.0], egui::TextEdit::singleline(&mut state.query));
        if ui
            .button(if state.english { "Search" } else { "Cerca" })
            .clicked()
        {
            state.run_search();
        }
        if state.active_search_operation.is_some()
            && ui
                .button(if state.english { "Cancel" } else { "Annulla" })
                .clicked()
        {
            state.cancel_search();
        }
    });
    if let Some(status) = state.search_status {
        ui.weak(search_status_label(status, state.english));
    }
    if let Some(error) = &state.search_error {
        ui.colored_label(egui::Color32::LIGHT_RED, error);
    }
    egui::ScrollArea::vertical().show(ui, |ui| {
        for hit in state.results.clone() {
            let label = format!(
                "[{}] {}  |  {}  |  {}",
                hit.source_type, hit.title, hit.locator, hit.stable_label
            );
            let response = ui.selectable_label(
                state
                    .selected
                    .as_ref()
                    .is_some_and(|item| item.stable_label == hit.stable_label),
                label,
            );
            if response.clicked() {
                state.open_search_hit(&hit);
                state.selected = Some(hit);
            }
        }
    });
    if let Some(selected) = &state.selected {
        ui.label(format!(
            "{}  [{}]",
            selected.snippet,
            selected.sha256.as_deref().unwrap_or("UNKNOWN")
        ));
    }
}

use super::*;

pub(crate) fn dashboard_panel(ui: &mut egui::Ui, state: &mut StudioState) {
    ui.heading(if state.english {
        "Library status"
    } else {
        "Stato della biblioteca"
    });
    if let Some(summary) = &state.database_summary {
        ui.horizontal_wrapped(|ui| {
            metric(
                ui,
                if state.english {
                    "Documents"
                } else {
                    "Documenti"
                },
                summary.records.to_string(),
            );
            metric(
                ui,
                if state.english {
                    "Technical sources"
                } else {
                    "Fonti tecniche"
                },
                summary.technical_sources.to_string(),
            );
            metric(
                ui,
                if state.english { "Pages" } else { "Pagine" },
                summary.pages.to_string(),
            );
            metric(ui, "Chunks", summary.chunks.to_string());
        });
        ui.label(format!("SQLite {} - read-only", summary.sqlite_version));
        for source in &summary.source_types {
            ui.label(format!(
                "{}: {} - {} bytes",
                source.source_type, source.count, source.bytes
            ));
        }
    } else {
        ui.label(if state.english {
            "Connect a Studio database to load live metrics."
        } else {
            "Collega un database Studio per caricare metriche reali."
        });
    }
    if let Some(error) = &state.database_error {
        ui.colored_label(egui::Color32::LIGHT_RED, error);
    }
}

fn metric(ui: &mut egui::Ui, label: &str, value: String) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.label(egui::RichText::new(value).size(24.0).strong());
        ui.label(label);
    });
}

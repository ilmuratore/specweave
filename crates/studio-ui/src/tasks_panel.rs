use super::*;

pub(crate) fn tasks_panel(ui: &mut egui::Ui, state: &mut StudioState) {
    ui.heading(if state.english {
        "Background operations"
    } else {
        "Operazioni in background"
    });
    ui.label(format!("Library root: {}", state.settings.library_root));
    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                state.scan_receiver.is_none(),
                egui::Button::new(if state.english {
                    "Index library"
                } else {
                    "Indicizza biblioteca"
                }),
            )
            .clicked()
        {
            state.start_scan();
        }
        if ui
            .add_enabled(
                state.scan_receiver.is_some(),
                egui::Button::new(if state.english { "Cancel" } else { "Annulla" }),
            )
            .clicked()
            && let Some(token) = &state.scan_cancel
        {
            token.cancel();
        }
    });
    if let Some(progress) = &state.scan_progress {
        ui.label(format!("{:?}", progress.phase));
        ui.add(
            egui::ProgressBar::new(progress.completed as f32 / progress.total.max(1) as f32)
                .show_percentage(),
        );
        ui.label(format!(
            "{} / {} - {}",
            progress.completed, progress.total, progress.relative_path
        ));
    }
    if let Some(report) = &state.scan_report {
        ui.label(format!(
            "Scan: {} files, {} bytes hashed, {} unsupported; indexed {}, relocated {}, failures {}",
            report.scan.summary.total_files,
            report.scan.summary.bytes_hashed,
            report.scan.summary.unsupported,
            report.indexed,
            report.relocated,
            report.failures.len()
        ));
        for failure in report.failures.iter().take(20) {
            ui.colored_label(
                egui::Color32::LIGHT_RED,
                format!("{}: {}", failure.relative_path, failure.error),
            );
        }
    }
    if let Some(error) = &state.scan_error {
        ui.colored_label(egui::Color32::LIGHT_RED, error);
    }
}

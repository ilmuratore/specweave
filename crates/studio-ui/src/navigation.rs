use eframe::egui;
use serde::{Deserialize, Serialize};

/// Stable dock-tab identifiers. Variant names are part of the persisted layout format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(super) enum Pane {
    Dashboard,
    Library,
    Search,
    Reader,
    Archives,
    Workspace,
    Editor,
    Tasks,
    Settings,
    Sources,
    VersionControl,
    Ai,
    Terminal,
}

impl Pane {
    pub(super) const ALL: [Self; 13] = [
        Self::Dashboard,
        Self::Library,
        Self::Search,
        Self::Reader,
        Self::Archives,
        Self::Workspace,
        Self::Editor,
        Self::Tasks,
        Self::Settings,
        Self::Sources,
        Self::VersionControl,
        Self::Ai,
        Self::Terminal,
    ];
    pub(super) const DEFAULT_LAYOUT: [Self; 1] = [Self::Editor];

    pub(super) fn title(self, english: bool) -> &'static str {
        match (self, english) {
            (Self::Dashboard, false) => "Panoramica",
            (Self::Library, false) => "Biblioteca",
            (Self::Search, false) => "Ricerca",
            (Self::Reader, false) => "Lettore",
            (Self::Archives, false) => "Archivi",
            (Self::Workspace, false) => "Workspace",
            (Self::Editor, false) => "Editor",
            (Self::Tasks, false) => "Attività",
            (Self::Settings, false) => "Impostazioni",
            (Self::Sources, false) => "Fonti ufficiali",
            (Self::VersionControl, false) => "Controllo versione",
            (Self::Ai, false) => "Assistente AI",
            (Self::Terminal, false) => "Terminale",
            (Self::Dashboard, true) => "Dashboard",
            (Self::Library, true) => "Library",
            (Self::Search, true) => "Search",
            (Self::Reader, true) => "Reader",
            (Self::Archives, true) => "Archives",
            (Self::Workspace, true) => "Workspace",
            (Self::Editor, true) => "Editor",
            (Self::Tasks, true) => "Activity",
            (Self::Settings, true) => "Settings",
            (Self::Sources, true) => "Official sources",
            (Self::VersionControl, true) => "Version control",
            (Self::Ai, true) => "AI assistant",
            (Self::Terminal, true) => "Terminal",
        }
    }

    pub(super) fn from_id(id: &str) -> Option<Self> {
        Some(match id {
            "Dashboard" => Self::Dashboard,
            "Library" => Self::Library,
            "Search" => Self::Search,
            "Reader" => Self::Reader,
            "Archives" => Self::Archives,
            "Workspace" => Self::Workspace,
            "Editor" => Self::Editor,
            "Tasks" => Self::Tasks,
            "Settings" => Self::Settings,
            "Sources" => Self::Sources,
            "VersionControl" => Self::VersionControl,
            "Ai" => Self::Ai,
            "Terminal" => Self::Terminal,
            _ => return None,
        })
    }
}

/// Text navigation groups panes by the user's primary task and keeps labels available to assistive technology.
pub(super) fn show(
    ui: &mut egui::Ui,
    english: bool,
    is_open: impl Fn(Pane) -> bool,
) -> Option<Pane> {
    let groups: &[(&str, &[Pane])] = if english {
        &[
            (
                "WORKSPACE",
                &[
                    Pane::Editor,
                    Pane::Workspace,
                    Pane::Terminal,
                    Pane::VersionControl,
                ],
            ),
            (
                "DOCUMENTS",
                &[
                    Pane::Library,
                    Pane::Search,
                    Pane::Reader,
                    Pane::Archives,
                    Pane::Sources,
                ],
            ),
            (
                "TOOLS",
                &[Pane::Ai, Pane::Tasks, Pane::Dashboard, Pane::Settings],
            ),
        ]
    } else {
        &[
            (
                "WORKSPACE",
                &[
                    Pane::Editor,
                    Pane::Workspace,
                    Pane::Terminal,
                    Pane::VersionControl,
                ],
            ),
            (
                "DOCUMENTI",
                &[
                    Pane::Library,
                    Pane::Search,
                    Pane::Reader,
                    Pane::Archives,
                    Pane::Sources,
                ],
            ),
            (
                "STRUMENTI",
                &[Pane::Ai, Pane::Tasks, Pane::Dashboard, Pane::Settings],
            ),
        ]
    };
    let mut requested = None;
    for (heading, panes) in groups {
        ui.add_space(8.0);
        ui.weak(*heading);
        for pane in *panes {
            let label = if is_open(*pane) {
                format!("●  {}", pane.title(english))
            } else {
                pane.title(english).to_owned()
            };
            if ui
                .add_sized([ui.available_width(), 42.0], egui::Button::new(label))
                .clicked()
            {
                requested = Some(*pane);
            }
        }
    }
    requested
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_pane_ids_and_titles_remain_stable_with_terminal_added() {
        for pane in Pane::ALL {
            assert_eq!(Pane::from_id(&format!("{pane:?}")), Some(pane));
            assert!(!pane.title(false).is_empty());
            assert!(!pane.title(true).is_empty());
        }
        assert_eq!(Pane::ALL.len(), 13);
    }

    #[test]
    fn old_dock_layout_without_terminal_remains_deserializable() {
        let legacy = serde_json::json!(["Editor", "Workspace", "VersionControl"]);
        let panes: Vec<Pane> = serde_json::from_value(legacy).expect("legacy layout decodes");
        assert_eq!(panes, [Pane::Editor, Pane::Workspace, Pane::VersionControl]);
    }
}

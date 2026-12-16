use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};
use studio_editor::{EditorError, EntryKind, WorkspaceEntry};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeAction {
    OpenFile(PathBuf),
}

#[derive(Debug, Default)]
pub struct WorkspaceTree {
    root: Option<PathBuf>,
    directories: BTreeMap<PathBuf, Vec<WorkspaceEntry>>,
    expanded: BTreeSet<PathBuf>,
    selected: Option<PathBuf>,
}

impl WorkspaceTree {
    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }
    pub fn selected(&self) -> Option<&Path> {
        self.selected.as_deref()
    }

    pub fn toggle_directory(
        &mut self,
        relative: &Path,
        load: &mut impl FnMut(&Path) -> Result<Vec<WorkspaceEntry>, EditorError>,
    ) -> Result<(), EditorError> {
        if self.expanded.remove(relative) {
            return Ok(());
        }
        let root = self.root.as_ref().ok_or(EditorError::OutsideWorkspace)?;
        self.expanded.insert(relative.to_path_buf());
        if !self.directories.contains_key(relative) {
            match load(&root.join(relative)) {
                Ok(entries) => {
                    self.directories.insert(relative.to_path_buf(), entries);
                }
                Err(error) => {
                    self.expanded.remove(relative);
                    return Err(error);
                }
            }
        }
        Ok(())
    }
    pub fn expanded_paths(&self) -> Vec<String> {
        self.expanded
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect()
    }
    pub fn restore(&mut self, expanded: &[String], selected: Option<&str>) {
        self.expanded = expanded.iter().map(PathBuf::from).collect();
        self.selected = selected.map(PathBuf::from);
    }

    pub fn set_root(&mut self, root: &Path) {
        if self.root.as_deref() != Some(root) {
            self.root = Some(root.to_path_buf());
            self.directories.clear();
            self.expanded.clear();
            self.selected = None;
        }
    }

    pub fn refresh(
        &mut self,
        mut load: impl FnMut(&Path) -> Result<Vec<WorkspaceEntry>, EditorError>,
    ) -> Result<(), EditorError> {
        let Some(root) = self.root.clone() else {
            return Ok(());
        };
        let mut paths = vec![PathBuf::new()];
        paths.extend(self.expanded.iter().cloned());
        for path in paths {
            self.directories
                .insert(path.clone(), load(&root.join(path))?);
        }
        Ok(())
    }

    pub fn show(
        &mut self,
        ui: &mut eframe::egui::Ui,
        mut load: impl FnMut(&Path) -> Result<Vec<WorkspaceEntry>, EditorError>,
    ) -> (Option<TreeAction>, Option<String>) {
        let Some(root) = self.root.clone() else {
            ui.weak("Select a workspace to browse files.");
            return (None, None);
        };
        if !self.directories.contains_key(Path::new("")) {
            match load(&root) {
                Ok(entries) => {
                    self.directories.insert(PathBuf::new(), entries);
                }
                Err(error) => return (None, Some(error.to_string())),
            }
        }
        let nodes = self.visible_nodes();
        let mut action = None;
        let mut error = None;
        eframe::egui::ScrollArea::vertical()
            .id_salt("project-tree")
            .show(ui, |ui| {
                for (depth, entry, expanded) in nodes {
                    ui.horizontal(|ui| {
                        ui.add_space(depth as f32 * 14.0);
                        match entry.kind {
                            EntryKind::Directory => {
                                if ui
                                    .small_button(if expanded {
                                        "\u{25BE} \u{1F4C1}"
                                    } else {
                                        "\u{25B8} \u{1F4C1}"
                                    })
                                    .clicked()
                                    && let Err(err) =
                                        self.toggle_directory(&entry.relative_path, &mut load)
                                {
                                    error = Some(err.to_string());
                                }
                                ui.label(&entry.name);
                            }
                            EntryKind::File => {
                                let selected =
                                    self.selected.as_deref() == Some(entry.relative_path.as_path());
                                let ext = entry
                                    .relative_path
                                    .extension()
                                    .and_then(|value| value.to_str())
                                    .unwrap_or("")
                                    .to_ascii_lowercase();
                                let icon = match ext.as_str() {
                                    "rs" => "\u{1F980}",
                                    "toml" => "\u{2699}",
                                    "md" | "markdown" => "\u{25A4}",
                                    "json" | "yaml" | "yml" => "{ }",
                                    "png" | "jpg" | "svg" => "\u{25A7}",
                                    _ => "\u{25A3}",
                                };
                                let response =
                                    ui.selectable_label(selected, format!("{icon} {}", entry.name));
                                if response.clicked() {
                                    self.selected = Some(entry.relative_path.clone());
                                }
                                if response.double_clicked() {
                                    self.selected = Some(entry.relative_path.clone());
                                    action = Some(TreeAction::OpenFile(entry.relative_path));
                                }
                            }
                        }
                    });
                }
            });
        (action, error)
    }

    fn visible_nodes(&self) -> Vec<(usize, WorkspaceEntry, bool)> {
        let mut result = Vec::new();
        let Some(root_entries) = self.directories.get(Path::new("")) else {
            return result;
        };
        let mut pending = root_entries
            .iter()
            .rev()
            .map(|entry| (0usize, entry.clone()))
            .collect::<Vec<_>>();
        while let Some((depth, entry)) = pending.pop() {
            let expanded = self.expanded.contains(&entry.relative_path);
            result.push((depth, entry.clone(), expanded));
            if entry.kind == EntryKind::Directory
                && expanded
                && let Some(children) = self.directories.get(&entry.relative_path)
            {
                pending.extend(
                    children
                        .iter()
                        .rev()
                        .cloned()
                        .map(|child| (depth + 1, child)),
                );
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::RefCell,
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    #[test]
    fn project_tree_loads_lazily_and_preserves_hierarchical_order() {
        let root = std::env::temp_dir().join(format!(
            "specweave-tree-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
        fs::write(root.join("README.md"), "# fixture\n").unwrap();
        let mut tree = WorkspaceTree::default();
        tree.set_root(&root);
        let loaded = RefCell::new(Vec::new());
        tree.refresh(|directory| {
            loaded.borrow_mut().push(directory.to_path_buf());
            let relative = directory.strip_prefix(&root).unwrap();
            let entries = fs::read_dir(directory)
                .unwrap()
                .map(|entry| {
                    let entry = entry.unwrap();
                    let kind = if entry.file_type().unwrap().is_dir() {
                        EntryKind::Directory
                    } else {
                        EntryKind::File
                    };
                    WorkspaceEntry {
                        name: entry.file_name().to_string_lossy().into_owned(),
                        relative_path: relative.join(entry.file_name()),
                        kind,
                        size_bytes: None,
                    }
                })
                .collect();
            Ok(entries)
        })
        .unwrap();
        assert_eq!(loaded.borrow().len(), 1);
        assert_eq!(tree.visible_nodes().len(), 2);
        tree.toggle_directory(Path::new("src"), &mut |directory| {
            loaded.borrow_mut().push(directory.to_path_buf());
            let entry = fs::read_dir(directory).unwrap().next().unwrap().unwrap();
            Ok(vec![WorkspaceEntry {
                name: entry.file_name().to_string_lossy().into_owned(),
                relative_path: PathBuf::from("src/main.rs"),
                kind: EntryKind::File,
                size_bytes: None,
            }])
        })
        .unwrap();
        let nodes = tree.visible_nodes();
        let source_folder = nodes
            .iter()
            .position(|(_, entry, _)| entry.relative_path == Path::new("src"))
            .unwrap();
        let source_file = nodes
            .iter()
            .position(|(_, entry, _)| entry.relative_path == Path::new("src/main.rs"))
            .unwrap();
        let readme = nodes
            .iter()
            .position(|(_, entry, _)| entry.relative_path == Path::new("README.md"))
            .unwrap();
        assert!(source_folder < source_file);
        assert_eq!(nodes[source_folder].0, 0);
        assert_eq!(nodes[source_file].0, 1);
        assert_eq!(nodes[readme].0, 0);
        fs::remove_dir_all(root).unwrap();
    }
}

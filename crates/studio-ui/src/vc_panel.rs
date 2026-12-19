use super::*;

pub(crate) fn version_control_panel(ui: &mut egui::Ui, state: &mut StudioState) {
    let task_event = state
        .vc_remote_task
        .as_ref()
        .and_then(|task| task.try_recv().ok());
    let mut refresh_after_task = false;
    match task_event {
        Some(GitTaskEvent::Started { message }) => {
            state.vc_message = Some(message);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        }
        Some(GitTaskEvent::Completed(result)) => {
            state.vc_remote_task = None;
            match result {
                Ok(message) => {
                    state.vc_message = Some(if message.trim().is_empty() {
                        "Git operation completed.".into()
                    } else {
                        message
                    });
                    if let Some(destination) = state.vc_clone_pending_destination.take() {
                        state.settings.workspace_path = destination;
                        state.choose_workspace_root();
                        state.inspect_workspace();
                        state.save_settings();
                    }
                    refresh_after_task = true;
                }
                Err(error) => {
                    state.vc_error = Some(error);
                    state.vc_clone_pending_destination = None;
                }
            }
        }
        Some(GitTaskEvent::Cancelled) => {
            state.vc_remote_task = None;
            state.vc_clone_pending_destination = None;
            state.vc_message = Some("Git operation cancelled.".into());
        }
        Some(GitTaskEvent::TimedOut) => {
            state.vc_remote_task = None;
            state.vc_clone_pending_destination = None;
            state.vc_error = Some("Git operation timed out.".into());
        }
        None if state.vc_remote_task.is_some() => {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        }
        None => {}
    }
    ui.heading(if state.english {
        "Version control"
    } else {
        "Controllo versione"
    });
    ui.collapsing(
        if state.english {
            "Clone repository"
        } else {
            "Clona repository"
        },
        |ui| {
            ui.text_edit_singleline(&mut state.vc_clone_url);
            ui.text_edit_singleline(&mut state.vc_clone_destination);
            if ui
                .button(if state.english { "Clone" } else { "Clona" })
                .clicked()
                && state.vc_remote_task.is_none()
            {
                match GitRemoteTask::start_clone(
                    state.vc_clone_url.clone(),
                    PathBuf::from(&state.vc_clone_destination),
                    std::time::Duration::from_secs(600),
                ) {
                    Ok(task) => {
                        state.vc_clone_pending_destination =
                            Some(state.vc_clone_destination.clone());
                        state.vc_remote_task = Some(task);
                        state.vc_error = None;
                    }
                    Err(error) => state.vc_error = Some(error.to_string()),
                }
            }
        },
    );
    let root = PathBuf::from(&state.settings.workspace_path);
    if state.settings.workspace_path.trim().is_empty() {
        ui.label(if state.english {
            "Select a local workspace first."
        } else {
            "Seleziona prima un workspace locale."
        });
        return;
    }
    ui.monospace(root.display().to_string());
    if state.vc_loaded_root.as_ref() != Some(&root) {
        state.inspect_workspace();
    }
    if !state.vc_remotes.is_empty() {
        ui.label("Remotes");
        for remote in &state.vc_remotes {
            ui.monospace(format!(
                "{}  fetch {}  push {}",
                remote.name, remote.fetch_url, remote.push_url
            ));
        }
    }
    ui.horizontal(|ui| {
        ui.text_edit_singleline(&mut state.vc_remote_name);
        ui.text_edit_singleline(&mut state.vc_remote_url);
        if ui
            .button(if state.english {
                "Add remote"
            } else {
                "Aggiungi remote"
            })
            .clicked()
        {
            state.run_git_action(GitActionRequest::AddRemote {
                root: root.clone(),
                name: state.vc_remote_name.clone(),
                url: state.vc_remote_url.clone(),
            });
        }
    });
    let mut refresh = false;
    ui.horizontal(|ui| {
        if ui
            .button(if state.english { "Refresh" } else { "Aggiorna" })
            .clicked()
        {
            refresh = true;
        }
        if ui.button("Fetch origin").clicked() && state.vc_remote_task.is_none() {
            refresh = true;
            start_git_remote_task(
                state,
                &root,
                GitRemoteAction::Fetch {
                    remote: "origin".into(),
                },
            );
        }
        if ui.button("Pull origin").clicked() && state.vc_remote_task.is_none() {
            refresh = true;
            let branch = state
                .workspace
                .as_ref()
                .map(|w| w.branch.clone())
                .unwrap_or_default();
            start_git_remote_task(
                state,
                &root,
                GitRemoteAction::Pull {
                    remote: "origin".into(),
                    branch,
                },
            );
        }
        if ui.button("Push origin").clicked() && state.vc_remote_task.is_none() {
            refresh = true;
            let branch = state
                .workspace
                .as_ref()
                .map(|w| w.branch.clone())
                .unwrap_or_default();
            start_git_remote_task(
                state,
                &root,
                GitRemoteAction::Push {
                    remote: "origin".into(),
                    branch,
                },
            );
        }
    });
    if refresh || refresh_after_task {
        state.inspect_workspace();
    }
    if let Some(error) = &state.vc_error {
        ui.colored_label(egui::Color32::LIGHT_RED, error);
    }
    if let Some(message) = &state.vc_message {
        ui.label(message);
    }
    if state.vc_remote_task.is_some() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Remote Git operation in progress…");
            if ui.button("Cancel").clicked()
                && let Some(task) = &state.vc_remote_task
            {
                task.cancel();
            }
        });
    }
    ui.horizontal(|ui| {
        let current = state
            .workspace
            .as_ref()
            .map(|w| w.branch.as_str())
            .unwrap_or("(unknown)");
        ui.label(format!("Branch: {current}"));
        egui::ComboBox::from_id_salt("git-branches")
            .selected_text("Switch branch")
            .show_ui(ui, |ui| {
                for branch in state.vc_branches.clone() {
                    if ui.selectable_label(branch.current, &branch.name).clicked() {
                        state.run_git_action(GitActionRequest::SwitchBranch {
                            root: root.clone(),
                            branch: branch.name,
                        });
                    }
                }
            });
    });
    ui.horizontal(|ui| {
        ui.text_edit_singleline(&mut state.vc_new_branch);
        if ui
            .button(if state.english {
                "Create branch"
            } else {
                "Crea branch"
            })
            .clicked()
        {
            state.run_git_action(GitActionRequest::CreateBranch {
                root: root.clone(),
                branch: state.vc_new_branch.clone(),
            });
        }
    });
    ui.separator();
    ui.label("Changes (select a path, then stage/unstage or inspect its diff)");
    for change in state.vc_changes.clone() {
        let selected = state.vc_selected_path.as_deref() == Some(&change.path);
        if ui
            .selectable_label(
                selected,
                format!(
                    "{}{} {}{}",
                    change.index_status,
                    change.worktree_status,
                    change.path,
                    if change.conflicted { "  CONFLICT" } else { "" }
                ),
            )
            .clicked()
        {
            state.vc_selected_path = Some(change.path.clone());
            state.run_git_action(GitActionRequest::Diff {
                root: root.clone(),
                path: change.path,
                staged: false,
            });
        }
    }
    ui.horizontal(|ui| {
        let selected = state.vc_selected_path.clone();
        if ui.button("Stage selected").clicked()
            && let Some(path) = &selected
        {
            state.run_git_action(GitActionRequest::Stage {
                root: root.clone(),
                paths: vec![PathBuf::from(path)],
            });
        }
        if ui.button("Unstage selected").clicked()
            && let Some(path) = &selected
        {
            state.run_git_action(GitActionRequest::Unstage {
                root: root.clone(),
                paths: vec![PathBuf::from(path)],
            });
        }
    });
    ui.text_edit_singleline(&mut state.vc_commit_message);
    if ui.button("Commit staged changes").clicked() {
        state.run_git_action(GitActionRequest::Commit {
            root: root.clone(),
            message: state.vc_commit_message.clone(),
        });
    }
    egui::ScrollArea::vertical()
        .max_height(240.0)
        .show(ui, |ui| {
            ui.code(&state.vc_diff);
        });
    if !state.vc_history.is_empty() {
        ui.separator();
        ui.label("Recent commits");
        for commit in &state.vc_history {
            ui.monospace(format!(
                "{}  {}  {}",
                &commit.sha[..commit.sha.len().min(10)],
                commit.authored_at,
                commit.subject
            ));
        }
    }
}

fn start_git_remote_task(state: &mut StudioState, root: &Path, action: GitRemoteAction) {
    let Ok(repo) = StudioApplication::open_git_repository(root) else {
        state.vc_error = Some("The selected folder is not a Git repository.".into());
        return;
    };
    match GitRemoteTask::start(
        repo.root().to_path_buf(),
        action,
        std::time::Duration::from_secs(600),
    ) {
        Ok(task) => {
            state.vc_remote_task = Some(task);
            state.vc_error = None;
            state.vc_message = Some("Remote operation queued…".into());
        }
        Err(error) => state.vc_error = Some(error.to_string()),
    }
}

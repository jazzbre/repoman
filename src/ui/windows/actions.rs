use super::*;
use crate::ui::context::*;
use crate::vcs::branches;
use crate::vcs::{
    blame::{self, BlameRequest},
    remotes::Remote,
};

impl ContextSelection {
    pub(super) fn update_menu(&self, window: &Window, view: &RepositoryView, dialog_open: bool) {
        let current = match self.working_files() {
            Some(files) => window.shows_files(files),
            None => true,
        };
        let browsing = current && !dialog_open && view.operation.allows_browsing();
        let ready = browsing && view.accepts_context_commands();
        window.update_context_menu(|command| browsing && self.available(command) && (self.action(command).is_none() || ready));
    }
}

impl Desktop {
    pub(super) fn local_changes_selection(&self, repository: &Repository) -> Option<ContextSelection> {
        let files = self.views.get(&repository.root)?.snapshot.clone()?;
        let keys = self.settings.effective_keys(&repository.root).to_owned();
        Some(ContextSelection { keys, repository: repository.clone(), target: Target::LocalChanges(files) })
    }

    pub(super) fn open_context(&mut self, control: i32, point: Option<(i32, i32)>, shortcut: Option<ContextCommand>) {
        self.context = None;
        let Some(repository) = self.active() else {
            return;
        };
        let view = &self.views[&repository.root];
        if !view.operation.allows_browsing() || !self.window.command_enabled(control) {
            return;
        }
        let ready = view.accepts_context_commands();
        if matches!(control, DIFF | SPLIT_OLD | SPLIT_NEW) {
            if shortcut.is_some() {
                return;
            }
            let (has_selection, plain) = self.window.diff_copy_state(control);
            let mut entries = vec![
                (ContextCommand::CopyLines, "Copy\tCtrl+C".to_owned(), has_selection),
                (ContextCommand::CopyLinesAsDiff, "Copy as Diff\tCtrl+Shift+C".to_owned(), has_selection && !plain),
                (ContextCommand::SelectAllLines, "Select All\tCtrl+A".to_owned(), true),
            ];
            if self.window.conflict_context(point) {
                let commands = [ContextCommand::TakeOurs, ContextCommand::TakeTheirs, ContextCommand::TakeBoth, ContextCommand::TakeBothTheirsFirst];
                entries.extend(commands.into_iter().zip(crate::ui::conflicts::PICKS).map(|(command, (_, name))| (command, name.to_owned(), true)));
            }
            let [primary, discard] = view.patch_actions(repository.kind);
            let patch = ((primary, discard) != (None, None) && self.dialog.is_none())
                .then(|| self.window.patch_context(control, point))
                .flatten();
            if let Some((selected_lines, _)) = patch {
                let scope = if selected_lines { "Selected Lines" } else { "Block" };
                if let Some(action) = primary {
                    let verb = if action == Action::Unstage { "Unstage" } else { "Stage" };
                    entries.push((ContextCommand::PrimaryLines, format!("{verb} {scope}"), true));
                }
                if discard.is_some() {
                    entries.push((ContextCommand::DiscardLines, format!("Discard {scope}…"), true));
                }
            }
            self.blame_commit = (control == DIFF).then(|| self.window.blame_commit_at(point)).flatten();
            if let Some(commit) = &self.blame_commit {
                entries.push((ContextCommand::BlameCommit, format!("Show Commit {commit} in History"), true));
            }
            let anchor =
                patch.map(|(_, anchor)| anchor).or(point).unwrap_or_else(|| self.window.control_origin(control));
            self.window.set_diff_menu_control(control);
            self.window.show_context_menu(anchor, &entries);
            return;
        }
        let (target, point) = if control == REFS {
            let Some(log) = &view.browser.log else {
                return;
            };
            if let Some((branch, point)) = self.window.context_branch(point) {
                (Target::reference(log, branch), point)
            }
            else if let Some((submodule, point)) = self.window.context_submodule(point) {
                (Target::Submodule(submodule), point)
            }
            else if let Some((group @ ("Worktrees" | "Branches" | "Tags"), point)) = self.window.context_group(point) {
                let target = match group {
                    "Branches" if repository.kind == ProviderKind::Git => Target::BranchGroup,
                    "Tags" if repository.kind == ProviderKind::Git => Target::TagGroup,
                    "Worktrees" => Target::NewWorktree,
                    _ => return,
                };
                (target, point)
            }
            else if let Some((name, point)) = self.window.context_remote(point) {
                match name {
                    Some(name) => {
                        let url = log
                            .remotes
                            .iter()
                            .find(|remote| remote.name == name)
                            .map_or_else(String::new, |remote| remote.url.clone());
                        (Target::Remote(Remote { name, url }), point)
                    }
                    None => (Target::NewRemote { push_branch: unpushed_branch(log), push_after: false }, point),
                }
            }
            else {
                return;
            }
        }
        else if control == REVISION_FILES {
            let Some(point) = self.window.context_row(REVISION_FILES, point) else {
                return;
            };
            self.selection_changed(REVISION_FILES);
            let browser = &self.views[&repository.root].browser;
            let (Some(files), Some(file)) = (&browser.files, browser.file) else {
                return;
            };
            let Some(node) = files.nodes.get(file).filter(|node| !node.directory) else {
                return;
            };
            let Some(target) = Target::revision_file(browser, &node.file) else {
                return;
            };
            (target, point)
        }
        else if control == SIDEBAR_TITLE {
            (Target::Repository, point.unwrap_or_else(|| self.window.control_origin(control)))
        }
        else if control == LOCAL_PAGE {
            let Some(files) = view.snapshot.clone() else {
                return;
            };
            (Target::LocalChanges(files), point.unwrap_or_else(|| self.window.control_origin(control)))
        }
        else if control == HISTORY_LIST {
            if view.browser.page != Page::History {
                return;
            }
            let Some(log) = view.browser.log.clone() else {
                return;
            };
            let Some(point) = self.window.context_row(HISTORY_LIST, point) else {
                return;
            };
            self.selection_changed(HISTORY_LIST);
            let view = &self.views[&repository.root];
            let mut rows = view.browser.selected_revisions.clone();
            rows.sort_unstable();
            let Some(target) = revision_target(&log, &rows) else {
                return;
            };
            (target, point)
        }
        else {
            let Some(files) = view.snapshot.as_ref().filter(|files| self.window.shows_files(files)) else {
                return;
            };
            if view.browser.page != Page::Local {
                return;
            }
            let files = files.clone();
            match self.window.context_files(control, point) {
                Some((selection_changed, point)) => {
                    if selection_changed {
                        self.sync_selection();
                    }
                    let view = &self.views[&repository.root];
                    if view.selection.is_empty() {
                        return;
                    }
                    (
                        Target::Files { files, indices: view.selection.clone(), areas: view.selected_areas.clone() },
                        point,
                    )
                }
                None => (Target::FileList, point.unwrap_or_else(|| self.window.control_origin(control))),
            }
        };
        let selection =
            ContextSelection { keys: self.settings.effective_keys(&repository.root).to_owned(), repository, target };
        if let Some(command) = shortcut {
            if let Some(command) = selection.keyboard_command(command, ready) {
                self.context_command(selection, command);
            }
        }
        else {
            let entries = selection.entries(ready);
            self.context = Some(selection);
            self.window.show_context_menu(point, &entries);
        }
    }

    pub(super) fn sync_current_branch(&mut self, repository: Repository, command: ContextCommand) {
        let Some(log) = self.views[&repository.root].browser.log.as_ref() else { return };
        let (target, command) = if command == ContextCommand::Push {
            let Some(push) = Target::push(log) else { return };
            push
        }
        else {
            Target::new_branch(log)
        };
        let selection =
            ContextSelection { keys: self.settings.effective_keys(&repository.root).to_owned(), target, repository };
        self.context_command(selection, command);
    }

    fn start_blame(&mut self, repository: Repository, keys: Vec<PathBuf>, request: BlameRequest) {
        let view = self.views.get_mut(&repository.root).unwrap();
        if view.file_task.is_some() {
            return;
        }
        view.file_task = Some("Reading blame");
        self.background(move || {
            let result = blame::blame(&repository, &keys, &request);
            Reply::Blame(repository, request.path, result)
        });
        self.controls();
    }

    pub(super) fn blame_loaded(&mut self, repository: Repository, path: String, result: Outcome<String>) {
        let active = self.active().as_ref() == Some(&repository);
        let Some(view) = self.views.get_mut(&repository.root) else {
            return;
        };
        view.file_task = None;
        let text = match result {
            Ok(text) => text,
            Err(error) => {
                view.notice = error;
                return;
            }
        };
        let document = Arc::new(FormattedDiff::historical(&text, true));
        self.notice = format!("Blame of {path}. Right-click a line to open its commit.");
        if view.browser.page == Page::History {
            if view.browser.tab == Inspector::Commit {
                view.browser.select_tab(Inspector::Changes);
            }
            view.browser.preview = Some(document);
            if active {
                self.update_browser();
            }
        }
        else if active {
            self.window.show_diff(document);
        }
    }

    pub(super) fn show_blamed_commit(&mut self) {
        let (Some(commit), Some(repository)) = (self.blame_commit.take(), self.active()) else {
            return;
        };
        let browser = &mut self.views.get_mut(&repository.root).unwrap().browser;
        if let Err(error) = browser.show_commit(repository.kind, &commit) {
            self.notice = error;
            return;
        }
        self.update_browser();
    }

    pub(super) fn stash_changes(&mut self, repository: Repository) {
        let selection = ContextSelection {
            keys: self.settings.effective_keys(&repository.root).to_owned(),
            target: Target::Stash(None),
            repository,
        };
        self.context_command(selection, ContextCommand::StashChanges);
    }

    pub(super) fn context_command(&mut self, selection: ContextSelection, command: ContextCommand) {
        if self.active().as_ref() != Some(&selection.repository) {
            return;
        }
        let view = &self.views[&selection.repository.root];
        if !view.operation.allows_browsing() || self.dialog.is_some() {
            return;
        }
        if let Some(files) = selection.working_files() {
            if !self.window.shows_files(files) {
                self.notice = "The file list changed. Reopen the file menu.".into();
                return;
            }
        }
        let ready = view.accepts_context_commands();
        if selection.action(command).is_some_and(|action| self.waiting_for_keys(&selection.repository, action)) {
            self.notice = "Finish selecting SSH keys before starting this operation.".into();
            return;
        }
        let repository = selection.repository.clone();
        let browser = &mut self.views.get_mut(&repository.root).unwrap().browser;
        let Some(step) = selection.prepare(command, ready, browser, self.settings.branch) else {
            return;
        };
        match step {
            ContextStep::Pull(preferred) => self.open_pull(repository, preferred),
            ContextStep::PastePatch => self.read_patch(repository, PatchOrigin::Clipboard),
            ContextStep::OpenPatch => self.prompt(DialogTarget::ChoosePatch(repository), Prompt::OpenPatch),
            ContextStep::Browse => self.update_browser(),
            ContextStep::Blame(keys, request) => self.start_blame(repository, keys, request),
            ContextStep::Open(root) => {
                let workspace = self.settings.workspace().name.clone();
                self.add_repositories_to_workspace(&workspace, vec![Repository { root, kind: ProviderKind::Git }]);
            }
            ContextStep::Preview(request, task, preview) => {
                let view = self.views.get_mut(&repository.root).unwrap();
                if view.file_task.is_some() {
                    return;
                }
                view.file_task = Some(task);
                self.background(move || Reply::FormPreviewed(request, preview()));
                self.controls();
            }
            ContextStep::Request(request, Some(prompt)) => self.prompt(DialogTarget::Context(request), prompt),
            ContextStep::Request(request, None) => self.run_context(request, String::new()),
            ContextStep::Report { title, task, report } => {
                if self.details_open {
                    return;
                }
                self.details_open = true;
                self.notice = format!("{task} · {}…", repository.name());
                self.controls();
                let appearance = self.settings.appearance.clone();
                self.background(move || {
                    let text = report().replace('\n', "\r\n");
                    Reply::DetailsClosed(platform::ask(Prompt::Details { title, text }, appearance, 0).map(|_| ()))
                });
            }
        }
    }

    pub(super) fn run_context(&mut self, request: ContextRequest, value: String) {
        use ContextCommand::*;
        if request.needs_submodule_check() {
            self.check_discard_submodules(request, value);
            return;
        }
        if let Some(view) = self.views.get_mut(&request.selection.repository.root) {
            if request.selection.action(request.command).is_some() && view.busy_reading() {
                self.notice = format!("Starts when {} finishes refreshing.", request.selection.repository.name());
                view.queued_write = Some(QueuedWrite::Context(request, value));
                self.controls();
                return;
            }
        }
        let stash_retry = request.stash_retry().map(|retry| (retry, value.clone()));
        let command = request.command;
        let action = request.selection.action(command);
        let repository = request.selection.repository.clone();
        let view = self.views.get_mut(&repository.root).unwrap();
        if let Some(action) = action {
            if !view.ready_for_command() || view.error.is_some() {
                self.notice = format!("{} is busy. Reopen the menu when it is ready.", repository.name());
                return;
            }
            view.operation = Operation::Writing(action);
            let temporary_directory = self.store.as_ref().unwrap().temporary_directory();
            self.background(move || {
                let result = apply_context(request, action, &value, &temporary_directory);
                match (stash_retry, result) {
                    (Some((request, value)), Err(error)) if branches::blocked_by_local_changes(&error) => {
                        Reply::SwitchBlocked(request, value, error)
                    }
                    (_, result) => Reply::Applied(repository, action, result),
                }
            });
        }
        else {
            if view.file_task.is_some() {
                return;
            }
            view.file_task = Some(match command {
                Open => "Opening file",
                Reveal => "Opening File Explorer",
                OpenTerminal => "Opening a terminal",
                MergeTool => MERGE_TOOL_TASK,
                SavePatch => "Saving patch",
                _ => "Copying to clipboard",
            });
            let owner = self.window.clipboard_owner();
            let patch_file = PathBuf::from(value.trim());
            self.background(move || {
                let result =
                    file_tool(request.selection, command, &patch_file, |text| platform::copy_text(owner, text));
                Reply::FileTool(
                    repository,
                    result.map(|()| match command {
                        MergeTool => "Merge tool closed.".into(),
                        SavePatch => format!("Saved the patch to {}.", patch_file.display()),
                        CopyPatch => "Copied the patch to the clipboard.".into(),
                        Open => "Opened file.".into(),
                        Reveal => "Opened File Explorer.".into(),
                        OpenTerminal => "Opened a terminal.".into(),
                        _ => "Copied to clipboard.".into(),
                    }),
                )
            });
        }
        self.controls();
    }
}

impl Desktop {
    pub(super) fn answer_form(&mut self, mut request: ContextRequest, form: Form) {
        let mut settings = (*self.settings).clone();
        let value = apply_answers(&mut request, &form, &mut settings.branch);
        if settings.branch != self.settings.branch {
            self.save_settings(settings, true);
        }
        self.run_context(request, value);
    }

    fn check_discard_submodules(&mut self, mut request: ContextRequest, value: String) {
        let view = self.views.get_mut(&request.selection.repository.root).unwrap();
        if view.file_task.is_some() {
            self.notice = format!("{} is busy. Reopen the menu when it is ready.", request.selection.repository.name());
            return;
        }
        view.file_task = Some("Checking submodules");
        self.background(move || {
            let result = request.check_submodules();
            Reply::DiscardChecked(request, value, result)
        });
        self.controls();
    }

    pub(super) fn discard_checked(&mut self, request: ContextRequest, value: String, result: Outcome<Option<String>>) {
        if let Some(view) = self.views.get_mut(&request.selection.repository.root) {
            view.file_task = None;
        }
        match result {
            Err(error) => self.notice = error,
            Ok(None) => self.run_context(request, value),
            Ok(Some(question)) if self.active().as_ref() == Some(&request.selection.repository) => {
                self.prompt(DialogTarget::Context(request), Prompt::Confirm(question));
            }
            Ok(Some(_)) => self.notice = "Discard cancelled: switch back to the repository and try again.".into(),
        }
    }

    pub(super) fn form_previewed(&mut self, request: ContextRequest, form: Outcome<Form>) {
        if let Some(view) = self.views.get_mut(&request.selection.repository.root) {
            view.file_task = None;
        }
        if self.active().as_ref() == Some(&request.selection.repository) {
            match form {
                Ok(form) => self.prompt(DialogTarget::Context(request), Prompt::Form(form)),
                Err(error) => self.notice = error,
            }
        }
    }

    pub(super) fn retry_with_stash(&mut self, request: ContextRequest, name: String) {
        let Some(view) = self.views.get_mut(&request.selection.repository.root) else {
            return;
        };
        if view.ready_for_command() && view.error.is_none() {
            self.run_context(request, name);
        }
        else {
            view.queued_write = Some(QueuedWrite::Context(request, name));
        }
    }

    pub(super) fn switch_blocked(&mut self, request: ContextRequest, value: String, error: String) {
        let repository = request.selection.repository.clone();
        let Some(action) = request.selection.action(request.command) else {
            return;
        };
        self.accept(Reply::Applied(repository.clone(), action, Err(error)));
        if self.dialog.is_some() || self.active().as_ref() != Some(&repository) {
            return;
        }
        let question = format!(
            "Your local changes in {} would be overwritten by switching branches.\n\nStash them, switch, and reapply them?",
            repository.name()
        );
        self.prompt(DialogTarget::StashAndRetry(request, value), Prompt::Confirm(question));
    }
}

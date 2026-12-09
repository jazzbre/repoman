use super::*;
use crate::vcs::branches::{self, BranchAction, BranchOptions, MergeKind, MERGE_KINDS};
use crate::vcs::history::Reference;
use crate::vcs::submodules::{self, Addition, Submodule, SubmoduleAction, SubmoduleState};
use crate::vcs::{can_save_as_patch, Change, PatchSource, Resolution};

const MERGE_OPTION_FIELD: usize = 2;
const MERGE_PREVIEW_FIELD: usize = 3;

#[derive(Clone)]
enum Target {
    Files {
        files: Arc<WorkingFiles>,
        indices: Arc<Vec<usize>>,
        areas: HashSet<Area>,
    },
    Branch {
        branch: Reference,
        current: Option<String>,
    },
    Revisions {
        ids: Vec<String>,
    },
    Submodule(Option<Submodule>),
    FileList,
}

#[derive(Clone)]
pub(super) struct ContextSelection {
    repository: Repository,
    keys: Vec<PathBuf>,
    target: Target,
}

#[derive(Clone)]
pub(super) struct ContextRequest {
    selection: ContextSelection,
    command: ContextCommand,
    options: BranchOptions,
    addition: Option<Addition>,
}

impl ContextCommand {
    fn branch_action(self) -> Option<BranchAction> {
        Some(match self {
            Self::Switch => BranchAction::Switch,
            Self::Track => BranchAction::Track,
            Self::Create => BranchAction::Create,
            Self::Merge => BranchAction::Merge,
            Self::Pull => BranchAction::Pull,
            Self::Push => BranchAction::Push,
            Self::Rename => BranchAction::Rename,
            Self::Delete => BranchAction::Delete,
            Self::FastForward => BranchAction::FastForward,
            _ => return None,
        })
    }
}

impl ContextSelection {
    pub(super) fn update_menu(&self, window: &Window, view: &RepositoryView, dialog_open: bool) {
        let current = match &self.target {
            Target::Files { files, .. } => window.shows_files(files),
            Target::Branch { .. } | Target::Revisions { .. } | Target::Submodule(_) | Target::FileList => true,
        };
        let browsing = current && !dialog_open && view.operation.allows_browsing();
        let ready = browsing && view.ready_for_command() && view.error.is_none();
        window.update_context_menu(|command| browsing && (self.action(command).is_none() || ready));
    }

    fn action(&self, command: ContextCommand) -> Option<Action> {
        use ContextCommand::*;
        if let Some(action) = command.branch_action() {
            return Some(Action::Branch(action));
        }
        if command == ApplyPatch {
            return Some(Action::ApplyPatch);
        }
        match command {
            UpdateSubmodule => return Some(Action::Submodule(SubmoduleAction::Update)),
            SyncSubmodule => return Some(Action::Submodule(SubmoduleAction::Sync)),
            AddSubmodule => return Some(Action::Submodule(SubmoduleAction::Add)),
            _ => {}
        }
        let Target::Files { areas, .. } = &self.target else {
            return None;
        };
        Some(match command {
            Prepare if self.repository.kind == ProviderKind::Git => Action::Stage,
            Prepare if areas.contains(&Area::Missing) => Action::MarkDeleted,
            Prepare => Action::Add,
            Unstage => Action::Unstage,
            Ignore => Action::Ignore,
            Restore if self.repository.kind == ProviderKind::Git => Action::Discard,
            Restore => Action::Revert,
            UseMine => Action::Resolve(Resolution::Mine),
            UseTheirs => Action::Resolve(Resolution::Theirs),
            MarkResolved => Action::Resolve(Resolution::Resolved),
            KeepFile => Action::Resolve(Resolution::KeepFile),
            DeleteFile => Action::Resolve(Resolution::DeleteFile),
            _ => return None,
        })
    }

    fn entries(&self, ready: bool) -> Vec<(ContextCommand, String, bool)> {
        use ContextCommand::*;
        let mut entries = Vec::new();
        let mut add = |command, label: String| {
            entries.push((command, label, ready || self.action(command).is_none()));
        };
        match &self.target {
            Target::Branch { branch, current } => {
                let name = &branch.name;
                let destination = current
                    .as_deref()
                    .and_then(|target| target.strip_prefix("refs/heads/"));
                let upstream = branch
                    .upstream
                    .as_ref()
                    .map_or("", |tracking| &tracking.name);
                let checked_out = current.as_deref() == Some(branch.target.as_str());
                let behind = branch.group == "Branches" && branch.upstream.as_ref().is_some_and(|tracking| tracking.behind > 0);
                let diverged = behind && branch.upstream.as_ref().is_some_and(|tracking| tracking.ahead > 0);
                let fast_forward = match (diverged, checked_out) {
                    (true, _) => format!("Can't Fast-Forward: {name} has diverged from {upstream}"),
                    (false, true) => format!("Fast-Forward to {upstream}"),
                    (false, false) => format!("Fast-Forward {name} to {upstream}"),
                };
                for (command, label) in [
                    (Switch, format!("Switch to {name}")),
                    (Track, format!("Check Out {name} as Local Branch…")),
                    (FastForward, fast_forward),
                    (Create, format!("New Branch from {name}…")),
                    (
                        Merge,
                        format!("Merge {name} into {}…", destination.unwrap_or("")),
                    ),
                    (Pull, format!("Pull into {name}…")),
                    (Push, format!("Push {name} to {upstream}…")),
                    (Rename, format!("Rename {name}…")),
                    (Delete, format!("Delete {name}…")),
                ] {
                    if (command == FastForward && behind)
                        || command
                            .branch_action()
                            .is_some_and(|action| action.available(branch, current.as_deref()))
                    {
                        add(command, label);
                    }
                }
                add(CopyBranch, "Copy Branch Name\tCtrl+C".into());
                if diverged {
                    if let Some(entry) = entries.iter_mut().find(|(command, ..)| *command == FastForward) {
                        entry.2 = false;
                    }
                }
            }
            Target::Revisions { ids } => {
                let (one, many, items) = if self.repository.kind == ProviderKind::Git {
                    ("Copy SHA", "SHAs", "Commits")
                }
                else {
                    ("Copy Revision Number", "Revision Numbers", "Revisions")
                };
                let copy_label = if ids.len() == 1 { one.to_owned() } else { format!("Copy {} {many}", ids.len()) };
                let (save, copy) = if ids.len() == 1 {
                    ("Save as Patch…".to_owned(), "Copy as Patch".to_owned())
                }
                else {
                    (format!("Save {} {items} as One Patch…", ids.len()), format!("Copy {} {items} as One Patch", ids.len()))
                };
                add(SavePatch, save);
                add(CopyPatch, copy);
                add(CopyRevision, format!("{copy_label}\tCtrl+C"));
            }
            Target::Submodule(Some(submodule)) => {
                let path = &submodule.path;
                add(OpenSubmodule, "Open as Tab".into());
                add(UpdateSubmodule, format!("Update {path}"));
                add(SyncSubmodule, "Sync URL".into());
                add(CopySubmodulePath, "Copy Path\tCtrl+C".into());
                if submodule.state == SubmoduleState::NotInitialized {
                    if let Some(entry) = entries.iter_mut().find(|(command, ..)| *command == OpenSubmodule) {
                        entry.2 = false;
                    }
                }
            }
            Target::Submodule(None) => {
                add(UpdateSubmodule, "Update All Submodules".into());
                add(SyncSubmodule, "Sync All Submodule URLs".into());
                add(AddSubmodule, "Add Submodule…".into());
            }
            Target::FileList => add(ApplyPatch, "Apply Patch…".into()),
            Target::Files {
                files,
                indices,
                areas,
            } => {
                let first = &files.status.changes[indices[0]];
                let single = indices.len() == 1;
                let git = self.repository.kind == ProviderKind::Git;
                let all = |area| areas.len() == 1 && areas.contains(&area);
                if single {
                    if !matches!(first.status.as_str(), "Missing" | "Deleted") {
                        add(Open, "Open".into());
                        add(Reveal, "Show in File Explorer".into());
                    }
                    if !first.directory
                        && !matches!(first.area, Area::Untracked | Area::Ignored)
                        && first.status != "Added"
                    {
                        add(History, "File History".into());
                    }
                }
                if all(Area::Blocked) {
                    let content_conflict = indices
                        .iter()
                        .all(|&index| matches!(files.status.changes[index].status.as_str(), "Conflict" | "Both added"));
                    if content_conflict {
                        if git && single {
                            add(MergeTool, "Open in Merge Tool".into());
                        }
                        add(UseMine, "Resolve Using Mine…".into());
                        add(UseTheirs, "Resolve Using Theirs…".into());
                    }
                    else if git {
                        add(KeepFile, "Keep File".into());
                        add(DeleteFile, "Delete File…".into());
                    }
                    add(MarkResolved, "Mark as Resolved".into());
                }
                if git
                    && areas
                        .iter()
                        .all(|area| matches!(area, Area::Working | Area::Untracked))
                {
                    add(Prepare, "Stage".into());
                }
                if git && all(Area::Staged) {
                    add(Unstage, "Unstage".into());
                }
                if !git && all(Area::Untracked) {
                    add(Prepare, "Add".into());
                }
                if !git && all(Area::Missing) {
                    add(Prepare, "Mark Deleted".into());
                }
                if single && all(Area::Untracked) {
                    add(Ignore, "Ignore This File".into());
                }
                if git && all(Area::Working) {
                    add(Restore, "Discard Unstaged Changes…".into());
                }
                if !git
                    && areas
                        .iter()
                        .all(|area| matches!(area, Area::Versioned | Area::Missing))
                {
                    add(Restore, "Revert Changes…".into());
                }
                add(CopyPath, "Copy Path\tCtrl+C".into());
                add(CopyFullPath, "Copy Full Path\tCtrl+Shift+C".into());
                if areas.iter().all(|&area| can_save_as_patch(self.repository.kind, area)) {
                    add(SavePatch, "Save as Patch…".into());
                    add(CopyPatch, "Copy as Patch".into());
                }
                add(ApplyPatch, "Apply Patch…".into());
            }
        }
        entries
    }
}

impl Desktop {
    pub(super) fn open_context(
        &mut self,
        control: i32,
        point: Option<(i32, i32)>,
        shortcut: Option<ContextCommand>,
    ) {
        self.context = None;
        let Some(repository) = self.active() else {
            return;
        };
        let view = &self.views[&repository.root];
        if !view.operation.allows_browsing() || !self.window.command_enabled(control)
        {
            return;
        }
        let ready = view.ready_for_command() && view.error.is_none();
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
            if let Some((ours, theirs)) = self.window.conflict_context(point) {
                entries.extend([
                    (ContextCommand::TakeOurs, format!("Take {ours}"), true),
                    (ContextCommand::TakeTheirs, format!("Take {theirs}"), true),
                    (ContextCommand::TakeBoth, format!("Take Both ({ours} First)"), true),
                    (ContextCommand::TakeBothTheirsFirst, format!("Take Both ({theirs} First)"), true),
                ]);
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
            let anchor = patch.map(|(_, anchor)| anchor).or(point).unwrap_or_else(|| self.window.control_origin(control));
            self.window.set_diff_menu_control(control);
            self.window.show_context_menu(anchor, &entries);
            return;
        }
        let (target, point) = if control == REFS {
            let Some(log) = &view.browser.log else {
                return;
            };
            if let Some((branch, point)) = self.window.context_branch(point) {
                let current = log.current_branch().map(|branch| branch.target.clone());
                (Target::Branch { branch, current }, point)
            }
            else if let Some((submodule, point)) = self.window.context_submodule(point) {
                (Target::Submodule(submodule), point)
            }
            else {
                return;
            }
        }
        else if control == HISTORY_LIST {
            if view.browser.page != Page::History {
                return;
            }
            let Some(log) = view.browser.log.clone() else {
                return;
            };
            let Some(point) = self.window.context_revision(point) else {
                return;
            };
            self.selection_changed(HISTORY_LIST);
            let view = &self.views[&repository.root];
            let ids: Vec<String> = view
                .browser
                .selected_revisions
                .iter()
                .filter_map(|&row| log.revisions.get(row))
                .map(|revision| revision.id.clone())
                .collect();
            if ids.is_empty() {
                return;
            }
            (Target::Revisions { ids }, point)
        }
        else {
            let Some(files) = view
                .snapshot
                .as_ref()
                .filter(|files| self.window.shows_files(files))
            else {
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
                        Target::Files {
                            files,
                            indices: view.selection.clone(),
                            areas: view.selected_areas.clone(),
                        },
                        point,
                    )
                }
                None => (Target::FileList, point.unwrap_or_else(|| self.window.control_origin(control))),
            }
        };
        let shortcut = match (&target, shortcut) {
            (Target::Submodule(_), Some(ContextCommand::CopyBranch)) => Some(ContextCommand::CopySubmodulePath),
            (_, shortcut) => shortcut,
        };
        let selection = ContextSelection {
            keys: self.settings.effective_keys(&repository.root).to_owned(),
            repository,
            target,
        };
        if let Some(command) = shortcut {
            self.context_command(selection, command);
        }
        else {
            let entries = selection.entries(ready);
            self.context = Some(selection);
            self.window.show_context_menu(point, &entries);
        }
    }

    pub(super) fn sync_current_branch(&mut self, repository: Repository, command: ContextCommand) {
        let Some(branch) = self.views[&repository.root].browser.log.as_ref()
            .and_then(|log| log.current_branch()) else {
            return;
        };
        let selection = ContextSelection {
            keys: self.settings.effective_keys(&repository.root).to_owned(),
            target: Target::Branch {
                current: Some(branch.target.clone()),
                branch: branch.clone(),
            },
            repository,
        };
        self.context_command(selection, command);
    }

    pub(super) fn context_command(&mut self, selection: ContextSelection, command: ContextCommand) {
        use ContextCommand::*;
        if self.active().as_ref() != Some(&selection.repository) {
            return;
        }
        let view = &self.views[&selection.repository.root];
        if !view.operation.allows_browsing() || self.dialog.is_some() {
            return;
        }
        if let Target::Files { files, .. } = &selection.target {
            if !self.window.shows_files(files) {
                self.notice = "The file list changed. Reopen the file menu.".into();
                return;
            }
        }
        let ready = view.ready_for_command() && view.error.is_none();
        if selection
            .action(command)
            .is_some_and(|action| self.waiting_for_keys(&selection.repository, action))
        {
            self.notice = "Finish selecting SSH keys before starting this operation.".into();
            return;
        }
        if !selection
            .entries(ready)
            .iter()
            .any(|(item, _, enabled)| *item == command && *enabled)
        {
            return;
        }
        if command == Pull {
            if let Target::Branch { branch, .. } = selection.target {
                self.open_pull(selection.repository, branch.upstream.map(|upstream| upstream.name));
            }
            return;
        }
        if command == ApplyPatch {
            self.prompt(DialogTarget::ChoosePatch(selection.repository), Prompt::OpenPatch);
            return;
        }
        if command == OpenSubmodule {
            if let Target::Submodule(Some(submodule)) = &selection.target {
                let root = submodules::working_directory(&selection.repository, &submodule.path);
                let workspace = self.settings.workspace().name.clone();
                self.add_repositories_to_workspace(&workspace, vec![Repository { root, kind: ProviderKind::Git }]);
            }
            return;
        }
        let prompt = match &selection.target {
            _ if command == SavePatch => Some(Prompt::SavePatch { name: selection.patch_name() }),
            Target::Submodule(None) if command == AddSubmodule => Some(Prompt::Form(Form {
                title: "Add submodule".into(),
                intro: format!("Add a Git repository as a submodule of {}", selection.repository.name()),
                confirm: "Add",
                fields: vec![
                    Field::Text { label: "&URL:", value: String::new(), lines: 1, required: Some("Enter the submodule URL."), suggested_from: None },
                    Field::Text {
                        label: "&Path:",
                        value: String::new(),
                        lines: 1,
                        required: Some("Enter the folder for the submodule."),
                        suggested_from: Some((0, submodules::suggested_path)),
                    },
                    Field::Text { label: "&Branch:", value: String::new(), lines: 1, required: None, suggested_from: None },
                    Field::Check { label: "&Update nested submodules after adding", checked: true, enabled_by: None },
                ],
            })),
            Target::Branch { branch, .. } => {
                let name = &branch.name;
                let repo = selection.repository.name();
                let upstream = branch
                    .upstream
                    .as_ref()
                    .map_or("", |tracking| &tracking.name);
                match command {
                    Create | Rename | Track => {
                        let (title, initial) = match command {
                            Create => ("New branch", ""),
                            Rename => ("Rename branch", name.as_str()),
                            _ => (
                                "Check out remote branch",
                                name.split_once('/')
                                    .map_or(name.as_str(), |(_, local)| local),
                            ),
                        };
                        let mut fields = vec![Field::Text {
                            label: "&Name:",
                            value: initial.into(),
                            lines: 1,
                            required: Some("Enter a branch name."),
                            suggested_from: None,
                        }];
                        if command == Create {
                            let options = self.settings.branch;
                            fields.push(Field::Check { label: "&Check out after creating", checked: options.checkout, enabled_by: None });
                            fields.push(Field::Check { label: "&Stash and reapply local changes", checked: options.autostash, enabled_by: Some(1) });
                        }
                        Some(Prompt::Form(Form {
                            title: title.into(),
                            intro: format!("Local branch name for {name} in {repo}"),
                            confirm: if command == Create { "Create" } else { "OK" },
                            fields,
                        }))
                    }
                    Delete => Some(Prompt::Confirm(format!(
                        "Delete local branch {name} in {repo}?"
                    ))),
                    Push => Some(Prompt::Confirm(format!(
                        "Push {name} to {upstream} in {repo}?"
                    ))),
                    _ => None,
                }
            }
            Target::Files { files, indices, .. } if matches!(command, UseMine | UseTheirs | DeleteFile) => {
                let (title, description) = match command {
                    UseMine => ("Resolve using mine", "Keep your version of the listed files? Their changes are discarded."),
                    UseTheirs => ("Resolve using theirs", "Take their version of the listed files? Your changes are discarded."),
                    _ => ("Delete files", "Resolve the listed conflicts by deleting the files?"),
                };
                Some(Prompt::ReviewFiles {
                    title: title.into(),
                    description: description.into(),
                    files: files.clone(),
                    indices: indices.clone(),
                })
            }
            Target::Files { files, indices, .. } if command == Restore => {
                let operation = if selection.repository.kind == ProviderKind::Git {
                    "Discard unstaged changes"
                }
                else {
                    "Revert changes"
                };
                Some(Prompt::ReviewFiles {
                    title: operation.into(),
                    description: format!(
                        "{operation} to the listed paths in {}?",
                        selection.repository.name()
                    ),
                    files: files.clone(),
                    indices: indices.clone(),
                })
            }
            _ => None,
        };
        let options = BranchOptions { checkout: true, autostash: false, merge: self.settings.branch.merge };
        let request = ContextRequest { selection, command, options, addition: None };
        if command == Merge {
            self.check_merge(request);
            return;
        }
        if let Some(prompt) = prompt {
            self.prompt(DialogTarget::Context(request), prompt);
        }
        else {
            self.run_context(request, String::new());
        }
    }

    pub(super) fn run_context(&mut self, request: ContextRequest, value: String) {
        use ContextCommand::*;
        let stash_retry = (!request.options.autostash
            && request.command.branch_action().is_some_and(|action| request.options.switches(action)))
        .then(|| (request.clone(), value.clone()));
        let ContextRequest { selection, command, options, addition } = request;
        let action = selection.action(command);
        let ContextSelection {
            repository,
            keys,
            target,
        } = selection;
        let view = self.views.get_mut(&repository.root).unwrap();
        if let Some(action) = action {
            if !view.ready_for_command() || view.error.is_some() {
                self.notice = format!(
                    "{} is busy. Reopen the menu when it is ready.",
                    repository.name()
                );
                return;
            }
            view.operation = Operation::Writing(action);
            let temporary_directory = self.store.as_ref().unwrap().temporary_directory();
            self.background(move || {
                let result = match target {
                    Target::Branch { branch, current } => branches::apply(
                        &repository,
                        &keys,
                        command.branch_action().unwrap(),
                        &branch,
                        current.as_deref(),
                        value.trim(),
                        options,
                    ),
                    Target::Submodule(submodule) => {
                        let Action::Submodule(submodule_action) = action else {
                            unreachable!()
                        };
                        let paths: Vec<String> = submodule.into_iter().map(|submodule| submodule.path).collect();
                        submodules::apply(&repository, &keys, submodule_action, &paths, addition.as_ref())
                    }
                    Target::Revisions { .. } | Target::FileList => Err("Unsupported repository operation.".into()),
                    Target::Files { files, indices, .. } => {
                        let changes: Vec<_> = indices
                            .iter()
                            .map(|&index| files.status.changes[index].clone())
                            .collect();
                        validate_file_action(&repository, &keys, &changes).and_then(|()| {
                            repository.kind.provider().apply(
                                &repository,
                                &keys,
                                action,
                                &changes,
                                "",
                                &temporary_directory,
                            )
                        })
                    }
                };
                match (stash_retry, result) {
                    (Some((request, value)), Err(error)) if branches::blocked_by_local_changes(&error) => {
                        Reply::SwitchBlocked(request, value, error)
                    }
                    (_, result) => Reply::Applied(repository, action, result),
                }
            });
        } else if command == History {
            if let Target::Files { files, indices, .. } = target {
                let change = &files.status.changes[indices[0]];
                let path = change.previous_path.as_ref().unwrap_or(&change.path);
                view.browser.show_history(HistoryScope::File(path.clone()));
                self.update_browser();
            }
        }
        else {
            if view.file_task.is_some() {
                return;
            }
            view.file_task = Some(match command {
                Open => "Opening file",
                Reveal => "Locating file in Explorer",
                MergeTool => MERGE_TOOL_TASK,
                SavePatch => "Saving patch",
                _ => "Copying to clipboard",
            });
            let owner = self.window.clipboard_owner();
            let patch_file = PathBuf::from(value.trim());
            self.background(move || {
                let result = match target {
                    _ if matches!(command, SavePatch | CopyPatch) => {
                        let changes: Vec<Change> = match &target {
                            Target::Files { files, indices, .. } => {
                                indices.iter().map(|&index| files.status.changes[index].clone()).collect()
                            }
                            _ => Vec::new(),
                        };
                        let source = match &target {
                            Target::Revisions { ids } => PatchSource::Revisions(ids),
                            _ => PatchSource::Changes(&changes),
                        };
                        repository.kind.provider().create_patch(&repository, &keys, source).and_then(|patch| {
                            if command == SavePatch {
                                std::fs::write(&patch_file, patch).map_err(|error| error.to_string())
                            }
                            else {
                                platform::copy_text(owner, &String::from_utf8_lossy(&patch))
                            }
                        })
                    }
                    Target::Branch { branch, .. } => platform::copy_text(owner, &branch.name),
                    Target::Revisions { ids } => platform::copy_text(owner, &ids.join("\r\n")),
                    Target::Submodule(submodule) => platform::copy_text(owner, submodule.as_ref().map_or("", |submodule| &submodule.path)),
                    Target::FileList => Ok(()),
                    Target::Files { files, indices, .. } => {
                        if command == MergeTool {
                            crate::vcs::open_merge_tool(&repository, &keys, &files.status.changes[indices[0]].path)
                        }
                        else if matches!(command, Open | Reveal) {
                            let path = working_path(&repository, &files.status.changes[indices[0]].path);
                            platform::open_path(&path, command == Reveal)
                        }
                        else {
                            let paths = indices
                                .iter()
                                .map(|&index| {
                                    let path = &files.status.changes[index].path;
                                    if command == CopyFullPath {
                                    working_path(&repository, path).to_string_lossy().into_owned()
                                    }
                                    else {
                                        path.clone()
                                    }
                                })
                                .collect::<Vec<_>>()
                                .join("\r\n");
                            platform::copy_text(owner, &paths)
                        }
                    }
                };
                Reply::FileTool(
                    repository,
                    result.map(|()| match command {
                        MergeTool => "Merge tool closed.".into(),
                        SavePatch => format!("Saved the patch to {}.", patch_file.display()),
                        CopyPatch => "Copied the patch to the clipboard.".into(),
                        Open => "Opened file.".into(),
                        Reveal => "Located file in Explorer.".into(),
                        _ => "Copied to clipboard.".into(),
                    }),
                )
            });
        }
        self.controls();
    }
}

impl ContextSelection {
    fn patch_name(&self) -> String {
        let repository = self.repository.name();
        let subject = match &self.target {
            Target::Revisions { ids } if ids.len() == 1 => ids[0].chars().take(10).collect(),
            Target::Revisions { ids } => format!(
                "{}..{}",
                ids[ids.len() - 1].chars().take(10).collect::<String>(),
                ids[0].chars().take(10).collect::<String>()
            ),
            Target::Files { files, indices, .. } if indices.len() == 1 => {
                let path = Path::new(&files.status.changes[indices[0]].path);
                path.file_stem().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
            }
            _ => "changes".to_owned(),
        };
        format!("{repository}-{subject}.patch")
    }
}

fn working_path(repository: &Repository, path: &str) -> PathBuf {
    let mut full = repository.root.clone();
    full.extend(Path::new(path).components());
    full
}

fn validate_file_action(
    repository: &Repository,
    keys: &[PathBuf],
    changes: &[Change],
) -> Outcome<()> {
    let status = repository.kind.provider().status(repository, keys, false)?;
    let current: HashMap<_, _> = status
        .changes
        .iter()
        .map(|change| ((change.path.as_str(), change.area), change))
        .collect();
    if changes
        .iter()
        .any(|change| current.get(&(change.path.as_str(), change.area)).copied() != Some(change))
    {
        return Err("The selected paths have changed. Review the refreshed file list.".into());
    }
    Ok(())
}

impl Desktop {
    pub(super) fn answer_form(&mut self, mut request: ContextRequest, form: Form) {
        let mut settings = (*self.settings).clone();
        let value = match request.command {
            ContextCommand::Merge => {
                settings.branch.merge = MERGE_KINDS
                    .iter()
                    .find(|(_, label, _)| *label == form.text(MERGE_OPTION_FIELD))
                    .map_or(MergeKind::Default, |(kind, ..)| *kind);
                request.options.merge = settings.branch.merge;
                String::new()
            }
            ContextCommand::Create => {
                settings.branch.checkout = form.checked(1);
                settings.branch.autostash = form.checked(2);
                request.options = settings.branch;
                form.text(0).trim().to_owned()
            }
            ContextCommand::AddSubmodule => {
                request.addition = Some(Addition {
                    url: form.text(0).trim().to_owned(),
                    path: form.text(1).trim().to_owned(),
                    branch: form.text(2).trim().to_owned(),
                    update: form.checked(3),
                });
                String::new()
            }
            _ => form.text(0).trim().to_owned(),
        };
        if settings.branch != self.settings.branch {
            self.save_settings(settings, true);
        }
        self.run_context(request, value);
    }

    fn check_merge(&mut self, request: ContextRequest) {
        let Target::Branch { branch, current } = &request.selection.target else {
            return;
        };
        let view = self.views.get_mut(&request.selection.repository.root).unwrap();
        if view.file_task.is_some() {
            return;
        }
        view.file_task = Some("Checking the merge for conflicts");
        let form = Form {
            title: "Merge".into(),
            intro: "Merge a branch into the current branch".into(),
            confirm: "Merge",
            fields: vec![
                Field::Value { label: "Merge:", value: branch.name.clone() },
                Field::Value { label: "Into:", value: current.as_deref().unwrap_or("").trim_start_matches("refs/heads/").to_owned() },
                Field::Choice {
                    label: "&Option:",
                    options: MERGE_KINDS.iter().map(|(_, label, _)| (*label).to_owned()).collect(),
                    selected: MERGE_KINDS.iter().find(|(kind, ..)| *kind == request.options.merge).map_or("", |(_, label, _)| label).to_owned(),
                    filtered_by: None,
                    required: None,
                },
                Field::Note(String::new()),
            ],
        };
        let target = branch.target.clone();
        let repository = request.selection.repository.clone();
        let keys = request.selection.keys.clone();
        self.background(move || {
            let mut form = form;
            form.fields[MERGE_PREVIEW_FIELD] = Field::Note(branches::merge_preview(&repository, &keys, &target));
            Reply::MergeChecked(request, form)
        });
        self.controls();
    }

    pub(super) fn merge_checked(&mut self, request: ContextRequest, form: Form) {
        if let Some(view) = self.views.get_mut(&request.selection.repository.root) {
            view.file_task = None;
        }
        if self.active().as_ref() == Some(&request.selection.repository) {
            self.prompt(DialogTarget::Context(request), Prompt::Form(form));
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
            view.queued_switch = Some((request, name));
        }
    }

    pub(super) fn switch_blocked(&mut self, mut request: ContextRequest, value: String, error: String) {
        let repository = request.selection.repository.clone();
        let Some(action) = request.selection.action(request.command) else {
            return;
        };
        self.accept(Reply::Applied(repository.clone(), action, Err(error)));
        if self.dialog.is_some() || self.active().as_ref() != Some(&repository) {
            return;
        }
        request.options.autostash = true;
        let question = format!(
            "Your local changes in {} would be overwritten by switching branches.\n\nStash them, switch, and reapply them?",
            repository.name()
        );
        self.prompt(DialogTarget::StashAndRetry(request, value), Prompt::Confirm(question));
    }
}

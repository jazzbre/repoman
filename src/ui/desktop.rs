use super::browser::{Browser, Inspector, Page, Read, ReadResult};
use super::controls::*;
use super::platform::{self, FormattedDiff, Window};
use crate::settings::{Settings, SettingsStore, Workspace};
use crate::vcs::history::HISTORY_PAGE;
use crate::vcs::ProviderKind;
use crate::vcs::{
    Action, Area, Change, CommitSource, Outcome, ProviderFeatures, Repository, Snapshot,
};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

enum Reply {
    Loaded(Outcome<(SettingsStore, Settings)>),
    Saved(u64, Outcome<()>),
    Answered(Outcome<Option<String>>),
    DetailsClosed(Outcome<Option<String>>),
    KeysChecked(Vec<PathBuf>, Outcome<()>),
    Opened(Vec<Repository>, Vec<String>),
    Scanned(PathBuf, Outcome<Refresh>),
    Preview(PathBuf, u64, Change, Arc<FormattedDiff>),
    History(Repository, u64, Read, Outcome<ReadResult>),
    Applied(Repository, Action, Outcome<String>),
}

enum LibraryState {
    Loading,
    Available,
    Saving,
    LoadFailed(String),
    SaveFailed(String),
}

#[derive(Clone)]
enum KeyScope {
    Global,
    Workspace(String),
    Repository(PathBuf),
}

impl KeyScope {
    fn label(&self) -> String {
        match self {
            Self::Global => "global SSH keys".into(),
            Self::Workspace(name) => format!("SSH keys for workspace {name}"),
            Self::Repository(root) => format!("SSH keys for {}", repository_name(root)),
        }
    }

    fn applies_to(&self, settings: &Settings, root: &Path) -> bool {
        let workspace = settings.workspace();
        let inherited = settings
            .repository_ssh_keys
            .get(root)
            .is_none_or(Vec::is_empty);
        match self {
            Self::Global => inherited && workspace.ssh_keys.is_empty(),
            Self::Workspace(name) => inherited && &workspace.name == name,
            Self::Repository(target) => root == target,
        }
    }
}

enum DialogTarget {
    NewWorkspace,
    RenameWorkspace(String),
    RemoveWorkspace(String),
    RemoveRepository(String, PathBuf),
    OpenRepository(String),
    Keys(KeyScope),
    Close,
}

fn repository_name(root: &Path) -> String {
    root.file_name()
        .unwrap_or(root.as_os_str())
        .to_string_lossy()
        .into_owned()
}

struct Refresh {
    snapshot: Arc<Snapshot>,
    previous_rows: Vec<Option<usize>>,
    staged_count: usize,
    has_conflicts: bool,
}

impl Refresh {
    fn prepare(snapshot: Snapshot, previous: Option<&Snapshot>) -> Self {
        let previous_rows = previous
            .map(|previous| {
                let rows: HashMap<_, _> = snapshot
                    .changes
                    .iter()
                    .enumerate()
                    .map(|(index, change)| ((change.path.as_str(), change.area), index))
                    .collect();
                previous
                    .changes
                    .iter()
                    .map(|change| rows.get(&(change.path.as_str(), change.area)).copied())
                    .collect()
            })
            .unwrap_or_default();
        let staged_count = snapshot.groups[1].len();
        let has_conflicts = snapshot
            .changes
            .iter()
            .any(|change| change.area == Area::Blocked);
        Self {
            snapshot: Arc::new(snapshot),
            previous_rows,
            staged_count,
            has_conflicts,
        }
    }
}

#[derive(Clone, Copy)]
enum Operation {
    Ready,
    Scanning,
    Writing(Action),
}

struct RepositoryView {
    snapshot: Option<Arc<Snapshot>>,
    staged_count: usize,
    has_conflicts: bool,
    operation: Operation,
    selection: Vec<usize>,
    selected_areas: HashSet<Area>,
    generation: u64,
    reading_diff: Option<String>,
    cached_diff: Option<(Change, Arc<FormattedDiff>)>,
    draft: String,
    description: String,
    browser: Browser,
    history_keys: Vec<PathBuf>,
    notice: String,
    error: Option<String>,
}

impl Default for RepositoryView {
    fn default() -> Self {
        Self {
            snapshot: None,
            staged_count: 0,
            has_conflicts: false,
            operation: Operation::Ready,
            selection: Vec::new(),
            selected_areas: HashSet::new(),
            generation: 0,
            reading_diff: None,
            cached_diff: None,
            draft: String::new(),
            description: String::new(),
            browser: Browser::default(),
            history_keys: Vec::new(),
            notice: String::new(),
            error: None,
        }
    }
}

impl RepositoryView {
    fn selected(&self) -> impl Iterator<Item = &Change> {
        self.selection
            .iter()
            .filter_map(|index| self.snapshot.as_ref()?.changes.get(*index))
    }

    fn update(&mut self, refresh: Refresh) {
        let select_first = self.snapshot.is_none() || !self.selection.is_empty();
        self.selection.retain_mut(|index| {
            if let Some(new_index) = refresh.previous_rows[*index] {
                *index = new_index;
                return true;
            }
            false
        });
        self.selection.sort_unstable();
        if self.selection.is_empty() && !refresh.snapshot.changes.is_empty() && select_first {
            self.selection.push(0);
        }
        self.staged_count = refresh.staged_count;
        self.has_conflicts = refresh.has_conflicts;
        self.snapshot = Some(refresh.snapshot);
        self.update_selected_areas();
        self.cached_diff = None;
        self.generation += 1;
        self.error = None;
    }

    fn update_selected_areas(&mut self) {
        self.selected_areas.clear();
        if let Some(snapshot) = &self.snapshot {
            self.selected_areas.extend(
                self.selection
                    .iter()
                    .map(|index| snapshot.changes[*index].area),
            );
        }
    }

    fn allowed(&self, action: Action, features: ProviderFeatures) -> bool {
        if !matches!(self.operation, Operation::Ready) || self.error.is_some() {
            return false;
        }
        if self.snapshot.is_none() {
            return false;
        }
        let all_selected =
            |area| self.selected_areas.len() == 1 && self.selected_areas.contains(&area);
        match (features.commit_source, action) {
            (CommitSource::Index, Action::Stage) => {
                !self.selected_areas.is_empty()
                    && self
                        .selected_areas
                        .iter()
                        .all(|area| matches!(area, Area::Working | Area::Untracked))
            }
            (CommitSource::Index, Action::Unstage) => all_selected(Area::Staged),
            (CommitSource::Index, Action::Commit) => {
                !self.draft.trim().is_empty() && self.staged_count != 0 && !self.has_conflicts
            }
            (_, Action::Fetch) => features.fetch,
            (CommitSource::Selection, Action::Add) => all_selected(Area::Untracked),
            (CommitSource::Selection, Action::MarkDeleted) => all_selected(Area::Missing),
            (CommitSource::Selection, Action::Commit) => {
                !self.draft.trim().is_empty() && all_selected(Area::Versioned)
            }
            _ => false,
        }
    }

    fn prepare_action(&self, features: ProviderFeatures) -> Action {
        if features.commit_source == CommitSource::Index {
            Action::Stage
        }
        else if self
            .selected()
            .next()
            .is_some_and(|change| change.area == Area::Missing)
        {
            Action::MarkDeleted
        }
        else {
            Action::Add
        }
    }
}

struct RepositoryOpenRequest {
    workspace: String,
    folders: Arc<[PathBuf]>,
}

struct Desktop {
    window: Window,
    store: Option<Arc<SettingsStore>>,
    library_directory: PathBuf,
    library_state: LibraryState,
    settings: Arc<Settings>,
    settings_revision: u64,
    views: BTreeMap<PathBuf, RepositoryView>,
    sender: Sender<Reply>,
    receiver: Receiver<Reply>,
    repository_open_requests: VecDeque<RepositoryOpenRequest>,
    dialog: Option<DialogTarget>,
    details_open: bool,
    checking_keys: Option<KeyScope>,
    notice: String,
    status_text: String,
    status_details: String,
    closing: bool,
    exit: bool,
}

pub(super) fn run(window: Window, library_directory: PathBuf) {
    let (sender, receiver) = mpsc::channel();
    let mut desktop = Desktop {
        window,
        store: None,
        library_directory,
        library_state: LibraryState::Loading,
        settings: Arc::new(Settings::default()),
        settings_revision: 0,
        views: BTreeMap::new(),
        sender,
        receiver,
        repository_open_requests: VecDeque::new(),
        dialog: None,
        details_open: false,
        checking_keys: None,
        notice: String::new(),
        status_text: String::new(),
        status_details: String::new(),
        closing: false,
        exit: false,
    };
    desktop.load();
    desktop.window.show();
    while !desktop.exit {
        let Some(event) = desktop.window.next_event() else {
            break;
        };
        match event {
            Event::Close | Event::Command(EXIT) => desktop.request_close(),
            Event::Resize => desktop.window.layout(),
            Event::RenderReferences => desktop.window.render_reference_batch(),
            Event::RenderDiff => desktop.window.render_diff_batch(),
            Event::Selection(id) => desktop.selection_changed(id),
            Event::FoldersDropped(folders) => {
                if desktop.can_accept_repository_drops() {
                    let workspace = desktop.settings.workspace().name.clone();
                    desktop.open_repository_folders(workspace, folders);
                }
            }
            Event::Wake => {
                while let Ok(reply) = desktop.receiver.try_recv() {
                    desktop.accept(reply);
                }
            }
            Event::Command(id) if desktop.window.command_enabled(id) => {
                desktop.command(id);
            }
            Event::Command(_) => {}
        }
        if desktop.closing && !desktop.has_pending_writes() {
            desktop.request_close();
        }
        desktop.update_status();
    }
}

impl Desktop {
    fn active(&self) -> Option<Repository> {
        self.settings.workspace().active().cloned()
    }

    fn has_pending_writes(&self) -> bool {
        matches!(self.library_state, LibraryState::Saving)
            || self.checking_keys.is_some()
            || !self.repository_open_requests.is_empty()
            || self
                .views
                .values()
                .any(|view| matches!(view.operation, Operation::Writing(_)))
    }

    fn request_close(&mut self) {
        if self.dialog.is_some() {
            self.notice = "Finish or cancel the open dialog to close RepoMan.".into();
            return;
        }
        self.closing = self.has_pending_writes();
        if self.closing {
            self.window.accept_repository_drops(false);
            return;
        }
        let unsaved = matches!(self.library_state, LibraryState::SaveFailed(_));
        let drafts = self
            .views
            .values()
            .any(|view| !view.draft.is_empty() || !view.description.is_empty());
        if unsaved || drafts {
            let question = match (unsaved, drafts) {
                (true, true) => {
                    "Close RepoMan and discard unsaved workspace settings and message drafts?"
                }
                (true, false) => "Close RepoMan and discard unsaved workspace settings?",
                _ => "Discard your uncommitted message drafts and close RepoMan?",
            };
            self.prompt(DialogTarget::Close, Prompt::Confirm(question.into()));
        }
        else {
            self.exit = true;
        }
    }

    fn load(&mut self) {
        self.library_state = LibraryState::Loading;
        self.window.set_text(TITLE, "Workspace library");
        self.window.set_text(LOCATION, "");
        self.controls();
        self.update_status();
        let directory = self.library_directory.clone();
        self.background(move || Reply::Loaded(SettingsStore::open(directory)));
    }

    fn save(&mut self, settings: Settings) {
        self.settings = Arc::new(settings);
        self.settings_revision += 1;
        if !matches!(self.library_state, LibraryState::Saving) {
            self.start_save();
        }
    }

    fn start_save(&mut self) {
        let Some(store) = self.store.clone() else {
            return;
        };
        self.library_state = LibraryState::Saving;
        let revision = self.settings_revision;
        let settings = self.settings.clone();
        self.background(move || Reply::Saved(revision, store.save(&settings)));
    }

    fn prompt(&mut self, target: DialogTarget, prompt: Prompt) {
        if self.dialog.is_some() {
            return;
        }
        self.dialog = Some(target);
        self.controls();
        self.background(move || Reply::Answered(platform::ask(prompt)));
    }

    fn background(&self, work: impl FnOnce() -> Reply + Send + 'static) {
        let sender = self.sender.clone();
        let wake = self.window.waker();
        std::thread::spawn(move || {
            if sender.send(work()).is_ok() {
                wake();
            }
        });
    }

    fn can_accept_repository_drops(&self) -> bool {
        self.store.is_some()
            && self.dialog.is_none()
            && self.checking_keys.is_none()
            && !self.closing
    }

    fn open_repository_folders(&mut self, workspace: String, folders: Vec<PathBuf>) {
        let start_worker = self.repository_open_requests.is_empty();
        self.repository_open_requests.push_back(RepositoryOpenRequest {
            workspace,
            folders: folders.into(),
        });
        if start_worker {
            self.notice.clear();
            self.detect_next_repositories();
        }
        self.controls();
    }

    fn detect_next_repositories(&self) {
        let Some(request) = self.repository_open_requests.front() else {
            return;
        };
        let folders = request.folders.clone();
        self.background(move || {
            let mut repositories = Vec::new();
            let mut errors = Vec::new();
            for folder in folders.iter() {
                match Repository::detect(folder) {
                    Ok(repository) => repositories.push(repository),
                    Err(error) => {
                        errors.push(format!("Could not open {}. {error}", folder.display()));
                    }
                }
            }
            Reply::Opened(repositories, errors)
        });
    }

    fn add_repositories_to_workspace(&mut self, name: &str, repositories: Vec<Repository>) {
        let Some(last_repository) = repositories.last() else {
            return;
        };
        let mut settings = (*self.settings).clone();
        let Some(workspace) = settings
            .workspaces
            .iter_mut()
            .find(|workspace| workspace.name == name)
        else {
            return;
        };
        let selection_changed = workspace.active_repository.as_ref() != Some(&last_repository.root);
        workspace.active_repository = Some(last_repository.root.clone());
        let previous_count = workspace.repositories.len();
        for repository in repositories {
            if !workspace.repositories.contains(&repository) {
                workspace.repositories.push(repository);
            }
        }
        if !selection_changed && previous_count == workspace.repositories.len() {
            return;
        }
        self.save(settings);
        if self.settings.workspace().name == name {
            self.navigation();
            if selection_changed {
                self.activate();
            }
        }
    }

    fn navigation(&self) {
        let workspace = self.settings.workspace();
        self.window.items(
            WORKSPACE,
            self.settings
                .workspaces
                .iter()
                .map(|workspace| workspace.name.clone()),
            Some(self.settings.active_workspace),
        );
        self.window.items(
            REPOSITORIES,
            workspace.repositories.iter().map(Repository::name),
            workspace.repositories.iter().position(|repository| {
                Some(&repository.root) == workspace.active_repository.as_ref()
            }),
        );
    }

    fn activate(&mut self) {
        if let Some(repository) = self.active() {
            let view = self.views.entry(repository.root.clone()).or_default();
            self.window.set_text(MESSAGE, &view.draft);
            self.window.set_text(DESCRIPTION, &view.description);
            self.window.set_text(TITLE, &repository.name());
            self.window.set_text(LOCATION, repository.kind.name());
            self.window
                .visible(FETCH, repository.kind.provider().features().fetch);
            self.window.visible(
                UNSTAGE,
                repository.kind.provider().features().commit_source == CommitSource::Index,
            );
            self.window
                .show_snapshot(view.snapshot.clone(), &view.selection);
            self.update_browser();
            self.update_preview();
            self.scan(repository);
        }
        else {
            self.window
                .display_browser(&Browser::default(), true, "Repositories");
            self.window.set_text(DESCRIPTION, "");
            self.window.set_text(LOCAL_PAGE, "Local Changes");
            self.window.set_text(TITLE, &self.settings.workspace().name);
            self.window
                .set_text(LOCATION, "Add a local repository to get started.");
            self.window.set_text(MESSAGE, "");
            self.window.set_text(DIFF_LABEL, "Diff");
            self.window.set_text(CHANGES_LABEL, "Changes");
            self.window.set_text(PREPARE, "Stage");
            self.window.set_text(COMMIT, "Commit");
            self.window.visible(FETCH, false);
            self.window.visible(UNSTAGE, false);
            self.window.show_snapshot(None, &[]);
            self.window.preview("");
        }
        self.controls();
    }

    fn controls(&self) {
        let loaded = self.store.is_some();
        let can_edit = loaded && self.dialog.is_none() && self.checking_keys.is_none();
        let idle_opener = self.repository_open_requests.is_empty();
        let stable_workspaces = idle_opener && self.checking_keys.is_none();
        self.window.accept_repository_drops(self.can_accept_repository_drops());
        self.window.enable(WORKSPACE, loaded);
        self.window.enable(REPOSITORIES, loaded);
        self.window
            .enable(ADD_REPO, can_edit && idle_opener);
        self.window
            .menu_enabled(OPEN_REPOSITORY, can_edit && idle_opener);
        self.window.menu_enabled(NEW_WORKSPACE, can_edit);
        self.window
            .menu_enabled(RENAME_WORKSPACE, can_edit && stable_workspaces);
        self.window.menu_enabled(
            REMOVE_WORKSPACE,
            can_edit && stable_workspaces && self.settings.workspaces.len() > 1,
        );
        self.window.menu_enabled(GLOBAL_KEYS, can_edit);
        self.window.menu_enabled(WORKSPACE_KEYS, can_edit);
        self.window.menu_enabled(
            RETRY_SETTINGS,
            matches!(
                self.library_state,
                LibraryState::SaveFailed(_) | LibraryState::LoadFailed(_)
            ),
        );
        let active = self.active();
        let browsing = active
            .as_ref()
            .and_then(|repository| self.views.get(&repository.root))
            .is_some_and(|view| !matches!(view.operation, Operation::Writing(_)));
        for id in [
            MESSAGE,
            CHANGES,
            DIFF,
            DESCRIPTION,
            STAGED,
            LOCAL_PAGE,
            HISTORY_PAGE_BUTTON,
            REF_FILTER,
            REFS,
            SPLIT_OLD,
            SPLIT_NEW,
            DIFF_MODE,
            HISTORY_LIST,
            TAB_COMMIT,
            TAB_CHANGES,
            TAB_TREE,
            REVISION_FILES,
            LOAD_MORE,
            REVISION_SUMMARY,
            SIDEBAR_DIVIDER,
            FILES_DIVIDER,
            INSPECTOR_DIVIDER,
            STAGING_DIVIDER,
        ] {
            self.window.enable(id, browsing);
        }
        let Some(repository) = active else {
            for id in [REFRESH, FETCH, PREPARE, UNSTAGE, COMMIT] {
                self.window.enable(id, false);
            }
            for id in [
                MENU_REFRESH,
                SELECT_ALL_CHANGES,
                REMOVE_REPOSITORY,
                REPOSITORY_KEYS,
            ] {
                self.window.menu_enabled(id, false);
            }
            return;
        };
        let view = &self.views[&repository.root];
        let ready = matches!(view.operation, Operation::Ready);
        self.window.enable(REFRESH, ready);
        self.window.menu_enabled(MENU_REFRESH, ready);
        self.window.menu_enabled(
            SELECT_ALL_CHANGES,
            browsing && view.browser.page == Page::Local,
        );
        self.window
            .menu_enabled(REMOVE_REPOSITORY, can_edit && browsing);
        self.window
            .menu_enabled(REPOSITORY_KEYS, can_edit && browsing);
        let prepare = view.prepare_action(repository.kind.provider().features());
        self.window.set_text(
            PREPARE,
            match prepare {
                Action::Stage => "Stage",
                Action::MarkDeleted => "Mark deleted",
                _ => "Add",
            },
        );
        for (id, action) in [
            (PREPARE, prepare),
            (UNSTAGE, Action::Unstage),
            (FETCH, Action::Fetch),
            (COMMIT, Action::Commit),
        ] {
            self.window.enable(
                id,
                view.allowed(action, repository.kind.provider().features())
                    && !self.waiting_for_keys(&repository, action),
            );
        }
        let count = view
            .snapshot
            .as_ref()
            .map_or(0, |snapshot| snapshot.changes.len());
        self.window
            .set_text(LOCAL_PAGE, &format!("Local Changes ({count})"));
        let group = if repository.kind == ProviderKind::Git {
            "Unstaged"
        }
        else {
            "Working copy"
        };
        self.window.set_text(
            CHANGES_LABEL,
            &format!("{group} ({})", count - view.staged_count),
        );
        self.window
            .set_text(STAGED_LABEL, &format!("Staged ({})", view.staged_count));
        if let Some(snapshot) = &view.snapshot {
            let reference = snapshot
                .reference
                .split("...")
                .next()
                .unwrap_or(&snapshot.reference);
            self.window.set_text(LOCATION, reference);
        }
        let commit = if repository.kind.provider().features().commit_source == CommitSource::Index {
            format!("Commit staged ({})", view.staged_count)
        }
        else {
            format!("Commit selected ({})", view.selection.len())
        };
        self.window.set_text(COMMIT, &commit);
    }

    fn waiting_for_keys(&self, repository: &Repository, action: Action) -> bool {
        let network = action == Action::Fetch
            || (action == Action::Commit
                && repository.kind.provider().features().commit_source == CommitSource::Selection);
        let pending = self.checking_keys.as_ref().or(match &self.dialog {
            Some(DialogTarget::Keys(scope)) => Some(scope),
            _ => None,
        });
        network && pending.is_some_and(|scope| scope.applies_to(&self.settings, &repository.root))
    }

    fn update_status(&mut self) {
        let mut lines = Vec::new();
        if self.closing {
            lines.push("Finishing pending work before closing…".into());
        }
        for (root, view) in &self.views {
            if let Operation::Writing(action) = view.operation {
                let separator = if action == Action::Fetch {
                    " "
                }
                else {
                    " in "
                };
                lines.push(format!(
                    "{}{separator}{}…",
                    action.progress(),
                    repository_name(root)
                ));
            }
        }
        if let Some(request) = self.repository_open_requests.front() {
            let folders = match request.folders.as_ref() {
                [folder] => folder.display().to_string(),
                folders => format!("{} folders", folders.len()),
            };
            lines.push(format!("Opening {folders} in {}…", request.workspace));
        }
        if let Some(scope) = &self.checking_keys {
            lines.push(format!("Checking {}…", scope.label()));
        }
        for (root, view) in &self.views {
            if matches!(view.operation, Operation::Scanning) {
                lines.push(format!("Refreshing {}…", repository_name(root)));
            }
            if let Some(read) = &view.browser.busy {
                lines.push(format!("{} for {}…", read.label(), repository_name(root)));
            }
            if let Some(path) = &view.reading_diff {
                lines.push(format!(
                    "Loading diff for {} — {}…",
                    repository_name(root),
                    path
                ));
            }
        }
        if self.window.rendering_references() {
            lines.push("Displaying repository references…".into());
        }
        if self.window.rendering_diff() {
            if let Some(repository) = self.active() {
                lines.push(format!("Displaying diff for {}…", repository.name()));
            }
        }
        match &self.library_state {
            LibraryState::Loading => lines.push("Loading workspace settings…".into()),
            LibraryState::Saving => lines.push("Saving workspace settings…".into()),
            LibraryState::SaveFailed(error) => lines.push(format!("Workspace settings are unsaved. Choose Workspace > Retry workspace settings.\n{error}")),
            LibraryState::LoadFailed(error) => lines.push(format!("Could not load workspace settings. Choose Workspace > Retry workspace settings.\n{error}")),
            LibraryState::Available => {}
        }
        if let Some(dialog) = &self.dialog {
            let description = match dialog {
                DialogTarget::OpenRepository(_) => "Choosing a repository folder",
                DialogTarget::Keys(_) => "Editing SSH keys",
                DialogTarget::NewWorkspace | DialogTarget::RenameWorkspace(_) => {
                    "Editing a workspace name"
                }
                DialogTarget::RemoveRepository(..)
                | DialogTarget::RemoveWorkspace(_)
                | DialogTarget::Close => "Waiting for confirmation",
            };
            lines.push(description.into());
        }
        if lines.is_empty() {
            if let Some(repository) = self.active() {
                let view = &self.views[&repository.root];
                let reference = view
                    .snapshot
                    .as_ref()
                    .map_or("", |snapshot| snapshot.reference.as_str());
                let message = view
                    .error
                    .as_ref()
                    .or(view.browser.error.as_ref())
                    .unwrap_or(&view.notice);
                lines.push(format!(
                    "Ready · {} · {} {reference}",
                    repository.name(),
                    repository.kind.name()
                ));
                if !message.is_empty() {
                    lines.push(message.to_owned());
                }
            }
            else {
                lines.push("Add a repository to get started.".into());
            }
        }
        if !self.notice.is_empty() {
            lines.push(self.notice.clone());
        }
        self.status_details = lines.join("\n\n");
        let text = lines
            .iter()
            .filter_map(|line| line.lines().next())
            .collect::<Vec<_>>()
            .join("   |   ");
        if text != self.status_text {
            self.window.status(&text);
            self.status_text = text;
        }
    }

    fn scan(&mut self, repository: Repository) {
        let view = self.views.entry(repository.root.clone()).or_default();
        if !matches!(view.operation, Operation::Ready) {
            return;
        }
        view.operation = Operation::Scanning;
        let previous = view.snapshot.clone();
        let keys = self.settings.effective_keys(&repository.root).to_owned();
        self.background(move || {
            let result = repository.kind.provider().status(&repository, &keys);
            Reply::Scanned(
                repository.root,
                result.map(|snapshot| Refresh::prepare(snapshot, previous.as_deref())),
            )
        });
        self.controls();
    }

    fn update_browser(&mut self) {
        let Some(repository) = self.active() else {
            return;
        };
        let view = self.views.get_mut(&repository.root).unwrap();
        let browser = &mut view.browser;
        let keys = self.settings.effective_keys(&repository.root);
        if repository.kind == ProviderKind::Svn && keys != view.history_keys {
            view.history_keys = keys.to_owned();
            browser.reload_history();
        }
        let pending = if browser.busy.is_none() && !matches!(view.operation, Operation::Writing(_))
        {
            browser.wanted(repository.kind).map(|read| {
                let reader = browser.reader(read.clone(), repository.clone(), keys.to_owned());
                browser.busy = Some(read.clone());
                (browser.generation, read, reader)
            })
        }
        else {
            None
        };
        self.window.display_browser(
            browser,
            repository.kind == ProviderKind::Git,
            &repository.name(),
        );
        if let Some((generation, read, reader)) = pending {
            self.background(move || Reply::History(repository, generation, read, reader()));
        }
    }

    fn selection_changed(&mut self, id: i32) {
        let Some(repository) = self.active() else {
            return;
        };
        let view = self.views.get_mut(&repository.root).unwrap();
        if matches!(view.operation, Operation::Writing(_)) {
            return;
        }
        match (view.browser.page, id) {
            (Page::Local, CHANGES | STAGED) => {
                self.window.selection_changed(id);
                self.sync_selection();
            }
            (Page::History, HISTORY_LIST) => {
                let selected = self.window.revision_selection();
                if selected != view.browser.revision {
                    view.browser.select_revision(selected);
                    self.update_browser();
                }
            }
            (Page::History, REVISION_FILES) => {
                let selected = self.window.file_selection();
                if selected != view.browser.file {
                    view.browser.select_file(selected);
                    self.update_browser();
                }
            }
            _ => {}
        }
    }

    fn navigate_browser(&mut self, id: i32) {
        let Some(repository) = self.active() else {
            return;
        };
        let view = self.views.get_mut(&repository.root).unwrap();
        let browser = &mut view.browser;
        match id {
            LOCAL_PAGE => browser.page = Page::Local,
            HISTORY_PAGE_BUTTON | REFS => {
                let reference = if id == REFS {
                    let Some(reference) = self.window.reference_selection() else {
                        return;
                    };
                    Some(reference)
                }
                else {
                    None
                };
                if reference != browser.reference {
                    browser.reference = reference;
                    browser.limit = HISTORY_PAGE;
                    browser.refresh();
                }
                browser.page = Page::History;
            }
            TAB_COMMIT => browser.select_tab(Inspector::Commit),
            TAB_CHANGES => browser.select_tab(Inspector::Changes),
            TAB_TREE => browser.select_tab(Inspector::Tree),
            LOAD_MORE => {
                browser.limit += HISTORY_PAGE;
                browser.reload_history();
            }
            FILE_OPEN => {
                let Some(node) = browser
                    .file
                    .and_then(|index| browser.files.as_ref()?.nodes.get(index))
                else {
                    return;
                };
                if browser.tab == Inspector::Tree && node.directory {
                    if !browser.expanded.remove(&node.file.path) {
                        browser.expanded.insert(node.file.path.clone());
                    }
                }
                else if browser.tab == Inspector::Commit {
                    browser.select_tab(Inspector::Changes);
                }
            }
            DIFF_MODE => self.window.switch_diff_mode(),
            _ => {}
        }
        self.update_browser();
        self.update_preview();
        self.controls();
    }

    fn sync_selection(&mut self) {
        let Some(repository) = self.active() else {
            return;
        };
        if self.views[&repository.root].browser.page != Page::Local {
            return;
        }
        let selected = self.window.selected();
        let view = self.views.get_mut(&repository.root).unwrap();
        if matches!(view.operation, Operation::Writing(_)) || view.selection == selected {
            return;
        }
        view.selection = selected;
        view.update_selected_areas();
        self.controls();
        self.update_preview();
    }

    fn update_preview(&mut self) {
        let Some(repository) = self.active() else {
            return;
        };
        let view = self.views.get_mut(&repository.root).unwrap();
        if view.browser.page != Page::Local {
            return;
        }
        if let Some(error) = &view.error {
            self.window.set_text(DIFF_LABEL, "Repository status");
            self.window.preview(error);
            return;
        }
        let Some(change) = view.selected().next().cloned() else {
            self.window.set_text(DIFF_LABEL, "Diff");
            self.window.preview("");
            return;
        };
        self.window.set_text(
            DIFF_LABEL,
            &format!("{}   ·   {}", change.area.label(), change.path),
        );
        if let Some((cached_change, text)) = &view.cached_diff {
            if cached_change == &change {
                self.window.show_diff(text.clone());
                return;
            }
        }
        if matches!(view.operation, Operation::Writing(_)) {
            self.window
                .preview("The diff will refresh when the operation finishes.");
            return;
        }
        self.window.preview("Loading diff…");
        if view.reading_diff.is_some() {
            return;
        }
        view.reading_diff = Some(change.path.clone());
        let generation = view.generation;
        let keys = self.settings.effective_keys(&repository.root).to_owned();
        self.background(move || {
            let result = repository.kind.provider().diff(&repository, &keys, &change);
            Reply::Preview(
                repository.root,
                generation,
                change,
                Arc::new(FormattedDiff::new(&result.unwrap_or_else(|error| error))),
            )
        });
    }

    fn command(&mut self, id: i32) {
        if !matches!(id, STATUS | MESSAGE | DESCRIPTION | REF_FILTER) {
            self.notice.clear();
            self.closing = false;
        }
        match id {
            WORKSPACE | REPOSITORIES => {
                let Some(index) = self.window.index(id) else {
                    return;
                };
                let mut settings = (*self.settings).clone();
                if id == WORKSPACE {
                    if settings.active_workspace == index {
                        return;
                    }
                    settings.active_workspace = index;
                }
                else {
                    let workspace = settings.workspace_mut();
                    let Some(repository) = workspace.repositories.get(index) else {
                        return;
                    };
                    if workspace.active_repository.as_ref() == Some(&repository.root) {
                        return;
                    }
                    workspace.active_repository = Some(repository.root.clone());
                }
                self.save(settings);
                self.navigation();
                self.activate();
            }
            ADD_REPO | OPEN_REPOSITORY => self.prompt(
                DialogTarget::OpenRepository(self.settings.workspace().name.clone()),
                Prompt::Folder,
            ),
            NEW_WORKSPACE | RENAME_WORKSPACE | REMOVE_WORKSPACE | REMOVE_REPOSITORY => {
                self.edit_library(id)
            }
            GLOBAL_KEYS | WORKSPACE_KEYS | REPOSITORY_KEYS => {
                let scope = match id {
                    GLOBAL_KEYS => KeyScope::Global,
                    WORKSPACE_KEYS => KeyScope::Workspace(self.settings.workspace().name.clone()),
                    _ => {
                        let Some(repository) = self.active() else {
                            return;
                        };
                        KeyScope::Repository(repository.root)
                    }
                };
                self.edit_keys(scope, None);
            }
            LOCAL_PAGE | HISTORY_PAGE_BUTTON | REFS | REF_FILTER | TAB_COMMIT | TAB_CHANGES
            | TAB_TREE | FILE_OPEN | LOAD_MORE | DIFF_MODE => self.navigate_browser(id),
            RETRY_SETTINGS => match self.library_state {
                LibraryState::LoadFailed(_) => self.load(),
                LibraryState::SaveFailed(_) => {
                    self.start_save();
                    self.controls();
                }
                _ => {}
            },
            STATUS if !self.details_open => {
                self.details_open = true;
                let details = self.status_details.clone();
                self.background(move || {
                    Reply::DetailsClosed(platform::ask(Prompt::Details(details)))
                });
            }
            REFRESH | MENU_REFRESH => {
                if let Some(repository) = self.active() {
                    self.views
                        .get_mut(&repository.root)
                        .unwrap()
                        .browser
                        .reload_history();
                    self.scan(repository);
                    self.update_browser();
                }
            }
            SELECT_ALL_CHANGES => {
                self.window.select_all_changes();
                self.sync_selection();
            }
            MESSAGE | DESCRIPTION => {
                if let Some(repository) = self.active() {
                    let view = self.views.get_mut(&repository.root).unwrap();
                    view.draft = self.window.text(MESSAGE);
                    view.description = self.window.text(DESCRIPTION);
                    self.controls();
                }
            }
            PREPARE | UNSTAGE | COMMIT | FETCH => self.apply(id),
            _ => {}
        }
    }

    fn edit_library(&mut self, id: i32) {
        let workspace = self.settings.workspace();
        let name = workspace.name.clone();
        let (target, prompt) = match id {
            NEW_WORKSPACE => (
                DialogTarget::NewWorkspace,
                Prompt::Input {
                    title: "New workspace".into(),
                    description: None,
                    initial: String::new(),
                },
            ),
            RENAME_WORKSPACE => (
                DialogTarget::RenameWorkspace(name.clone()),
                Prompt::Input {
                    title: "Rename workspace".into(),
                    description: None,
                    initial: name,
                },
            ),
            REMOVE_WORKSPACE => (
                DialogTarget::RemoveWorkspace(name.clone()),
                Prompt::Confirm(format!(
                    "Remove the workspace “{name}” from RepoMan? Files on disk are kept."
                )),
            ),
            REMOVE_REPOSITORY => {
                let Some(repository) = workspace.active() else {
                    return;
                };
                (
                    DialogTarget::RemoveRepository(name, repository.root.clone()),
                    Prompt::Confirm(format!(
                        "Remove “{}” from this workspace? Files on disk are kept.",
                        repository.name()
                    )),
                )
            }
            _ => return,
        };
        self.prompt(target, prompt);
    }

    fn edit_keys(&mut self, scope: KeyScope, correction: Option<(String, Vec<PathBuf>)>) {
        let workspace = self.settings.workspace();
        let (title, hint, keys): (String, String, &[PathBuf]) = match &scope {
            KeyScope::Global => (
                "Global SSH keys".into(),
                "Leave empty to use your SSH client's configuration.".into(),
                &self.settings.ssh_keys,
            ),
            KeyScope::Workspace(name) => {
                let Some(target) = self
                    .settings
                    .workspaces
                    .iter()
                    .find(|workspace| &workspace.name == name)
                else {
                    return;
                };
                (
                    format!("Workspace SSH keys — {name}"),
                    format!(
                        "Leave empty to inherit global settings ({} configured keys).",
                        self.settings.ssh_keys.len()
                    ),
                    &target.ssh_keys,
                )
            }
            KeyScope::Repository(root) => {
                let source = if workspace.ssh_keys.is_empty() {
                    "global settings".to_owned()
                }
                else {
                    format!("workspace “{}”", workspace.name)
                };
                (
                    format!("Repository SSH keys — {}", repository_name(root)),
                    format!("Applies in every workspace. Leave empty to inherit {source} here."),
                    self.settings
                        .repository_ssh_keys
                        .get(root)
                        .map_or(&[], Vec::as_slice),
                )
            }
        };
        let (description, keys) = correction
            .as_ref()
            .map_or((hint.as_str(), keys), |(error, keys)| {
                (error.as_str(), keys.as_slice())
            });
        let initial = keys
            .iter()
            .map(|key| key.to_string_lossy())
            .collect::<Vec<_>>()
            .join("\r\n");
        self.prompt(
            DialogTarget::Keys(scope),
            Prompt::Input {
                title,
                description: Some(description.into()),
                initial,
            },
        );
    }

    fn answered(&mut self, target: DialogTarget, value: String) {
        let mut settings = (*self.settings).clone();
        match target {
            DialogTarget::OpenRepository(workspace) => {
                let folder = PathBuf::from(value.trim().trim_matches('"'));
                self.open_repository_folders(workspace, vec![folder]);
                return;
            }
            DialogTarget::Keys(scope) => {
                self.checking_keys = Some(scope);
                self.background(move || {
                    let keys: Vec<PathBuf> = value
                        .lines()
                        .map(str::trim)
                        .filter(|line| !line.is_empty())
                        .map(PathBuf::from)
                        .collect();
                    let result = validate_keys(&keys);
                    Reply::KeysChecked(keys, result)
                });
                return;
            }
            DialogTarget::Close => {
                self.closing = self.has_pending_writes();
                self.exit = !self.closing;
                return;
            }
            DialogTarget::NewWorkspace | DialogTarget::RenameWorkspace(_) => {
                let new_name = value.trim().to_owned();
                let original = match &target {
                    DialogTarget::RenameWorkspace(name) => Some(name),
                    _ => None,
                };
                if settings.workspaces.iter().any(|workspace| {
                    Some(&workspace.name) != original
                        && workspace.name.eq_ignore_ascii_case(&new_name)
                }) {
                    self.notice = format!("A workspace named “{new_name}” already exists.");
                    return;
                }
                if let Some(name) = original {
                    if let Some(workspace) = settings
                        .workspaces
                        .iter_mut()
                        .find(|workspace| &workspace.name == name)
                    {
                        workspace.name = new_name;
                    }
                }
                else {
                    settings.workspaces.push(Workspace::new(new_name));
                    settings.active_workspace = settings.workspaces.len() - 1;
                }
            }
            DialogTarget::RemoveWorkspace(name) => {
                let Some(index) = settings
                    .workspaces
                    .iter()
                    .position(|workspace| workspace.name == name)
                else {
                    return;
                };
                if settings.workspaces.len() == 1 {
                    return;
                }
                settings.workspaces.remove(index);
                if settings.active_workspace > index {
                    settings.active_workspace -= 1;
                }
                settings.active_workspace =
                    settings.active_workspace.min(settings.workspaces.len() - 1);
            }
            DialogTarget::RemoveRepository(name, root) => {
                if self
                    .views
                    .get(&root)
                    .is_some_and(|view| matches!(view.operation, Operation::Writing(_)))
                {
                    self.notice = format!(
                        "Finish the operation in {} before removing it.",
                        repository_name(&root)
                    );
                    return;
                }
                let Some(workspace) = settings
                    .workspaces
                    .iter_mut()
                    .find(|workspace| workspace.name == name)
                else {
                    return;
                };
                workspace
                    .repositories
                    .retain(|repository| repository.root != root);
                if workspace.active_repository.as_ref() == Some(&root) {
                    workspace.active_repository = workspace
                        .repositories
                        .first()
                        .map(|repository| repository.root.clone());
                }
            }
        }
        self.save(settings);
        self.navigation();
        self.activate();
    }

    fn apply(&mut self, id: i32) {
        self.sync_selection();
        let Some(repository) = self.active() else {
            return;
        };
        let features = repository.kind.provider().features();
        let action = match id {
            PREPARE => self.views[&repository.root].prepare_action(features),
            UNSTAGE => Action::Unstage,
            FETCH => Action::Fetch,
            COMMIT => Action::Commit,
            _ => return,
        };
        if self.waiting_for_keys(&repository, action) {
            return;
        }
        let view = self.views.get_mut(&repository.root).unwrap();
        view.draft = self.window.text(MESSAGE);
        if !view.allowed(action, features) {
            return;
        }
        let snapshot = view.snapshot.clone().unwrap();
        let selection = if action == Action::Fetch
            || (action == Action::Commit && features.commit_source == CommitSource::Index)
        {
            Vec::new()
        }
        else {
            view.selection.clone()
        };
        let temporary_directory = self.store.as_ref().unwrap().temporary_directory();
        let message = if view.description.trim().is_empty() {
            view.draft.clone()
        }
        else {
            format!(
                "{}\n\n{}",
                view.draft.trim_end(),
                view.description.trim_end()
            )
        };
        view.operation = Operation::Writing(action);
        let keys = self.settings.effective_keys(&repository.root).to_owned();
        self.background(move || {
            let changes: Vec<_> = selection
                .iter()
                .map(|index| snapshot.changes[*index].clone())
                .collect();
            let result = repository.kind.provider().apply(
                &repository,
                &keys,
                action,
                &changes,
                &message,
                &temporary_directory,
            );
            Reply::Applied(repository, action, result)
        });
        self.controls();
    }

    fn accept(&mut self, reply: Reply) {
        let active = self.settings.workspace().active_repository.clone();
        match reply {
            Reply::Loaded(result) => {
                match result {
                    Ok((store, settings)) => {
                        self.store = Some(Arc::new(store));
                        self.settings = Arc::new(settings);
                        self.library_state = LibraryState::Available;
                        self.navigation();
                        self.activate();
                    }
                    Err(error) => {
                        self.library_state = LibraryState::LoadFailed(error);
                        self.window
                            .set_text(LOCATION, "Choose Workspace > Retry workspace settings.");
                    }
                }
                self.controls();
            }
            Reply::Saved(revision, result) => {
                if revision != self.settings_revision {
                    self.start_save();
                }
                else {
                    self.library_state = match result {
                        Ok(()) => LibraryState::Available,
                        Err(error) => {
                            self.closing = false;
                            LibraryState::SaveFailed(error)
                        }
                    };
                }
                self.controls();
            }
            Reply::DetailsClosed(result) => {
                self.details_open = false;
                if let Err(error) = result {
                    self.notice = error;
                }
            }
            Reply::Answered(result) => {
                let Some(target) = self.dialog.take() else {
                    return;
                };
                match result {
                    Ok(Some(value)) => self.answered(target, value),
                    Err(error) => self.notice = error,
                    Ok(None) => {}
                }
                self.controls();
            }
            Reply::KeysChecked(keys, result) => {
                let Some(scope) = self.checking_keys.take() else {
                    return;
                };
                match result {
                    Ok(()) => {
                        let mut settings = (*self.settings).clone();
                        match scope {
                            KeyScope::Global => settings.ssh_keys = keys,
                            KeyScope::Workspace(name) => {
                                if let Some(workspace) = settings
                                    .workspaces
                                    .iter_mut()
                                    .find(|workspace| workspace.name == name)
                                {
                                    workspace.ssh_keys = keys;
                                }
                            }
                            KeyScope::Repository(root) => {
                                if keys.is_empty() {
                                    settings.repository_ssh_keys.remove(&root);
                                }
                                else {
                                    settings.repository_ssh_keys.insert(root, keys);
                                }
                            }
                        }
                        self.save(settings);
                        self.update_browser();
                    }
                    Err(error) => {
                        self.edit_keys(scope, Some((error, keys)));
                    }
                }
                self.controls();
            }
            Reply::Opened(repositories, errors) => {
                if let Some(request) = self.repository_open_requests.pop_front() {
                    self.add_repositories_to_workspace(&request.workspace, repositories);
                }
                if !errors.is_empty() {
                    self.notice = errors.join("\n");
                }
                self.detect_next_repositories();
                self.controls();
            }
            Reply::Scanned(root, result) => {
                let view = self.views.get_mut(&root).unwrap();
                view.operation = Operation::Ready;
                match result {
                    Ok(snapshot) => view.update(snapshot),
                    Err(error) => {
                        view.error = Some(error);
                        view.snapshot = None;
                        view.staged_count = 0;
                        view.selection.clear();
                        view.selected_areas.clear();
                        view.generation += 1;
                    }
                }
                if active.as_ref() == Some(&root) {
                    self.window
                        .show_snapshot(view.snapshot.clone(), &view.selection);
                    self.controls();
                    self.update_preview();
                }
            }
            Reply::History(repository, generation, read, result) => {
                let browser = &mut self.views.get_mut(&repository.root).unwrap().browser;
                browser.busy = None;
                if generation == browser.generation
                    && browser.wanted(repository.kind).as_ref() == Some(&read)
                {
                    browser.accept(result);
                }
                if active.as_ref() == Some(&repository.root) {
                    self.update_browser();
                }
            }
            Reply::Preview(root, generation, change, result) => {
                let view = self.views.get_mut(&root).unwrap();
                view.reading_diff = None;
                if view.generation == generation {
                    view.cached_diff = Some((change, result));
                }
                if active.as_ref() == Some(&root) {
                    self.update_preview();
                }
            }
            Reply::Applied(repository, action, result) => {
                let view = self.views.get_mut(&repository.root).unwrap();
                view.operation = Operation::Ready;
                match result {
                    Ok(message) => {
                        view.notice = message;
                        if action == Action::Commit {
                            view.draft.clear();
                            view.description.clear();
                            if active.as_ref() == Some(&repository.root) {
                                self.window.set_text(MESSAGE, "");
                                self.window.set_text(DESCRIPTION, "");
                            }
                        }
                    }
                    Err(error) => {
                        view.notice = format!(
                            "{} failed in {}. {error}",
                            action.progress(),
                            repository.name()
                        );
                        if active.as_ref() != Some(&repository.root) {
                            self.notice = view.notice.clone();
                        }
                    }
                }
                if matches!(action, Action::Commit | Action::Fetch) {
                    view.browser.reload_history();
                }
                let refresh_browser = active.as_ref() == Some(&repository.root);
                self.scan(repository);
                if refresh_browser {
                    self.update_browser();
                }
            }
        }
    }
}

fn validate_keys(keys: &[PathBuf]) -> Outcome<()> {
    for key in keys {
        if !key.is_absolute() || !key.is_file() {
            return Err(format!(
                "Choose an existing SSH key file with an absolute path. {}",
                key.display()
            ));
        }
    }
    Ok(())
}

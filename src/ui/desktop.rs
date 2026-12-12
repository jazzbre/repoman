use super::browser::{Browser, Comparison, Inspector, Page, Read, ReadResult};
use super::controls::*;
use super::conflicts::{self, Pick};
use super::working_files::{CollapsedFolders, WorkingFiles};
use super::platform::{self, FormattedDiff, Window};
use crate::settings::{Appearance, ColorScheme, FileListOptions, FileSort, FontChoice, LoadedSettings, PullOptions, SearchBox, SessionLayout, Settings, SettingsStore, Workspace, RECENT_SEARCH_LIMIT};
use crate::vcs::branches::PullRequest;
use crate::vcs::history::{HistoryScope, HISTORY_PAGE, SEARCH_RANGES};
use crate::vcs::bisect::BisectMark;
use crate::vcs::lfs::{LfsAction, LfsLock};
use crate::vcs::branches::BranchAction;
use crate::vcs::remotes::RemoteAction;
use crate::vcs::stashes::StashAction;
use crate::vcs::submodules::SubmoduleAction;
use crate::vcs::ProviderKind;
use crate::vcs::{SequenceKind, SequenceStep};
use crate::vcs::{
    Action, Area, Change, CommitSource, Outcome, ProviderFeatures, RemoteCheckout, Repository, Snapshot,
    UntrustedFolder,
};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
#[path = "context.rs"]
mod context;
#[path = "commit_area.rs"]
mod commit_area;
use context::{ContextSelection, ContextRequest};

enum Reply {
    Unlock(crate::ssh::Unlock),
    RememberedKeys(Outcome<Vec<PathBuf>>),
    Forgotten(Outcome<()>),
    Loaded(Outcome<LoadedSettings>),
    Saved(u64, bool, Outcome<()>),
    Answered(Outcome<Option<PromptAnswer>>),
    FontChosen(Outcome<Option<FontChoice>>),
    DetailsClosed(Outcome<()>),
    KeysChecked(Vec<PathBuf>, Outcome<()>),
    Opened(Vec<Repository>, Vec<String>),
    CheckoutFinished(Arc<WorkspaceCheckout>, Outcome<Repository>),
    Scanned(Repository, FileListOptions, Outcome<Refresh>),
    Preview(PathBuf, WorkingPreview),
    History(Repository, u64, Read, Outcome<ReadResult>),
    Applied(Repository, Action, Outcome<String>),
    Trusted(Repository, String, Outcome<()>),
    FileTool(Repository, Outcome<String>),
    SwitchBlocked(ContextRequest, String, String),
    PatchRead(Repository, PatchOrigin, Outcome<(Vec<u8>, Vec<String>)>),
    FormPreviewed(ContextRequest, Form),
    DiscardChecked(ContextRequest, String, Outcome<(Vec<String>, Vec<crate::vcs::submodules::InsideChanges>)>),
    LastMessage(Repository, Outcome<String>),
    UndoneMessage(Repository, Outcome<String>),
    Batch(Vec<Reply>),
    AmendChecked(Repository, i32, Outcome<Option<String>>),
    Blame(Repository, String, Outcome<String>),
    LfsLocks(Repository, Outcome<Vec<LfsLock>>),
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

#[derive(Clone)]
pub(super) enum PatchOrigin {
    File(PathBuf),
    Clipboard,
}

impl PatchOrigin {
    fn describe(&self) -> String {
        match self {
            Self::File(path) => path.display().to_string(),
            Self::Clipboard => "The clipboard".to_owned(),
        }
    }
}

struct PatchRequest {
    repository: Repository,
    action: Action,
    patch: Vec<u8>,
}

enum DialogTarget {
    ForgetPassphrase,
    Context(ContextRequest),
    StashAndRetry(ContextRequest, String),
    Patch(PatchRequest),
    ChoosePatch(Repository),
    TrustFolder(Repository, Arc<UntrustedFolder>),
    Pull { repository: Repository, keys: Vec<PathBuf>, current: String },
    Sequence(Repository, i32),
    CleanUp(Repository, Option<i32>),
    Amend(Repository, i32),
    Font(i32),
    NewWorkspace,
    RenameWorkspace(String),
    RemoveWorkspace(String),
    RemoveRepository(String, PathBuf),
    OpenRepository(String),
    AddFromUrl { workspace: String, keys: Vec<PathBuf> },
    Keys(KeyScope),
    LfsLocks(Repository, Vec<LfsLock>),
    Close,
}

const TOOLBAR_RETRIES: [(Action, i32); 3] = [(Action::Update, UPDATE), (Action::Fetch, FETCH), (Action::Commit, COMMIT)];

fn clean_up_question(repository: &Repository, failed: Option<Action>, retry: Option<i32>) -> String {
    let name = repository.name();
    let cause = match (failed, repository.kind) {
        (Some(action), ProviderKind::Svn) => format!("{} failed because {name} is locked by an SVN command that didn't finish.\n\n", action.progress()),
        (Some(action), ProviderKind::Git) => format!("{} failed because a Git command that didn't finish left a lock file in {name}.\n\n", action.progress()),
        (None, _) => String::new(),
    };
    let again = if retry.is_some() {
        " and try again"
    }
    else {
        ""
    };
    match repository.kind {
        ProviderKind::Svn => format!("{cause}Run svn cleanup on {name}{again}?\n\nMake sure TortoiseSVN or another SVN program isn't working on {name} right now."),
        ProviderKind::Git => format!("{cause}Remove leftover Git lock files from {name}{again}?\n\nLock files that a running Git process still has open are left alone."),
    }
}

fn repository_name(root: &Path) -> String {
    root.file_name()
        .unwrap_or(root.as_os_str())
        .to_string_lossy()
        .into_owned()
}

const MERGE_TOOL_TASK: &str = "Waiting for the merge tool";
const RESOLVE_BLOCK_TASK: &str = "Resolving a conflict";

const CONFLICT_VIEW_LIMIT: usize = 4 * 1024 * 1024;

struct Refresh {
    snapshot: Arc<WorkingFiles>,
    previous_rows: Option<Vec<Option<usize>>>,
    staged_count: usize,
    has_conflicts: bool,
}

impl Refresh {
    fn prepare(
        snapshot: Arc<Snapshot>,
        previous: Option<&WorkingFiles>,
        options: FileListOptions,
        collapsed: Arc<CollapsedFolders>,
        filter_text: Arc<str>,
    ) -> Self {
        let previous_rows = previous
            .filter(|previous| !Arc::ptr_eq(&previous.status, &snapshot))
            .map(|previous| {
                let rows: HashMap<_, _> = snapshot
                    .changes
                    .iter()
                    .enumerate()
                    .map(|(index, change)| ((change.path.as_str(), change.area == Area::Staged), index))
                    .collect();
                previous.status
                    .changes
                    .iter()
                    .map(|change| {
                        let staged = change.area == Area::Staged;
                        rows.get(&(change.path.as_str(), staged))
                            .or_else(|| rows.get(&(change.path.as_str(), !staged)))
                            .copied()
                    })
                    .collect()
            });
        let staged_count = snapshot.groups[1].len();
        let has_conflicts = snapshot
            .changes
            .iter()
            .any(|change| change.area == Area::Blocked);
        Self {
            snapshot: Arc::new(WorkingFiles::build(snapshot, options, collapsed, filter_text)),
            previous_rows,
            staged_count,
            has_conflicts,
        }
    }
}

const LFS_MENU: [(i32, Option<LfsAction>); 4] = [(LFS_FETCH, Some(LfsAction::Fetch)), (LFS_PULL, Some(LfsAction::Pull)), (LFS_PRUNE, Some(LfsAction::Prune)), (LFS_LOCKS, None)];

const BISECT_BUTTONS: [(i32, BisectMark); 4] = [(BISECT_GOOD, BisectMark::Good), (BISECT_BAD, BisectMark::Bad), (BISECT_SKIP, BisectMark::Skip), (BISECT_RESET, BisectMark::Reset)];

#[derive(Clone, Copy)]
enum Operation {
    Ready,
    Scanning,
    Listing,
    Writing(Action),
}

struct WorkingPreview {
    change: Change,
    generation: u64,
    document: Arc<FormattedDiff>,
    error: Option<String>,
}

enum QueuedWrite {
    Context(ContextRequest, String),
    Pull { keys: Vec<PathBuf>, current: String, request: crate::vcs::branches::PullRequest },
    Toolbar(i32),
}

impl Operation {
    fn allows_browsing(self) -> bool {
        !matches!(self, Self::Writing(_))
    }
}

struct RepositoryView {
    snapshot: Option<Arc<WorkingFiles>>,
    collapsed: Arc<CollapsedFolders>,
    file_filter: Arc<str>,
    staged_count: usize,
    has_conflicts: bool,
    operation: Operation,
    fetching: bool,
    refresh_after_read: bool,
    scan_started: Option<Instant>,
    file_task: Option<&'static str>,
    selection: Arc<Vec<usize>>,
    selected_areas: HashSet<Area>,
    generation: u64,
    reading_diff: Option<String>,
    cached_diff: Option<WorkingPreview>,
    draft: String,
    description: String,
    browser: Browser,
    history_keys: Vec<PathBuf>,
    notice: String,
    error: Option<String>,
    trust_asked: bool,
    queued_write: Option<QueuedWrite>,
    working_since: Option<Instant>,
    amend: Option<(String, String)>,
    amend_confirmed: bool,
}

impl Default for RepositoryView {
    fn default() -> Self {
        Self {
            snapshot: None,
            collapsed: Arc::default(),
            file_filter: Arc::from(""),
            staged_count: 0,
            has_conflicts: false,
            operation: Operation::Ready,
            fetching: false,
            refresh_after_read: false,
            scan_started: None,
            file_task: None,
            selection: Arc::default(),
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
            trust_asked: false,
            queued_write: None,
            working_since: None,
            amend: None,
            amend_confirmed: false,
        }
    }
}

impl RepositoryView {
    fn ready_for_command(&self) -> bool {
        !self.fetching && matches!(self.operation, Operation::Ready)
    }

    fn working(&self) -> bool {
        self.fetching
            || !matches!(self.operation, Operation::Ready)
            || self.file_task.is_some()
            || self.reading_diff.is_some()
            || self.browser.loading_log
            || self.browser.busy.is_some()
    }

    fn commit_action(&self) -> Action {
        if self.amend.is_some() {
            Action::Amend
        }
        else {
            Action::Commit
        }
    }

    pub(super) fn busy_reading(&self) -> bool {
        !self.ready_for_command() && self.error.is_none() && !matches!(self.operation, Operation::Writing(_))
    }

    fn has_pending_write(&self) -> bool {
        self.fetching || matches!(self.operation, Operation::Writing(_))
    }

    fn selected(&self) -> impl Iterator<Item = &Change> {
        self.selection
            .iter()
            .filter_map(|index| self.snapshot.as_ref()?.status.changes.get(*index))
    }

    fn update(&mut self, refresh: &Refresh) {
        let selection = Arc::make_mut(&mut self.selection);
        let had_selection = !selection.is_empty();
        if let Some(mapping) = &refresh.previous_rows {
            selection.retain_mut(|index| {
                if let Some(mapped) = mapping[*index] {
                    *index = mapped;
                    return true;
                }
                false
            });
        }
        let select_first = self.snapshot.is_none() || (had_selection && selection.is_empty());
        selection.retain(|&index| refresh.snapshot.positions[index].is_some());
        if select_first {
            selection.extend(refresh.snapshot.rows.iter().flatten().find_map(|row| row.change));
        }
        if let Some(&first) = selection.first() {
            let changes = &refresh.snapshot.status.changes;
            let staged = changes[first].area == Area::Staged;
            selection.retain(|&index| (changes[index].area == Area::Staged) == staged);
            selection.sort_unstable_by_key(|&index| refresh.snapshot.positions[index]);
            selection.dedup();
        }
        self.staged_count = refresh.staged_count;
        self.has_conflicts = refresh.has_conflicts;
        if self.snapshot.is_none() || refresh.previous_rows.is_some() {
            self.generation += 1;
        }
        self.snapshot = Some(refresh.snapshot.clone());
        self.update_selected_areas();
        self.error = None;
    }

    fn update_selected_areas(&mut self) {
        self.selected_areas.clear();
        if let Some(snapshot) = &self.snapshot {
            self.selected_areas.extend(
                self.selection
                    .iter()
                    .map(|index| snapshot.status.changes[*index].area),
            );
        }
    }

    fn allowed(&self, action: Action, features: ProviderFeatures) -> bool {
        if !self.ready_for_command() || self.error.is_some() {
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
            (CommitSource::Index, Action::Amend) => !self.draft.trim().is_empty() && !self.has_conflicts,
            (_, Action::Fetch | Action::Update) => features.toolbar_actions.contains(&action),
            (_, Action::Sequence(step)) => self
                .snapshot
                .as_ref()
                .and_then(|files| files.status.in_progress.as_ref())
                .is_some_and(|state| match step {
                    SequenceStep::Continue => !self.has_conflicts,
                    SequenceStep::Skip => state.kind != SequenceKind::Merge,
                    SequenceStep::Abort => true,
                }),
            (_, Action::Bisect(_)) => self.browser.log.as_ref().is_some_and(|log| log.bisect.is_some()),
            (_, Action::Stash(_)) => {
                features.toolbar_actions.contains(&action)
                    && self.snapshot.as_ref().is_some_and(|files| {
                        files.status.in_progress.is_none()
                            && files.status.changes.iter().any(|change| matches!(change.area, Area::Working | Area::Staged | Area::Untracked))
                    })
            }
            (_, Action::Branch(branch_action)) => {
                features.toolbar_actions.contains(&action)
                    && self.browser.log_error.is_none()
                    && self.browser.log.as_ref().is_some_and(|log| {
                        log.current_branch().is_some_and(|branch| {
                            branch_action.available(branch, Some(&branch.target)) || (branch_action == BranchAction::Push && log.remotes.is_empty())
                        })
                    })
            }
            (CommitSource::Selection, Action::Add) => all_selected(Area::Untracked),
            (CommitSource::Selection, Action::MarkDeleted) => all_selected(Area::Missing),
            (CommitSource::Selection, Action::Commit) => {
                !self.draft.trim().is_empty() && all_selected(Area::Versioned)
            }
            _ => false,
        }
    }

    fn current_conflict(&self) -> Option<&WorkingPreview> {
        self.cached_diff.as_ref().filter(|cached| {
            cached.error.is_none()
                && cached.generation == self.generation
                && cached.change.area == Area::Blocked
                && cached.document.is_conflict()
                && self.selection.len() == 1
                && self.selected().next() == Some(&cached.change)
                && self.ready_for_command()
                && self.error.is_none()
                && self.file_task.is_none()
                && self.browser.page == Page::Local
        })
    }

    // Partial patches are built from the shown diff, so it must be current for the single selected file.
    fn patch_actions(&self, kind: ProviderKind) -> [Option<Action>; 2] {
        let current = self.cached_diff.as_ref().filter(|cached| {
            cached.error.is_none()
                && cached.generation == self.generation
                && self.selection.len() == 1
                && self.selected().next() == Some(&cached.change)
        });
        if !self.ready_for_command() || self.error.is_some() || self.browser.page != Page::Local {
            return [None; 2];
        }
        match (kind, current.map(|cached| cached.change.area)) {
            (ProviderKind::Git, Some(Area::Working)) => [Some(Action::Stage), Some(Action::Discard)],
            (ProviderKind::Git, Some(Area::Staged)) => [Some(Action::Unstage), None],
            (ProviderKind::Svn, Some(Area::Versioned)) => [None, Some(Action::Revert)],
            _ => [None; 2],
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

struct WorkspaceCheckout {
    workspace: String,
    source: RemoteCheckout,
}

struct Desktop {
    window: Window,
    store: Option<Arc<SettingsStore>>,
    library_directory: PathBuf,
    library_state: LibraryState,
    settings: Arc<Settings>,
    settings_revision: u64,
    library_dirty: bool,
    session_layout: SessionLayout,
    views: BTreeMap<PathBuf, RepositoryView>,
    sender: Sender<Reply>,
    receiver: Receiver<Reply>,
    repository_open_requests: VecDeque<RepositoryOpenRequest>,
    checkouts: Vec<Arc<WorkspaceCheckout>>,
    dialog: Option<DialogTarget>,
    context: Option<ContextSelection>,
    blame_commit: Option<String>,
    details_open: bool,
    checking_keys: Option<KeyScope>,
    notice: String,
    recent_search_target: Option<SearchBox>,
    status_text: String,
    status_details: String,
    closing: bool,
    close_confirmed: bool,
    exit: bool,
}

pub(super) fn run(window: Window, library_directory: PathBuf) {
    let (sender, receiver) = mpsc::channel();
    let unlock_sender = sender.clone();
    let wake = window.waker();
    crate::ssh::on_unlock(move |request| {
        if unlock_sender.send(Reply::Unlock(request)).is_ok() {
            wake();
        }
    });
    let mut desktop = Desktop {
        window,
        store: None,
        library_directory,
        library_state: LibraryState::Loading,
        settings: Arc::new(Settings::default()),
        settings_revision: 0,
        library_dirty: false,
        session_layout: SessionLayout::default(),
        views: BTreeMap::new(),
        sender,
        receiver,
        repository_open_requests: VecDeque::new(),
        checkouts: Vec::new(),
        dialog: None,
        context: None,
        blame_commit: None,
        details_open: false,
        checking_keys: None,
        recent_search_target: None,
        notice: String::new(),
        status_text: String::new(),
        status_details: String::new(),
        closing: false,
        close_confirmed: false,
        exit: false,
    };
    desktop.load();
    desktop.window.show();
    desktop.session_layout = desktop.window.session_layout();
    while !desktop.exit {
        let Some(event) = desktop.window.next_event() else {
            break;
        };
        match event {
            Event::Context { control, point, shortcut } => desktop.open_context(control, point, shortcut),
            Event::Close | Event::Command(EXIT) => desktop.request_close(),
            Event::Resize => desktop.window.layout(),
            Event::SessionLayoutChanged => desktop.save_layout_if_changed(),
            Event::ToggleReferenceGroup { row, expand } => desktop.toggle_reference_folder(row, expand),
            Event::RememberSearch(search) => desktop.remember_search(search),
            Event::RenderDiff => desktop.window.render_diff_batch(),
            Event::DiffPointer => desktop.window.update_patch_buttons(),
            Event::CopyDiff { control, as_diff } => desktop.copy_diff(control, as_diff),
            Event::ReturnedToApp => desktop.refresh_on_return(),
            Event::Selection(id) => desktop.selection_changed(id),
            Event::ToggleFolder(files, group, folder) => {
                if let Some(repository) = desktop.active() {
                    let view = desktop.views.get_mut(&repository.root).unwrap();
                    if view.browser.page == Page::Local && view.operation.allows_browsing()
                        && view.snapshot.as_ref().is_some_and(|shown| Arc::ptr_eq(shown, &files)) {
                        let collapsed = &mut Arc::make_mut(&mut view.collapsed)[group];
                        if !collapsed.remove(&folder) {
                            collapsed.insert(folder);
                        }
                        desktop.rebuild_files(repository);
                    }
                }
            }
            Event::PatchDropped(path) => {
                if let Some(repository) = desktop.active() {
                    if desktop.dialog.is_none() && desktop.views[&repository.root].browser.page == Page::Local {
                        desktop.read_patch(repository, PatchOrigin::File(path));
                    }
                }
            }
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
            || !self.checkouts.is_empty()
            || self
                .views
                .values()
                .any(|view| view.has_pending_write() || view.file_task.is_some())
    }

    fn request_close(&mut self) {
        self.window.cancel_unlocks();
        self.save_layout_if_changed();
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
        if (unsaved || drafts) && !self.close_confirmed {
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

    fn save_settings(&mut self, settings: Settings, library_changed: bool) {
        self.library_dirty |= library_changed;
        self.settings = Arc::new(settings);
        self.schedule_save();
    }

    fn save_layout_if_changed(&mut self) {
        if self.store.is_some() {
            let layout = self.window.session_layout();
            if self.session_layout != layout {
                self.session_layout = layout;
                self.schedule_save();
            }
        }
    }

    fn schedule_save(&mut self) {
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
        let save_library = std::mem::take(&mut self.library_dirty);
        let layout = self.window.session_layout();
        self.session_layout = layout;
        self.background(move || {
            let result = store.save(&settings, layout, save_library);
            Reply::Saved(revision, save_library, result)
        });
    }

    fn prompt(&mut self, target: DialogTarget, prompt: Prompt) {
        if self.dialog.is_some() {
            return;
        }
        let owner = if matches!(target, DialogTarget::Keys(_) | DialogTarget::ForgetPassphrase | DialogTarget::AddFromUrl { .. } | DialogTarget::Pull { .. }) {
            self.window.dialog_owner()
        }
        else {
            0
        };
        self.dialog = Some(target);
        self.controls();
        let appearance = self.settings.appearance.clone();
        self.background(move || Reply::Answered(platform::ask(prompt, appearance, owner)));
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

    fn start_checkout(&mut self, workspace: String, keys: Vec<PathBuf>, source: RemoteCheckout) {
        if self.checkouts.iter().any(|job| job.source.destination == source.destination) {
            self.notice = format!("Already downloading into {}.", source.destination.display());
            return;
        }
        let job = Arc::new(WorkspaceCheckout { workspace, source });
        self.checkouts.push(job.clone());
        self.background(move || {
            let result = job.source.run(&keys);
            Reply::CheckoutFinished(job, result)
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
        let membership_changed = previous_count != workspace.repositories.len();
        if !selection_changed && !membership_changed {
            return;
        }
        self.save_settings(settings, membership_changed);
        if self.settings.workspace().name == name {
            let _painting = self.window.hold_painting();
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
        let _painting = self.window.hold_painting();
        self.context = None;
        if let Some(repository) = self.active() {
            let view = self.views.entry(repository.root.clone()).or_default();
            let (draft, description) = (view.draft.clone(), view.description.clone());
            self.show_draft_texts(&draft, &description);
            let view = &self.views[&repository.root];
            self.window.set_text(FILE_FILTER, &view.file_filter);
            self.window.set_text(HISTORY_SEARCH, &view.browser.search);
            self.window.set_text(TITLE, &repository.name());
            self.window.show_snapshot(view.snapshot.clone(), &view.selection);
            self.update_browser();
            self.update_preview();
            self.scan(repository);
        }
        else {
            self.window
                .display_browser(&Browser::default(), None, "Repositories", self.settings.searches.reference_regex);
            self.show_draft_texts("", "");
            self.window.set_text(LOCAL_PAGE, "Local Changes");
            self.window.set_text(TITLE, &self.settings.workspace().name);
            self.window
                .set_text(LOCATION, "Add a local repository to get started.");
            self.window.set_text(FILE_FILTER, "");
            self.window.set_text(HISTORY_SEARCH, "");
            self.window.set_text(DIFF_LABEL, "Diff");
            self.window.set_text(CHANGES_LABEL, "Changes");
            self.window.set_text(PREPARE, "Stage");
            self.window.set_text(COMMIT, "Commit");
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
        let stable_workspaces = idle_opener && self.checking_keys.is_none()
            && !self.checkouts.iter().any(|job| job.workspace == self.settings.workspace().name);
        for id in [DARK_SCHEME, LIGHT_SCHEME, REPO_SCHEME, INTERFACE_FONT, DIFF_FONT, SINGLE_MESSAGE_BOX] {
            self.window.menu_enabled(id, loaded && self.dialog.is_none() && !self.details_open);
        }
        self.window.menu_enabled(ACTIVITY_LOG, !self.details_open);
        self.window.show_single_message_box(self.settings.commit.single_message_box);
        self.window.accept_repository_drops(self.can_accept_repository_drops());
        self.window.enable(WORKSPACE, loaded);
        self.window.enable(REPOSITORIES, loaded);
        self.window
            .enable(ADD_REPO, can_edit && idle_opener);
        self.window
            .menu_enabled(OPEN_REPOSITORY, can_edit && idle_opener);
        self.window.menu_enabled(NEW_WORKSPACE, can_edit);
        self.window.menu_enabled(ADD_FROM_URL, can_edit && !self.closing);
        self.window
            .menu_enabled(RENAME_WORKSPACE, can_edit && stable_workspaces);
        self.window.menu_enabled(
            REMOVE_WORKSPACE,
            can_edit && stable_workspaces && self.settings.workspaces.len() > 1,
        );
        self.window.menu_enabled(GLOBAL_KEYS, can_edit);
        self.window.menu_enabled(FORGET_PASSPHRASE, can_edit);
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
            .is_some_and(|view| view.operation.allows_browsing());
        for id in [
            MESSAGE,
            FILE_LIST_MENU,
            CHANGES,
            DIFF,
            DESCRIPTION,
            STAGED,
            LOCAL_PAGE,
            HISTORY_PAGE_BUTTON,
            REFLOG_PAGE,
            REF_FILTER,
            FILE_FILTER,
            HISTORY_SEARCH,
            HISTORY_MENU,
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
        self.window.set_conflict_actions(
            self.dialog.is_none()
                && active
                    .as_ref()
                    .and_then(|repository| self.views.get(&repository.root))
                    .is_some_and(|view| view.current_conflict().is_some()),
        );
        self.window.set_patch_actions(
            active
                .as_ref()
                .filter(|_| self.dialog.is_none())
                .and_then(|repository| Some(self.views.get(&repository.root)?.patch_actions(repository.kind)))
                .unwrap_or([None; 2]),
        );
        let Some(repository) = active else {
            self.window.show_sequence(None);
            for id in [REFRESH, PREPARE, UNSTAGE, COMMIT, AMEND, PUSH_AFTER_COMMIT, CONTINUE_SEQUENCE, SKIP_SEQUENCE, ABORT_SEQUENCE]
                .into_iter()
                .chain(TOOLBAR_BUTTONS.map(|(id, _)| id))
            {
                self.window.enable(id, false);
            }
            for id in [
                MENU_REFRESH,
                CLEAN_UP,
                LFS_FETCH,
                LFS_PULL,
                LFS_PRUNE,
                LFS_LOCKS,
                SELECT_ALL_CHANGES,
                REMOVE_REPOSITORY,
                REPOSITORY_KEYS,
            ] {
                self.window.menu_enabled(id, false);
            }
            return;
        };
        let view = &self.views[&repository.root];
        let ready = view.ready_for_command();
        if let Some(context) = &self.context {
            context.update_menu(&self.window, view, self.dialog.is_some());
        }
        self.window.enable(REFRESH, ready);
        self.window.enable(AMEND, repository.kind == ProviderKind::Git && ready && view.error.is_none());
        self.window.enable(PUSH_AFTER_COMMIT, repository.kind == ProviderKind::Git);
        self.window.menu_enabled(MENU_REFRESH, ready);
        self.window.menu_enabled(CLEAN_UP, self.dialog.is_none() && !view.fetching && !matches!(view.operation, Operation::Writing(_)));
        let lfs_ready = ready && self.dialog.is_none() && view.snapshot.as_ref().is_some_and(|files| files.status.lfs);
        for (id, _) in LFS_MENU {
            self.window.menu_enabled(id, lfs_ready);
        }
        self.window.menu_enabled(
            SELECT_ALL_CHANGES,
            browsing && view.browser.page == Page::Local,
        );
        self.window
            .menu_enabled(REMOVE_REPOSITORY, can_edit && !view.has_pending_write());
        self.window
            .menu_enabled(REPOSITORY_KEYS, can_edit && !view.has_pending_write());
        let prepare = view.prepare_action(repository.kind.provider().features());
        self.window.set_text(
            PREPARE,
            match prepare {
                Action::Stage => "Stage",
                Action::MarkDeleted => "Mark deleted",
                _ => "Add",
            },
        );
        let sequence = view.snapshot.as_ref().and_then(|files| {
            let state = files.status.in_progress.as_ref()?;
            let conflicts = files.status.changes.iter().filter(|change| change.area == Area::Blocked).count();
            let progress = match conflicts {
                0 => "Ready to continue".to_owned(),
                1 => "1 conflict".to_owned(),
                count => format!("{count} conflicts"),
            };
            Some((format!("{progress} · {}", state.description), state.kind != SequenceKind::Merge))
        });
        self.window.show_sequence(sequence.as_ref().map(|(text, can_skip)| (text.as_str(), *can_skip)));
        for (id, action) in [
            (PREPARE, prepare),
            (UNSTAGE, Action::Unstage),
            (COMMIT, view.commit_action()),
            (CONTINUE_SEQUENCE, Action::Sequence(SequenceStep::Continue)),
            (SKIP_SEQUENCE, Action::Sequence(SequenceStep::Skip)),
            (ABORT_SEQUENCE, Action::Sequence(SequenceStep::Abort)),
        ].into_iter().chain(TOOLBAR_BUTTONS).chain(BISECT_BUTTONS.map(|(id, mark)| (id, Action::Bisect(mark)))) {
            self.window.enable(
                id,
                view.allowed(action, repository.kind.provider().features())
                    && !self.waiting_for_keys(&repository, action)
                    && (!matches!(action, Action::Branch(_)) || self.dialog.is_none()),
            );
        }
        let group = if repository.kind == ProviderKind::Git {
            "Unstaged"
        }
        else {
            "Working copy"
        };
        self.window.show_search(
            SearchBox::Files,
            self.settings.file_list.regex_filter,
            view.snapshot.as_ref().is_some_and(|files| files.filter_error.is_some()),
        );
        self.window.show_search(
            SearchBox::History,
            self.settings.history.regex_search,
            crate::vcs::compile_search(&view.browser.search, self.settings.history.regex_search).is_err(),
        );
        if let Some(files) = &view.snapshot {
            let [working, staged] = files.file_counts;
            let count = |group: usize| {
                if files.is_filtered() {
                    format!("{} of {}", files.matched_counts[group], files.file_counts[group])
                }
                else {
                    files.file_counts[group].to_string()
                }
            };
            self.window.set_text(LOCAL_PAGE, &format!("Local Changes ({})", working + staged));
            self.window.set_text(CHANGES_LABEL, &format!("{group} ({})", count(0)));
            self.window.set_text(STAGED_LABEL, &format!("Staged ({})", count(1)));
            let reference = &files.status.reference;
            self.window.set_text(LOCATION, reference.split("...").next().unwrap_or(reference));
        }
        else {
            self.window.set_text(LOCAL_PAGE, "Local Changes");
            self.window.set_text(CHANGES_LABEL, group);
            self.window.set_text(STAGED_LABEL, "Staged");
            self.window.set_text(LOCATION, repository.kind.name());
        }
        self.window.show_commit_options(view.amend.is_some(), self.settings.commit.push_after_commit);
        let commit = if view.amend.is_some() {
            "Amend last commit".to_owned()
        }
        else if repository.kind.provider().features().commit_source == CommitSource::Index {
            format!("Commit staged ({})", view.staged_count)
        }
        else {
            format!("Commit selected ({})", view.selection.len())
        };
        self.window.set_text(COMMIT, &commit);
    }

    fn waiting_for_keys(&self, repository: &Repository, action: Action) -> bool {
        let network = (repository.kind.provider().features().toolbar_actions.contains(&action)
            && action != Action::Branch(BranchAction::Create))
            || matches!(action, Action::Submodule(SubmoduleAction::Update | SubmoduleAction::Add))
            || matches!(action, Action::Remote(RemoteAction::Add | RemoteAction::Fetch | RemoteAction::Prune))
            || matches!(action, Action::Lfs(lfs_action) if lfs_action != LfsAction::Prune)
            || (matches!(action, Action::Revision(_)) && repository.kind == ProviderKind::Svn)
            || (action == Action::Commit
                && repository.kind.provider().features().commit_source == CommitSource::Selection);
        let pending = self.checking_keys.as_ref().or(match &self.dialog {
            Some(DialogTarget::Keys(scope)) => Some(scope),
            _ => None,
        });
        network && pending.is_some_and(|scope| scope.applies_to(&self.settings, &repository.root))
    }

    fn show_activity(&mut self) {
        let now = Instant::now();
        for view in self.views.values_mut() {
            if view.working() {
                view.working_since.get_or_insert(now);
            }
            else {
                view.working_since = None;
            }
        }
        let working_since = |repository: &Repository| self.views.get(&repository.root).and_then(|view| view.working_since);
        let repositories = self.settings.workspace().repositories.iter().map(working_since).collect();
        let workspaces = self
            .settings
            .workspaces
            .iter()
            .map(|workspace| workspace.repositories.iter().filter_map(working_since).min())
            .collect();
        self.window.show_activity(repositories, workspaces);
    }

    fn update_status(&mut self) {
        self.show_activity();
        let mut lines = Vec::new();
        for root in self.window.unlocking_repositories() {
            lines.push(format!("Waiting for SSH key passphrase for {}…", repository_name(root)));
        }
        if self.closing {
            lines.push("Finishing pending work before closing…".into());
        }
        for (root, view) in &self.views {
            if view.fetching {
                lines.push(format!("Fetching {}…", repository_name(root)));
            }
            if let Operation::Writing(action) = view.operation {
                lines.push(format!(
                    "{} in {}…",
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
        for job in &self.checkouts {
            lines.push(format!("{} {} into {}…", job.source.kind.checkout_progress(),
                repository_name(&job.source.destination), job.workspace));
        }
        if let Some(scope) = &self.checking_keys {
            lines.push(format!("Checking {}…", scope.label()));
        }
        for (root, view) in &self.views {
            if let Some(task) = view.file_task {
                lines.push(format!("{task} for {}…", repository_name(root)));
            }
            if matches!(view.operation, Operation::Scanning) {
                lines.push(format!("Refreshing {}…", repository_name(root)));
            }
            if matches!(view.operation, Operation::Listing) {
                lines.push(format!("Updating file list for {}…", repository_name(root)));
            }
            if view.browser.loading_log {
                lines.push(format!("Loading history for {}…", repository_name(root)));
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
                DialogTarget::Context(_) => "Reviewing a repository action",
                DialogTarget::StashAndRetry(..) => "Choosing whether to stash local changes",
                DialogTarget::Font(_) => "Choosing a font",
                DialogTarget::OpenRepository(_) => "Choosing a repository folder",
                DialogTarget::ChoosePatch(_) => "Choosing a patch file",
                DialogTarget::AddFromUrl { .. } => "Choosing a repository to download",
                DialogTarget::Pull { .. } => "Choosing what to pull",
                DialogTarget::LfsLocks(..) => "Choosing an LFS lock to release",
                DialogTarget::Keys(_) => "Editing SSH keys",
                DialogTarget::ForgetPassphrase => "Managing remembered SSH passphrases",
                DialogTarget::NewWorkspace | DialogTarget::RenameWorkspace(_) => {
                    "Editing a workspace name"
                }
                DialogTarget::RemoveRepository(..)
                | DialogTarget::RemoveWorkspace(_)
                | DialogTarget::Patch(_)
                | DialogTarget::TrustFolder(..)
                | DialogTarget::Sequence(..)
                | DialogTarget::CleanUp(..)
                | DialogTarget::Amend(..)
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
                    .map_or("", |snapshot| snapshot.status.reference.as_str());
                let message = view
                    .error
                    .as_ref()
                    .or(view.browser.log_error.as_ref())
                    .or(view.browser.error.as_ref())
                    .or(view.snapshot.as_ref().and_then(|files| files.filter_error.as_ref()))
                    .or_else(|| {
                        let cached = view.cached_diff.as_ref()?;
                        (view.browser.page == Page::Local && view.selected().next() == Some(&cached.change))
                            .then_some(cached.error.as_ref()).flatten()
                    })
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
        if let Some(view) = self.views.get_mut(&repository.root) {
            if matches!(view.operation, Operation::Listing) {
                view.refresh_after_read = true;
                return;
            }
        }
        self.load_files(repository, None);
    }

    pub(super) fn open_pull(&mut self, repository: Repository, preferred: Option<String>) {
        let view = &self.views[&repository.root];
        let Some(log) = &view.browser.log else {
            self.notice = format!("{} is still loading its branches. Try pulling again in a moment.", repository.name());
            return;
        };
        let Some(current) = log.current_branch() else {
            self.notice = "Switch to a local branch before pulling.".into();
            return;
        };
        let branches: Vec<String> = log
            .references
            .iter()
            .filter(|reference| reference.group == "Remotes" && !reference.symbolic)
            .map(|reference| reference.name.clone())
            .collect();
        if branches.is_empty() {
            self.notice = format!("{} has no remote branches. Fetch first.", repository.name());
            return;
        }
        let mut remotes: Vec<String> = Vec::new();
        for branch in &branches {
            let remote = branch.split_once('/').map_or(branch.as_str(), |(remote, _)| remote);
            if !remotes.iter().any(|known| known == remote) {
                remotes.push(remote.to_owned());
            }
        }
        let branch = preferred
            .or_else(|| current.upstream.as_ref().map(|upstream| upstream.name.clone()))
            .unwrap_or_else(|| branches[0].clone());
        let remote = remotes
            .iter()
            .find(|remote| branch.strip_prefix(remote.as_str()).is_some_and(|rest| rest.starts_with('/')))
            .unwrap_or(&remotes[0])
            .clone();
        let form = Form {
            title: "Pull".into(),
            intro: "Pull a remote branch into your local branch".into(),
            confirm: "Pull",
            fields: vec![
                Field::Choice { label: "&Remote:", options: remotes, selected: remote, filtered_by: None, required: None },
                Field::Choice {
                    label: "&Branch:",
                    options: branches,
                    selected: branch,
                    filtered_by: Some(0),
                    required: Some("Choose a remote branch to pull."),
                },
                Field::Value { label: "Into:", value: current.name.clone() },
                Field::Check { label: "R&ebase instead of merge", checked: self.settings.pull.rebase, enabled_by: None },
                Field::Check { label: "&Stash and reapply local changes", checked: self.settings.pull.autostash, enabled_by: None },
            ],
        };
        let target = DialogTarget::Pull {
            keys: self.settings.effective_keys(&repository.root).to_owned(),
            current: current.target.clone(),
            repository,
        };
        self.prompt(target, Prompt::Form(form));
    }

    fn run_clean_up(&mut self, repository: Repository, retry: Option<i32>) {
        let Some(view) = self.views.get_mut(&repository.root) else {
            return;
        };
        if view.fetching || matches!(view.operation, Operation::Writing(_)) {
            self.notice = format!("{} is busy. Try cleaning up when it is ready.", repository.name());
            return;
        }
        view.operation = Operation::Writing(Action::CleanUp);
        view.queued_write = retry.map(QueuedWrite::Toolbar);
        let keys = self.settings.effective_keys(&repository.root).to_owned();
        self.background(move || {
            let result = crate::vcs::cleanup::clean_up(&repository, &keys);
            Reply::Applied(repository, Action::CleanUp, result)
        });
        self.controls();
    }

    fn run_queued_write(&mut self, repository: &Repository) {
        let Some(view) = self.views.get_mut(&repository.root) else {
            return;
        };
        if view.error.is_some() && view.queued_write.take().is_some() {
            self.notice = format!("Cancelled the queued action because {} could not refresh.", repository.name());
            return;
        }
        if !view.ready_for_command() {
            return;
        }
        match view.queued_write.take() {
            Some(QueuedWrite::Context(request, value)) => self.run_context(request, value),
            Some(QueuedWrite::Pull { keys, current, request }) => self.run_pull(repository.clone(), keys, current, request),
            Some(QueuedWrite::Toolbar(id)) => {
                if self.active().as_ref() == Some(repository) {
                    self.apply(id);
                }
            }
            None => {}
        }
    }

    fn run_pull(&mut self, repository: Repository, keys: Vec<PathBuf>, current: String, request: PullRequest) {
        let options = PullOptions { rebase: request.rebase, autostash: request.autostash };
        if options != self.settings.pull {
            let mut settings = (*self.settings).clone();
            settings.pull = options;
            self.save_settings(settings, true);
        }
        let action = Action::Branch(BranchAction::Pull);
        let view = self.views.get_mut(&repository.root).unwrap();
        if view.busy_reading() {
            view.queued_write = Some(QueuedWrite::Pull { keys, current, request });
            self.notice = format!("Pull starts when {} finishes refreshing.", repository.name());
            self.controls();
            return;
        }
        if !view.ready_for_command() || view.error.is_some() {
            self.notice = format!("{} is busy. Try pulling again when it is ready.", repository.name());
            return;
        }
        view.operation = Operation::Writing(action);
        self.background(move || {
            let result = crate::vcs::branches::pull(&repository, &keys, &request, &current);
            Reply::Applied(repository, action, result)
        });
        self.controls();
    }

    fn resolve_block(&mut self, pick: Pick) {
        let Some(repository) = self.active() else {
            return;
        };
        let Some((document, index)) = self.window.conflict_target() else {
            return;
        };
        let view = self.views.get_mut(&repository.root).unwrap();
        let Some(change) = view
            .current_conflict()
            .filter(|cached| Arc::ptr_eq(&cached.document, &document))
            .map(|cached| cached.change.clone())
        else {
            return;
        };
        view.file_task = Some(RESOLVE_BLOCK_TASK);
        self.background(move || {
            let path = repository.root.join(&change.path);
            let result = std::fs::read(&path)
                .map_err(|error| error.to_string())
                .and_then(|bytes| String::from_utf8(bytes).map_err(|_| "The file is not UTF-8 text.".to_owned()))
                .and_then(|content| conflicts::resolve(&content, document.source_text(), index, pick))
                .and_then(|resolved| {
                    std::fs::write(&path, &resolved).map_err(|error| error.to_string())?;
                    Ok(if conflicts::parse(resolved.lines()).is_empty() {
                        format!("No conflicts left in {}. Right-click it and choose Mark as Resolved.", change.path)
                    }
                    else {
                        format!("Resolved a conflict in {}.", change.path)
                    })
                });
            Reply::FileTool(repository, result)
        });
        self.controls();
    }

    fn copy_diff(&mut self, control: i32, as_diff: bool) {
        let Some(repository) = self.active() else {
            return;
        };
        let Some(text) = self.window.diff_copy_text(control, as_diff) else {
            return;
        };
        let view = self.views.get_mut(&repository.root).unwrap();
        if view.file_task.is_some() {
            return;
        }
        view.file_task = Some("Copying to clipboard");
        let owner = self.window.clipboard_owner();
        self.background(move || {
            Reply::FileTool(repository, platform::copy_text(owner, &text).map(|()| "Copied to clipboard.".into()))
        });
        self.controls();
    }

    fn refresh_on_return(&mut self) {
        const RECENT_SCAN: Duration = Duration::from_secs(2);
        let Some(repository) = self.active() else {
            return;
        };
        let Some(view) = self.views.get_mut(&repository.root) else {
            return;
        };
        if view.scan_started.is_some_and(|started| started.elapsed() < RECENT_SCAN) {
            return;
        }
        match view.operation {
            Operation::Ready => self.scan(repository),
            Operation::Scanning | Operation::Listing => view.refresh_after_read = true,
            Operation::Writing(_) => {}
        }
    }

    fn rebuild_files(&mut self, repository: Repository) {
        let view = &self.views[&repository.root];
        let cached = view.snapshot.as_ref().filter(|_| view.error.is_none())
            .map(|files| files.status.clone());
        self.load_files(repository, cached);
    }

    fn load_files(&mut self, repository: Repository, cached: Option<Arc<Snapshot>>) {
        let options = self.settings.file_list;
        let cached = cached.filter(|status| !options.show_ignored || status.includes_ignored);
        let view = self.views.entry(repository.root.clone()).or_default();
        if !matches!(view.operation, Operation::Ready) {
            return;
        }
        view.operation = if cached.is_some() {
            Operation::Listing
        }
        else {
            view.scan_started = Some(Instant::now());
            Operation::Scanning
        };
        let previous = view.snapshot.clone();
        let collapsed = view.collapsed.clone();
        let filter_text = view.file_filter.clone();
        let keys = self.settings.effective_keys(&repository.root).to_owned();
        self.background(move || {
            let result = match cached {
                Some(status) => Ok(status),
                None => repository.kind.provider()
                    .status(&repository, &keys, options.show_ignored)
                    .map(Arc::new),
            };
            Reply::Scanned(repository, options, result.map(|status| {
                Refresh::prepare(status, previous.as_deref(), options, collapsed, filter_text)
            }))
        });
        self.controls();
    }

    fn toggle_reference_folder(&mut self, row: usize, expand: Option<bool>) {
        let Some(key) = self.window.toggle_reference_group(row, expand) else {
            return;
        };
        let Some(view) = self.active().and_then(|repository| self.views.get_mut(&repository.root)) else {
            return;
        };
        let toggles = &mut view.browser.reference_toggles;
        if !toggles.remove(&key) {
            toggles.insert(key);
        }
    }

    fn remember_search(&mut self, search: SearchBox) {
        let text = self.window.text(SEARCH_CONTROLS[search as usize].field);
        let regex = self.settings.search_regex(search);
        if text.trim().is_empty() || crate::vcs::compile_search(&text, regex).is_err() {
            return;
        }
        let mut searches = self.settings.searches.clone();
        if searches.remember(search, &text, regex) {
            let mut settings = (*self.settings).clone();
            settings.searches = searches;
            self.save_settings(settings, true);
        }
    }

    fn pick_recent_search(&mut self, index: usize) {
        let Some(search) = self.recent_search_target.take() else {
            return;
        };
        let Some(entry) = self.settings.searches.recent(search).get(index).cloned() else {
            return;
        };
        let regex_changed = self.settings.search_regex(search) != entry.regex;
        let mut settings = (*self.settings).clone();
        *settings.search_regex_mut(search) = entry.regex;
        settings.searches.remember(search, &entry.text, entry.regex);
        self.save_settings(settings, true);
        if regex_changed {
            self.search_regex_changed(search);
        }
        let field = SEARCH_CONTROLS[search as usize].field;
        self.window.set_text(field, &entry.text);
        self.window.focus(field);
    }

    fn search_regex_changed(&mut self, search: SearchBox) {
        match search {
            SearchBox::Files => {
                if let Some(repository) = self.active() {
                    self.rebuild_files(repository);
                }
            }
            SearchBox::History => {
                for view in self.views.values_mut() {
                    view.browser.restart_history();
                }
            }
            SearchBox::References => {}
        }
        self.update_browser();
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
        let log = browser.wanted_log(repository.kind, self.settings.history).filter(|_| !browser.loading_log);
        let detail = browser.wanted_detail().filter(|_| browser.busy.is_none());
        let generation = browser.generation;
        let pending = [log, detail].map(|request| {
            request.filter(|_| view.operation.allows_browsing()).map(|read| {
                let reader = browser.reader(read.clone(), repository.clone(), keys.to_owned());
                if matches!(read, Read::Log { .. }) {
                    browser.loading_log = true;
                }
                else {
                    browser.busy = Some(read.clone());
                }
                (read, reader)
            })
        });
        self.window.display_browser(browser, Some(repository.kind), &repository.name(), self.settings.searches.reference_regex);
        for (read, reader) in pending.into_iter().flatten() {
            let repository = repository.clone();
            self.background(move || Reply::History(repository, generation, read, reader()));
        }
    }

    fn selection_changed(&mut self, id: i32) {
        let Some(repository) = self.active() else {
            return;
        };
        let view = self.views.get_mut(&repository.root).unwrap();
        if !view.operation.allows_browsing() {
            return;
        }
        match (view.browser.page, id) {
            (Page::Local, CHANGES | STAGED) => {
                self.window.selection_changed(id);
                self.sync_selection();
            }
            (Page::History, HISTORY_LIST) => {
                let (selected, rows) = self.window.history_selection();
                if selected != view.browser.revision || rows != view.browser.selected_revisions {
                    view.browser.compare = None;
                }
                view.browser.selected_revisions = rows;
                if selected != view.browser.revision {
                    view.browser.select_revision(selected);
                }
                view.browser.refresh_file_source();
                self.update_browser();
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
            REFLOG_PAGE => browser.show_history(HistoryScope::Reflog),
            HISTORY_PAGE_BUTTON | REFS => {
                let reference = if id == REFS {
                    if let Some(submodule) = self.window.submodule_selection() {
                        let short = |id: &str| id.get(..8).unwrap_or(id).to_owned();
                        let checked_out = if submodule.checked_out.is_empty() { "nothing".to_owned() } else { short(&submodule.checked_out) };
                        self.notice = format!(
                            "{} · {} · recorded {} · checked out {}",
                            submodule.path,
                            if submodule.url.is_empty() { "no URL" } else { &submodule.url },
                            short(&submodule.recorded),
                            checked_out
                        );
                        HistoryScope::File(submodule.path)
                    }
                    else {
                        let Some(reference) = self.window.reference_selection() else {
                            return;
                        };
                        HistoryScope::Reference(reference)
                    }
                }
                else {
                    HistoryScope::All
                };
                browser.show_history(reference);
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
        let view = &self.views[&repository.root];
        if view.browser.page != Page::Local || view.snapshot.as_ref().is_some_and(|files| !self.window.shows_files(files)) {
            return;
        }
        let selected = self.window.selected();
        let view = self.views.get_mut(&repository.root).unwrap();
        if !view.operation.allows_browsing() || *view.selection == selected {
            return;
        }
        view.selection = Arc::new(selected);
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
        if view.snapshot.is_none() {
            self.window.set_text(DIFF_LABEL, "Repository status");
            if let Some(error) = &view.error {
                self.window.preview(error);
            }
            else {
                self.window.preview(&format!("Loading changes for {}…", repository.name()));
            }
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
        let cached = view.cached_diff.as_ref().filter(|cached| cached.change == change);
        if let Some(cached) = cached {
            self.window.show_diff(cached.document.clone());
            if cached.generation == view.generation || !view.operation.allows_browsing() {
                return;
            }
        }
        else if !view.operation.allows_browsing() {
            self.window
                .preview("The diff will refresh when the operation finishes.");
            return;
        }
        else {
            self.window.preview("Loading diff…");
        }
        if view.reading_diff.is_some() {
            return;
        }
        view.reading_diff = Some(change.path.clone());
        let generation = view.generation;
        let previous = cached.map(|cached| cached.document.clone());
        let keys = self.settings.effective_keys(&repository.root).to_owned();
        self.background(move || {
            let conflict = (change.area == Area::Blocked && !change.directory)
                .then(|| std::fs::read_to_string(repository.root.join(&change.path)).ok())
                .flatten()
                .filter(|text| text.len() <= CONFLICT_VIEW_LIMIT && !conflicts::parse(text.lines()).is_empty());
            let result = match conflict {
                Some(text) => Ok(text),
                None => repository.kind.provider().diff(&repository, &keys, &change),
            };
            let (document, error) = match result {
                Ok(text) => {
                    let document = if change.area == Area::Blocked && !conflicts::parse(text.lines()).is_empty() {
                        FormattedDiff::conflict(&text)
                    }
                    else {
                        FormattedDiff::new(&text)
                    };
                    (previous.filter(|old| **old == document).unwrap_or_else(|| Arc::new(document)), None)
                }
                Err(error) => (previous.unwrap_or_else(|| Arc::new(FormattedDiff::new(&error))), Some(error)),
            };
            Reply::Preview(repository.root, WorkingPreview { change, generation, document, error })
        });
    }

    fn command(&mut self, id: i32) {
        if !matches!(id, STATUS | MESSAGE | DESCRIPTION | REF_FILTER | FILE_FILTER | HISTORY_SEARCH) {
            self.notice.clear();
            self.closing = false;
            self.close_confirmed = false;
        }
        match id {
            id if matches!(
                ContextCommand::from_id(id),
                Some(ContextCommand::PrimaryLines | ContextCommand::DiscardLines)
            ) => self.apply_lines(id == ContextCommand::DiscardLines as i32),
            id if ContextCommand::from_id(id).and_then(platform::conflict_pick).is_some() => {
                self.resolve_block(ContextCommand::from_id(id).and_then(platform::conflict_pick).unwrap());
            }
            id if matches!(
                ContextCommand::from_id(id),
                Some(ContextCommand::CopyLines | ContextCommand::CopyLinesAsDiff)
            ) => self.copy_diff(self.window.diff_menu_control(), id == ContextCommand::CopyLinesAsDiff as i32),
            id if ContextCommand::from_id(id) == Some(ContextCommand::BlameCommit) => self.show_blamed_commit(),
            id if ContextCommand::from_id(id) == Some(ContextCommand::SelectAllLines) => {
                self.window.select_all_diff(self.window.diff_menu_control());
            }
            id if ContextCommand::from_id(id).is_some() => {
                if let Some(selection) = self.context.take() {
                    self.context_command(selection, ContextCommand::from_id(id).unwrap());
                }
            }
            FILE_LIST_MENU => self.window.show_file_list_menu(self.settings.file_list),
            HISTORY_MENU => {
                let git = self.active().is_some_and(|repository| repository.kind == ProviderKind::Git);
                self.window.show_history_menu(self.settings.history, git);
            }
            id if (SEARCH_RANGE_FIRST..SEARCH_RANGE_FIRST + SEARCH_RANGES.len() as i32).contains(&id) => {
                let mut settings = (*self.settings).clone();
                settings.history.search_range = SEARCH_RANGES[(id - SEARCH_RANGE_FIRST) as usize];
                self.save_settings(settings, true);
                for view in self.views.values_mut() {
                    if !view.browser.search.is_empty() {
                        view.browser.restart_history();
                    }
                }
                self.update_browser();
                self.controls();
            }
            id if search_controls(id).is_some_and(|controls| controls.regex == id) => {
                let search = search_controls(id).unwrap().search;
                let mut settings = (*self.settings).clone();
                let regex = settings.search_regex_mut(search);
                *regex = !*regex;
                self.save_settings(settings, true);
                self.search_regex_changed(search);
            }
            id if search_controls(id).is_some_and(|controls| controls.recent == id) => {
                let controls = search_controls(id).unwrap();
                self.recent_search_target = Some(controls.search);
                self.window.show_recent_searches(controls.field, self.settings.searches.recent(controls.search));
            }
            id if (RECENT_SEARCH_PICK..RECENT_SEARCH_PICK + RECENT_SEARCH_LIMIT as i32).contains(&id) => {
                self.pick_recent_search((id - RECENT_SEARCH_PICK) as usize);
            }
            SHOW_STASHES..=FIRST_PARENT => {
                let mut settings = (*self.settings).clone();
                let options = &mut settings.history;
                let toggled = match id {
                    SHOW_STASHES => &mut options.show_stashes,
                    SHOW_OTHER_REFS => &mut options.show_other_refs,
                    SHOW_REMOTES => &mut options.show_remotes,
                    SHOW_TAGS => &mut options.show_tags,
                    _ => &mut options.first_parent,
                };
                *toggled = !*toggled;
                self.save_settings(settings, true);
                for view in self.views.values_mut() {
                    view.browser.restart_history();
                }
                self.update_browser();
                self.controls();
            }
            VIEW_LIST..=FILTER_REGEX => {
                let mut settings = (*self.settings).clone();
                let options = &mut settings.file_list;
                match id {
                    VIEW_LIST => options.tree = false,
                    VIEW_TREE => options.tree = true,
                    HIDE_UNTRACKED => options.hide_untracked = !options.hide_untracked,
                    SHOW_IGNORED => options.show_ignored = !options.show_ignored,
                    SORT_PATH => options.sort = FileSort::Path,
                    SORT_FILENAME => options.sort = FileSort::Filename,
                    SORT_STATUS => options.sort = FileSort::Status,
                    SORT_EXTENSION => options.sort = FileSort::Extension,
                    SORT_DESCENDING => options.descending = !options.descending,
                    _ => return,
                }
                if *options != self.settings.file_list {
                    self.save_settings(settings, true);
                    if let Some(repository) = self.active() {
                        self.rebuild_files(repository);
                    }
                }
            }
            DARK_SCHEME | LIGHT_SCHEME | REPO_SCHEME => {
                let mut appearance = self.settings.appearance.clone();
                appearance.scheme = match id {
                    LIGHT_SCHEME => ColorScheme::Light,
                    REPO_SCHEME => ColorScheme::Repo,
                    _ => ColorScheme::Dark,
                };
                self.change_appearance(appearance);
            }
            INTERFACE_FONT | DIFF_FONT => {
                self.dialog = Some(DialogTarget::Font(id));
                self.controls();
                let appearance = self.settings.appearance.clone();
                self.background(move || Reply::FontChosen(platform::choose_font(id, appearance)));
            }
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
                let _painting = self.window.hold_painting();
                self.save_settings(settings, false);
                if id == WORKSPACE {
                    self.navigation();
                }
                self.activate();
            }
            ADD_REPO | OPEN_REPOSITORY => self.prompt(
                DialogTarget::OpenRepository(self.settings.workspace().name.clone()),
                Prompt::Folder,
            ),
            ADD_FROM_URL => {
                let workspace = self.settings.workspace().name.clone();
                let keys = self.settings.workspace_keys().to_owned();
                self.prompt(
                    DialogTarget::AddFromUrl { workspace: workspace.clone(), keys },
                    Prompt::RemoteCheckout { workspace },
                );
            }
            NEW_WORKSPACE | RENAME_WORKSPACE | REMOVE_WORKSPACE | REMOVE_REPOSITORY => {
                self.edit_library(id)
            }
            FORGET_PASSPHRASE => {
                self.dialog = Some(DialogTarget::ForgetPassphrase);
                self.controls();
                self.background(|| Reply::RememberedKeys(crate::ssh::remembered_keys()));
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
            LOCAL_PAGE | HISTORY_PAGE_BUTTON | REFLOG_PAGE | REFS | REF_FILTER | TAB_COMMIT | TAB_CHANGES
            | TAB_TREE | FILE_OPEN | LOAD_MORE | DIFF_MODE => self.navigate_browser(id),
            RETRY_SETTINGS => match self.library_state {
                LibraryState::LoadFailed(_) => self.load(),
                LibraryState::SaveFailed(_) => {
                    self.start_save();
                    self.controls();
                }
                _ => {}
            },
            STATUS | ACTIVITY_LOG if !self.details_open => {
                self.details_open = true;
                self.controls();
                let appearance = self.settings.appearance.clone();
                let details = self.status_details.replace('\n', "\r\n");
                self.background(move || {
                    let report = format!("{details}\r\n\r\nCommands, newest first\r\n\r\n{}", crate::vcs::activity_report());
                    Reply::DetailsClosed(platform::ask(Prompt::Details(report), appearance, 0).map(|_| ()))
                });
            }
            REFRESH | MENU_REFRESH => {
                if let Some(repository) = self.active() {
                    let view = self.views.get_mut(&repository.root).unwrap();
                    view.trust_asked = false;
                    view.browser.reload_history();
                    self.scan(repository);
                    self.update_browser();
                }
            }
            LFS_FETCH | LFS_PULL | LFS_PRUNE | LFS_LOCKS => {
                let Some(repository) = self.active() else {
                    return;
                };
                match LFS_MENU.iter().find(|(menu, _)| *menu == id).and_then(|(_, action)| *action) {
                    Some(action) => self.start_lfs_write(repository, action, Vec::new()),
                    None => {
                        let keys = self.settings.effective_keys(&repository.root).to_owned();
                        self.notice = format!("Reading LFS locks in {}…", repository.name());
                        self.background(move || {
                            let result = crate::vcs::lfs::locks(&repository, &keys);
                            Reply::LfsLocks(repository, result)
                        });
                    }
                }
            }
            CLEAN_UP => {
                if let Some(repository) = self.active() {
                    let question = clean_up_question(&repository, None, None);
                    self.prompt(DialogTarget::CleanUp(repository, None), Prompt::Confirm(question));
                }
            }
            SELECT_ALL_CHANGES => {
                self.window.select_all_changes();
                self.sync_selection();
            }
            HISTORY_SEARCH => {
                if let Some(repository) = self.active() {
                    let text = self.window.text(HISTORY_SEARCH);
                    self.views.get_mut(&repository.root).unwrap().browser.search_history(&text);
                    self.update_browser();
                    self.controls();
                }
            }
            FILE_FILTER => {
                if let Some(repository) = self.active() {
                    let text = self.window.text(FILE_FILTER);
                    let view = self.views.get_mut(&repository.root).unwrap();
                    if *view.file_filter != *text {
                        view.file_filter = Arc::from(text);
                        self.rebuild_files(repository);
                    }
                }
            }
            MESSAGE | DESCRIPTION => {
                if let Some(repository) = self.active() {
                    let (draft, description) = self.draft_texts();
                    let view = self.views.get_mut(&repository.root).unwrap();
                    view.draft = draft;
                    view.description = description;
                    self.controls();
                }
            }
            SINGLE_MESSAGE_BOX => self.toggle_single_message_box(),
            PULL => {
                if let Some(repository) = self.active() {
                    self.open_pull(repository, None);
                }
            }
            PUSH => {
                if let Some(repository) = self.active() {
                    if self.views[&repository.root].browser.log.as_ref().is_some_and(|log| log.remotes.is_empty()) {
                        self.add_remote_to_push(repository);
                    }
                    else {
                        self.sync_current_branch(repository, ContextCommand::Push);
                    }
                }
            }
            NEW_BRANCH => {
                if let Some(repository) = self.active() {
                    self.sync_current_branch(repository, ContextCommand::Create);
                }
            }
            STASH => {
                if let Some(repository) = self.active() {
                    self.stash_changes(repository);
                }
            }
            AMEND => self.toggle_amend(),
            PUSH_AFTER_COMMIT => {
                let mut settings = (*self.settings).clone();
                settings.commit.push_after_commit = !settings.commit.push_after_commit;
                self.save_settings(settings, true);
                self.controls();
            }
            PREPARE | UNSTAGE | COMMIT | COMMIT_AND_PUSH | FETCH | UPDATE | CONTINUE_SEQUENCE | BISECT_GOOD | BISECT_BAD | BISECT_SKIP | BISECT_RESET => self.apply(id),
            SKIP_SEQUENCE | ABORT_SEQUENCE => {
                if let Some(repository) = self.active() {
                    let question = if id == SKIP_SEQUENCE {
                        format!("Skip the current commit in {}? Its changes are dropped.", repository.name())
                    }
                    else {
                        format!("Abort and return {} to the state before it started? Resolved conflicts are lost.", repository.name())
                    };
                    self.prompt(DialogTarget::Sequence(repository, id), Prompt::Confirm(question));
                }
            }
            _ => {}
        }
    }

    fn change_appearance(&mut self, appearance: Appearance) {
        if self.settings.appearance != appearance {
            self.window.set_appearance(&appearance);
            let mut settings = (*self.settings).clone();
            settings.appearance = appearance;
            self.save_settings(settings, true);
            self.update_browser();
            self.controls();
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
            DialogTarget::ForgetPassphrase => {
                self.dialog = Some(DialogTarget::ForgetPassphrase);
                self.background(move || Reply::Forgotten(crate::ssh::forget(Path::new(&value))));
                return;
            }
            DialogTarget::Context(request) => {
                self.run_context(request, value);
                return;
            }
            DialogTarget::StashAndRetry(request, name) => {
                self.retry_with_stash(request, name);
                return;
            }
            DialogTarget::Patch(request) => {
                self.run_patch(request);
                return;
            }
            DialogTarget::ChoosePatch(repository) => {
                self.read_patch(repository, PatchOrigin::File(PathBuf::from(value.trim())));
                return;
            }
            DialogTarget::Sequence(repository, id) => {
                if self.active().as_ref() == Some(&repository) {
                    self.apply(id);
                }
                return;
            }
            DialogTarget::CleanUp(repository, retry) => {
                self.run_clean_up(repository, retry);
                return;
            }
            DialogTarget::Amend(repository, id) => {
                self.amend_confirmed(repository, id);
                return;
            }
            DialogTarget::TrustFolder(repository, folder) => {
                self.background(move || {
                    let result = folder.trust(&repository.root);
                    Reply::Trusted(repository, folder.path.clone(), result)
                });
                return;
            }
            DialogTarget::Font(_) | DialogTarget::AddFromUrl { .. } | DialogTarget::Pull { .. } | DialogTarget::LfsLocks(..) => return,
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
                self.close_confirmed = true;
                self.save_layout_if_changed();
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
                    .is_some_and(RepositoryView::has_pending_write)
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
        self.save_settings(settings, true);
        let _painting = self.window.hold_painting();
        self.navigation();
        self.activate();
    }

    fn apply(&mut self, id: i32) {
        if !matches!(id, FETCH | UPDATE) {
            self.sync_selection();
        }
        let Some(repository) = self.active() else {
            return;
        };
        let features = repository.kind.provider().features();
        let action = match id {
            PREPARE => self.views[&repository.root].prepare_action(features),
            UNSTAGE => Action::Unstage,
            FETCH => Action::Fetch,
            UPDATE => Action::Update,
            COMMIT | COMMIT_AND_PUSH => self.views[&repository.root].commit_action(),
            CONTINUE_SEQUENCE => Action::Sequence(SequenceStep::Continue),
            SKIP_SEQUENCE => Action::Sequence(SequenceStep::Skip),
            ABORT_SEQUENCE => Action::Sequence(SequenceStep::Abort),
            _ => match BISECT_BUTTONS.iter().find(|(button, _)| *button == id) {
                Some((_, mark)) => Action::Bisect(*mark),
                None => return,
            },
        };
        let committing = matches!(action, Action::Commit | Action::Amend);
        let push_after = committing
            && repository.kind == ProviderKind::Git
            && (id == COMMIT_AND_PUSH || self.settings.commit.push_after_commit);
        let push = Action::Branch(BranchAction::Push);
        if self.waiting_for_keys(&repository, action) || (push_after && self.waiting_for_keys(&repository, push)) {
            return;
        }
        let (draft, description) = self.draft_texts();
        let view = self.views.get_mut(&repository.root).unwrap();
        if committing {
            view.draft = draft;
            view.description = description;
        }
        if !view.allowed(action, features) {
            return;
        }
        if action == Action::Amend && !std::mem::take(&mut view.amend_confirmed) {
            self.check_amend(repository, id);
            return;
        }
        let snapshot = view.snapshot.clone().unwrap();
        let selection = if matches!(action, Action::Fetch | Action::Update | Action::Sequence(_) | Action::Bisect(_))
            || (committing && features.commit_source == CommitSource::Index)
        {
            Arc::default()
        }
        else {
            view.selection.clone()
        };
        let temporary_directory = self.store.as_ref().unwrap().temporary_directory();
        let message = if !committing {
            String::new()
        }
        else if view.description.trim().is_empty() {
            view.draft.replace("\r\n", "\n")
        }
        else {
            format!("{}\n\n{}", view.draft.trim_end(), view.description.trim_end()).replace("\r\n", "\n")
        };
        if action == Action::Fetch {
            view.fetching = true;
        }
        else {
            view.operation = Operation::Writing(action);
        }
        let keys = self.settings.effective_keys(&repository.root).to_owned();
        self.background(move || {
            let changes: Vec<_> = selection
                .iter()
                .map(|index| snapshot.status.changes[*index].clone())
                .collect();
            let result = repository.kind.provider().apply(
                &repository,
                &keys,
                action,
                &changes,
                &message,
                &temporary_directory,
            );
            if !push_after || result.is_err() {
                return Reply::Applied(repository, action, result);
            }
            let pushed = crate::vcs::branches::push_current(&repository, &keys, action == Action::Amend);
            match pushed {
                Ok(summary) => Reply::Applied(repository, action, result.map(|committed| format!("{committed} {summary}"))),
                Err(error) => Reply::Batch(vec![
                    Reply::Applied(repository.clone(), action, result),
                    Reply::Applied(repository, push, Err(error)),
                ]),
            }
        });
        self.controls();
    }

    fn start_lfs_write(&mut self, repository: Repository, lfs_action: LfsAction, paths: Vec<String>) {
        let action = Action::Lfs(lfs_action);
        if self.waiting_for_keys(&repository, action) {
            return;
        }
        let Some(view) = self.views.get_mut(&repository.root) else {
            return;
        };
        if !view.ready_for_command() || view.error.is_some() {
            self.notice = format!("{} is busy. Try again when it is ready.", repository.name());
            return;
        }
        view.operation = Operation::Writing(action);
        let keys = self.settings.effective_keys(&repository.root).to_owned();
        self.background(move || {
            let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
            let result = crate::vcs::lfs::apply(&repository, &keys, lfs_action, &paths);
            Reply::Applied(repository, action, result)
        });
        self.controls();
    }

    fn apply_lines(&mut self, discard: bool) {
        let Some(repository) = self.active() else {
            return;
        };
        let Some((document, lines)) = self.window.patch_target() else {
            return;
        };
        let view = &self.views[&repository.root];
        let Some(action) = view.patch_actions(repository.kind)[usize::from(discard)] else {
            return;
        };
        let Some(change) = view.cached_diff.as_ref().filter(|cached| Arc::ptr_eq(&cached.document, &document))
            .map(|cached| cached.change.path.clone())
        else {
            return;
        };
        let Some(patch) = document.partial_patch(lines, action != Action::Stage) else {
            return;
        };
        let request = PatchRequest { repository, action, patch: patch.into_bytes() };
        if discard {
            self.prompt(
                DialogTarget::Patch(request),
                Prompt::Confirm(format!("Discard the selected changes in {change}? This cannot be undone.")),
            );
        }
        else {
            self.run_patch(request);
        }
    }

    fn run_patch(&mut self, request: PatchRequest) {
        let PatchRequest { repository, action, patch } = request;
        let Some(view) = self.views.get_mut(&repository.root) else {
            return;
        };
        if !view.ready_for_command() || view.error.is_some() {
            self.notice = format!("{} is busy. Try again when it is ready.", repository.name());
            return;
        }
        view.operation = Operation::Writing(action);
        let keys = self.settings.effective_keys(&repository.root).to_owned();
        let temporary_directory = self.store.as_ref().unwrap().temporary_directory();
        self.background(move || {
            let result = repository.kind.provider().apply_patch(&repository, &keys, action, &patch, &temporary_directory);
            Reply::Applied(repository, action, result)
        });
        self.controls();
    }

    fn read_patch(&mut self, repository: Repository, origin: PatchOrigin) {
        let Some(view) = self.views.get_mut(&repository.root) else {
            return;
        };
        if view.file_task.is_some() {
            return;
        }
        view.file_task = Some("Reading patch");
        let owner = self.window.clipboard_owner();
        self.background(move || {
            let loaded = match &origin {
                PatchOrigin::File(path) => std::fs::read(path).map_err(|error| format!("Could not read {}. {error}", path.display())),
                PatchOrigin::Clipboard => platform::paste_text(owner).map(String::into_bytes),
            };
            let result = loaded.and_then(|patch| {
                let paths = crate::vcs::patch_paths(&patch);
                if paths.is_empty() {
                    return Err(format!("{} does not contain a patch.", origin.describe()));
                }
                Ok((patch, paths))
            });
            Reply::PatchRead(repository, origin, result)
        });
        self.controls();
    }

    fn confirm_patch(&mut self, repository: Repository, origin: PatchOrigin, result: Outcome<(Vec<u8>, Vec<String>)>) {
        const LISTED_PATHS: usize = 15;
        let Some(view) = self.views.get_mut(&repository.root) else {
            return;
        };
        view.file_task = None;
        let (patch, paths) = match result {
            Ok(loaded) => loaded,
            Err(error) => {
                view.notice = error;
                return;
            }
        };
        let file_name = match &origin {
            PatchOrigin::File(path) => path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned()),
            PatchOrigin::Clipboard => "the patch from the clipboard".to_owned(),
        };
        let count = if paths.len() == 1 { String::new() } else { format!(" {} files", paths.len()) };
        let mut question = format!("Apply {file_name} to {}?\n\nIt changes{count}:\n", repository.name());
        for path in paths.iter().take(LISTED_PATHS) {
            question.push_str(path);
            question.push('\n');
        }
        if paths.len() > LISTED_PATHS {
            question.push_str(&format!("…and {} more\n", paths.len() - LISTED_PATHS));
        }
        let request = PatchRequest { repository, action: Action::ApplyPatch, patch };
        self.prompt(DialogTarget::Patch(request), Prompt::Confirm(question));
    }

    fn accept(&mut self, reply: Reply) {
        let active = self.settings.workspace().active_repository.clone();
        match reply {
            Reply::Unlock(request) => {
                if !self.closing {
                    if let Err(error) = self.window.show_unlock(request) {
                        self.notice = error;
                    }
                }
            }
            Reply::RememberedKeys(result) => {
                self.dialog = None;
                match result {
                    Ok(keys) if keys.is_empty() => self.notice = "No remembered SSH passphrases.".into(),
                    Ok(keys) => self.prompt(DialogTarget::ForgetPassphrase, Prompt::ForgetPassphrase(keys)),
                    Err(error) => self.notice = error,
                }
                self.controls();
            }
            Reply::Forgotten(result) => {
                self.dialog = None;
                self.notice = result.err().unwrap_or_else(|| "Forgot the SSH key passphrase.".into());
                self.controls();
            }
            Reply::SwitchBlocked(request, value, error) => self.switch_blocked(request, value, error),
            Reply::FormPreviewed(request, form) => {
                self.form_previewed(request, form);
                self.controls();
            }
            Reply::Batch(replies) => {
                for reply in replies {
                    self.accept(reply);
                }
            }
            Reply::LastMessage(repository, result) => {
                self.last_message_loaded(repository, result);
                self.controls();
            }
            Reply::UndoneMessage(repository, result) => self.undone_message_loaded(repository, result),
            Reply::AmendChecked(repository, id, result) => {
                self.amend_checked(repository, id, result);
                self.controls();
            }
            Reply::DiscardChecked(request, value, result) => {
                self.discard_checked(request, value, result);
                self.controls();
            }
            Reply::Blame(repository, path, result) => {
                self.blame_loaded(repository, path, result);
                self.controls();
            }
            Reply::LfsLocks(repository, result) => {
                match result {
                    Ok(locks) if locks.is_empty() => self.notice = format!("No files are locked in {}.", repository.name()),
                    Ok(locks) => {
                        self.notice.clear();
                        let form = Form {
                            title: format!("LFS locks — {}", repository.name()),
                            intro: format!("{} locked file{} on the LFS server.", locks.len(), if locks.len() == 1 { "" } else { "s" }),
                            confirm: "Unlock",
                            fields: vec![
                                Field::Choice { label: "Lock", options: locks.iter().map(LfsLock::label).collect(), selected: locks[0].label(), filtered_by: None, required: None },
                                Field::Check { label: "Force unlock a lock held by someone else", checked: false, enabled_by: None },
                            ],
                        };
                        self.prompt(DialogTarget::LfsLocks(repository, locks), Prompt::Form(form));
                    }
                    Err(error) => self.notice = error,
                }
                self.controls();
            }
            Reply::PatchRead(repository, origin, result) => {
                self.confirm_patch(repository, origin, result);
                self.controls();
            }
            Reply::FileTool(repository, result) => {
                let view = self.views.get_mut(&repository.root).unwrap();
                let rescan = matches!(view.file_task, Some(MERGE_TOOL_TASK | RESOLVE_BLOCK_TASK));
                view.file_task = None;
                if rescan {
                    view.generation += 1;
                    self.scan(repository.clone());
                    if active.as_ref() == Some(&repository.root) {
                        self.update_preview();
                    }
                }
                let view = self.views.get_mut(&repository.root).unwrap();
                match result {
                    Ok(message) => view.notice = message,
                    Err(error) => {
                        view.notice = format!("{}: {error}", repository.name());
                        if active.as_ref() != Some(&repository.root) {
                            self.notice = view.notice.clone();
                        }
                    }
                }
            }
            Reply::Loaded(result) => {
                match result {
                    Ok(loaded) => {
                        self.store = Some(Arc::new(loaded.store));
                        self.settings = Arc::new(loaded.settings);
                        self.window.set_appearance(&self.settings.appearance);
                        if let Some(layout) = loaded.layout {
                            self.window.restore_session_layout(layout, self.session_layout);
                        }
                        self.session_layout = self.window.session_layout();
                        self.library_state = LibraryState::Available;
                        let _painting = self.window.hold_painting();
                        self.navigation();
                        self.activate();
                        if let Some(warning) = loaded.session_warning {
                            self.notice = warning;
                        }
                        else if loaded.migrate_library || loaded.layout != Some(self.session_layout) {
                            self.library_dirty = loaded.migrate_library;
                            self.schedule_save();
                        }
                    }
                    Err(error) => {
                        self.library_state = LibraryState::LoadFailed(error);
                        self.window
                            .set_text(LOCATION, "Choose Workspace > Retry workspace settings.");
                    }
                }
                self.controls();
                self.window.reveal();
            }
            Reply::Saved(revision, saved_library, result) => {
                if result.is_err() {
                    self.library_dirty |= saved_library;
                }
                if revision != self.settings_revision {
                    self.start_save();
                }
                else {
                    self.library_state = match result {
                        Ok(()) => LibraryState::Available,
                        Err(error) => {
                            self.closing = false;
                            self.close_confirmed = false;
                            LibraryState::SaveFailed(error)
                        }
                    };
                }
                self.controls();
            }
            Reply::DetailsClosed(result) => {
                self.details_open = false;
                self.controls();
                if let Err(error) = result {
                    self.notice = error;
                }
            }
            Reply::FontChosen(result) => {
                let Some(DialogTarget::Font(control)) = self.dialog.take() else {
                    return;
                };
                match result {
                    Ok(Some(font)) => {
                        let mut appearance = self.settings.appearance.clone();
                        if control == INTERFACE_FONT {
                            appearance.interface_font = font;
                        }
                        else {
                            appearance.diff_font = font;
                        }
                        self.change_appearance(appearance);
                    }
                    Err(error) => self.notice = error,
                    Ok(None) => {}
                }
                self.controls();
            }
            Reply::Answered(result) => {
                let Some(target) = self.dialog.take() else {
                    return;
                };
                match (target, result) {
                    (DialogTarget::AddFromUrl { workspace, keys }, Ok(Some(PromptAnswer::RemoteCheckout(source)))) => {
                        self.start_checkout(workspace, keys, source);
                    }
                    (DialogTarget::Pull { repository, keys, current }, Ok(Some(PromptAnswer::Form(form)))) => {
                        let request = PullRequest {
                            remote: form.text(0).to_owned(),
                            branch: form.text(1).to_owned(),
                            rebase: form.checked(3),
                            autostash: form.checked(4),
                        };
                        self.run_pull(repository, keys, current, request);
                    }
                    (DialogTarget::Context(request), Ok(Some(PromptAnswer::Form(form)))) => {
                        self.answer_form(request, form);
                    }
                    (DialogTarget::LfsLocks(repository, locks), Ok(Some(PromptAnswer::Form(form)))) => {
                        if let Some(lock) = locks.into_iter().find(|lock| lock.label() == form.text(0)) {
                            let action = if form.checked(1) { LfsAction::ForceUnlock } else { LfsAction::Unlock };
                            self.start_lfs_write(repository, action, vec![lock.path]);
                        }
                    }
                    (target, Ok(Some(PromptAnswer::Text(value)))) => self.answered(target, value),
                    (_, Err(error)) => self.notice = error,
                    _ => {}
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
                        self.save_settings(settings, true);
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
            Reply::CheckoutFinished(job, result) => {
                self.checkouts.retain(|pending| !Arc::ptr_eq(pending, &job));
                match result {
                    Ok(repository) => {
                        self.notice = format!("Added {} to {}.", repository.name(), job.workspace);
                        self.add_repositories_to_workspace(&job.workspace, vec![repository]);
                    }
                    Err(error) => {
                        self.notice = format!("{} failed for {} in {}. {error}", job.source.kind.checkout_label(),
                            repository_name(&job.source.destination), job.workspace);
                    }
                }
                self.controls();
            }
            Reply::Scanned(repository, options, result) => {
                let is_active = active.as_ref() == Some(&repository.root);
                let view = self.views.get_mut(&repository.root).unwrap();
                view.operation = Operation::Ready;
                if std::mem::take(&mut view.refresh_after_read) {
                    self.scan(repository);
                    return;
                }
                let view_changed = result.as_ref().is_ok_and(|refresh| {
                    !Arc::ptr_eq(&refresh.snapshot.collapsed, &view.collapsed)
                        || !Arc::ptr_eq(&refresh.snapshot.filter_text, &view.file_filter)
                });
                if is_active && (options != self.settings.file_list || view_changed) {
                    let cached = result.ok().map(|refresh| refresh.snapshot.status.clone());
                    self.load_files(repository, cached);
                    return;
                }
                match result {
                    Ok(refresh) => {
                        view.update(&refresh);
                        if is_active {
                            self.window.refresh_snapshot(refresh.snapshot, &view.selection, refresh.previous_rows.as_deref());
                        }
                    }
                    Err(error) => {
                        let message = format!("Could not refresh {}. {error}", repository.name());
                        if !is_active {
                            self.notice = message.clone();
                        }
                        view.error = Some(message);
                        let untrusted = UntrustedFolder::detect(&error).filter(|_| {
                            is_active && repository.kind == ProviderKind::Git && !view.trust_asked
                        });
                        if let Some(folder) = untrusted.filter(|_| self.dialog.is_none()) {
                            view.trust_asked = true;
                            let owner = match folder.owner.as_str() {
                                "S-1-5-32-544" => "S-1-5-32-544, the Administrators group".to_owned(),
                                owner => owner.to_owned(),
                            };
                            let question = format!(
                                "Git won't open {} because the folder is owned by another account ({owner}). Trust this folder?\n\nThis runs: git config --global --add safe.directory {}",
                                folder.path, folder.path
                            );
                            self.prompt(DialogTarget::TrustFolder(repository.clone(), Arc::new(folder)), Prompt::Confirm(question));
                        }
                    }
                }
                if is_active {
                    self.controls();
                    self.update_preview();
                }
                self.run_queued_write(&repository);
            }
            Reply::History(repository, generation, read, result) => {
                let browser = &mut self.views.get_mut(&repository.root).unwrap().browser;
                let wanted = if matches!(read, Read::Log { .. }) {
                    browser.loading_log = false;
                    browser.wanted_log(repository.kind, self.settings.history)
                }
                else {
                    browser.busy = None;
                    browser.wanted_detail()
                };
                let mut top_revision = None;
                let is_active = active.as_ref() == Some(&repository.root);
                if generation == browser.generation && wanted.as_ref() == Some(&read) {
                    if !is_active {
                        if let Err(error) = &result {
                            self.notice = format!("{} failed for {}. {error}", read.label(), repository.name());
                        }
                    }
                    if is_active && browser.page == Page::History {
                        if let Ok(ReadResult::Log(_, previous_rows)) = &result {
                            let top = self.window.top_row(HISTORY_LIST);
                            top_revision = previous_rows.get(top).copied().flatten();
                        }
                    }
                    browser.accept(&read, result);
                }
                if is_active {
                    self.update_browser();
                    if let Some(top) = top_revision {
                        self.window.restore_top_row(HISTORY_LIST, top);
                    }
                    if matches!(read, Read::Log { .. }) {
                        self.controls();
                    }
                }
            }
            Reply::Preview(root, preview) => {
                let view = self.views.get_mut(&root).unwrap();
                view.reading_diff = None;
                if view.generation == preview.generation && view.selected().next() == Some(&preview.change) {
                    if active.as_ref() == Some(&root) && view.browser.page == Page::Local {
                        if let Some(previous) = view.cached_diff.as_ref().filter(|old| old.change == preview.change) {
                            self.window.refresh_diff(&previous.document, preview.document.clone());
                        }
                    }
                    view.cached_diff = Some(preview);
                }
                if active.as_ref() == Some(&root) {
                    self.update_preview();
                    self.controls();
                }
            }
            Reply::Trusted(repository, path, result) => {
                let view = self.views.get_mut(&repository.root).unwrap();
                match result {
                    Ok(()) => {
                        view.notice = format!("Trusted {path} for Git.");
                        view.browser.reload_history();
                        let refresh_browser = active.as_ref() == Some(&repository.root);
                        self.scan(repository);
                        if refresh_browser {
                            self.update_browser();
                        }
                    }
                    Err(error) => {
                        view.notice = format!("Could not trust {path}. {error}");
                        self.controls();
                    }
                }
            }
            Reply::Applied(repository, action, result) => {
                let view = self.views.get_mut(&repository.root).unwrap();
                if action == Action::Fetch {
                    view.fetching = false;
                    view.refresh_after_read = matches!(view.operation, Operation::Scanning | Operation::Listing);
                }
                else {
                    view.operation = Operation::Ready;
                }
                let mut clean_up_offer = None;
                let restore_undone_message = action == Action::Revision(crate::vcs::revisions::RevisionAction::Undo)
                    && result.is_ok()
                    && view.draft.is_empty()
                    && view.description.is_empty();
                match result {
                    Ok(message) => {
                        view.notice = message;
                        if matches!(action, Action::Commit | Action::Amend) {
                            view.amend = None;
                            view.draft.clear();
                            view.description.clear();
                            if active.as_ref() == Some(&repository.root) {
                                self.window.set_text(MESSAGE, "");
                                self.window.set_text(DESCRIPTION, "");
                            }
                        }
                    }
                    Err(error) => {
                        let locked = action != Action::CleanUp && crate::vcs::cleanup::left_locked(repository.kind, &error);
                        view.notice = format!(
                            "{} failed in {}. {error}",
                            action.progress(),
                            repository.name()
                        );
                        if action == Action::CleanUp {
                            view.queued_write = None;
                        }
                        if locked {
                            view.notice.push_str("\nChoose Repository > Clean up to remove the leftover lock.");
                        }
                        if active.as_ref() != Some(&repository.root) {
                            self.notice = view.notice.clone();
                        }
                        else if locked && self.dialog.is_none() {
                            let retry = TOOLBAR_RETRIES.iter().find(|(retried, _)| *retried == action).map(|(_, id)| *id);
                            clean_up_offer = Some((retry, clean_up_question(&repository, Some(action), retry)));
                        }
                    }
                }
                if matches!(action, Action::Branch(
                    BranchAction::Switch | BranchAction::Track | BranchAction::Create
                    | BranchAction::Rename | BranchAction::Delete | BranchAction::Merge
                )) && matches!(view.browser.scope, HistoryScope::Reference(_)) {
                    view.browser.scope = HistoryScope::All;
                }
                if matches!(action, Action::Stash(StashAction::Pop | StashAction::Drop | StashAction::Rename) | Action::Tag(crate::vcs::tags::TagAction::Delete) | Action::Remote(RemoteAction::Rename | RemoteAction::Remove))
                    && matches!(view.browser.scope, HistoryScope::Reference(_))
                {
                    view.browser.scope = HistoryScope::All;
                }
                if matches!(action, Action::Tag(_) | Action::Remote(_) | Action::Worktree(_) | Action::Bisect(_) | Action::Commit | Action::Amend | Action::Fetch | Action::Update | Action::Branch(_) | Action::Submodule(_) | Action::Sequence(_) | Action::Revision(_) | Action::Stash(_)) {
                    view.browser.reload_history();
                }
                let refresh_browser = active.as_ref() == Some(&repository.root);
                if let Some((retry, question)) = clean_up_offer {
                    self.prompt(DialogTarget::CleanUp(repository.clone(), retry), Prompt::Confirm(question));
                }
                if restore_undone_message {
                    self.load_undone_message(repository.clone());
                }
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

use crate::settings::SearchBox;
use crate::vcs::{branches::BranchAction, stashes::StashAction, Action, RemoteCheckout};

pub const WORKSPACE: i32 = 101;
pub const REPOSITORIES: i32 = 102;
pub const ADD_REPO: i32 = 103;
pub const TITLE: i32 = 104;
pub const LOCATION: i32 = 105;
pub const REFRESH: i32 = 106;
pub const FETCH: i32 = 107;
pub const CHANGES_LABEL: i32 = 108;
pub const CHANGES: i32 = 109;
pub const PREPARE: i32 = 110;
pub const UNSTAGE: i32 = 111;
pub const DIFF_LABEL: i32 = 112;
pub const DIFF: i32 = 113;
pub const MESSAGE: i32 = 115;
pub const COMMIT: i32 = 116;
pub const STATUS: i32 = 117;
pub const NEW_WORKSPACE: i32 = 201;
pub const RENAME_WORKSPACE: i32 = 202;
pub const REMOVE_WORKSPACE: i32 = 203;
pub const EXIT: i32 = 204;
pub const OPEN_REPOSITORY: i32 = 205;
pub const REMOVE_REPOSITORY: i32 = 206;
pub const MENU_REFRESH: i32 = 207;
pub const GLOBAL_KEYS: i32 = 208;
pub const WORKSPACE_KEYS: i32 = 209;
pub const REPOSITORY_KEYS: i32 = 210;
pub const SELECT_ALL_CHANGES: i32 = 211;
pub const RETRY_SETTINGS: i32 = 212;
pub const DARK_SCHEME: i32 = 213;
pub const LIGHT_SCHEME: i32 = 214;
pub const REPO_SCHEME: i32 = 215;
pub const INTERFACE_FONT: i32 = 216;
pub const DIFF_FONT: i32 = 217;
pub const FORGET_PASSPHRASE: i32 = 218;
pub const ADD_FROM_URL: i32 = 219;

pub const STAGED: i32 = 118;
pub const LOCAL_PAGE: i32 = 119;
pub const HISTORY_PAGE_BUTTON: i32 = 123;
pub const REF_FILTER: i32 = 124;
pub const REFS: i32 = 125;
pub const STAGED_LABEL: i32 = 126;
pub const DESCRIPTION: i32 = 127;
pub const SPLIT_OLD: i32 = 128;
pub const SPLIT_NEW: i32 = 129;
pub const DIFF_MODE: i32 = 130;
pub const HISTORY_LIST: i32 = 131;
pub const TAB_COMMIT: i32 = 132;
pub const TAB_CHANGES: i32 = 133;
pub const TAB_TREE: i32 = 134;
pub const REVISION_SUMMARY: i32 = 135;
pub const REVISION_FILES: i32 = 136;
pub const REVISION_TITLE: i32 = 137;
pub const LOAD_MORE: i32 = 138;
pub const BRANCH_LABEL: i32 = 139;
pub const OLD_LABEL: i32 = 140;
pub const NEW_LABEL: i32 = 141;
pub const SIDEBAR_TITLE: i32 = 142;
pub const WORKSPACE_LABEL: i32 = 143;
pub const FILE_OPEN: i32 = 144;
pub const CHIP: i32 = 145;
pub const DIFF_HEADER: i32 = 146;
pub const FILES_HEADER: i32 = 147;
pub const SIDEBAR_DIVIDER: i32 = 148;
pub const FILES_DIVIDER: i32 = 149;
pub const INSPECTOR_DIVIDER: i32 = 150;
pub const STAGING_DIVIDER: i32 = 151;
pub const FILE_LIST_MENU: i32 = 152;
pub const PULL: i32 = 153;
pub const PUSH: i32 = 154;
pub const UPDATE: i32 = 155;
pub const FILE_FILTER: i32 = 156;
pub const SEQUENCE_LABEL: i32 = 157;
pub const CONTINUE_SEQUENCE: i32 = 158;
pub const SKIP_SEQUENCE: i32 = 159;
pub const ABORT_SEQUENCE: i32 = 160;
pub const NEW_BRANCH: i32 = 161;
pub const HISTORY_TITLE: i32 = 162;
pub const HISTORY_SEARCH: i32 = 163;
pub const HISTORY_MENU: i32 = 164;
pub const VIEW_LIST: i32 = 220;
pub const VIEW_TREE: i32 = 221;
pub const HIDE_UNTRACKED: i32 = 222;
pub const SHOW_IGNORED: i32 = 223;
pub const SORT_PATH: i32 = 224;
pub const SORT_FILENAME: i32 = 225;
pub const SORT_STATUS: i32 = 226;
pub const SORT_EXTENSION: i32 = 227;
pub const SORT_DESCENDING: i32 = 228;
pub const FILTER_REGEX: i32 = 229;
pub const SHOW_STASHES: i32 = 230;
pub const SHOW_OTHER_REFS: i32 = 231;
pub const SHOW_REMOTES: i32 = 232;
pub const SHOW_TAGS: i32 = 233;
pub const FIRST_PARENT: i32 = 234;
pub const HISTORY_REGEX: i32 = 235;
pub const ACTIVITY_LOG: i32 = 236;
pub const CLEAN_UP: i32 = 237;
pub const SINGLE_MESSAGE_BOX: i32 = 238;
pub const STASH: i32 = 165;
pub const AMEND: i32 = 166;
pub const PUSH_AFTER_COMMIT: i32 = 167;
pub const COMMIT_AND_PUSH: i32 = 168;
pub const REFLOG_PAGE: i32 = 169;
pub const BISECT_LABEL: i32 = 170;
pub const BISECT_GOOD: i32 = 171;
pub const BISECT_BAD: i32 = 172;
pub const BISECT_SKIP: i32 = 173;
pub const BISECT_RESET: i32 = 174;
pub const REFERENCE_REGEX: i32 = 400;
pub const RECENT_REFERENCES: i32 = 401;
pub const RECENT_FILES: i32 = 402;
pub const RECENT_HISTORY: i32 = 403;
pub const RECENT_SEARCH_PICK: i32 = 410;
pub const LFS_FETCH: i32 = 420;
pub const LFS_PULL: i32 = 421;
pub const LFS_PRUNE: i32 = 422;
pub const LFS_LOCKS: i32 = 423;
pub const SEARCH_RANGE_FIRST: i32 = 424;

pub struct SearchControls {
    pub search: SearchBox,
    pub field: i32,
    pub regex: i32,
    pub recent: i32,
}

pub const SEARCH_CONTROLS: [SearchControls; 3] = [
    SearchControls { search: SearchBox::References, field: REF_FILTER, regex: REFERENCE_REGEX, recent: RECENT_REFERENCES },
    SearchControls { search: SearchBox::Files, field: FILE_FILTER, regex: FILTER_REGEX, recent: RECENT_FILES },
    SearchControls { search: SearchBox::History, field: HISTORY_SEARCH, regex: HISTORY_REGEX, recent: RECENT_HISTORY },
];

pub fn search_controls(id: i32) -> Option<&'static SearchControls> {
    SEARCH_CONTROLS.iter().find(|controls| [controls.field, controls.regex, controls.recent].contains(&id))
}

pub const TOOLBAR_BUTTONS: [(i32, Action); 6] = [
    (FETCH, Action::Fetch),
    (PULL, Action::Branch(BranchAction::Pull)),
    (PUSH, Action::Branch(BranchAction::Push)),
    (UPDATE, Action::Update),
    (NEW_BRANCH, Action::Branch(BranchAction::Create)),
    (STASH, Action::Stash(StashAction::Save)),
];

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum ContextCommand {
    Open = 240, Reveal, History, Prepare, Unstage, Ignore, Restore, CopyPath, CopyFullPath,
    Switch, Track, Create, Merge, Pull, Push, Rename, Delete, CopyBranch,
    // These ids are also the windows.rc ids of the floating diff buttons.
    PrimaryLines, DiscardLines,
    CopyLines, CopyLinesAsDiff, SelectAllLines,
    UseMine, UseTheirs, MarkResolved, KeepFile, DeleteFile, MergeTool,
    // TakeOurs, TakeTheirs and TakeBoth are also the windows.rc ids of the floating conflict buttons.
    TakeOurs, TakeTheirs, TakeBoth, TakeBothTheirsFirst,
    SavePatch, CopyPatch, ApplyPatch, FastForward, CopyRevision,
    UpdateSubmodule, OpenSubmodule, SyncSubmodule, CopySubmodulePath, AddSubmodule,
    CheckoutRevision, ResetToHere, CherryPick, RevertRevision, BranchFromRevision,
    StashChanges, StashFiles, StashApply, StashPop, StashDrop, StashRename,
    BranchHere, CopyInfo, TagHere, TagCheckout, TagPush, TagDelete,
    RemoteAdd, RemoteFetch, RemotePrune, RemoteEditUrl, RemoteRename, RemoteRemove,
    IgnoreExtension, IgnoreFolder, StopTracking, PastePatch, CompareLocal, CompareCurrent, Blame, BlameCommit,
    WorktreeAdd, WorktreeOpen, WorktreeRemove, WorktreePrune, BisectGood, BisectBad, LfsLock, LfsUnlock,
    DeleteFromDisk, UndoCommit,
}

impl ContextCommand {
    pub fn menu_group(self) -> u8 {
        use ContextCommand::*;
        match self {
            Open | Reveal | Switch | Track | OpenSubmodule | WorktreeOpen | CheckoutRevision | StashApply | StashPop | TagCheckout => 0,
            History | Pull | Push | FastForward | UpdateSubmodule | SyncSubmodule | TagPush | RemoteFetch | RemotePrune | CompareLocal | CompareCurrent | Blame | BlameCommit => 1,
            Prepare | Unstage | Restore | Create | Merge | PrimaryLines | AddSubmodule | BranchFromRevision | StashChanges | StashFiles | BranchHere | TagHere | RemoteAdd | WorktreeAdd | DeleteFromDisk => 2,
            CherryPick | RevertRevision => 10,
            Ignore | IgnoreExtension | IgnoreFolder | StopTracking | Rename | Delete | DiscardLines | ResetToHere | StashRename | StashDrop | TagDelete | RemoteEditUrl | RemoteRename | RemoteRemove | WorktreeRemove | WorktreePrune | UndoCommit => 3,
            CopyPath | CopyFullPath | CopyBranch | CopyRevision | CopySubmodulePath | CopyInfo => 4,
            CopyLines | CopyLinesAsDiff | SelectAllLines => 5,
            UseMine | UseTheirs | MergeTool => 6,
            MarkResolved | KeepFile | DeleteFile => 7,
            TakeOurs | TakeTheirs | TakeBoth | TakeBothTheirsFirst => 8,
            SavePatch | CopyPatch | ApplyPatch | PastePatch => 9,
            BisectGood | BisectBad => 11,
            LfsLock | LfsUnlock => 12,
        }
    }

    pub fn from_id(id: i32) -> Option<Self> {
        use ContextCommand::*;
        [Open, Reveal, History, Prepare, Unstage, Ignore, Restore, CopyPath, CopyFullPath,
            Switch, Track, Create, Merge, Pull, Push, Rename, Delete, CopyBranch, PrimaryLines, DiscardLines,
            CopyLines, CopyLinesAsDiff, SelectAllLines, UseMine, UseTheirs, MarkResolved, KeepFile, DeleteFile, MergeTool,
            TakeOurs, TakeTheirs, TakeBoth, TakeBothTheirsFirst, SavePatch, CopyPatch, ApplyPatch, FastForward, CopyRevision,
            UpdateSubmodule, OpenSubmodule, SyncSubmodule, CopySubmodulePath, AddSubmodule,
            CheckoutRevision, ResetToHere, CherryPick, RevertRevision, BranchFromRevision,
            StashChanges, StashFiles, StashApply, StashPop, StashDrop, StashRename,
            BranchHere, CopyInfo, TagHere, TagCheckout, TagPush, TagDelete,
            RemoteAdd, RemoteFetch, RemotePrune, RemoteEditUrl, RemoteRename, RemoteRemove,
            IgnoreExtension, IgnoreFolder, StopTracking, PastePatch, CompareLocal, CompareCurrent, Blame, BlameCommit,
            WorktreeAdd, WorktreeOpen, WorktreeRemove, WorktreePrune, BisectGood, BisectBad, LfsLock, LfsUnlock, DeleteFromDisk, UndoCommit]
            .into_iter().find(|command| *command as i32 == id)
    }
}
pub enum Prompt {
    RemoteCheckout { workspace: String },
    ForgetPassphrase(Vec<std::path::PathBuf>),
    ReviewFiles {
        title: String,
        description: String,
        files: std::sync::Arc<super::working_files::WorkingFiles>,
        indices: std::sync::Arc<Vec<usize>>,
    },
    Input {
        title: String,
        description: Option<String>,
        initial: String,
    },
    Folder,
    SavePatch { name: String },
    OpenPatch,
    Confirm(String),
    Details(String),
    Form(Form),
}

pub struct Form {
    pub title: String,
    pub intro: String,
    pub confirm: &'static str,
    pub fields: Vec<Field>,
}

pub enum Field {
    Text { label: &'static str, value: String, lines: u8, required: Option<&'static str>, suggested_from: Option<(usize, fn(&str) -> String)> },
    Check { label: &'static str, checked: bool, enabled_by: Option<usize> },
    Choice { label: &'static str, options: Vec<String>, selected: String, filtered_by: Option<usize>, required: Option<&'static str> },
    Value { label: &'static str, value: String },
    Note(String),
}

impl Form {
    pub fn text(&self, index: usize) -> &str {
        match &self.fields[index] {
            Field::Text { value, .. } | Field::Value { value, .. } | Field::Note(value) => value,
            Field::Choice { selected, .. } => selected,
            Field::Check { .. } => "",
        }
    }

    pub fn checked(&self, index: usize) -> bool {
        matches!(self.fields[index], Field::Check { checked: true, .. })
    }
}

pub enum PromptAnswer {
    Text(String),
    RemoteCheckout(RemoteCheckout),
    Form(Form),
}

pub enum Event {
    Context { control: i32, point: Option<(i32, i32)>, shortcut: Option<ContextCommand> },
    Command(i32),
    Selection(i32),
    ToggleFolder(std::sync::Arc<super::working_files::WorkingFiles>, usize, String),
    FoldersDropped(Vec<std::path::PathBuf>),
    PatchDropped(std::path::PathBuf),
    Resize,
    SessionLayoutChanged,
    Close,
    Wake,
    RenderDiff,
    DiffPointer,
    CopyDiff { control: i32, as_diff: bool },
    ReturnedToApp,
    ToggleReferenceGroup { row: usize, expand: Option<bool> },
    RememberSearch(SearchBox),
}

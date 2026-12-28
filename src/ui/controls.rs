#[cfg(any(windows, target_os = "macos"))]
#[path = "desktop_controls.rs"]
mod native;
#[cfg(any(windows, target_os = "macos"))]
pub use native::*;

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
    RestoreFileVersion, RestoreFileParent, SetUpstream, CleanUpBranches, PushBranches, PushTags,
    RebaseOnto, RebaseOntoRevision, InteractiveRebase, ResetAllChanges, CleanUntracked, RepositoryInfo,
    StageAll, UnstageAll, OpenTerminal, RemoveSubmodule, EditSubmodule, UpdateSubmoduleToLatest,
}

impl ContextCommand {
    pub fn menu_group(self) -> u8 {
        use ContextCommand::*;
        match self {
            Open | Reveal | OpenTerminal | Switch | Track | OpenSubmodule | WorktreeOpen | CheckoutRevision | StashApply | StashPop | TagCheckout | RepositoryInfo => 0,
            History | Pull | Push | PushBranches | PushTags | SetUpstream | FastForward | UpdateSubmodule | UpdateSubmoduleToLatest | SyncSubmodule | TagPush | RemoteFetch | RemotePrune | CompareLocal | CompareCurrent | Blame | BlameCommit => 1,
            Prepare | Unstage | StageAll | UnstageAll | Restore | Create | Merge | RebaseOnto | PrimaryLines | AddSubmodule | BranchFromRevision | StashChanges | StashFiles | BranchHere | TagHere | RemoteAdd | WorktreeAdd | DeleteFromDisk | RestoreFileVersion | RestoreFileParent => 2,
            CherryPick | RevertRevision | RebaseOntoRevision | InteractiveRebase => 10,
            Ignore | IgnoreExtension | IgnoreFolder | StopTracking | Rename | Delete | DiscardLines | ResetToHere | StashRename | StashDrop | TagDelete | EditSubmodule | RemoveSubmodule | RemoteEditUrl | RemoteRename | RemoteRemove | WorktreeRemove | WorktreePrune | UndoCommit | CleanUpBranches | ResetAllChanges | CleanUntracked => 3,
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

    #[cfg(any(windows, target_os = "macos"))]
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
            WorktreeAdd, WorktreeOpen, WorktreeRemove, WorktreePrune, BisectGood, BisectBad, LfsLock, LfsUnlock, DeleteFromDisk, UndoCommit,
            RestoreFileVersion, RestoreFileParent, SetUpstream, CleanUpBranches, PushBranches, PushTags,
            RebaseOnto, RebaseOntoRevision, InteractiveRebase, ResetAllChanges, CleanUntracked, RepositoryInfo, StageAll, UnstageAll, OpenTerminal, RemoveSubmodule, EditSubmodule, UpdateSubmoduleToLatest]
            .into_iter().find(|command| *command as i32 == id)
    }
}
pub enum Prompt {
    #[cfg(any(windows, target_os = "macos"))]
    RemoteCheckout { workspace: String, defaults: crate::vcs::CheckoutDefaults },
    #[cfg(any(windows, target_os = "macos"))]
    ForgetPassphrase(Vec<std::path::PathBuf>),
    ReviewFiles {
        title: String,
        description: String,
        files: std::sync::Arc<super::working_files::WorkingFiles>,
        indices: std::sync::Arc<Vec<usize>>,
    },
    #[cfg(any(windows, target_os = "macos"))]
    Input {
        title: String,
        description: Option<String>,
        initial: String,
    },
    #[cfg(any(windows, target_os = "macos"))]
    Folder,
    SavePatch { name: String },
    #[cfg(any(windows, target_os = "macos"))]
    OpenPatch,
    Confirm(String),
    #[cfg(any(windows, target_os = "macos"))]
    Details { title: String, text: String },
    Form(Form),
}

#[derive(Clone, Copy)]
pub enum FormButton {
    Accept(&'static str),
    Destructive(&'static str),
}

impl FormButton {
    pub fn label(self) -> &'static str {
        match self {
            Self::Accept(label) | Self::Destructive(label) => label,
        }
    }

    pub fn cancel_by_default(self) -> bool {
        matches!(self, Self::Destructive(_))
    }
}

#[test]
fn destructive_forms_default_to_cancel_regardless_of_button_text() {
    assert!(FormButton::Destructive("Continue").cancel_by_default());
    assert!(!FormButton::Accept("Continue").cancel_by_default());
}

pub struct Form {
    pub title: String,
    pub intro: String,
    pub confirm: FormButton,
    pub fields: Vec<Field>,
}

type SuggestedValue = (usize, fn(&str) -> String);

pub enum Field {
    Text { label: &'static str, value: String, lines: u8, required: Option<&'static str>, suggested_from: Option<SuggestedValue> },
    Check { label: &'static str, checked: bool, enabled_by: Option<usize> },
    Choice { label: &'static str, options: Vec<String>, selected: String, filtered_by: Option<usize>, required: Option<&'static str> },
    Value { label: &'static str, value: String },
    Note(String),
    Checklist { label: &'static str, items: Vec<ChecklistItem>, required: Option<&'static str> },
    Todo(Vec<crate::vcs::rebase::TodoItem>),
}

pub struct ChecklistItem {
    pub value: String,
    pub label: String,
    pub checked: bool,
}

impl Form {
    pub fn text(&self, index: usize) -> &str {
        match &self.fields[index] {
            Field::Text { value, .. } | Field::Value { value, .. } | Field::Note(value) => value,
            Field::Choice { selected, .. } => selected,
            Field::Check { .. } | Field::Checklist { .. } | Field::Todo(_) => "",
        }
    }

    pub fn checked_values(&self, index: usize) -> Vec<String> {
        match &self.fields[index] {
            Field::Checklist { items, .. } => items.iter().filter(|item| item.checked).map(|item| item.value.clone()).collect(),
            _ => Vec::new(),
        }
    }

    pub fn todo(&self, index: usize) -> Vec<crate::vcs::rebase::TodoItem> {
        match &self.fields[index] {
            Field::Todo(items) => items.clone(),
            _ => Vec::new(),
        }
    }

    pub fn checked(&self, index: usize) -> bool {
        matches!(self.fields[index], Field::Check { checked: true, .. })
    }
}

use super::*;
use crate::vcs::branches::{self, BranchAction, BranchOptions, MergeKind, MERGE_KINDS};
use crate::vcs::history::{History, Reference};
use crate::vcs::revisions::{self, Replay, ResetMode, RevisionAction, RevisionRequest, MAINLINE_PARENTS, RESET_MODES};
use crate::vcs::stashes::{self, StashAction, StashRequest};
use crate::vcs::tags::{self, TagAction, TagRequest};
use crate::vcs::remotes::{self, Remote, RemoteAction, RemoteRequest};
use crate::vcs::blame::{self, BlameRequest};
use crate::vcs::worktrees::{self, WorktreeAction, WorktreeRequest};
use crate::vcs::bisect::{self, BisectMark};
use crate::vcs::lfs::LfsAction;
use crate::vcs::submodules::{self, Addition, InsideChanges, Submodule, SubmoduleAction, SubmoduleState};
use crate::vcs::{can_save_as_patch, Change, IgnoreRule, PatchSource, Resolution};

const MERGE_OPTION_FIELD: usize = 2;
const RESET_MODE_FIELD: usize = 2;
const CHECKOUT_AUTOSTASH_FIELD: usize = 2;
const REPLAY_NO_COMMIT_FIELD: usize = 1;
const CHERRY_PICK_ORIGIN_FIELD: usize = 2;
const COPY_DESTINATION_FIELD: usize = 1;
const COPY_MESSAGE_FIELD: usize = 2;
const NEW_BRANCH_NAME_FIELD: usize = 1;
const NEW_BRANCH_CHECKOUT_FIELD: usize = 2;
const TAG_NAME_FIELD: usize = 1;
const TAG_MESSAGE_FIELD: usize = 2;
const TAG_PUSH_FIELD: usize = 3;
const TAG_REMOTE_FIELD: usize = 4;
const TAG_DELETE_REMOTE_FIELD: usize = 0;
const TAG_DELETE_REMOTE_CHOICE: usize = 1;
const PUSH_TAGS_FIELD: usize = 0;
const REMOTE_NAME_FIELD: usize = 0;
const REMOTE_URL_FIELD: usize = 1;
const REMOTE_FETCH_FIELD: usize = 2;
const REMOTE_PUSH_FIELD: usize = 3;
const REMOTE_EDITED_FIELD: usize = 1;
const STASH_UNTRACKED_FIELD: usize = 1;
const STASH_KEEP_STAGED_FIELD: usize = 2;

#[derive(Clone)]
struct HeadCommit {
    pushed_to: Option<String>,
}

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
        summary: String,
        has_merge: bool,
        branch: Option<String>,
        info: String,
        head_commit: Option<HeadCommit>,
    },
    Submodule(Option<Submodule>),
    Stash(Option<Reference>),
    Tag(Reference),
    NewRemote { push_branch: Option<String>, push_after: bool },
    Remote(Remote),
    RevisionFile(BlameRequest),
    NewWorktree,
    Worktree(Reference),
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
    revision: Option<RevisionRequest>,
    stash: Option<StashRequest>,
    tag: Option<TagRequest>,
    remote: Option<RemoteRequest>,
    worktree: Option<WorktreeRequest>,
    submodule_discard: SubmoduleDiscard,
}

#[derive(Clone, PartialEq, Eq)]
enum SubmoduleDiscard {
    Unchecked,
    Reset { paths: Vec<String>, wipe_inside: bool },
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

    fn revision_action(self) -> Option<RevisionAction> {
        Some(match self {
            Self::ResetToHere => RevisionAction::Reset,
            Self::CheckoutRevision => RevisionAction::Checkout,
            Self::CherryPick => RevisionAction::CherryPick,
            Self::RevertRevision => RevisionAction::Revert,
            Self::BranchFromRevision => RevisionAction::Copy,
            Self::BranchHere => RevisionAction::NewBranch,
            Self::UndoCommit => RevisionAction::Undo,
            _ => return None,
        })
    }
}

impl ContextSelection {
    pub(super) fn update_menu(&self, window: &Window, view: &RepositoryView, dialog_open: bool) {
        let current = match &self.target {
            Target::Files { files, .. } => window.shows_files(files),
            Target::Branch { .. } | Target::Revisions { .. } | Target::Submodule(_) | Target::Stash(_) | Target::Tag(_) | Target::NewRemote { .. } | Target::Remote(_) | Target::RevisionFile(_) | Target::NewWorktree | Target::Worktree(_) | Target::FileList => true,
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
        if let Some(action) = command.revision_action() {
            return Some(Action::Revision(action));
        }
        if matches!(command, ApplyPatch | PastePatch) {
            return Some(Action::ApplyPatch);
        }
        match command {
            UpdateSubmodule => return Some(Action::Submodule(SubmoduleAction::Update)),
            SyncSubmodule => return Some(Action::Submodule(SubmoduleAction::Sync)),
            AddSubmodule => return Some(Action::Submodule(SubmoduleAction::Add)),
            StashChanges | StashFiles => return Some(Action::Stash(StashAction::Save)),
            StashApply => return Some(Action::Stash(StashAction::Apply)),
            StashPop => return Some(Action::Stash(StashAction::Pop)),
            StashDrop => return Some(Action::Stash(StashAction::Drop)),
            StashRename => return Some(Action::Stash(StashAction::Rename)),
            TagHere => return Some(Action::Tag(TagAction::Create)),
            TagCheckout => return Some(Action::Tag(TagAction::Checkout)),
            TagPush => return Some(Action::Tag(TagAction::Push)),
            TagDelete => return Some(Action::Tag(TagAction::Delete)),
            RemoteAdd => return Some(Action::Remote(RemoteAction::Add)),
            RemoteEditUrl => return Some(Action::Remote(RemoteAction::EditUrl)),
            RemoteRename => return Some(Action::Remote(RemoteAction::Rename)),
            RemoteRemove => return Some(Action::Remote(RemoteAction::Remove)),
            RemoteFetch => return Some(Action::Remote(RemoteAction::Fetch)),
            RemotePrune => return Some(Action::Remote(RemoteAction::Prune)),
            WorktreeAdd => return Some(Action::Worktree(WorktreeAction::Add)),
            WorktreeRemove => return Some(Action::Worktree(WorktreeAction::Remove)),
            WorktreePrune => return Some(Action::Worktree(WorktreeAction::Prune)),
            BisectGood => return Some(Action::Bisect(BisectMark::Good)),
            BisectBad => return Some(Action::Bisect(BisectMark::Bad)),
            LfsLock => return Some(Action::Lfs(LfsAction::Lock)),
            LfsUnlock => return Some(Action::Lfs(LfsAction::Unlock)),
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
            Ignore => Action::Ignore(IgnoreRule::File),
            IgnoreExtension => Action::Ignore(IgnoreRule::Extension),
            IgnoreFolder => Action::Ignore(IgnoreRule::Folder),
            StopTracking => Action::Ignore(IgnoreRule::StopTracking),
            Restore if self.repository.kind == ProviderKind::Git => Action::Discard,
            Restore => Action::Revert,
            UseMine => Action::Resolve(Resolution::Mine),
            UseTheirs => Action::Resolve(Resolution::Theirs),
            MarkResolved => Action::Resolve(Resolution::Resolved),
            KeepFile => Action::Resolve(Resolution::KeepFile),
            DeleteFile => Action::Resolve(Resolution::DeleteFile),
            DeleteFromDisk => Action::DeleteFromDisk,
            _ => return None,
        })
    }

    fn keyboard_command(&self, command: ContextCommand, ready: bool) -> Option<ContextCommand> {
        use ContextCommand::*;
        if !matches!(command, Prepare | Unstage | DeleteFromDisk) {
            return Some(command);
        }
        let entries = self.entries(ready);
        let offered = |candidate: ContextCommand| entries.iter().any(|(entry, _, enabled)| *entry == candidate && *enabled);
        if command != DeleteFromDisk {
            return offered(command).then_some(command);
        }
        let Target::Files { areas, .. } = &self.target else {
            return None;
        };
        let only_unversioned = areas.iter().all(|area| matches!(area, Area::Untracked | Area::Ignored));
        if offered(Restore) {
            Some(Restore)
        }
        else {
            (only_unversioned && offered(DeleteFromDisk)).then_some(DeleteFromDisk)
        }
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
                if let Some(current_name) = destination.filter(|_| !checked_out && self.repository.kind == ProviderKind::Git) {
                    add(CompareCurrent, format!("Compare with {current_name}"));
                }
                add(CopyBranch, "Copy Branch Name\tCtrl+C".into());
                if diverged {
                    if let Some(entry) = entries.iter_mut().find(|(command, ..)| *command == FastForward) {
                        entry.2 = false;
                    }
                }
            }
            Target::Revisions { ids, branch, head_commit, .. } => {
                let single = ids.len() == 1;
                let count = ids.len();
                if self.repository.kind == ProviderKind::Git {
                    if let Some(head_commit) = head_commit {
                        add(UndoCommit, if head_commit.pushed_to.is_some() { "Undo Commit…" } else { "Undo Commit" }.into());
                    }
                    if single {
                        add(CheckoutRevision, "Checkout Commit…".into());
                        add(BranchHere, "New Branch Here…".into());
                        add(TagHere, "New Tag Here…".into());
                        add(ResetToHere, format!("Reset '{}' to Here…", branch.as_deref().unwrap_or("HEAD")));
                        add(CompareLocal, "Compare with Local Changes".into());
                        add(BisectGood, "Bisect: Mark Good".into());
                        add(BisectBad, "Bisect: Mark Bad".into());
                    }
                    add(CherryPick, if single { "Cherry-pick Commit…".into() } else { format!("Cherry-pick {count} Commits…") });
                    add(RevertRevision, if single { "Revert Commit…".into() } else { format!("Revert {count} Commits…") });
                }
                else {
                    if single {
                        add(BranchFromRevision, "Create Branch/Tag from Revision…".into());
                        add(CheckoutRevision, "Update Working Copy to Revision…".into());
                        add(ResetToHere, "Revert to This Revision…".into());
                    }
                    add(RevertRevision, if single { "Revert Changes from This Revision…".into() } else { format!("Revert Changes from {count} Revisions…") });
                }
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
                add(CopyInfo, if single { "Copy Info".into() } else { format!("Copy Info for {count} {items}") });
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
            Target::Stash(None) => add(StashChanges, "Stash Changes…".into()),
            Target::Stash(Some(_)) => {
                add(StashApply, "Apply Stash".into());
                add(StashPop, "Pop Stash".into());
                add(StashRename, "Rename Stash…".into());
                add(StashDrop, "Drop Stash…".into());
                add(SavePatch, "Save as Patch…".into());
                add(CopyPatch, "Copy as Patch".into());
                add(CopyBranch, "Copy Stash Message\tCtrl+C".into());
            }
            Target::Tag(tag) => {
                let name = &tag.name;
                add(TagCheckout, format!("Check Out {name}…"));
                add(TagPush, format!("Push {name}…"));
                add(TagDelete, format!("Delete {name}…"));
                add(CopyBranch, "Copy Tag Name\tCtrl+C".into());
            }
            Target::NewRemote { .. } => add(RemoteAdd, "Add Remote…".into()),
            Target::NewWorktree => {
                add(WorktreeAdd, "New Worktree…".into());
                add(WorktreePrune, "Prune Worktrees".into());
            }
            Target::Worktree(_) => {
                add(WorktreeOpen, "Open as Tab".into());
                add(WorktreeRemove, "Remove Worktree…".into());
                add(WorktreePrune, "Prune Worktrees".into());
                add(CopyBranch, "Copy Path\tCtrl+C".into());
            }
            Target::RevisionFile(request) => add(Blame, format!("Blame {}", crate::ui::working_files::filename(&request.path))),
            Target::Remote(remote) => {
                let name = &remote.name;
                add(RemoteFetch, format!("Fetch {name}"));
                add(RemotePrune, format!("Prune {name}"));
                add(RemoteEditUrl, format!("Edit URL of {name}…"));
                add(RemoteRename, format!("Rename {name}…"));
                add(RemoteRemove, format!("Remove {name}…"));
                add(CopyBranch, "Copy Remote URL\tCtrl+C".into());
            }
            Target::FileList => {
                add(ApplyPatch, "Apply Patch…".into());
                add(PastePatch, "Apply Patch from Clipboard\tCtrl+V".into());
            }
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
                    add(Prepare, "Stage\tEnter".into());
                }
                if git && all(Area::Staged) {
                    add(Unstage, "Unstage\tEnter".into());
                }
                if git && areas.iter().all(|area| matches!(area, Area::Working | Area::Staged | Area::Untracked)) {
                    add(StashFiles, "Stash Selected Files…".into());
                }
                if !git && all(Area::Untracked) {
                    add(Prepare, "Add".into());
                }
                if !git && all(Area::Missing) {
                    add(Prepare, "Mark Deleted".into());
                }
                if single && all(Area::Untracked) {
                    for (command, rule, label) in [
                        (Ignore, IgnoreRule::File, "Ignore {}"),
                        (IgnoreExtension, IgnoreRule::Extension, "Ignore *.{}"),
                        (IgnoreFolder, IgnoreRule::Folder, "Ignore Folder {}/"),
                    ] {
                        if let Ok(entry) = rule.entry(&first.path) {
                            add(command, label.replace("{}", &entry.name));
                        }
                    }
                }
                if git && single && first.previous_path.is_none() && areas.iter().all(|area| matches!(area, Area::Working | Area::Staged)) {
                    add(StopTracking, "Stop Tracking and Ignore".into());
                }
                if git && files.status.lfs && !areas.iter().any(|area| matches!(area, Area::Untracked | Area::Ignored)) {
                    add(LfsLock, "LFS: Lock".into());
                    add(LfsUnlock, "LFS: Unlock".into());
                }
                if git && all(Area::Working) {
                    add(Restore, "Discard Unstaged Changes…\tDel".into());
                }
                if !git
                    && areas
                        .iter()
                        .all(|area| matches!(area, Area::Versioned | Area::Missing))
                {
                    add(Restore, "Revert Changes…\tDel".into());
                }
                let on_disk = indices.iter().all(|&index| {
                    let change = &files.status.changes[index];
                    change.status != "Deleted" && !matches!(change.area, Area::Missing | Area::Blocked)
                });
                if on_disk {
                    let deletes_on_key = areas.iter().all(|area| matches!(area, Area::Untracked | Area::Ignored));
                    add(DeleteFromDisk, if deletes_on_key { "Delete…\tDel" } else { "Delete…" }.into());
                }
                if single && !matches!(first.area, Area::Untracked | Area::Ignored | Area::Missing) {
                    add(Blame, format!("Blame {}", crate::ui::working_files::filename(&first.path)));
                }
                add(CopyPath, "Copy Path\tCtrl+C".into());
                add(CopyFullPath, "Copy Full Path\tCtrl+Shift+C".into());
                if areas.iter().all(|&area| can_save_as_patch(self.repository.kind, area)) {
                    add(SavePatch, "Save as Patch…".into());
                    add(CopyPatch, "Copy as Patch".into());
                }
                add(ApplyPatch, "Apply Patch…".into());
                add(PastePatch, "Apply Patch from Clipboard\tCtrl+V".into());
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
            self.blame_commit = (control == DIFF).then(|| self.window.blame_commit_at(point)).flatten();
            if let Some(commit) = &self.blame_commit {
                entries.push((ContextCommand::BlameCommit, format!("Show Commit {commit} in History"), true));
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
                if branch.group == "Stashes" {
                    (Target::Stash(Some(branch)), point)
                }
                else if branch.group == "Tags" {
                    (Target::Tag(branch), point)
                }
                else if branch.group == "Worktrees" {
                    (Target::Worktree(branch), point)
                }
                else {
                    let current = log.current_branch().map(|branch| branch.target.clone());
                    (Target::Branch { branch, current }, point)
                }
            }
            else if let Some((submodule, point)) = self.window.context_submodule(point) {
                (Target::Submodule(submodule), point)
            }
            else if let Some(("Worktrees", point)) = self.window.context_group(point) {
                (Target::NewWorktree, point)
            }
            else if let Some((name, point)) = self.window.context_remote(point) {
                match name {
                    Some(name) => {
                        let url = log.remotes.iter().find(|remote| remote.name == name).map_or_else(String::new, |remote| remote.url.clone());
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
            let (Some(log), Some(files), Some(file)) = (&browser.log, &browser.files, browser.file) else {
                return;
            };
            let Some(node) = files.nodes.get(file).filter(|node| !node.directory) else {
                return;
            };
            let revision = match browser.comparison().filter(|_| browser.tab == Inspector::Changes) {
                Some(comparison) => comparison.target,
                None => browser.revision.and_then(|row| log.revisions.get(row)).map(|revision| revision.id.clone()),
            };
            let svn_url = if browser.tab == Inspector::Tree && !node.file.object.is_empty() {
                node.file.object.clone()
            }
            else {
                crate::vcs::history::escaped_url(&log.root_url, &node.file.path)
            };
            (Target::RevisionFile(BlameRequest { path: node.file.path.clone(), svn_url, revision }), point)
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
            let selected: Vec<_> = rows.iter().filter_map(|&row| log.revisions.get(row)).collect();
            let Some(first) = selected.first() else {
                return;
            };
            let summary = if selected.len() == 1 {
                format!("{}  {}", revisions::short(&first.id), first.subject)
            }
            else {
                format!("{} revisions", selected.len())
            };
            let stash = log
                .references
                .iter()
                .find(|reference| reference.group == "Stashes" && selected.len() == 1 && reference.target == first.id);
            let target = if let Some(stash) = stash {
                Target::Stash(Some(stash.clone()))
            }
            else {
                Target::Revisions {
                    ids: selected.iter().map(|revision| revision.id.clone()).collect(),
                    summary,
                    has_merge: selected.iter().any(|revision| revision.parents.len() > 1),
                    branch: log.current_branch().map(|branch| branch.name.clone()),
                    info: selected
                        .iter()
                        .map(|revision| format!("{} {}\r\nAuthor: {} <{}>\r\nDate: {}", revision.id, revision.subject, revision.author, revision.email, revision.date))
                        .collect::<Vec<_>>()
                        .join("\r\n\r\n"),
                    head_commit: log.current_branch().filter(|branch| selected.len() == 1 && first.refs.split(", ").any(|name| name == branch.name)).map(|branch| HeadCommit {
                        pushed_to: branch.upstream.as_ref().filter(|upstream| upstream.ahead == 0).map(|upstream| upstream.name.clone()),
                    }),
                }
            };
            (target, point)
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
            (Target::Stash(_), Some(ContextCommand::CopyRevision)) => Some(ContextCommand::CopyBranch),
            (_, shortcut) => shortcut,
        };
        let selection = ContextSelection {
            keys: self.settings.effective_keys(&repository.root).to_owned(),
            repository,
            target,
        };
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

    fn remotes(&self, repository: &Repository) -> Vec<String> {
        self.views[&repository.root].browser.log.as_ref().map_or_else(Vec::new, |log| log.remotes.iter().map(|remote| remote.name.clone()).collect())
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
        let svn = repository.kind == ProviderKind::Svn;
        let row = browser.log.as_ref().and_then(|log| log.revisions.iter().position(|revision| if svn { revision.id == commit } else { revision.id.starts_with(&commit) }));
        match row {
            Some(row) => {
                browser.page = Page::History;
                browser.selected_revisions = vec![row];
                browser.select_revision(Some(row));
            }
            None if !svn => browser.show_history(HistoryScope::Reference(commit)),
            None => {
                self.notice = format!("r{commit} is older than the loaded history. Load older revisions to see it.");
                return;
            }
        }
        browser.select_tab(Inspector::Commit);
        self.update_browser();
    }

    pub(super) fn add_remote_to_push(&mut self, repository: Repository) {
        let push_branch = self.views[&repository.root].browser.log.as_deref().and_then(unpushed_branch);
        let selection = ContextSelection {
            keys: self.settings.effective_keys(&repository.root).to_owned(),
            target: Target::NewRemote { push_branch, push_after: true },
            repository,
        };
        self.context_command(selection, ContextCommand::RemoteAdd);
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
        if matches!(command, CompareLocal | CompareCurrent) {
            let browser = &mut self.views.get_mut(&selection.repository.root).unwrap().browser;
            match &selection.target {
                Target::Revisions { ids, .. } => browser.compare = Some(Comparison { base: ids[0].clone(), target: None }),
                Target::Branch { branch, current: Some(current) } => {
                    let current_name = current.strip_prefix("refs/heads/").unwrap_or(current);
                    browser.show_history(HistoryScope::Reference(format!("{current_name}...{}", branch.name)));
                    browser.compare = Some(Comparison { base: current.clone(), target: Some(branch.target.clone()) });
                }
                _ => return,
            }
            browser.select_tab(Inspector::Changes);
            browser.refresh_file_source();
            self.update_browser();
            return;
        }
        if command == Blame {
            let request = match &selection.target {
                Target::RevisionFile(request) => request.clone(),
                Target::Files { files, indices, .. } => {
                    let path = files.status.changes[indices[0]].path.clone();
                    BlameRequest { svn_url: String::new(), path, revision: None }
                }
                _ => return,
            };
            self.start_blame(selection.repository, selection.keys, request);
            return;
        }
        if command == PastePatch {
            self.read_patch(selection.repository, PatchOrigin::Clipboard);
            return;
        }
        if command == WorktreeOpen {
            if let Target::Worktree(worktree) = &selection.target {
                let workspace = self.settings.workspace().name.clone();
                self.add_repositories_to_workspace(&workspace, vec![Repository { root: PathBuf::from(&worktree.target), kind: ProviderKind::Git }]);
            }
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
                    Push => Some(Prompt::Form(Form {
                        title: "Push".into(),
                        intro: format!("Push {name} to {upstream} in {repo}"),
                        confirm: "Push",
                        fields: vec![Field::Check { label: "Include &tags", checked: self.settings.branch.push_tags, enabled_by: None }],
                    })),
                    _ => None,
                }
            }
            _ if matches!(command, StashChanges | StashFiles) => {
                let untracked_selected = matches!(&selection.target, Target::Files { areas, .. } if areas.contains(&Area::Untracked));
                let intro = if command == StashFiles {
                    format!("Stash the selected files in {} and remove their changes from the working copy", selection.repository.name())
                }
                else {
                    format!("Stash all local changes in {} and remove them from the working copy", selection.repository.name())
                };
                Some(Prompt::Form(Form {
                    title: "Stash".into(),
                    intro,
                    confirm: "Stash",
                    fields: vec![
                        Field::Text { label: "&Message:", value: String::new(), lines: 1, required: None, suggested_from: None },
                        Field::Check { label: "Include &untracked files", checked: untracked_selected, enabled_by: None },
                        Field::Check { label: "&Keep staged changes", checked: false, enabled_by: None },
                    ],
                }))
            }
            Target::NewRemote { push_branch, push_after } => {
                let first = self.remotes(&selection.repository).is_empty();
                let mut fields = vec![
                    Field::Text { label: "&Name:", value: if first { "origin".into() } else { String::new() }, lines: 1, required: Some("Enter a remote name."), suggested_from: None },
                    Field::Text { label: "&URL:", value: String::new(), lines: 1, required: Some("Enter the remote URL."), suggested_from: None },
                    Field::Check { label: "&Fetch after adding", checked: true, enabled_by: None },
                ];
                if let Some(branch) = push_branch {
                    fields.push(Field::Check { label: "&Push after adding", checked: *push_after, enabled_by: None });
                    fields.push(Field::Note(format!("Pushing sets the remote as the upstream of {branch}.")));
                }
                let intro = if *push_after {
                    format!("{} has no remote to push to. Add one.", selection.repository.name())
                }
                else {
                    format!("Add a remote to {}", selection.repository.name())
                };
                Some(Prompt::Form(Form { title: "Add remote".into(), intro, confirm: "Add", fields }))
            }
            Target::NewWorktree if command == WorktreeAdd => Some(Prompt::Form(Form {
                title: "New worktree".into(),
                intro: format!("Check out a branch of {} in another folder", selection.repository.name()),
                confirm: "Create",
                fields: vec![
                    Field::Text { label: "&Branch:", value: String::new(), lines: 1, required: Some("Enter a branch name."), suggested_from: None },
                    Field::Check { label: "&Create a new branch", checked: false, enabled_by: None },
                    Field::Text {
                        label: "&Folder:",
                        value: String::new(),
                        lines: 1,
                        required: Some("Enter a folder for the worktree."),
                        suggested_from: Some((0, worktrees::suggested_folder)),
                    },
                    Field::Note("A relative folder starts from the repository folder.".into()),
                ],
            })),
            Target::Worktree(worktree) if command == WorktreeRemove => Some(Prompt::Form(Form {
                title: "Remove worktree".into(),
                intro: format!("Remove {}", worktree.target),
                confirm: "Remove",
                fields: vec![
                    Field::Check { label: "&Force, discarding uncommitted changes in it", checked: false, enabled_by: None },
                    Field::Note("The folder is deleted. Its branch stays.".into()),
                ],
            })),
            Target::Remote(remote) if command == RemoteEditUrl => Some(Prompt::Form(Form {
                title: "Edit remote URL".into(),
                intro: format!("Change where {} fetches from and pushes to", remote.name),
                confirm: "Save",
                fields: vec![
                    Field::Value { label: "Remote:", value: remote.name.clone() },
                    Field::Text { label: "&URL:", value: remote.url.clone(), lines: 1, required: Some("Enter the remote URL."), suggested_from: None },
                ],
            })),
            Target::Remote(remote) if command == RemoteRename => Some(Prompt::Form(Form {
                title: "Rename remote".into(),
                intro: format!("New name for {} in {}", remote.name, selection.repository.name()),
                confirm: "Rename",
                fields: vec![Field::Text { label: "&Name:", value: remote.name.clone(), lines: 1, required: Some("Enter a remote name."), suggested_from: None }],
            })),
            Target::Remote(remote) if command == RemoteRemove => Some(Prompt::Confirm(format!(
                "Remove remote {} from {}?\n\nIts remote-tracking branches are removed too.",
                remote.name,
                selection.repository.name()
            ))),
            _ if matches!(command, TagHere | TagPush | TagDelete | TagCheckout) => tag_prompt(&selection, command, &self.remotes(&selection.repository)),
            Target::Stash(Some(stash)) if command == StashDrop => Some(Prompt::Confirm(format!(
                "Drop {} in {}?\n\nIts changes are lost.",
                stash.name,
                selection.repository.name()
            ))),
            Target::Stash(Some(stash)) if command == StashRename => Some(Prompt::Form(Form {
                title: "Rename stash".into(),
                intro: format!("New message for {}", stash.name.split_once("  ").map_or(stash.name.as_str(), |(label, _)| label)),
                confirm: "Rename",
                fields: vec![Field::Text {
                    label: "&Message:",
                    value: stashes::message_of(&stash.name).to_owned(),
                    lines: 1,
                    required: Some("Enter a stash message."),
                    suggested_from: None,
                }],
            })),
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
            Target::Files { files, indices, .. } if command == DeleteFromDisk => Some(Prompt::ReviewFiles {
                title: "Delete files".into(),
                description: format!("Move the listed files in {} to the Recycle Bin?", selection.repository.name()),
                files: files.clone(),
                indices: indices.clone(),
            }),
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
        let options = BranchOptions { checkout: true, autostash: false, merge: self.settings.branch.merge, push_tags: self.settings.branch.push_tags };
        let revision = command.revision_action().map(|action| default_revision_request(action, self.settings.branch.autostash));
        let prompt = prompt.or_else(|| revision_prompt(&selection, command, self.settings.branch.autostash, self.settings.branch.checkout));
        let stash = match (&selection.target, command) {
            (Target::Stash(Some(stash)), StashApply) => Some(StashRequest::Apply { hash: stash.target.clone() }),
            (Target::Stash(Some(stash)), StashPop) => Some(StashRequest::Pop { hash: stash.target.clone() }),
            (Target::Stash(Some(stash)), StashDrop) => Some(StashRequest::Drop { hash: stash.target.clone() }),
            _ => None,
        };
        let tag = match (&selection.target, command) {
            (Target::Tag(tag), TagCheckout) => Some(TagRequest::Checkout { name: tag.name.clone() }),
            _ => None,
        };
        let remote = match (&selection.target, command) {
            (Target::Remote(remote), RemoteFetch) => Some(RemoteRequest::Fetch { name: remote.name.clone() }),
            (Target::Remote(remote), RemotePrune) => Some(RemoteRequest::Prune { name: remote.name.clone() }),
            (Target::Remote(remote), RemoteRemove) => Some(RemoteRequest::Remove { name: remote.name.clone() }),
            _ => None,
        };
        let worktree = (command == WorktreePrune).then_some(WorktreeRequest::Prune);
        let request = ContextRequest { selection, command, options, addition: None, revision, stash, tag, remote, worktree, submodule_discard: SubmoduleDiscard::Unchecked };
        if command == Merge {
            self.check_merge(request);
            return;
        }
        match (prompt, &request.selection.target) {
            (Some(Prompt::Form(mut form)), Target::Revisions { ids, .. })
                if matches!(command, CherryPick | RevertRevision) && request.selection.repository.kind == ProviderKind::Git =>
            {
                let ids = ids.clone();
                let reverting = command == RevertRevision;
                let (repository, keys) = (request.selection.repository.clone(), request.selection.keys.clone());
                form.fields.push(Field::Note(String::new()));
                self.preview_form(request, form, "Checking for conflicts", move || revisions::replay_preview(&repository, &keys, &ids, reverting));
            }
            (Some(Prompt::Form(form)), Target::Revisions { ids, .. }) if command == ResetToHere => {
                let target = ids[0].clone();
                let (repository, keys) = (request.selection.repository.clone(), request.selection.keys.clone());
                self.preview_form(request, form, "Checking what Hard Reset would discard", move || {
                    revisions::hard_reset_preview(&repository, &keys, &target)
                });
            }
            (Some(prompt), _) => self.prompt(DialogTarget::Context(request), prompt),
            (None, _) => self.run_context(request, String::new()),
        }
    }

    pub(super) fn run_context(&mut self, request: ContextRequest, value: String) {
        use ContextCommand::*;
        if request.submodule_discard == SubmoduleDiscard::Unchecked
            && request.selection.action(request.command) == Some(Action::Discard)
        {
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
        let stash_retry = (!request.options.autostash
            && request.command.branch_action().is_some_and(|action| request.options.switches(action)))
        .then(|| (request.clone(), value.clone()));
        let ContextRequest { selection, command, options, addition, revision, stash, tag, remote, worktree, submodule_discard } = request;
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
                    _ if stash.is_some() => stashes::apply(&repository, &keys, stash.as_ref().unwrap()),
                    _ if tag.is_some() => tags::apply(&repository, &keys, tag.as_ref().unwrap()),
                    _ if remote.is_some() => remotes::apply(&repository, &keys, remote.as_ref().unwrap()),
                    _ if worktree.is_some() => worktrees::apply(&repository, &keys, worktree.as_ref().unwrap()),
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
                    Target::Revisions { ids, .. } => match (&revision, action) {
                        (Some(request), _) => revisions::apply(&repository, &keys, &ids, request),
                        (None, Action::Bisect(mark)) => bisect::apply(&repository, &keys, mark, ids.first().map(String::as_str)),
                        (None, _) => Err("Unsupported repository operation.".into()),
                    },
                    Target::Tag(_) => Err("There is no remote to push the tag to. Add a remote first.".into()),
                    Target::FileList | Target::Stash(_) | Target::NewRemote { .. } | Target::Remote(_) | Target::RevisionFile(_) | Target::NewWorktree | Target::Worktree(_) => Err("Unsupported repository operation.".into()),
                    Target::Files { files, indices, .. } => {
                        let (submodule_paths, wipe_inside) = match submodule_discard {
                            SubmoduleDiscard::Reset { paths, wipe_inside } => (paths, wipe_inside),
                            SubmoduleDiscard::Unchecked => (Vec::new(), false),
                        };
                        let changes: Vec<_> = indices
                            .iter()
                            .map(|&index| files.status.changes[index].clone())
                            .filter(|change| !submodule_paths.contains(&change.path))
                            .collect();
                        let submodules_reset = if submodule_paths.is_empty() {
                            Ok(())
                        }
                        else {
                            submodules::reset_to_recorded(&repository, &keys, &submodule_paths, wipe_inside)
                        };
                        submodules_reset.and_then(|()| {
                            if changes.is_empty() {
                                return Ok("Reset the submodules to their recorded commits.".into());
                            }
                            if action == Action::DeleteFromDisk {
                                let paths: Vec<_> = changes.iter().map(|change| repository.root.join(&change.path)).collect();
                                return platform::move_to_recycle_bin(&paths)
                                    .map(|()| match paths.len() {
                                        1 => "Moved the file to the Recycle Bin.".to_owned(),
                                        count => format!("Moved {count} files to the Recycle Bin."),
                                    });
                            }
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
                        let patch = match &target {
                            Target::Stash(Some(stash)) => stashes::patch(&repository, &keys, &stash.target),
                            Target::Revisions { ids, .. } => repository.kind.provider().create_patch(&repository, &keys, PatchSource::Revisions(ids)),
                            _ => repository.kind.provider().create_patch(&repository, &keys, PatchSource::Changes(&changes)),
                        };
                        patch.and_then(|patch| {
                            if command == SavePatch {
                                std::fs::write(&patch_file, patch).map_err(|error| error.to_string())
                            }
                            else {
                                platform::copy_text(owner, &String::from_utf8_lossy(&patch))
                            }
                        })
                    }
                    Target::Branch { branch, .. } | Target::Tag(branch) => platform::copy_text(owner, &branch.name),
                    Target::Stash(stash) => platform::copy_text(owner, stash.as_ref().map_or("", |stash| stashes::message_of(&stash.name))),
                    Target::Revisions { info, .. } if command == CopyInfo => platform::copy_text(owner, &info),
                    Target::Revisions { ids, .. } => platform::copy_text(owner, &ids.join("\r\n")),
                    Target::Submodule(submodule) => platform::copy_text(owner, submodule.as_ref().map_or("", |submodule| &submodule.path)),
                    Target::Remote(remote) => platform::copy_text(owner, &remote.url),
                    Target::RevisionFile(request) => platform::copy_text(owner, &request.path),
                    Target::Worktree(worktree) => platform::copy_text(owner, &worktree.target),
                    Target::FileList | Target::NewRemote { .. } | Target::NewWorktree => Ok(()),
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
            Target::Revisions { ids, .. } if ids.len() == 1 => ids[0].chars().take(10).collect(),
            Target::Revisions { ids, .. } => format!(
                "{}..{}",
                ids[ids.len() - 1].chars().take(10).collect::<String>(),
                ids[0].chars().take(10).collect::<String>()
            ),
            Target::Stash(_) => "stash".to_owned(),
            Target::Tag(tag) => tag.name.clone(),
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
            ContextCommand::ResetToHere => {
                let selected = form.text(RESET_MODE_FIELD);
                let mode = RESET_MODES.iter().find(|(_, label, _)| *label == selected).map_or(ResetMode::Mixed, |(mode, ..)| *mode);
                request.revision = Some(RevisionRequest::Reset(mode));
                String::new()
            }
            ContextCommand::CheckoutRevision => {
                settings.branch.autostash = form.checked(CHECKOUT_AUTOSTASH_FIELD);
                request.revision = Some(RevisionRequest::Checkout { autostash: settings.branch.autostash });
                String::new()
            }
            ContextCommand::CherryPick | ContextCommand::RevertRevision => {
                let cherry_pick = request.command == ContextCommand::CherryPick;
                let parent_field = if cherry_pick { CHERRY_PICK_ORIGIN_FIELD + 1 } else { CHERRY_PICK_ORIGIN_FIELD };
                let has_merge = matches!(request.selection.target, Target::Revisions { has_merge: true, .. });
                let mainline = has_merge.then(|| {
                    let selected = form.text(parent_field);
                    MAINLINE_PARENTS.iter().position(|label| *label == selected).map_or(1, |index| index as u8 + 1)
                });
                let record_origin = cherry_pick && form.checked(CHERRY_PICK_ORIGIN_FIELD);
                let replay = Replay { no_commit: form.checked(REPLAY_NO_COMMIT_FIELD), record_origin, mainline };
                request.revision = Some(if request.command == ContextCommand::CherryPick {
                    RevisionRequest::CherryPick(replay)
                }
                else {
                    RevisionRequest::Revert(replay)
                });
                String::new()
            }
            ContextCommand::StashChanges | ContextCommand::StashFiles => {
                let paths = match &request.selection.target {
                    Target::Files { files, indices, .. } => indices.iter().map(|&index| files.status.changes[index].path.clone()).collect(),
                    _ => Vec::new(),
                };
                request.stash = Some(StashRequest::Save {
                    message: form.text(0).trim().to_owned(),
                    include_untracked: form.checked(STASH_UNTRACKED_FIELD),
                    keep_staged: form.checked(STASH_KEEP_STAGED_FIELD),
                    paths,
                });
                String::new()
            }
            ContextCommand::Push => {
                settings.branch.push_tags = form.checked(PUSH_TAGS_FIELD);
                request.options.push_tags = settings.branch.push_tags;
                String::new()
            }
            ContextCommand::TagHere => {
                if let Target::Revisions { ids, .. } = &request.selection.target {
                    let push_to = (form.fields.len() > TAG_REMOTE_FIELD && form.checked(TAG_PUSH_FIELD)).then(|| form.text(TAG_REMOTE_FIELD).to_owned());
                    request.tag = Some(TagRequest::Create {
                        name: form.text(TAG_NAME_FIELD).trim().to_owned(),
                        target: ids[0].clone(),
                        message: form.text(TAG_MESSAGE_FIELD).trim().to_owned(),
                        push_to,
                    });
                }
                String::new()
            }
            ContextCommand::TagPush => {
                if let Target::Tag(tag) = &request.selection.target {
                    request.tag = Some(TagRequest::Push { name: tag.name.clone(), remote: form.text(1).to_owned() });
                }
                String::new()
            }
            ContextCommand::TagDelete => {
                if let Target::Tag(tag) = &request.selection.target {
                    let remote = (form.fields.len() > TAG_DELETE_REMOTE_CHOICE && form.checked(TAG_DELETE_REMOTE_FIELD))
                        .then(|| form.text(TAG_DELETE_REMOTE_CHOICE).to_owned());
                    request.tag = Some(TagRequest::Delete { name: tag.name.clone(), remote });
                }
                String::new()
            }
            ContextCommand::WorktreeAdd => {
                request.worktree = Some(WorktreeRequest::Add {
                    branch: form.text(0).trim().to_owned(),
                    create_branch: form.checked(1),
                    path: form.text(2).trim().to_owned(),
                });
                String::new()
            }
            ContextCommand::WorktreeRemove => {
                if let Target::Worktree(worktree) = &request.selection.target {
                    request.worktree = Some(WorktreeRequest::Remove { path: worktree.target.clone(), force: form.checked(0) });
                }
                String::new()
            }
            ContextCommand::RemoteAdd => {
                request.remote = Some(RemoteRequest::Add {
                    name: form.text(REMOTE_NAME_FIELD).trim().to_owned(),
                    url: form.text(REMOTE_URL_FIELD).trim().to_owned(),
                    fetch: form.checked(REMOTE_FETCH_FIELD),
                    push_current: form.fields.len() > REMOTE_PUSH_FIELD && form.checked(REMOTE_PUSH_FIELD),
                });
                String::new()
            }
            ContextCommand::RemoteEditUrl => {
                if let Target::Remote(remote) = &request.selection.target {
                    request.remote = Some(RemoteRequest::EditUrl { name: remote.name.clone(), url: form.text(REMOTE_EDITED_FIELD).trim().to_owned() });
                }
                String::new()
            }
            ContextCommand::RemoteRename => {
                if let Target::Remote(remote) = &request.selection.target {
                    request.remote = Some(RemoteRequest::Rename { name: remote.name.clone(), new_name: form.text(0).trim().to_owned() });
                }
                String::new()
            }
            ContextCommand::StashRename => {
                if let Target::Stash(Some(stash)) = &request.selection.target {
                    request.stash = Some(StashRequest::Rename { hash: stash.target.clone(), message: form.text(0).trim().to_owned() });
                }
                String::new()
            }
            ContextCommand::BranchHere => {
                settings.branch.checkout = form.checked(NEW_BRANCH_CHECKOUT_FIELD);
                request.revision = Some(RevisionRequest::NewBranch {
                    name: form.text(NEW_BRANCH_NAME_FIELD).trim().to_owned(),
                    checkout: settings.branch.checkout,
                });
                String::new()
            }
            ContextCommand::BranchFromRevision => {
                request.revision = Some(RevisionRequest::Copy {
                    destination: form.text(COPY_DESTINATION_FIELD).trim().to_owned(),
                    message: form.text(COPY_MESSAGE_FIELD).trim().to_owned(),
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
        let (repository, keys) = (request.selection.repository.clone(), request.selection.keys.clone());
        self.preview_form(request, form, "Checking the merge for conflicts", move || branches::merge_preview(&repository, &keys, &target));
    }

    fn preview_form(&mut self, request: ContextRequest, mut form: Form, task: &'static str, preview: impl FnOnce() -> String + Send + 'static) {
        let view = self.views.get_mut(&request.selection.repository.root).unwrap();
        if view.file_task.is_some() {
            return;
        }
        view.file_task = Some(task);
        self.background(move || {
            *form.fields.last_mut().unwrap() = Field::Note(preview());
            Reply::FormPreviewed(request, form)
        });
        self.controls();
    }

    fn check_discard_submodules(&mut self, request: ContextRequest, value: String) {
        let Target::Files { files, indices, .. } = &request.selection.target else {
            return;
        };
        let paths: Vec<String> = indices.iter().map(|&index| files.status.changes[index].path.clone()).collect();
        let view = self.views.get_mut(&request.selection.repository.root).unwrap();
        if view.file_task.is_some() {
            self.notice = format!("{} is busy. Reopen the menu when it is ready.", request.selection.repository.name());
            return;
        }
        view.file_task = Some("Checking submodules");
        let repository = request.selection.repository.clone();
        let keys = request.selection.keys.clone();
        self.background(move || {
            let path_names: Vec<&str> = paths.iter().map(String::as_str).collect();
            let result = submodules::among(&repository, &keys, &path_names).and_then(|submodule_paths| {
                let inside = submodules::changes_inside(&repository, &keys, &submodule_paths)?;
                Ok((submodule_paths, inside))
            });
            Reply::DiscardChecked(request, value, result)
        });
        self.controls();
    }

    pub(super) fn discard_checked(
        &mut self,
        mut request: ContextRequest,
        value: String,
        result: Outcome<(Vec<String>, Vec<InsideChanges>)>,
    ) {
        if let Some(view) = self.views.get_mut(&request.selection.repository.root) {
            view.file_task = None;
        }
        let (paths, inside) = match result {
            Ok(checked) => checked,
            Err(error) => {
                self.notice = error;
                return;
            }
        };
        let wipe_inside = !inside.is_empty();
        request.submodule_discard = SubmoduleDiscard::Reset { paths, wipe_inside };
        if !wipe_inside {
            self.run_context(request, value);
            return;
        }
        if self.active().as_ref() != Some(&request.selection.repository) {
            self.notice = "Discard cancelled: switch back to the repository and try again.".into();
            return;
        }
        let listing: Vec<String> = inside
            .iter()
            .map(|changes| format!("{}: {} modified, {} untracked", changes.path, changes.modified, changes.untracked))
            .collect();
        self.prompt(
            DialogTarget::Context(request),
            Prompt::Confirm(format!(
                "These submodules have their own uncommitted changes:\n\n{}\n\nDelete those changes and untracked files, then check out the recorded commits? This cannot be undone.",
                listing.join("\n")
            )),
        );
    }

    pub(super) fn form_previewed(&mut self, request: ContextRequest, form: Form) {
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
            view.queued_write = Some(QueuedWrite::Context(request, name));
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

fn unpushed_branch(log: &History) -> Option<String> {
    log.current_branch().filter(|branch| branch.upstream.is_none()).map(|branch| branch.name.clone())
}

fn remote_choice(remotes: &[String]) -> Field {
    Field::Choice {
        label: "&Remote:",
        options: remotes.to_vec(),
        selected: if remotes.iter().any(|remote| remote == "origin") { "origin".into() } else { remotes[0].clone() },
        filtered_by: None,
        required: None,
    }
}

fn tag_prompt(selection: &ContextSelection, command: ContextCommand, remotes: &[String]) -> Option<Prompt> {
    let repository = selection.repository.name();
    match (&selection.target, command) {
        (Target::Revisions { summary, .. }, ContextCommand::TagHere) => {
            let mut fields = vec![
                Field::Value { label: "Commit:", value: summary.clone() },
                Field::Text { label: "&Name:", value: String::new(), lines: 1, required: Some("Enter a tag name."), suggested_from: None },
                Field::Text { label: "&Message:", value: String::new(), lines: 3, required: None, suggested_from: None },
            ];
            if !remotes.is_empty() {
                fields.push(Field::Check { label: "&Push to remote", checked: false, enabled_by: None });
                fields.push(remote_choice(remotes));
            }
            Some(Prompt::Form(Form {
                title: "New tag".into(),
                intro: format!("Tag a commit in {repository}. A message makes it an annotated tag."),
                confirm: "Create",
                fields,
            }))
        }
        (Target::Tag(tag), ContextCommand::TagPush) if !remotes.is_empty() => Some(Prompt::Form(Form {
            title: "Push tag".into(),
            intro: format!("Push a tag from {repository}"),
            confirm: "Push",
            fields: vec![Field::Value { label: "Tag:", value: tag.name.clone() }, remote_choice(remotes)],
        })),
        (Target::Tag(tag), ContextCommand::TagDelete) => {
            let mut fields = Vec::new();
            if !remotes.is_empty() {
                fields.push(Field::Check { label: "Also delete it on the &remote", checked: false, enabled_by: None });
                fields.push(remote_choice(remotes));
            }
            fields.push(Field::Note(format!("Delete tag {} in {repository}?", tag.name)));
            Some(Prompt::Form(Form { title: "Delete tag".into(), intro: format!("Delete {}", tag.name), confirm: "Delete", fields }))
        }
        (Target::Tag(tag), ContextCommand::TagCheckout) => Some(Prompt::Confirm(format!(
            "Check out tag {} in {repository}?\n\nYou will be on a detached HEAD.",
            tag.name
        ))),
        _ => None,
    }
}

fn default_revision_request(action: RevisionAction, autostash: bool) -> RevisionRequest {
    match action {
        RevisionAction::Reset => RevisionRequest::Reset(ResetMode::Mixed),
        RevisionAction::Checkout => RevisionRequest::Checkout { autostash },
        RevisionAction::CherryPick => RevisionRequest::CherryPick(Replay::default()),
        RevisionAction::Revert => RevisionRequest::Revert(Replay::default()),
        RevisionAction::Copy => RevisionRequest::Copy { destination: String::new(), message: String::new() },
        RevisionAction::NewBranch => RevisionRequest::NewBranch { name: String::new(), checkout: true },
        RevisionAction::Undo => RevisionRequest::Undo,
    }
}

fn revision_prompt(selection: &ContextSelection, command: ContextCommand, autostash: bool, checkout: bool) -> Option<Prompt> {
    let Target::Revisions { ids, summary, has_merge, branch, head_commit, .. } = &selection.target else {
        return None;
    };
    let repository = selection.repository.name();
    if command == ContextCommand::UndoCommit {
        let upstream = head_commit.as_ref()?.pushed_to.as_ref()?;
        return Some(Prompt::Confirm(format!(
            "The last commit is already on {upstream}.\n\nUndoing it rewrites the branch, so you will have to force push. Undo anyway?"
        )));
    }
    let revision = Field::Value { label: if ids.len() == 1 { "Revision:" } else { "Revisions:" }, value: summary.clone() };
    if selection.repository.kind == ProviderKind::Svn {
        let first = &ids[0];
        return Some(match command {
            ContextCommand::BranchFromRevision => Prompt::Form(Form {
                title: "Create branch or tag".into(),
                intro: format!("Copy r{first} of {repository} to a new branch or tag in the repository"),
                confirm: "Create",
                fields: vec![
                    revision,
                    Field::Text { label: "&To URL:", value: "^/branches/".into(), lines: 1, required: Some("Enter the URL of the new branch or tag."), suggested_from: None },
                    Field::Text { label: "&Message:", value: format!("Create branch from r{first}"), lines: 3, required: Some("Enter a log message."), suggested_from: None },
                ],
            }),
            ContextCommand::CheckoutRevision => Prompt::Confirm(format!("Update the working copy of {repository} to r{first}?")),
            ContextCommand::ResetToHere => Prompt::Confirm(format!(
                "Revert the working copy of {repository} to r{first}?\n\nThe changes stay local until you commit them."
            )),
            ContextCommand::RevertRevision => Prompt::Confirm(format!(
                "Revert the changes from {summary} in {repository}?\n\nThe changes stay local until you commit them."
            )),
            _ => return None,
        });
    }
    let branch_name = branch.as_deref().unwrap_or("HEAD");
    let parent_choice = || Field::Choice {
        label: "&Parent:",
        options: MAINLINE_PARENTS.iter().map(|label| (*label).to_owned()).collect(),
        selected: MAINLINE_PARENTS[0].to_owned(),
        filtered_by: None,
        required: None,
    };
    Some(Prompt::Form(match command {
        ContextCommand::ResetToHere => Form {
            title: "Reset".into(),
            intro: format!("Move {branch_name} in {repository} to another commit"),
            confirm: "Reset",
            fields: vec![
                Field::Value { label: "Branch:", value: branch_name.to_owned() },
                Field::Value { label: "To:", value: summary.clone() },
                Field::Choice {
                    label: "&Mode:",
                    options: RESET_MODES.iter().map(|(_, label, _)| (*label).to_owned()).collect(),
                    selected: RESET_MODES[1].1.to_owned(),
                    filtered_by: None,
                    required: None,
                },
                Field::Note(String::new()),
            ],
        },
        ContextCommand::BranchHere => Form {
            title: "New branch".into(),
            intro: format!("Create a branch in {repository} at this commit"),
            confirm: "Create",
            fields: vec![
                revision,
                Field::Text { label: "&Name:", value: String::new(), lines: 1, required: Some("Enter a branch name."), suggested_from: None },
                Field::Check { label: "&Check out after creating", checked: checkout, enabled_by: None },
            ],
        },
        ContextCommand::CheckoutRevision => Form {
            title: "Checkout commit".into(),
            intro: format!("Check out a commit in {repository} without a branch"),
            confirm: "Checkout",
            fields: vec![
                revision,
                Field::Note("You will be on a detached HEAD. Create a branch to keep any commits you make there.".into()),
                Field::Check { label: "&Stash and reapply local changes", checked: autostash, enabled_by: None },
            ],
        },
        ContextCommand::CherryPick | ContextCommand::RevertRevision => {
            let cherry_pick = command == ContextCommand::CherryPick;
            let mut fields = vec![
                revision,
                Field::Check {
                    label: if cherry_pick { "&Apply the changes without committing" } else { "&Revert the changes without committing" },
                    checked: false,
                    enabled_by: None,
                },
            ];
            if cherry_pick {
                fields.push(Field::Check { label: "Add \"(cherry picked from …)\" to the &message (-x)", checked: false, enabled_by: None });
            }
            if *has_merge {
                fields.push(parent_choice());
            }
            Form {
                title: if cherry_pick { "Cherry-pick".into() } else { "Revert".into() },
                intro: if cherry_pick {
                    format!("Apply the changes from these commits onto {branch_name}")
                }
                else {
                    format!("Create commits on {branch_name} that undo these commits")
                },
                confirm: if cherry_pick { "Cherry-pick" } else { "Revert" },
                fields,
            }
        }
        _ => return None,
    }))
}

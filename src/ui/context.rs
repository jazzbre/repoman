use super::browser::{Browser, Comparison, Inspector, SoughtRevision};
use super::controls::{ChecklistItem, FormButton, ContextCommand, Field, Form, Prompt};
use super::{platform, working_files::WorkingFiles};
use crate::vcs::{Action, Area, Outcome, ProviderKind, Repository};
use crate::vcs::history::{HistoryScope, RevisionFile};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use crate::vcs::branches::{self, BranchAction, BranchBatch, BranchOptions, MergeKind, PushTarget, MERGE_KINDS};
use crate::vcs::history::{History, Reference};
use crate::vcs::revisions::{self, FileVersion, Replay, ResetMode, RevisionAction, RevisionRequest, MAINLINE_PARENTS, RESET_MODES};
use crate::vcs::stashes::{self, StashAction, StashRequest};
use crate::vcs::tags::{self, TagAction, TagRequest};
use crate::vcs::remotes::{self, Remote, RemoteAction, RemoteRequest};
use crate::vcs::blame::BlameRequest;
use crate::vcs::worktrees::{self, WorktreeAction, WorktreeRequest};
use crate::vcs::bisect::{self, BisectMark};
use crate::vcs::rebase::{self, RebaseKind, RebaseRequest};
use crate::vcs::lfs::{self, LfsAction};
use crate::vcs::info;
use crate::vcs::submodules::{self, Submodule, SubmoduleAction, SubmoduleRequest, SubmoduleState};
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
const PUSH_FORCE_FIELD: usize = 1;
const PUBLISH_REMOTE_FIELD: usize = 0;
const PUBLISH_BRANCH_FIELD: usize = 1;
const PUBLISH_TAGS_FIELD: usize = 2;
const REMOTE_NAME_FIELD: usize = 0;
const REMOTE_URL_FIELD: usize = 1;
const REMOTE_FETCH_FIELD: usize = 2;
const REMOTE_PUSH_FIELD: usize = 3;
const REMOTE_EDITED_FIELD: usize = 1;
const REMOTE_PUSH_URL_FIELD: usize = 2;
const STASH_UNTRACKED_FIELD: usize = 1;
const STASH_KEEP_STAGED_FIELD: usize = 2;
const BRANCH_CHECKLIST_FIELD: usize = 0;
const DELETE_ON_REMOTE_FIELD: usize = 1;
const PUSH_TAGS_REMOTE_FIELD: usize = 0;
const PUSH_TAGS_CHECKLIST_FIELD: usize = 1;
const REBASE_ONTO_AUTOSTASH_FIELD: usize = 2;
const REBASE_ONTO_UPDATE_REFS_FIELD: usize = 3;
const INTERACTIVE_TODO_FIELD: usize = 0;
const INTERACTIVE_AUTOSTASH_FIELD: usize = 1;
const INTERACTIVE_UPDATE_REFS_FIELD: usize = 2;
const NO_UPSTREAM: &str = "(None)";

#[derive(Clone)]
pub(super) struct HeadCommit {
    pushed_to: Option<String>,
}

#[derive(Clone)]
pub(super) enum Target {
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
    RevisionFile(BlameRequest, [Option<FileVersion>; 2]),
    BranchGroup,
    TagGroup,
    NewWorktree,
    Worktree(Reference),
    FileList,
    LocalChanges(Arc<WorkingFiles>),
    Repository,
}

#[derive(Clone)]
pub(super) struct ContextSelection {
    pub(super) repository: Repository,
    pub(super) keys: Vec<PathBuf>,
    pub(super) target: Target,
}

#[derive(Clone)]
pub(super) struct ContextRequest {
    pub(super) selection: ContextSelection,
    pub(super) command: ContextCommand,
    options: BranchOptions,
    submodule: Option<SubmoduleRequest>,
    revision: Option<RevisionRequest>,
    stash: Option<StashRequest>,
    tag: Option<TagRequest>,
    remote: Option<RemoteRequest>,
    worktree: Option<WorktreeRequest>,
    branch_batch: Option<BranchBatch>,
    push_target: Option<PushTarget>,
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
            Self::SetUpstream => BranchAction::SetUpstream,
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
            Self::RebaseOnto | Self::RebaseOntoRevision | Self::InteractiveRebase => RevisionAction::Rebase,
            _ => return None,
        })
    }
}

impl ContextSelection {
    pub(super) fn action(&self, command: ContextCommand) -> Option<Action> {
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
            UpdateSubmoduleToLatest => return Some(Action::Submodule(SubmoduleAction::UpdateToLatest)),
            SyncSubmodule => return Some(Action::Submodule(SubmoduleAction::Sync)),
            AddSubmodule => return Some(Action::Submodule(SubmoduleAction::Add)),
            EditSubmodule => return Some(Action::Submodule(SubmoduleAction::Edit)),
            RemoveSubmodule => return Some(Action::Submodule(SubmoduleAction::Remove)),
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
            RemoteEditUrl if self.repository.kind == ProviderKind::Svn => return Some(Action::Remote(RemoteAction::Relocate)),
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
            RestoreFileVersion | RestoreFileParent => return Some(Action::Revision(RevisionAction::RestoreFile)),
            CleanUpBranches => return Some(Action::Branch(BranchAction::DeleteSeveral)),
            PushBranches => return Some(Action::Branch(BranchAction::PushSeveral)),
            PushTags => return Some(Action::Tag(TagAction::PushSeveral)),
            ResetAllChanges if self.repository.kind == ProviderKind::Git => return Some(Action::ResetAll),
            ResetAllChanges => return Some(Action::Revert),
            CleanUntracked => return Some(Action::DeleteFromDisk),
            StageAll => return Some(Action::Stage),
            UnstageAll => return Some(Action::Unstage),
            _ => {}
        }
        let Target::Files { areas, .. } = &self.target else {
            return None;
        };
        Some(match command {
            Prepare | Unstage => return super::working_files::transfer_action(self.repository.kind.provider().features().commit_source, areas)
                .filter(|action| (*action == Action::Unstage) == (command == Unstage)),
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

    pub(super) fn keyboard_command(&self, command: ContextCommand, ready: bool) -> Option<ContextCommand> {
        use ContextCommand::*;
        let command = match (&self.target, command) {
            (Target::Submodule(_), CopyBranch) => CopySubmodulePath,
            (Target::Stash(_), CopyRevision) => CopyBranch,
            _ => command,
        };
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

    pub(super) fn entries(&self, ready: bool) -> Vec<(ContextCommand, String, bool)> {
        use ContextCommand::*;
        let mut entries = Vec::new();
        let mut add = |command, label: String| {
            entries.push((command, label, self.available(command) && (ready || self.action(command).is_none())));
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
                    (Push, if upstream.is_empty() { format!("Push {name}…") } else { format!("Push {name} to {upstream}…") }),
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
                if branch.group == "Branches" && !branch.symbolic {
                    add(SetUpstream, format!("Set Upstream of {name}…"));
                }
                if let Some(current_name) = destination.filter(|_| !checked_out && self.repository.kind == ProviderKind::Git) {
                    add(RebaseOnto, format!("Rebase '{current_name}' onto {name}…"));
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
                        if let Some(name) = branch {
                            if head_commit.is_none() {
                                add(RebaseOntoRevision, format!("Rebase '{name}' onto Here…"));
                            }
                            add(InteractiveRebase, format!("Interactive Rebase '{name}' from Here…"));
                        }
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
                add(UpdateSubmoduleToLatest, if submodule.branch.is_empty() { "Update to Latest Commit".into() } else { format!("Update to Latest Commit of {}", submodule.branch) });
                add(SyncSubmodule, "Sync URL".into());
                add(EditSubmodule, "Edit URL and Branch…".into());
                add(RemoveSubmodule, format!("Remove {path}…"));
                add(CopySubmodulePath, "Copy Path\tCtrl+C".into());
                let unavailable = match submodule.state {
                    SubmoduleState::NotInitialized => Some(OpenSubmodule),
                    SubmoduleState::Conflict => Some(UpdateSubmoduleToLatest),
                    _ => None,
                };
                if let Some(entry) = entries.iter_mut().find(|(command, ..)| Some(*command) == unavailable) {
                    entry.2 = false;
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
            Target::RevisionFile(request, [this_version, parent_version]) => {
                add(History, "File History".into());
                add(Blame, format!("Blame {}", crate::ui::working_files::filename(&request.path)));
                if this_version.is_some() {
                    add(RestoreFileVersion, "Restore This Version…".into());
                }
                if let Some(version) = parent_version {
                    add(RestoreFileParent, format!("Restore Version from {}…", version.label));
                }
            }
            Target::BranchGroup => {
                add(Create, "New Branch…".into());
                add(PushBranches, "Push Branches…".into());
                add(CleanUpBranches, "Clean Up Branches…".into());
            }
            Target::TagGroup => add(PushTags, "Push Tags…".into()),
            Target::Remote(remote) => {
                let name = &remote.name;
                add(RemoteFetch, format!("Fetch {name}"));
                add(RemotePrune, format!("Prune {name}"));
                add(RemoteEditUrl, format!("Edit URL of {name}…"));
                add(RemoteRename, format!("Rename {name}…"));
                add(RemoteRemove, format!("Remove {name}…"));
                add(CopyBranch, "Copy Remote URL\tCtrl+C".into());
            }
            Target::Repository => {
                add(RepositoryInfo, "Repository Info…".into());
                add(Reveal, platform::REVEAL_LABEL.into());
                add(OpenTerminal, "Open in Terminal".into());
                add(RemoteEditUrl, if self.repository.kind == ProviderKind::Git { "Edit Remote URL…" } else { "Edit Repository URL…" }.into());
                add(CopyFullPath, "Copy Full Path".into());
            }
            Target::FileList => {
                add(ApplyPatch, "Apply Patch…".into());
                add(PastePatch, "Apply Patch from Clipboard\tCtrl+V".into());
            }
            Target::LocalChanges(files) => {
                let reset = match &files.status.in_progress {
                    Some(state) => format!("Reset All Changes… (abort the {} first)", state.kind.command_name()),
                    None => "Reset All Changes…".into(),
                };
                if self.repository.kind == ProviderKind::Git {
                    add(StageAll, "Stage All\tCtrl+Shift+S".into());
                    add(UnstageAll, "Unstage All\tCtrl+Shift+U".into());
                }
                add(ResetAllChanges, reset);
                add(CleanUntracked, format!("Clean {} Files…", untracked_name(self.repository.kind)));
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
                        add(Reveal, platform::REVEAL_LABEL.into());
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
                match super::working_files::transfer_action(self.repository.kind.provider().features().commit_source, areas) {
                    Some(Action::Stage) => add(Prepare, "Stage\tEnter".into()),
                    Some(Action::Unstage) => add(Unstage, "Unstage\tEnter".into()),
                    Some(Action::Add) => add(Prepare, "Add".into()),
                    Some(Action::MarkDeleted) => add(Prepare, "Mark Deleted".into()),
                    _ => {}
                }
                if git && files.status.has_commits() && areas.iter().all(|area| matches!(area, Area::Working | Area::Staged | Area::Untracked)) {
                    add(StashFiles, "Stash Selected Files…".into());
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
                if git && files.status.lfs == lfs::Availability::Available && !areas.iter().any(|area| matches!(area, Area::Untracked | Area::Ignored)) {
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

fn untracked_name(kind: ProviderKind) -> &'static str {
    if kind == ProviderKind::Git { "Untracked" } else { "Unversioned" }
}

fn local_change_indices(files: &WorkingFiles, command: ContextCommand) -> Vec<usize> {
    let mut seen = HashSet::new();
    files.status.changes.iter().enumerate()
        .filter(|(_, change)| match command {
            ContextCommand::StageAll => change.area == Area::Working || (change.area == Area::Untracked && !files.options.hide_untracked),
            ContextCommand::UnstageAll => change.area == Area::Staged,
            ContextCommand::CleanUntracked => change.area == Area::Untracked,
            _ => !matches!(change.area, Area::Untracked | Area::Ignored),
        })
        .filter(|(_, change)| seen.insert(change.path.as_str()))
        .map(|(index, _)| index)
        .collect()
}

fn local_changes_target(files: &Arc<WorkingFiles>, command: ContextCommand) -> Target {
    let indices = local_change_indices(files, command);
    let areas = indices.iter().map(|&index| files.status.changes[index].area).collect();
    Target::Files { files: files.clone(), indices: Arc::new(indices), areas }
}

fn remove_emptied_folders(root: &Path, paths: &[PathBuf]) {
    for path in paths {
        let mut folder = path.parent();
        while let Some(current) = folder.filter(|current| current.starts_with(root) && *current != root) {
            if std::fs::remove_dir(current).is_err() {
                break;
            }
            folder = current.parent();
        }
    }
}

fn file_history_path(log: &History, request: &BlameRequest) -> String {
    if log.root_url.is_empty() {
        return request.path.clone();
    }
    let decoded = |url: &str| crate::vcs::history::percent_decoded(url.trim_end_matches('/'));
    let project = decoded(&log.project_url);
    let file = decoded(&request.svn_url);
    match file.strip_prefix(&project).and_then(|rest| rest.strip_prefix('/')) {
        Some(working_path) => working_path.to_owned(),
        None => request.svn_url.clone(),
    }
}

fn file_versions(log: &History, revision: &str, file: &RevisionFile) -> [Option<FileVersion>; 2] {
    let added = file.status == "A";
    let deleted = file.status == "D";
    if log.root_url.is_empty() {
        let short = revisions::short(revision);
        return [
            (!deleted).then(|| FileVersion { working_path: file.path.clone(), source: revision.to_owned(), label: short.to_owned() }),
            (!added).then(|| FileVersion {
                working_path: file.previous.clone().unwrap_or_else(|| file.path.clone()),
                source: format!("{revision}^"),
                label: format!("{short}^"),
            }),
        ];
    }
    let project = crate::vcs::history::percent_decoded(log.project_url.strip_prefix(log.root_url.as_str()).unwrap_or_default());
    let project = project.trim_matches('/');
    let working_path = if project.is_empty() { Some(file.path.as_str()) } else { file.path.strip_prefix(project).and_then(|rest| rest.strip_prefix('/')) };
    let Some(working_path) = working_path.filter(|rest| !rest.is_empty()) else {
        return [None, None];
    };
    let Ok(number) = revision.parse::<u64>() else {
        return [None, None];
    };
    let version = |number: u64| FileVersion {
        working_path: working_path.to_owned(),
        source: format!("{}@{number}", crate::vcs::history::escaped_url(&log.root_url, &file.path)),
        label: format!("r{number}"),
    };
    [(!deleted).then(|| version(number)), (!added && number > 1).then(|| version(number - 1))]
}

fn rebase_options(autostash: bool) -> [Field; 2] {
    [
        Field::Check { label: "&Stash and reapply local changes", checked: autostash, enabled_by: None },
        Field::Check { label: "Also move other &branches (--update-refs)", checked: false, enabled_by: None },
    ]
}

fn rebase_onto_form(current: &str, onto: &str, autostash: bool) -> Form {
    let mut fields = vec![Field::Value { label: "Rebase:", value: current.to_owned() }, Field::Value { label: "Onto:", value: onto.to_owned() }];
    fields.extend(rebase_options(autostash));
    fields.push(Field::Note(String::new()));
    Form { title: "Rebase".into(), intro: format!("Replay the commits of {current} on top of {onto}"), confirm: FormButton::Accept("Rebase"), fields }
}

fn interactive_rebase_form(repository: &Repository, keys: &[PathBuf], from: &str, current: &str, autostash: bool) -> Form {
    let (items, note) = match rebase::interactive_plan(repository, keys, from) {
        Ok(plan) => (plan.items, rebase::pushed_note(plan.pushed)),
        Err(error) => (Vec::new(), error),
    };
    let mut fields = vec![Field::Todo(items)];
    fields.extend(rebase_options(autostash));
    fields.push(Field::Note(note));
    Form {
        title: "Interactive rebase".into(),
        intro: format!("Rewrite the commits of {current}, oldest first"),
        confirm: FormButton::Accept("Rebase"),
        fields,
    }
}

fn checklist_form(title: &str, intro: String, confirm: FormButton, label: &'static str, items: Vec<ChecklistItem>, required: &'static str) -> Form {
    Form { title: title.into(), intro, confirm, fields: vec![Field::Checklist { label, items, required: Some(required) }] }
}

fn push_branches_form(log: &History, repository: &str) -> Form {
    let default_remote = branches::publish_remote(log.remotes.iter().map(|remote| remote.name.as_str()));
    let items = log.references.iter()
        .filter(|branch| branch.group == "Branches" && !branch.symbolic)
        .filter_map(|branch| {
            let Some(upstream) = &branch.upstream else {
                return default_remote.map(|remote| ChecklistItem {
                    value: branch.name.clone(),
                    label: format!("{}  →  {remote}/{}  (not pushed yet)", branch.name, branch.name),
                    checked: false,
                });
            };
            let upstream = Some(upstream).filter(|upstream| upstream.ahead > 0)?;
            let behind = if upstream.behind > 0 { format!(", {} behind", upstream.behind) } else { String::new() };
            Some(ChecklistItem {
                value: branch.name.clone(),
                label: format!("{}  →  {}  ({} ahead{behind})", branch.name, upstream.name, upstream.ahead),
                checked: upstream.behind == 0,
            })
        })
        .collect::<Vec<_>>();
    let intro = if items.is_empty() {
        format!("Every branch in {repository} is already pushed.")
    }
    else {
        format!("Push the selected branches of {repository} to their upstreams")
    };
    checklist_form("Push branches", intro, FormButton::Accept("Push"), "&Branches:", items, "Select at least one branch.")
}

fn edit_url_form(repository: &Repository, keys: &[PathBuf], remote: Option<String>) -> Outcome<Form> {
    let repository_name = repository.name();
    let text = |label, value, required| Field::Text { label, value, lines: 1, required, suggested_from: None };
    if repository.kind == ProviderKind::Svn {
        return Ok(Form {
            title: "Edit repository URL".into(),
            intro: format!("Point {repository_name} to the new address of its SVN repository"),
            confirm: FormButton::Accept("Save"),
            fields: vec![
                Field::Value { label: "Folder:", value: repository.root.to_string_lossy().into_owned() },
                text("&URL:", remotes::working_copy_url(repository, keys)?, Some("Enter the repository URL.")),
                Field::Note("Use this after the server moved or changed its address. SVN checks that it is the same repository.".into()),
            ],
        });
    }
    let remote = remotes::urls(repository, keys, remote)?;
    let mut fields = vec![
        Field::Value { label: "Remote:", value: remote.name.clone() },
        text("&URL:", remote.url, Some("Enter the remote URL.")),
    ];
    match remote.push_urls.as_slice() {
        [] => {}
        [push_url] => {
            fields.push(text("&Push URL:", push_url.clone(), None));
            fields.push(Field::Note("Leave Push URL empty to push to the same address.".into()));
        }
        several => fields.push(Field::Note(format!("{} pushes to {} other addresses, which stay as they are.", remote.name, several.len()))),
    }
    if let Some(superproject) = submodules::superproject(repository, keys) {
        fields.push(Field::Note(format!("{repository_name} is a submodule of {superproject}. This changes only your copy, and Sync URL there undoes it.")));
    }
    Ok(Form {
        title: "Edit remote URL".into(),
        intro: format!("Change where {} fetches from and pushes to", remote.name),
        confirm: FormButton::Accept("Save"),
        fields,
    })
}

fn clean_up_branches_form(repository: &Repository, keys: &[PathBuf]) -> Form {
    let name = repository.name();
    let mut form = checklist_form(
        "Clean up branches",
        format!("Delete local branches in {name}"),
        FormButton::Destructive("Delete"),
        "&Branches:",
        Vec::new(),
        "Select at least one branch.",
    );
    match branches::cleanup_candidates(repository, keys) {
        Ok(candidates) => {
            if let Field::Checklist { items, .. } = &mut form.fields[BRANCH_CHECKLIST_FIELD] {
                *items = candidates.into_iter().map(|candidate| {
                    let reason = match (candidate.merged, candidate.upstream_gone) {
                        (true, true) => "  (merged, upstream gone)",
                        (true, false) => "  (merged)",
                        (false, true) => "  (upstream gone, not merged)",
                        (false, false) => "",
                    };
                    ChecklistItem { label: format!("{}{reason}", candidate.name), checked: candidate.merged || candidate.upstream_gone, value: candidate.name }
                }).collect();
            }
            form.fields.push(Field::Check { label: "Also delete them on the &remote", checked: false, enabled_by: None });
            form.fields.push(Field::Note("Merged branches and branches whose upstream is gone are ticked. Commits that are only on an unmerged branch are lost with it.".into()));
        }
        Err(error) => form.fields.push(Field::Note(error)),
    }
    form
}

fn push_tags_form(repository: &Repository, keys: &[PathBuf], remotes: Vec<String>) -> Outcome<Form> {
    let name = repository.name();
    let remote = remotes.iter().find(|remote| *remote == "origin").or(remotes.first()).cloned()
        .ok_or_else(|| format!("{name} has no remote. Add one first."))?;
    let (items, note) = match tags::missing_on_remote(repository, keys, &remote) {
        Ok((local, missing)) => (
            local.into_iter().map(|tag| {
                let absent = missing.contains(&tag);
                ChecklistItem { label: if absent { format!("{tag}  (not on {remote})") } else { tag.clone() }, checked: absent, value: tag }
            }).collect(),
            format!("Tags missing on {remote} are selected."),
        ),
        Err(error) => (Vec::new(), error),
    };
    Ok(Form {
        title: "Push tags".into(),
        intro: format!("Push tags from {name}"),
        confirm: FormButton::Accept("Push"),
        fields: vec![
            remote_choice(&remotes),
            Field::Checklist { label: "&Tags:", items, required: Some("Select at least one tag.") },
            Field::Note(note),
        ],
    })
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

pub(super) fn unpushed_branch(log: &History) -> Option<String> {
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
                confirm: FormButton::Accept("Create"),
                fields,
            }))
        }
        (Target::Tag(tag), ContextCommand::TagPush) if !remotes.is_empty() => Some(Prompt::Form(Form {
            title: "Push tag".into(),
            intro: format!("Push a tag from {repository}"),
            confirm: FormButton::Accept("Push"),
            fields: vec![Field::Value { label: "Tag:", value: tag.name.clone() }, remote_choice(remotes)],
        })),
        (Target::Tag(tag), ContextCommand::TagDelete) => {
            let mut fields = Vec::new();
            if !remotes.is_empty() {
                fields.push(Field::Check { label: "Also delete it on the &remote", checked: false, enabled_by: None });
                fields.push(remote_choice(remotes));
            }
            fields.push(Field::Note(format!("Delete tag {} in {repository}?", tag.name)));
            Some(Prompt::Form(Form { title: "Delete tag".into(), intro: format!("Delete {}", tag.name), confirm: FormButton::Destructive("Delete"), fields }))
        }
        (Target::Tag(tag), ContextCommand::TagCheckout) => Some(Prompt::Confirm(format!(
            "Check out tag {} in {repository}?\n\nYou will be on a detached HEAD.",
            tag.name
        ))),
        _ => None,
    }
}

fn default_revision_request(action: RevisionAction, autostash: bool) -> Option<RevisionRequest> {
    Some(match action {
        RevisionAction::RestoreFile | RevisionAction::Rebase => return None,
        RevisionAction::Reset => RevisionRequest::Reset(ResetMode::Mixed),
        RevisionAction::Checkout => RevisionRequest::Checkout { autostash },
        RevisionAction::CherryPick => RevisionRequest::CherryPick(Replay::default()),
        RevisionAction::Revert => RevisionRequest::Revert(Replay::default()),
        RevisionAction::Copy => RevisionRequest::Copy { destination: String::new(), message: String::new() },
        RevisionAction::NewBranch => RevisionRequest::NewBranch { name: String::new(), checkout: true },
        RevisionAction::Undo => RevisionRequest::Undo,
    })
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
                confirm: FormButton::Accept("Create"),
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
            confirm: FormButton::Destructive("Reset"),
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
            confirm: FormButton::Accept("Create"),
            fields: vec![
                revision,
                Field::Text { label: "&Name:", value: String::new(), lines: 1, required: Some("Enter a branch name."), suggested_from: None },
                Field::Check { label: "&Check out after creating", checked: checkout, enabled_by: None },
            ],
        },
        ContextCommand::CheckoutRevision => Form {
            title: "Checkout commit".into(),
            intro: format!("Check out a commit in {repository} without a branch"),
            confirm: FormButton::Accept("Checkout"),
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
                confirm: if cherry_pick { FormButton::Accept("Cherry-pick") } else { FormButton::Destructive("Revert") },
                fields,
            }
        }
        _ => return None,
    }))
}

pub(super) fn revision_target(log: &History, rows: &[usize]) -> Option<Target> {
    let selected: Vec<_> = rows.iter().filter_map(|&row| log.revisions.get(row)).collect();
    let first = selected.first()?;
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
    Some(target)
}

fn prepare_context(selection: ContextSelection, command: ContextCommand, branch_options: BranchOptions, remotes: &[String]) -> (ContextRequest, Option<Prompt>) {
    use ContextCommand::*;
    let prompt = match &selection.target {
        _ if command == SavePatch => Some(Prompt::SavePatch { name: selection.patch_name() }),
        Target::RevisionFile(_, versions) if matches!(command, RestoreFileVersion | RestoreFileParent) => {
            let version = versions[(command == RestoreFileParent) as usize].as_ref();
            version.map(|version| Prompt::Confirm(format!(
                "Replace {} in {} with its version from {}?\n\nUncommitted changes to the file are lost.",
                version.working_path,
                selection.repository.name(),
                version.label
            )))
        }
        Target::Branch { branch, .. } if command == SetUpstream => {
            let mut options = vec![NO_UPSTREAM.to_owned()];
            options.extend(remotes.iter().cloned());
            let selected = branch.upstream.as_ref().map_or(NO_UPSTREAM.to_owned(), |upstream| upstream.name.clone());
            Some(Prompt::Form(Form {
                title: "Set upstream".into(),
                intro: format!("Choose the remote branch that {} pulls from and pushes to", branch.name),
                confirm: FormButton::Accept("Save"),
                fields: vec![Field::Choice { label: "&Upstream:", options, selected, filtered_by: None, required: None }],
            }))
        }
        Target::Submodule(None) if command == AddSubmodule => Some(Prompt::Form(Form {
            title: "Add submodule".into(),
            intro: format!("Add a Git repository as a submodule of {}", selection.repository.name()),
            confirm: FormButton::Accept("Add"),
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
        Target::Submodule(Some(submodule)) if command == EditSubmodule => Some(Prompt::Form(Form {
            title: "Edit submodule".into(),
            intro: format!("Change where {} comes from in {}", submodule.path, selection.repository.name()),
            confirm: FormButton::Accept("Save"),
            fields: vec![
                Field::Text { label: "&URL:", value: submodule.url.clone(), lines: 1, required: Some("Enter the submodule URL."), suggested_from: None },
                Field::Text { label: "&Branch:", value: submodule.branch.clone(), lines: 1, required: None, suggested_from: None },
                Field::Note("Update to Latest Commit follows this branch. Leave it empty for the default branch of the remote.".into()),
                Field::Note("Saving doesn't download anything or change the checked-out commit.".into()),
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
                        let options = branch_options;
                        fields.push(Field::Check { label: "&Check out after creating", checked: options.checkout, enabled_by: None });
                        fields.push(Field::Check { label: "&Stash and reapply local changes", checked: options.autostash, enabled_by: Some(1) });
                    }
                    Some(Prompt::Form(Form {
                        title: title.into(),
                        intro: format!("Local branch name for {name} in {repo}"),
                        confirm: FormButton::Accept(if command == Create { "Create" } else { "OK" }),
                        fields,
                    }))
                }
                Delete if branch.group == "Remotes" => Some(Prompt::Confirm(format!(
                    "Delete {name} from its remote?\n\nIt goes away for everyone who uses that remote. Local branches in {repo} stay."
                ))),
                Delete => Some(Prompt::Confirm(format!(
                    "Delete local branch {name} in {repo}?"
                ))),
                Push => {
                    let include_tags = Field::Check { label: "Include &tags", checked: branch_options.push_tags, enabled_by: None };
                    let (intro, fields) = if upstream.is_empty() && !remotes.is_empty() {
                        let remote_branch = Field::Text {
                            label: "&Branch:",
                            value: name.clone(),
                            lines: 1,
                            required: Some("Enter the remote branch name."),
                            suggested_from: None,
                        };
                        let note = Field::Note(format!("The remote branch becomes the upstream of {name}."));
                        (format!("Push {name} from {repo} for the first time"), vec![remote_choice(remotes), remote_branch, include_tags, note])
                    }
                    else {
                        let mut fields = vec![include_tags];
                        if let Some(behind) = branch.upstream.as_ref().map(|tracking| tracking.behind).filter(|behind| *behind > 0) {
                            let commits = if behind == 1 { "1 commit".to_owned() } else { format!("{behind} commits") };
                            fields.push(Field::Check { label: "&Force push (--force-with-lease)", checked: false, enabled_by: None });
                            fields.push(Field::Note(format!(
                                "{upstream} has {commits} that {name} doesn't. Pull first to keep that work. A force push removes it from the remote, and stops if someone has pushed since your last fetch."
                            )));
                        }
                        (format!("Push {name} to {upstream} in {repo}"), fields)
                    };
                    Some(Prompt::Form(Form { title: "Push".into(), intro, confirm: FormButton::Accept("Push"), fields }))
                }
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
                confirm: FormButton::Accept("Stash"),
                fields: vec![
                    Field::Text { label: "&Message:", value: String::new(), lines: 1, required: None, suggested_from: None },
                    Field::Check { label: "Include &untracked files", checked: untracked_selected, enabled_by: None },
                    Field::Check { label: "&Keep staged changes", checked: false, enabled_by: None },
                ],
            }))
        }
        Target::NewRemote { push_branch, push_after } => {
            let first = remotes.is_empty();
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
            Some(Prompt::Form(Form { title: "Add remote".into(), intro, confirm: FormButton::Accept("Add"), fields }))
        }
        Target::NewWorktree if command == WorktreeAdd => Some(Prompt::Form(Form {
            title: "New worktree".into(),
            intro: format!("Check out a branch of {} in another folder", selection.repository.name()),
            confirm: FormButton::Accept("Create"),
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
            confirm: FormButton::Destructive("Remove"),
            fields: vec![
                Field::Check { label: "&Force, discarding uncommitted changes in it", checked: false, enabled_by: None },
                Field::Note("The folder is deleted. Its branch stays.".into()),
            ],
        })),
        Target::Remote(remote) if command == RemoteRename => Some(Prompt::Form(Form {
            title: "Rename remote".into(),
            intro: format!("New name for {} in {}", remote.name, selection.repository.name()),
            confirm: FormButton::Accept("Rename"),
            fields: vec![Field::Text { label: "&Name:", value: remote.name.clone(), lines: 1, required: Some("Enter a remote name."), suggested_from: None }],
        })),
        Target::Submodule(Some(submodule)) if command == RemoveSubmodule => Some(Prompt::Confirm(format!(
            "Remove submodule {} from {}?\n\nIts folder is deleted. Commit the removal to record it.",
            submodule.path,
            selection.repository.name()
        ))),
        Target::Remote(remote) if command == RemoteRemove => Some(Prompt::Confirm(format!(
            "Remove remote {} from {}?\n\nIts remote-tracking branches are removed too.",
            remote.name,
            selection.repository.name()
        ))),
        _ if matches!(command, TagHere | TagPush | TagDelete | TagCheckout) => tag_prompt(&selection, command, remotes),
        Target::Stash(Some(stash)) if command == StashDrop => Some(Prompt::Confirm(format!(
            "Drop {} in {}?\n\nIts changes are lost.",
            stash.name,
            selection.repository.name()
        ))),
        Target::Stash(Some(stash)) if command == StashRename => Some(Prompt::Form(Form {
            title: "Rename stash".into(),
            intro: format!("New message for {}", stash.name.split_once("  ").map_or(stash.name.as_str(), |(label, _)| label)),
            confirm: FormButton::Accept("Rename"),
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
        Target::Files { files, indices, .. } if command == ResetAllChanges => {
            let name = selection.repository.name();
            let description = if selection.repository.kind == ProviderKind::Git {
                format!("Discard every staged and unstaged change in {name}? Newly added files are deleted, untracked files are kept. This cannot be undone.")
            }
            else {
                format!("Revert every change in {name}? Added files stay on disk as unversioned files. This cannot be undone.")
            };
            Some(Prompt::ReviewFiles { title: "Reset all changes".into(), description, files: files.clone(), indices: indices.clone() })
        }
        Target::Files { files, indices, .. } if command == CleanUntracked => {
            let kind = untracked_name(selection.repository.kind);
            Some(Prompt::ReviewFiles {
                title: format!("Clean {} files", kind.to_lowercase()),
                description: format!("Move the {} files in {} to the {}?", kind.to_lowercase(), selection.repository.name(), platform::TRASH_NAME),
                files: files.clone(),
                indices: indices.clone(),
            })
        }
        Target::Files { files, indices, .. } if command == DeleteFromDisk => Some(Prompt::ReviewFiles {
            title: "Delete files".into(),
            description: format!("Move the listed files in {} to the {}?", selection.repository.name(), platform::TRASH_NAME),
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
    let options = BranchOptions { checkout: true, autostash: false, merge: branch_options.merge, push_tags: branch_options.push_tags };
    let revision = match (&selection.target, command) {
        (Target::RevisionFile(_, [this_version, _]), RestoreFileVersion) => this_version.clone().map(RevisionRequest::RestoreFile),
        (Target::RevisionFile(_, [_, parent_version]), RestoreFileParent) => parent_version.clone().map(RevisionRequest::RestoreFile),
        _ => command.revision_action().and_then(|action| default_revision_request(action, branch_options.autostash)),
    };
    let prompt = prompt.or_else(|| revision_prompt(&selection, command, branch_options.autostash, branch_options.checkout));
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
    let submodule = match &selection.target {
        Target::Submodule(submodule) => {
            let path = submodule.as_ref().map(|submodule| submodule.path.clone());
            match (command, submodule) {
                (UpdateSubmodule, _) => Some(SubmoduleRequest::Update { path }),
                (SyncSubmodule, _) => Some(SubmoduleRequest::Sync { path }),
                (UpdateSubmoduleToLatest, Some(submodule)) => Some(SubmoduleRequest::UpdateToLatest(submodule.clone())),
                (RemoveSubmodule, Some(submodule)) => Some(SubmoduleRequest::Remove { path: submodule.path.clone() }),
                _ => None,
            }
        }
        _ => None,
    };
    let request = ContextRequest { selection, command, options, submodule, revision, stash, tag, remote, worktree, branch_batch: None, push_target: None, submodule_discard: SubmoduleDiscard::Unchecked };
    (request, prompt)
}

fn merge_form(branch: &Reference, current: Option<&str>, merge: MergeKind) -> Form {
    Form {
        title: "Merge".into(),
        intro: "Merge a branch into the current branch".into(),
        confirm: FormButton::Accept("Merge"),
        fields: vec![
            Field::Value { label: "Merge:", value: branch.name.clone() },
            Field::Value { label: "Into:", value: current.unwrap_or("").trim_start_matches("refs/heads/").to_owned() },
            Field::Choice {
                label: "&Option:",
                options: MERGE_KINDS.iter().map(|(_, label, _)| (*label).to_owned()).collect(),
                selected: MERGE_KINDS.iter().find(|(kind, ..)| *kind == merge).map_or("", |(_, label, _)| label).to_owned(),
                filtered_by: None,
                required: None,
            },
            Field::Note(String::new()),
        ],
    }
}

pub(super) fn apply_answers(request: &mut ContextRequest, form: &Form, options: &mut BranchOptions) -> String {
    match request.command {
        ContextCommand::Merge => {
            options.merge = MERGE_KINDS
                .iter()
                .find(|(_, label, _)| *label == form.text(MERGE_OPTION_FIELD))
                .map_or(MergeKind::Default, |(kind, ..)| *kind);
            request.options.merge = options.merge;
            String::new()
        }
        ContextCommand::Create => {
            options.checkout = form.checked(1);
            options.autostash = form.checked(2);
            request.options = *options;
            form.text(0).trim().to_owned()
        }
        ContextCommand::AddSubmodule => {
            request.submodule = Some(SubmoduleRequest::Add {
                url: form.text(0).trim().to_owned(),
                path: form.text(1).trim().to_owned(),
                branch: form.text(2).trim().to_owned(),
                update_nested: form.checked(3),
            });
            String::new()
        }
        ContextCommand::EditSubmodule => {
            if let Target::Submodule(Some(submodule)) = &request.selection.target {
                request.submodule = Some(SubmoduleRequest::Edit {
                    submodule: submodule.clone(),
                    url: form.text(0).trim().to_owned(),
                    branch: form.text(1).trim().to_owned(),
                });
            }
            String::new()
        }
        ContextCommand::ResetToHere => {
            let selected = form.text(RESET_MODE_FIELD);
            let mode = RESET_MODES.iter().find(|(_, label, _)| *label == selected).map_or(ResetMode::Mixed, |(mode, ..)| *mode);
            request.revision = Some(RevisionRequest::Reset(mode));
            String::new()
        }
        ContextCommand::CheckoutRevision => {
            options.autostash = form.checked(CHECKOUT_AUTOSTASH_FIELD);
            request.revision = Some(RevisionRequest::Checkout { autostash: options.autostash });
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
            let publishing = matches!(&request.selection.target, Target::Branch { branch, .. } if branch.upstream.is_none());
            options.push_tags = form.checked(if publishing { PUBLISH_TAGS_FIELD } else { PUSH_TAGS_FIELD });
            request.options.push_tags = options.push_tags;
            request.push_target = Some(if publishing {
                PushTarget::NewBranch {
                    remote: form.text(PUBLISH_REMOTE_FIELD).to_owned(),
                    branch: form.text(PUBLISH_BRANCH_FIELD).trim().to_owned(),
                }
            }
            else {
                PushTarget::Upstream { force_with_lease: form.fields.len() > PUSH_FORCE_FIELD && form.checked(PUSH_FORCE_FIELD) }
            });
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
            let url = form.text(REMOTE_EDITED_FIELD).trim().to_owned();
            request.remote = Some(match request.selection.repository.kind {
                ProviderKind::Svn => RemoteRequest::Relocate { url },
                ProviderKind::Git => {
                    let push_url = match form.fields.get(REMOTE_PUSH_URL_FIELD) {
                        Some(Field::Text { value, .. }) => Some(value.trim().to_owned()),
                        _ => None,
                    };
                    RemoteRequest::EditUrl { name: form.text(0).to_owned(), url, push_url }
                }
            });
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
            options.checkout = form.checked(NEW_BRANCH_CHECKOUT_FIELD);
            request.revision = Some(RevisionRequest::NewBranch {
                name: form.text(NEW_BRANCH_NAME_FIELD).trim().to_owned(),
                checkout: options.checkout,
            });
            String::new()
        }
        ContextCommand::SetUpstream => {
            let selected = form.text(0);
            if selected == NO_UPSTREAM { String::new() } else { selected.to_owned() }
        }
        ContextCommand::CleanUpBranches => {
            request.branch_batch = Some(BranchBatch::Delete {
                names: form.checked_values(BRANCH_CHECKLIST_FIELD),
                on_remote: form.fields.len() > DELETE_ON_REMOTE_FIELD && form.checked(DELETE_ON_REMOTE_FIELD),
            });
            String::new()
        }
        ContextCommand::PushBranches => {
            request.branch_batch = Some(BranchBatch::Push { names: form.checked_values(BRANCH_CHECKLIST_FIELD) });
            String::new()
        }
        ContextCommand::PushTags => {
            request.tag = Some(TagRequest::PushSeveral {
                names: form.checked_values(PUSH_TAGS_CHECKLIST_FIELD),
                remote: form.text(PUSH_TAGS_REMOTE_FIELD).to_owned(),
            });
            String::new()
        }
        ContextCommand::RebaseOnto | ContextCommand::RebaseOntoRevision => {
            let (target, label) = match &request.selection.target {
                Target::Branch { branch, .. } => (branch.target.clone(), branch.name.clone()),
                Target::Revisions { ids, .. } => (ids[0].clone(), revisions::short(&ids[0]).to_owned()),
                _ => return String::new(),
            };
            request.revision = Some(RevisionRequest::Rebase(RebaseRequest {
                kind: RebaseKind::Onto { target, label },
                autostash: form.checked(REBASE_ONTO_AUTOSTASH_FIELD),
                update_refs: form.checked(REBASE_ONTO_UPDATE_REFS_FIELD),
            }));
            String::new()
        }
        ContextCommand::InteractiveRebase => {
            if let Target::Revisions { ids, .. } = &request.selection.target {
                request.revision = Some(RevisionRequest::Rebase(RebaseRequest {
                    kind: RebaseKind::Interactive { from: ids[0].clone(), plan: form.todo(INTERACTIVE_TODO_FIELD) },
                    autostash: form.checked(INTERACTIVE_AUTOSTASH_FIELD),
                    update_refs: form.checked(INTERACTIVE_UPDATE_REFS_FIELD),
                }));
            }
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
    }
}

pub(super) fn apply_context(request: ContextRequest, action: Action, value: &str, temporary_directory: &Path) -> Outcome<String> {
    let ContextRequest { selection, command, options, submodule, revision, stash, tag, remote, worktree, branch_batch, push_target, submodule_discard } = request;
    let ContextSelection {
        repository,
        keys,
        target,
    } = selection;
    match target {
        _ if stash.is_some() => stashes::apply(&repository, &keys, stash.as_ref().unwrap()),
        _ if tag.is_some() => tags::apply(&repository, &keys, tag.as_ref().unwrap()),
        _ if remote.is_some() => remotes::apply(&repository, &keys, remote.as_ref().unwrap()),
        _ if submodule.is_some() => submodules::apply(&repository, &keys, submodule.as_ref().unwrap()),
        _ if worktree.is_some() => worktrees::apply(&repository, &keys, worktree.as_ref().unwrap()),
        _ if branch_batch.is_some() => branches::apply_batch(&repository, &keys, branch_batch.as_ref().unwrap()),
        _ if matches!(revision, Some(RevisionRequest::Rebase(_))) => revisions::apply(&repository, &keys, &[], revision.as_ref().unwrap()),
        Target::Branch { branch, current } => branches::apply(
            &repository,
            &keys,
            command.branch_action().unwrap(),
            &branch,
            current.as_deref(),
            value.trim(),
            push_target.as_ref(),
            options,
        ),
        Target::Revisions { ids, .. } => match (&revision, action) {
            (Some(request), _) => revisions::apply(&repository, &keys, &ids, request),
            (None, Action::Bisect(mark)) => bisect::apply(&repository, &keys, mark, ids.first().map(String::as_str)),
            (None, _) => Err("Unsupported repository operation.".into()),
        },
        Target::Tag(_) => Err("There is no remote to push the tag to. Add a remote first.".into()),
        Target::RevisionFile(..) if revision.is_some() => revisions::apply(&repository, &keys, &[], revision.as_ref().unwrap()),
        Target::FileList | Target::LocalChanges(_) | Target::Repository | Target::Submodule(_) | Target::Stash(_) | Target::NewRemote { .. } | Target::Remote(_) | Target::RevisionFile(..) | Target::NewWorktree | Target::Worktree(_) | Target::BranchGroup | Target::TagGroup => Err("Unsupported repository operation.".into()),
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
                    let destination = platform::TRASH_NAME;
                    let mut paths = Vec::new();
                    let mut kept = 0;
                    for change in &changes {
                        let path = repository.root.join(&change.path);
                        if platform::fits_in_trash(&path)? {
                            paths.push(path);
                        }
                        else {
                            kept += 1;
                        }
                    }
                    let kept_message = match kept {
                        0 => String::new(),
                        1 => format!(" Kept 1 item with a path too long for the {destination}."),
                        count => format!(" Kept {count} items with paths too long for the {destination}."),
                    };
                    if paths.is_empty() {
                        return Err(kept_message.trim_start().into());
                    }
                    return platform::move_to_recycle_bin(&paths)
                        .inspect(|()| {
                            if repository.kind == ProviderKind::Git {
                                remove_emptied_folders(&repository.root, &paths);
                            }
                        })
                        .map(|()| match paths.len() {
                            1 => format!("Moved the file to the {destination}.{kept_message}"),
                            count => format!("Moved {count} files to the {destination}.{kept_message}"),
                        });
                }
                validate_file_action(&repository, &keys, &changes).and_then(|()| {
                    repository.kind.provider().apply(
                        &repository,
                        &keys,
                        action,
                        &changes,
                        "",
                        temporary_directory,
                    )
                })
            })
        }
    }
}

pub(super) fn file_tool(selection: ContextSelection, command: ContextCommand, patch_file: &Path, copy: impl FnOnce(&str) -> Outcome<()>) -> Outcome<()> {
    use ContextCommand::*;
    let ContextSelection { repository, keys, target } = selection;
    match target {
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
                    std::fs::write(patch_file, patch).map_err(|error| error.to_string())
                }
                else {
                    copy(&String::from_utf8_lossy(&patch))
                }
            })
        }
        Target::Branch { branch, .. } | Target::Tag(branch) => copy(&branch.name),
        Target::Stash(stash) => copy(stash.as_ref().map_or("", |stash| stashes::message_of(&stash.name))),
        Target::Revisions { info, .. } if command == CopyInfo => copy(&info),
        Target::Revisions { ids, .. } => copy(&ids.join("\r\n")),
        Target::Submodule(submodule) => copy(submodule.as_ref().map_or("", |submodule| &submodule.path)),
        Target::Remote(remote) => copy(&remote.url),
        Target::RevisionFile(request, _) => copy(&request.path),
        Target::Worktree(worktree) => copy(&worktree.target),
        Target::Repository if command == Reveal => platform::open_path(&repository.root, false),
        Target::Repository if command == OpenTerminal => platform::open_terminal(&repository.root),
        Target::Repository => copy(&repository.root.to_string_lossy()),
        Target::FileList | Target::LocalChanges(_) | Target::NewRemote { .. } | Target::NewWorktree | Target::BranchGroup | Target::TagGroup => Ok(()),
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
                copy(&paths)
            }
        }
    }
}

impl Target {
    pub(super) fn push(log: &History) -> Option<(Self, ContextCommand)> {
        Some((Self::reference(log, log.current_branch()?.clone()), ContextCommand::Push))
    }

    pub(super) fn new_branch(log: &History) -> (Self, ContextCommand) {
        if let Some(branch) = log.current_branch() {
            return (Self::reference(log, branch.clone()), ContextCommand::Create);
        }
        let head_row = log.revisions.iter().position(|revision| revision.head);
        let head = head_row.and_then(|row| revision_target(log, &[row])).unwrap_or_else(|| Self::Revisions {
            ids: vec!["HEAD".to_owned()],
            summary: "HEAD".to_owned(),
            has_merge: false,
            branch: None,
            info: String::new(),
            head_commit: None,
        });
        (head, ContextCommand::BranchHere)
    }

    pub(super) fn reference(log: &History, branch: Reference) -> Self {
        match branch.group {
            "Tags" => Self::Tag(branch),
            "Stashes" => Self::Stash(Some(branch)),
            "Worktrees" => Self::Worktree(branch),
            _ => Self::Branch {
                branch,
                current: log.current_branch().map(|branch| branch.target.clone()),
            },
        }
    }

    pub(super) fn revision_file(browser: &Browser, file: &RevisionFile) -> Option<Self> {
        let log = browser.log.as_ref()?;
        let revision = match browser.comparison().filter(|_| browser.tab == Inspector::Changes) {
            Some(comparison) => comparison.target,
            None => browser.revision.and_then(|row| log.revisions.get(row)).map(|revision| revision.id.clone()),
        };
        let comparing = browser.comparison().is_some() && browser.tab == Inspector::Changes;
        let svn_url = if browser.tab == Inspector::Tree && !file.object.is_empty() {
            file.object.clone()
        }
        else if comparing {
            crate::vcs::history::escaped_url(&log.project_url, &file.path)
        }
        else {
            crate::vcs::history::escaped_url(&log.root_url, &file.path)
        };
        let versions = match (&revision, browser.comparison(), browser.tab) {
            (Some(revision), None, Inspector::Changes) => file_versions(log, revision, file),
            _ => [None, None],
        };
        Some(Self::RevisionFile(BlameRequest { path: file.path.clone(), svn_url, revision }, versions))
    }
}

pub(super) enum ContextStep {
    Browse,
    Open(PathBuf),
    Blame(Vec<PathBuf>, BlameRequest),
    Pull(Option<String>),
    OpenPatch,
    PastePatch,
    Preview(ContextRequest, &'static str, Box<dyn FnOnce() -> Outcome<Form> + Send>),
    Report { title: String, task: &'static str, report: Box<dyn FnOnce() -> String + Send> },
    Request(ContextRequest, Option<Prompt>),
}

impl ContextSelection {
    pub(super) fn available(&self, command: ContextCommand) -> bool {
        match (&self.target, command) {
            (Target::LocalChanges(files), _) => {
                (command != ContextCommand::ResetAllChanges || (files.status.in_progress.is_none() && files.status.has_commits()))
                    && (self.repository.kind == ProviderKind::Git || !matches!(command, ContextCommand::StageAll | ContextCommand::UnstageAll))
                    && !local_change_indices(files, command).is_empty()
            }
            _ => true,
        }
    }

    pub(super) fn working_files(&self) -> Option<&Arc<WorkingFiles>> {
        match &self.target {
            Target::Files { files, .. } | Target::LocalChanges(files) => Some(files),
            _ => None,
        }
    }

    pub(super) fn prepare(self, command: ContextCommand, ready: bool, browser: &mut Browser, options: BranchOptions) -> Option<ContextStep> {
        if !self.entries(ready).iter().any(|&(item, _, enabled)| item == command && enabled) {
            return None;
        }
        let selection = match &self.target {
            Target::LocalChanges(files) => {
                let target = local_changes_target(files, command);
                ContextSelection { target, ..self }
            }
            _ => self,
        };
        selection.prepare_allowed(command, browser, options)
    }

    fn prepare_allowed(self, command: ContextCommand, browser: &mut Browser, options: BranchOptions) -> Option<ContextStep> {
        use ContextCommand::*;
        let no_remotes = browser.log.as_ref().is_some_and(|log| log.remotes.is_empty());
        if let (Target::Branch { branch, current }, Push) = (&self.target, command) {
            if branch.upstream.is_none() && no_remotes {
                let checked_out = current.as_deref() == Some(branch.target.as_str());
                let target = Target::NewRemote { push_branch: checked_out.then(|| branch.name.clone()), push_after: checked_out };
                return ContextSelection { target, ..self }.prepare_allowed(RemoteAdd, browser, options);
            }
        }
        let needs_remote = matches!((&self.target, command), (Target::TagGroup, PushTags) | (Target::Repository, RemoteEditUrl));
        if needs_remote && no_remotes && self.repository.kind == ProviderKind::Git {
            let target = Target::NewRemote { push_branch: browser.log.as_deref().and_then(unpushed_branch), push_after: false };
            return ContextSelection { target, ..self }.prepare_allowed(RemoteAdd, browser, options);
        }
        if let (Target::BranchGroup, Create) = (&self.target, command) {
            let (target, command) = Target::new_branch(browser.log.as_deref()?);
            return ContextSelection { target, ..self }.prepare_allowed(command, browser, options);
        }
        match (&self.target, command) {
            (Target::Branch { branch, .. }, Pull) => {
                return Some(ContextStep::Pull(branch.upstream.as_ref().map(|upstream| upstream.name.clone())));
            }
            (Target::Repository, RepositoryInfo) => {
                let (repository, keys) = (self.repository, self.keys);
                let title = format!("Repository info · {}", repository.name());
                let report = Box::new(move || info::repository_info(&repository, &keys));
                return Some(ContextStep::Report { title, task: "Reading repository info", report });
            }
            (_, ApplyPatch) => return Some(ContextStep::OpenPatch),
            (_, PastePatch) => return Some(ContextStep::PastePatch),
            (Target::Worktree(worktree), WorktreeOpen) => return Some(ContextStep::Open(PathBuf::from(&worktree.target))),
            (Target::Submodule(Some(module)), OpenSubmodule) => {
                return Some(ContextStep::Open(submodules::working_directory(&self.repository, &module.path)));
            }
            (Target::RevisionFile(request, _), Blame) => return Some(ContextStep::Blame(self.keys, request.clone())),
            (Target::RevisionFile(request, _), History) => {
                let path = file_history_path(browser.log.as_ref()?, request);
                let sought = request.revision.clone().map_or(SoughtRevision::Head, SoughtRevision::Id);
                browser.show_history_at(HistoryScope::File(path), sought);
                return Some(ContextStep::Browse);
            }
            (Target::Files { files, indices, .. }, Blame | History) => {
                let file = &files.status.changes[indices[0]];
                if command == Blame {
                    let request = BlameRequest { path: file.path.clone(), svn_url: String::new(), revision: None };
                    return Some(ContextStep::Blame(self.keys, request));
                }
                let path = file.previous_path.as_ref().unwrap_or(&file.path);
                browser.show_history(HistoryScope::File(path.clone()));
                return Some(ContextStep::Browse);
            }
            (Target::Revisions { ids, .. }, CompareLocal) => {
                browser.compare = Some(Comparison { base: ids[0].clone(), target: None });
                browser.select_tab(Inspector::Changes);
                return Some(ContextStep::Browse);
            }
            (Target::Branch { branch, current: Some(current) }, CompareCurrent) => {
                let name = current.trim_start_matches("refs/heads/");
                browser.show_history(HistoryScope::Reference(format!("{name}...{}", branch.name)));
                browser.compare = Some(Comparison { base: current.clone(), target: Some(branch.target.clone()) });
                browser.select_tab(Inspector::Changes);
                return Some(ContextStep::Browse);
            }
            _ => {}
        }
        let remotes: Vec<String> = match command {
            RemoteAdd | TagHere | TagPush | TagDelete | PushTags | Push => browser.log.iter()
                .flat_map(|log| log.remotes.iter().map(|remote| remote.name.clone())).collect(),
            SetUpstream => browser.log.iter()
                .flat_map(|log| log.references.iter().filter(|reference| reference.group == "Remotes" && !reference.symbolic).map(|reference| reference.name.clone()))
                .collect(),
            _ => Vec::new(),
        };
        let log = browser.log.clone();
        let (request, prompt) = prepare_context(self, command, options, &remotes);
        let step = match (&request.selection.target, command, prompt) {
            (Target::BranchGroup, PushBranches, _) => {
                let form = push_branches_form(log.as_deref()?, &request.selection.repository.name());
                ContextStep::Request(request, Some(Prompt::Form(form)))
            }
            (Target::BranchGroup, CleanUpBranches, _) => {
                let (repository, keys) = (request.selection.repository.clone(), request.selection.keys.clone());
                ContextStep::Preview(request, "Finding branches to clean up", Box::new(move || Ok(clean_up_branches_form(&repository, &keys))))
            }
            (Target::TagGroup, PushTags, _) => {
                let (repository, keys) = (request.selection.repository.clone(), request.selection.keys.clone());
                ContextStep::Preview(request, "Checking which tags the remote has", Box::new(move || push_tags_form(&repository, &keys, remotes)))
            }
            (Target::Remote(_) | Target::Repository, RemoteEditUrl, _) => {
                let (repository, keys) = (request.selection.repository.clone(), request.selection.keys.clone());
                let remote = match &request.selection.target {
                    Target::Remote(remote) => Some(remote.name.clone()),
                    _ => None,
                };
                ContextStep::Preview(request, "Reading the URL", Box::new(move || edit_url_form(&repository, &keys, remote)))
            }
            (Target::Branch { branch, current: Some(current) }, RebaseOnto, _) => {
                let form = rebase_onto_form(current.trim_start_matches("refs/heads/"), &branch.name, options.autostash);
                let target = branch.target.clone();
                request.preview(form, "Checking which commits are pushed", move |repo, keys| rebase::pushed_note(rebase::pushed_count(repo, keys, Some(&target))))
            }
            (Target::Revisions { ids, branch: Some(name), summary, .. }, RebaseOntoRevision, _) => {
                let form = rebase_onto_form(name, summary, options.autostash);
                let target = ids[0].clone();
                request.preview(form, "Checking which commits are pushed", move |repo, keys| rebase::pushed_note(rebase::pushed_count(repo, keys, Some(&target))))
            }
            (Target::Revisions { ids, branch: Some(name), .. }, InteractiveRebase, _) => {
                let (repository, keys) = (request.selection.repository.clone(), request.selection.keys.clone());
                let (from, name, autostash) = (ids[0].clone(), name.clone(), options.autostash);
                ContextStep::Preview(request, "Listing commits to rebase", Box::new(move || Ok(interactive_rebase_form(&repository, &keys, &from, &name, autostash))))
            }
            (Target::Branch { branch, current }, Merge, _) => {
                let form = merge_form(branch, current.as_deref(), request.options.merge);
                let target = branch.target.clone();
                request.preview(form, "Checking the merge for conflicts", move |repo, keys| branches::merge_preview(repo, keys, &target))
            }
            (Target::Revisions { ids, .. }, CherryPick | RevertRevision, Some(Prompt::Form(form)))
                if request.selection.repository.kind == ProviderKind::Git => {
                let ids = ids.clone();
                request.preview(form, "Checking for conflicts", move |repo, keys| revisions::replay_preview(repo, keys, &ids, command == RevertRevision))
            }
            (Target::Revisions { ids, .. }, ResetToHere, Some(Prompt::Form(form)))
                if request.selection.repository.kind == ProviderKind::Git => {
                let target = ids[0].clone();
                request.preview(form, "Checking what Hard Reset would discard", move |repo, keys| revisions::hard_reset_preview(repo, keys, &target))
            }
            (_, _, prompt) => ContextStep::Request(request, prompt),
        };
        Some(step)
    }
}

impl ContextRequest {
    fn preview(self, mut form: Form, task: &'static str, check: impl FnOnce(&Repository, &[PathBuf]) -> String + Send + 'static) -> ContextStep {
        let repository = self.selection.repository.clone();
        let keys = self.selection.keys.clone();
        ContextStep::Preview(self, task, Box::new(move || {
            let note = check(&repository, &keys);
            if let Some(Field::Note(text)) = form.fields.last_mut().filter(|field| matches!(field, Field::Note(text) if text.is_empty())) {
                *text = note;
            }
            else {
                form.fields.push(Field::Note(note));
            }
            Ok(form)
        }))
    }

    pub(super) fn stash_retry(&self) -> Option<Self> {
        if self.options.autostash || !self.options.switches(self.command.branch_action()?) {
            return None;
        }
        let mut retry = self.clone();
        retry.options.autostash = true;
        Some(retry)
    }

    pub(super) fn needs_submodule_check(&self) -> bool {
        self.submodule_discard == SubmoduleDiscard::Unchecked && self.selection.action(self.command) == Some(Action::Discard)
    }

    pub(super) fn check_submodules(&mut self) -> Outcome<Option<String>> {
        let selection = &self.selection;
        let Target::Files { files, indices, .. } = &selection.target else {
            return Err("Select files before discarding changes.".into());
        };
        let names = indices.iter().map(|&index| files.status.changes[index].path.as_str()).collect::<Vec<_>>();
        let paths = submodules::among(&selection.repository, &selection.keys, &names)?;
        let inside = submodules::changes_inside(&selection.repository, &selection.keys, &paths)?;
        self.submodule_discard = SubmoduleDiscard::Reset { paths, wipe_inside: !inside.is_empty() };
        if inside.is_empty() {
            return Ok(None);
        }
        let listing = inside.iter().map(|changes| format!("{}: {} modified, {} untracked", changes.path, changes.modified, changes.untracked))
            .collect::<Vec<_>>().join("\n");
        Ok(Some(format!("These submodules have their own uncommitted changes:\n\n{listing}\n\nDelete those changes and untracked files, then check out the recorded commits? This cannot be undone.")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vcs::{InProgress, SequenceKind, Snapshot};

    fn local_changes(changes: &[(&str, Area)], in_progress: bool) -> ContextSelection {
        let changes = changes.iter().map(|&(path, area)| Change { path: path.into(), area, status: String::new(), directory: false, previous_path: None }).collect();
        let mut snapshot = Snapshot::new(String::new(), changes, true);
        if in_progress {
            snapshot.in_progress = Some(InProgress { kind: SequenceKind::Merge, description: String::new() });
        }
        let refresh = super::super::working_files::Refresh::prepare(Arc::new(snapshot), None, Default::default(), Arc::default(), "".into());
        ContextSelection { repository: Repository { root: PathBuf::from("repo"), kind: ProviderKind::Git }, keys: Vec::new(), target: Target::LocalChanges(refresh.snapshot) }
    }

    fn enabled_commands(selection: &ContextSelection) -> Vec<(ContextCommand, bool)> {
        selection.entries(true).into_iter().map(|(command, _, enabled)| (command, enabled)).collect()
    }

    #[test]
    fn local_changes_menu_enables_only_entries_with_files_to_act_on() {
        use ContextCommand::{CleanUntracked, ResetAllChanges, StageAll, UnstageAll};
        let mixed = local_changes(&[("a", Area::Staged), ("a", Area::Working), ("b", Area::Untracked), ("c", Area::Ignored)], false);
        assert!(enabled_commands(&mixed) == [(StageAll, true), (UnstageAll, true), (ResetAllChanges, true), (CleanUntracked, true)]);
        let Some(files) = mixed.working_files() else {
            unreachable!()
        };
        assert_eq!(local_change_indices(files, ResetAllChanges), [0]);
        assert_eq!(local_change_indices(files, CleanUntracked), [2]);
        assert_eq!(local_change_indices(files, StageAll), [1, 2]);
        assert_eq!(local_change_indices(files, UnstageAll), [0]);
        assert!(!mixed.entries(false).iter().any(|&(_, _, enabled)| enabled));
        let tracked_only = local_changes(&[("a", Area::Working), ("c", Area::Ignored)], false);
        assert!(enabled_commands(&tracked_only) == [(StageAll, true), (UnstageAll, false), (ResetAllChanges, true), (CleanUntracked, false)]);
        let merging = local_changes(&[("a", Area::Blocked), ("b", Area::Untracked)], true);
        assert!(enabled_commands(&merging) == [(StageAll, true), (UnstageAll, false), (ResetAllChanges, false), (CleanUntracked, true)]);
        assert_eq!(merging.entries(true)[2].1, "Reset All Changes… (abort the merge first)");
        let snapshot = Snapshot::new("No commits yet on main".into(), vec![Change { path: "a".into(), area: Area::Staged, status: String::new(), directory: false, previous_path: None }], true);
        let refresh = super::super::working_files::Refresh::prepare(Arc::new(snapshot), None, Default::default(), Arc::default(), "".into());
        assert!(!refresh.snapshot.can_stash);
        let fresh = ContextSelection { target: Target::LocalChanges(refresh.snapshot), ..merging };
        assert!(enabled_commands(&fresh) == [(StageAll, false), (UnstageAll, true), (ResetAllChanges, false), (CleanUntracked, false)]);
    }

    #[test]
    fn deleting_untracked_files_removes_the_folders_it_empties() {
        let root = std::env::current_dir().unwrap().join(".temp").join("emptied-folders");
        let _ = std::fs::remove_dir_all(&root);
        let kept = root.join("kept");
        let nested = root.join("gone").join("deeper");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::create_dir_all(&kept).unwrap();
        std::fs::write(kept.join("other.txt"), "").unwrap();
        remove_emptied_folders(&root, &[nested.join("file.txt"), kept.join("file.txt")]);
        assert!(!root.join("gone").exists());
        assert!(kept.exists() && root.exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn paths_the_recycle_bin_would_lose_do_not_fit() {
        let root = std::env::current_dir().unwrap().join(".temp").join("recycle-limit");
        let _ = std::fs::remove_dir_all(&root);
        let folder = root.join("a".repeat(100)).join("b".repeat(60));
        std::fs::create_dir_all(&folder).unwrap();
        let file_with_length = |length: usize| {
            let file = folder.join("c".repeat(length - folder.as_os_str().len() - 1));
            std::fs::write(&file, "").unwrap();
            file
        };
        assert_eq!(platform::fits_in_trash(&file_with_length(259)), Ok(true));
        assert_eq!(platform::fits_in_trash(&root), Ok(true));
        assert_eq!(platform::fits_in_trash(&file_with_length(260)), Ok(false));
        assert_eq!(platform::fits_in_trash(&root), Ok(false));
        assert!(platform::fits_in_trash(&root.join("missing")).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    fn svn_history() -> History {
        let mut log = History::default();
        log.root_url = "https://example.com/svn/repo".into();
        log.project_url = "https://example.com/svn/repo/trunk%20one".into();
        log
    }

    fn request(path: &str, svn_url: &str) -> BlameRequest {
        BlameRequest { path: path.into(), svn_url: svn_url.into(), revision: Some("7".into()) }
    }

    #[test]
    fn file_history_uses_the_working_copy_path_when_the_file_is_inside_it() {
        assert_eq!(file_history_path(&History::default(), &request("src/main.rs", "")), "src/main.rs");
        let log = svn_history();
        let inside = request("trunk one/src/a b.txt", "https://example.com/svn/repo/trunk%20one/src/a%20b.txt");
        assert_eq!(file_history_path(&log, &inside), "src/a b.txt");
        let outside = request("branches/x/a.txt", "https://example.com/svn/repo/branches/x/a.txt");
        assert_eq!(file_history_path(&log, &outside), outside.svn_url);
    }
}

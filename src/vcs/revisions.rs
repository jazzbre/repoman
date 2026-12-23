use super::process::Client;
use super::{Outcome, ProviderKind, Repository};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RevisionAction {
    Reset,
    Checkout,
    CherryPick,
    Revert,
    Copy,
    NewBranch,
    Undo,
    RestoreFile,
    Rebase,
}

impl RevisionAction {
    pub fn progress(self) -> &'static str {
        match self {
            Self::Reset => "Resetting",
            Self::Checkout => "Checking out revision",
            Self::CherryPick => "Cherry-picking",
            Self::Revert => "Reverting commits",
            Self::Copy => "Creating branch or tag",
            Self::NewBranch => "Creating branch",
            Self::Undo => "Undoing the last commit",
            Self::RestoreFile => "Restoring file",
            Self::Rebase => "Rebasing",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetMode {
    Soft,
    Mixed,
    Hard,
}

pub const RESET_MODES: [(ResetMode, &str, &str); 3] = [
    (ResetMode::Soft, "Soft: keep all changes staged", "--soft"),
    (ResetMode::Mixed, "Mixed: keep changes in the working copy", "--mixed"),
    (ResetMode::Hard, "Hard: discard all changes", "--hard"),
];

pub const MAINLINE_PARENTS: [&str; 2] = ["1: the branch merged into", "2: the merged branch"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Replay {
    pub no_commit: bool,
    pub record_origin: bool,
    pub mainline: Option<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RevisionRequest {
    Reset(ResetMode),
    Checkout { autostash: bool },
    CherryPick(Replay),
    Revert(Replay),
    Copy { destination: String, message: String },
    NewBranch { name: String, checkout: bool },
    Undo,
    RestoreFile(FileVersion),
    Rebase(super::rebase::RebaseRequest),
}

pub fn last_message(repository: &Repository, keys: &[PathBuf]) -> Outcome<String> {
    message_of(repository, keys, "HEAD")
}

pub fn message_of(repository: &Repository, keys: &[PathBuf], revision: &str) -> Outcome<String> {
    let message = Client::new(ProviderKind::Git, &repository.root, keys).args(&["log", "-1", "--format=%B", revision, "--"]).output()?;
    Ok(String::from_utf8_lossy(&message).trim_end().to_owned())
}

pub fn pushed_upstream(repository: &Repository, keys: &[PathBuf]) -> Outcome<Option<String>> {
    let git = || Client::new(ProviderKind::Git, &repository.root, keys);
    let Ok(upstream) = git().args(&["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"]).output() else {
        return Ok(None);
    };
    let upstream = String::from_utf8_lossy(&upstream).trim().to_owned();
    let unpushed = git().args(&["rev-list", "--count", "HEAD", "--not", &upstream]).output()?;
    Ok((String::from_utf8_lossy(&unpushed).trim() == "0").then_some(upstream))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileVersion {
    pub working_path: String,
    pub source: String,
    pub label: String,
}

pub fn restore_file(repository: &Repository, keys: &[PathBuf], version: &FileVersion) -> Outcome<String> {
    let FileVersion { working_path, source, label } = version;
    match repository.kind {
        ProviderKind::Git => {
            Client::new(ProviderKind::Git, &repository.root, keys)
                .args(&["restore", &format!("--source={source}"), "--worktree", "--", working_path])
                .output()?;
        }
        ProviderKind::Svn => {
            let content = Client::new(ProviderKind::Svn, &repository.root, keys).args(&["cat", "--", source]).output()?;
            let destination = repository.root.join(working_path);
            if let Some(folder) = destination.parent() {
                std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
            }
            std::fs::write(&destination, content).map_err(|error| error.to_string())?;
        }
    }
    Ok(format!("Restored {working_path} from {label}."))
}

pub fn short(id: &str) -> &str {
    &id[..id.len().min(8)]
}

pub fn hard_reset_preview(repository: &Repository, keys: &[PathBuf], target: &str) -> String {
    let git = || Client::new(ProviderKind::Git, &repository.root, keys);
    // A staged edit can be reversed in the working tree and disappear from a diff against HEAD.
    let status = git().args(&["--no-optional-locks", "status", "--porcelain=v1", "--no-renames", "-uno", "-z"]).output();
    let incoming = git().args(&["diff", "--cached", "-R", "--no-renames", "--diff-filter=A", "--name-only", "-z", target, "--"]).output();
    let (Ok(status), Ok(incoming)) = (status, incoming) else {
        return "Could not check which files Hard Reset may overwrite. Hard discards staged and unstaged changes.".into();
    };
    let status = String::from_utf8_lossy(&status);
    let incoming = String::from_utf8_lossy(&incoming);
    let mut paths: std::collections::BTreeSet<_> = status.split_terminator('\0')
        .filter_map(|record| record.get(3..))
        .collect();
    // A path absent from the index can still block checkout of the target tree.
    for path in incoming.split_terminator('\0') {
        let mut candidate = path;
        loop {
            match repository.root.join(candidate).symlink_metadata() {
                Ok(entry) => {
                    if candidate == path || !entry.is_dir() || entry.is_symlink() {
                        paths.insert(candidate);
                    }
                    break;
                }
                Err(error) if matches!(error.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => {
                    let Some((parent, _)) = candidate.rsplit_once('/') else {
                        break;
                    };
                    candidate = parent;
                }
                Err(_) => return "Could not check all paths. Hard discards local changes and may overwrite untracked files.".into(),
            }
        }
    }
    if paths.is_empty() {
        return "No staged or unstaged changes found. Hard resets the index and working tree to the selected commit.".into();
    }
    const DISPLAY_LIMIT: usize = 200;
    let remaining = paths.len().saturating_sub(DISPLAY_LIMIT);
    let mut note = String::from("Hard Reset may discard local changes or overwrite these paths:");
    for path in paths.into_iter().take(DISPLAY_LIMIT) {
        note.push_str("\r\n");
        note.push_str(path);
    }
    if remaining > 0 {
        note.push_str(&format!("\r\n… and {remaining} more paths."));
    }
    note
}

const REPLAY_PREVIEW_LIMIT: usize = 20;

pub fn replay_preview(repository: &Repository, keys: &[PathBuf], newest_first: &[String], reverting: bool) -> String {
    let git = || Client::new(ProviderKind::Git, &repository.root, keys).args(&["-c", "user.name=repoman", "-c", "user.email=repoman@localhost"]);
    let text = |arguments: &[&str]| -> Outcome<String> { Ok(String::from_utf8_lossy(&git().args(arguments).output()?).trim().to_owned()) };
    let operation = if reverting { "Revert" } else { "Cherry-pick" };
    let ordered: Vec<&String> = if reverting { newest_first.iter().collect() } else { newest_first.iter().rev().collect() };
    let checked = ordered.len().min(REPLAY_PREVIEW_LIMIT);
    let simulate = || -> Outcome<String> {
        let mut result_tree = text(&["rev-parse", "HEAD^{tree}"])?;
        for commit in &ordered[..checked] {
            let commit_tree = format!("{commit}^{{tree}}");
            let parent_tree = format!("{commit}^^{{tree}}");
            let (base, theirs) = if reverting { (commit_tree, parent_tree) } else { (parent_tree, commit_tree) };
            let base_commit = text(&["commit-tree", "-m", "preview", &base])?;
            let ours_commit = text(&["commit-tree", "-m", "preview", "-p", &base_commit, &result_tree])?;
            let theirs_commit = text(&["commit-tree", "-m", "preview", "-p", &base_commit, &theirs])?;
            let output = git().args(&["merge-tree", "--write-tree", "--name-only", "--no-messages", &ours_commit, &theirs_commit]).diff_output()?;
            let output = String::from_utf8_lossy(&output);
            let mut lines = output.lines();
            result_tree = lines.next().unwrap_or_default().to_owned();
            let conflicts: Vec<&str> = lines.take_while(|line| !line.is_empty()).collect();
            if !conflicts.is_empty() {
                let operation = if ordered.len() == 1 { operation.to_owned() } else { format!("{operation} of {}", short(commit)) };
                return Ok(super::branches::conflict_note(&operation, &conflicts));
            }
        }
        if checked < ordered.len() {
            return Ok(format!("The first {checked} commits can be applied without conflicts."));
        }
        Ok(super::branches::conflict_note(operation, &[]))
    };
    simulate().unwrap_or_else(|_| format!("Could not check the {} for conflicts.", operation.to_lowercase()))
}

pub fn apply(repository: &Repository, keys: &[PathBuf], newest_first: &[String], request: &RevisionRequest) -> Outcome<String> {
    match request {
        RevisionRequest::RestoreFile(version) => return restore_file(repository, keys, version),
        RevisionRequest::Rebase(rebase) => return super::rebase::run(repository, keys, rebase),
        _ => {}
    }
    let first = newest_first.first().ok_or("Select a revision first.")?;
    if repository.kind == ProviderKind::Svn {
        return apply_svn(repository, keys, newest_first, request);
    }
    let git = || Client::new(ProviderKind::Git, &repository.root, keys);
    match request {
        RevisionRequest::Reset(mode) => {
            let (.., argument) = RESET_MODES.iter().find(|(candidate, ..)| candidate == mode).ok_or("Choose a reset mode.")?;
            git().args(&["reset", argument, first, "--"]).output()?;
            Ok(format!("Reset to {}.", short(first)))
        }
        RevisionRequest::Checkout { autostash } => {
            let checkout = || super::submodules::following(repository, keys, || {
                git().args(&["switch", "--detach", first]).output().map(|_| format!("Checked out {} on a detached HEAD.", short(first)))
            });
            if *autostash {
                super::branches::with_stash(repository, keys, "repoman: checking out a commit", checkout)
            }
            else {
                checkout()
            }
        }
        RevisionRequest::RestoreFile(_) | RevisionRequest::Rebase(_) => Err("Run this through revisions::apply.".into()),
        RevisionRequest::Undo => {
            let head = git().args(&["rev-parse", "HEAD"]).output()?;
            if String::from_utf8_lossy(&head).trim() != first {
                return Err("The last commit changed. Refresh and try again.".into());
            }
            let parent = format!("{first}^");
            if git().args(&["rev-parse", "--verify", "--quiet", &parent]).output().is_ok() {
                git().args(&["reset", "--soft", &parent, "--"]).output()?;
            }
            else {
                git().args(&["update-ref", "ORIG_HEAD", first]).output()?;
                git().args(&["update-ref", "-d", "HEAD"]).output()?;
            }
            Ok(format!("Undid commit {}. Its changes are staged.", short(first)))
        }
        RevisionRequest::CherryPick(replay) | RevisionRequest::Revert(replay) => {
            let reverting = matches!(request, RevisionRequest::Revert(_));
            let mut arguments = vec![if reverting { "revert" } else { "cherry-pick" }];
            if reverting {
                arguments.push("--no-edit");
            }
            if replay.no_commit {
                arguments.push("--no-commit");
            }
            if replay.record_origin && !reverting {
                arguments.push("-x");
            }
            let mainline = replay.mainline.map(|parent| parent.to_string());
            if let Some(parent) = &mainline {
                arguments.extend(["-m", parent]);
            }
            let ordered: Vec<&str> = if reverting {
                newest_first.iter().map(String::as_str).collect()
            }
            else {
                newest_first.iter().rev().map(String::as_str).collect()
            };
            arguments.extend(ordered);
            let count = newest_first.len();
            let noun = if count == 1 { format!("commit {}", short(first)) } else { format!("{count} commits") };
            match (git().args(&arguments).output(), super::git::sequence_in_progress(&repository.root)) {
                (Err(_), Some(state)) => Ok(format!("{} stopped on conflicts. Resolve them, then continue.", state.description)),
                (Err(error), None) => Err(error),
                (Ok(_), _) if replay.no_commit => Ok(format!("Applied {noun} without committing. Review and commit the changes.")),
                (Ok(_), _) if reverting => Ok(format!("Reverted {noun}.")),
                (Ok(_), _) => Ok(format!("Cherry-picked {noun}.")),
            }
        }
        RevisionRequest::Copy { .. } => Err("Create branches from commits with New Branch.".into()),
        RevisionRequest::NewBranch { name, checkout } => {
            git().args(&["branch", "--", name, first]).output()?;
            if *checkout {
                return super::submodules::following(repository, keys, || {
                    git().args(&["switch", name]).output().map(|_| format!("Created and checked out {name} at {}.", short(first)))
                });
            }
            Ok(format!("Created {name} at {}.", short(first)))
        }
    }
}

fn apply_svn(repository: &Repository, keys: &[PathBuf], newest_first: &[String], request: &RevisionRequest) -> Outcome<String> {
    let svn = || Client::new(ProviderKind::Svn, &repository.root, keys);
    let first = &newest_first[0];
    match request {
        RevisionRequest::Checkout { .. } => {
            svn().args(&["update", "--non-interactive", "-r", first, "."]).output()?;
            Ok(format!("Updated the working copy to r{first}."))
        }
        RevisionRequest::Reset(_) => {
            svn().args(&["merge", "--non-interactive", "-r", &format!("HEAD:{first}"), "."]).output()?;
            Ok(format!("Reverted the working copy to r{first}. Commit the changes to keep them."))
        }
        RevisionRequest::Revert(_) => {
            let changes = newest_first.iter().map(|id| format!("-{id}")).collect::<Vec<_>>().join(",");
            svn().args(&["merge", "--non-interactive", "-c", &changes, "."]).output()?;
            Ok(format!("Reverted the changes from {} revision(s). Commit them to keep them.", newest_first.len()))
        }
        RevisionRequest::Copy { destination, message } => {
            let source = format!("{}@{first}", super::remotes::working_copy_url(repository, keys)?);
            svn().args(&["copy", "--non-interactive", "--parents", "-m", message, &source, destination]).output()?;
            Ok(format!("Copied r{first} to {destination}."))
        }
        RevisionRequest::CherryPick(_) | RevisionRequest::NewBranch { .. } | RevisionRequest::Undo => Err("This needs Git.".into()),
        RevisionRequest::RestoreFile(_) | RevisionRequest::Rebase(_) => Err("Run this through revisions::apply.".into()),
    }
}

use super::history::Reference;
use super::process::Client;
use super::submodules::following;
use super::{Outcome, ProviderKind, Repository};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub(super) const REFERENCE_FORMAT: &str = "--format=%(refname)%09%(HEAD)%09%(symref)%09%(upstream:short)%09%(upstream:remotename)%09%(upstream:remoteref)%09%(upstream)%09%(upstream:track,nobracket)";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upstream {
    pub name: String,
    pub(crate) remote: String,
    destination: String,
    reference: String,
    pub ahead: u32,
    pub behind: u32,
}

impl Upstream {
    fn location(&self) -> (&str, &str, &str, &str) {
        (&self.name, &self.remote, &self.destination, &self.reference)
    }
}

fn track_count(track: &str, direction: &str) -> u32 {
    track
        .split(", ")
        .find_map(|part| part.strip_prefix(direction)?.trim().parse().ok())
        .unwrap_or(0)
}

pub(super) fn parse_reference(line: &str) -> Option<Reference> {
    let mut fields = line.split('\t');
    let target = fields.next()?;
    let current = fields.next()?.trim() == "*";
    let symbolic = !fields.next()?.is_empty();
    let upstream = fields.next()?;
    let remote = fields.next()?;
    let destination = fields.next()?;
    let upstream_reference = fields.next().unwrap_or("");
    let track = fields.next().unwrap_or("");
    let (group, name) = [
        ("refs/heads/", "Branches"),
        ("refs/remotes/", "Remotes"),
        ("refs/tags/", "Tags"),
    ]
    .into_iter()
    .find_map(|(prefix, group)| Some((group, target.strip_prefix(prefix)?)))?;
    Some(Reference {
        group,
        name: name.into(),
        target: target.into(),
        current,
        symbolic,
        upstream: (!remote.is_empty() && destination.starts_with("refs/heads/")).then(|| {
            Upstream {
                name: upstream.into(),
                remote: remote.into(),
                destination: destination.into(),
                reference: upstream_reference.into(),
                ahead: track_count(track, "ahead "),
                behind: track_count(track, "behind "),
            }
        }),
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BranchAction {
    Switch,
    Track,
    Create,
    Merge,
    Pull,
    Push,
    Rename,
    Delete,
    FastForward,
    SetUpstream,
    DeleteSeveral,
    PushSeveral,
}

impl BranchAction {
    pub fn progress(self) -> &'static str {
        match self {
            Self::Switch | Self::Track => "Switching branches",
            Self::Create => "Creating branch",
            Self::Merge => "Merging branches",
            Self::Pull => "Pulling branch",
            Self::Push => "Pushing branch",
            Self::Rename => "Renaming branch",
            Self::Delete => "Deleting branch",
            Self::FastForward => "Fast-forwarding branch",
            Self::SetUpstream => "Setting the upstream",
            Self::DeleteSeveral => "Deleting branches",
            Self::PushSeveral => "Pushing branches",
        }
    }

    pub fn available(self, branch: &Reference, current: Option<&str>) -> bool {
        if branch.symbolic {
            return false;
        }
        let local = branch.group == "Branches";
        let remote = branch.group == "Remotes";
        let checked_out = current == Some(&branch.target);
        match self {
            Self::Switch => local && !checked_out,
            Self::Delete => remote || local && !checked_out,
            Self::Track => remote,
            Self::Create => local || remote,
            Self::Merge => (local || remote) && current.is_some() && !checked_out,
            Self::Pull => local && checked_out,
            Self::Push => local,
            Self::Rename | Self::SetUpstream => local,
            Self::DeleteSeveral | Self::PushSeveral => false,
            Self::FastForward => local && branch.upstream.as_ref().is_some_and(|upstream| upstream.behind > 0 && upstream.ahead == 0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BranchOptions {
    pub checkout: bool,
    pub autostash: bool,
    pub merge: MergeKind,
    pub push_tags: bool,
}

impl Default for BranchOptions {
    fn default() -> Self {
        Self { checkout: true, autostash: false, merge: MergeKind::Default, push_tags: false }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MergeKind {
    #[default]
    Default,
    NoFastForward,
    Squash,
    NoCommit,
}

pub const MERGE_KINDS: [(MergeKind, &str, &[&str]); 4] = [
    (MergeKind::Default, "Default — fast-forward if possible", &[]),
    (MergeKind::NoFastForward, "No fast-forward — always create a merge commit (--no-ff)", &["--no-ff"]),
    (MergeKind::Squash, "Squash — stage all changes for one new commit (--squash)", &["--squash"]),
    (MergeKind::NoCommit, "Don't commit — merge, then stop before committing (--no-commit)", &["--no-commit", "--no-ff"]),
];

pub fn merge_preview(repository: &Repository, keys: &[PathBuf], target: &str) -> String {
    let git = || Client::new(ProviderKind::Git, &repository.root, keys);
    let contains = |ancestor: &str, descendant: &str| {
        git().args(&["merge-base", "--is-ancestor", ancestor, descendant]).output().is_ok()
    };
    if contains(target, "HEAD") {
        return "Already up to date. There is nothing to merge.".into();
    }
    if contains("HEAD", target) {
        return "Merge can be done without conflicts. Default fast-forwards.".into();
    }
    let Ok(output) = git()
        .args(&["merge-tree", "--write-tree", "--name-only", "--no-messages", "HEAD", target])
        .diff_output()
    else {
        return "Could not check the merge for conflicts.".into();
    };
    let output = String::from_utf8_lossy(&output);
    conflict_note("Merge", &output.lines().skip(1).take_while(|line| !line.is_empty()).collect::<Vec<_>>())
}

pub(super) fn conflict_note(operation: &str, conflicts: &[&str]) -> String {
    match conflicts {
        [] => format!("{operation} can be done without conflicts."),
        [path] => format!("{operation} will have a conflict in {path}."),
        _ => format!("{operation} will have conflicts in {} files: {}.", conflicts.len(), conflicts.join(", ")),
    }
}

impl BranchOptions {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn switches(self, action: BranchAction) -> bool {
        match action {
            BranchAction::Switch | BranchAction::Track => true,
            BranchAction::Create => self.checkout,
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PushTarget {
    Upstream { force_with_lease: bool },
    NewBranch { remote: String, branch: String },
}

pub fn publish_remote<'a>(remotes: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let remotes: Vec<&str> = remotes.into_iter().collect();
    match remotes.as_slice() {
        [only] => Some(only),
        _ => remotes.into_iter().find(|remote| *remote == "origin"),
    }
}

pub fn split_remote_branch<'a>(name: &'a str, remotes: impl Iterator<Item = &'a str>) -> Option<(&'a str, &'a str)> {
    remotes
        .filter_map(|remote| Some((remote, name.strip_prefix(remote)?.strip_prefix('/')?)))
        .max_by_key(|(remote, _)| remote.len())
}

fn explain_rejected_push(error: String) -> String {
    let advice = [
        ("(stale info)", "The remote branch changed since your last fetch. Fetch and review it first."),
        ("(fetch first)", "The remote has commits you haven't fetched. Fetch, then pull before pushing."),
        ("(non-fast-forward)", "The remote has commits that aren't on this branch. Pull them first, or force push to replace them."),
    ];
    match advice.iter().find(|(reason, _)| error.contains(reason)) {
        Some((_, advice)) => format!("{advice}\n{error}"),
        None => error,
    }
}

pub fn blocked_by_local_changes(error: &str) -> bool {
    error.contains("would be overwritten by checkout")
}

pub struct PullRequest {
    pub remote: String,
    pub branch: String,
    pub rebase: bool,
    pub autostash: bool,
}

pub fn pull(repository: &Repository, keys: &[PathBuf], request: &PullRequest, expected_current: &str) -> Outcome<String> {
    let git = || Client::new(ProviderKind::Git, &repository.root, keys);
    let head = git().args(&["rev-parse", "--symbolic-full-name", "HEAD"]).output()?;
    if String::from_utf8_lossy(&head).trim_end() != expected_current {
        return Err("The current branch has changed. Refresh and try again.".into());
    }
    let remote_branch = request
        .branch
        .strip_prefix(&request.remote)
        .and_then(|rest| rest.strip_prefix('/'))
        .ok_or("Choose a branch from the selected remote.")?;
    following(repository, keys, || {
        let output = git()
            .args(&[
                "pull",
                "--no-edit",
                if request.rebase { "--rebase" } else { "--no-rebase" },
                if request.autostash { "--autostash" } else { "--no-autostash" },
                "--",
                &request.remote,
                remote_branch,
            ])
            .output();
        match (output, super::git::sequence_in_progress(&repository.root)) {
            (Err(_), Some(state)) => Ok(format!("{} stopped on conflicts. Resolve them, then continue.", state.description)),
            (output, _) => Ok(String::from_utf8_lossy(&output?).lines().last().unwrap_or("Pull complete.").into()),
        }
    })
}

pub fn apply(
    repository: &Repository,
    keys: &[PathBuf],
    action: BranchAction,
    branch: &Reference,
    expected_current: Option<&str>,
    new_name: &str,
    push_target: Option<&PushTarget>,
    options: BranchOptions,
) -> Outcome<String> {
    if repository.kind != ProviderKind::Git {
        return Err("Branch operations require Git.".into());
    }
    let git = || Client::new(ProviderKind::Git, &repository.root, keys);
    let listed = git()
        .args(&["for-each-ref", REFERENCE_FORMAT, "--", &branch.target])
        .output()?;
    let selected = String::from_utf8_lossy(&listed)
        .lines()
        .filter_map(parse_reference)
        .find(|reference| reference.target == branch.target)
        .ok_or("The selected branch has gone away. Refresh and choose a branch again.")?;
    let head = git()
        .args(&["rev-parse", "--symbolic-full-name", "HEAD"])
        .output()?;
    let head = String::from_utf8_lossy(&head);
    let current = head.trim_end();
    let current = current.starts_with("refs/heads/").then_some(current);
    if !action.available(&selected, current)
        || expected_current != current
        || (action == BranchAction::Push
            && selected.upstream.as_ref().map(Upstream::location) != branch.upstream.as_ref().map(Upstream::location))
    {
        return Err("The branch or its upstream has changed. Refresh and try again.".into());
    }
    if matches!(push_target, Some(PushTarget::Upstream { force_with_lease: true })) && selected.upstream != branch.upstream {
        return Err("The upstream has other commits now. Refresh and review them before force pushing.".into());
    }
    if matches!(
        action,
        BranchAction::Create | BranchAction::Rename | BranchAction::Track
    ) {
        let checked = git()
            .args(&["check-ref-format", "--branch", new_name])
            .output()?;
        if String::from_utf8_lossy(&checked).trim_end() != new_name {
            return Err("Enter a literal branch name.".into());
        }
        let local = git().args(&["for-each-ref", "--format=%(refname)", "refs/heads"]).output()?;
        let local = String::from_utf8_lossy(&local);
        let renamed = (action == BranchAction::Rename).then_some(selected.name.as_str());
        for existing in local.lines().filter_map(|line| line.strip_prefix("refs/heads/")).filter(|name| Some(*name) != renamed) {
            if existing == new_name {
                return Err(format!("A branch named {new_name} already exists."));
            }
            let (folder, nested) = if new_name.starts_with(&format!("{existing}/")) {
                (existing, new_name)
            }
            else {
                (new_name, existing)
            };
            if nested.starts_with(&format!("{folder}/")) {
                return Err(format!(
                    "{new_name} can't be created because the branch {existing} exists. Git can't have a branch named {folder} and branches inside {folder}/ at the same time. Rename or delete {existing}, or pick another name."
                ));
            }
        }
    }
    let name = &selected.name;
    let target = &selected.target;
    let mut command = match action {
        BranchAction::Switch => git().args(&["switch", "--no-guess", "--", name]),
        BranchAction::Track => git().args(&["switch", "--track", "-c", new_name, "--", target]),
        BranchAction::Create if options.checkout => git().args(&["switch", "--no-track", "-c", new_name, target]),
        BranchAction::Create => git().args(&["branch", "--no-track", "--", new_name, target]),
        BranchAction::Merge => {
            let arguments = MERGE_KINDS.iter().find(|(kind, ..)| *kind == options.merge).map_or(&[][..], |(.., arguments)| arguments);
            return following(repository, keys, || {
                let merged = git().args(&["merge", "--no-edit"]).args(arguments).args(&["--", target]).output();
                match (merged, options.merge, super::git::sequence_in_progress(&repository.root)) {
                    (Err(_), _, Some(state)) => Ok(format!("{} stopped on conflicts. Resolve them, then continue.", state.description)),
                    (Err(error), ..) => Err(error),
                    (Ok(_), MergeKind::Squash, _) => Ok(format!("Squashed {name} into staged changes. Commit them when ready.")),
                    (Ok(_), MergeKind::NoCommit, _) => Ok(format!("Merged {name} without committing. Review the changes, then continue the merge.")),
                    (Ok(output), ..) => Ok(String::from_utf8_lossy(&output).lines().last().unwrap_or("Merge complete.").to_owned()),
                }
            });
        }
        BranchAction::Rename => git().args(&["branch", "-m", "--", name, new_name]),
        BranchAction::Delete if selected.group == "Remotes" => {
            let remotes = git().args(&["remote"]).output()?;
            let remotes = String::from_utf8_lossy(&remotes);
            let (remote, remote_branch) = split_remote_branch(name, remotes.lines()).ok_or("The remote of this branch has gone away. Refresh and try again.")?;
            let destination = format!("refs/heads/{remote_branch}");
            git().args(&["push", &format!("--force-with-lease={destination}"), "--no-follow-tags", "--", remote, &format!(":{destination}")]).output().map_err(explain_rejected_push)?;
            return Ok(format!("Deleted {remote_branch} on {remote}."));
        }
        BranchAction::Delete => git().args(&["branch", "-d", "--", name]),
        BranchAction::Pull => return Err("Pull through the Pull dialog.".into()),
        BranchAction::DeleteSeveral | BranchAction::PushSeveral => return Err("Choose the branches first.".into()),
        BranchAction::SetUpstream if new_name.is_empty() => {
            git().args(&["branch", "--unset-upstream", "--", name]).output()?;
            return Ok(format!("{name} no longer has an upstream."));
        }
        BranchAction::SetUpstream => {
            git().args(&["branch", &format!("--set-upstream-to={new_name}"), "--", name]).output()?;
            return Ok(format!("{name} now tracks {new_name}."));
        }
        BranchAction::FastForward => {
            let upstream = selected.upstream.as_ref().ok_or("Set an upstream for this branch first.")?;
            let summary = format!("Fast-forwarded {name} to {}.", upstream.name);
            if current == Some(target.as_str()) {
                return following(repository, keys, || git().args(&["merge", "--ff-only", "--", &upstream.reference]).output().map(|_| summary));
            }
            git().args(&["fetch", "--no-write-fetch-head", ".", &format!("{}:{target}", upstream.reference)]).output()?;
            return Ok(summary);
        }
        BranchAction::Push => {
            let tags = if options.push_tags { "--follow-tags" } else { "--no-follow-tags" };
            match (&selected.upstream, push_target) {
                (Some(upstream), Some(PushTarget::Upstream { force_with_lease })) => {
                    let lease = if *force_with_lease { format!("--force-with-lease={}", upstream.destination) } else { "--no-force".into() };
                    git().args(&["push", &lease, tags, "--", &upstream.remote, &format!("{target}:{}", upstream.destination)])
                }
                (None, Some(PushTarget::NewBranch { remote, branch: remote_branch })) => {
                    let checked = git().args(&["check-ref-format", "--branch", remote_branch]).output()?;
                    if String::from_utf8_lossy(&checked).trim_end() != remote_branch {
                        return Err("Enter a literal branch name.".into());
                    }
                    let refspec = format!("{target}:refs/heads/{remote_branch}");
                    git().args(&["push", "--set-upstream", tags, "--", remote, &refspec]).output().map_err(explain_rejected_push)?;
                    return Ok(format!("Pushed {name} to {remote}/{remote_branch} and set it as the upstream."));
                }
                _ => return Err("Choose a remote to push to.".into()),
            }
        }
    };
    let summarize = |output: Vec<u8>| String::from_utf8_lossy(&output).lines().last().unwrap_or("Branch operation complete.").to_owned();
    if !options.switches(action) {
        let result = command.output().map(summarize);
        return if action == BranchAction::Push { result.map_err(explain_rejected_push) } else { result };
    }
    let summary = if action == BranchAction::Switch { format!("Switched to {name}.") } else { format!("Created and switched to {new_name}.") };
    let switch = || following(repository, keys, || command.output().map(|_| summary));
    if options.autostash { with_stash(repository, keys, "repoman: switching branches", switch) } else { switch() }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BranchBatch {
    Delete { names: Vec<String>, on_remote: bool },
    Push { names: Vec<String> },
}

pub struct CleanupCandidate {
    pub name: String,
    pub merged: bool,
    pub upstream_gone: bool,
}

pub fn cleanup_candidates(repository: &Repository, keys: &[PathBuf]) -> Outcome<Vec<CleanupCandidate>> {
    let git = || Client::new(ProviderKind::Git, &repository.root, keys);
    let merged = git().args(&["for-each-ref", "--merged", "HEAD", "--format=%(refname)", "refs/heads"]).output()?;
    let merged = String::from_utf8_lossy(&merged);
    let merged: Vec<&str> = merged.lines().collect();
    let listed = git().args(&["for-each-ref", "--format=%(refname)%09%(HEAD)%09%(worktreepath)%09%(upstream:track,nobracket)", "refs/heads"]).output()?;
    Ok(String::from_utf8_lossy(&listed)
        .lines()
        .filter_map(|line| {
            let [target, head, worktree, track] = line.splitn(4, '\t').collect::<Vec<_>>()[..] else {
                return None;
            };
            (head.trim() != "*" && worktree.is_empty()).then(|| CleanupCandidate {
                name: target.strip_prefix("refs/heads/").unwrap_or(target).to_owned(),
                merged: merged.contains(&target),
                upstream_gone: track == "gone",
            })
        })
        .collect())
}

pub fn apply_batch(repository: &Repository, keys: &[PathBuf], batch: &BranchBatch) -> Outcome<String> {
    let git = || Client::new(ProviderKind::Git, &repository.root, keys);
    let (BranchBatch::Delete { names, .. } | BranchBatch::Push { names }) = batch;
    let listed = git().args(&["for-each-ref", REFERENCE_FORMAT, "refs/heads"]).output()?;
    let listed = String::from_utf8_lossy(&listed);
    let branches: Vec<(Reference, bool)> = listed.lines().filter_map(|line| Some((parse_reference(line)?, line.ends_with("\tgone")))).collect();
    let remotes = git().args(&["remote"]).output()?;
    let remotes = String::from_utf8_lossy(&remotes);
    let default_remote = publish_remote(remotes.lines());
    let mut by_remote: Vec<(String, Vec<String>)> = Vec::new();
    let mut unpublished: Vec<String> = Vec::new();
    for name in names {
        let (branch, upstream_gone) = branches
            .iter()
            .find(|(reference, _)| &reference.name == name)
            .ok_or_else(|| format!("{name} has gone away. Refresh and try again."))?;
        if branch.upstream.is_none() && matches!(batch, BranchBatch::Push { .. }) {
            unpublished.push(format!("{}:{}", branch.target, branch.target));
            continue;
        }
        let Some(upstream) = branch.upstream.clone().filter(|_| !upstream_gone) else {
            continue;
        };
        let refspec = match batch {
            BranchBatch::Delete { .. } => format!(":{}", upstream.destination),
            BranchBatch::Push { .. } => format!("{}:{}", branch.target, upstream.destination),
        };
        match by_remote.iter_mut().find(|(remote, _)| *remote == upstream.remote) {
            Some((_, refspecs)) => refspecs.push(refspec),
            None => by_remote.push((upstream.remote, vec![refspec])),
        }
    }
    let count = names.len();
    let noun = if count == 1 { names[0].clone() } else { format!("{count} branches") };
    match batch {
        BranchBatch::Push { .. } => {
            if by_remote.is_empty() && unpublished.is_empty() {
                return Err("None of the selected branches has an upstream.".into());
            }
            for (remote, refspecs) in &by_remote {
                let refspecs: Vec<&str> = refspecs.iter().map(String::as_str).collect();
                git().args(&["push", "--no-follow-tags", "--", remote]).args(&refspecs).output().map_err(explain_rejected_push)?;
            }
            if !unpublished.is_empty() {
                let remote = default_remote.ok_or("There are several remotes and none is called origin. Push new branches one at a time to choose a remote.")?;
                let refspecs: Vec<&str> = unpublished.iter().map(String::as_str).collect();
                git().args(&["push", "--set-upstream", "--no-follow-tags", "--", remote]).args(&refspecs).output().map_err(explain_rejected_push)?;
            }
            Ok(format!("Pushed {noun}."))
        }
        BranchBatch::Delete { on_remote, .. } => {
            if *on_remote {
                for (remote, refspecs) in &by_remote {
                    let refspecs: Vec<&str> = refspecs.iter().map(String::as_str).collect();
                    git().args(&["push", "--", remote]).args(&refspecs).output()?;
                }
            }
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            git().args(&["branch", "-D", "--"]).args(&names).output()?;
            Ok(if *on_remote && !by_remote.is_empty() { format!("Deleted {noun} here and on the remote.") } else { format!("Deleted {noun}.") })
        }
    }
}

pub fn push_current(repository: &Repository, keys: &[PathBuf], force_with_lease: bool) -> Outcome<String> {
    let git = || Client::new(ProviderKind::Git, &repository.root, keys);
    let read = |arguments: &[&str]| {
        git().args(arguments).output().ok().map(|output| String::from_utf8_lossy(&output).trim().to_owned()).filter(|value| !value.is_empty())
    };
    let branch = read(&["symbolic-ref", "--short", "-q", "HEAD"]).ok_or("Committed on a detached HEAD, so there is no branch to push.")?;
    let lease = if force_with_lease { "--force-with-lease" } else { "--no-force" };
    let configured_remote = read(&["config", "--get", &format!("branch.{branch}.remote")]);
    let configured_merge = read(&["config", "--get", &format!("branch.{branch}.merge")]);
    if let (Some(remote), Some(merge)) = (configured_remote, configured_merge) {
        git().args(&["push", lease, "--no-follow-tags", "--", &remote, &format!("HEAD:{merge}")]).output().map_err(explain_rejected_push)?;
        return Ok(format!("Pushed {branch} to {remote}."));
    }
    let remotes = read(&["remote"]).unwrap_or_default();
    let remote = match publish_remote(remotes.lines()) {
        Some(remote) => remote,
        None if remotes.is_empty() => return Err("There is no remote to push to. Add a remote first.".into()),
        None => return Err(format!("Set an upstream for {branch} so repoman knows which remote to push to.")),
    };
    git().args(&["push", "--set-upstream", lease, "--no-follow-tags", "--", remote, &branch]).output()?;
    Ok(format!("Pushed {branch} to {remote} and set it as the upstream."))
}

pub(super) fn with_stash(
    repository: &Repository,
    keys: &[PathBuf],
    stash_message: &str,
    operation: impl FnOnce() -> Outcome<String>,
) -> Outcome<String> {
    let git = || Client::new(ProviderKind::Git, &repository.root, keys);
    let stash_top = || git().args(&["rev-parse", "-q", "--verify", "refs/stash"]).output().ok();
    let previous_stash = stash_top();
    Client::git_with_pathspec_magic(&repository.root, keys)
        .args(&["stash", "push", "--include-untracked", "-m", stash_message])
        .output()?;
    let stashed = stash_top() != previous_stash;
    let finished = operation();
    if !stashed {
        return finished;
    }
    let reapplied = git().args(&["stash", "pop"]).output();
    match (finished, reapplied) {
        (Ok(summary), Ok(_)) => Ok(summary),
        (Ok(_), Err(_)) => Err("Done, but your local changes conflict with the new checkout. Resolve the conflicts. Your changes are also kept in the stash.".into()),
        (Err(error), Ok(_)) => Err(error),
        (Err(error), Err(_)) => Err(format!("{error} Your local changes are kept in the stash.")),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::vcs::process::run_git;
    use std::path::Path;

    fn local_branch(directory: &Path, name: &str) -> Reference {
        parse_reference(&run_git(directory, &["for-each-ref", REFERENCE_FORMAT, &format!("refs/heads/{name}")])).unwrap()
    }

    #[test]
    fn pushing_a_new_branch_publishes_it_and_sets_the_upstream() {
        assert_eq!(publish_remote(["upstream", "origin"]), Some("origin"));
        assert_eq!(publish_remote(["fork"]), Some("fork"));
        assert_eq!(publish_remote(["fork", "upstream"]), None);
        let root = std::env::current_dir().unwrap().join(".temp").join("publish-branch");
        let _ = std::fs::remove_dir_all(&root);
        let (remote, work) = (root.join("remote.git"), root.join("work"));
        std::fs::create_dir_all(&work).unwrap();
        run_git(&root, &["init", "-q", "--bare", "remote.git"]);
        run_git(&work, &["init", "-q", "-b", "main"]);
        run_git(&work, &["-c", "user.name=Test", "-c", "user.email=test@example.com", "commit", "-q", "--allow-empty", "-m", "First"]);
        run_git(&work, &["remote", "add", "origin", &remote.to_string_lossy()]);
        run_git(&work, &["branch", "feature/one"]);
        run_git(&work, &["branch", "feature/two"]);
        let repository = Repository { root: work.clone(), kind: ProviderKind::Git };
        let branch = local_branch(&work, "feature/one");
        assert!(BranchAction::Push.available(&branch, Some("refs/heads/main")));
        let push = |target: Option<&PushTarget>| apply(&repository, &[], BranchAction::Push, &branch, Some("refs/heads/main"), "", target, BranchOptions::default());
        assert!(push(None).is_err());
        assert!(push(Some(&PushTarget::NewBranch { remote: "origin".into(), branch: "bad..name".into() })).is_err());
        push(Some(&PushTarget::NewBranch { remote: "origin".into(), branch: "renamed/one".into() })).unwrap();
        assert_eq!(run_git(&work, &["rev-parse", "--abbrev-ref", "feature/one@{upstream}"]), "origin/renamed/one");
        apply_batch(&repository, &[], &BranchBatch::Push { names: vec!["feature/two".into(), "feature/one".into()] }).unwrap();
        assert_eq!(run_git(&work, &["rev-parse", "--abbrev-ref", "feature/two@{upstream}"]), "origin/feature/two");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn submodules_follow_the_checked_out_branch_unless_they_hold_other_work() {
        let root = std::env::current_dir().unwrap().join(".temp").join("follow-submodules");
        let _ = std::fs::remove_dir_all(&root);
        let (library, work) = (root.join("library"), root.join("work"));
        let (module, extra) = (work.join("libs/lib"), work.join("extra"));
        let commit = |directory: &Path, message: &str| {
            run_git(directory, &["add", "-A"]);
            run_git(directory, &["-c", "user.name=Test", "-c", "user.email=test@example.com", "commit", "-q", "--allow-empty", "-m", message]);
            run_git(directory, &["rev-parse", "HEAD"])
        };
        let add = |path: &str| run_git(&work, &["-c", "protocol.file.allow=always", "submodule", "add", "-q", "../library", path]);
        for folder in [&library, &work] {
            std::fs::create_dir_all(folder).unwrap();
            run_git(folder, &["init", "-q", "-b", "main"]);
        }
        let [old, new] = ["old", "new"].map(|content| {
            std::fs::write(library.join("version.txt"), content).unwrap();
            commit(&library, content)
        });
        commit(&work, "without submodules");
        run_git(&work, &["branch", "without"]);
        add("libs/lib");
        run_git(&module, &["checkout", "-q", &old]);
        commit(&work, "uses the old library");
        run_git(&work, &["switch", "-q", "-c", "newer"]);
        run_git(&module, &["checkout", "-q", &new]);
        add("extra");
        commit(&work, "uses the new library");
        run_git(&module, &["checkout", "-q", &old]);
        run_git(&work, &["switch", "-q", "main"]);
        std::fs::remove_dir_all(&extra).unwrap();

        let repository = Repository { root: work.clone(), kind: ProviderKind::Git };
        let run = |action: BranchAction, name: &str| {
            let head = run_git(&work, &["symbolic-ref", "HEAD"]);
            apply(&repository, &[], action, &local_branch(&work, name), Some(&head), "", None, BranchOptions::default()).unwrap()
        };
        let switch = |name: &str| run(BranchAction::Switch, name);
        let version = || run_git(&module, &["rev-parse", "HEAD"]);

        let summary = switch("newer");
        assert!(summary.ends_with(" Updated extra, libs/lib."), "{summary}");
        assert_eq!((version(), run_git(&extra, &["rev-parse", "HEAD"])), (new.clone(), new.clone()));
        assert_eq!(run_git(&work, &["status", "--porcelain"]), "");
        assert_eq!(switch("main"), "Switched to main. Updated libs/lib.");
        assert_eq!(version(), old);

        let own = commit(&module, "own work");
        let summary = switch("newer");
        assert!(summary.contains("Didn't update libs/lib, which had changes"), "{summary}");
        assert_eq!(version(), own);

        run_git(&module, &["checkout", "-q", &new]);
        std::fs::write(module.join("version.txt"), "edited").unwrap();
        assert!(switch("main").contains("Didn't update libs/lib"));
        assert_eq!((version(), std::fs::read_to_string(module.join("version.txt")).unwrap()), (new.clone(), "edited".to_owned()));
        run_git(&module, &["checkout", "-q", "--", "version.txt"]);

        switch("without");
        assert!(switch("main").ends_with(" Updated libs/lib."), "a folder left behind catches up");
        assert_eq!(version(), old);
        switch("without");
        let own = commit(&module, "own work on no branch");
        assert!(switch("main").contains("Didn't update libs/lib"));
        assert_eq!(version(), own);

        run_git(&module, &["checkout", "-q", &old]);
        std::fs::remove_dir_all(&extra).unwrap();
        std::fs::remove_dir_all(work.join(".git/modules/extra")).unwrap();
        run_git(&work, &["config", "submodule.extra.url", &root.join("gone").to_string_lossy()]);
        let summary = run(BranchAction::Merge, "newer");
        assert!(summary.contains(" Updated libs/lib. Couldn't update extra. "), "{summary}");
        assert_eq!((version(), run_git(&work, &["log", "-1", "--format=%s"])), (new, "uses the new library".to_owned()));
        assert!(!switch("without").contains("update"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn submodules_follow_a_merge_with_conflicts_but_not_a_stopped_rebase() {
        let root = std::env::current_dir().unwrap().join(".temp").join("follow-conflicts");
        let _ = std::fs::remove_dir_all(&root);
        let (library, work) = (root.join("library"), root.join("work"));
        let module = work.join("lib");
        for folder in [&library, &work] {
            std::fs::create_dir_all(folder).unwrap();
            run_git(folder, &["init", "-q", "-b", "main"]);
            run_git(folder, &["config", "user.name", "Test"]);
            run_git(folder, &["config", "user.email", "test@example.com"]);
        }
        let commit = |directory: &Path, content: &str| {
            std::fs::write(directory.join("file.txt"), content).unwrap();
            run_git(directory, &["add", "-A"]);
            run_git(directory, &["commit", "-q", "-m", content]);
            run_git(directory, &["rev-parse", "HEAD"])
        };
        let [old, new] = ["old", "new"].map(|content| commit(&library, content));
        run_git(&work, &["-c", "protocol.file.allow=always", "submodule", "add", "-q", "../library", "lib"]);
        run_git(&module, &["checkout", "-q", &old]);
        commit(&work, "base");
        run_git(&work, &["switch", "-q", "-c", "topic"]);
        run_git(&module, &["checkout", "-q", &new]);
        commit(&work, "topic");
        run_git(&work, &["switch", "-q", "main"]);
        run_git(&module, &["checkout", "-q", &old]);
        commit(&work, "main");
        run_git(&work, &["remote", "add", "origin", "."]);
        run_git(&work, &["config", "fetch.recurseSubmodules", "false"]);

        let repository = Repository { root: work.clone(), kind: ProviderKind::Git };
        for (rebase, abort, expected) in [(true, "rebase", &old), (false, "merge", &new)] {
            let request = PullRequest { remote: "origin".into(), branch: "origin/topic".into(), rebase, autostash: false };
            let summary = pull(&repository, &[], &request, "refs/heads/main").unwrap();
            assert!(summary.contains("stopped on conflicts") && summary.contains("Updated lib") != rebase, "{summary}");
            assert_eq!(&run_git(&module, &["rev-parse", "HEAD"]), expected);
            run_git(&work, &[abort, "--abort"]);
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn remote_branches_are_split_at_the_longest_remote_name() {
        assert_eq!(split_remote_branch("origin/feature/one", ["origin"].into_iter()), Some(("origin", "feature/one")));
        assert_eq!(split_remote_branch("team/fork/main", ["team", "team/fork"].into_iter()), Some(("team/fork", "main")));
        assert_eq!(split_remote_branch("origin2/main", ["origin"].into_iter()), None);
    }

    #[test]
    fn force_push_and_remote_delete_stop_when_someone_else_pushed() {
        let root = std::env::current_dir().unwrap().join(".temp").join("force-push");
        let _ = std::fs::remove_dir_all(&root);
        let (remote, work, other) = (root.join("remote.git"), root.join("work"), root.join("other"));
        std::fs::create_dir_all(&work).unwrap();
        let commit = |directory: &Path, arguments: &[&str]| {
            run_git(directory, &[&["-c", "user.name=Test", "-c", "user.email=test@example.com", "commit", "-q", "--allow-empty"], arguments].concat())
        };
        let on_remote = |name: &str| run_git(&remote, &["for-each-ref", "--format=%(contents:subject)", &format!("refs/heads/{name}")]);
        run_git(&root, &["init", "-q", "--bare", "-b", "main", "remote.git"]);
        run_git(&work, &["init", "-q", "-b", "main"]);
        commit(&work, &["-m", "First"]);
        commit(&work, &["-m", "Second"]);
        run_git(&work, &["branch", "topic"]);
        run_git(&work, &["remote", "add", "origin", &remote.to_string_lossy()]);
        run_git(&work, &["push", "-q", "-u", "origin", "main", "topic"]);
        run_git(&root, &["clone", "-q", "remote.git", "other"]);
        commit(&work, &["--amend", "-m", "Second, reworded"]);

        let repository = Repository { root: work.clone(), kind: ProviderKind::Git };
        let current = Some("refs/heads/main");
        let push = |branch: &Reference, force_with_lease: bool| {
            apply(&repository, &[], BranchAction::Push, branch, current, "", Some(&PushTarget::Upstream { force_with_lease }), BranchOptions::default())
        };
        let reworded = local_branch(&work, "main");
        assert!(push(&reworded, false).unwrap_err().starts_with("The remote has commits that aren't on this branch."));
        assert_eq!(on_remote("main"), "Second");
        push(&reworded, true).unwrap();
        assert_eq!(on_remote("main"), "Second, reworded");

        commit(&work, &["--amend", "-m", "Third wording"]);
        let outdated = local_branch(&work, "main");
        run_git(&other, &["pull", "-q", "--rebase"]);
        commit(&other, &["-m", "Someone else"]);
        run_git(&other, &["push", "-q", "origin", "main"]);
        assert!(push(&outdated, true).unwrap_err().starts_with("The remote branch changed since your last fetch."));
        run_git(&work, &["fetch", "-q", "origin"]);
        assert!(push(&outdated, true).unwrap_err().contains("other commits now"));
        assert_eq!(on_remote("main"), "Someone else");

        let remote_topic = || parse_reference(&run_git(&work, &["for-each-ref", REFERENCE_FORMAT, "refs/remotes/origin/topic"])).unwrap();
        let delete = || apply(&repository, &[], BranchAction::Delete, &remote_topic(), current, "", None, BranchOptions::default());
        run_git(&other, &["switch", "-q", "topic"]);
        commit(&other, &["-m", "Unseen work"]);
        run_git(&other, &["push", "-q", "origin", "topic"]);
        assert!(delete().unwrap_err().starts_with("The remote branch changed since your last fetch."));
        assert_eq!(on_remote("topic"), "Unseen work");
        run_git(&work, &["fetch", "-q", "origin"]);
        assert_eq!(delete().unwrap(), "Deleted topic on origin.");
        assert_eq!(on_remote("topic"), "");
        assert_eq!(run_git(&work, &["for-each-ref", "refs/remotes/origin/topic"]), "");
        assert!(!run_git(&work, &["for-each-ref", "refs/heads/topic"]).is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }
}

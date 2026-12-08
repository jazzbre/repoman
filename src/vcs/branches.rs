use super::history::Reference;
use super::process::Client;
use super::{Outcome, ProviderKind, Repository};
use std::path::PathBuf;

pub(super) const REFERENCE_FORMAT: &str = "--format=%(refname)%09%(HEAD)%09%(symref)%09%(upstream:short)%09%(upstream:remotename)%09%(upstream:remoteref)";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upstream {
    pub name: String,
    remote: String,
    destination: String,
}

pub(super) fn parse_reference(line: &str) -> Option<Reference> {
    let mut fields = line.split('\t');
    let target = fields.next()?;
    let current = fields.next()?.trim() == "*";
    let symbolic = !fields.next()?.is_empty();
    let upstream = fields.next()?;
    let remote = fields.next()?;
    let destination = fields.next()?;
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
            Self::Switch | Self::Delete => local && !checked_out,
            Self::Track => remote,
            Self::Create => local || remote,
            Self::Merge => (local || remote) && current.is_some() && !checked_out,
            Self::Pull => local && checked_out,
            Self::Push => local && branch.upstream.is_some(),
            Self::Rename => local,
        }
    }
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
}

pub fn apply(
    repository: &Repository,
    keys: &[PathBuf],
    action: BranchAction,
    branch: &Reference,
    expected_current: Option<&str>,
    new_name: &str,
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
        || (action == BranchAction::Push && selected.upstream != branch.upstream)
    {
        return Err("The branch or its upstream has changed. Refresh and try again.".into());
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
    }
    let name = &selected.name;
    let target = &selected.target;
    let mut command = match action {
        BranchAction::Switch => git().args(&["switch", "--no-guess", "--", name]),
        BranchAction::Track => git().args(&["switch", "--track", "-c", new_name, "--", target]),
        BranchAction::Create => git().args(&["branch", "--no-track", "--", new_name, target]),
        BranchAction::Merge => git().args(&["merge", "--no-edit", "--", target]),
        BranchAction::Rename => git().args(&["branch", "-m", "--", name, new_name]),
        BranchAction::Delete => git().args(&["branch", "-d", "--", name]),
        BranchAction::Pull => return Err("Pull through the Pull dialog.".into()),
        BranchAction::Push => {
            let upstream = selected
                .upstream
                .as_ref()
                .ok_or("Set an upstream for this branch first.")?;
            let refspec = format!("{target}:{}", upstream.destination);
            git().args(&["push", "--no-follow-tags", "--", &upstream.remote, &refspec])
        }
    };
    let output = command.output()?;
    let summary = String::from_utf8_lossy(&output);
    Ok(summary
        .lines()
        .last()
        .unwrap_or("Branch operation complete.")
        .into())
}

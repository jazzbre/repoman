use super::process::Client;
use super::{Outcome, ProviderKind, Repository};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Worktree {
    pub path: String,
    pub branch: Option<String>,
    pub current: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WorktreeAction {
    Add,
    Remove,
    Prune,
}

impl WorktreeAction {
    pub fn progress(self) -> &'static str {
        match self {
            Self::Add => "Creating worktree",
            Self::Remove => "Removing worktree",
            Self::Prune => "Pruning worktrees",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorktreeRequest {
    Add { path: String, branch: String, create_branch: bool },
    Remove { path: String, force: bool },
    Prune,
}

fn same_folder(left: &str, right: &Path) -> bool {
    let normalize = |text: &str| text.replace('\\', "/").trim_end_matches('/').to_lowercase();
    normalize(left) == normalize(&right.to_string_lossy())
}

pub fn list(repository: &Repository, keys: &[PathBuf]) -> Outcome<Vec<Worktree>> {
    let output = Client::new(ProviderKind::Git, &repository.root, keys).args(&["worktree", "list", "--porcelain"]).output()?;
    let mut worktrees: Vec<Worktree> = Vec::new();
    for line in String::from_utf8_lossy(&output).lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            worktrees.push(Worktree { path: path.to_owned(), branch: None, current: same_folder(path, &repository.root) });
        }
        else if let (Some(branch), Some(worktree)) = (line.strip_prefix("branch refs/heads/"), worktrees.last_mut()) {
            worktree.branch = Some(branch.to_owned());
        }
    }
    Ok(worktrees)
}

pub fn suggested_folder(branch: &str) -> String {
    let name: String = branch.trim().chars().map(|character| if matches!(character, '/' | '\\' | ':') { '-' } else { character }).collect();
    if name.is_empty() { String::new() } else { format!("../{name}") }
}

pub fn apply(repository: &Repository, keys: &[PathBuf], request: &WorktreeRequest) -> Outcome<String> {
    let git = |arguments: &[&str]| Client::new(ProviderKind::Git, &repository.root, keys).args(arguments).output();
    match request {
        WorktreeRequest::Add { path, branch, create_branch: true } => {
            git(&["worktree", "add", "-b", branch, "--", path])?;
            Ok(format!("Created worktree {path} on the new branch {branch}."))
        }
        WorktreeRequest::Add { path, branch, create_branch: false } => {
            git(&["worktree", "add", "--", path, branch])?;
            Ok(format!("Created worktree {path} on {branch}."))
        }
        WorktreeRequest::Remove { path, force } => {
            let force_flag: &[&str] = if *force { &["--force"] } else { &[] };
            git(&[&["worktree", "remove"], force_flag, &["--", path]].concat())?;
            Ok(format!("Removed worktree {path}."))
        }
        WorktreeRequest::Prune => {
            git(&["worktree", "prune"])?;
            Ok("Pruned stale worktrees.".into())
        }
    }
}

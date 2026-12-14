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
    if !cfg!(windows) {
        return Path::new(left) == right;
    }
    let normalize = |text: &str| text.replace('\\', "/").trim_end_matches('/').to_lowercase();
    normalize(left) == normalize(&right.to_string_lossy())
}

pub fn list(repository: &Repository, keys: &[PathBuf]) -> Outcome<Vec<Worktree>> {
    let output = Client::new(ProviderKind::Git, &repository.root, keys).args(&["worktree", "list", "--porcelain"]).output()?;
    Ok(parse_worktrees(&repository.root, &String::from_utf8_lossy(&output)))
}

fn parse_worktrees(root: &Path, output: &str) -> Vec<Worktree> {
    let mut worktrees: Vec<Worktree> = Vec::new();
    for line in output.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            worktrees.push(Worktree { path: path.to_owned(), branch: None, current: same_folder(path, root) });
        }
        else if let (Some(branch), Some(worktree)) = (line.strip_prefix("branch refs/heads/"), worktrees.last_mut()) {
            worktree.branch = Some(branch.to_owned());
        }
    }
    if worktrees.is_empty() || worktrees.iter().any(|worktree| worktree.current) {
        return worktrees;
    }
    // Git can report the submodule's Git directory instead of its checkout for the first entry.
    let main = &mut worktrees[0];
    if dunce::canonicalize(super::git::git_directory(root)).is_ok_and(|directory| same_folder(&main.path, &directory)) {
        main.current = true;
        main.path = root.to_string_lossy().into_owned();
    }
    worktrees
}

#[test]
fn submodule_metadata_identifies_only_the_main_checkout() {
    let fixture = tempfile::tempdir().unwrap();
    let parent = dunce::canonicalize(fixture.path()).unwrap();
    let root = parent.join("common");
    let metadata = parent.join(".git/modules/common");
    let linked = parent.join("linked");
    std::fs::create_dir(&root).unwrap();
    std::fs::create_dir_all(&metadata).unwrap();
    std::fs::write(root.join(".git"), "gitdir: ../.git/modules/common\n").unwrap();
    let output = format!(
        "worktree {}\nbranch refs/heads/master\n\nworktree {}\nbranch refs/heads/feature\n",
        metadata.display(), linked.display()
    );
    let entries = parse_worktrees(&root, &output);
    assert!(entries[0].current);
    assert_eq!(Path::new(&entries[0].path), root);
    assert!(!entries[1].current);
    let entries = parse_worktrees(&linked, &output);
    assert!(!entries[0].current);
    assert!(entries[1].current);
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

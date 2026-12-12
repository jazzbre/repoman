use super::process::Client;
use super::{Outcome, ProviderKind, Repository};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StashAction {
    Save,
    Apply,
    Pop,
    Drop,
    Rename,
}

impl StashAction {
    pub fn progress(self) -> &'static str {
        match self {
            Self::Save => "Stashing changes",
            Self::Apply => "Applying stash",
            Self::Pop => "Popping stash",
            Self::Drop => "Dropping stash",
            Self::Rename => "Renaming stash",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StashRequest {
    Save { message: String, include_untracked: bool, keep_staged: bool, paths: Vec<String> },
    Apply { hash: String },
    Pop { hash: String },
    Drop { hash: String },
    Rename { hash: String, message: String },
}

pub fn message_of(name: &str) -> &str {
    let title = name.split_once("  ").map_or(name, |(_, title)| title);
    title.split_once(": ").map_or(title, |(_, message)| message)
}

pub fn apply(repository: &Repository, keys: &[PathBuf], request: &StashRequest) -> Outcome<String> {
    let git = || Client::new(ProviderKind::Git, &repository.root, keys);
    match request {
        StashRequest::Save { message, include_untracked, keep_staged, paths } => {
            let mut arguments = vec!["stash", "push"];
            if *include_untracked {
                arguments.push("--include-untracked");
            }
            if *keep_staged {
                arguments.push("--keep-index");
            }
            if !message.is_empty() {
                arguments.extend(["-m", message.as_str()]);
            }
            let literal_paths: Vec<String> = paths.iter().map(|path| format!(":(literal){path}")).collect();
            if !literal_paths.is_empty() {
                arguments.push("--");
                arguments.extend(literal_paths.iter().map(String::as_str));
            }
            let output = Client::git_with_pathspec_magic(&repository.root, keys).args(&arguments).output()?;
            if String::from_utf8_lossy(&output).contains("No local changes to save") {
                return Err("There are no local changes to stash.".into());
            }
            Ok("Stashed the changes.".into())
        }
        StashRequest::Apply { hash } | StashRequest::Pop { hash } => {
            let label = label_of(repository, keys, hash)?;
            let popping = matches!(request, StashRequest::Pop { .. });
            let verb = if popping { "pop" } else { "apply" };
            let with_index = git().args(&["stash", verb, "--index", &label]).output();
            let result = match with_index {
                Err(_) if !has_conflicts(repository, keys) => git().args(&["stash", verb, &label]).output(),
                other => other,
            };
            match result {
                Ok(_) if popping => Ok(format!("Popped {label}.")),
                Ok(_) => Ok(format!("Applied {label}.")),
                Err(_) if has_conflicts(repository, keys) => {
                    let kept = if popping { " The stash was kept." } else { "" };
                    Ok(format!("Applied {label} with conflicts. Resolve them in the file list.{kept}"))
                }
                Err(error) => Err(error),
            }
        }
        StashRequest::Drop { hash } => {
            let label = label_of(repository, keys, hash)?;
            git().args(&["stash", "drop", "-q", &label]).output()?;
            Ok(format!("Dropped {label}."))
        }
        StashRequest::Rename { hash, message } => {
            let label = label_of(repository, keys, hash)?;
            git().args(&["stash", "drop", "-q", &label]).output()?;
            git().args(&["stash", "store", "-m", message, hash]).output()?;
            Ok(format!("Renamed the stash to {message}."))
        }
    }
}

pub fn patch(repository: &Repository, keys: &[PathBuf], hash: &str) -> Outcome<Vec<u8>> {
    let patch = Client::new(ProviderKind::Git, &repository.root, keys)
        .args(&["stash", "show", "-p", "--binary", "--no-color", "--include-untracked", hash])
        .output()?;
    if patch.is_empty() {
        return Err("The stash has no changes to put in a patch.".into());
    }
    Ok(patch)
}

fn label_of(repository: &Repository, keys: &[PathBuf], hash: &str) -> Outcome<String> {
    let list = Client::new(ProviderKind::Git, &repository.root, keys).args(&["stash", "list", "--format=%H%x09%gd"]).output()?;
    String::from_utf8_lossy(&list)
        .lines()
        .find_map(|line| line.split_once('\t').filter(|(candidate, _)| *candidate == hash).map(|(_, label)| label.to_owned()))
        .ok_or_else(|| "The stash no longer exists. Refresh and try again.".into())
}

fn has_conflicts(repository: &Repository, keys: &[PathBuf]) -> bool {
    Client::new(ProviderKind::Git, &repository.root, keys)
        .args(&["diff", "--name-only", "--diff-filter=U"])
        .output()
        .is_ok_and(|output| !output.is_empty())
}

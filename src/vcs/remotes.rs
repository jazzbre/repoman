use super::process::Client;
use super::{Outcome, ProviderKind, Repository};
use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Remote {
    pub name: String,
    pub url: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RemoteAction {
    Add,
    EditUrl,
    Rename,
    Remove,
    Fetch,
    Prune,
}

impl RemoteAction {
    pub fn progress(self) -> &'static str {
        match self {
            Self::Add => "Adding remote",
            Self::EditUrl => "Changing remote URL",
            Self::Rename => "Renaming remote",
            Self::Remove => "Removing remote",
            Self::Fetch => "Fetching remote",
            Self::Prune => "Pruning remote",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteRequest {
    Add { name: String, url: String, fetch: bool, push_current: bool },
    EditUrl { name: String, url: String },
    Rename { name: String, new_name: String },
    Remove { name: String },
    Fetch { name: String },
    Prune { name: String },
}

pub fn list(repository: &Repository, keys: &[PathBuf]) -> Outcome<Vec<Remote>> {
    let output = Client::new(ProviderKind::Git, &repository.root, keys).args(&["remote", "-v"]).output()?;
    let mut remotes: Vec<Remote> = Vec::new();
    for line in String::from_utf8_lossy(&output).lines() {
        let Some((name, rest)) = line.split_once('\t') else {
            continue;
        };
        let Some(url) = rest.strip_suffix(" (fetch)") else {
            continue;
        };
        if !remotes.iter().any(|remote| remote.name == name) {
            remotes.push(Remote { name: name.to_owned(), url: url.to_owned() });
        }
    }
    Ok(remotes)
}

pub fn apply(repository: &Repository, keys: &[PathBuf], request: &RemoteRequest) -> Outcome<String> {
    let git = |arguments: &[&str]| Client::new(ProviderKind::Git, &repository.root, keys).args(arguments).output();
    match request {
        RemoteRequest::Add { name, url, fetch, push_current } => {
            git(&["remote", "add", "--", name, url])?;
            if *fetch {
                git(&["fetch", "--prune", "--", name])?;
            }
            if *push_current {
                super::branches::push_current(repository, keys, false)?;
                return Ok(format!("Added remote {name} and pushed the current branch to it."));
            }
            Ok(if *fetch { format!("Added remote {name} and fetched it.") } else { format!("Added remote {name}.") })
        }
        RemoteRequest::EditUrl { name, url } => {
            git(&["remote", "set-url", "--", name, url])?;
            Ok(format!("Changed the URL of {name} to {url}."))
        }
        RemoteRequest::Rename { name, new_name } => {
            git(&["remote", "rename", "--", name, new_name])?;
            Ok(format!("Renamed remote {name} to {new_name}."))
        }
        RemoteRequest::Remove { name } => {
            git(&["remote", "remove", "--", name])?;
            Ok(format!("Removed remote {name}."))
        }
        RemoteRequest::Fetch { name } => {
            git(&["fetch", "--", name])?;
            Ok(format!("Fetched {name}."))
        }
        RemoteRequest::Prune { name } => {
            git(&["remote", "prune", "--", name])?;
            Ok(format!("Pruned stale branches of {name}."))
        }
    }
}

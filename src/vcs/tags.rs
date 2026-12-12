use super::process::Client;
use super::{Outcome, ProviderKind, Repository};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TagAction {
    Create,
    Push,
    Delete,
    Checkout,
}

impl TagAction {
    pub fn progress(self) -> &'static str {
        match self {
            Self::Create => "Creating tag",
            Self::Push => "Pushing tag",
            Self::Delete => "Deleting tag",
            Self::Checkout => "Checking out tag",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TagRequest {
    Create { name: String, target: String, message: String, push_to: Option<String> },
    Push { name: String, remote: String },
    Delete { name: String, remote: Option<String> },
    Checkout { name: String },
}

pub fn remote_names(remote_branches: impl Iterator<Item = impl AsRef<str>>) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for branch in remote_branches {
        if let Some((remote, _)) = branch.as_ref().split_once('/') {
            if !names.iter().any(|name| name == remote) {
                names.push(remote.to_owned());
            }
        }
    }
    names
}

pub fn apply(repository: &Repository, keys: &[PathBuf], request: &TagRequest) -> Outcome<String> {
    let git = || Client::new(ProviderKind::Git, &repository.root, keys);
    let push = |remote: &str, refspec: &str| git().args(&["push", "--", remote, refspec]).output();
    match request {
        TagRequest::Create { name, target, message, push_to } => {
            if message.is_empty() {
                git().args(&["tag", "--", name, target]).output()?;
            }
            else {
                git().args(&["tag", "-a", "-m", message, "--", name, target]).output()?;
            }
            match push_to {
                Some(remote) => {
                    push(remote, &format!("refs/tags/{name}"))?;
                    Ok(format!("Created tag {name} and pushed it to {remote}."))
                }
                None => Ok(format!("Created tag {name}.")),
            }
        }
        TagRequest::Push { name, remote } => {
            push(remote, &format!("refs/tags/{name}"))?;
            Ok(format!("Pushed tag {name} to {remote}."))
        }
        TagRequest::Delete { name, remote } => {
            git().args(&["tag", "-d", "--", name]).output()?;
            match remote {
                Some(remote) => {
                    push(remote, &format!(":refs/tags/{name}"))?;
                    Ok(format!("Deleted tag {name} here and on {remote}."))
                }
                None => Ok(format!("Deleted tag {name}.")),
            }
        }
        TagRequest::Checkout { name } => {
            git().args(&["switch", "--detach", &format!("refs/tags/{name}")]).output()?;
            Ok(format!("Checked out tag {name} on a detached HEAD."))
        }
    }
}

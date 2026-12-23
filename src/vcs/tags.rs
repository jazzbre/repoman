use super::process::Client;
use super::{Outcome, ProviderKind, Repository};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TagAction {
    Create,
    Push,
    Delete,
    Checkout,
    PushSeveral,
}

impl TagAction {
    pub fn progress(self) -> &'static str {
        match self {
            Self::Create => "Creating tag",
            Self::Push => "Pushing tag",
            Self::Delete => "Deleting tag",
            Self::Checkout => "Checking out tag",
            Self::PushSeveral => "Pushing tags",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TagRequest {
    Create { name: String, target: String, message: String, push_to: Option<String> },
    Push { name: String, remote: String },
    Delete { name: String, remote: Option<String> },
    Checkout { name: String },
    PushSeveral { names: Vec<String>, remote: String },
}

pub fn missing_on_remote(repository: &Repository, keys: &[PathBuf], remote: &str) -> Outcome<(Vec<String>, Vec<String>)> {
    let git = || Client::new(ProviderKind::Git, &repository.root, keys);
    let local = git().args(&["for-each-ref", "--format=%(refname:strip=2)", "refs/tags"]).output()?;
    let remote_tags = git().args(&["ls-remote", "--tags", "--refs", "--", remote]).output()?;
    let remote_tags = String::from_utf8_lossy(&remote_tags);
    let on_remote: Vec<&str> = remote_tags.lines().filter_map(|line| line.split_once("refs/tags/").map(|(_, name)| name)).collect();
    let local: Vec<String> = String::from_utf8_lossy(&local).lines().map(str::to_owned).collect();
    let missing = local.iter().filter(|name| !on_remote.contains(&name.as_str())).cloned().collect();
    Ok((local, missing))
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
        TagRequest::PushSeveral { names, remote } => {
            let refspecs: Vec<String> = names.iter().map(|name| format!("refs/tags/{name}")).collect();
            let refspecs: Vec<&str> = refspecs.iter().map(String::as_str).collect();
            git().args(&["push", "--", remote]).args(&refspecs).output()?;
            Ok(if names.len() == 1 { format!("Pushed tag {} to {remote}.", names[0]) } else { format!("Pushed {} tags to {remote}.", names.len()) })
        }
        TagRequest::Checkout { name } => super::submodules::following(repository, keys, || {
            git().args(&["switch", "--detach", &format!("refs/tags/{name}")]).output()?;
            Ok(format!("Checked out tag {name} on a detached HEAD."))
        }),
    }
}

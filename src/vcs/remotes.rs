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
    Relocate,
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
            Self::Relocate => "Changing repository URL",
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
    EditUrl { name: String, url: String, push_url: Option<String> },
    Relocate { url: String },
    Rename { name: String, new_name: String },
    Remove { name: String },
    Fetch { name: String },
    Prune { name: String },
}

pub struct RemoteUrls {
    pub name: String,
    pub url: String,
    pub push_urls: Vec<String>,
}

pub fn urls(repository: &Repository, keys: &[PathBuf], name: Option<String>) -> Outcome<RemoteUrls> {
    let lines = |arguments: &[&str]| -> Vec<String> {
        let output = Client::new(ProviderKind::Git, &repository.root, keys).args(arguments).output().unwrap_or_default();
        String::from_utf8_lossy(&output).lines().map(str::to_owned).collect()
    };
    let name = name
        .or_else(|| {
            let remotes = lines(&["remote"]);
            let tracked = lines(&["for-each-ref", "--format=%(HEAD)%(upstream:remotename)", "refs/heads"]);
            let tracked = tracked.iter().find_map(|line| line.strip_prefix('*')).filter(|name| remotes.iter().any(|remote| remote == name));
            let fallback = super::branches::publish_remote(remotes.iter().map(String::as_str)).or(remotes.first().map(String::as_str));
            tracked.or(fallback).map(str::to_owned)
        })
        .ok_or_else(|| format!("{} has no remote. Add one first.", repository.name()))?;
    let configured = |setting: &str| lines(&["config", "--get-all", &format!("remote.{name}.{setting}")]);
    let (url, push_urls) = (configured("url").into_iter().next().unwrap_or_default(), configured("pushurl"));
    Ok(RemoteUrls { name, url, push_urls })
}

pub fn working_copy_url(repository: &Repository, keys: &[PathBuf]) -> Outcome<String> {
    let url = Client::new(ProviderKind::Svn, &repository.root, keys).args(&["info", "--show-item", "url", "."]).output()?;
    Ok(String::from_utf8_lossy(&url).trim().to_owned())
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
        RemoteRequest::EditUrl { name, url, push_url } => {
            git(&["remote", "set-url", "--", name, url])?;
            match push_url.as_deref() {
                None => return Ok(format!("Changed the URL of {name} to {url}.")),
                Some("") => git(&["config", "--unset-all", &format!("remote.{name}.pushurl")])?,
                Some(push_url) => git(&["remote", "set-url", "--push", "--", name, push_url])?,
            };
            Ok(format!("Changed the URLs of {name}."))
        }
        RemoteRequest::Relocate { url } => {
            Client::new(ProviderKind::Svn, &repository.root, keys).args(&["relocate", "--", url, "."]).output()?;
            Ok(format!("Changed the URL of {} to {url}.", repository.name()))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vcs::process::run_git;

    #[test]
    fn editing_urls_picks_the_tracked_remote_and_shows_what_is_configured() {
        let root = std::env::current_dir().unwrap().join(".temp").join("remote-urls");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        run_git(&root, &["init", "-q", "-b", "main"]);
        let repository = Repository { root: root.clone(), kind: ProviderKind::Git };
        let chosen = || urls(&repository, &[], None).map(|remote| remote.name);
        assert!(chosen().is_err());
        run_git(&root, &["remote", "add", "backup", "short:project"]);
        run_git(&root, &["remote", "add", "team/fork", "https://example.com/fork.git"]);
        run_git(&root, &["config", "url.https://example.com/.insteadOf", "short:"]);
        assert_eq!(chosen().unwrap(), "backup");
        assert_eq!(urls(&repository, &[], None).unwrap().url, "short:project");
        run_git(&root, &["-c", "user.name=Test", "-c", "user.email=test@example.com", "commit", "-q", "--allow-empty", "-m", "First"]);
        run_git(&root, &["config", "branch.main.remote", "team/fork"]);
        run_git(&root, &["config", "branch.main.merge", "refs/heads/main"]);
        assert_eq!(chosen().unwrap(), "team/fork");

        let edit = |url: &str, push_url: Option<&str>| {
            apply(&repository, &[], &RemoteRequest::EditUrl { name: "team/fork".into(), url: url.into(), push_url: push_url.map(str::to_owned) }).unwrap();
            let remote = urls(&repository, &[], Some("team/fork".into())).unwrap();
            (remote.url, remote.push_urls)
        };
        assert_eq!(edit("https://example.com/moved.git", None), ("https://example.com/moved.git".to_owned(), Vec::new()));
        assert_eq!(edit("https://example.com/a.git", Some("https://example.com/b.git")).1, ["https://example.com/b.git"]);
        assert_eq!(edit("https://example.com/c.git", Some("")), ("https://example.com/c.git".to_owned(), Vec::new()));
        std::fs::remove_dir_all(&root).unwrap();
    }
}

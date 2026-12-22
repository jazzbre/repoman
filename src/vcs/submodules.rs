use super::process::Client;
use super::{Outcome, ProviderKind, Repository};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubmoduleState {
    Ready,
    NotInitialized,
    DifferentCommit,
    Conflict,
    LocalChanges,
}

impl SubmoduleState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ready => "",
            Self::NotInitialized => "not initialized",
            Self::DifferentCommit => "different commit",
            Self::Conflict => "conflict",
            Self::LocalChanges => "local changes",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Submodule {
    pub path: String,
    pub url: String,
    pub recorded: String,
    pub checked_out: String,
    pub state: SubmoduleState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SubmoduleAction {
    Update,
    Sync,
    Add,
    Remove,
}

impl SubmoduleAction {
    pub fn progress(self) -> &'static str {
        match self {
            Self::Update => "Updating submodules",
            Self::Sync => "Syncing submodule URLs",
            Self::Add => "Adding submodule",
            Self::Remove => "Removing submodule",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Addition {
    pub url: String,
    pub path: String,
    pub branch: String,
    pub update: bool,
}

pub fn suggested_path(url: &str) -> String {
    let trimmed = url.trim().trim_end_matches(['/', '\\']);
    let name = trimmed.rsplit(['/', '\\', ':']).next().unwrap_or("");
    name.strip_suffix(".git").unwrap_or(name).to_owned()
}

pub fn working_directory(repository: &Repository, path: &str) -> PathBuf {
    let mut directory = repository.root.clone();
    directory.extend(path.split('/'));
    directory
}

pub fn list(repository: &Repository, keys: &[PathBuf]) -> Outcome<Vec<Submodule>> {
    if !repository.root.join(".gitmodules").is_file() {
        return Ok(Vec::new());
    }
    let git = || Client::new(ProviderKind::Git, &repository.root, keys);
    let configured = git()
        .args(&["config", "--file", ".gitmodules", "--get-regexp", r"^submodule\..*\.(path|url)$"])
        .output()
        .unwrap_or_default();
    let mut paths_by_name: Vec<(String, String)> = Vec::new();
    let mut urls_by_name: Vec<(String, String)> = Vec::new();
    for line in String::from_utf8_lossy(&configured).lines() {
        let Some((key, value)) = line.split_once(' ') else {
            continue;
        };
        let Some(name) = key.strip_prefix("submodule.") else {
            continue;
        };
        if let Some(name) = name.strip_suffix(".path") {
            paths_by_name.push((name.to_owned(), value.to_owned()));
        }
        else if let Some(name) = name.strip_suffix(".url") {
            urls_by_name.push((name.to_owned(), value.to_owned()));
        }
    }
    if paths_by_name.is_empty() {
        return Ok(Vec::new());
    }
    let paths: Vec<&str> = paths_by_name.iter().map(|(_, path)| path.as_str()).collect();
    let staged = git().args(&["ls-files", "--stage", "--"]).args(&paths).output()?;
    let mut submodules: Vec<Submodule> = Vec::new();
    for line in String::from_utf8_lossy(&staged).lines() {
        let Some((entry, path)) = line.split_once('\t') else {
            continue;
        };
        let mut fields = entry.split_whitespace();
        let (Some("160000"), Some(object), Some(stage)) = (fields.next(), fields.next(), fields.next()) else {
            continue;
        };
        if let Some(existing) = submodules.iter_mut().find(|submodule| submodule.path == path) {
            existing.state = SubmoduleState::Conflict;
            continue;
        }
        let url = paths_by_name
            .iter()
            .find(|(_, configured_path)| configured_path == path)
            .and_then(|(name, _)| urls_by_name.iter().find(|(url_name, _)| url_name == name))
            .map_or(String::new(), |(_, url)| url.clone());
        let directory = working_directory(repository, path);
        let checked_out = if directory.join(".git").exists() {
            Client::new(ProviderKind::Git, &directory, keys)
                .args(&["rev-parse", "HEAD"])
                .output()
                .map(|output| String::from_utf8_lossy(&output).trim().to_owned())
                .unwrap_or_default()
        }
        else {
            String::new()
        };
        let state = if stage != "0" {
            SubmoduleState::Conflict
        }
        else if checked_out.is_empty() {
            SubmoduleState::NotInitialized
        }
        else if checked_out != object {
            SubmoduleState::DifferentCommit
        }
        else {
            SubmoduleState::Ready
        };
        submodules.push(Submodule { path: path.to_owned(), url, recorded: object.to_owned(), checked_out, state });
    }
    let changed = git()
        .args(&["--no-optional-locks", "status", "--porcelain=v2", "--untracked-files=no", "--ignore-submodules=none", "--"])
        .args(&paths)
        .output()
        .unwrap_or_default();
    for line in String::from_utf8_lossy(&changed).lines() {
        let fields: Vec<&str> = line.splitn(9, ' ').collect();
        let (Some(&"1"), Some(flags), Some(path)) = (fields.first(), fields.get(2), fields.get(8)) else {
            continue;
        };
        if flags.as_bytes().get(2) != Some(&b'M') {
            continue;
        }
        if let Some(submodule) = submodules
            .iter_mut()
            .find(|submodule| submodule.path == *path && submodule.state == SubmoduleState::Ready)
        {
            submodule.state = SubmoduleState::LocalChanges;
        }
    }
    submodules.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(submodules)
}

pub fn apply(
    repository: &Repository,
    keys: &[PathBuf],
    action: SubmoduleAction,
    paths: &[String],
    addition: Option<&Addition>,
) -> Outcome<String> {
    let git = || Client::new(ProviderKind::Git, &repository.root, keys);
    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
    let described = match paths.as_slice() {
        [] => "all submodules".to_owned(),
        [path] => (*path).to_owned(),
        many => format!("{} submodules", many.len()),
    };
    match action {
        SubmoduleAction::Update => {
            git().args(&["submodule", "update", "--init", "--recursive", "--"]).args(&paths).output()?;
            Ok(format!("Updated {described}."))
        }
        SubmoduleAction::Sync => {
            git().args(&["submodule", "sync", "--recursive", "--"]).args(&paths).output()?;
            Ok(format!("Synced the URL of {described}."))
        }
        SubmoduleAction::Add => {
            let addition = addition.ok_or("Enter the submodule URL.")?;
            let mut command = git().args(&["submodule", "add"]);
            if !addition.branch.trim().is_empty() {
                command = command.args(&["-b", addition.branch.trim()]);
            }
            command.args(&["--", addition.url.trim(), addition.path.trim()]).output()?;
            if addition.update {
                git().args(&["submodule", "update", "--init", "--recursive", "--", addition.path.trim()]).output()?;
            }
            Ok(format!("Added submodule {}. Commit .gitmodules and the new path to record it.", addition.path.trim()))
        }
        SubmoduleAction::Remove => {
            let status = git()
                .args(&["status", "--porcelain=v1", "--untracked-files=normal", "--ignore-submodules=none", "--"])
                .args(&paths)
                .output()?;
            if status.get(1).is_some_and(|state| !matches!(state, b' ' | b'D')) {
                return Err(format!("{described} has changes or commits that this repository hasn't recorded. Commit or discard them first."));
            }
            git().args(&["rm", "-q", "-f", "--"]).args(&paths).output()?;
            Ok(format!("Removed submodule {described}. Commit the removal to record it."))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InsideChanges {
    pub path: String,
    pub modified: usize,
    pub untracked: usize,
}

pub fn among(repository: &Repository, keys: &[PathBuf], paths: &[&str]) -> Outcome<Vec<String>> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let staged = Client::new(ProviderKind::Git, &repository.root, keys)
        .args(&["ls-files", "--stage", "-z", "--"])
        .args(paths)
        .output()?;
    Ok(String::from_utf8_lossy(&staged)
        .split('\0')
        .filter_map(|entry| entry.strip_prefix("160000 ")?.split_once('\t').map(|(_, path)| path.to_owned()))
        .collect())
}

pub fn changes_inside(repository: &Repository, keys: &[PathBuf], submodule_paths: &[String]) -> Outcome<Vec<InsideChanges>> {
    let mut changed = Vec::new();
    for path in submodule_paths {
        let directory = working_directory(repository, path);
        if !directory.join(".git").exists() {
            continue;
        }
        let status = Client::new(ProviderKind::Git, &directory, keys)
            .args(&["--no-optional-locks", "status", "--porcelain=v1", "-z", "--untracked-files=normal", "--ignore-submodules=none"])
            .output()?;
        let status = String::from_utf8_lossy(&status);
        let entries: Vec<&str> = status.split('\0').filter(|entry| entry.len() > 3).collect();
        let untracked = entries.iter().filter(|entry| entry.starts_with("??")).count();
        let modified = entries.len() - untracked;
        if modified + untracked > 0 {
            changed.push(InsideChanges { path: path.clone(), modified, untracked });
        }
    }
    Ok(changed)
}

pub fn reset_to_recorded(repository: &Repository, keys: &[PathBuf], submodule_paths: &[String], wipe_inside: bool) -> Outcome<()> {
    if wipe_inside {
        for path in submodule_paths {
            let directory = working_directory(repository, path);
            if !directory.join(".git").exists() {
                continue;
            }
            let inside = || Client::new(ProviderKind::Git, &directory, keys);
            inside().args(&["reset", "-q", "--hard"]).output()?;
            inside().args(&["clean", "-q", "-fd"]).output()?;
        }
    }
    let paths: Vec<&str> = submodule_paths.iter().map(String::as_str).collect();
    Client::new(ProviderKind::Git, &repository.root, keys)
        .args(&["submodule", "update", "--init", "--checkout", "--recursive", "--"])
        .args(&paths)
        .output()?;
    Ok(())
}

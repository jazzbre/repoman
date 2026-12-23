use super::git::sequence_in_progress;
use super::process::Client;
use super::{Outcome, ProviderKind, Repository, SequenceKind};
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
    pub name: String,
    pub path: String,
    pub url: String,
    pub branch: String,
    pub recorded: String,
    pub checked_out: String,
    pub state: SubmoduleState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SubmoduleAction {
    Update,
    UpdateToLatest,
    Sync,
    Add,
    Edit,
    Remove,
}

impl SubmoduleAction {
    pub fn progress(self) -> &'static str {
        match self {
            Self::Update => "Updating submodules",
            Self::UpdateToLatest => "Updating submodule to the latest commit",
            Self::Sync => "Syncing submodule URLs",
            Self::Add => "Adding submodule",
            Self::Edit => "Changing submodule",
            Self::Remove => "Removing submodule",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubmoduleRequest {
    Update { path: Option<String> },
    UpdateToLatest(Submodule),
    Sync { path: Option<String> },
    Add { url: String, path: String, branch: String, update_nested: bool },
    Edit { submodule: Submodule, url: String, branch: String },
    Remove { path: String },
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

pub fn superproject(repository: &Repository, keys: &[PathBuf]) -> Option<String> {
    let output = Client::new(ProviderKind::Git, &repository.root, keys).args(&["rev-parse", "--show-superproject-working-tree"]).output().ok()?;
    let path = String::from_utf8_lossy(&output).trim().to_owned();
    (!path.is_empty()).then_some(path)
}

pub fn list(repository: &Repository, keys: &[PathBuf]) -> Outcome<Vec<Submodule>> {
    if !repository.root.join(".gitmodules").is_file() {
        return Ok(Vec::new());
    }
    let git = || Client::new(ProviderKind::Git, &repository.root, keys);
    let configured = git()
        .args(&["config", "-z", "--file", ".gitmodules", "--get-regexp", r"^submodule\..*\.(path|url|branch)$"])
        .output()
        .unwrap_or_default();
    let configured = String::from_utf8_lossy(&configured);
    let settings: Vec<(&str, &str, &str)> = configured
        .split('\0')
        .filter_map(|entry| {
            let (key, value) = entry.split_once('\n')?;
            let (name, setting) = key.strip_prefix("submodule.")?.rsplit_once('.')?;
            Some((name, setting, value))
        })
        .collect();
    let paths: Vec<&str> = settings.iter().filter(|(_, setting, _)| *setting == "path").map(|(_, _, path)| *path).collect();
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let staged = git().args(&["ls-files", "--stage", "-z", "--"]).args(&paths).output()?;
    let mut submodules: Vec<Submodule> = Vec::new();
    for entry in String::from_utf8_lossy(&staged).split('\0') {
        let Some((entry, path)) = entry.split_once('\t') else {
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
        let name = settings.iter().find(|(_, setting, value)| (*setting, *value) == ("path", path)).map_or("", |(name, ..)| *name);
        let configured = |wanted: &str| {
            settings.iter().find(|(owner, setting, _)| (*owner, *setting) == (name, wanted)).map_or(String::new(), |(_, _, value)| (*value).to_owned())
        };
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
        submodules.push(Submodule {
            name: name.to_owned(),
            path: path.to_owned(),
            url: configured("url"),
            branch: configured("branch"),
            recorded: object.to_owned(),
            checked_out,
            state,
        });
    }
    let changed = git()
        .args(&["--no-optional-locks", "status", "--porcelain=v2", "-z", "--untracked-files=no", "--ignore-submodules=none", "--"])
        .args(&paths)
        .output()
        .unwrap_or_default();
    for entry in String::from_utf8_lossy(&changed).split('\0') {
        let fields: Vec<&str> = entry.splitn(9, ' ').collect();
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

pub fn apply(repository: &Repository, keys: &[PathBuf], request: &SubmoduleRequest) -> Outcome<String> {
    let git = || Client::new(ProviderKind::Git, &repository.root, keys);
    match request {
        SubmoduleRequest::Update { path } => {
            git().args(&["submodule", "update", "--init", "--recursive", "--"]).args(path.as_deref().as_slice()).output()?;
            Ok(format!("Updated {}.", path.as_deref().unwrap_or("all submodules")))
        }
        SubmoduleRequest::UpdateToLatest(submodule) => update_to_latest(repository, keys, submodule),
        SubmoduleRequest::Sync { path } => {
            git().args(&["submodule", "sync", "--recursive", "--"]).args(path.as_deref().as_slice()).output()?;
            Ok(format!("Synced the URL of {}.", path.as_deref().unwrap_or("all submodules")))
        }
        SubmoduleRequest::Add { url, path, branch, update_nested } => {
            let mut command = git().args(&["submodule", "add"]);
            if !branch.is_empty() {
                command = command.args(&["-b", branch]);
            }
            command.args(&["--", url, path]).output()?;
            if *update_nested {
                git().args(&["submodule", "update", "--init", "--recursive", "--", path]).output()?;
            }
            Ok(format!("Added submodule {path}. Commit .gitmodules and the new path to record it."))
        }
        SubmoduleRequest::Edit { submodule, url, branch } => {
            let path = &submodule.path;
            let (url_changed, branch_changed) = (*url != submodule.url, *branch != submodule.branch);
            if !url_changed && !branch_changed {
                return Ok(format!("The URL and branch of {path} haven't changed."));
            }
            // "git submodule set-url" and "set-branch" add a second section in some Git versions when the name differs from the path.
            let set = |setting: &str, value: &str| {
                let key = format!("submodule.{}.{setting}", submodule.name);
                let change = if value.is_empty() { ["--unset-all", key.as_str()] } else { [key.as_str(), value] };
                git().args(&["config", "--file", ".gitmodules"]).args(&change).output()
            };
            if branch_changed {
                set("branch", branch)?;
            }
            if url_changed {
                set("url", url)?;
                git().args(&["submodule", "sync", "--", path]).output()?;
            }
            Ok(format!("Changed {path}. Commit .gitmodules to record it."))
        }
        SubmoduleRequest::Remove { path } => {
            let status = git()
                .args(&["status", "--porcelain=v1", "--untracked-files=normal", "--ignore-submodules=none", "--", path])
                .output()?;
            if status.get(1).is_some_and(|state| !matches!(state, b' ' | b'D')) {
                return Err(format!("{path} has changes or commits that this repository hasn't recorded. Commit or discard them first."));
            }
            git().args(&["rm", "-q", "-f", "--", path]).output()?;
            Ok(format!("Removed submodule {path}. Commit the removal to record it."))
        }
    }
}

fn named(paths: &[String]) -> String {
    if paths.len() > 3 { format!("{} submodules", paths.len()) } else { paths.join(", ") }
}

pub(super) fn following(repository: &Repository, keys: &[PathBuf], operation: impl FnOnce() -> Outcome<String>) -> Outcome<String> {
    let before = list(repository, keys);
    let summary = operation()?;
    // A stopped rebase sits on a commit in the middle, and its next steps wouldn't move the submodules again.
    let rebasing = sequence_in_progress(&repository.root).is_some_and(|sequence| sequence.kind == SequenceKind::Rebase);
    let (Ok(before), Ok(after), false) = (before, list(repository, keys), rebasing) else {
        return Ok(summary);
    };
    let (mut updated, mut kept, mut failed) = (Vec::new(), Vec::new(), Vec::new());
    for submodule in after {
        let previous = before.iter().find(|previous| previous.path == submodule.path);
        let outdated = matches!(submodule.state, SubmoduleState::DifferentCommit | SubmoduleState::NotInitialized);
        if !outdated || previous.is_some_and(|previous| previous.recorded == submodule.recorded || previous.state == SubmoduleState::NotInitialized) {
            continue;
        }
        let safe_to_move = match previous {
            Some(previous) => previous.state == SubmoduleState::Ready,
            None => submodule.checked_out.is_empty() || checked_out_commit_is_on_a_branch(repository, keys, &submodule.path),
        };
        let path = submodule.path;
        if !safe_to_move {
            kept.push(path);
            continue;
        }
        match apply(repository, keys, &SubmoduleRequest::Update { path: Some(path.clone()) }) {
            Ok(_) => updated.push(path),
            Err(error) => failed.push(format!("Couldn't update {path}. {error}")),
        }
    }
    let mut notes = Vec::new();
    if !updated.is_empty() {
        notes.push(format!("Updated {}", named(&updated)));
    }
    if !kept.is_empty() {
        notes.push(format!("Didn't update {}, which had changes or wasn't on the recorded commit", named(&kept)));
    }
    notes.extend(failed);
    if notes.is_empty() {
        return Ok(summary);
    }
    notes.insert(0, summary);
    Ok(notes.iter().map(|note| format!("{}.", note.trim_end().trim_end_matches('.'))).collect::<Vec<_>>().join(" "))
}

fn checked_out_commit_is_on_a_branch(repository: &Repository, keys: &[PathBuf], path: &str) -> bool {
    Client::new(ProviderKind::Git, &working_directory(repository, path), keys)
        .args(&["for-each-ref", "--contains", "HEAD", "--count=1"])
        .output()
        .is_ok_and(|references| !references.is_empty())
}

fn update_to_latest(repository: &Repository, keys: &[PathBuf], submodule: &Submodule) -> Outcome<String> {
    let path = &submodule.path;
    let directory = working_directory(repository, path);
    let inside = || Client::new(ProviderKind::Git, &directory, keys);
    // Git keeps following the default branch it saw when cloning, even after the server switched to another one.
    let default_branch = if submodule.branch.is_empty() && !submodule.checked_out.is_empty() {
        let head = inside().args(&["ls-remote", "--symref", "origin", "HEAD"]).output().unwrap_or_default();
        String::from_utf8_lossy(&head)
            .lines()
            .find_map(|line| line.strip_prefix("ref: refs/heads/")?.strip_suffix("\tHEAD").map(str::to_owned))
    }
    else {
        None
    };
    let mut command = Client::new(ProviderKind::Git, &repository.root, keys);
    if let Some(branch) = default_branch {
        command = command.args(&["-c", &format!("submodule.{}.branch={branch}", submodule.name)]);
    }
    command.args(&["submodule", "update", "--init", "--remote", "--", path]).output()?;
    inside().args(&["submodule", "update", "--init", "--recursive"]).output()?;
    let latest = inside().args(&["rev-parse", "HEAD"]).output()?;
    let latest = String::from_utf8_lossy(&latest);
    Ok(if latest.trim() == submodule.recorded {
        format!("{path} is at the latest commit, which is already recorded.")
    }
    else {
        format!("Updated {path} to {}. Commit it to record the new version.", super::revisions::short(latest.trim()))
    })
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vcs::process::run_git;

    #[test]
    fn editing_a_submodule_keeps_its_section_when_the_name_differs_from_the_path() {
        let root = std::env::current_dir().unwrap().join(".temp").join("submodule-edit");
        let _ = std::fs::remove_dir_all(&root);
        let (source, parent) = (root.join("source"), root.join("parent"));
        for folder in [&source, &parent] {
            std::fs::create_dir_all(folder).unwrap();
            run_git(folder, &["init", "-q", "-b", "main"]);
            run_git(folder, &["-c", "user.name=Test", "-c", "user.email=test@example.com", "commit", "-q", "--allow-empty", "-m", "First"]);
        }
        let path = "libs/café lib";
        run_git(&parent, &["-c", "protocol.file.allow=always", "submodule", "add", "-q", "--name", "my lib", "../source", path]);
        let repository = Repository { root: parent.clone(), kind: ProviderKind::Git };
        let listed = || list(&repository, &[]).unwrap().remove(0);
        let added = listed();
        assert_eq!((added.name.as_str(), added.path.as_str(), added.url.as_str(), added.branch.as_str()), ("my lib", path, "../source", ""));
        assert_eq!(added.state, SubmoduleState::Ready);

        let edit = |submodule: Submodule, url: &str, branch: &str| {
            apply(&repository, &[], &SubmoduleRequest::Edit { submodule, url: url.into(), branch: branch.into() }).unwrap()
        };
        edit(added, "../moved", "dev");
        let edited = listed();
        assert_eq!((edited.url.as_str(), edited.branch.as_str()), ("../moved", "dev"));
        assert_eq!(std::fs::read_to_string(parent.join(".gitmodules")).unwrap().matches("[submodule").count(), 1);
        let directory = working_directory(&repository, path);
        let origin = Client::new(ProviderKind::Git, &directory, &[]).args(&["remote", "get-url", "origin"]).output().unwrap();
        assert!(String::from_utf8_lossy(&origin).trim().ends_with("/moved"));

        assert!(edit(edited.clone(), "../moved", "dev").contains("haven't changed"));
        edit(edited, "../moved", "");
        assert_eq!((listed().url.as_str(), listed().branch.as_str()), ("../moved", ""));
        std::fs::remove_dir_all(&root).unwrap();
    }
}

use super::process::Client;
use super::{Outcome, ProviderKind, Repository};
use std::path::{Path, PathBuf};

const POINTER_VERSION: &str = "version https://git-lfs.github.com/spec/v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LfsAction {
    Fetch,
    Pull,
    Prune,
    Lock,
    Unlock,
    ForceUnlock,
}

impl LfsAction {
    pub fn progress(self) -> &'static str {
        match self {
            Self::Fetch => "Fetching LFS objects",
            Self::Pull => "Pulling LFS objects",
            Self::Prune => "Pruning LFS objects",
            Self::Lock => "Locking files",
            Self::Unlock | Self::ForceUnlock => "Unlocking files",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct LfsLock {
    pub id: String,
    pub path: String,
    #[serde(default)]
    pub owner: LfsOwner,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
pub struct LfsOwner {
    #[serde(default)]
    pub name: String,
}

impl LfsLock {
    pub fn label(&self) -> String {
        format!("{}  ·  {}  ·  #{}", self.path, if self.owner.name.is_empty() { "unknown owner" } else { &self.owner.name }, self.id)
    }
}

fn git(root: &Path, keys: &[PathBuf]) -> Client {
    Client::new(ProviderKind::Git, root, keys)
}

pub const INSTALL_GUIDE: &str = if cfg!(windows) {
    "Git LFS is unavailable. Install Git LFS from git-lfs.com, run git lfs install, then refresh."
}
else {
    "Git LFS is unavailable. Install git-lfs (Ubuntu: sudo apt install git-lfs), run git lfs install, then refresh."
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Availability {
    #[default]
    Unused,
    Available,
    Unavailable,
}

pub fn availability(root: &Path) -> Availability {
    let uses_lfs = std::fs::read_to_string(root.join(".gitattributes")).is_ok_and(|attributes| {
        attributes.lines().map(str::trim_start).any(|line| {
            !line.starts_with('#') && line.split_whitespace().any(|field| field == "filter=lfs")
        })
    });
    if !uses_lfs {
        return Availability::Unused;
    }
    if git(root, &[]).args(&["lfs", "version"]).output().is_ok() {
        Availability::Available
    }
    else {
        Availability::Unavailable
    }
}

pub fn locks(repository: &Repository, keys: &[PathBuf]) -> Outcome<Vec<LfsLock>> {
    let output = git(&repository.root, keys).args(&["lfs", "locks", "--json"]).output()?;
    serde_json::from_slice(&output).map_err(|error| format!("Could not read the LFS lock list: {error}"))
}

pub fn apply(repository: &Repository, keys: &[PathBuf], action: LfsAction, paths: &[&str]) -> Outcome<String> {
    let arguments: &[&str] = match action {
        LfsAction::Fetch => &["lfs", "fetch"],
        LfsAction::Pull => &["lfs", "pull"],
        LfsAction::Prune => &["lfs", "prune"],
        LfsAction::Lock => &["lfs", "lock", "--"],
        LfsAction::Unlock => &["lfs", "unlock", "--"],
        LfsAction::ForceUnlock => &["lfs", "unlock", "--force", "--"],
    };
    let per_path = matches!(action, LfsAction::Lock | LfsAction::Unlock | LfsAction::ForceUnlock);
    if per_path && paths.is_empty() {
        return Err("Select files first.".into());
    }
    if per_path {
        for path in paths {
            git(&repository.root, keys).args(arguments).args(&[path]).output()?;
        }
    }
    else {
        git(&repository.root, keys).args(arguments).output()?;
    }
    let files = if paths.len() == 1 { paths[0].to_owned() } else { format!("{} files", paths.len()) };
    Ok(match action {
        LfsAction::Fetch => "Fetched LFS objects.".into(),
        LfsAction::Pull => "Pulled LFS objects.".into(),
        LfsAction::Prune => "Pruned old LFS objects.".into(),
        LfsAction::Lock => format!("Locked {files}."),
        LfsAction::Unlock | LfsAction::ForceUnlock => format!("Unlocked {files}."),
    })
}

fn readable_size(bytes: u64) -> String {
    let mut size = bytes as f64;
    for unit in ["bytes", "KB", "MB", "GB"] {
        if size < 1024.0 || unit == "GB" {
            return if unit == "bytes" { format!("{bytes} bytes") } else { format!("{size:.1} {unit}") };
        }
        size /= 1024.0;
    }
    unreachable!()
}

fn is_pointer_line(body: &str) -> bool {
    body == POINTER_VERSION || body.starts_with("oid sha256:") || body.starts_with("size ") || body.starts_with("ext-")
}

pub fn describe_pointers(diff: &str) -> Option<String> {
    if !diff.contains(POINTER_VERSION) {
        return None;
    }
    let mut described = String::with_capacity(diff.len());
    let mut run: Vec<&str> = Vec::new();
    let flush = |run: &mut Vec<&str>, described: &mut String| {
        if !run.iter().any(|line| line[1..].trim_end() == POINTER_VERSION) {
            for line in run.iter() {
                described.push_str(line);
            }
        }
        else {
            for side in ['-', '+'] {
                let size = run.iter().find_map(|line| {
                    let marker = line.as_bytes()[0];
                    (marker == b' ' || marker == side as u8).then(|| line[1..].trim_end().strip_prefix("size ")?.parse::<u64>().ok()).flatten()
                });
                if let Some(size) = size {
                    described.push_str(&format!("{side}LFS object ({})\n", readable_size(size)));
                }
            }
        }
        run.clear();
    };
    for line in diff.split_inclusive('\n') {
        let in_pointer = matches!(line.as_bytes().first(), Some(b' ' | b'+' | b'-'))
            && !line.starts_with("+++ ")
            && !line.starts_with("--- ")
            && is_pointer_line(line[1..].trim_end());
        if in_pointer {
            run.push(line);
            continue;
        }
        flush(&mut run, &mut described);
        described.push_str(line);
    }
    flush(&mut run, &mut described);
    Some(described)
}

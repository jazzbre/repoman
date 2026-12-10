use super::process::Client;
use super::{Outcome, ProviderKind, Repository};
use std::path::{Path, PathBuf};

const SKIPPED_GIT_FOLDERS: [&str; 2] = ["objects", "lfs"];

pub fn left_locked(kind: ProviderKind, error: &str) -> bool {
    match kind {
        ProviderKind::Svn => ["E155004", "E155037", "svn cleanup"].iter().any(|marker| error.contains(marker)),
        ProviderKind::Git => error.contains(".lock': File exists"),
    }
}

pub fn clean_up(repository: &Repository, keys: &[PathBuf]) -> Outcome<String> {
    match repository.kind {
        ProviderKind::Svn => {
            Client::new(ProviderKind::Svn, &repository.root, keys).args(&["cleanup"]).output()?;
            Ok("Cleaned up the working copy.".into())
        }
        ProviderKind::Git => remove_stale_git_locks(repository, keys),
    }
}

fn remove_stale_git_locks(repository: &Repository, keys: &[PathBuf]) -> Outcome<String> {
    let git_directory = Client::new(ProviderKind::Git, &repository.root, keys)
        .args(&["rev-parse", "--absolute-git-dir"])
        .output()?;
    let git_directory = PathBuf::from(String::from_utf8_lossy(&git_directory).trim());
    let mut folders = vec![git_directory.clone()];
    let mut removed = Vec::new();
    let mut in_use = Vec::new();
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let is_folder = entry.file_type().is_ok_and(|file_type| file_type.is_dir());
            if is_folder {
                if !SKIPPED_GIT_FOLDERS.iter().any(|skipped| entry.file_name() == *skipped) {
                    folders.push(path);
                }
                continue;
            }
            if path.extension().is_none_or(|extension| extension != "lock") {
                continue;
            }
            let name = path.strip_prefix(&git_directory).unwrap_or(&path).display().to_string().replace(std::path::MAIN_SEPARATOR, "/");
            if !held_open(&path) && std::fs::remove_file(&path).is_ok() {
                removed.push(name);
            }
            else {
                in_use.push(name);
            }
        }
    }
    match (removed.is_empty(), in_use.is_empty()) {
        (true, true) => Ok("No leftover Git lock files found.".into()),
        (true, false) => Err(format!("A running Git process still uses {}. Close it and try again.", in_use.join(", "))),
        (false, true) => Ok(format!("Removed {}.", removed.join(", "))),
        (false, false) => Ok(format!("Removed {}. A running Git process still uses {}.", removed.join(", "), in_use.join(", "))),
    }
}

#[cfg(windows)]
fn held_open(path: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().read(true).share_mode(0).open(path).is_err()
}

#[cfg(not(windows))]
fn held_open(_path: &Path) -> bool {
    false
}

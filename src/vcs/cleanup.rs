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

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn held_open(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;

    // Git uses exclusive creation, not advisory locks. Check open descriptors before unlinking.
    let Ok(lock) = path.symlink_metadata() else { return true };
    if !lock.is_file() || lock.nlink() != 1 {
        return true;
    }
    #[cfg(target_os = "macos")]
    {
        let Ok(result) = std::process::Command::new("/usr/sbin/lsof").args(["-t", "--"]).arg(path).output() else {
            return true;
        };
        // lsof returns 1 for no matches and for errors. Keep the lock on any diagnostic.
        if result.status.code() != Some(1) || !result.stdout.is_empty() || !result.stderr.is_empty() {
            return true;
        }
    }
    #[cfg(target_os = "linux")]
    let Ok(processes) = std::fs::read_dir("/proc") else { return true };
    #[cfg(target_os = "linux")]
    for process in processes.flatten() {
        if process.file_name().to_string_lossy().parse::<u32>().is_err() {
            continue;
        }
        let Ok(descriptors) = std::fs::read_dir(process.path().join("fd")) else {
            continue;
        };
        if descriptors.flatten().any(|entry| {
            entry.path().metadata().is_ok_and(|file| file.dev() == lock.dev() && file.ino() == lock.ino())
        }) {
            return true;
        }
    }
    !path.symlink_metadata().is_ok_and(|current| current.dev() == lock.dev() && current.ino() == lock.ino())
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn held_open(_path: &Path) -> bool {
    true
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
#[test]
fn lock_cleanup_distinguishes_open_and_abandoned_files() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("index.lock");
    let file = std::fs::File::create(&path).unwrap();
    assert!(held_open(&path));
    drop(file);
    assert!(!held_open(&path));
}

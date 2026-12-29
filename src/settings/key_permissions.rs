use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

fn inspect(path: &Path) -> Result<Option<File>, String> {
    platform::open(path)
        .and_then(|file| platform::exposed(&file).map(|exposed| exposed.then_some(file)))
        .map_err(|error| format!("Cannot check {}. {error}", path.display()))
}

pub(super) fn check(keys: &[PathBuf], confirm: impl FnOnce(String) -> Result<bool, String>) -> Result<(), String> {
    let mut exposed = Vec::new();
    for path in keys {
        if let Some(file) = inspect(path)? {
            exposed.push((path, file));
        }
    }
    if exposed.is_empty() {
        return Ok(());
    }
    let mut message = String::from("These SSH key files have overly broad permissions. ");
    if cfg!(windows) {
        message.push_str("Disable inheritance and replace the permissions with access for your account only?");
    }
    else {
        message.push_str("Set permissions to 0600 so only your account can read and write them?");
    }
    for (path, _) in &exposed {
        message.push('\n');
        message.push_str(&path.to_string_lossy());
    }
    if !confirm(message)? {
        return Err("SSH keys were not saved. Review the file permissions or remove the affected keys.".into());
    }
    // Keep the inspected handles across confirmation so a replacement path cannot redirect the repair.
    for (path, file) in exposed {
        platform::restrict(&file).map_err(|error| format!("Cannot fix permissions on {}. {error}", path.display()))?;
    }
    for path in keys {
        if inspect(path)?.is_some() {
            return Err(format!("Permissions are still too open on {}.", path.display()));
        }
    }
    Ok(())
}

#[cfg(unix)]
mod platform {
    use super::*;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};

    pub fn open(path: &Path) -> io::Result<File> {
        File::options().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)
    }

    pub fn exposed(file: &File) -> io::Result<bool> {
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.uid() != unsafe { libc::geteuid() } {
            return Err(io::Error::other("Choose a regular file owned by your account."));
        }
        Ok(metadata.mode() & 0o077 != 0)
    }

    pub fn restrict(file: &File) -> io::Result<()> {
        if exposed(file)? {
            file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        Ok(())
    }
}

#[cfg(windows)]
mod platform;

#[cfg(all(test, unix))]
mod tests {
    use crate::settings::validate_keys;
    use std::fs;
    use std::os::unix::fs::{symlink, PermissionsExt};
    use std::path::Path;

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn only_fix_exposed_keys_after_approval() {
        let directory = tempfile::tempdir().unwrap();
        let paths = ["first", "second", "private"].map(|name| directory.path().join(name));
        for (path, permissions) in paths.iter().zip([0o777, 0o640, 0o400]) {
            fs::write(path, "fixture").unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(permissions)).unwrap();
        }
        assert!(validate_keys(&paths, |message| {
            assert!(message.contains(paths[0].to_str().unwrap()));
            assert!(message.contains(paths[1].to_str().unwrap()));
            assert!(!message.contains(paths[2].to_str().unwrap()));
            Ok(false)
        }).is_err());
        assert_eq!(paths.each_ref().map(|path| mode(path)), [0o777, 0o640, 0o400]);
        validate_keys(&paths, |_| Ok(true)).unwrap();
        assert_eq!(paths.each_ref().map(|path| mode(path)), [0o600, 0o600, 0o400]);
        validate_keys(&paths, |_| panic!("Unexpected second confirmation")).unwrap();
    }

    #[test]
    fn replacement_during_confirmation_is_not_modified() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("key");
        let replacement = directory.path().join("replacement");
        for file in [&path, &replacement] {
            fs::write(file, "fixture").unwrap();
            fs::set_permissions(file, fs::Permissions::from_mode(0o644)).unwrap();
        }
        assert!(validate_keys(std::slice::from_ref(&path), |_| {
            fs::remove_file(&path).unwrap();
            symlink(&replacement, &path).unwrap();
            Ok(true)
        }).is_err());
        assert_eq!(mode(&replacement), 0o644);
    }
}

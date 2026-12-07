use super::Secret;
use std::io;
use std::mem::zeroed;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{GetLastError, ERROR_NOT_FOUND};
use windows_sys::Win32::Security::Credentials::*;

const PREFIX: &str = "RepoMan/SSH/";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn target(key: &Path) -> Vec<u16> {
    wide(&format!("{PREFIX}{}", key.display()))
}

pub fn read(key: &Path) -> io::Result<Option<Secret>> {
    unsafe {
        let mut credential = null_mut();
        if CredReadW(target(key).as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) == 0 {
            if GetLastError() == ERROR_NOT_FOUND {
                return Ok(None);
            }
            return Err(io::Error::last_os_error());
        }
        let entry = &*credential;
        let secret = if entry.CredentialBlobSize > 0 && !entry.CredentialBlob.is_null() {
            let bytes = std::slice::from_raw_parts_mut(
                entry.CredentialBlob,
                entry.CredentialBlobSize as usize,
            );
            let secret = Secret(bytes.to_vec());
            super::wipe(bytes);
            Some(secret)
        }
        else {
            None
        };
        CredFree(credential.cast());
        Ok(secret)
    }
}

pub fn remember(key: &Path, secret: &Secret) -> io::Result<()> {
    let mut name = target(key);
    let mut entry: CREDENTIALW = unsafe { zeroed() };
    entry.Type = CRED_TYPE_GENERIC;
    entry.TargetName = name.as_mut_ptr();
    entry.Persist = CRED_PERSIST_LOCAL_MACHINE;
    entry.CredentialBlobSize = secret.0.len() as u32;
    entry.CredentialBlob = secret.0.as_ptr().cast_mut();
    if unsafe { CredWriteW(&entry, 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn forget(key: &Path) -> io::Result<()> {
    unsafe {
        if CredDeleteW(target(key).as_ptr(), CRED_TYPE_GENERIC, 0) == 0
            && GetLastError() != ERROR_NOT_FOUND
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

pub fn remembered_paths() -> io::Result<Vec<PathBuf>> {
    unsafe {
        let mut count = 0;
        let mut entries = null_mut();
        if CredEnumerateW(
            wide(&format!("{PREFIX}*")).as_ptr(),
            0,
            &mut count,
            &mut entries,
        ) == 0
        {
            if GetLastError() == ERROR_NOT_FOUND {
                return Ok(Vec::new());
            }
            return Err(io::Error::last_os_error());
        }
        let mut paths = Vec::new();
        for &entry in std::slice::from_raw_parts(entries, count as usize) {
            let name = (*entry).TargetName;
            if !name.is_null() {
                let mut length = 0;
                while *name.add(length) != 0 {
                    length += 1;
                }
                let target = String::from_utf16_lossy(std::slice::from_raw_parts(name, length));
                if let Some(path) = target.strip_prefix(PREFIX) {
                    paths.push(PathBuf::from(path));
                }
            }
        }
        CredFree(entries.cast());
        Ok(paths)
    }
}

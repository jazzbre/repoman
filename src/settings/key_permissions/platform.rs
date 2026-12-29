use super::*;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::ptr::{null_mut, addr_of_mut};
use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SetSecurityInfo, SE_FILE_OBJECT};
use windows_sys::Win32::Security::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::SystemServices::{ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

pub fn open(path: &Path) -> io::Result<File> {
    let file = File::options().access_mode(READ_CONTROL | FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("Choose a regular file, not a link."));
    }
    Ok(file)
}

fn check_status(status: u32) -> io::Result<()> {
    if status == 0 {
        Ok(())
    }
    else {
        Err(io::Error::from_raw_os_error(status as i32))
    }
}

fn with_owner<T>(file: &File, inspect: impl FnOnce(PSID, *mut ACL) -> io::Result<T>) -> io::Result<T> {
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut user = [0usize; 32];
        let mut size = 0;
        let success = GetTokenInformation(token, TokenUser, user.as_mut_ptr().cast(),
            std::mem::size_of_val(&user) as u32, &mut size);
        let error = io::Error::last_os_error();
        CloseHandle(token);
        if success == 0 {
            return Err(error);
        }
        let mut owner = null_mut();
        let mut permissions = null_mut();
        let mut descriptor = null_mut();
        check_status(GetSecurityInfo(file.as_raw_handle(), SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION, &mut owner, null_mut(),
            &mut permissions, null_mut(), &mut descriptor))?;
        let result = if !owner.is_null() && EqualSid(owner, (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid) != 0 {
            inspect(owner, permissions)
        }
        else {
            Err(io::Error::other("Choose a key owned by your Windows account."))
        };
        LocalFree(descriptor);
        result
    }
}

pub fn exposed(file: &File) -> io::Result<bool> {
    with_owner(file, |owner, permissions| unsafe {
        if permissions.is_null() {
            return Ok(true);
        }
        for index in 0..(*permissions).AceCount {
            let mut entry = null_mut();
            if GetAce(permissions, index.into(), &mut entry) == 0 {
                return Err(io::Error::last_os_error());
            }
            let header = &*entry.cast::<ACE_HEADER>();
            if header.AceFlags & INHERIT_ONLY_ACE as u8 != 0 || header.AceType == ACCESS_DENIED_ACE_TYPE as u8 {
                continue;
            }
            if header.AceType != ACCESS_ALLOWED_ACE_TYPE as u8 {
                return Err(io::Error::other("Review this file's advanced permissions in Windows Security."));
            }
            let account = addr_of_mut!((*entry.cast::<ACCESS_ALLOWED_ACE>()).SidStart).cast();
            if EqualSid(account, owner) == 0 && IsWellKnownSid(account, WinLocalSystemSid) == 0
                && IsWellKnownSid(account, WinBuiltinAdministratorsSid) == 0 {
                return Ok(true);
            }
        }
        Ok(false)
    })
}

pub fn restrict(file: &File) -> io::Result<()> {
    with_owner(file, |owner, _| unsafe {
        // SetSecurityInfo needs READ_CONTROL as well as WRITE_DAC when disabling inheritance.
        let handle = ReOpenFile(
            file.as_raw_handle(),
            READ_CONTROL | WRITE_DAC,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            0,
        );
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let writable = File::from_raw_handle(handle);
        let mut storage = [0u32; 32];
        let permissions = storage.as_mut_ptr().cast();
        if InitializeAcl(permissions, std::mem::size_of_val(&storage) as u32, ACL_REVISION) == 0
            || AddAccessAllowedAce(permissions, ACL_REVISION, FILE_ALL_ACCESS, owner) == 0 {
            return Err(io::Error::last_os_error());
        }
        check_status(SetSecurityInfo(writable.as_raw_handle(), SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            null_mut(), null_mut(), permissions, null_mut()))
    })
}

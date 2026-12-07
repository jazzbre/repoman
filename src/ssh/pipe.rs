use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Com::CoCreateGuid;
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::Pipes::*;
use windows_sys::Win32::System::Threading::*;

pub fn identifier() -> io::Result<String> {
    let mut guid = unsafe { zeroed() };
    if unsafe { CoCreateGuid(&mut guid) } < 0 {
        return Err(io::Error::other(
            "Could not create an SSH request identifier.",
        ));
    }
    Ok(format!(
        "{:08x}{:04x}{:04x}{:016x}",
        guid.data1,
        guid.data2,
        guid.data3,
        u64::from_be_bytes(guid.data4)
    ))
}

pub fn listen(name: &str, first: bool) -> io::Result<File> {
    let name: Vec<_> = name.encode_utf16().chain(Some(0)).collect();
    let mut flags = PIPE_ACCESS_DUPLEX;
    if first {
        flags |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    let handle = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            flags,
            PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            8192,
            8192,
            5000,
            null(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { File::from_raw_handle(handle) })
}

pub fn accept(pipe: &File) -> io::Result<()> {
    unsafe {
        if ConnectNamedPipe(pipe.as_raw_handle(), null_mut()) == 0
            && GetLastError() != ERROR_PIPE_CONNECTED
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

pub fn connect(name: &str) -> io::Result<File> {
    let open = || {
        OpenOptions::new()
            .read(true)
            .write(true)
            .security_qos_flags(SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION)
            .open(name)
    };
    match open() {
        Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
            let wide: Vec<_> = name.encode_utf16().chain(Some(0)).collect();
            if unsafe { WaitNamedPipeW(wide.as_ptr(), 5000) } == 0 {
                return Err(io::Error::last_os_error());
            }
            open()
        }
        result => result,
    }
}

fn process_image(pid: u32) -> Option<PathBuf> {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let process = unsafe { OwnedHandle::from_raw_handle(process) };
    let mut buffer = vec![0; 32768];
    let mut length = buffer.len() as u32;
    if unsafe {
        QueryFullProcessImageNameW(process.as_raw_handle(), 0, buffer.as_mut_ptr(), &mut length)
    } == 0
    {
        return None;
    }
    dunce::canonicalize(PathBuf::from(std::ffi::OsString::from_wide(
        &buffer[..length as usize],
    )))
    .ok()
}

pub fn is_ssh_helper(pipe: &File, executable: &std::path::Path, ssh: &std::path::Path) -> bool {
    unsafe {
        let mut client = 0;
        if GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut client) == 0
            || process_image(client).as_deref() != Some(executable)
        {
            return false;
        }
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return false;
        }
        let snapshot = OwnedHandle::from_raw_handle(snapshot);
        let mut entry: PROCESSENTRY32W = zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut available = Process32FirstW(snapshot.as_raw_handle(), &mut entry);
        while available != 0 {
            if entry.th32ProcessID == client {
                return process_image(entry.th32ParentProcessID).as_deref() == Some(ssh);
            }
            available = Process32NextW(snapshot.as_raw_handle(), &mut entry);
        }
        false
    }
}

pub fn frame(writer: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    writer.write_all(&(bytes.len() as u32).to_le_bytes())?;
    writer.write_all(bytes)
}

pub fn read_frame(reader: &mut impl Read, maximum: usize) -> io::Result<Vec<u8>> {
    let mut length = [0; 4];
    reader.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    if length > maximum {
        return Err(io::Error::other("Invalid SSH helper message."));
    }
    let mut buffer = vec![0; length];
    reader.read_exact(&mut buffer)?;
    Ok(buffer)
}

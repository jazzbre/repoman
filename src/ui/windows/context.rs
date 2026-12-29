use super::*;
use crate::vcs::history::Reference;
use crate::vcs::submodules::Submodule;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows_sys::Win32::System::DataExchange::*;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
use windows_sys::Win32::System::Threading::CREATE_NEW_CONSOLE;

pub(super) unsafe extern "system" fn context_mouse(
    window: HWND,
    message: u32,
    parameter: WPARAM,
    data: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    match message {
        WM_RBUTTONDOWN => 0,
        WM_RBUTTONUP => {
            let mut point = POINT {
                x: data as i16 as i32,
                y: (data >> 16) as i16 as i32,
            };
            ClientToScreen(window, &mut point);
            queue(
                GetParent(window),
                Event::Context {
                    control: id as i32,
                    point: Some((point.x, point.y)),
                    shortcut: None,
                },
            );
            0
        }
        _ => DefSubclassProc(window, message, parameter, data),
    }
}

impl Window {
    pub fn clipboard_owner(&self) -> usize {
        self.handle as usize
    }

    pub(super) fn client_point(&self, control: i32, (x, y): (i32, i32)) -> POINT {
        let mut point = POINT { x, y };
        unsafe {
            ScreenToClient(self.control(control), &mut point);
        }
        point
    }

    fn row_anchor(&self, control: i32, bounds: RECT) -> (i32, i32) {
        let mut point = POINT {
            x: bounds.left + 5,
            y: bounds.bottom,
        };
        unsafe {
            ClientToScreen(self.control(control), &mut point);
        }
        (point.x, point.y)
    }

    pub fn context_files(
        &self,
        control: i32,
        point: Option<(i32, i32)>,
    ) -> Option<(bool, (i32, i32))> {
        unsafe {
            let row = if let Some(point) = point {
                let mut hit = LVHITTESTINFO {
                    pt: self.client_point(control, point),
                    ..zeroed()
                };
                self.send(control, LVM_HITTEST, 0, &mut hit as *mut _ as isize)
            }
            else {
                self.send(control, LVM_GETNEXTITEM, usize::MAX, LVNI_FOCUSED as isize)
            };
            let row = usize::try_from(row).ok()?;
            let group = usize::from(control == STAGED);
            self.surface.borrow().snapshot.as_ref()?.rows[group]
                .get(row)?
                .change?;
            let select_row = self.send(control, LVM_GETITEMSTATE, row, LVIS_SELECTED as isize) == 0;
            let selection_changed = select_row || self.selected_list.get() != control;
            if select_row {
                let mut state: LVITEMW = zeroed();
                state.stateMask = LVIS_SELECTED | LVIS_FOCUSED;
                self.send(
                    control,
                    LVM_SETITEMSTATE,
                    usize::MAX,
                    &state as *const _ as isize,
                );
                state.state = state.stateMask;
                self.send(control, LVM_SETITEMSTATE, row, &state as *const _ as isize);
            }
            self.selection_changed(control);
            SetFocus(self.control(control));
            let anchor = point.unwrap_or_else(|| {
                let mut bounds: RECT = zeroed();
                self.send(
                    control,
                    LVM_GETITEMRECT,
                    row,
                    &mut bounds as *mut _ as isize,
                );
                self.row_anchor(control, bounds)
            });
            Some((selection_changed, anchor))
        }
    }

    pub fn context_row(&self, list: i32, point: Option<(i32, i32)>) -> Option<(i32, i32)> {
        unsafe {
            let row = if let Some(point) = point {
                let mut hit = LVHITTESTINFO {
                    pt: self.client_point(list, point),
                    ..zeroed()
                };
                self.send(list, LVM_HITTEST, 0, &mut hit as *mut _ as isize)
            }
            else {
                self.send(list, LVM_GETNEXTITEM, usize::MAX, LVNI_FOCUSED as isize)
            };
            let row = usize::try_from(row).ok()?;
            if self.send(list, LVM_GETITEMSTATE, row, LVIS_SELECTED as isize) == 0 {
                let mut state: LVITEMW = zeroed();
                state.stateMask = LVIS_SELECTED | LVIS_FOCUSED;
                self.send(list, LVM_SETITEMSTATE, usize::MAX, &state as *const _ as isize);
                state.state = state.stateMask;
                self.send(list, LVM_SETITEMSTATE, row, &state as *const _ as isize);
            }
            SetFocus(self.control(list));
            let anchor = point.unwrap_or_else(|| {
                let mut bounds: RECT = zeroed();
                self.send(list, LVM_GETITEMRECT, row, &mut bounds as *mut _ as isize);
                self.row_anchor(list, bounds)
            });
            Some(anchor)
        }
    }

    fn reference_context_row(&self, point: Option<(i32, i32)>) -> Option<(usize, (i32, i32))> {
        unsafe {
            let row = if let Some(point) = point {
                let mut hit = LVHITTESTINFO {
                    pt: self.client_point(REFS, point),
                    ..zeroed()
                };
                self.send(REFS, LVM_HITTEST, 0, &mut hit as *mut _ as isize)
            }
            else {
                self.send(REFS, LVM_GETNEXTITEM, usize::MAX, LVNI_FOCUSED as isize)
            };
            let row = usize::try_from(row).ok()?;
            let anchor = point.unwrap_or_else(|| {
                let mut bounds: RECT = zeroed();
                self.send(REFS, LVM_GETITEMRECT, row, &mut bounds as *mut _ as isize);
                self.row_anchor(REFS, bounds)
            });
            Some((row, anchor))
        }
    }

    pub fn context_submodule(&self, point: Option<(i32, i32)>) -> Option<(Option<Submodule>, (i32, i32))> {
        let (row, anchor) = self.reference_context_row(point)?;
        let surface = self.surface.borrow();
        match *surface.reference_rows.get(row)? {
            ReferenceRow::Submodule { index, .. } => Some((Some(surface.reference_log.as_ref()?.submodules.get(index)?.clone()), anchor)),
            ReferenceRow::Group("Submodules") => Some((None, anchor)),
            _ => None,
        }
    }

    pub fn context_group(&self, point: Option<(i32, i32)>) -> Option<(&'static str, (i32, i32))> {
        let (row, anchor) = self.reference_context_row(point)?;
        match *self.surface.borrow().reference_rows.get(row)? {
            ReferenceRow::Group(group) => Some((group, anchor)),
            _ => None,
        }
    }

    pub fn context_remote(&self, point: Option<(i32, i32)>) -> Option<(Option<String>, (i32, i32))> {
        let (row, anchor) = self.reference_context_row(point)?;
        let surface = self.surface.borrow();
        match *surface.reference_rows.get(row)? {
            ReferenceRow::Group("Remotes") => Some((None, anchor)),
            ReferenceRow::Remote { index } => Some((Some(surface.reference_log.as_ref()?.remotes.get(index)?.name.clone()), anchor)),
            ReferenceRow::Folder { group: "Remotes", index, depth: 0, end, .. } => {
                Some((Some(surface.reference_log.as_ref()?.tree_name("Remotes", index).get(..end as usize)?.to_owned()), anchor))
            }
            _ => None,
        }
    }

    pub fn submodule_selection(&self) -> Option<Submodule> {
        let row = *self.selected_rows(REFS).first()?;
        let surface = self.surface.borrow();
        let ReferenceRow::Submodule { index, .. } = *surface.reference_rows.get(row)? else {
            return None;
        };
        surface.reference_log.as_ref()?.submodules.get(index).cloned()
    }

    pub fn context_branch(&self, point: Option<(i32, i32)>) -> Option<(Reference, (i32, i32))> {
        let (row, anchor) = self.reference_context_row(point)?;
        let surface = self.surface.borrow();
        let ReferenceRow::Reference { index, .. } = *surface.reference_rows.get(row)? else {
            return None;
        };
        let branch = surface.reference_log.as_ref()?.references.get(index)?;
        if branch.symbolic || !matches!(branch.group, "Branches" | "Remotes" | "Stashes" | "Tags" | "Worktrees") {
            return None;
        }
        Some((branch.clone(), anchor))
    }
}

pub fn copy_text(owner: usize, text: &str) -> Result<(), String> {
    let text = wide(text);
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2);
        if memory.is_null() {
            return Err("Could not allocate clipboard text.".into());
        }
        let pointer = GlobalLock(memory).cast::<u16>();
        if !pointer.is_null() {
            std::ptr::copy_nonoverlapping(text.as_ptr(), pointer, text.len());
            GlobalUnlock(memory);
            if open_clipboard(owner) {
                let copied = EmptyClipboard() != 0
                    && !SetClipboardData(CF_UNICODETEXT as u32, memory).is_null();
                CloseClipboard();
                if copied {
                    return Ok(());
                }
            }
        }
        GlobalFree(memory);
        Err("Could not copy to the clipboard. Try again.".into())
    }
}

unsafe fn open_clipboard(owner: usize) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(250);
    while OpenClipboard(owner as HWND) == 0 {
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    true
}

pub fn paste_text(owner: usize) -> Result<String, String> {
    unsafe {
        let sequence = GetClipboardSequenceNumber();
        if !open_clipboard(owner) {
            return Err("Could not open the clipboard. Try again.".into());
        }
        if GetClipboardSequenceNumber() != sequence {
            CloseClipboard();
            return Err("The clipboard changed. Paste again.".into());
        }
        let memory = GetClipboardData(CF_UNICODETEXT as u32);
        let pointer = if memory.is_null() { null_mut() } else { GlobalLock(memory).cast::<u16>() };
        let text = if pointer.is_null() {
            None
        }
        else {
            let length = (0..GlobalSize(memory) / 2).find(|&index| *pointer.add(index) == 0).unwrap_or(GlobalSize(memory) / 2);
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(pointer, length));
            GlobalUnlock(memory);
            Some(text)
        };
        CloseClipboard();
        text.ok_or_else(|| "The clipboard does not contain text.".into())
    }
}

const LONGEST_RECYCLABLE_PATH: usize = 259;

// SHFileOperationW deletes longer paths permanently and still reports success, also when they are inside a folder with a short path.
pub fn fits_in_trash(path: &Path) -> Result<bool, String> {
    let unreadable = |error: std::io::Error| format!("Could not check {}. {error}", path.display());
    let mut unchecked = vec![path.to_owned()];
    while let Some(path) = unchecked.pop() {
        if path.as_os_str().encode_wide().count() > LONGEST_RECYCLABLE_PATH {
            return Ok(false);
        }
        if path.symlink_metadata().map_err(unreadable)?.is_dir() {
            for entry in path.read_dir().map_err(unreadable)? {
                unchecked.push(entry.map_err(unreadable)?.path());
            }
        }
    }
    Ok(true)
}

pub fn move_to_recycle_bin(paths: &[PathBuf]) -> Result<(), String> {
    let mut from: Vec<u16> = Vec::new();
    for path in paths {
        from.extend(path.as_os_str().encode_wide().chain(Some(0)));
    }
    from.push(0);
    let mut operation = SHFILEOPSTRUCTW {
        hwnd: null_mut(),
        wFunc: FO_DELETE,
        pFrom: from.as_ptr(),
        pTo: null(),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT) as u16,
        fAnyOperationsAborted: 0,
        hNameMappings: null_mut(),
        lpszProgressTitle: null(),
    };
    let result = unsafe { SHFileOperationW(&mut operation) };
    if result != 0 || operation.fAnyOperationsAborted != 0 {
        return Err(format!("Could not move the files to the Recycle Bin ({result:#x}). A file may be open in another program."));
    }
    Ok(())
}

pub fn open_terminal(folder: &Path) -> Result<(), String> {
    let start = |program: &OsStr, arguments: &[&str]| {
        Command::new(program).args(arguments).current_dir(folder).creation_flags(CREATE_NEW_CONSOLE).spawn()
    };
    let command_prompt = std::env::var_os("COMSPEC").unwrap_or_else(|| "cmd.exe".into());
    start("wt.exe".as_ref(), &["-d", "."])
        .or_else(|_| start(&command_prompt, &[]))
        .map(|_| ())
        .map_err(|error| format!("Could not open a terminal. {error}"))
}

pub fn open_path(path: &Path, reveal: bool) -> Result<(), String> {
    let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        let initialized = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        if initialized < 0 {
            return Err(format!(
                "Could not initialize the Windows shell ({initialized:#x})."
            ));
        }
        let result = if reveal {
            let mut item = null_mut();
            let mut result =
                SHParseDisplayName(path.as_ptr(), null_mut(), &mut item, 0, null_mut());
            if result >= 0 {
                result = SHOpenFolderAndSelectItems(item, 0, null(), 0);
                CoTaskMemFree(item.cast());
            }
            if result >= 0 {
                Ok(())
            }
            else {
                Err(format!(
                    "Could not locate the file in Explorer ({result:#x})."
                ))
            }
        }
        else {
            let result = ShellExecuteW(
                null_mut(),
                w!("open"),
                path.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            ) as isize;
            if result > 32 {
                Ok(())
            }
            else {
                Err(format!(
                    "Windows could not open the file (shell error {result})."
                ))
            }
        };
        CoUninitialize();
        result
    }
}

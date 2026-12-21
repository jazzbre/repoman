use std::ffi::{c_void, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::ptr::null_mut;
use windows_sys::core::{GUID, HRESULT, PCWSTR, PWSTR};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};

const OPEN_DIALOG_CLASS: GUID = GUID::from_u128(0xdc1c5a9c_e88a_4dde_a5a1_60f82a20aef7);
const SAVE_DIALOG_CLASS: GUID = GUID::from_u128(0xc0b4e2f3_ba21_4773_8dba_335ec946eb8b);
const FILE_DIALOG_INTERFACE: GUID = GUID::from_u128(0x42f85136_db7e_439c_85f1_e4075d135fc8);
const FILE_SYSTEM_PATH: i32 = 0x80058000_u32 as i32;

pub(super) const OVERWRITE_PROMPT: u32 = 0x2;
pub(super) const NO_CHANGE_DIRECTORY: u32 = 0x8;
const PICK_FOLDERS: u32 = 0x20;
const FORCE_FILE_SYSTEM: u32 = 0x40;
pub(super) const PATH_MUST_EXIST: u32 = 0x800;
pub(super) const FILE_MUST_EXIST: u32 = 0x1000;
pub(super) const FORCE_SHOW_HIDDEN: u32 = 0x1000_0000;

type Method<Arguments> = unsafe extern "system" fn(*mut c_void, Arguments) -> HRESULT;

#[repr(C)]
struct FileDialogTable {
    query_interface: usize,
    add_ref: usize,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    show: Method<HWND>,
    set_file_types: unsafe extern "system" fn(*mut c_void, u32, *const FilterSpec) -> HRESULT,
    set_file_type_index: usize,
    get_file_type_index: usize,
    advise: usize,
    unadvise: usize,
    set_options: Method<u32>,
    get_options: Method<*mut u32>,
    set_default_folder: usize,
    set_folder: usize,
    get_folder: usize,
    get_current_selection: usize,
    set_file_name: Method<PCWSTR>,
    get_file_name: usize,
    set_title: Method<PCWSTR>,
    set_ok_button_label: usize,
    set_file_name_label: usize,
    get_result: Method<*mut *mut c_void>,
    add_place: usize,
    set_default_extension: Method<PCWSTR>,
}

#[repr(C)]
struct ShellItemTable {
    query_interface: usize,
    add_ref: usize,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    bind_to_handler: usize,
    get_parent: usize,
    get_display_name: unsafe extern "system" fn(*mut c_void, i32, *mut PWSTR) -> HRESULT,
}

#[repr(C)]
struct FilterSpec {
    name: PCWSTR,
    spec: PCWSTR,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Pick {
    OpenFile,
    SaveFile,
    Folder,
}

pub(super) struct FileDialog<'a> {
    pub pick: Pick,
    pub title: &'a str,
    pub options: u32,
    pub filters: &'a [(&'a str, &'a str)],
    pub file_name: Option<&'a str>,
    pub default_extension: Option<&'a str>,
}

fn wide(text: &str) -> Vec<u16> {
    std::ffi::OsStr::new(text).encode_wide().chain(Some(0)).collect()
}

unsafe fn table<Table>(object: *mut c_void) -> &'static Table {
    &**(object as *const *const Table)
}

impl FileDialog<'_> {
    pub(super) fn show(&self, owner: HWND) -> Option<PathBuf> {
        let class = if self.pick == Pick::SaveFile { &SAVE_DIALOG_CLASS } else { &OPEN_DIALOG_CLASS };
        let mut dialog = null_mut();
        unsafe {
            if CoCreateInstance(class, null_mut(), CLSCTX_INPROC_SERVER, &FILE_DIALOG_INTERFACE, &mut dialog) < 0 || dialog.is_null() {
                return None;
            }
            let path = self.run(dialog, owner);
            (table::<FileDialogTable>(dialog).release)(dialog);
            path
        }
    }

    unsafe fn run(&self, dialog: *mut c_void, owner: HWND) -> Option<PathBuf> {
        let methods = table::<FileDialogTable>(dialog);
        let mut options = 0;
        (methods.get_options)(dialog, &mut options);
        let pick_options = if self.pick == Pick::Folder { PICK_FOLDERS | FORCE_FILE_SYSTEM } else { FORCE_FILE_SYSTEM };
        (methods.set_options)(dialog, options | pick_options | self.options);
        let title = wide(self.title);
        (methods.set_title)(dialog, title.as_ptr());
        let filter_text: Vec<(Vec<u16>, Vec<u16>)> = self.filters.iter().map(|(name, spec)| (wide(name), wide(spec))).collect();
        let filters: Vec<FilterSpec> = filter_text.iter().map(|(name, spec)| FilterSpec { name: name.as_ptr(), spec: spec.as_ptr() }).collect();
        if !filters.is_empty() {
            (methods.set_file_types)(dialog, filters.len() as u32, filters.as_ptr());
        }
        let extension = self.default_extension.map(wide);
        if let Some(extension) = &extension {
            (methods.set_default_extension)(dialog, extension.as_ptr());
        }
        let file_name = self.file_name.map(wide);
        if let Some(file_name) = &file_name {
            (methods.set_file_name)(dialog, file_name.as_ptr());
        }
        if (methods.show)(dialog, owner) < 0 {
            return None;
        }
        let mut item = null_mut();
        if (methods.get_result)(dialog, &mut item) < 0 || item.is_null() {
            return None;
        }
        let item_methods = table::<ShellItemTable>(item);
        let mut name: PWSTR = null_mut();
        let named = (item_methods.get_display_name)(item, FILE_SYSTEM_PATH, &mut name);
        (item_methods.release)(item);
        if named < 0 || name.is_null() {
            return None;
        }
        let length = (0..).take_while(|&index| *name.add(index) != 0).count();
        let path = PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(name, length)));
        CoTaskMemFree(name.cast::<c_void>().cast_const());
        Some(path)
    }
}

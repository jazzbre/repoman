#[path = "drawing.rs"]
mod drawing;
#[path = "splash.rs"]
mod splash;
#[path = "workspace.rs"]
mod workspace;
use super::controls::*;
use crate::ui::browser::{Browser, Inspector, Page};
use crate::ui::diff::SplitDiff;
use crate::vcs::Area;
use crate::vcs::Snapshot;
use drawing::*;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::OsString;
use std::fmt::Write;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows_sys::w;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Com::*;
use windows_sys::Win32::System::LibraryLoader::*;
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

thread_local! { static EVENTS: RefCell<VecDeque<Event>> = const { RefCell::new(VecDeque::new()) }; }

fn queue(window: HWND, event: Event) {
    EVENTS.with_borrow_mut(|events| {
        if events.is_empty() {
            // Synchronously sent control notifications can arrive inside GetMessage.
            unsafe {
                PostMessageW(window, WM_NULL, 0, 0);
            }
        }
        if matches!(
            (&event, events.back()),
            (Event::Selection(a), Some(Event::Selection(b))) if a == b
        ) {
            return;
        }
        if matches!(
            (&event, events.back()),
            (Event::Resize, Some(Event::Resize))
        ) {
            return;
        }
        events.push_back(event);
    });
}
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}
fn handle_text(handle: HWND) -> String {
    unsafe {
        let mut buffer = vec![0; GetWindowTextLengthW(handle) as usize + 1];
        let count = GetWindowTextW(handle, buffer.as_mut_ptr(), buffer.len() as i32);
        String::from_utf16_lossy(&buffer[..count as usize])
    }
}

pub fn alert(owner: HWND, message: &str) {
    unsafe {
        MessageBoxW(
            owner,
            wide(message).as_ptr(),
            w!("RepoMan"),
            MB_OK | MB_ICONERROR,
        );
    }
}

unsafe extern "system" fn main_proc(
    window: HWND,
    message: u32,
    parameter: WPARAM,
    data: LPARAM,
) -> isize {
    match message {
        WM_CLOSE => {
            queue(window, Event::Close);
            1
        }
        WM_SIZE => {
            queue(window, Event::Resize);
            0
        }
        WM_WINDOWPOSCHANGED if data != 0 => {
            let position = &*(data as *const WINDOWPOS);
            if position.flags & (SWP_NOMOVE | SWP_NOSIZE) != (SWP_NOMOVE | SWP_NOSIZE) {
                splash::center_on_owner(window);
            }
            0
        }
        WM_TIMER if parameter == REFERENCE_RENDER_TIMER => {
            queue(window, Event::RenderReferences);
            1
        }
        WM_TIMER if parameter == DIFF_RENDER_TIMER => {
            queue(window, Event::RenderDiff);
            1
        }
        WM_APP => {
            queue(window, Event::Wake);
            1
        }
        WM_GETMINMAXINFO => {
            let minimum = &mut *(data as *mut MINMAXINFO);
            let mut size = RECT {
                left: 0,
                top: 0,
                right: 525,
                bottom: 305,
            };
            if MapDialogRect(window, &mut size) != 0 {
                minimum.ptMinTrackSize = POINT {
                    x: size.right,
                    y: size.bottom,
                };
            }
            1
        }
        WM_COMMAND => {
            let id = (parameter & 0xffff) as i32;
            let notification = (parameter >> 16) as u32;
            let relevant = match id {
                WORKSPACE => notification == CBN_SELCHANGE,
                REPOSITORIES => notification == LBN_SELCHANGE,
                MESSAGE | DESCRIPTION | REF_FILTER => notification == EN_CHANGE,
                IDCANCEL | IDOK => false,
                _ => notification == BN_CLICKED,
            };
            if relevant {
                queue(window, Event::Command(id));
            }
            1
        }
        WM_ERASEBKGND => {
            if let Some(surface) = surface(window) {
                workspace::background(window, parameter as HDC, &surface.borrow());
                return 1;
            }
            0
        }
        WM_PAINT => {
            if let Some(surface) = surface(window) {
                let mut paint: PAINTSTRUCT = zeroed();
                let dc = BeginPaint(window, &mut paint);
                workspace::background(window, dc, &surface.borrow());
                EndPaint(window, &paint);
                return 1;
            }
            0
        }
        WM_PRINTCLIENT => {
            if let Some(surface) = surface(window) {
                workspace::background(window, parameter as HDC, &surface.borrow());
                return 1;
            }
            0
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX
        | WM_CTLCOLORDLG => workspace::control_color(message, parameter, data),
        WM_MEASUREITEM if data != 0 => {
            let item = &mut *(data as *mut MEASUREITEMSTRUCT);
            if item.CtlType == ODT_MENU {
                item.itemWidth = workspace::units(
                    window,
                    [70, 73, 62].get(item.itemData).copied().unwrap_or(68),
                ) as u32;
                item.itemHeight = workspace::units(window, 22) as u32;
                return 1;
            }
            if item.CtlID == WORKSPACE as u32 {
                item.itemHeight = workspace::units(window, 18) as u32;
                return 1;
            }
            if item.CtlID == REPOSITORIES as u32 {
                item.itemHeight = workspace::units(window, 25) as u32;
                return 1;
            }
            0
        }
        WM_DRAWITEM if data != 0 => {
            if let Some(surface) = surface(window) {
                let item = &*(data as *const DRAWITEMSTRUCT);
                let surface = surface.borrow();
                if item.CtlType == ODT_MENU {
                    fill(
                        item.hDC,
                        item.rcItem,
                        if item.itemState & (ODS_HOTLIGHT | ODS_SELECTED) != 0 {
                            PANEL
                        }
                        else {
                            CHROME
                        },
                    );
                    label(
                        item.hDC,
                        surface.normal,
                        INK,
                        ["Workspace", "Repository", "SSH keys"]
                            .get(item.itemData)
                            .copied()
                            .unwrap_or(""),
                        item.rcItem,
                        DT_CENTER,
                    );
                }
                else {
                    draw_control(item, &surface);
                }
                return 1;
            }
            0
        }
        WM_NOTIFY if data != 0 => {
            let header = &*(data as *const NMHDR);
            let id = header.idFrom as i32;
            if id == STATUS && header.code == NM_CLICK {
                queue(window, Event::Command(STATUS));
            }
            if id == REFS && header.code == TVN_SELCHANGEDW {
                queue(window, Event::Command(REFS));
            }
            if matches!(
                id,
                CHANGES | STAGED | HISTORY_LIST | REVISION_FILES | SPLIT_OLD | SPLIT_NEW
            ) {
                match header.code {
                    NM_CUSTOMDRAW => {
                        let draw = &*(data as *const NMLVCUSTOMDRAW);
                        let result = match draw.nmcd.dwDrawStage {
                            CDDS_PREPAINT => {
                                let list = header.hwndFrom;
                                if IsWindowEnabled(list) == 0 {
                                    // Windows uses the system face color between rows in disabled lists.
                                    let background = SendMessageW(list, LVM_GETBKCOLOR, 0, 0);
                                    fill(draw.nmcd.hdc, draw.nmcd.rc, background as u32);
                                }
                                CDRF_NOTIFYITEMDRAW
                            }
                            CDDS_ITEMPREPAINT => {
                                if let Some(surface) = surface(window) {
                                    draw_row(window, id, draw, &surface.borrow());
                                }
                                CDRF_SKIPDEFAULT
                            }
                            _ => CDRF_DODEFAULT,
                        };
                        SetWindowLongPtrW(window, 0, result as isize);
                        return 1;
                    }
                    LVN_GETDISPINFOW => {
                        let info = &mut *(data as *mut NMLVDISPINFOW);
                        if info.item.mask & LVIF_TEXT != 0
                            && info.item.cchTextMax > 0
                            && !info.item.pszText.is_null()
                        {
                            if let Some(surface) = surface(window) {
                                let surface = surface.borrow();
                                let text = surface.row_text(id, info.item.iItem as usize);
                                let output = std::slice::from_raw_parts_mut(
                                    info.item.pszText,
                                    info.item.cchTextMax as usize,
                                );
                                let mut length = 0;
                                for unit in text.encode_utf16().take(output.len() - 1) {
                                    output[length] = unit;
                                    length += 1;
                                }
                                output[length] = 0;
                            }
                        }
                    }
                    LVN_ITEMCHANGED | LVN_ODSTATECHANGED
                        if matches!(id, CHANGES | STAGED | HISTORY_LIST | REVISION_FILES) =>
                    {
                        queue(window, Event::Selection(id));
                    }
                    NM_DBLCLK if id == REVISION_FILES => {
                        queue(window, Event::Command(FILE_OPEN));
                    }
                    _ => {}
                }
            }
            0
        }
        _ => 0,
    }
}

const DIFF_RENDER_TIMER: usize = 1;
const REFERENCE_RENDER_TIMER: usize = 2;

pub struct FormattedDiff {
    chunks: Vec<Vec<u8>>,
    split: SplitDiff,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DocumentKind {
    WorkingPatch,
    RevisionPatch,
    File,
}

impl FormattedDiff {
    pub fn new(text: &str) -> Self {
        Self::format(text, DocumentKind::WorkingPatch)
    }
    pub fn historical(text: &str, file: bool) -> Self {
        Self::format(
            text,
            if file {
                DocumentKind::File
            }
            else {
                DocumentKind::RevisionPatch
            },
        )
    }
    fn format(text: &str, kind: DocumentKind) -> Self {
        const HEADER: &str = r"{\rtf1\ansi\deff0{\fonttbl{\f0 Consolas;}}{\colortbl;\red220\green222\blue225;\red161\green218\blue166;\red235\green158\blue156;\red129\green182\blue219;\red52\green88\blue59;\red93\green56\blue57;\red147\green149\blue154;}\f0\fs19 ";
        let mut chunks = Vec::new();
        let mut rtf = String::from(HEADER);
        let mut numbers = None;
        let has_hunks =
            kind == DocumentKind::RevisionPatch && text.lines().any(|line| line.starts_with("@@ "));
        for line in text.lines() {
            let marker = line.as_bytes().first();
            let color = match (kind, marker) {
                (DocumentKind::File, _) => 1,
                (_, Some(b'+')) => 2,
                (_, Some(b'-')) => 3,
                (_, Some(b'@')) => 4,
                _ => 1,
            };
            let mut background = 0;
            if has_hunks {
                if let Some(header) = line.strip_prefix("@@ ") {
                    numbers = Some(crate::ui::diff::hunk_start(header));
                    rtf.push_str(r"\highlight0\cf7               ");
                }
                else if let Some((old, new)) = &mut numbers {
                    rtf.push_str(r"\highlight0\cf7 ");
                    match marker {
                        Some(b'-') => {
                            let _ = write!(rtf, "{old:>5}        ");
                            *old += 1;
                            background = 6;
                        }
                        Some(b'+') => {
                            let _ = write!(rtf, "       {new:>5} ");
                            *new += 1;
                            background = 5;
                        }
                        Some(b' ') => {
                            let _ = write!(rtf, "{old:>5}  {new:>5} ");
                            *old += 1;
                            *new += 1;
                        }
                        _ => rtf.push_str("             "),
                    }
                }
                else {
                    continue;
                }
            }
            let _ = write!(rtf, "\\highlight{background}\\cf{color} ");
            for character in line.chars() {
                if rtf.len() >= 16 * 1024 {
                    rtf.push_str("}\0");
                    chunks.push(rtf.into_bytes());
                    rtf = String::from(HEADER);
                    let _ = write!(rtf, "\\highlight{background}\\cf{color} ");
                }
                match character {
                    '\t' => rtf.push_str(r"\tab "),
                    '\\' | '{' | '}' => {
                        rtf.push('\\');
                        rtf.push(character);
                    }
                    ' '..='~' => rtf.push(character),
                    _ => {
                        for unit in character.encode_utf16(&mut [0; 2]) {
                            let _ = write!(rtf, "\\u{}?", *unit as i16);
                        }
                    }
                }
            }
            rtf.push_str(r"\par ");
            if rtf.len() >= 16 * 1024 {
                rtf.push_str("}\0");
                chunks.push(rtf.into_bytes());
                rtf = String::from(HEADER);
            }
        }
        if rtf.len() != HEADER.len() || chunks.is_empty() {
            rtf.push_str("}\0");
            chunks.push(rtf.into_bytes());
        }
        Self {
            chunks,
            split: if kind == DocumentKind::File {
                SplitDiff::default()
            }
            else {
                SplitDiff::parse(text)
            },
        }
    }
}

pub struct Window {
    handle: HWND,
    surface: Box<RefCell<Surface>>,
    selected_list: Cell<i32>,
    ref_history: Option<Arc<crate::vcs::history::History>>,
    ref_filter: String,
    reference_groups: [isize; 4],
    pending_references: usize,
    selected_reference: Option<String>,
    refs_initialized: bool,
    summary_key: Option<(usize, usize)>,

    displayed_diff: Option<Arc<FormattedDiff>>,
    next_diff_chunk: usize,
}

impl Window {
    pub fn create() -> Result<Self, String> {
        unsafe {
            let init = INITCOMMONCONTROLSEX {
                dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_LISTVIEW_CLASSES
                    | ICC_STANDARD_CLASSES
                    | ICC_BAR_CLASSES
                    | ICC_TREEVIEW_CLASSES,
            };
            InitCommonControlsEx(&init);
            if LoadLibraryW(w!("Msftedit.dll")).is_null() {
                return Err("Windows Rich Edit is unavailable.".into());
            }
            let handle = CreateDialogParamW(
                GetModuleHandleW(null()),
                100 as *const u16,
                null_mut(),
                Some(main_proc),
                0,
            );
            if handle.is_null() {
                return Err(format!(
                    "Could not open the main window. {}",
                    std::io::Error::last_os_error()
                ));
            }
            splash::show(handle);
            let surface = Box::new(RefCell::new(Surface::new(handle)));
            SetWindowLongPtrW(
                handle,
                GWLP_USERDATA,
                (&*surface as *const RefCell<Surface>) as isize,
            );
            let window = Self {
                handle,
                surface,
                selected_list: Cell::new(CHANGES),
                ref_history: None,
                ref_filter: String::new(),
                reference_groups: [0; 4],
                pending_references: 0,
                selected_reference: None,
                refs_initialized: false,
                summary_key: None,
                displayed_diff: None,
                next_diff_chunk: 0,
            };
            window.configure();
            let mut monitor: MONITORINFO = zeroed();
            monitor.cbSize = size_of::<MONITORINFO>() as u32;
            let mut bounds: RECT = zeroed();
            if GetMonitorInfoW(
                MonitorFromWindow(handle, MONITOR_DEFAULTTONEAREST),
                &mut monitor,
            ) != 0
                && GetWindowRect(handle, &mut bounds) != 0
            {
                let area = monitor.rcWork;
                let width = (bounds.right - bounds.left).min(area.right - area.left);
                let height = (bounds.bottom - bounds.top).min(area.bottom - area.top);
                SetWindowPos(
                    handle,
                    null_mut(),
                    bounds.left.clamp(area.left, area.right - width),
                    bounds.top.clamp(area.top, area.bottom - height),
                    width,
                    height,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            window.layout();
            Ok(window)
        }
    }

    pub fn show(&self) {
        unsafe {
            ShowWindow(self.handle, SW_SHOW);
        }
    }
    pub fn waker(&self) -> impl FnOnce() + Send + 'static {
        let address = self.handle as usize;
        move || unsafe {
            PostMessageW(address as HWND, WM_APP, 0, 0);
        }
    }
    fn control(&self, id: i32) -> HWND {
        unsafe { GetDlgItem(self.handle, id) }
    }
    fn send(&self, id: i32, message: u32, parameter: usize, data: isize) -> isize {
        unsafe { SendMessageW(self.control(id), message, parameter, data) }
    }
    pub fn text(&self, id: i32) -> String {
        handle_text(self.control(id))
    }
    pub fn set_text(&self, id: i32, text: &str) {
        unsafe {
            SetWindowTextW(self.control(id), wide(text).as_ptr());
        }
    }
    pub fn enable(&self, id: i32, enabled: bool) {
        unsafe {
            EnableWindow(self.control(id), enabled as i32);
        }
    }
    pub fn visible(&self, id: i32, visible: bool) {
        unsafe {
            let control = self.control(id);
            if (GetWindowLongW(control, GWL_STYLE) as u32 & WS_VISIBLE != 0) != visible {
                ShowWindow(
                    control,
                    if visible {
                        SW_SHOWNA
                    }
                    else {
                        SW_HIDE
                    },
                );
            }
        }
    }
    pub fn menu_enabled(&self, id: i32, enabled: bool) {
        unsafe {
            EnableMenuItem(
                GetMenu(self.handle),
                id as u32,
                if enabled {
                    MF_ENABLED
                }
                else {
                    MF_GRAYED
                },
            );
        }
    }
    pub fn command_enabled(&self, id: i32) -> bool {
        unsafe {
            if id == FILE_OPEN {
                return IsWindowEnabled(self.control(REVISION_FILES)) != 0;
            }
            if id >= NEW_WORKSPACE {
                let state = GetMenuState(GetMenu(self.handle), id as u32, MF_BYCOMMAND);
                return state & (MF_DISABLED | MF_GRAYED) == 0;
            }
            IsWindowEnabled(self.control(id)) != 0 && IsWindowVisible(self.control(id)) != 0
        }
    }

    pub fn status(&self, text: &str) {
        self.send(STATUS, SB_SETTEXTW, 0, wide(text).as_ptr() as isize);
    }

    fn browse_folder(owner: HWND) -> Option<PathBuf> {
        unsafe {
            let mut options: BROWSEINFOW = zeroed();
            options.hwndOwner = owner;
            options.lpszTitle = w!("Choose a local Git repository or SVN working copy");
            options.ulFlags = BIF_RETURNONLYFSDIRS | (BIF_NEWDIALOGSTYLE | BIF_EDITBOX);
            let item = SHBrowseForFolderW(&options);
            if item.is_null() {
                return None;
            }
            let mut path = vec![0u16; 32768];
            let success = SHGetPathFromIDListEx(item, path.as_mut_ptr(), path.len() as u32, 0);
            CoTaskMemFree(item.cast());
            if success == 0 {
                return None;
            }
            Some(PathBuf::from(OsString::from_wide(
                &path[..path.iter().position(|&value| value == 0)?],
            )))
        }
    }

    pub fn items(&self, id: i32, labels: impl Iterator<Item = String>, active: Option<usize>) {
        let labels: Vec<_> = labels.collect();
        if id == REPOSITORIES {
            self.surface.borrow_mut().repo_names.clone_from(&labels);
        }
        else {
            self.surface.borrow_mut().workspaces.clone_from(&labels);
        }
        let (reset, add, select) = if id == WORKSPACE {
            (CB_RESETCONTENT, CB_ADDSTRING, CB_SETCURSEL)
        }
        else {
            (LB_RESETCONTENT, LB_ADDSTRING, LB_SETCURSEL)
        };
        self.send(id, reset, 0, 0);
        for label in labels {
            self.send(id, add, 0, wide(&label).as_ptr() as isize);
        }
        if let Some(index) = active {
            self.send(id, select, index, 0);
        }
    }
    pub fn index(&self, id: i32) -> Option<usize> {
        usize::try_from(self.send(
            id,
            if id == WORKSPACE {
                CB_GETCURSEL
            }
            else {
                LB_GETCURSEL
            },
            0,
            0,
        ))
        .ok()
    }

    pub fn show_snapshot(&mut self, snapshot: Option<Arc<Snapshot>>, selection: &[usize]) {
        let mut selected_rows = [Vec::new(), Vec::new()];
        let mut counts = [0; 2];
        if let Some(snapshot) = &snapshot {
            counts = [snapshot.groups[0].len(), snapshot.groups[1].len()];
            for &index in selection {
                let group = usize::from(snapshot.changes[index].area == Area::Staged);
                if let Ok(row) = snapshot.groups[group].binary_search(&index) {
                    selected_rows[group].push(row);
                }
            }
        }
        self.surface.borrow_mut().snapshot = snapshot;
        self.selected_list.set(if selected_rows[1].is_empty() {
            CHANGES
        }
        else {
            STAGED
        });
        for (group, id) in [CHANGES, STAGED].into_iter().enumerate() {
            self.set_rows(id, counts[group], &selected_rows[group]);
        }
    }

    fn set_rows(&self, id: i32, count: usize, selection: &[usize]) {
        let visible =
            unsafe { GetWindowLongW(self.control(id), GWL_STYLE) as u32 & WS_VISIBLE != 0 };
        if visible {
            self.send(id, WM_SETREDRAW, 0, 0);
        }
        self.send(id, LVM_SETITEMCOUNT, count, 0);
        let mut state: LVITEMW = unsafe { zeroed() };
        state.stateMask = LVIS_SELECTED | LVIS_FOCUSED;
        self.send(
            id,
            LVM_SETITEMSTATE,
            usize::MAX,
            &state as *const _ as isize,
        );
        state.stateMask = LVIS_SELECTED;
        state.state = LVIS_SELECTED;
        if count > 1 && selection.len() == count && matches!(id, CHANGES | STAGED) {
            self.send(
                id,
                LVM_SETITEMSTATE,
                usize::MAX,
                &state as *const _ as isize,
            );
        }
        else {
            for &row in selection {
                self.send(id, LVM_SETITEMSTATE, row, &state as *const _ as isize);
            }
        }
        if let Some(&first) = selection.first() {
            state.state = LVIS_FOCUSED;
            state.stateMask = LVIS_FOCUSED;
            self.send(id, LVM_SETITEMSTATE, first, &state as *const _ as isize);
            self.send(id, LVM_ENSUREVISIBLE, first, 0);
        }
        if visible {
            self.send(id, WM_SETREDRAW, 1, 0);
            unsafe {
                InvalidateRect(self.control(id), null(), 0);
            }
        }
    }

    pub fn selection_changed(&self, id: i32) {
        if self.send(id, LVM_GETSELECTEDCOUNT, 0, 0) > 0 && self.selected_list.replace(id) != id {
            let other = if id == CHANGES {
                STAGED
            }
            else {
                CHANGES
            };
            let state = LVITEMW {
                stateMask: LVIS_SELECTED | LVIS_FOCUSED,
                ..unsafe { zeroed() }
            };
            self.send(
                other,
                LVM_SETITEMSTATE,
                usize::MAX,
                &state as *const _ as isize,
            );
        }
    }

    pub fn select_all_changes(&self) {
        let focused = unsafe { GetFocus() };
        let list = [CHANGES, STAGED]
            .into_iter()
            .find(|id| self.control(*id) == focused)
            .unwrap_or(self.selected_list.get());
        let state = LVITEMW {
            stateMask: LVIS_SELECTED,
            state: LVIS_SELECTED,
            ..unsafe { zeroed() }
        };
        self.send(
            list,
            LVM_SETITEMSTATE,
            usize::MAX,
            &state as *const _ as isize,
        );
        self.selection_changed(list);
    }

    fn selected_rows(&self, id: i32) -> Vec<usize> {
        let count = self.send(id, LVM_GETSELECTEDCOUNT, 0, 0) as usize;
        if count == self.send(id, LVM_GETITEMCOUNT, 0, 0) as usize {
            return (0..count).collect();
        }
        let mut result = Vec::with_capacity(count);
        let mut last = -1;
        loop {
            last = self.send(id, LVM_GETNEXTITEM, last as usize, LVNI_SELECTED as isize);
            if last < 0 {
                break;
            }
            result.push(last as usize);
        }
        result
    }

    pub fn selected(&self) -> Vec<usize> {
        let id = self.selected_list.get();
        let surface = self.surface.borrow();
        let Some(snapshot) = &surface.snapshot else {
            return Vec::new();
        };
        self.selected_rows(id)
            .into_iter()
            .filter_map(|row| snapshot.groups[(id == STAGED) as usize].get(row).copied())
            .collect()
    }

    pub fn preview(&mut self, text: &str) {
        if self.rendering_diff() {
            unsafe {
                KillTimer(self.handle, DIFF_RENDER_TIMER);
            }
        }
        self.displayed_diff = None;
        self.next_diff_chunk = 0;
        {
            let mut data = self.surface.borrow_mut();
            data.diff = None;
            data.message = text.to_owned();
        }
        for id in [SPLIT_OLD, SPLIT_NEW] {
            self.set_rows(id, usize::from(!text.is_empty()), &[]);
        }
        self.set_text(DIFF, text);
    }

    pub fn show_diff(&mut self, document: Arc<FormattedDiff>) {
        if self
            .displayed_diff
            .as_ref()
            .is_some_and(|shown| Arc::ptr_eq(shown, &document))
        {
            return;
        }
        let split = self.surface.borrow().split();
        self.surface.borrow_mut().diff = Some(document.clone());
        for (side, id) in [SPLIT_OLD, SPLIT_NEW].into_iter().enumerate() {
            self.send(
                id,
                LVM_SETCOLUMNWIDTH,
                0,
                workspace::units(
                    self.handle,
                    (document.split.widths[side].min(30000) as i32) * 8 + 80,
                ) as isize,
            );
            self.set_rows(id, document.split.rows.len(), &[]);
            if !document.split.rows.is_empty() {
                self.send(id, LVM_ENSUREVISIBLE, 0, 0);
            }
        }
        self.displayed_diff = Some(document);
        if split {
            self.next_diff_chunk = self.displayed_diff.as_ref().unwrap().chunks.len();
            unsafe {
                KillTimer(self.handle, DIFF_RENDER_TIMER);
            }
            return;
        }
        self.next_diff_chunk = 0;
        // A whole-document RTF import drops its final paragraph break. Append every chunk the same way.
        self.set_text(DIFF, "");
        self.render_diff_batch();
        if self.rendering_diff() {
            unsafe {
                SetTimer(self.handle, DIFF_RENDER_TIMER, 10, None);
            }
        }
    }

    pub fn rendering_diff(&self) -> bool {
        self.displayed_diff
            .as_ref()
            .is_some_and(|document| self.next_diff_chunk < document.chunks.len())
    }

    pub fn render_diff_batch(&mut self) {
        const EM_EXGETSEL: u32 = WM_USER + 52;
        const EM_EXSETSEL: u32 = WM_USER + 55;
        const EM_SETTEXTEX: u32 = WM_USER + 97;
        const EM_GETSCROLLPOS: u32 = WM_USER + 221;
        const EM_SETSCROLLPOS: u32 = WM_USER + 222;
        const ST_SELECTION: u32 = 2;
        let Some(document) = &self.displayed_diff else {
            return;
        };
        if self.next_diff_chunk >= document.chunks.len() {
            return;
        }
        let deadline = Instant::now() + Duration::from_millis(4);
        let mut selection = [0i32; 2];
        let mut scroll: POINT = unsafe { zeroed() };
        let mut first_visible_line = 0;
        if self.next_diff_chunk != 0 {
            self.send(DIFF, EM_EXGETSEL, 0, selection.as_mut_ptr() as isize);
            self.send(DIFF, EM_GETSCROLLPOS, 0, &mut scroll as *mut _ as isize);
            first_visible_line = self.send(DIFF, EM_GETFIRSTVISIBLELINE, 0, 0);
        }
        self.send(DIFF, WM_SETREDRAW, 0, 0);
        self.send(DIFF, EM_SETREADONLY, 0, 0);
        while let Some(chunk) = document.chunks.get(self.next_diff_chunk) {
            let end = [i32::MAX; 2];
            self.send(DIFF, EM_EXSETSEL, 0, end.as_ptr() as isize);
            let options = [ST_SELECTION, 0];
            self.send(
                DIFF,
                EM_SETTEXTEX,
                options.as_ptr() as usize,
                chunk.as_ptr() as isize,
            );
            self.next_diff_chunk += 1;
            if Instant::now() >= deadline {
                break;
            }
        }
        self.send(DIFF, EM_SETREADONLY, 1, 0);
        self.send(DIFF, EM_EXSETSEL, 0, selection.as_ptr() as isize);
        self.send(DIFF, EM_SETSCROLLPOS, 0, &scroll as *const _ as isize);
        let line_offset = first_visible_line - self.send(DIFF, EM_GETFIRSTVISIBLELINE, 0, 0);
        if line_offset != 0 {
            self.send(DIFF, EM_LINESCROLL, 0, line_offset);
        }
        self.send(DIFF, WM_SETREDRAW, 1, 0);
        unsafe {
            InvalidateRect(self.control(DIFF), null(), 0);
            if self.next_diff_chunk == document.chunks.len() {
                KillTimer(self.handle, DIFF_RENDER_TIMER);
            }
        }
    }

    pub fn next_event(&self) -> Option<Event> {
        loop {
            if let Some(event) = EVENTS.with_borrow_mut(|events| events.pop_front()) {
                return Some(event);
            }
            unsafe {
                let mut message: MSG = zeroed();
                if GetMessageW(&mut message, null_mut(), 0, 0) <= 0 {
                    return None;
                }
                splash::dismiss_on_owner_click(self.handle, &message);
                if message.message == WM_KEYDOWN {
                    let control = GetKeyState(VK_CONTROL as i32) < 0;
                    match message.wParam as u16 {
                        VK_RETURN if GetFocus() == self.control(REVISION_FILES) => {
                            return Some(Event::Command(FILE_OPEN))
                        }
                        VK_F5 => return Some(Event::Command(REFRESH)),
                        VK_RETURN if control => return Some(Event::Command(COMMIT)),
                        0x4F if control => return Some(Event::Command(ADD_REPO)),
                        0x41 if control
                            && [self.control(CHANGES), self.control(STAGED)]
                                .contains(&GetFocus()) =>
                        {
                            return Some(Event::Command(SELECT_ALL_CHANGES))
                        }
                        _ => {}
                    }
                }
                if IsDialogMessageW(self.handle, &message) == 0 {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.handle);
        }
    }
}

struct Editor<'a> {
    title: &'a str,
    description: Option<&'a str>,
    initial: &'a str,
    result: Option<String>,
}

unsafe extern "system" fn editor_proc(
    window: HWND,
    message: u32,
    parameter: WPARAM,
    data: LPARAM,
) -> isize {
    match message {
        WM_INITDIALOG => {
            workspace::dark_title(window);
            SetWindowLongPtrW(window, GWLP_USERDATA, data);
            let fields = &*(data as *const Editor);
            SetWindowTextW(window, wide(fields.title).as_ptr());
            SetDlgItemTextW(window, 301, wide(fields.initial).as_ptr());
            if let Some(description) = fields.description {
                SetDlgItemTextW(window, 303, wide(description).as_ptr());
            }
            1
        }
        WM_CLOSE => {
            EndDialog(window, IDCANCEL as isize);
            1
        }
        WM_COMMAND => {
            match (parameter & 0xffff) as i32 {
                IDOK => {
                    let fields = &mut *(GetWindowLongPtrW(window, GWLP_USERDATA) as *mut Editor);
                    let value = handle_text(GetDlgItem(window, 301));
                    if fields.description.is_none() && value.trim().is_empty() {
                        alert(
                            window,
                            if GetDlgItem(window, 304).is_null() {
                                "Enter a workspace name."
                            }
                            else {
                                "Enter a repository folder."
                            },
                        );
                        return 1;
                    }
                    fields.result = Some(value);
                    EndDialog(window, IDOK as isize);
                }
                IDCANCEL => {
                    EndDialog(window, IDCANCEL as isize);
                }
                304 => {
                    if let Some(path) = Window::browse_folder(window) {
                        SetDlgItemTextW(window, 301, wide(&path.to_string_lossy()).as_ptr());
                    }
                }
                302 => {
                    let mut path = vec![0u16; 32768];
                    let mut options: OPENFILENAMEW = zeroed();
                    options.lStructSize = size_of::<OPENFILENAMEW>() as u32;
                    options.hwndOwner = window;
                    options.lpstrFile = path.as_mut_ptr();
                    options.nMaxFile = path.len() as u32;
                    options.lpstrTitle = w!("Choose a private key");
                    options.Flags = OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER;
                    if GetOpenFileNameW(&mut options) != 0 {
                        let end = path
                            .iter()
                            .position(|&unit| unit == 0)
                            .unwrap_or(path.len());
                        let mut text = handle_text(GetDlgItem(window, 301));
                        if !text.is_empty() && !text.ends_with('\n') {
                            text.push_str("\r\n");
                        }
                        text.push_str(&String::from_utf16_lossy(&path[..end]));
                        SetDlgItemTextW(window, 301, wide(&text).as_ptr());
                    }
                }
                _ => return 0,
            }
            1
        }
        _ => 0,
    }
}

pub fn ask(prompt: Prompt) -> Result<Option<String>, String> {
    let result = unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) };
    if result < 0 {
        return Err(format!(
            "Windows shell initialization failed ({result:#x})."
        ));
    }
    let answer = match prompt {
        Prompt::Confirm(text) => {
            let yes = unsafe {
                MessageBoxW(
                    null_mut(),
                    wide(&text).as_ptr(),
                    w!("RepoMan"),
                    MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
                ) == IDYES
            };
            Ok(yes.then(String::new))
        }
        Prompt::Details(text) => {
            unsafe {
                MessageBoxW(
                    null_mut(),
                    wide(&text).as_ptr(),
                    w!("RepoMan activity"),
                    MB_OK | MB_ICONINFORMATION,
                );
            }
            Ok(None)
        }
        prompt => {
            let (template, title, description, initial) = match prompt {
                Prompt::Folder => (
                    122,
                    String::from("Add local repository"),
                    None,
                    String::new(),
                ),
                Prompt::Input {
                    title,
                    description,
                    initial,
                } => (
                    if description.is_some() {
                        121
                    }
                    else {
                        120
                    },
                    title,
                    description,
                    initial,
                ),
                _ => unreachable!(),
            };
            let mut fields = Editor {
                title: &title,
                description: description.as_deref(),
                initial: &initial,
                result: None,
            };
            let result = unsafe {
                DialogBoxParamW(
                    GetModuleHandleW(null()),
                    template as *const u16,
                    null_mut(),
                    Some(editor_proc),
                    &mut fields as *mut _ as isize,
                )
            };
            if result == -1 {
                Err(std::io::Error::last_os_error().to_string())
            }
            else {
                Ok(fields.result)
            }
        }
    };
    unsafe {
        CoUninitialize();
    }
    answer
}

pub fn run() {
    let result = unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) };
    if result < 0 {
        alert(
            null_mut(),
            &format!("Windows shell initialization failed ({result:#x})."),
        );
        return;
    }
    let open = || -> Result<(), String> {
        let directory = std::env::var_os("APPDATA")
            .ok_or("Windows did not provide an application data folder.")?;
        super::desktop::run(Window::create()?, PathBuf::from(directory).join("RepoMan"));
        Ok(())
    };
    if let Err(message) = open() {
        alert(null_mut(), &message);
    }
    unsafe {
        CoUninitialize();
    }
}

#[path = "dialog.rs"]
mod dialog;
#[path = "unlock.rs"]
mod unlock;
#[path = "drawing.rs"]
mod drawing;
#[path = "fonts.rs"]
mod fonts;
pub use fonts::choose_font;
#[path = "menu.rs"]
mod menu;
#[path = "context.rs"]
mod context;
pub use context::{copy_text, open_path};
pub use conflict_view::conflict_pick;
#[path = "palette.rs"]
mod palette;
#[path = "placement.rs"]
mod placement;
#[path = "splash.rs"]
mod splash;
#[path = "patch.rs"]
mod patch;
mod filter_box;
mod diff_copy;
mod conflict_view;
#[path = "workspace.rs"]
mod workspace;
use super::controls::*;
use super::controls::{SORT_DESCENDING, VIEW_LIST};
use crate::settings::{FileListOptions, FileSort};
use crate::ui::working_files::{filename, WorkingFiles};
use crate::settings::{Appearance, ColorScheme, FontChoice, PaneDividers, SavedWindow, SessionLayout};
use crate::ui::browser::{Browser, Inspector, Page};
use crate::ui::conflicts::{ConflictBlock, LineRole};
use crate::ui::diff::{Hunks, SplitDiff};
use crate::vcs::history::HistoryOptions;
use crate::vcs::{branches::{BranchOptions, MergeKind, MERGE_KINDS}, Action, Area, ProviderKind, RemoteCheckout};
use drawing::*;
use palette::*;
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
use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CLOAK};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Com::*;
use windows_sys::Win32::System::LibraryLoader::*;
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    static EVENTS: RefCell<VecDeque<Event>> = const { RefCell::new(VecDeque::new()) };
    static SYNCING_REFERENCE_LIST: Cell<bool> = const { Cell::new(false) };
}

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
            (Event::Resize, Some(Event::Resize)) | (Event::DiffPointer, Some(Event::DiffPointer))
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
        dialog::message_box(
            owner,
            message,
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
        WM_CONTEXTMENU => {
            let control = GetDlgCtrlID(parameter as HWND);
            if matches!(control, CHANGES | STAGED | REFS | HISTORY_LIST | DIFF | SPLIT_OLD | SPLIT_NEW) {
                let point = (data != -1).then_some((data as i16 as i32, (data >> 16) as i16 as i32));
                queue(window, Event::Context { control, point, shortcut: None });
                return 1;
            }
            0
        }
        WM_CLOSE => {
            queue(window, Event::Close);
            1
        }
        WM_SIZE => {
            match parameter as u32 {
                SIZE_MAXIMIZED => {
                    SetPropW(window, placement::MAXIMIZED_PROPERTY, window);
                }
                SIZE_RESTORED => {
                    RemovePropW(window, placement::MAXIMIZED_PROPERTY);
                }
                _ => {}
            }
            queue(window, Event::Resize);
            0
        }
        WM_NCDESTROY => {
            RemovePropW(window, placement::MAXIMIZED_PROPERTY);
            0
        }
        WM_WINDOWPOSCHANGED if data != 0 => {
            let position = &*(data as *const WINDOWPOS);
            if position.flags & (SWP_NOMOVE | SWP_NOSIZE) != (SWP_NOMOVE | SWP_NOSIZE) {
                splash::center_on_owner(window);
                schedule_layout_snapshot(window);
            }
            0
        }
        WM_TIMER if parameter == SESSION_LAYOUT_TIMER => {
            KillTimer(window, SESSION_LAYOUT_TIMER);
            queue(window, Event::SessionLayoutChanged);
            1
        }
        WM_TIMER if parameter == REVEAL_TIMER => {
            reveal(window);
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
        WM_ACTIVATEAPP if parameter != 0 && !thread_belongs_to_this_process(data as u32) => {
            queue(window, Event::ReturnedToApp);
            0
        }
        WM_GETMINMAXINFO => {
            let minimum = &mut *(data as *mut MINMAXINFO);
            if let Some(size) = placement::minimum_window_size(window) {
                minimum.ptMinTrackSize = size;
            }
            1
        }
        WM_COMMAND => {
            let id = (parameter & 0xffff) as i32;
            let notification = (parameter >> 16) as u32;
            let relevant = match id {
                WORKSPACE => notification == CBN_SELCHANGE,
                REPOSITORIES => notification == LBN_SELCHANGE,
                MESSAGE | DESCRIPTION | REF_FILTER | FILE_FILTER | HISTORY_SEARCH => notification == EN_CHANGE,
                IDCANCEL | IDOK => false,
                _ => notification == BN_CLICKED,
            };
            if relevant {
                let floating_diff_button = data != 0
                    && matches!(ContextCommand::from_id(id), Some(ContextCommand::PrimaryLines | ContextCommand::DiscardLines
                        | ContextCommand::TakeOurs | ContextCommand::TakeTheirs | ContextCommand::TakeBoth));
                if let Some(surface) = surface(window).filter(|_| floating_diff_button) {
                    let mut surface = surface.borrow_mut();
                    surface.menu_patch_target = None;
                    surface.menu_conflict_block = None;
                }
                queue(window, Event::Command(id));
            }
            1
        }
        WM_ERASEBKGND if surface(window).is_some() => 1,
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
                if let Some(surface) = surface(window) {
                    if let Some(entry) = surface.borrow().menu_items.get(item.itemData) {
                        entry.measure(item);
                        return 1;
                    }
                }
                return 0;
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
                    if let Some(entry) = surface.menu_items.get(item.itemData) {
                        entry.draw(window, surface.fonts.normal, item);
                    }
                }
                else {
                    draw_control(item, &surface);
                }
                return 1;
            }
            0
        }
        WM_MENUCHAR => {
            if let Some(surface) = surface(window) {
                if let Some(result) = menu::mnemonic_result(
                    data as HMENU, parameter as u16, &surface.borrow().menu_items,
                ) {
                    SetWindowLongPtrW(window, 0, result);
                    return 1;
                }
            }
            0
        }
        WM_NOTIFY if data != 0 => {
            let header = &*(data as *const NMHDR);
            let id = header.idFrom as i32;
            if id == STATUS && header.code == NM_CLICK {
                queue(window, Event::Command(STATUS));
            }
            if matches!(
                id,
                CHANGES | STAGED | HISTORY_LIST | REVISION_FILES | SPLIT_OLD | SPLIT_NEW | REFS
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
                    LVN_ITEMCHANGED if id == REFS && !SYNCING_REFERENCE_LIST.get() => {
                        let change = &*(data as *const NMLISTVIEW);
                        if change.uNewState & LVIS_SELECTED != 0 && change.uOldState & LVIS_SELECTED == 0 {
                            queue(window, Event::Command(REFS));
                        }
                    }
                    NM_CLICK if id == REFS => {
                        let hit = &*(data as *const NMITEMACTIVATE);
                        if hit.iItem >= 0 {
                            queue(window, Event::ToggleReferenceGroup { row: hit.iItem as usize, expand: None });
                        }
                    }
                    NM_DBLCLK if id == REVISION_FILES => {
                        queue(window, Event::Command(FILE_OPEN));
                    }
                    NM_CLICK | NM_DBLCLK if matches!(id, CHANGES | STAGED) => {
                        let hit = &*(data as *const NMITEMACTIVATE);
                        if let Some(surface) = surface(window) {
                            let surface = surface.borrow();
                            let group = usize::from(id == STAGED);
                            let row = hit.iItem as usize;
                            if let Some(entry) = surface.snapshot.as_ref().and_then(|files| files.rows[group].get(row)) {
                                let mut bounds: RECT = zeroed();
                                SendMessageW(header.hwndFrom, LVM_GETITEMRECT, row, &mut bounds as *mut _ as isize);
                                let caret = bounds.left + workspace::units(window, 7) + workspace::units(window, 14) * entry.depth.min(40) as i32;
                                let on_caret = (caret - 2..caret + workspace::units(window, 13)).contains(&hit.ptAction.x);
                                if (header.code == NM_CLICK) == on_caret {
                                    if let Some(event) = surface.folder_event(group, row, None) {
                                        queue(window, event);
                                    }
                                }
                            }
                        }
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
const SESSION_LAYOUT_TIMER: usize = 3;
const REVEAL_TIMER: usize = 4;

unsafe fn set_cloaked(window: HWND, cloaked: bool) {
    let value: BOOL = cloaked as BOOL;
    DwmSetWindowAttribute(window, DWMWA_CLOAK as u32, (&value as *const BOOL).cast(), size_of::<BOOL>() as u32);
}

// Child controls paint late while startup work runs, so a visible window would show its
// blank white surface. The window stays cloaked until every control has painted once.
unsafe fn reveal(window: HWND) {
    KillTimer(window, REVEAL_TIMER);
    RedrawWindow(window, null(), null_mut(), RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN | RDW_UPDATENOW);
    set_cloaked(window, false);
}

unsafe fn schedule_layout_snapshot(window: HWND) {
    SetTimer(window, SESSION_LAYOUT_TIMER, 350, None);
}

#[derive(PartialEq, Eq)]
pub struct FormattedDiff {
    // Chunks contain indexed RTF runs. The active colors and fonts are attached when displayed.
    chunks: Vec<Vec<u8>>,
    split: SplitDiff,
    hunks: Option<Hunks>,
    text: String,
    first_displayed_line: usize,
    numbered: bool,
    plain: bool,
    conflicts: Vec<ConflictBlock>,
}

const NUMBER_GUTTER: usize = 13;
const HUNK_GUTTER: usize = 14;

fn font_table(appearance: &Appearance) -> String {
    let family = |font: &FontChoice| workspace::rtf_text(&font.family).replace(';', r"\u59?");
    format!(r"{{\fonttbl{{\f0 {};}}{{\f1 {};}}}}", family(&appearance.interface_font), family(&appearance.diff_font))
}

fn diff_header(appearance: &Appearance) -> String {
    let colors = palette();
    format!(
        r"{{\rtf1\ansi\deff1{}{}\f1\fs{} ",
        font_table(appearance),
        rtf_color_table(&[colors.ink, colors.added_ink, colors.removed_ink, colors.accent,
            colors.added_line, colors.removed_line, colors.muted, colors.inactive_selection]),
        appearance.diff_font.points * 2
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DocumentKind {
    WorkingPatch,
    RevisionPatch,
    File,
    Conflict,
}

impl FormattedDiff {
    pub fn new(text: &str) -> Self {
        Self::format(text, DocumentKind::WorkingPatch)
    }
    pub fn conflict(text: &str) -> Self {
        Self::format(text, DocumentKind::Conflict)
    }
    pub fn is_conflict(&self) -> bool {
        !self.conflicts.is_empty()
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
        let mut chunks = Vec::new();
        let mut rtf = String::new();
        let mut numbers = None;
        let has_hunks =
            kind == DocumentKind::RevisionPatch && text.lines().any(|line| line.starts_with("@@ "));
        let conflicts = if kind == DocumentKind::Conflict {
            crate::ui::conflicts::parse(text.lines())
        }
        else {
            Vec::new()
        };
        let roles = crate::ui::conflicts::line_roles(text.lines().count(), &conflicts);
        for (line, role) in text.lines().zip(&roles) {
            let marker = line.as_bytes().first();
            let (color, mut background) = match (kind, marker, role) {
                (DocumentKind::Conflict, _, LineRole::Marker) => (4, 0),
                (DocumentKind::Conflict, _, LineRole::Ours) => (1, 5),
                (DocumentKind::Conflict, _, LineRole::Base) => (7, 0),
                (DocumentKind::Conflict, _, LineRole::Theirs) => (1, 8),
                (DocumentKind::File | DocumentKind::Conflict, ..) => (1, 0),
                (_, Some(b'+'), _) => (2, 0),
                (_, Some(b'-'), _) => (3, 0),
                (_, Some(b'@'), _) => (4, 0),
                _ => (1, 0),
            };
            if has_hunks {
                if let Some(header) = line.strip_prefix("@@ ") {
                    numbers = Some(crate::ui::diff::hunk_start(header));
                    let _ = write!(rtf, "\\highlight0\\cf7 {:1$}", "", HUNK_GUTTER);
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
                        _ => {
                        let _ = write!(rtf, "{:1$}", "", NUMBER_GUTTER);
                    }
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
                    rtf = String::new();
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
                rtf = String::new();
            }
        }
        if !rtf.is_empty() || chunks.is_empty() {
            rtf.push_str("}\0");
            chunks.push(rtf.into_bytes());
        }
        Self {
            chunks,
            split: if matches!(kind, DocumentKind::File | DocumentKind::Conflict) {
                SplitDiff::default()
            }
            else {
                SplitDiff::parse(text)
            },
            hunks: (kind == DocumentKind::WorkingPatch).then(|| Hunks::parse(text)).flatten(),
            text: text.to_owned(),
            first_displayed_line: if has_hunks {
                text.lines().position(|line| line.starts_with("@@ ")).unwrap_or(0)
            }
            else {
                0
            },
            numbered: has_hunks,
            plain: matches!(kind, DocumentKind::File | DocumentKind::Conflict)
                || !text.lines().any(|line| line.starts_with("@@") || line.starts_with("+++ ")),
            conflicts,
        }
    }

    fn content_column(&self, line_index: usize) -> usize {
        let gutter = match self.text.lines().nth(line_index) {
            Some(line) if self.numbered && line.starts_with("@@ ") => HUNK_GUTTER,
            _ if self.numbered => NUMBER_GUTTER,
            _ => 0,
        };
        gutter + usize::from(!self.plain && crate::ui::diff::is_marked_line(&self.text, line_index))
    }

    pub fn partial_patch(&self, lines: std::ops::Range<usize>, reverse: bool) -> Option<String> {
        self.hunks.as_ref()?.partial(lines, reverse)
    }
}

pub struct Window {
    handle: HWND,
    unlock_dialogs: Vec<(HWND, Box<unlock::UnlockDialog>)>,
    file_list_menu: HMENU,
    history_menu: HMENU,
    context_menu: HMENU,
    appearance: Appearance,
    diff_header: String,
    diff_chunk_buffer: Vec<u8>,
    icons: [HICON; 2],
    surface: Box<RefCell<Surface>>,
    selected_list: Cell<i32>,
    ref_filter: String,
    reference_git: bool,
    selected_reference: Option<String>,
    refs_initialized: bool,
    summary_key: Option<(usize, usize)>,

    displayed_diff: Option<Arc<FormattedDiff>>,
    patch_actions: Cell<[Option<Action>; 2]>,
    patch_target: Cell<Option<(usize, usize)>>,
    diff_menu_control: Cell<i32>,
    conflict_actions: Cell<bool>,
    conflict_block: Cell<Option<usize>>,
    next_diff_chunk: usize,
    restore_diff_position: Option<TextPosition>,
}

struct TextPosition {
    selection: [i32; 2],
    scroll: POINT,
    first_line: isize,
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
            let icons = [(ICON_SMALL, LIM_SMALL), (ICON_BIG, LIM_LARGE)].map(|(slot, metric)| {
                let mut icon = null_mut();
                if LoadIconMetric(GetModuleHandleW(null()), 1 as *const u16, metric, &mut icon) == 0 {
                    SendMessageW(handle, WM_SETICON, slot as usize, icon as isize);
                }
                icon
            });
            splash::show(handle);
            let surface = Box::new(RefCell::new(Surface::new(handle)));
            SetWindowLongPtrW(
                handle,
                GWLP_USERDATA,
                (&*surface as *const RefCell<Surface>) as isize,
            );
            let window = Self {
                handle,
                unlock_dialogs: Vec::new(),
                file_list_menu: LoadMenuW(GetModuleHandleW(null()), 11 as *const u16),
                history_menu: LoadMenuW(GetModuleHandleW(null()), 12 as *const u16),
                context_menu: CreatePopupMenu(),
                appearance: Appearance::default(),
                diff_header: diff_header(&Appearance::default()),
                diff_chunk_buffer: Vec::new(),
                icons,
                surface,
                selected_list: Cell::new(CHANGES),
                ref_filter: String::new(),
                reference_git: true,
                selected_reference: None,
                refs_initialized: false,
                summary_key: None,
                displayed_diff: None,
                patch_actions: Cell::new([None; 2]),
                patch_target: Cell::new(None),
                diff_menu_control: Cell::new(DIFF),
                conflict_actions: Cell::new(false),
                conflict_block: Cell::new(None),
                next_diff_chunk: 0,
                restore_diff_position: None,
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
            set_cloaked(self.handle, true);
            ShowWindow(self.handle, SW_SHOW);
            SetTimer(self.handle, REVEAL_TIMER, 1500, None);
        }
    }
    pub fn reveal(&self) {
        unsafe { reveal(self.handle) };
    }
    pub fn dialog_owner(&self) -> usize {
        self.handle as usize
    }
    pub fn waker(&self) -> impl Fn() + Send + Sync + 'static {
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
    pub fn show_sequence(&self, sequence: Option<(&str, bool)>) {
        if let Some((text, _)) = sequence {
            if self.text(SEQUENCE_LABEL) != text {
                self.set_text(SEQUENCE_LABEL, text);
            }
        }
        let can_skip = sequence.map(|(_, can_skip)| can_skip);
        if self.surface.borrow().sequence_can_skip == can_skip {
            return;
        }
        self.surface.borrow_mut().sequence_can_skip = can_skip;
        self.layout();
        unsafe { InvalidateRect(self.handle, null(), 0) };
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
            if let Some(slot) = [ContextCommand::PrimaryLines, ContextCommand::DiscardLines]
                .iter()
                .position(|command| *command as i32 == id)
            {
                return self.patch_actions.get()[slot].is_some();
            }
            if ContextCommand::from_id(id).and_then(conflict_view::conflict_pick).is_some() {
                return self.conflict_command_enabled();
            }
            if ContextCommand::from_id(id).is_some() {
                return GetMenuState(self.context_menu, id as u32, MF_BYCOMMAND) & (MF_DISABLED | MF_GRAYED) == 0;
            }
            if (VIEW_LIST..=SORT_DESCENDING).contains(&id) {
                return self.command_enabled(FILE_LIST_MENU);
            }
            if (SHOW_STASHES..=FIRST_PARENT).contains(&id) {
                return self.command_enabled(HISTORY_MENU);
            }
            if id == FILTER_REGEX {
                return self.command_enabled(FILE_FILTER);
            }
            if id == HISTORY_REGEX {
                return self.command_enabled(HISTORY_SEARCH);
            }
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

    fn browse_folder(owner: HWND, title: &str) -> Option<PathBuf> {
        unsafe {
            let title = wide(title);
            let mut options: BROWSEINFOW = zeroed();
            options.hwndOwner = owner;
            options.lpszTitle = title.as_ptr();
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

    pub fn shows_files(&self, files: &Arc<WorkingFiles>) -> bool {
        self.surface.borrow().snapshot.as_ref().is_some_and(|shown| Arc::ptr_eq(files, shown))
    }

    pub fn show_snapshot(&mut self, snapshot: Option<Arc<WorkingFiles>>, selection: &[usize]) {
        self.display_snapshot(snapshot, selection, true);
    }

    pub fn refresh_snapshot(&mut self, snapshot: Arc<WorkingFiles>, selection: &[usize], previous_rows: Option<&[Option<usize>]>) {
        let lists = [CHANGES, STAGED];
        let old_rows = lists.map(|id| self.top_row(id));
        let surface = self.surface.borrow();
        let Some(previous) = &surface.snapshot else {
            drop(surface);
            self.show_snapshot(Some(snapshot), selection);
            return;
        };
        let top_rows: [usize; 2] = std::array::from_fn(|group| {
            let top = old_rows[group];
            let mapped = previous.rows[group].get(top).and_then(|row| row.change).and_then(|index| {
                let index = match previous_rows {
                    Some(mapping) => mapping.get(index).copied().flatten()?,
                    None => index,
                };
                let change = snapshot.status.changes.get(index)?;
                (usize::from(change.area == Area::Staged) == group).then_some(snapshot.positions[index]).flatten()
            });
            mapped.unwrap_or(top)
        });
        drop(surface);
        self.display_snapshot(Some(snapshot), selection, false);
        for (id, top) in lists.into_iter().zip(top_rows) {
            self.restore_top_row(id, top);
        }
    }

    fn display_snapshot(&mut self, snapshot: Option<Arc<WorkingFiles>>, selection: &[usize], reveal_selection: bool) {
        let focused_group = usize::from(self.selected_list.get() == STAGED);
        let focused = self.send(self.selected_list.get(), LVM_GETNEXTITEM, usize::MAX, LVNI_FOCUSED as isize) as usize;
        let preserve_folder = selection.is_empty() && {
            let surface = self.surface.borrow();
            let previous = surface.snapshot.as_ref().and_then(|files| files.folder_at(focused_group, focused));
            previous.is_some() && previous == snapshot.as_ref().and_then(|files| files.folder_at(focused_group, focused))
        };
        let mut selected_rows = [Vec::new(), Vec::new()];
        let mut counts = [0; 2];
        let mut select_all = [false; 2];
        if let Some(snapshot) = &snapshot {
            counts = [snapshot.rows[0].len(), snapshot.rows[1].len()];
            for &index in selection {
                let group = usize::from(snapshot.status.changes[index].area == Area::Staged);
                if let Some(row) = snapshot.positions[index] {
                    selected_rows[group].push(row);
                }
            }
            for group in 0..2 {
                let selected = selected_rows[group].len();
                select_all[group] = selected > 0 && (selected == counts[group]
                    || (selected >= 256 && selected == snapshot.visible_changes[group]));
            }
        }
        if preserve_folder {
            selected_rows[focused_group].push(focused);
        }
        self.surface.borrow_mut().snapshot = snapshot;
        self.selected_list.set(if selected_rows[1].is_empty() {
            CHANGES
        }
        else {
            STAGED
        });
        for (group, id) in [CHANGES, STAGED].into_iter().enumerate() {
            self.set_row_selection(id, counts[group], &selected_rows[group], select_all[group], reveal_selection);
        }
    }

    pub fn top_row(&self, id: i32) -> usize {
        self.send(id, LVM_GETTOPINDEX, 0, 0).max(0) as usize
    }

    pub fn restore_top_row(&self, id: i32, top: usize) {
        let count = self.send(id, LVM_GETITEMCOUNT, 0, 0) as usize;
        let current = self.top_row(id);
        let top = top.min(count.saturating_sub(1));
        if count == 0 || current == top {
            return;
        }
        let mut bounds: RECT = unsafe { zeroed() };
        if self.send(id, LVM_GETITEMRECT, current, &mut bounds as *mut _ as isize) != 0 {
            let distance = (top as isize - current as isize) * (bounds.bottom - bounds.top) as isize;
            self.send(id, LVM_SCROLL, 0, distance);
        }
    }

    fn set_rows(&self, id: i32, count: usize, selection: &[usize]) {
        self.set_row_selection(id, count, selection, false, true);
    }

    fn set_row_selection(&self, id: i32, count: usize, selection: &[usize], select_all: bool, reveal_selection: bool) {
        self.send(id, LVM_SETITEMCOUNT, count, LVSICF_NOSCROLL as isize);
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
        if select_all {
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
            if reveal_selection {
                self.send(id, LVM_ENSUREVISIBLE, first, 0);
            }
        }
        unsafe { InvalidateRect(self.control(id), null(), 0); }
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
            .filter_map(|row| snapshot.rows[(id == STAGED) as usize].get(row)?.change)
            .collect()
    }

    pub fn preview(&mut self, text: &str) {
        self.restore_diff_position = None;
        if self.rendering_diff() {
            unsafe {
                KillTimer(self.handle, DIFF_RENDER_TIMER);
            }
        }
        self.displayed_diff = None;
        self.hide_patch_buttons();
        self.next_diff_chunk = 0;
        {
            let mut data = self.surface.borrow_mut();
            data.diff = None;
            data.menu_patch_target = None;
            data.message = text.to_owned();
        }
        for id in [SPLIT_OLD, SPLIT_NEW] {
            self.set_rows(id, usize::from(!text.is_empty()), &[]);
        }
        self.set_rich_text(DIFF, format!("{}\\cf1 {}}}", self.diff_header, workspace::rtf_text(text)));
    }

    pub fn show_diff(&mut self, document: Arc<FormattedDiff>) {
        self.display_diff(document, false);
    }

    pub fn refresh_diff(&mut self, previous: &Arc<FormattedDiff>, document: Arc<FormattedDiff>) {
        if self.displayed_diff.as_ref().is_some_and(|shown| Arc::ptr_eq(previous, shown)) {
            self.display_diff(document, true);
        }
    }

    fn display_diff(&mut self, document: Arc<FormattedDiff>, keep_position: bool) {
        if self
            .displayed_diff
            .as_ref()
            .is_some_and(|shown| Arc::ptr_eq(shown, &document))
        {
            return;
        }
        {
            let mut surface = self.surface.borrow_mut();
            surface.diff = Some(document.clone());
            surface.menu_patch_target = None;
            surface.menu_conflict_block = None;
        }
        let (split, local) = {
            let surface = self.surface.borrow();
            (surface.split(), surface.page == Page::Local)
        };
        if local && split != unsafe { IsWindowVisible(self.control(SPLIT_OLD)) != 0 } {
            self.layout();
        }
        self.restore_diff_position = (keep_position && !split).then(|| self.text_position(DIFF));
        self.size_diff_columns(&document);
        for id in [SPLIT_OLD, SPLIT_NEW] {
            self.set_rows(id, document.split.rows.len(), &[]);
            if !keep_position && !document.split.rows.is_empty() {
                self.send(id, LVM_ENSUREVISIBLE, 0, 0);
            }
        }
        self.displayed_diff = Some(document);
        self.hide_patch_buttons();
        if split {
            self.next_diff_chunk = self.displayed_diff.as_ref().unwrap().chunks.len();
            unsafe {
                KillTimer(self.handle, DIFF_RENDER_TIMER);
            }
            return;
        }
        self.render_unified_diff();
    }

    fn size_diff_columns(&self, document: &FormattedDiff) {
        let character_width = self.surface.borrow().fonts.code_character_width;
        for (side, id) in [SPLIT_OLD, SPLIT_NEW].into_iter().enumerate() {
            let width = (document.split.widths[side].min(30000) as i32 + 7) * character_width;
            self.send(id, LVM_SETCOLUMNWIDTH, 0, (width + workspace::units(self.handle, 16)) as isize);
        }
    }

    fn render_unified_diff(&mut self) {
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

    fn text_position(&self, control: i32) -> TextPosition {
        let mut position = TextPosition {
            selection: [0; 2],
            scroll: POINT { x: 0, y: 0 },
            first_line: self.send(control, EM_GETFIRSTVISIBLELINE, 0, 0),
        };
        self.send(control, WM_USER + 52, 0, position.selection.as_mut_ptr() as isize);
        self.send(control, WM_USER + 221, 0, &mut position.scroll as *mut _ as isize);
        position
    }

    fn restore_text_position(&self, control: i32, position: &TextPosition) {
        const EM_EXSETSEL: u32 = WM_USER + 55;
        const EM_SETSCROLLPOS: u32 = WM_USER + 222;
        self.send(control, EM_EXSETSEL, 0, position.selection.as_ptr() as isize);
        self.send(control, EM_SETSCROLLPOS, 0, &position.scroll as *const _ as isize);
        let line_offset = position.first_line - self.send(control, EM_GETFIRSTVISIBLELINE, 0, 0);
        if line_offset != 0 {
            self.send(control, EM_LINESCROLL, 0, line_offset);
        }
    }

    pub fn render_diff_batch(&mut self) {
        const EM_EXSETSEL: u32 = WM_USER + 55;
        const EM_SETTEXTEX: u32 = WM_USER + 97;
        const ST_SELECTION: u32 = 2;
        let Some(document) = &self.displayed_diff else {
            return;
        };
        if self.next_diff_chunk >= document.chunks.len() {
            return;
        }
        let deadline = Instant::now() + Duration::from_millis(4);
        let mut position = self.text_position(DIFF);
        if self.next_diff_chunk != 0 && (position.first_line != 0 || position.selection != [0, 0]) {
            self.restore_diff_position = None;
        }
        self.send(DIFF, WM_SETREDRAW, 0, 0);
        self.send(DIFF, EM_SETREADONLY, 0, 0);
        while let Some(chunk) = document.chunks.get(self.next_diff_chunk) {
            let end = [i32::MAX; 2];
            self.send(DIFF, EM_EXSETSEL, 0, end.as_ptr() as isize);
            let options = [ST_SELECTION, 0];
            self.diff_chunk_buffer.clear();
            self.diff_chunk_buffer.extend_from_slice(self.diff_header.as_bytes());
            self.diff_chunk_buffer.extend_from_slice(chunk);
            self.send(
                DIFF,
                EM_SETTEXTEX,
                options.as_ptr() as usize,
                self.diff_chunk_buffer.as_ptr() as isize,
            );
            self.next_diff_chunk += 1;
            if Instant::now() >= deadline {
                break;
            }
        }
        self.send(DIFF, EM_SETREADONLY, 1, 0);
        if self.next_diff_chunk == document.chunks.len() {
            position = self.restore_diff_position.take().unwrap_or(position);
        }
        self.restore_text_position(DIFF, &position);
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
                if self.route_unlock_message(&message) {
                    continue;
                }
                if message.message == WM_KEYDOWN {
                    let control = GetKeyState(VK_CONTROL as i32) < 0;
                    let diff_focus = [DIFF, SPLIT_OLD, SPLIT_NEW].into_iter().find(|id| self.control(*id) == GetFocus());
                    match message.wParam as u16 {
                        0x43 if control && diff_focus.is_some() => {
                            return Some(Event::CopyDiff {
                                control: diff_focus.unwrap(),
                                as_diff: GetKeyState(VK_SHIFT as i32) < 0,
                            });
                        }
                        0x41 if control && matches!(diff_focus, Some(SPLIT_OLD | SPLIT_NEW)) => {
                            self.select_all_diff(diff_focus.unwrap());
                            continue;
                        }
                        0x43 if control && [self.control(CHANGES), self.control(STAGED), self.control(REFS)].contains(&GetFocus()) => {
                            let id = GetDlgCtrlID(GetFocus());
                            let shortcut = if id == REFS {
                                ContextCommand::CopyBranch
                            }
                            else if GetKeyState(VK_SHIFT as i32) < 0 {
                                ContextCommand::CopyFullPath
                            }
                            else {
                                ContextCommand::CopyPath
                            };
                            return Some(Event::Context { control: id, point: None, shortcut: Some(shortcut) });
                        }
                        key @ (VK_RETURN | VK_LEFT | VK_RIGHT) if !control
                            && [self.control(CHANGES), self.control(STAGED)].contains(&GetFocus()) => {
                            let group = usize::from(GetFocus() == self.control(STAGED));
                            let row = SendMessageW(GetFocus(), LVM_GETNEXTITEM, usize::MAX, LVNI_FOCUSED as isize) as usize;
                            if let Some(event) = self.surface.borrow().folder_event(group, row, (key != VK_RETURN).then_some(key == VK_RIGHT)) {
                                return Some(event);
                            }
                        }
                        key @ (VK_RETURN | VK_LEFT | VK_RIGHT) if !control && GetFocus() == self.control(REFS) => {
                            let row = SendMessageW(GetFocus(), LVM_GETNEXTITEM, usize::MAX, LVNI_FOCUSED as isize);
                            if row >= 0 && matches!(self.surface.borrow().reference_rows.get(row as usize), Some(ReferenceRow::Group(_))) {
                                return Some(Event::ToggleReferenceGroup { row: row as usize, expand: (key != VK_RETURN).then_some(key == VK_RIGHT) });
                            }
                        }
                        VK_RETURN if GetFocus() == self.control(REVISION_FILES) => {
                            return Some(Event::Command(FILE_OPEN))
                        }
                        VK_F5 => return Some(Event::Command(REFRESH)),
                        0x46 if control => {
                            let search = [HISTORY_SEARCH, FILE_FILTER].into_iter().find(|&id| {
                                IsWindowVisible(self.control(id)) != 0 && self.command_enabled(id)
                            });
                            if let Some(id) = search {
                                SetFocus(self.control(id));
                                self.send(id, EM_SETSEL, 0, -1);
                                continue;
                            }
                        }
                        VK_ESCAPE if [self.control(FILE_FILTER), self.control(HISTORY_SEARCH)].contains(&GetFocus()) => {
                            SetWindowTextW(GetFocus(), w!(""));
                            continue;
                        }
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
            DestroyMenu(self.file_list_menu);
            DestroyMenu(self.history_menu);
            DestroyMenu(self.context_menu);
            for icon in self.icons {
                if !icon.is_null() {
                    DestroyIcon(icon);
                }
            }
        }
    }
}

unsafe fn thread_belongs_to_this_process(thread_id: u32) -> bool {
    use windows_sys::Win32::System::Threading::{GetCurrentProcessId, GetProcessIdOfThread, OpenThread, THREAD_QUERY_LIMITED_INFORMATION};
    let thread = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, thread_id);
    if thread.is_null() {
        return false;
    }
    let process = GetProcessIdOfThread(thread);
    CloseHandle(thread);
    process == GetCurrentProcessId()
}

struct Editor<'a> {
    owner: usize,
    remembered_keys: &'a [PathBuf],
    title: &'a str,
    description: Option<&'a str>,
    initial: &'a str,
    suggested_folder: String,
    pull: Option<&'a PullForm>,
    merge: Option<&'a MergeForm>,
    branch_options: Option<BranchOptions>,
    result: Option<PromptAnswer>,
}

const BRANCH_CHECKOUT: i32 = 316;
const BRANCH_AUTOSTASH: i32 = 317;

unsafe fn set_checked(window: HWND, id: i32, checked: bool) {
    CheckDlgButton(window, id, if checked { BST_CHECKED } else { BST_UNCHECKED });
}

unsafe fn is_checked(window: HWND, id: i32) -> bool {
    IsDlgButtonChecked(window, id) == BST_CHECKED
}

const MERGE_SOURCE: i32 = 318;
const MERGE_INTO: i32 = 319;
const MERGE_KIND: i32 = 320;
const MERGE_PREVIEW: i32 = 321;
const PULL_REMOTE: i32 = 311;
const PULL_BRANCH: i32 = 312;
const PULL_INTO: i32 = 313;
const PULL_REBASE: i32 = 314;
const PULL_AUTOSTASH: i32 = 315;

unsafe fn combo_text(window: HWND, id: i32) -> String {
    let index = SendDlgItemMessageW(window, id, CB_GETCURSEL, 0, 0);
    if index < 0 {
        return String::new();
    }
    let length = SendDlgItemMessageW(window, id, CB_GETLBTEXTLEN, index as usize, 0).max(0) as usize;
    let mut buffer = vec![0u16; length + 1];
    SendDlgItemMessageW(window, id, CB_GETLBTEXT, index as usize, buffer.as_mut_ptr() as isize);
    String::from_utf16_lossy(&buffer[..length])
}

unsafe fn fill_pull_branches(window: HWND, form: &PullForm, preferred: &str) {
    let prefix = format!("{}/", combo_text(window, PULL_REMOTE));
    SendDlgItemMessageW(window, PULL_BRANCH, CB_RESETCONTENT, 0, 0);
    let mut selected = 0;
    for (position, branch) in form.branches.iter().filter(|branch| branch.starts_with(&prefix)).enumerate() {
        SendDlgItemMessageW(window, PULL_BRANCH, CB_ADDSTRING, 0, wide(branch).as_ptr() as isize);
        if branch == preferred {
            selected = position;
        }
    }
    SendDlgItemMessageW(window, PULL_BRANCH, CB_SETCURSEL, selected, 0);
}

unsafe fn fill_pull_form(window: HWND, form: &PullForm) {
    for remote in &form.remotes {
        SendDlgItemMessageW(window, PULL_REMOTE, CB_ADDSTRING, 0, wide(remote).as_ptr() as isize);
    }
    let remote = form
        .remotes
        .iter()
        .position(|remote| form.branch.strip_prefix(remote.as_str()).is_some_and(|rest| rest.starts_with('/')))
        .unwrap_or(0);
    SendDlgItemMessageW(window, PULL_REMOTE, CB_SETCURSEL, remote, 0);
    fill_pull_branches(window, form, &form.branch);
    SetDlgItemTextW(window, PULL_INTO, wide(&form.into).as_ptr());
    CheckDlgButton(window, PULL_REBASE, if form.rebase { BST_CHECKED } else { BST_UNCHECKED });
    CheckDlgButton(window, PULL_AUTOSTASH, if form.autostash { BST_CHECKED } else { BST_UNCHECKED });
}

unsafe fn read_pull_form(window: HWND) -> Option<crate::vcs::branches::PullRequest> {
    let branch = combo_text(window, PULL_BRANCH);
    (!branch.is_empty()).then(|| crate::vcs::branches::PullRequest {
        remote: combo_text(window, PULL_REMOTE),
        branch,
        rebase: IsDlgButtonChecked(window, PULL_REBASE) == BST_CHECKED,
        autostash: IsDlgButtonChecked(window, PULL_AUTOSTASH) == BST_CHECKED,
    })
}

const CHECKOUT_PROVIDER: i32 = 308;
const CHECKOUT_PARENT: i32 = 309;
const CHECKOUT_FOLDER: i32 = 310;
const CHECKOUT_PROVIDERS: [ProviderKind; 2] = [ProviderKind::Git, ProviderKind::Svn];

unsafe fn checkout_provider(window: HWND) -> ProviderKind {
    let selected = SendDlgItemMessageW(window, CHECKOUT_PROVIDER, CB_GETCURSEL, 0, 0);
    CHECKOUT_PROVIDERS.get(selected as usize).copied().unwrap_or(ProviderKind::Git)
}

unsafe fn read_checkout(window: HWND) -> Result<RemoteCheckout, &'static str> {
    let url = handle_text(GetDlgItem(window, 301));
    let parent = handle_text(GetDlgItem(window, CHECKOUT_PARENT));
    let parent = PathBuf::from(parent.trim().trim_matches('"'));
    let name = handle_text(GetDlgItem(window, CHECKOUT_FOLDER));
    let name = name.trim();
    if url.trim().is_empty() {
        return Err("Enter the repository URL.");
    }
    if !parent.is_absolute() {
        return Err("Choose an absolute path for the parent folder.");
    }
    if name.is_empty() || name.ends_with('.') || name.chars().any(|character| {
        character.is_control() || r#"<>:"/\|?*"#.contains(character)
    }) {
        return Err("Enter a new folder name without a path or a trailing period.");
    }
    Ok(RemoteCheckout {
        kind: checkout_provider(window),
        url: url.trim().to_owned(),
        destination: parent.join(name),
    })
}

unsafe extern "system" fn editor_proc(
    window: HWND,
    message: u32,
    parameter: WPARAM,
    data: LPARAM,
) -> isize {
    match message {
        WM_INITDIALOG => {
            dialog::apply(window);
            let fields = &*(data as *const Editor);
            if fields.owner != 0 {
                // Assign ownership after creation so the main window stays enabled.
                let owner = fields.owner as HWND;
                SetWindowLongPtrW(window, GWLP_HWNDPARENT, owner as isize);
                let mut parent: RECT = zeroed();
                let mut bounds: RECT = zeroed();
                GetWindowRect(owner, &mut parent);
                GetWindowRect(window, &mut bounds);
                SetWindowPos(window, HWND_TOP, (parent.left + parent.right - bounds.right + bounds.left) / 2,
                    (parent.top + parent.bottom - bounds.bottom + bounds.top) / 2, 0, 0, SWP_NOSIZE);
            }
            SetWindowTextW(window, wide(fields.title).as_ptr());
            if let Some(form) = fields.pull {
                fill_pull_form(window, form);
            }
            if let Some(form) = fields.merge {
                SetDlgItemTextW(window, MERGE_SOURCE, wide(&form.source).as_ptr());
                SetDlgItemTextW(window, MERGE_INTO, wide(&form.into).as_ptr());
                SetDlgItemTextW(window, MERGE_PREVIEW, wide(&form.preview).as_ptr());
                for (position, (kind, label, _)) in MERGE_KINDS.iter().enumerate() {
                    SendDlgItemMessageW(window, MERGE_KIND, CB_ADDSTRING, 0, wide(label).as_ptr() as isize);
                    if *kind == form.kind {
                        SendDlgItemMessageW(window, MERGE_KIND, CB_SETCURSEL, position, 0);
                    }
                }
            }
            if let Some(options) = fields.branch_options {
                set_checked(window, BRANCH_CHECKOUT, options.checkout);
                set_checked(window, BRANCH_AUTOSTASH, options.autostash);
                EnableWindow(GetDlgItem(window, BRANCH_AUTOSTASH), options.checkout as i32);
            }
            if !GetDlgItem(window, CHECKOUT_PROVIDER).is_null() {
                for provider in CHECKOUT_PROVIDERS {
                    SendDlgItemMessageW(window, CHECKOUT_PROVIDER, CB_ADDSTRING, 0, wide(provider.name()).as_ptr() as isize);
                }
                SendDlgItemMessageW(window, CHECKOUT_PROVIDER, CB_SETCURSEL, 0, 0);
            }
            for key in fields.remembered_keys {
                SendDlgItemMessageW(window, 306, CB_ADDSTRING, 0, wide(&key.to_string_lossy()).as_ptr() as isize);
            }
            if !fields.remembered_keys.is_empty() {
                SendDlgItemMessageW(window, 306, CB_SETCURSEL, 0, 0);
            }
            SetDlgItemTextW(window, 301, wide(fields.initial).as_ptr());
            let text_box = GetDlgItem(window, 301);
            if !text_box.is_null() && GetWindowLongW(text_box, GWL_STYLE) as u32 & ES_READONLY as u32 != 0 {
                PostMessageW(text_box, EM_SETSEL, 0, 0);
            }
            if let Some(description) = fields.description {
                SetDlgItemTextW(window, 303, wide(description).as_ptr());
            }
            SetWindowLongPtrW(window, GWLP_USERDATA, data);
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
                    if fields.merge.is_some() {
                        let position = SendDlgItemMessageW(window, MERGE_KIND, CB_GETCURSEL, 0, 0);
                        let kind = MERGE_KINDS.get(position as usize).map_or(MergeKind::Default, |(kind, ..)| *kind);
                        fields.result = Some(PromptAnswer::Merge(kind));
                        EndDialog(window, IDOK as isize);
                        return 1;
                    }
                    if fields.pull.is_some() {
                        match read_pull_form(window) {
                            Some(request) => {
                                fields.result = Some(PromptAnswer::Pull(request));
                                EndDialog(window, IDOK as isize);
                            }
                            None => alert(window, "Choose a remote branch to pull."),
                        }
                        return 1;
                    }
                    if fields.branch_options.is_some() {
                        let name = handle_text(GetDlgItem(window, 301)).trim().to_owned();
                        if name.is_empty() {
                            alert(window, "Enter a branch name.");
                            return 1;
                        }
                        let options = BranchOptions {
                            checkout: is_checked(window, BRANCH_CHECKOUT),
                            autostash: is_checked(window, BRANCH_AUTOSTASH),
                            merge: fields.branch_options.map_or(MergeKind::Default, |options| options.merge),
                        };
                        fields.result = Some(PromptAnswer::Branch(name, options));
                        EndDialog(window, IDOK as isize);
                        return 1;
                    }
                    if !GetDlgItem(window, CHECKOUT_PROVIDER).is_null() {
                        match read_checkout(window) {
                            Ok(source) => {
                                fields.result = Some(PromptAnswer::RemoteCheckout(source));
                                EndDialog(window, IDOK as isize);
                            }
                            Err(message) => alert(window, message),
                        }
                        return 1;
                    }
                    if !fields.remembered_keys.is_empty() {
                        let index = SendDlgItemMessageW(window, 306, CB_GETCURSEL, 0, 0) as usize;
                        if let Some(key) = fields.remembered_keys.get(index) {
                            fields.result = Some(PromptAnswer::Text(key.to_string_lossy().into_owned()));
                            EndDialog(window, IDOK as isize);
                        }
                        return 1;
                    }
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
                    fields.result = Some(PromptAnswer::Text(value));
                    EndDialog(window, IDOK as isize);
                }
                IDCANCEL => {
                    EndDialog(window, IDCANCEL as isize);
                }
                BRANCH_CHECKOUT => {
                    EnableWindow(GetDlgItem(window, BRANCH_AUTOSTASH), is_checked(window, BRANCH_CHECKOUT) as i32);
                }
                PULL_REMOTE if parameter >> 16 == CBN_SELCHANGE as usize => {
                    let editor = GetWindowLongPtrW(window, GWLP_USERDATA) as *const Editor;
                    if let Some(form) = editor.as_ref().and_then(|fields| fields.pull) {
                        let preferred = format!("{}/{}", combo_text(window, PULL_REMOTE), form.into);
                        fill_pull_branches(window, form, &preferred);
                    }
                }
                CHECKOUT_PROVIDER if parameter >> 16 == CBN_SELCHANGE as usize => {
                    SetDlgItemTextW(window, IDOK, wide(checkout_provider(window).checkout_label()).as_ptr());
                }
                301 if parameter >> 16 == EN_CHANGE as usize && !GetDlgItem(window, CHECKOUT_FOLDER).is_null() => {
                    let editor = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut Editor;
                    if let Some(fields) = editor.as_mut() {
                        let url = handle_text(GetDlgItem(window, 301));
                        let path = url.trim().split(['?', '#']).next().unwrap_or("").trim_end_matches(['/', '\\']);
                        let name = path.rsplit(['/', '\\', ':']).next().unwrap_or("");
                        let name = name.strip_suffix(".git").unwrap_or(name);
                        let current = handle_text(GetDlgItem(window, CHECKOUT_FOLDER));
                        let update_name = current.is_empty() || current == fields.suggested_folder;
                        fields.suggested_folder = name.to_owned();
                        if update_name {
                            SetDlgItemTextW(window, CHECKOUT_FOLDER, wide(name).as_ptr());
                        }
                    }
                }
                304 => {
                    let (field, title) = if GetDlgItem(window, CHECKOUT_PARENT).is_null() {
                        (301, "Choose a local Git repository or SVN working copy")
                    }
                    else {
                        (CHECKOUT_PARENT, "Choose the parent folder for the new working copy")
                    };
                    if let Some(path) = Window::browse_folder(window, title) {
                        SetDlgItemTextW(window, field, wide(&path.to_string_lossy()).as_ptr());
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

unsafe fn choose_patch_file(save_name: Option<&str>) -> Option<String> {
    let mut path = vec![0u16; 32768];
    if let Some(name) = save_name {
        let name: String = name.chars().map(|character| if r#"\/:*?"<>|"#.contains(character) { '_' } else { character }).collect();
        let name = wide(&name);
        path[..name.len()].copy_from_slice(&name);
    }
    let mut options: OPENFILENAMEW = zeroed();
    options.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    options.lpstrFile = path.as_mut_ptr();
    options.nMaxFile = path.len() as u32;
    options.lpstrFilter = w!("Patch files (*.patch, *.diff)\0*.patch;*.diff\0All files (*.*)\0*.*\0");
    options.lpstrDefExt = w!("patch");
    options.Flags = OFN_NOCHANGEDIR | OFN_EXPLORER | OFN_PATHMUSTEXIST;
    let chosen = if save_name.is_some() {
        options.lpstrTitle = w!("Save as patch");
        options.Flags |= OFN_OVERWRITEPROMPT;
        GetSaveFileNameW(&mut options)
    }
    else {
        options.lpstrTitle = w!("Apply patch");
        options.Flags |= OFN_FILEMUSTEXIST;
        GetOpenFileNameW(&mut options)
    };
    if chosen == 0 {
        return None;
    }
    let end = path.iter().position(|&unit| unit == 0).unwrap_or(path.len());
    Some(String::from_utf16_lossy(&path[..end]))
}

pub fn ask(prompt: Prompt, appearance: Appearance, owner: usize) -> Result<Option<PromptAnswer>, String> {
    set_drawing_appearance(&appearance);
    let result = unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) };
    if result < 0 {
        return Err(format!(
            "Windows shell initialization failed ({result:#x})."
        ));
    }
    let font = fonts::dialog_font(&appearance.interface_font);
    dialog::DIALOG_FONT.set(font);
    let answer = match prompt {
        Prompt::Confirm(text) => {
            let yes = unsafe {
                dialog::message_box(
                    null_mut(),
                    &text,
                    w!("RepoMan"),
                    MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
                ) == IDYES
            };
            Ok(yes.then(|| PromptAnswer::Text(String::new())))
        }
        Prompt::SavePatch { name } => Ok(unsafe { choose_patch_file(Some(&name)) }.map(PromptAnswer::Text)),
        Prompt::OpenPatch => Ok(unsafe { choose_patch_file(None) }.map(PromptAnswer::Text)),
        prompt => {
            let mut remembered_keys = Vec::new();
            let mut pull_form = None;
            let mut merge_form = None;
            let mut branch_options = None;
            let (template, title, description, initial) = match prompt {
                Prompt::Pull(form) => {
                    pull_form = Some(form);
                    (128, String::from("Pull"), None, String::new())
                }
                Prompt::Merge(form) => {
                    merge_form = Some(form);
                    (130, String::from("Merge"), None, String::new())
                }
                Prompt::RemoteCheckout { workspace } =>
                    (127, format!("Add from URL — {workspace}"), None, String::new()),
                Prompt::ForgetPassphrase(keys) => {
                    remembered_keys = keys;
                    (126, "Forget SSH passphrase".into(), None, String::new())
                }
                Prompt::BranchName { title, description, initial, options } => {
                    branch_options = options;
                    (if options.is_some() { 129 } else { 123 }, title, Some(description), initial)
                }
                Prompt::ReviewFiles { title, description, files, indices } => {
                    let paths = indices.iter().map(|&index| files.status.changes[index].path.as_str())
                        .collect::<Vec<_>>().join("\r\n");
                    (124, title, Some(description), paths)
                }
                Prompt::Details(text) => (131, String::from("Activity"), None, text),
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
                owner,
                remembered_keys: &remembered_keys,
                title: &title,
                description: description.as_deref(),
                initial: &initial,
                suggested_folder: String::new(),
                pull: pull_form.as_ref(),
                merge: merge_form.as_ref(),
                branch_options,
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
        dialog::DIALOG_FONT.set(null_mut());
        DeleteObject(font);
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

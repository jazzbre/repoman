use super::*;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};

pub(super) fn units(window: HWND, size: i32) -> i32 {
    unsafe { size * GetDpiForWindow(window).max(96) as i32 / 96 }
}

const REFERENCE_GROUPS: [&str; 4] = ["Branches", "Remotes", "Tags", "Stashes"];

struct Frame {
    width: i32,
    height: i32,
    side: i32,
    middle: i32,
    view_top: i32,
    history_bottom: i32,
    staged_top: i32,
}
impl Frame {
    unsafe fn new(window: HWND, data: &Surface) -> Self {
        let mut client_bounds: RECT = zeroed();
        GetClientRect(window, &mut client_bounds);
        let mut status_bounds: RECT = zeroed();
        GetClientRect(GetDlgItem(window, STATUS), &mut status_bounds);
        let dpi = GetDpiForWindow(window).max(96) as i32;
        let width = client_bounds.right * 96 / dpi;
        let height = (client_bounds.bottom - status_bounds.bottom) * 96 / dpi;
        let side = data
            .sidebar_width
            .unwrap_or((width * 21 / 100).min(405))
            .clamp(145, (width - 320).max(145));
        let view_top = 74;
        let files_width =
            ((width - side) * data.files_percent / 100).clamp(123, (width - side - 160).max(123));
        Self {
            width,
            height,
            side,
            middle: side + files_width,
            view_top,
            history_bottom: view_top + (height - view_top) * data.history_percent / 100,
            staged_top: view_top + (height - view_top) * data.unstaged_percent / 100,
        }
    }
}
pub(super) unsafe fn background(window: HWND, dc: HDC, data: &Surface) {
    let frame = Frame::new(window, data);
    let scale = |v| units(window, v);
    let fill_region = |left, top, right, bottom, color| {
        fill(
            dc,
            rect(scale(left), scale(top), scale(right), scale(bottom)),
            color,
        )
    };
    fill_region(0, 0, frame.width, frame.height, CANVAS);
    fill_region(0, 0, frame.width, 74, CHROME);
    fill_region(0, frame.view_top, frame.side, frame.height, PANEL);
    fill_region(
        frame.side - 1,
        frame.view_top,
        frame.side,
        frame.height,
        EDGE,
    );
    fill_region(frame.width / 2 - 145, 2, frame.width / 2 + 145, 44, PANEL);
    fill_region(0, 46, frame.width, 47, EDGE);
    fill_region(0, 73, frame.width, 74, EDGE);
    fill_region(
        0,
        frame.view_top + 91,
        frame.side - 1,
        frame.view_top + 92,
        EDGE,
    );
    if data.page == Page::Local {
        fill_region(
            frame.side,
            frame.view_top,
            frame.middle,
            frame.view_top + 30,
            PANEL,
        );
        let division = frame.staged_top;
        if data.git {
            fill_region(frame.side, division, frame.middle, division + 30, PANEL);
        }
        fill_region(
            frame.middle - 1,
            frame.view_top,
            frame.middle,
            frame.height,
            EDGE,
        );
        fill_region(
            frame.middle,
            frame.view_top,
            frame.width,
            frame.view_top + 28,
            PANEL,
        );
        fill_region(
            frame.middle,
            frame.height - 101,
            frame.width,
            frame.height,
            PANEL,
        );
        fill_region(
            frame.middle,
            frame.height - 102,
            frame.width,
            frame.height - 101,
            EDGE,
        );
    }
    else {
        fill_region(
            frame.side,
            frame.history_bottom,
            frame.width,
            frame.height,
            INSPECT,
        );
        fill_region(
            frame.side,
            frame.history_bottom,
            frame.width,
            frame.history_bottom + 32,
            PANEL,
        );
        fill_region(
            frame.side,
            frame.history_bottom,
            frame.width,
            frame.history_bottom + 1,
            EDGE,
        );
        fill_region(
            frame.side,
            frame.history_bottom + 32,
            frame.width,
            frame.history_bottom + 33,
            EDGE,
        );
    }
}
pub(super) unsafe fn control_color(message: u32, parameter: usize, data: isize) -> isize {
    let id = GetDlgCtrlID(data as HWND);
    let dc = parameter as HDC;
    let color = match id {
        WORKSPACE_LABEL | REPOSITORIES => CHROME,
        REVISION_TITLE | FILES_HEADER => INSPECT,
        MESSAGE | DESCRIPTION | REF_FILTER => rgb(52, 52, 54),
        OLD_LABEL | NEW_LABEL | DIFF_HEADER => rgb(39, 39, 41),
        _ => PANEL,
    };
    SetBkColor(dc, color);
    SetTextColor(
        dc,
        if matches!(id, LOCATION | WORKSPACE_LABEL | OLD_LABEL | NEW_LABEL) {
            MUTED
        }
        else {
            INK
        },
    );
    if message == WM_CTLCOLORDLG {
        SetDCBrushColor(dc, PANEL);
    }
    else {
        SetDCBrushColor(dc, color);
    }
    GetStockObject(DC_BRUSH) as isize
}

unsafe extern "system" fn status_proc(
    window: HWND,
    msg: u32,
    w: usize,
    l: isize,
    _: usize,
    _: usize,
) -> isize {
    if msg == WM_PAINT || msg == WM_PRINTCLIENT {
        let mut paint: PAINTSTRUCT = zeroed();
        let dc = if msg == WM_PAINT {
            BeginPaint(window, &mut paint)
        }
        else {
            w as HDC
        };
        let mut area: RECT = zeroed();
        GetClientRect(window, &mut area);
        fill(dc, area, CHROME);
        fill(dc, rect(0, 0, area.right, 1), EDGE);
        if let Some(data) = surface(GetParent(window)) {
            area.left += units(window, 10);
            label(
                dc,
                data.borrow().small,
                MUTED,
                &handle_text(window),
                area,
                0,
            );
        }
        if msg == WM_PAINT {
            EndPaint(window, &paint);
        }
        return 0;
    }
    DefSubclassProc(window, msg, w, l)
}

unsafe extern "system" fn repository_tab_strip(
    window: HWND,
    message: u32,
    parameter: WPARAM,
    message_data: LPARAM,
    _: usize,
    _: usize,
) -> isize {
    if message != WM_DROPFILES {
        return DefSubclassProc(window, message, parameter, message_data);
    }

    let drop_handle = parameter as HDROP;
    let path_count = DragQueryFileW(drop_handle, u32::MAX, null_mut(), 0);
    let mut paths = Vec::new();
    let mut path_buffer = Vec::new();
    for path_index in 0..path_count {
        let length = DragQueryFileW(drop_handle, path_index, null_mut(), 0);
        path_buffer.resize(length as usize + 1, 0);
        let copied = DragQueryFileW(
            drop_handle,
            path_index,
            path_buffer.as_mut_ptr(),
            length + 1,
        );
        if copied > 0 {
            paths.push(PathBuf::from(OsString::from_wide(
                &path_buffer[..copied as usize],
            )));
        }
    }
    DragFinish(drop_handle);
    if !paths.is_empty() {
        queue(GetParent(window), Event::FoldersDropped(paths));
    }
    0
}

unsafe extern "system" fn workspace_selector(
    window: HWND,
    msg: u32,
    w: usize,
    l: isize,
    _: usize,
    _: usize,
) -> isize {
    if msg != WM_PAINT && msg != WM_PRINTCLIENT {
        return DefSubclassProc(window, msg, w, l);
    }
    let mut paint: PAINTSTRUCT = zeroed();
    let dc = if msg == WM_PAINT {
        BeginPaint(window, &mut paint)
    }
    else {
        w as HDC
    };
    let mut area: RECT = zeroed();
    GetClientRect(window, &mut area);
    fill(dc, area, PANEL);
    if let Some(surface) = surface(GetParent(window)) {
        let data = surface.borrow();
        let index = SendMessageW(window, CB_GETCURSEL, 0, 0) as usize;
        let size = units(window, 18);
        let arrow = rect(area.right - size, area.top, area.right, area.bottom);
        label(dc, data.normal, MUTED, "⌄", arrow, DT_CENTER);
        area.left += units(window, 6);
        area.right -= size;
        if let Some(name) = data.workspaces.get(index) {
            label(dc, data.normal, INK, name, area, 0);
        }
        if GetFocus() == window {
            DrawFocusRect(dc, &area);
        }
    }
    if msg == WM_PAINT {
        EndPaint(window, &paint);
    }
    0
}

unsafe extern "system" fn description_hint(
    window: HWND,
    msg: u32,
    w: usize,
    l: isize,
    _: usize,
    _: usize,
) -> isize {
    let result = DefSubclassProc(window, msg, w, l);
    if matches!(msg, WM_PAINT | WM_PRINTCLIENT)
        && GetFocus() != window
        && GetWindowTextLengthW(window) == 0
    {
        let dc = if msg == WM_PAINT {
            GetDC(window)
        }
        else {
            w as HDC
        };
        if let Some(surface) = surface(GetParent(window)) {
            let mut area: RECT = zeroed();
            GetClientRect(window, &mut area);
            area.left += units(window, 6);
            area.bottom = units(window, 20);
            label(dc, surface.borrow().normal, MUTED, "Description", area, 0);
        }
        if msg == WM_PAINT {
            ReleaseDC(window, dc);
        }
    }
    result
}

unsafe extern "system" fn divider_proc(
    window: HWND,
    message: u32,
    parameter: usize,
    message_data: isize,
    id: usize,
    _: usize,
) -> isize {
    let control = id as i32;
    let vertical = matches!(control, SIDEBAR_DIVIDER | FILES_DIVIDER);
    let parent = GetParent(window);
    match message {
        WM_SETCURSOR => {
            SetCursor(LoadCursorW(
                null_mut(),
                if vertical {
                    IDC_SIZEWE
                }
                else {
                    IDC_SIZENS
                },
            ));
            1
        }
        WM_LBUTTONDOWN => {
            SetCapture(window);
            0
        }
        WM_LBUTTONUP if GetCapture() == window => {
            ReleaseCapture();
            0
        }
        WM_MOUSEMOVE if GetCapture() == window => {
            if let Some(surface) = surface(parent) {
                let mut point = POINT {
                    x: message_data as i16 as i32,
                    y: (message_data >> 16) as i16 as i32,
                };
                ClientToScreen(window, &mut point);
                ScreenToClient(parent, &mut point);
                let dpi = GetDpiForWindow(parent).max(96) as i32;
                let x = point.x * 96 / dpi;
                let y = point.y * 96 / dpi;
                let mut data = surface.borrow_mut();
                let frame = Frame::new(parent, &data);
                let percent = |part: i32, whole: i32| (100 * part / whole.max(1)).clamp(16, 82);
                match control {
                    SIDEBAR_DIVIDER => data.sidebar_width = Some(x),
                    FILES_DIVIDER => {
                        data.files_percent = percent(x - frame.side, frame.width - frame.side)
                    }
                    INSPECTOR_DIVIDER => {
                        data.history_percent =
                            percent(y - frame.view_top, frame.height - frame.view_top)
                    }
                    STAGING_DIVIDER => {
                        data.unstaged_percent =
                            percent(y - frame.view_top, frame.height - frame.view_top)
                    }
                    _ => {}
                }
                queue(parent, Event::Resize);
            }
            0
        }
        WM_PAINT | WM_PRINTCLIENT => {
            let mut paint: PAINTSTRUCT = zeroed();
            let dc = if message == WM_PAINT {
                BeginPaint(window, &mut paint)
            }
            else {
                parameter as HDC
            };
            let mut area: RECT = zeroed();
            GetClientRect(window, &mut area);
            fill(dc, area, PANEL);
            if vertical {
                area.left = area.right / 2;
                area.right = area.left + 1;
            }
            else {
                area.top = area.bottom / 2;
                area.bottom = area.top + 1;
            }
            fill(dc, area, EDGE);
            if message == WM_PAINT {
                EndPaint(window, &paint);
            }
            0
        }
        _ => DefSubclassProc(window, message, parameter, message_data),
    }
}

unsafe extern "system" fn diff_scroll(
    window: HWND,
    msg: u32,
    w: usize,
    l: isize,
    _: usize,
    _: usize,
) -> isize {
    let result = DefSubclassProc(window, msg, w, l);
    if matches!(
        msg,
        WM_VSCROLL | WM_MOUSEWHEEL | WM_KEYDOWN | LVM_SCROLL | LVM_ENSUREVISIBLE
    ) {
        thread_local! {static ALIGNING: Cell<bool> = const {Cell::new(false)};}
        ALIGNING.with(|active| {
            if active.replace(true) {
                return;
            }
            let peer = GetDlgItem(
                GetParent(window),
                if GetDlgCtrlID(window) == SPLIT_OLD {
                    SPLIT_NEW
                }
                else {
                    SPLIT_OLD
                },
            );
            let delta = SendMessageW(window, LVM_GETTOPINDEX, 0, 0)
                - SendMessageW(peer, LVM_GETTOPINDEX, 0, 0);
            let mut item: RECT = zeroed();
            if delta != 0
                && SendMessageW(window, LVM_GETITEMRECT, 0, &mut item as *mut _ as isize) != 0
            {
                SendMessageW(
                    peer,
                    LVM_SCROLL,
                    0,
                    delta * (item.bottom - item.top) as isize,
                );
            }
            active.set(false);
        });
    }
    result
}

pub(super) unsafe fn dark_title(window: HWND) {
    let enabled = 1i32;
    DwmSetWindowAttribute(window, 20, (&enabled as *const i32).cast(), 4);
}

impl Window {
    pub(super) unsafe fn configure(&self) {
        dark_title(self.handle);
        for id in [
            SIDEBAR_DIVIDER,
            FILES_DIVIDER,
            INSPECTOR_DIVIDER,
            STAGING_DIVIDER,
        ] {
            SetWindowSubclass(self.control(id), Some(divider_proc), id as usize, 0);
            SetWindowPos(
                self.control(id),
                HWND_TOP,
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            );
        }
        let data = self.surface.borrow();
        let menu = GetMenu(self.handle);
        let menu_info = MENUINFO {
            cbSize: size_of::<MENUINFO>() as u32,
            fMask: MIM_BACKGROUND,
            hbrBack: data.chrome,
            ..zeroed()
        };
        SetMenuInfo(menu, &menu_info);
        for index in 0..GetMenuItemCount(menu) {
            let item = MENUITEMINFOW {
                cbSize: size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_FTYPE | MIIM_DATA,
                fType: MFT_OWNERDRAW,
                dwItemData: index as usize,
                ..zeroed()
            };
            SetMenuItemInfoW(menu, index as u32, 1, &item);
        }
        DrawMenuBar(self.handle);
        for id in [
            CHANGES,
            STAGED,
            HISTORY_LIST,
            REVISION_FILES,
            SPLIT_OLD,
            SPLIT_NEW,
        ] {
            let list = self.control(id);
            SetWindowTheme(list, w!("DarkMode_Explorer"), null());
            self.send(id, LVM_SETBKCOLOR, 0, CANVAS as isize);
            self.send(id, LVM_SETTEXTBKCOLOR, 0, CANVAS as isize);
            self.send(id, LVM_SETTEXTCOLOR, 0, INK as isize);
            self.send(
                id,
                LVM_SETEXTENDEDLISTVIEWSTYLE,
                0,
                (LVS_EX_DOUBLEBUFFER | LVS_EX_FULLROWSELECT | LVS_EX_LABELTIP) as isize,
            );
            let mut col: LVCOLUMNW = zeroed();
            col.mask = LVCF_WIDTH;
            col.cx = units(self.handle, 100);
            self.send(id, LVM_INSERTCOLUMNW, 0, &col as *const _ as isize);
            if matches!(id, SPLIT_OLD | SPLIT_NEW) {
                self.send(id, WM_SETFONT, data.mono as usize, 0);
                SetWindowSubclass(list, Some(diff_scroll), 1, 0);
            }
        }
        for id in [
            REFS,
            WORKSPACE,
            REPOSITORIES,
            MESSAGE,
            DESCRIPTION,
            REF_FILTER,
            DIFF,
            REVISION_SUMMARY,
        ] {
            SetWindowTheme(self.control(id), w!("DarkMode_Explorer"), null());
        }
        self.send(REFS, TVM_SETBKCOLOR, 0, PANEL as isize);
        self.send(REFS, TVM_SETTEXTCOLOR, 0, INK as isize);
        self.send(REFS, TVM_SETLINECOLOR, 0, EDGE as isize);
        self.send(REFS, TVM_SETITEMHEIGHT, units(self.handle, 23) as usize, 0);
        self.send(
            REPOSITORIES,
            LB_SETITEMHEIGHT,
            0,
            units(self.handle, 25) as isize,
        );
        self.send(
            REPOSITORIES,
            LB_SETCOLUMNWIDTH,
            units(self.handle, 138) as usize,
            0,
        );
        for id in [
            TITLE,
            SIDEBAR_TITLE,
            CHANGES_LABEL,
            STAGED_LABEL,
            BRANCH_LABEL,
        ] {
            self.send(id, WM_SETFONT, data.bold as usize, 0);
        }
        for id in [LOCATION, WORKSPACE_LABEL, OLD_LABEL, NEW_LABEL] {
            self.send(id, WM_SETFONT, data.small as usize, 0);
        }
        for (id, hint) in [
            (MESSAGE, "Commit subject"),
            (DESCRIPTION, "Description"),
            (REF_FILTER, "Filter references"),
        ] {
            self.send(id, 0x1501, 1, wide(hint).as_ptr() as isize);
            self.send(
                id,
                EM_SETMARGINS,
                3,
                (units(self.handle, 6) * 65537) as isize,
            );
        }
        for id in [DIFF, REVISION_SUMMARY] {
            self.send(
                id,
                WM_USER + 67,
                0,
                if id == DIFF {
                    CANVAS
                }
                else {
                    INSPECT
                } as isize,
            );
            self.send(id, WM_USER + 53, 0, 2 * 1024 * 1024);
        }
        SetWindowSubclass(self.control(REPOSITORIES), Some(repository_tab_strip), 1, 0);
        SetWindowSubclass(self.control(WORKSPACE), Some(workspace_selector), 1, 0);
        SetWindowSubclass(self.control(DESCRIPTION), Some(description_hint), 1, 0);
        SetWindowTheme(self.control(STATUS), w!(""), w!(""));
        SetWindowSubclass(self.control(STATUS), Some(status_proc), 1, 0);
        self.send(STATUS, SB_SETBKCOLOR, 0, CHROME as isize);
    }

    pub fn accept_repository_drops(&self, enabled: bool) {
        unsafe {
            let tab_strip = self.control(REPOSITORIES);
            let accepts_drops =
                GetWindowLongW(tab_strip, GWL_EXSTYLE) as u32 & WS_EX_ACCEPTFILES != 0;
            if accepts_drops != enabled {
                DragAcceptFiles(tab_strip, enabled.into());
            }
        }
    }

    pub fn layout(&self) {
        unsafe {
            self.send(STATUS, WM_SIZE, 0, 0);
            let surface = self.surface.borrow();
            let frame = Frame::new(self.handle, &surface);
            let width = frame.width;
            let height = frame.height;
            let side = frame.side;
            let files_edge = frame.middle;
            let content_top = frame.view_top;
            let local_changes = surface.page == Page::Local;
            let commit_summary = !local_changes && surface.tab == Inspector::Commit;
            let split = surface.split();
            let history_bottom = frame.history_bottom;
            let staged_top = frame.staged_top;
            let scale = |v| units(self.handle, v);
            let place = |id, x, y, width: i32, height: i32| {
                MoveWindow(
                    self.control(id),
                    scale(x),
                    scale(y),
                    scale(width.max(1)),
                    scale(height.max(1)),
                    1,
                );
            };
            place(ADD_REPO, 8, 1, 69, 44);
            place(REFRESH, 80, 1, 58, 44);
            place(FETCH, 141, 1, 52, 44);
            place(TITLE, width / 2 - 145, 3, 290, 20);
            place(LOCATION, width / 2 - 140, 23, 280, 18);
            place(WORKSPACE_LABEL, width - 179, 2, 169, 16);
            place(WORKSPACE, width - 180, 18, 170, 240);
            place(REPOSITORIES, 0, 47, width, 26);
            place(SIDEBAR_TITLE, 14, content_top + 7, side - 26, 21);
            place(LOCAL_PAGE, 5, content_top + 34, side - 10, 25);
            place(HISTORY_PAGE_BUTTON, 5, content_top + 60, side - 10, 25);
            place(BRANCH_LABEL, 13, content_top + 102, side - 25, 17);
            place(REF_FILTER, 8, content_top + 124, side - 16, 23);
            place(
                REFS,
                5,
                content_top + 155,
                side - 10,
                height - content_top - 158,
            );
            for id in [
                CHANGES_LABEL,
                CHANGES,
                PREPARE,
                MESSAGE,
                DESCRIPTION,
                COMMIT,
            ] {
                self.visible(id, local_changes);
            }
            for id in [STAGED_LABEL, STAGED, UNSTAGE] {
                self.visible(id, local_changes && surface.git);
            }
            for id in [
                HISTORY_LIST,
                TAB_COMMIT,
                TAB_CHANGES,
                TAB_TREE,
                REVISION_FILES,
            ] {
                self.visible(id, !local_changes);
            }
            self.visible(
                LOAD_MORE,
                !local_changes && surface.log.as_ref().is_some_and(|log| log.more),
            );
            self.visible(REVISION_TITLE, !local_changes && !commit_summary);
            self.visible(REVISION_SUMMARY, commit_summary);
            self.visible(CHIP, commit_summary);
            self.visible(FILES_HEADER, commit_summary);
            self.visible(DIFF_LABEL, local_changes);
            self.visible(DIFF_HEADER, !commit_summary && !local_changes);
            self.visible(
                DIFF_MODE,
                !commit_summary && (local_changes || surface.tab == Inspector::Changes),
            );
            self.visible(DIFF, !commit_summary && !split);
            for id in [SPLIT_OLD, SPLIT_NEW, OLD_LABEL, NEW_LABEL] {
                self.visible(id, !commit_summary && split);
            }
            let (diff_left, diff_top, diff_bottom) = if local_changes {
                place(
                    CHANGES_LABEL,
                    side + 9,
                    content_top + 3,
                    files_edge - side - 100,
                    24,
                );
                place(PREPARE, files_edge - 78, content_top + 4, 70, 21);
                place(
                    CHANGES,
                    side,
                    content_top + 30,
                    files_edge - side - 1,
                    if surface.git {
                        staged_top - content_top - 30
                    }
                    else {
                        height - content_top - 30
                    },
                );
                place(
                    STAGED_LABEL,
                    side + 9,
                    staged_top + 3,
                    files_edge - side - 100,
                    24,
                );
                place(UNSTAGE, files_edge - 78, staged_top + 4, 70, 21);
                place(
                    STAGED,
                    side,
                    staged_top + 30,
                    files_edge - side - 1,
                    height - staged_top - 30,
                );
                place(
                    DIFF_LABEL,
                    files_edge + 4,
                    content_top + 2,
                    width - files_edge - 84,
                    24,
                );
                place(DIFF_MODE, width - 75, content_top + 4, 68, 20);
                place(
                    MESSAGE,
                    files_edge + 10,
                    height - 92,
                    width - files_edge - 20,
                    21,
                );
                place(
                    DESCRIPTION,
                    files_edge + 10,
                    height - 68,
                    width - files_edge - 20,
                    36,
                );
                place(COMMIT, width - 149, height - 27, 139, 22);
                (files_edge, content_top + 28, height - 102)
            }
            else {
                let more = surface.log.as_ref().is_some_and(|log| log.more);
                place(
                    HISTORY_LIST,
                    side,
                    content_top,
                    width - side,
                    history_bottom
                        - content_top
                        - if more {
                            24
                        }
                        else {
                            0
                        },
                );
                place(LOAD_MORE, width - 143, history_bottom - 23, 137, 21);
                place(TAB_COMMIT, side, history_bottom + 1, 83, 31);
                place(TAB_CHANGES, side + 83, history_bottom + 1, 88, 31);
                place(TAB_TREE, side + 171, history_bottom + 1, 84, 31);
                if commit_summary {
                    let info_h = ((height - history_bottom - 36) * 46 / 100).clamp(88, 190);
                    place(CHIP, side + 22, history_bottom + 38, 52, 62);
                    place(
                        REVISION_SUMMARY,
                        side + 81,
                        history_bottom + 40,
                        width - side - 93,
                        info_h,
                    );
                    place(
                        FILES_HEADER,
                        side + 14,
                        history_bottom + 42 + info_h,
                        width - side - 22,
                        20,
                    );
                    place(
                        REVISION_FILES,
                        side + 8,
                        history_bottom + 65 + info_h,
                        width - side - 16,
                        height - history_bottom - 65 - info_h,
                    );
                }
                else {
                    place(
                        REVISION_TITLE,
                        side + 10,
                        history_bottom + 35,
                        width - side - 20,
                        22,
                    );
                    place(
                        REVISION_FILES,
                        side,
                        history_bottom + 61,
                        files_edge - side - 1,
                        height - history_bottom - 61,
                    );
                    place(
                        DIFF_HEADER,
                        files_edge + 7,
                        history_bottom + 61,
                        width - files_edge - 88,
                        22,
                    );
                    place(DIFF_MODE, width - 75, history_bottom + 62, 68, 20);
                }
                (files_edge, history_bottom + 86, height)
            };
            let half = (width - diff_left) / 2;
            if !commit_summary {
                place(
                    DIFF,
                    diff_left,
                    diff_top,
                    width - diff_left,
                    diff_bottom - diff_top,
                );
                for (id, caption, x, width) in [
                    (SPLIT_OLD, OLD_LABEL, diff_left, half),
                    (
                        SPLIT_NEW,
                        NEW_LABEL,
                        diff_left + half + 1,
                        width - diff_left - half - 1,
                    ),
                ] {
                    place(caption, x + 7, diff_top, width - 7, 18);
                    place(id, x, diff_top + 18, width, diff_bottom - diff_top - 18);
                }
            }
            for id in [CHANGES, STAGED, HISTORY_LIST, REVISION_FILES] {
                let mut area: RECT = zeroed();
                GetClientRect(self.control(id), &mut area);
                self.send(id, LVM_SETCOLUMNWIDTH, 0, area.right.max(1) as isize);
            }
            place(
                SIDEBAR_DIVIDER,
                side - 2,
                content_top,
                3,
                height - content_top,
            );
            self.visible(FILES_DIVIDER, local_changes || !commit_summary);
            place(
                FILES_DIVIDER,
                files_edge - 2,
                if local_changes {
                    content_top
                }
                else {
                    history_bottom + 61
                },
                3,
                if local_changes {
                    height - content_top
                }
                else {
                    height - history_bottom - 61
                },
            );
            self.visible(INSPECTOR_DIVIDER, !local_changes);
            place(INSPECTOR_DIVIDER, side, history_bottom - 2, width - side, 3);
            self.visible(STAGING_DIVIDER, local_changes && surface.git);
            place(STAGING_DIVIDER, side, staged_top - 2, files_edge - side, 3);
            InvalidateRect(self.handle, null(), 1);
        }
    }

    pub fn display_browser(&mut self, browser: &Browser, git: bool, name: &str) {
        if self.surface.borrow().git != git {
            self.refs_initialized = false;
        }
        let (layout_changed, log_changed, files_changed, revision_changed, file_selection_changed) = {
            let d = self.surface.borrow();
            (
                d.page != browser.page || d.tab != browser.tab || d.git != git,
                !same(&d.log, &browser.log),
                !same(&d.files, &browser.files) || d.expanded != browser.expanded,
                d.revision != browser.revision,
                d.selected_file != browser.file,
            )
        };
        {
            let mut data = self.surface.borrow_mut();
            data.page = browser.page;
            data.tab = browser.tab;
            data.git = git;
            data.log = browser.log.clone();
            data.revision = browser.revision;
            data.selected_file = browser.file;
            if files_changed {
                data.files = browser.files.clone();
                data.expanded.clone_from(&browser.expanded);
                data.file_rows = browser
                    .files
                    .as_ref()
                    .map(|files| files.visible_rows(&browser.expanded))
                    .unwrap_or_default();
            }
        }
        self.set_text(SIDEBAR_TITLE, name);
        self.set_text(
            TAB_COMMIT,
            if git {
                "Commit"
            }
            else {
                "Revision"
            },
        );
        self.set_text(
            HISTORY_PAGE_BUTTON,
            if git {
                "All Commits"
            }
            else {
                "All Revisions"
            },
        );
        self.set_text(
            LOAD_MORE,
            if git {
                "Load older commits"
            }
            else {
                "Load older revisions"
            },
        );
        if log_changed || revision_changed || layout_changed {
            let count = browser.log.as_ref().map_or(0, |log| log.revisions.len());
            self.set_rows(HISTORY_LIST, count, browser.revision.as_slice());
        }
        if files_changed || layout_changed || file_selection_changed {
            let (count, selected) = {
                let d = self.surface.borrow();
                (
                    d.file_rows.len(),
                    browser
                        .file
                        .and_then(|i| d.file_rows.binary_search(&i).ok()),
                )
            };
            if files_changed
                || layout_changed
                || self.selected_rows(REVISION_FILES).first().copied() != selected
            {
                self.set_rows(REVISION_FILES, count, selected.as_slice());
            }
        }
        self.update_references(browser.log.as_ref(), git, browser.reference.as_deref());
        if layout_changed || log_changed {
            self.send(
                REVISION_FILES,
                LVM_SETBKCOLOR,
                0,
                if browser.tab == Inspector::Commit {
                    INSPECT
                }
                else {
                    CANVAS
                } as isize,
            );
            self.layout();
            if browser.page == Page::History {
                if let Some(index) = browser.revision {
                    self.send(HISTORY_LIST, LVM_ENSUREVISIBLE, index, 0);
                }
            }
        }
        for id in [
            LOCAL_PAGE,
            HISTORY_PAGE_BUTTON,
            TAB_COMMIT,
            TAB_CHANGES,
            TAB_TREE,
            CHIP,
        ] {
            unsafe {
                InvalidateRect(self.control(id), null(), 0);
            }
        }
        if browser.page == Page::History {
            let revision = browser
                .log
                .as_ref()
                .and_then(|log| log.revisions.get(browser.revision?));
            if let Some(rev) = revision {
                let key = (
                    browser
                        .log
                        .as_ref()
                        .map_or(0, |log| Arc::as_ptr(log) as usize),
                    browser.revision.unwrap(),
                );
                if self.summary_key != Some(key) || log_changed {
                    self.summary_key = Some(key);
                    let author = rtf_text(&rev.author);
                    let email = rtf_text(&rev.email);
                    let date = rtf_text(&rev.date);
                    let identifier = if git {
                        "SHA"
                    }
                    else {
                        "REVISION"
                    };
                    let parents = if git && !rev.parents.is_empty() {
                        format!(
                            r"   \cf2 PARENTS   \cf1 {}",
                            rtf_text(
                                &rev.parents
                                    .iter()
                                    .map(|id| id.get(..8).unwrap_or(id))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            )
                        )
                    }
                    else {
                        String::new()
                    };
                    let refs = if rev.refs.is_empty() {
                        String::new()
                    }
                    else {
                        format!(r"   \cf2 REFS   \cf3 {}", rtf_text(&rev.refs))
                    };
                    let value = format!(
                        r"{{\rtf1\ansi\deff0{{\fonttbl{{\f0 Segoe UI;}}{{\f1 Consolas;}}}}{{\colortbl;\red231\green231\blue234;\red169\green169\blue174;\red114\green192\blue231;}}\f0\fs17\cf2 AUTHOR\par\fs21\cf1\b {author}\b0  \fs18\cf2 {email}\par {date}\par\par {identifier}   \f1\cf1 {}{parents}{refs}\f0\par\par\fs21\cf1\b {}\b0\par\fs19 {}}}",
                        rtf_text(&rev.id),
                        rtf_text(&rev.subject),
                        rtf_text(&rev.body)
                    );
                    self.rich_summary(value);
                    self.set_text(
                        REVISION_TITLE,
                        &format!(
                            "{}     {}     {}     {}",
                            rev.author,
                            rev.id.get(..8).unwrap_or(&rev.id),
                            rev.date.get(..16).unwrap_or(&rev.date),
                            rev.subject
                        ),
                    );
                }
            }
            else {
                self.summary_key = None;
                let message = browser
                    .error
                    .as_deref()
                    .unwrap_or(if browser.log.is_some() {
                        "No revisions."
                    }
                    else {
                        "Loading history…"
                    });
                self.rich_summary(format!(
                    r"{{\rtf1\ansi{{\colortbl;\red189\green189\blue194;}}\cf1 {} }}",
                    rtf_text(message)
                ));
                self.set_text(REVISION_TITLE, message);
            }
            self.set_text(
                FILES_HEADER,
                &browser.error.clone().unwrap_or_else(|| {
                    format!(
                        "Changed files ({})",
                        browser.files.as_ref().map_or(0, |files| files.nodes.len())
                    )
                }),
            );
            if browser.tab != Inspector::Commit {
                let node = browser
                    .files
                    .as_ref()
                    .and_then(|files| files.nodes.get(browser.file?));
                self.set_text(DIFF_HEADER, node.map_or("", |node| &node.file.path));
                if let Some(diff) = &browser.preview {
                    self.show_diff(diff.clone());
                }
                else {
                    self.preview(
                        browser
                            .error
                            .as_deref()
                            .unwrap_or(if browser.busy.is_some() {
                                "Loading…"
                            }
                            else {
                                ""
                            }),
                    );
                }
            }
            else if self.displayed_diff.is_some() {
                self.preview("");
            }
        }
        self.set_text(
            DIFF_MODE,
            if self.surface.borrow().split() {
                "Unified"
            }
            else {
                "Split"
            },
        );
    }

    fn rich_summary(&self, mut value: String) {
        value.push('\0');
        let options = [0u32, 0];
        self.send(
            REVISION_SUMMARY,
            WM_USER + 97,
            options.as_ptr() as usize,
            value.as_ptr() as isize,
        );
    }
    pub fn switch_diff_mode(&mut self) {
        {
            let mut data = self.surface.borrow_mut();
            if data.page == Page::Local {
                data.split_local = !data.split_local;
            }
            else {
                data.split_history = !data.split_history;
            }
        }
        let previous = self.displayed_diff.take();
        self.layout();
        self.set_text(
            DIFF_MODE,
            if self.surface.borrow().split() {
                "Unified"
            }
            else {
                "Split"
            },
        );
        if let Some(document) = previous {
            self.show_diff(document);
        }
    }
    pub fn revision_selection(&self) -> Option<usize> {
        self.selected_rows(HISTORY_LIST).first().copied()
    }
    pub fn file_selection(&self) -> Option<usize> {
        self.selected_rows(REVISION_FILES)
            .first()
            .and_then(|row| self.surface.borrow().file_rows.get(*row).copied())
    }
    pub fn reference_selection(&self) -> Option<String> {
        unsafe {
            let handle = self.send(REFS, TVM_GETNEXTITEM, TVGN_CARET as usize, 0);
            if handle == 0 {
                return None;
            }
            let mut item: TVITEMW = zeroed();
            item.mask = TVIF_PARAM;
            item.hItem = handle;
            if self.send(REFS, TVM_GETITEMW, 0, &mut item as *mut _ as isize) == 0
                || item.lParam <= 0
            {
                return None;
            }
            self.ref_history
                .as_ref()?
                .references
                .get(item.lParam as usize - 1)
                .map(|reference| reference.target.clone())
        }
    }
    fn update_references(
        &mut self,
        log: Option<&Arc<crate::vcs::history::History>>,
        git: bool,
        selected: Option<&str>,
    ) {
        let filter = self.text(REF_FILTER).to_lowercase();
        if self.refs_initialized
            && same(&self.ref_history, &log.cloned())
            && filter == self.ref_filter
        {
            return;
        }
        self.refs_initialized = true;
        self.ref_history = log.cloned();
        self.ref_filter = filter;
        self.selected_reference = selected.map(str::to_owned);
        self.pending_references = log.map_or(0, |log| log.references.len());
        self.send(REFS, WM_SETREDRAW, 0, 0);
        self.send(REFS, TVM_DELETEITEM, 0, TVI_ROOT);
        let groups: &[&str] = if git {
            &REFERENCE_GROUPS
        }
        else {
            &["Working copy"]
        };
        for (index, group) in groups.iter().enumerate() {
            self.reference_groups[index] = self.tree_item(TVI_ROOT, group, 0, true);
        }
        if !git {
            if let Some(log) = log {
                if !log.project_url.is_empty()
                    && log.project_url.to_lowercase().contains(&self.ref_filter)
                {
                    self.tree_item(self.reference_groups[0], &log.project_url, 0, false);
                    self.send(
                        REFS,
                        TVM_EXPAND,
                        TVE_EXPAND as usize,
                        self.reference_groups[0],
                    );
                }
            }
        }
        self.send(REFS, WM_SETREDRAW, 1, 0);
        self.render_reference_batch();
        if self.rendering_references() {
            unsafe {
                SetTimer(self.handle, REFERENCE_RENDER_TIMER, 10, None);
            }
        }
        unsafe {
            InvalidateRect(self.control(REFS), null(), 1);
        }
    }
    pub fn rendering_references(&self) -> bool {
        self.pending_references != 0
    }
    pub fn render_reference_batch(&mut self) {
        let deadline = Instant::now() + Duration::from_millis(4);
        self.send(REFS, WM_SETREDRAW, 0, 0);
        if let Some(history) = &self.ref_history {
            while self.pending_references > 0 {
                self.pending_references -= 1;
                let index = self.pending_references;
                let reference = &history.references[index];
                if self.ref_filter.is_empty()
                    || reference.name.to_lowercase().contains(&self.ref_filter)
                {
                    if let Some(group) = REFERENCE_GROUPS
                        .iter()
                        .position(|name| name == &reference.group)
                    {
                        let group = self.reference_groups[group];
                        let heading = format!(
                            "{} {}",
                            if reference.current {
                                "✓"
                            }
                            else {
                                "·"
                            },
                            reference.name
                        );
                        let item = self.tree_item(group, &heading, index + 1, reference.current);
                        self.send(REFS, TVM_EXPAND, TVE_EXPAND as usize, group);
                        if self.selected_reference.as_deref() == Some(&reference.target) {
                            self.send(REFS, TVM_SELECTITEM, TVGN_CARET as usize, item);
                        }
                    }
                }
                if Instant::now() >= deadline {
                    break;
                }
            }
        }
        self.send(REFS, WM_SETREDRAW, 1, 0);
        unsafe {
            InvalidateRect(self.control(REFS), null(), 0);
            if !self.rendering_references() {
                KillTimer(self.handle, REFERENCE_RENDER_TIMER);
            }
        }
    }
    fn tree_item(&self, parent: isize, text: &str, index: usize, bold: bool) -> isize {
        unsafe {
            let mut text = wide(text);
            let mut item: TVINSERTSTRUCTW = zeroed();
            item.hParent = parent;
            item.hInsertAfter = if parent == TVI_ROOT {
                TVI_LAST
            }
            else {
                TVI_FIRST
            };
            item.Anonymous.item.mask = TVIF_TEXT | TVIF_PARAM | TVIF_STATE;
            item.Anonymous.item.pszText = text.as_mut_ptr();
            item.Anonymous.item.lParam = index as isize;
            item.Anonymous.item.stateMask = TVIS_BOLD;
            item.Anonymous.item.state = if bold {
                TVIS_BOLD
            }
            else {
                0
            };
            self.send(REFS, TVM_INSERTITEMW, 0, &item as *const _ as isize)
        }
    }
}

fn same<T>(left: &Option<Arc<T>>, right: &Option<Arc<T>>) -> bool {
    match (left, right) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}
fn rtf_text(text: &str) -> String {
    let mut escaped = String::new();
    for unit in text.encode_utf16() {
        match unit {
            10 => escaped.push_str(r"\par "),
            13 => {}
            92 | 123 | 125 => {
                escaped.push('\\');
                escaped.push(unit as u8 as char);
            }
            32..=126 => escaped.push(unit as u8 as char),
            _ => {
                let _ = write!(escaped, "\\u{}?", unit as i16);
            }
        }
    }
    escaped
}

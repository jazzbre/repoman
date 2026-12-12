use super::*;
use crate::vcs::history::HistoryScope;
use windows_sys::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR,
    DWMWA_USE_IMMERSIVE_DARK_MODE,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};

pub(super) fn units(window: HWND, size: i32) -> i32 {
    size * layout_dpi(window) / 96
}

fn layout_dpi(window: HWND) -> i32 {
    unsafe { GetDpiForWindow(window).max(96) as i32 * interface_points() / 9 }
}

const REFERENCE_GROUPS: [&str; 6] = ["Branches", "Remotes", "Tags", "Stashes", "Worktrees", "Submodules"];
const TOOLBAR_BUTTON_START: i32 = 141;
const TOOLBAR_BUTTON_WIDTH: i32 = 52;
const FILE_HEADER_HEIGHT: i32 = 62;
const HISTORY_HEADER_HEIGHT: i32 = 34;
const SEQUENCE_BANNER_HEIGHT: i32 = 32;

struct Frame {
    width: i32,
    height: i32,
    side: i32,
    middle: i32,
    view_top: i32,
    history_bottom: i32,
    staged_top: i32,
    toolbar_end: i32,
    references_top: i32,
}
impl Frame {
    fn title_edges(&self) -> (i32, i32) {
        let left = (self.width / 2 - 145).max(self.toolbar_end);
        (left, (self.width / 2 + 145).min(self.workspace_left() - 4).max(left))
    }

    fn workspace_left(&self) -> i32 {
        (self.width - 180).max(self.toolbar_end)
    }

    unsafe fn new(window: HWND, data: &Surface) -> Self {
        let mut client_bounds: RECT = zeroed();
        GetClientRect(window, &mut client_bounds);
        let mut status_bounds: RECT = zeroed();
        GetClientRect(GetDlgItem(window, STATUS), &mut status_bounds);
        let dpi = layout_dpi(window);
        let width = client_bounds.right * 96 / dpi;
        let height = (client_bounds.bottom - status_bounds.bottom) * 96 / dpi;
        let side = data
            .panes
            .sidebar_width
            .unwrap_or((width * 21 / 100).min(405))
            .clamp(145, (width - 320).max(145));
        let view_top = 74;
        let files_width = ((width - side) * data.panes.files_percent / 100)
            .clamp(123, (width - side - 160).max(123));
        Self {
            width,
            height,
            side,
            middle: side + files_width,
            view_top,
            history_bottom: view_top + (height - view_top) * data.panes.history_percent / 100,
            staged_top: view_top + (height - view_top) * data.panes.unstaged_percent / 100,
            toolbar_end: TOOLBAR_BUTTON_START + TOOLBAR_BUTTON_WIDTH * data.toolbar_actions().len() as i32,
            references_top: view_top + if data.provider == Some(ProviderKind::Git) { 118 } else { 92 },
        }
    }
}
pub(super) const FULL_WIDTH_LISTS: [i32; 5] = [CHANGES, STAGED, HISTORY_LIST, REVISION_FILES, REFS];

#[derive(Clone, Copy)]
struct BackgroundBuffer {
    dc: HDC,
    bitmap: HBITMAP,
    width: i32,
    height: i32,
}

thread_local! {
    static BACKGROUND_BUFFER: Cell<BackgroundBuffer> = const {
        Cell::new(BackgroundBuffer { dc: null_mut(), bitmap: null_mut(), width: 0, height: 0 })
    };
}

pub(super) unsafe fn paint_background_buffered(window: HWND, dc: HDC, dirty: RECT, data: &Surface) {
    let mut area: RECT = zeroed();
    GetClientRect(window, &mut area);
    let mut buffer = BACKGROUND_BUFFER.get();
    if buffer.dc.is_null() {
        buffer.dc = CreateCompatibleDC(dc);
    }
    if buffer.width != area.right || buffer.height != area.bottom {
        let bitmap = CreateCompatibleBitmap(dc, area.right.max(1), area.bottom.max(1));
        SelectObject(buffer.dc, bitmap);
        DeleteObject(buffer.bitmap);
        buffer = BackgroundBuffer { bitmap, width: area.right, height: area.bottom, ..buffer };
    }
    let visible = CreateRectRgn(0, 0, 0, 0);
    if GetRandomRgn(dc, visible, SYSRGN as i32) == 1 {
        let mut origin = POINT { x: 0, y: 0 };
        ClientToScreen(window, &mut origin);
        OffsetRgn(visible, -origin.x, -origin.y);
        SelectClipRgn(buffer.dc, visible);
    }
    DeleteObject(visible);
    background(window, buffer.dc, data);
    SelectClipRgn(buffer.dc, null_mut());
    BitBlt(dc, dirty.left, dirty.top, dirty.right - dirty.left, dirty.bottom - dirty.top, buffer.dc, dirty.left, dirty.top, SRCCOPY);
    BACKGROUND_BUFFER.set(buffer);
}

pub(super) unsafe fn background(window: HWND, dc: HDC, data: &Surface) {
    let colors = palette();
    let frame = Frame::new(window, data);
    let scale = |v| units(window, v);
    let fill_region = |left, top, right, bottom, color| {
        fill(
            dc,
            rect(scale(left), scale(top), scale(right), scale(bottom)),
            color,
        )
    };
    fill_region(0, 0, frame.width, frame.height, colors.canvas);
    fill_region(0, 0, frame.width, 74, colors.chrome);
    fill_region(0, frame.view_top, frame.side, frame.height, colors.panel);
    fill_region(
        frame.side - 1,
        frame.view_top,
        frame.side,
        frame.height,
        colors.edge,
    );
    let (title_left, title_right) = frame.title_edges();
    fill_region(title_left, 2, title_right, 44, colors.panel);
    fill_region(0, 46, frame.width, 47, colors.edge);
    fill_region(0, 73, frame.width, 74, colors.edge);
    fill_region(0, frame.references_top - 1, frame.side - 1, frame.references_top, colors.edge);
    if data.page == Page::Local {
        fill_region(
            frame.side,
            frame.view_top,
            frame.middle,
            frame.view_top + FILE_HEADER_HEIGHT + data.sequence_can_skip.map_or(0, |_| SEQUENCE_BANNER_HEIGHT),
            colors.panel,
        );
        if data.sequence_can_skip.is_some() {
            fill_region(frame.side, frame.view_top, frame.middle - 1, frame.view_top + SEQUENCE_BANNER_HEIGHT, colors.inactive_selection);
        }
        let division = frame.staged_top;
        if data.shows_staging_area() {
            fill_region(frame.side, division, frame.middle, division + 30, colors.panel);
        }
        fill_region(
            frame.middle - 1,
            frame.view_top,
            frame.middle,
            frame.height,
            colors.edge,
        );
        fill_region(
            frame.middle,
            frame.view_top,
            frame.width,
            frame.view_top + 28,
            colors.panel,
        );
        fill_region(
            frame.middle,
            frame.height - 101,
            frame.width,
            frame.height,
            colors.panel,
        );
        fill_region(
            frame.middle,
            frame.height - 102,
            frame.width,
            frame.height - 101,
            colors.edge,
        );
    }
    else {
        fill_region(frame.side, frame.view_top, frame.width, frame.view_top + HISTORY_HEADER_HEIGHT, colors.panel);
        fill_region(frame.side, frame.view_top + HISTORY_HEADER_HEIGHT - 1, frame.width, frame.view_top + HISTORY_HEADER_HEIGHT, colors.edge);
        if data.bisect().is_some() {
            fill_region(frame.side, frame.view_top + HISTORY_HEADER_HEIGHT, frame.width, frame.view_top + data.history_header_height(), colors.inactive_selection);
        }
        fill_region(
            frame.side,
            frame.history_bottom,
            frame.width,
            frame.height,
            colors.inspect,
        );
        fill_region(
            frame.side,
            frame.history_bottom,
            frame.width,
            frame.history_bottom + 32,
            colors.panel,
        );
        fill_region(
            frame.side,
            frame.history_bottom,
            frame.width,
            frame.history_bottom + 1,
            colors.edge,
        );
        fill_region(
            frame.side,
            frame.history_bottom + 32,
            frame.width,
            frame.history_bottom + 33,
            colors.edge,
        );
    }
}
pub(super) unsafe fn control_color(message: u32, parameter: usize, data: isize) -> isize {
    let colors = palette();
    let id = GetDlgCtrlID(data as HWND);
    let dc = parameter as HDC;
    let color = match id {
        WORKSPACE_LABEL | REPOSITORIES => colors.chrome,
        REVISION_TITLE | FILES_HEADER => colors.inspect,
        MESSAGE | DESCRIPTION | REF_FILTER | FILE_FILTER | HISTORY_SEARCH => colors.field,
        SEQUENCE_LABEL | BISECT_LABEL => colors.inactive_selection,
        OLD_LABEL | NEW_LABEL | DIFF_HEADER => colors.canvas,
        _ => colors.panel,
    };
    SetBkColor(dc, color);
    SetTextColor(
        dc,
        if matches!(id, LOCATION | WORKSPACE_LABEL | OLD_LABEL | NEW_LABEL) {
            colors.muted
        }
        else {
            colors.ink
        },
    );
    if message == WM_CTLCOLORDLG {
        SetDCBrushColor(dc, colors.panel);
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
    let colors = palette();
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
        fill(dc, area, colors.chrome);
        fill(dc, rect(0, 0, area.right, 1), colors.edge);
        if let Some(data) = surface(GetParent(window)) {
            area.left += units(window, 10);
            label(
                dc,
                data.borrow().fonts.small,
                colors.muted,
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
    let paths = dropped_paths(parameter as HDROP);
    if !paths.is_empty() {
        queue(GetParent(window), Event::FoldersDropped(paths));
    }
    0
}

unsafe extern "system" fn file_list_drop(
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
    if let Some(path) = dropped_paths(parameter as HDROP).into_iter().next() {
        queue(GetParent(window), Event::PatchDropped(path));
    }
    0
}

unsafe fn dropped_paths(drop_handle: HDROP) -> Vec<PathBuf> {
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
    paths
}

unsafe extern "system" fn workspace_selector(
    window: HWND,
    msg: u32,
    w: usize,
    l: isize,
    _: usize,
    _: usize,
) -> isize {
    let colors = palette();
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
    fill(dc, area, colors.panel);
    if let Some(surface) = surface(GetParent(window)) {
        let data = surface.borrow();
        let index = SendMessageW(window, CB_GETCURSEL, 0, 0) as usize;
        let size = units(window, 18);
        let arrow = rect(area.right - size, area.top, area.right, area.bottom);
        label(dc, data.fonts.normal, colors.muted, "⌄", arrow, DT_CENTER);
        area.left += units(window, 6);
        area.right -= size;
        if let Some(started) = visible_activity(&data.workspace_activity, index) {
            let center = (area.top + area.bottom) / 2;
            spinner(dc, colors.accent, colors.panel, area.right - units(window, 9), center, units(window, 5), units(window, 1), started);
            area.right -= size;
        }
        if let Some(name) = data.workspaces.get(index) {
            label(dc, data.fonts.normal, colors.ink, name, area, 0);
        }
        if GetFocus() == window {
            outline(dc, &area, colors.accent);
        }
    }
    if msg == WM_PAINT {
        EndPaint(window, &paint);
    }
    0
}

// A disabled RichEdit paints the system face color over EM_SETBKGNDCOLOR. Swallowing
// WM_ENABLE keeps the theme background, and the WS_DISABLED style still blocks input.
unsafe extern "system" fn themed_when_disabled(
    window: HWND,
    msg: u32,
    w: usize,
    l: isize,
    _: usize,
    _: usize,
) -> isize {
    if msg == WM_ENABLE {
        return 0;
    }
    DefSubclassProc(window, msg, w, l)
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
            let surface = surface.borrow();
            let hint = if surface.single_message_box { "Commit message" } else { "Description" };
            label(dc, surface.fonts.normal, palette().muted, hint, area, 0);
        }
        if msg == WM_PAINT {
            ReleaseDC(window, dc);
        }
    }
    result
}

pub(super) unsafe fn paint_composited_while_dragging(window: HWND, dragging: bool) {
    let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
    let composited = WS_EX_COMPOSITED as isize;
    if (style & composited != 0) == dragging {
        return;
    }
    SetWindowLongPtrW(window, GWL_EXSTYLE, if dragging { style | composited } else { style & !composited });
    if !dragging {
        RedrawWindow(window, null(), null_mut(), RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_FRAME);
    }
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
            paint_composited_while_dragging(parent, true);
            SetCapture(window);
            0
        }
        WM_LBUTTONUP if GetCapture() == window => {
            ReleaseCapture();
            0
        }
        WM_CAPTURECHANGED => {
            paint_composited_while_dragging(parent, false);
            0
        }
        WM_ERASEBKGND => 1,
        WM_MOUSEMOVE if GetCapture() == window => {
            if let Some(surface) = surface(parent) {
                let mut point = POINT {
                    x: message_data as i16 as i32,
                    y: (message_data >> 16) as i16 as i32,
                };
                ClientToScreen(window, &mut point);
                ScreenToClient(parent, &mut point);
                let dpi = layout_dpi(parent);
                let x = point.x * 96 / dpi;
                let y = point.y * 96 / dpi;
                let mut data = surface.borrow_mut();
                let frame = Frame::new(parent, &data);
                let percent = |part: i32, whole: i32| (100 * part / whole.max(1)).clamp(16, 82);
                match control {
                    SIDEBAR_DIVIDER => {
                        data.panes.sidebar_width = Some(x.clamp(145, (frame.width - 320).max(145)));
                    }
                    FILES_DIVIDER => {
                        data.panes.files_percent = percent(x - frame.side, frame.width - frame.side)
                    }
                    INSPECTOR_DIVIDER => {
                        data.panes.history_percent =
                            percent(y - frame.view_top, frame.height - frame.view_top)
                    }
                    STAGING_DIVIDER => {
                        data.panes.unstaged_percent =
                            percent(y - frame.view_top, frame.height - frame.view_top)
                    }
                    _ => {}
                }
                queue(parent, Event::Resize);
                schedule_layout_snapshot(parent);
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
            fill(dc, area, palette().panel);
            if vertical {
                area.left = area.right / 2;
                area.right = area.left + 1;
            }
            else {
                area.top = area.bottom / 2;
                area.bottom = area.top + 1;
            }
            fill(dc, area, palette().edge);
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

pub(super) unsafe fn style_title(window: HWND) {
    let colors = palette();
    for (attribute, value) in [
        (DWMWA_USE_IMMERSIVE_DARK_MODE, u32::from(!std::ptr::eq(palette(), &LIGHT))),
        (DWMWA_CAPTION_COLOR, colors.chrome),
        (DWMWA_BORDER_COLOR, colors.edge),
        (DWMWA_TEXT_COLOR, colors.ink),
    ] {
        DwmSetWindowAttribute(
            window, attribute as u32, (&value as *const u32).cast(), size_of::<u32>() as u32,
        );
    }
}

impl Window {
    pub fn set_appearance(&mut self, appearance: &Appearance) {
        if self.appearance == *appearance {
            return;
        }
        let fonts_changed = self.appearance.interface_font != appearance.interface_font
            || self.appearance.diff_font != appearance.diff_font;
        let split = self.surface.borrow().split();
        if !split && self.displayed_diff.is_some() && self.restore_diff_position.is_none() {
            self.restore_diff_position = Some(self.text_position(DIFF));
        }
        set_drawing_appearance(appearance);
        self.appearance = appearance.clone();
        self.diff_header = diff_header(appearance);
        self.summary_key = None;
        unsafe {
            let (previous_fonts, previous_brush) = {
                let mut surface = self.surface.borrow_mut();
                let old_fonts = fonts_changed.then(|| {
                    std::mem::replace(&mut surface.fonts, fonts::Fonts::new(self.handle, appearance))
                });
                let old_brush = std::mem::replace(
                    &mut surface.chrome, CreateSolidBrush(palette().chrome),
                );
                (old_fonts, old_brush)
            };
            self.style_controls(fonts_changed);
            drop(previous_fonts);
            DeleteObject(previous_brush);
        }
        if let Some(document) = &self.displayed_diff {
            self.size_diff_columns(document);
            if !split {
                self.render_unified_diff();
            }
        }
        else {
            let message = self.surface.borrow().message.clone();
            self.preview(&message);
        }
        self.layout();
        unsafe { RedrawWindow(self.handle, null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_FRAME) };
    }

    unsafe fn style_controls(&self, fonts_changed: bool) {
        let colors = palette();
        style_title(self.handle);
        let menu_items = {
            let surface = self.surface.borrow();
            menu::configure(self.handle, surface.fonts.normal, surface.chrome, [self.file_list_menu, self.history_menu])
        };
        self.surface.borrow_mut().menu_items = menu_items;
        let selected = match self.appearance.scheme {
            ColorScheme::Dark => DARK_SCHEME,
            ColorScheme::Light => LIGHT_SCHEME,
            ColorScheme::Repo => REPO_SCHEME,
        };
        CheckMenuRadioItem(GetMenu(self.handle), DARK_SCHEME as u32, REPO_SCHEME as u32, selected as u32, MF_BYCOMMAND);
        DrawMenuBar(self.handle);
        let data = self.surface.borrow();
        if fonts_changed {
            let mut control = GetWindow(self.handle, GW_CHILD);
            while !control.is_null() {
                let font = match GetDlgCtrlID(control) {
                    TITLE | SIDEBAR_TITLE | CHANGES_LABEL | STAGED_LABEL | BRANCH_LABEL | HISTORY_TITLE => data.fonts.bold,
                    STATUS | LOCATION | WORKSPACE_LABEL | OLD_LABEL | NEW_LABEL => data.fonts.small,
                    DIFF | SPLIT_OLD | SPLIT_NEW => data.fonts.mono,
                    _ => data.fonts.normal,
                };
                SendMessageW(control, WM_SETFONT, font as usize, 0);
                control = GetWindow(control, GW_HWNDNEXT);
            }
        }
        let theme = explorer_theme();
        for id in [CHANGES, STAGED, HISTORY_LIST, REVISION_FILES, SPLIT_OLD, SPLIT_NEW, REFS] {
            SetWindowTheme(self.control(id), theme, null());
            let background = if id == REVISION_FILES && data.tab == Inspector::Commit {
                colors.inspect
            }
            else if id == REFS {
                colors.panel
            }
            else {
                colors.canvas
            };
            self.send(id, LVM_SETBKCOLOR, 0, background as isize);
            self.send(id, LVM_SETTEXTBKCOLOR, 0, background as isize);
            self.send(id, LVM_SETTEXTCOLOR, 0, colors.ink as isize);
        }
        for id in [WORKSPACE, REPOSITORIES, DIFF, REVISION_SUMMARY, MESSAGE, DESCRIPTION, REF_FILTER, FILE_FILTER, HISTORY_SEARCH] {
            SetWindowTheme(self.control(id), theme, null());
        }
        self.send(REPOSITORIES, LB_SETITEMHEIGHT, 0, units(self.handle, 25) as isize);
        self.send(REPOSITORIES, LB_SETCOLUMNWIDTH, units(self.handle, 138) as usize, 0);
        for part in [0, usize::MAX] {
            self.send(WORKSPACE, CB_SETITEMHEIGHT, part, units(self.handle, 18) as isize);
        }
        self.send(DIFF, WM_USER + 67, 0, colors.canvas as isize);
        self.send(REVISION_SUMMARY, WM_USER + 67, 0, colors.inspect as isize);
        self.send(STATUS, SB_SETBKCOLOR, 0, colors.chrome as isize);
    }

    pub(super) unsafe fn configure(&self) {
        for id in [CHANGES, STAGED, REFS, HISTORY_LIST, REVISION_FILES] {
            SetWindowSubclass(self.control(id), Some(context::context_mouse), id as usize, 0);
        }
        for id in [CHANGES, STAGED] {
            SetWindowSubclass(self.control(id), Some(file_list_drop), 2, 0);
            DragAcceptFiles(self.control(id), 1);
        }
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
        for id in [
            CHANGES,
            STAGED,
            HISTORY_LIST,
            REVISION_FILES,
            SPLIT_OLD,
            SPLIT_NEW,
            REFS,
        ] {
            let list = self.control(id);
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
                SetWindowSubclass(list, Some(diff_scroll), 1, 0);
            }
        }
        for id in [MESSAGE, DESCRIPTION] {
            dialog::style_edit(self.control(id));
        }
        for (id, hint) in [(MESSAGE, "Commit subject"), (DESCRIPTION, "Description")] {
            self.send(id, 0x1501, 1, wide(hint).as_ptr() as isize);
            self.send(
                id,
                EM_SETMARGINS,
                3,
                (units(self.handle, 6) * 65537) as isize,
            );
        }
        for (id, cue) in [
            (REF_FILTER, "Filter references"),
            (FILE_FILTER, "Filter files"),
            (HISTORY_SEARCH, "Search SHA, branch, author, message or path"),
        ] {
            self.send(id, 0x1501, 1, wide(cue).as_ptr() as isize);
            self.send(
                id,
                EM_SETMARGINS,
                3,
                (units(self.handle, filter_box::SEARCH_MARGIN) | units(self.handle, filter_box::BUTTONS_MARGIN) << 16) as isize,
            );
            SetWindowSubclass(self.control(id), Some(filter_box::filter_box), 1, 0);
        }
        for id in [DIFF, REVISION_SUMMARY] {
            self.send(id, WM_USER + 53, 0, 2 * 1024 * 1024);
            SetWindowSubclass(self.control(id), Some(themed_when_disabled), 1, 0);
        }
        for id in [DIFF, SPLIT_OLD, SPLIT_NEW] {
            SetWindowSubclass(self.control(id), Some(patch::diff_pointer), 2, 0);
        }
        SetWindowSubclass(self.control(REPOSITORIES), Some(repository_tab_strip), 1, 0);
        SetWindowSubclass(self.control(WORKSPACE), Some(workspace_selector), 1, 0);
        SetWindowSubclass(self.control(DESCRIPTION), Some(description_hint), 1, 0);
        SetWindowTheme(self.control(STATUS), w!(""), w!(""));
        SetWindowSubclass(self.control(STATUS), Some(status_proc), 1, 0);
        self.style_controls(true);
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

    fn place_control(&self, id: i32, x: i32, y: i32, width: i32, height: i32) {
        let scale = |value| units(self.handle, value);
        let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS;
        if let Some(index) = FULL_WIDTH_LISTS.iter().position(|list| *list == id) {
            let mut targets = self.list_target_widths.get();
            targets[index] = scale(width.max(1));
            self.list_target_widths.set(targets);
        }
        unsafe {
            let batch = self.pending_moves.get();
            if batch.is_null() {
                SetWindowPos(self.control(id), null_mut(), scale(x), scale(y), scale(width.max(1)), scale(height.max(1)), flags);
            }
            else {
                self.pending_moves.set(DeferWindowPos(batch, self.control(id), null_mut(), scale(x), scale(y),
                    scale(width.max(1)), scale(height.max(1)), flags));
            }
        }
    }

    fn set_column_width_quietly(&self, id: i32, width: i32) {
        // A visible list repaints synchronously on every column change; the move already invalidated it.
        self.send(id, WM_SETREDRAW, 0, 0);
        self.send(id, LVM_SETCOLUMNWIDTH, 0, width as isize);
        self.send(id, WM_SETREDRAW, 1, 0);
        unsafe { InvalidateRect(self.control(id), null(), 0) };
    }

    fn size_history_list(&self, frame: &Frame, more: bool) {
        let reserved = if more { 24 } else { 0 };
        let top = frame.view_top + self.surface.borrow().history_header_height();
        self.place_control(HISTORY_LIST, frame.side, top, frame.width - frame.side, frame.history_bottom - top - reserved);
    }

    pub fn layout(&self) {
        unsafe {
            self.send(STATUS, WM_SIZE, 0, 0);
            self.pending_moves.set(BeginDeferWindowPos(64));
            self.list_target_widths.set([0; FULL_WIDTH_LISTS.len()]);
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
            let place = |id, x, y, width, height| self.place_control(id, x, y, width, height);
            place(ADD_REPO, 8, 1, 69, 44);
            place(REFRESH, 80, 1, 58, 44);
            let supported = surface.toolbar_actions();
            for (id, action) in TOOLBAR_BUTTONS {
                let position = supported.iter().position(|supported_action| *supported_action == action);
                if let Some(position) = position {
                    let left = TOOLBAR_BUTTON_START + position as i32 * TOOLBAR_BUTTON_WIDTH;
                    place(id, left, 1, TOOLBAR_BUTTON_WIDTH - 2, 44);
                }
                self.visible(id, position.is_some());
            }
            let (title_left, title_right) = frame.title_edges();
            self.visible(TITLE, title_right - title_left > 8);
            self.visible(LOCATION, title_right - title_left > 8);
            place(TITLE, title_left, 3, title_right - title_left, 20);
            place(LOCATION, title_left + 4, 23, title_right - title_left - 8, 18);
            let workspace_left = frame.workspace_left();
            place(WORKSPACE_LABEL, workspace_left + 1, 2, width - workspace_left - 11, 16);
            place(WORKSPACE, workspace_left, 18, width - workspace_left - 10, 240);
            place(REPOSITORIES, 0, 47, width, 26);
            place(SIDEBAR_TITLE, 14, content_top + 7, side - 26, 21);
            place(LOCAL_PAGE, 5, content_top + 34, side - 10, 25);
            place(HISTORY_PAGE_BUTTON, 5, content_top + 60, side - 10, 25);
            self.visible(REFLOG_PAGE, surface.provider == Some(ProviderKind::Git));
            place(REFLOG_PAGE, 5, content_top + 86, side - 10, 25);
            let references_top = frame.references_top;
            place(BRANCH_LABEL, 13, references_top + 10, side - 25, 17);
            place(REF_FILTER, 8, references_top + 32, side - 16, 23);
            place(
                REFS,
                5,
                references_top + 63,
                side - 10,
                height - references_top - 66,
            );
            for id in [
                FILE_FILTER,
                CHANGES_LABEL,
                FILE_LIST_MENU,
                CHANGES,
                PREPARE,
                DESCRIPTION,
                COMMIT,
            ] {
                self.visible(id, local_changes);
            }
            self.visible(MESSAGE, local_changes && !surface.single_message_box);
            for id in [AMEND, PUSH_AFTER_COMMIT] {
                self.visible(id, local_changes && surface.provider == Some(ProviderKind::Git));
            }
            let sequence = surface.sequence_can_skip.filter(|_| local_changes);
            for id in [SEQUENCE_LABEL, CONTINUE_SEQUENCE, ABORT_SEQUENCE] {
                self.visible(id, sequence.is_some());
            }
            self.visible(SKIP_SEQUENCE, sequence == Some(true));
            let bisect = surface.bisect().filter(|_| !local_changes);
            let testing = bisect.is_some_and(|bisect| !bisect.found());
            for id in [BISECT_LABEL, BISECT_RESET] {
                self.visible(id, bisect.is_some());
            }
            for id in [BISECT_GOOD, BISECT_BAD, BISECT_SKIP] {
                self.visible(id, testing);
            }
            for id in [STAGED_LABEL, STAGED, UNSTAGE] {
                self.visible(id, local_changes && surface.shows_staging_area());
            }
            for id in [
                HISTORY_LIST,
                HISTORY_TITLE,
                HISTORY_SEARCH,
                TAB_COMMIT,
                TAB_CHANGES,
                TAB_TREE,
                REVISION_FILES,
            ] {
                self.visible(id, !local_changes);
            }
            let history_options = surface.provider.is_some();
            self.visible(HISTORY_MENU, !local_changes && history_options);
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
                let banner = if sequence.is_some() { SEQUENCE_BANNER_HEIGHT } else { 0 };
                let mut button_right = files_edge - 8;
                for (id, width) in [(ABORT_SEQUENCE, 62), (SKIP_SEQUENCE, 52), (CONTINUE_SEQUENCE, 72)] {
                    if id != SKIP_SEQUENCE || sequence == Some(true) {
                        place(id, button_right - width, content_top + 5, width, 22);
                        button_right -= width + 4;
                    }
                }
                place(SEQUENCE_LABEL, side + 9, content_top + 8, button_right - side - 13, 18);
                let files_top = content_top + banner;
                let header_top = files_top + FILE_HEADER_HEIGHT - 30;
                place(FILE_FILTER, side + 8, files_top + 5, files_edge - side - 16, 23);
                place(
                    CHANGES_LABEL,
                    side + 9,
                    header_top + 3,
                    files_edge - side - 121,
                    24,
                );
                place(PREPARE, files_edge - 78, header_top + 4, 70, 21);
                place(FILE_LIST_MENU, files_edge - 109, header_top + 4, 27, 21);
                place(
                    CHANGES,
                    side,
                    files_top + FILE_HEADER_HEIGHT,
                    files_edge - side - 1,
                    if surface.shows_staging_area() {
                        staged_top - files_top - FILE_HEADER_HEIGHT
                    }
                    else {
                        height - files_top - FILE_HEADER_HEIGHT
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
                let description_top = if surface.single_message_box { height - 92 } else { height - 68 };
                place(DESCRIPTION, files_edge + 10, description_top, width - files_edge - 20, height - 32 - description_top);
                place(COMMIT, width - 149, height - 27, 139, 22);
                place(AMEND, files_edge + 10, height - 27, 90, 22);
                place(PUSH_AFTER_COMMIT, files_edge + 104, height - 27, 150, 22);
                (files_edge, content_top + 28, height - 102)
            }
            else {
                let more = surface.log.as_ref().is_some_and(|log| log.more);
                let search_right = if history_options { width - 44 } else { width - 8 };
                let title_width = if surface.log.as_ref().is_some_and(|log| log.searched_back_to.is_some()) { 360 } else { 240 };
                place(HISTORY_TITLE, side + 9, content_top + 8, title_width, 20);
                place(HISTORY_SEARCH, side + title_width + 16, content_top + 5, search_right - side - title_width - 16, 23);
                place(HISTORY_MENU, width - 36, content_top + 6, 27, 21);
                let banner_top = content_top + HISTORY_HEADER_HEIGHT;
                let mut button_right = width - 8;
                for (id, width) in [(BISECT_RESET, 62), (BISECT_SKIP, 52), (BISECT_BAD, 52), (BISECT_GOOD, 56)] {
                    place(id, button_right - width, banner_top + 5, width, 22);
                    button_right -= width + 4;
                }
                place(BISECT_LABEL, side + 9, banner_top + 8, button_right - side - 13, 18);
                self.size_history_list(&frame, more);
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
            self.visible(STAGING_DIVIDER, local_changes && surface.shows_staging_area());
            place(STAGING_DIVIDER, side, staged_top - 2, files_edge - side, 3);
            // Changing a column width is slow, and a column wider than its shrinking list shows a
            // horizontal scroll bar for a frame, so shrink before the move and grow after it.
            let placed_lists = FULL_WIDTH_LISTS.into_iter().zip(self.list_target_widths.get()).filter(|(_, target)| *target > 0);
            for (id, target_width) in placed_lists.clone() {
                let list = self.control(id);
                let (mut outer, mut inner): (RECT, RECT) = (zeroed(), zeroed());
                GetWindowRect(list, &mut outer);
                GetClientRect(list, &mut inner);
                let target_column = (target_width - (outer.right - outer.left - inner.right)).max(1);
                if target_column < self.send(id, LVM_GETCOLUMNWIDTH, 0, 0) as i32 {
                    self.set_column_width_quietly(id, target_column);
                }
            }
            let batch = self.pending_moves.replace(null_mut());
            if !batch.is_null() {
                EndDeferWindowPos(batch);
            }
            for (id, _) in placed_lists {
                let mut area: RECT = zeroed();
                GetClientRect(self.control(id), &mut area);
                if area.right.max(1) != self.send(id, LVM_GETCOLUMNWIDTH, 0, 0) as i32 {
                    self.set_column_width_quietly(id, area.right.max(1));
                }
            }
            InvalidateRect(self.handle, null(), 0);
        }
    }

    pub fn display_browser(&mut self, browser: &Browser, provider: Option<ProviderKind>, name: &str, reference_regex: bool) {
        let colors = palette();
        let git = provider.is_none_or(|kind| kind == ProviderKind::Git);
        if self.surface.borrow().provider != provider {
            self.refs_initialized = false;
        }
        let more = browser.log.as_ref().is_some_and(|log| log.more);
        let (layout_changed, pagination_changed, log_changed, files_changed, revision_changed, file_selection_changed) = {
            let d = self.surface.borrow();
            (
                d.page != browser.page || d.tab != browser.tab || d.provider != provider || d.reflog != (browser.scope == HistoryScope::Reflog)
                    || d.bisect().map(|bisect| bisect.found()) != browser.log.as_ref().and_then(|log| log.bisect.as_ref()).map(|bisect| bisect.found())
                    || d.log.as_ref().is_some_and(|log| log.searched_back_to.is_some()) != browser.log.as_ref().is_some_and(|log| log.searched_back_to.is_some()),
                d.log.as_ref().is_some_and(|log| log.more) != more,
                !same(&d.log, &browser.log),
                !same(&d.files, &browser.files) || d.expanded != browser.expanded,
                d.revision != browser.revision,
                d.selected_file != browser.file,
            )
        };
        let summary_position = if log_changed && browser.page == Page::History && browser.tab == Inspector::Commit {
            let previous = self.surface.borrow();
            let same_revision = previous.log.as_ref().zip(browser.log.as_ref()).is_some_and(|(old, new)| {
                old.project_url == new.project_url && previous.revision.and_then(|index| old.revisions.get(index))
                    .zip(browser.revision.and_then(|index| new.revisions.get(index)))
                    .is_some_and(|(old, new)| old.id == new.id)
            });
            same_revision.then(|| self.text_position(REVISION_SUMMARY))
        }
        else {
            None
        };
        {
            let mut data = self.surface.borrow_mut();
            data.page = browser.page;
            data.reflog = browser.scope == HistoryScope::Reflog;
            data.tab = browser.tab;
            data.provider = provider;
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
        let displayed_scope = browser.log.as_ref().map_or(&browser.scope, |log| &log.scope);
        match (&browser.page, displayed_scope) {
            (Page::History, HistoryScope::File(path)) => self.set_text(SIDEBAR_TITLE, &format!("File history · {path}")),
            _ => self.set_text(SIDEBAR_TITLE, name),
        }
        let scope_name = match displayed_scope {
            HistoryScope::All if git => "All Commits",
            HistoryScope::All => "All Revisions",
            HistoryScope::Reference(reference) => ["refs/heads/", "refs/remotes/", "refs/tags/"]
                .into_iter()
                .find_map(|prefix| reference.strip_prefix(prefix))
                .unwrap_or(reference),
            HistoryScope::File(path) => crate::ui::working_files::filename(path),
            HistoryScope::Reflog => "Reflog",
        };
        let history_title = match &browser.log {
            Some(log) => {
                let count = format!("{}{}", log.revisions.len(), if log.more { "+" } else { "" });
                if log.filter.is_searching() {
                    match &log.searched_back_to {
                        Some(oldest) => format!("{scope_name} · {count} found · back to {oldest}"),
                        None => format!("{scope_name} · {count} found"),
                    }
                }
                else {
                    format!("{scope_name} ({count})")
                }
            }
            None => scope_name.to_owned(),
        };
        let changes_tab = if browser.comparison().is_some() { "Comparison" } else { "Changes" };
        if self.text(TAB_CHANGES) != changes_tab {
            self.set_text(TAB_CHANGES, changes_tab);
            unsafe { InvalidateRect(self.control(TAB_CHANGES), null(), 0); }
        }
        if self.text(HISTORY_TITLE) != history_title {
            self.set_text(HISTORY_TITLE, &history_title);
        }
        let bisect_text = browser.log.as_ref().and_then(|log| log.bisect.as_ref()).map(|bisect| bisect.description()).unwrap_or_default();
        if self.text(BISECT_LABEL) != bisect_text {
            self.set_text(BISECT_LABEL, &bisect_text);
        }
        if layout_changed {
            let (inspector, history, older) = match provider {
                Some(ProviderKind::Svn) => ("Revision", "All Revisions", "Load older revisions"),
                _ => ("Commit", "All Commits", "Load older commits"),
            };
            self.set_text(TAB_COMMIT, inspector);
            self.set_text(HISTORY_PAGE_BUTTON, history);
            self.set_text(LOAD_MORE, older);
        }
        if log_changed || layout_changed
            || (revision_changed && self.history_selection().0 != browser.revision)
        {
            let count = browser.log.as_ref().map_or(0, |log| log.revisions.len());
            let selected = if browser.selected_revisions.is_empty() {
                browser.revision.as_slice()
            }
            else {
                browser.selected_revisions.as_slice()
            };
            self.set_rows(HISTORY_LIST, count, selected);
            if let Some(revision) = browser.revision {
                let focus = LVITEMW { stateMask: LVIS_FOCUSED, state: LVIS_FOCUSED, ..unsafe { zeroed() } };
                self.send(HISTORY_LIST, LVM_SETITEMSTATE, revision, &focus as *const _ as isize);
                self.send(HISTORY_LIST, LVM_ENSUREVISIBLE, revision, 0);
            }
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
        let selected_reference = match &browser.scope {
            HistoryScope::Reference(reference) | HistoryScope::File(reference) => Some(reference.as_str()),
            HistoryScope::All | HistoryScope::Reflog => None,
        };
        self.update_references(browser.log.as_ref(), git, selected_reference, &browser.reference_toggles, reference_regex);
        if layout_changed {
            self.send(
                REVISION_FILES,
                LVM_SETBKCOLOR,
                0,
                if browser.tab == Inspector::Commit {
                    colors.inspect
                }
                else {
                    colors.canvas
                } as isize,
            );
            self.layout();
            for id in [LOCAL_PAGE, HISTORY_PAGE_BUTTON, REFLOG_PAGE, TAB_COMMIT, TAB_CHANGES, TAB_TREE] {
                unsafe { InvalidateRect(self.control(id), null(), 0); }
            }
        }
        else if pagination_changed && browser.page == Page::History {
            let frame = unsafe { Frame::new(self.handle, &self.surface.borrow()) };
            self.size_history_list(&frame, more);
            self.visible(LOAD_MORE, more);
        }
        if layout_changed || log_changed || revision_changed {
            unsafe { InvalidateRect(self.control(CHIP), null(), 0); }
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
                        r"{{\rtf1\ansi\deff0{}{}\f0\fs{small}\cf2 AUTHOR\par\fs{heading}\cf1\b {author}\b0  \fs{normal}\cf2 {email}\par {date}\par\par {identifier}   \f1\fs{code}\cf1 {}{parents}{refs}\f0\par\par\fs{heading}\cf1\b {}\b0\par\fs{body} {}}}",
                        font_table(&self.appearance), rtf_color_table(&[colors.ink, colors.muted, colors.accent]),
                        rtf_text(&rev.id),
                        rtf_text(&rev.subject),
                        rtf_text(&rev.body),
                        small = self.appearance.interface_font.points * 2 - 1,
                        normal = self.appearance.interface_font.points * 2,
                        body = self.appearance.interface_font.points * 2 + 1,
                        heading = self.appearance.interface_font.points * 2 + 3,
                        code = self.appearance.diff_font.points * 2,
                    );
                    self.set_rich_text(REVISION_SUMMARY, value);
                    if let Some(position) = &summary_position {
                        self.restore_text_position(REVISION_SUMMARY, position);
                    }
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
                    .log_error
                    .as_deref()
                    .or(browser.error.as_deref())
                    .unwrap_or(if browser.log.is_some() {
                        "No revisions."
                    }
                    else {
                        "Loading history…"
                    });
                self.set_rich_text(REVISION_SUMMARY, format!(
                    r"{{\rtf1\ansi{}{}\f0\fs{}\cf1 {} }}",
                    font_table(&self.appearance), rtf_color_table(&[colors.muted]),
                    self.appearance.interface_font.points * 2,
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
            if let Some(comparison) = browser.comparison().filter(|_| browser.tab == Inspector::Changes) {
                let short = |id: &str| id.strip_prefix("refs/heads/").or_else(|| id.strip_prefix("refs/remotes/")).unwrap_or(id).chars().take(if id.starts_with("refs/") { usize::MAX } else { 8 }).collect::<String>();
                let target = comparison.target.as_deref().map_or_else(|| "local changes".to_owned(), short);
                self.set_text(REVISION_TITLE, &format!("Comparing {} with {target}", short(&comparison.base)));
            }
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

    pub(super) fn set_rich_text(&self, id: i32, mut value: String) {
        value.push('\0');
        let options = [0u32, 0];
        self.send(
            id,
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
    pub fn history_selection(&self) -> (Option<usize>, Vec<usize>) {
        let rows = self.selected_rows(HISTORY_LIST);
        let focused = usize::try_from(self.send(HISTORY_LIST, LVM_GETNEXTITEM, usize::MAX, LVNI_FOCUSED as isize)).ok();
        let detail = focused.filter(|row| rows.contains(row)).or_else(|| rows.first().copied());
        (detail, rows)
    }
    pub fn file_selection(&self) -> Option<usize> {
        self.selected_rows(REVISION_FILES)
            .first()
            .and_then(|row| self.surface.borrow().file_rows.get(*row).copied())
    }
    pub fn reference_selection(&self) -> Option<String> {
        self.reference_at_row(*self.selected_rows(REFS).first()?)
    }

    fn reference_at_row(&self, row: usize) -> Option<String> {
        let surface = self.surface.borrow();
        let ReferenceRow::Reference { index, .. } = *surface.reference_rows.get(row)? else {
            return None;
        };
        let log = surface.reference_log.as_ref()?;
        let reference = log.references.get(index)?;
        if reference.group != "Worktrees" {
            return Some(reference.target.clone());
        }
        let worktree = log.worktrees.iter().find(|worktree| worktree.path == reference.target)?;
        Some(worktree.branch.as_ref().map_or_else(|| "HEAD".to_owned(), |branch| format!("refs/heads/{branch}")))
    }

    fn update_references(
        &mut self,
        log: Option<&Arc<crate::vcs::history::History>>,
        git: bool,
        selected: Option<&str>,
        toggles: &std::collections::HashSet<String>,
        reference_regex: bool,
    ) {
        let filter = (self.text(REF_FILTER), reference_regex);
        let compiled = crate::vcs::compile_search(&filter.0, reference_regex);
        self.show_search(SearchBox::References, reference_regex, compiled.is_err());
        let filter = if compiled.is_ok() { filter } else { self.ref_filter.clone() };
        let unchanged = self.refs_initialized
            && filter == self.ref_filter
            && *toggles == self.reference_toggles
            && match (self.surface.borrow().reference_log.as_ref(), log) {
                (Some(previous), Some(next)) => Arc::ptr_eq(&previous.references, &next.references)
                    && Arc::ptr_eq(&previous.submodules, &next.submodules)
                    && previous.project_url == next.project_url,
                (None, None) => true,
                _ => false,
            };
        self.surface.borrow_mut().reference_log = log.cloned();
        let selection_changed = self.selected_reference.as_deref() != selected;
        self.selected_reference = selected.map(str::to_owned);
        if !unchanged {
            self.reference_toggles.clone_from(toggles);
            self.refs_initialized = true;
            if let Ok(pattern) = compiled {
                self.ref_pattern = pattern;
            }
            self.ref_filter = filter;
            self.reference_git = git;
            self.rebuild_reference_rows(true);
        }
        else if selection_changed {
            self.select_reference_row(true, self.selected_rows(REFS).first().copied());
        }
    }

    fn rebuild_reference_rows(&mut self, scroll_to_top: bool) {
        let previous_row = self.selected_rows(REFS).first().copied();
        {
            let mut surface = self.surface.borrow_mut();
            let Surface { reference_rows: rows, reference_log, collapsed_reference_groups: collapsed, .. } = &mut *surface;
            rows.clear();
            if let Some(log) = reference_log.as_ref() {
                let groups: &[&'static str] = match (self.reference_git, log.submodules.is_empty()) {
                    (true, true) => &REFERENCE_GROUPS[..5],
                    (true, false) => &REFERENCE_GROUPS,
                    (false, _) => &["Working copy"],
                };
                for group in groups {
                    rows.push(ReferenceRow::Group(group));
                    if collapsed.contains(group) {
                        continue;
                    }
                    if !self.reference_git {
                        if !log.project_url.is_empty() && self.ref_pattern.as_ref().is_none_or(|pattern| pattern.is_match(&log.project_url)) {
                            rows.push(ReferenceRow::ProjectUrl);
                        }
                        continue;
                    }
                    let references = &log.references;
                    let member_count = if *group == "Submodules" { log.submodules.len() } else { references.len() };
                    let mut members: Vec<usize> = (0..member_count)
                        .filter(|&index| {
                            (*group == "Submodules" || references[index].group == *group)
                                && self.ref_pattern.as_ref().is_none_or(|pattern| pattern.is_match(log.tree_name(group, index)))
                        })
                        .collect();
                    if matches!(*group, "Stashes" | "Worktrees") {
                        members.iter().for_each(|&index| rows.push(ReferenceRow::Reference { index, depth: 0 }));
                        continue;
                    }
                    members.sort_by(|&left, &right| reference_order(log.tree_name(group, left), log.tree_name(group, right)));
                    let filtering = self.ref_pattern.is_some();
                    let toggles = &self.reference_toggles;
                    let current_branch = references
                        .iter()
                        .find(|reference| reference.group == *group && reference.current)
                        .map(|reference| reference.name.as_str());
                    let expanded = |folder: &str| {
                        let opened_by_default = current_branch
                            .and_then(|name| name.strip_prefix(folder))
                            .is_some_and(|rest| rest.starts_with('/'));
                        filtering || toggles.contains(&format!("{group}/{folder}")) != opened_by_default
                    };
                    push_reference_tree(rows, log, group, &members, expanded);
                }
            }
        }
        let count = self.surface.borrow().reference_rows.len();
        SYNCING_REFERENCE_LIST.set(true);
        self.set_row_selection(REFS, count, &[], false, false);
        if scroll_to_top && count > 0 {
            self.send(REFS, LVM_ENSUREVISIBLE, 0, 0);
        }
        SYNCING_REFERENCE_LIST.set(false);
        self.select_reference_row(scroll_to_top, previous_row);
    }

    fn select_reference_row(&self, reveal: bool, previous_row: Option<usize>) {
        let keeps_previous_row = self.selected_reference.is_some()
            && previous_row.is_some_and(|row| self.reference_at_row(row) == self.selected_reference);
        let row = if keeps_previous_row {
            previous_row
        }
        else {
            let surface = self.surface.borrow();
            let log = surface.reference_log.as_ref();
            self.selected_reference.as_deref().and_then(|target| {
                surface.reference_rows.iter().position(|row| match row {
                    ReferenceRow::Reference { index, .. } => log
                        .and_then(|log| log.references.get(*index))
                        .is_some_and(|reference| reference.target == target),
                    ReferenceRow::Submodule { index, .. } => log
                        .and_then(|log| log.submodules.get(*index))
                        .is_some_and(|submodule| submodule.path == target),
                    _ => false,
                })
            })
        };
        if self.selected_rows(REFS).first().copied() == row {
            return;
        }
        let count = self.surface.borrow().reference_rows.len();
        SYNCING_REFERENCE_LIST.set(true);
        self.set_row_selection(REFS, count, row.as_slice(), false, reveal);
        SYNCING_REFERENCE_LIST.set(false);
    }

    pub fn toggle_reference_group(&mut self, row: usize, expand: Option<bool>) -> Option<String> {
        let clicked = self.surface.borrow().reference_rows.get(row).copied();
        let mut folder_key = None;
        match clicked {
            Some(ReferenceRow::Group(group)) => {
                let mut surface = self.surface.borrow_mut();
                let collapsed = &mut surface.collapsed_reference_groups;
                let is_collapsed = collapsed.contains(&group);
                if expand.is_some_and(|expand| expand != is_collapsed) {
                    return None;
                }
                if is_collapsed {
                    collapsed.retain(|name| *name != group);
                }
                else {
                    collapsed.push(group);
                }
            }
            Some(ReferenceRow::Folder { group, index, end, expanded, .. }) if self.ref_pattern.is_none() => {
                if expand.is_some_and(|expand| expand == expanded) {
                    return None;
                }
                let surface = self.surface.borrow();
                let key = format!("{group}/{}", surface.reference_log.as_ref()?.tree_name(group, index).get(..end as usize)?);
                if !self.reference_toggles.remove(&key) {
                    self.reference_toggles.insert(key.clone());
                }
                folder_key = Some(key);
            }
            _ => return None,
        }
        self.rebuild_reference_rows(false);
        let focus = LVITEMW {
            stateMask: LVIS_FOCUSED,
            state: LVIS_FOCUSED,
            ..unsafe { zeroed() }
        };
        SYNCING_REFERENCE_LIST.set(true);
        self.send(REFS, LVM_SETITEMSTATE, row, &focus as *const _ as isize);
        SYNCING_REFERENCE_LIST.set(false);
        folder_key
    }
}

fn reference_order(left: &str, right: &str) -> std::cmp::Ordering {
    let left_depth = left.matches('/').count();
    let right_depth = right.matches('/').count();
    for (depth, (left_segment, right_segment)) in left.split('/').zip(right.split('/')).enumerate() {
        let (left_leaf, right_leaf) = (depth == left_depth, depth == right_depth);
        if left_leaf != right_leaf {
            return left_leaf.cmp(&right_leaf);
        }
        let order = left_segment
            .bytes()
            .map(|byte| byte.to_ascii_lowercase())
            .cmp(right_segment.bytes().map(|byte| byte.to_ascii_lowercase()))
            .then_with(|| left_segment.cmp(right_segment));
        if order.is_ne() {
            return order;
        }
    }
    left_depth.cmp(&right_depth)
}

fn push_reference_tree(
    rows: &mut Vec<ReferenceRow>,
    log: &crate::vcs::history::History,
    group: &'static str,
    members: &[usize],
    expanded: impl Fn(&str) -> bool,
) {
    let mut open_folders: Vec<(&str, bool)> = Vec::new();
    for &index in members {
        let name = log.tree_name(group, index);
        let segments: Vec<&str> = name.split('/').collect();
        let folders = &segments[..segments.len() - 1];
        let shared = open_folders
            .iter()
            .zip(folders)
            .take_while(|((open, _), folder)| open == *folder)
            .count();
        open_folders.truncate(shared);
        let mut end: usize = folders[..shared].iter().map(|folder| folder.len() + 1).sum();
        for (depth, folder) in folders.iter().enumerate().skip(shared) {
            end += folder.len();
            let folder_expanded = expanded(&name[..end]);
            if open_folders.iter().all(|(_, open)| *open) {
                rows.push(ReferenceRow::Folder { group, index, depth: depth as u8, end: end as u16, expanded: folder_expanded });
            }
            open_folders.push((folder, folder_expanded));
            end += 1;
        }
        if open_folders.iter().all(|(_, open)| *open) {
            let depth = folders.len() as u8;
            rows.push(if group == "Submodules" { ReferenceRow::Submodule { index, depth } } else { ReferenceRow::Reference { index, depth } });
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
pub(super) fn rtf_text(text: &str) -> String {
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

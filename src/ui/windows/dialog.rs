use super::*;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;

thread_local! { pub(super) static DIALOG_FONT: Cell<HFONT> = const { Cell::new(null_mut()) }; }

unsafe fn size_dialog_for_font(window: HWND, font: HFONT) {
    if font.is_null() {
        return;
    }
    let dc = GetDC(window);
    let previous = SelectObject(dc, SendMessageW(window, WM_GETFONT, 0, 0) as HFONT);
    let mut original: TEXTMETRICW = zeroed();
    GetTextMetricsW(dc, &mut original);
    SelectObject(dc, font);
    let mut selected: TEXTMETRICW = zeroed();
    GetTextMetricsW(dc, &mut selected);
    SelectObject(dc, previous);
    ReleaseDC(window, dc);
    let scale_x = |value| value * selected.tmAveCharWidth / original.tmAveCharWidth.max(1);
    let scale_y = |value| value * selected.tmHeight / original.tmHeight.max(1);
    let mut control = GetWindow(window, GW_CHILD);
    while !control.is_null() {
        let mut bounds: RECT = zeroed();
        GetWindowRect(control, &mut bounds);
        MapWindowPoints(null_mut(), window, (&mut bounds as *mut RECT).cast(), 2);
        SendMessageW(control, WM_SETFONT, font as usize, 0);
        SetWindowPos(control, null_mut(), scale_x(bounds.left), scale_y(bounds.top),
            scale_x(bounds.right - bounds.left), scale_y(bounds.bottom - bounds.top), SWP_NOZORDER | SWP_NOACTIVATE);
        control = GetWindow(control, GW_HWNDNEXT);
    }
    let mut outer: RECT = zeroed();
    let mut client: RECT = zeroed();
    GetWindowRect(window, &mut outer);
    GetClientRect(window, &mut client);
    let delta_x = scale_x(client.right) - client.right;
    let delta_y = scale_y(client.bottom) - client.bottom;
    SetWindowPos(window, null_mut(), outer.left - delta_x / 2, outer.top - delta_y / 2,
        outer.right - outer.left + delta_x, outer.bottom - outer.top + delta_y, SWP_NOZORDER | SWP_NOACTIVATE);
}

pub(super) unsafe fn apply(window: HWND) {
    workspace::style_title(window);
    size_dialog_for_font(window, DIALOG_FONT.get());
    SetWindowLongW(
        window,
        GWL_STYLE,
        GetWindowLongW(window, GWL_STYLE) | WS_CLIPCHILDREN as i32,
    );
    SetWindowSubclass(window, Some(dialog_colors), 1, 0);
    let mut control = GetWindow(window, GW_CHILD);
    while !control.is_null() {
        if has_class(control, "Edit") {
            style_edit(control);
            let margin = workspace::units(control, 4) as isize;
            SendMessageW(control, EM_SETMARGINS, 3, (margin << 16) | margin);
        }
        else if has_class(control, "Button") && matches!(GetDlgCtrlID(control), IDOK | IDCANCEL | IDYES | IDNO) {
            SetWindowSubclass(control, Some(action_key), 1, 0);
        }
        else if has_class(control, "ComboBox") {
            SetWindowTheme(control, combo_theme(), null());
            SendMessageW(control, CB_SETITEMHEIGHT, usize::MAX, workspace::units(control, 18) as isize);
            SendMessageW(control, CB_SETITEMHEIGHT, 0, workspace::units(control, 20) as isize);
        }
        control = GetWindow(control, GW_HWNDNEXT);
    }
}

unsafe extern "system" fn action_key(
    button: HWND, message: u32, key: WPARAM, data: LPARAM, _: usize, _: usize,
) -> LRESULT {
    let dialog = GetParent(button);
    let yes_no = matches!(GetDlgCtrlID(button), IDYES | IDNO);
    let key_code = key as u16;
    if message == WM_GETDLGCODE {
        let code = DefSubclassProc(button, message, key, data);
        if yes_no && key_code == VK_ESCAPE {
            return code | DLGC_WANTMESSAGE as isize;
        }
        if matches!(key_code, VK_LEFT | VK_RIGHT) {
            return code | DLGC_WANTARROWS as isize;
        }
        return code;
    }
    if message == WM_KEYDOWN {
        if yes_no && key_code == VK_ESCAPE {
            SendDlgItemMessageW(dialog, IDNO, BM_CLICK, 0, 0);
            return 0;
        }
        if matches!(key_code, VK_LEFT | VK_RIGHT) {
            let other = match GetDlgCtrlID(button) {
                IDOK => IDCANCEL,
                IDCANCEL => IDOK,
                IDYES => IDNO,
                _ => IDYES,
            };
            let target = GetDlgItem(dialog, other);
            if IsWindowVisible(target) != 0 && IsWindowEnabled(target) != 0 {
                SendMessageW(dialog, WM_NEXTDLGCTL, target as usize, 1);
            }
            return 0;
        }
    }
    DefSubclassProc(button, message, key, data)
}

unsafe fn has_class(window: HWND, name: &str) -> bool {
    let mut class = [0u16; 16];
    let length = GetClassNameW(window, class.as_mut_ptr(), class.len() as i32);
    class[..length as usize].iter().copied().eq(name.encode_utf16())
}

fn combo_theme() -> *const u16 {
    if std::ptr::eq(palette(), &LIGHT) {
        w!("Explorer")
    }
    else {
        w!("DarkMode_CFD")
    }
}

pub(super) unsafe fn style_edit(window: HWND) {
    SetWindowTheme(window, explorer_theme(), null());
    SetWindowSubclass(window, Some(edit_border), 1, 0);
}

unsafe extern "system" fn edit_border(
    window: HWND, message: u32, parameter: WPARAM, data: LPARAM, _: usize, _: usize,
) -> LRESULT {
    let result = DefSubclassProc(window, message, parameter, data);
    match message {
        WM_SETFOCUS | WM_KILLFOCUS | WM_ENABLE => {
            InvalidateRect(window, null(), 0);
        }
        WM_PAINT | WM_PRINTCLIENT => {
            let dc = if message == WM_PAINT {
                GetDC(window)
            }
            else {
                parameter as HDC
            };
            let mut bounds: RECT = zeroed();
            GetClientRect(window, &mut bounds);
            let border = if GetFocus() == window {
                palette().accent
            }
            else {
                palette().edge
            };
            outline(dc, &bounds, border);
            if message == WM_PAINT {
                ReleaseDC(window, dc);
            }
        }
        _ => {}
    }
    result
}

unsafe extern "system" fn dialog_colors(
    window: HWND,
    message: u32,
    parameter: WPARAM,
    data: LPARAM,
    _: usize,
    _: usize,
) -> isize {
    let colors = palette();
    match message {
        WM_ERASEBKGND | WM_PRINTCLIENT => {
            let mut bounds: RECT = zeroed();
            GetClientRect(window, &mut bounds);
            fill(parameter as HDC, bounds, colors.panel);
            1
        }
        WM_PAINT => {
            let mut paint: PAINTSTRUCT = zeroed();
            let dc = BeginPaint(window, &mut paint);
            fill(dc, paint.rcPaint, colors.panel);
            EndPaint(window, &paint);
            0
        }
        WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN => {
            let dc = parameter as HDC;
            let control = data as HWND;
            let background = if matches!(message, WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX) || has_class(control, "Edit") {
                colors.field
            }
            else {
                colors.panel
            };
            SetBkColor(dc, background);
            SetDCBrushColor(dc, background);
            SetTextColor(
                dc,
                if IsWindowEnabled(control) != 0 {
                    colors.ink
                }
                else {
                    colors.disabled
                },
            );
            GetStockObject(DC_BRUSH) as isize
        }
        WM_DRAWITEM if data != 0 && (*(data as *const DRAWITEMSTRUCT)).CtlType == ODT_COMBOBOX => {
            draw_choice(&*(data as *const DRAWITEMSTRUCT));
            1
        }
        WM_DRAWITEM if data != 0 && (*(data as *const DRAWITEMSTRUCT)).CtlType == ODT_LISTBOX => {
            let item = &*(data as *const DRAWITEMSTRUCT);
            if GetWindowLongW(item.hwndItem, GWL_STYLE) as u32 & LBS_MULTIPLESEL as u32 != 0 {
                draw_checklist_row(item);
            }
            else {
                draw_todo_row(item);
            }
            1
        }
        WM_NOTIFY if data != 0 && (*(data as *const NMHDR)).code == NM_CUSTOMDRAW => {
            let draw = &*(data as *const NMCUSTOMDRAW);
            if draw.dwDrawStage != CDDS_PREPAINT || !has_class(draw.hdr.hwndFrom, "Button") {
                return DefSubclassProc(window, message, parameter, data);
            }
            if GetWindowLongW(draw.hdr.hwndFrom, GWL_STYLE) & BS_TYPEMASK == BS_AUTOCHECKBOX {
                draw_checkbox(draw);
            }
            else {
                draw_button(window, draw);
            }
            CDRF_SKIPDEFAULT as isize
        }
        _ => DefSubclassProc(window, message, parameter, data),
    }
}

unsafe fn draw_button(dialog: HWND, draw: &NMCUSTOMDRAW) {
    let colors = palette();
    let button = draw.hdr.hwndFrom;
    let dc = draw.hdc;
    let saved = SaveDC(dc);
    let default_id = SendMessageW(dialog, DM_GETDEFID, 0, 0) as u32;
    let focus = GetFocus();
    let primary = if matches!(GetDlgCtrlID(focus), IDOK | IDCANCEL | IDYES | IDNO) {
        focus == button
    }
    else {
        default_id >> 16 == DC_HASDEFID && default_id as u16 as usize == draw.hdr.idFrom
    };
    let disabled = draw.uItemState & CDIS_DISABLED != 0;
    let background = if disabled {
        colors.inspect
    }
    else if primary || draw.uItemState & CDIS_SELECTED != 0 {
        colors.selected
    }
    else if draw.uItemState & CDIS_HOT != 0 {
        colors.inactive_selection
    }
    else {
        colors.button
    };
    fill(dc, draw.rc, background);
    outline(
        dc,
        &draw.rc,
        if primary {
            colors.accent
        }
        else {
            colors.edge
        },
    );
    SelectObject(dc, SendMessageW(button, WM_GETFONT, 0, 0) as HFONT);
    SetTextColor(
        dc,
        if disabled {
            colors.disabled
        }
        else {
            colors.ink
        },
    );
    SetBkMode(dc, TRANSPARENT as i32);
    let mut bounds = draw.rc;
    let mut flags = DT_SINGLELINE | DT_VCENTER | DT_CENTER;
    if SendMessageW(button, WM_QUERYUISTATE, 0, 0) as u32 & UISF_HIDEACCEL != 0 {
        flags |= DT_HIDEPREFIX;
    }
    DrawTextW(
        dc,
        wide(&handle_text(button)).as_ptr(),
        -1,
        &mut bounds,
        flags,
    );
    RestoreDC(dc, saved);
}

unsafe fn draw_choice(item: &DRAWITEMSTRUCT) {
    let colors = palette();
    let highlighted = item.itemState & ODS_SELECTED != 0 && item.itemState & ODS_COMBOBOXEDIT == 0;
    fill(item.hDC, item.rcItem, if highlighted { colors.selected } else { colors.field });
    if item.itemState & (ODS_COMBOBOXEDIT | ODS_FOCUS) == ODS_COMBOBOXEDIT | ODS_FOCUS {
        outline(item.hDC, &item.rcItem, colors.accent);
    }
    if (item.itemID as i32) < 0 {
        return;
    }
    let length = SendMessageW(item.hwndItem, CB_GETLBTEXTLEN, item.itemID as usize, 0).max(0) as usize;
    let mut buffer = vec![0u16; length + 1];
    SendMessageW(item.hwndItem, CB_GETLBTEXT, item.itemID as usize, buffer.as_mut_ptr() as isize);
    let mut bounds = item.rcItem;
    bounds.left += workspace::units(item.hwndItem, 5);
    let ink = if item.itemState & ODS_DISABLED != 0 { colors.disabled } else { colors.ink };
    label(item.hDC, SendMessageW(item.hwndItem, WM_GETFONT, 0, 0) as HFONT, ink, &String::from_utf16_lossy(&buffer[..length]), bounds, 0);
}

unsafe fn draw_check_glyph(dc: HDC, check_box: RECT, checked: bool, disabled: bool, hot: bool, background: COLORREF) {
    let colors = palette();
    let size = check_box.bottom - check_box.top;
    if checked {
        fill(dc, check_box, if disabled { colors.disabled } else { colors.accent });
        let pen = CreatePen(PS_SOLID, (size / 7).max(2), background);
        let previous = SelectObject(dc, pen);
        let point = |x: i32, y: i32| POINT { x: check_box.left + size * x / 100, y: check_box.top + size * y / 100 };
        let points = [point(22, 52), point(42, 72), point(78, 30)];
        Polyline(dc, points.as_ptr(), points.len() as i32);
        SelectObject(dc, previous);
        DeleteObject(pen);
    }
    else {
        fill(dc, check_box, colors.field);
        outline(dc, &check_box, if hot && !disabled { colors.accent } else { colors.edge });
    }
}

unsafe fn list_row_text(item: &DRAWITEMSTRUCT) -> String {
    let length = SendMessageW(item.hwndItem, LB_GETTEXTLEN, item.itemID as usize, 0).max(0) as usize;
    let mut buffer = vec![0u16; length + 1];
    SendMessageW(item.hwndItem, LB_GETTEXT, item.itemID as usize, buffer.as_mut_ptr() as isize);
    String::from_utf16_lossy(&buffer[..length])
}

unsafe fn draw_todo_row(item: &DRAWITEMSTRUCT) {
    let colors = palette();
    let selected = item.itemState & ODS_SELECTED != 0;
    let background = if selected { colors.selected } else { colors.field };
    fill(item.hDC, item.rcItem, background);
    if (item.itemID as i32) < 0 {
        return;
    }
    let dc = item.hDC;
    let saved = SaveDC(dc);
    let font = SendMessageW(item.hwndItem, WM_GETFONT, 0, 0) as HFONT;
    let text = list_row_text(item);
    let (action, commit) = text.split_once('\t').unwrap_or(("", &text));
    let dropped = action == crate::vcs::rebase::TodoAction::Drop.label();
    let mut bounds = item.rcItem;
    bounds.left += workspace::units(item.hwndItem, 4);
    let action_color = match (dropped, selected) {
        (true, _) => colors.disabled,
        (false, true) => colors.ink,
        (false, false) => colors.accent,
    };
    label(dc, font, action_color, action, bounds, 0);
    bounds.left += workspace::units(item.hwndItem, 52);
    label(dc, font, if dropped { colors.disabled } else { colors.ink }, commit, bounds, 0);
    if item.itemState & ODS_FOCUS != 0 {
        outline(dc, &item.rcItem, colors.edge);
    }
    RestoreDC(dc, saved);
}

unsafe fn draw_checklist_row(item: &DRAWITEMSTRUCT) {
    let colors = palette();
    fill(item.hDC, item.rcItem, colors.field);
    if (item.itemID as i32) < 0 {
        return;
    }
    let dc = item.hDC;
    let saved = SaveDC(dc);
    let font = SendMessageW(item.hwndItem, WM_GETFONT, 0, 0) as HFONT;
    SelectObject(dc, font);
    let mut metrics: TEXTMETRICW = zeroed();
    GetTextMetricsW(dc, &mut metrics);
    let size = metrics.tmAscent;
    let left = item.rcItem.left + workspace::units(item.hwndItem, 3);
    let top = (item.rcItem.top + item.rcItem.bottom - size) / 2;
    let check_box = rect(left, top, left + size, top + size);
    draw_check_glyph(dc, check_box, item.itemState & ODS_SELECTED != 0, false, false, colors.field);
    let mut bounds = item.rcItem;
    bounds.left = check_box.right + size / 2;
    label(dc, font, colors.ink, &list_row_text(item), bounds, 0);
    if item.itemState & ODS_FOCUS != 0 {
        outline(dc, &item.rcItem, colors.edge);
    }
    RestoreDC(dc, saved);
}

unsafe fn draw_checkbox(draw: &NMCUSTOMDRAW) {
    let colors = palette();
    let button = draw.hdr.hwndFrom;
    let dc = draw.hdc;
    let saved = SaveDC(dc);
    let disabled = draw.uItemState & CDIS_DISABLED != 0;
    let hot = draw.uItemState & CDIS_HOT != 0;
    let checked = SendMessageW(button, BM_GETCHECK, 0, 0) == BST_CHECKED as isize;
    fill(dc, draw.rc, colors.panel);
    SelectObject(dc, SendMessageW(button, WM_GETFONT, 0, 0) as HFONT);
    let mut metrics: TEXTMETRICW = zeroed();
    GetTextMetricsW(dc, &mut metrics);
    let size = metrics.tmAscent;
    let top = (draw.rc.top + draw.rc.bottom - size) / 2;
    let check_box = rect(draw.rc.left, top, draw.rc.left + size, top + size);
    draw_check_glyph(dc, check_box, checked, disabled, hot, colors.panel);
    SetTextColor(dc, if disabled { colors.disabled } else { colors.ink });
    SetBkMode(dc, TRANSPARENT as i32);
    let ui_state = SendMessageW(button, WM_QUERYUISTATE, 0, 0) as u32;
    let mut flags = DT_SINGLELINE | DT_VCENTER;
    if ui_state & UISF_HIDEACCEL != 0 {
        flags |= DT_HIDEPREFIX;
    }
    let text = wide(&handle_text(button));
    let mut bounds = draw.rc;
    bounds.left = check_box.right + size / 2;
    DrawTextW(dc, text.as_ptr(), -1, &mut bounds, flags);
    if GetFocus() == button && ui_state & UISF_HIDEFOCUS == 0 {
        DrawTextW(dc, text.as_ptr(), -1, &mut bounds, flags | DT_CALCRECT);
        let focus = rect(bounds.left - 2, top - 1, bounds.right + 2, top + size + 1);
        DrawFocusRect(dc, &focus);
    }
    RestoreDC(dc, saved);
}

thread_local! { static PENDING_MESSAGE_BOX: Cell<bool> = const { Cell::new(false) }; }

// MessageBoxW doesn't expose its window handle until the dialog is being activated.
unsafe extern "system" fn style_message_box(code: i32, parameter: WPARAM, data: LPARAM) -> LRESULT {
    if code == HCBT_ACTIVATE as i32 && PENDING_MESSAGE_BOX.replace(false) {
        apply(parameter as HWND);
    }
    CallNextHookEx(null_mut(), code, parameter, data)
}

pub(super) unsafe fn message_box(owner: HWND, message: &str, title: *const u16, flags: u32) -> i32 {
    let hook = SetWindowsHookExW(
        WH_CBT,
        Some(style_message_box),
        null_mut(),
        GetCurrentThreadId(),
    );
    let previous = PENDING_MESSAGE_BOX.replace(!hook.is_null());
    let result = MessageBoxW(owner, wide(message).as_ptr(), title, flags);
    PENDING_MESSAGE_BOX.set(previous);
    if !hook.is_null() {
        UnhookWindowsHookEx(hook);
    }
    result
}

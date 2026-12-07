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
    for id in [301, CHECKOUT_PARENT, CHECKOUT_FOLDER] {
        let edit = GetDlgItem(window, id);
        if !edit.is_null() {
            style_edit(edit);
            let margin = workspace::units(edit, 4) as isize;
            SendMessageW(edit, EM_SETMARGINS, 3, (margin << 16) | margin);
        }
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
            let background = if matches!(message, WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX) || GetDlgCtrlID(control) == 301 {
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
        WM_NOTIFY if data != 0 && (*(data as *const NMHDR)).code == NM_CUSTOMDRAW => {
            let draw = &*(data as *const NMCUSTOMDRAW);
            let mut class = [0; 16];
            let length = GetClassNameW(draw.hdr.hwndFrom, class.as_mut_ptr(), class.len() as i32);
            if draw.dwDrawStage == CDDS_PREPAINT
                && class[..length as usize]
                    .iter()
                    .copied()
                    .eq("Button".encode_utf16())
                && GetWindowLongW(draw.hdr.hwndFrom, GWL_STYLE) & BS_TYPEMASK != BS_AUTOCHECKBOX
            {
                draw_button(window, draw);
                return CDRF_SKIPDEFAULT as isize;
            }
            DefSubclassProc(window, message, parameter, data)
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
    let primary = default_id >> 16 == DC_HASDEFID && default_id as u16 as usize == draw.hdr.idFrom;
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
    let focused = GetFocus() == button;
    outline(
        dc,
        &draw.rc,
        if focused || primary {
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

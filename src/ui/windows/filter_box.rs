use super::*;
use windows_sys::Win32::UI::Shell::DefSubclassProc;

pub(super) const SEARCH_MARGIN: i32 = 24;
const BUTTON_WIDTH: i32 = 22;
pub(super) const BUTTONS_MARGIN: i32 = BUTTON_WIDTH * 3 + 2;

#[derive(Clone, Copy, PartialEq, Eq)]
enum FilterButton {
    Clear,
    Regex,
    Recent,
}

unsafe fn button_bounds(window: HWND) -> [(FilterButton, RECT); 3] {
    let mut bounds: RECT = zeroed();
    GetClientRect(window, &mut bounds);
    let width = workspace::units(window, BUTTON_WIDTH);
    let recent = rect(bounds.right - width - 1, bounds.top + 1, bounds.right - 1, bounds.bottom - 1);
    let regex = rect(recent.left - width, recent.top, recent.left, recent.bottom);
    let clear = rect(regex.left - width, regex.top, regex.left, regex.bottom);
    [(FilterButton::Clear, clear), (FilterButton::Regex, regex), (FilterButton::Recent, recent)]
}

unsafe fn button_at(window: HWND, point: POINT) -> Option<FilterButton> {
    let has_text = GetWindowTextLengthW(window) > 0;
    button_bounds(window)
        .into_iter()
        .filter(|(button, _)| has_text || *button != FilterButton::Clear)
        .find(|(_, area)| PtInRect(area, point) != 0)
        .map(|(button, _)| button)
}

unsafe fn invalidate_buttons(window: HWND) {
    let [(_, clear), _, (_, recent)] = button_bounds(window);
    let area = rect(clear.left, clear.top, recent.right, recent.bottom);
    InvalidateRect(window, &area, 0);
}

pub(super) unsafe extern "system" fn filter_box(
    window: HWND,
    message: u32,
    parameter: WPARAM,
    data: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    match message {
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let point = POINT {
                x: (data & 0xffff) as i16 as i32,
                y: ((data >> 16) & 0xffff) as i16 as i32,
            };
            match button_at(window, point) {
                Some(FilterButton::Clear) => {
                    SetWindowTextW(window, w!(""));
                    SetFocus(window);
                    return 0;
                }
                Some(button @ (FilterButton::Regex | FilterButton::Recent)) => {
                    if let Some(controls) = search_controls(GetDlgCtrlID(window)) {
                        let command = if button == FilterButton::Regex { controls.regex } else { controls.recent };
                        PostMessageW(GetParent(window), WM_COMMAND, command as usize, 0);
                    }
                    return 0;
                }
                None => {}
            }
        }
        WM_SETCURSOR if (data & 0xffff) as u32 == HTCLIENT => {
            let mut point: POINT = zeroed();
            GetCursorPos(&mut point);
            ScreenToClient(window, &mut point);
            if button_at(window, point).is_some() {
                SetCursor(LoadCursorW(null_mut(), IDC_HAND));
                return 1;
            }
        }
        _ => {}
    }
    let result = DefSubclassProc(window, message, parameter, data);
    match message {
        WM_SETFOCUS | WM_KILLFOCUS | WM_ENABLE => {
            InvalidateRect(window, null(), 0);
        }
        WM_SETTEXT | WM_CHAR | WM_KEYDOWN | WM_CUT | WM_PASTE | WM_CLEAR | WM_UNDO => {
            invalidate_buttons(window);
        }
        WM_PAINT | WM_PRINTCLIENT => {
            let dc = if message == WM_PAINT {
                GetDC(window)
            }
            else {
                parameter as HDC
            };
            paint(window, dc);
            if message == WM_PAINT {
                ReleaseDC(window, dc);
            }
        }
        _ => {}
    }
    result
}

unsafe fn paint(window: HWND, dc: HDC) {
    let Some(surface) = surface(GetParent(window)).and_then(|surface| surface.try_borrow().ok()) else {
        return;
    };
    let Some(controls) = search_controls(GetDlgCtrlID(window)) else {
        return;
    };
    let SearchState { regex, invalid } = surface.search_states[controls.search as usize];
    let colors = palette();
    let mut bounds: RECT = zeroed();
    GetClientRect(window, &mut bounds);
    let enabled = IsWindowEnabled(window) != 0;
    let quiet_ink = if enabled {
        colors.muted
    }
    else {
        colors.disabled
    };
    let search = rect(bounds.left, bounds.top, bounds.left + workspace::units(window, SEARCH_MARGIN), bounds.bottom);
    fill(dc, search, colors.field);
    label(dc, surface.fonts.small_icon, quiet_ink, "\u{e721}", search, DT_CENTER);
    for (button, area) in button_bounds(window) {
        fill(dc, area, colors.field);
        match button {
            FilterButton::Clear => {
                if GetWindowTextLengthW(window) > 0 {
                    label(dc, surface.fonts.small_icon, quiet_ink, "\u{e711}", area, DT_CENTER);
                }
            }
            FilterButton::Regex => {
                let ink = if !enabled {
                    colors.disabled
                }
                else if regex {
                    fill(dc, area, colors.selected);
                    colors.ink
                }
                else {
                    colors.muted
                };
                label(dc, surface.fonts.bold, ink, ".*", area, DT_CENTER);
            }
            FilterButton::Recent => {
                label(dc, surface.fonts.small_icon, quiet_ink, "\u{e70d}", area, DT_CENTER);
            }
        }
    }
    let border = if invalid && enabled {
        colors.removed_ink
    }
    else if GetFocus() == window {
        colors.accent
    }
    else {
        colors.edge
    };
    outline(dc, &bounds, border);
}

impl Window {
    pub fn show_single_message_box(&self, single: bool) {
        unsafe {
            CheckMenuItem(GetMenu(self.handle), SINGLE_MESSAGE_BOX as u32, if single { MF_CHECKED } else { MF_UNCHECKED });
        }
        if std::mem::replace(&mut self.surface.borrow_mut().single_message_box, single) != single {
            self.layout();
            unsafe { InvalidateRect(self.control(DESCRIPTION), null(), 1) };
        }
    }

    pub fn show_commit_options(&self, amend: bool, push_after_commit: bool) {
        let mut surface = self.surface.borrow_mut();
        let changed = [
            (AMEND, std::mem::replace(&mut surface.amend, amend) != amend),
            (PUSH_AFTER_COMMIT, std::mem::replace(&mut surface.push_after_commit, push_after_commit) != push_after_commit),
        ];
        drop(surface);
        for (id, _) in changed.into_iter().filter(|(_, changed)| *changed) {
            unsafe { InvalidateRect(self.control(id), null(), 0) };
        }
    }

    pub fn show_search(&self, search: SearchBox, regex: bool, invalid: bool) {
        let state = SearchState { regex, invalid };
        let mut surface = self.surface.borrow_mut();
        if surface.search_states[search as usize] == state {
            return;
        }
        surface.search_states[search as usize] = state;
        drop(surface);
        unsafe { InvalidateRect(self.control(SEARCH_CONTROLS[search as usize].field), null(), 0) };
    }
}

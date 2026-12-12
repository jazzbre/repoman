use super::*;
use std::ops::Range;
use windows_sys::Win32::UI::Shell::DefSubclassProc;

const EM_EXGETSEL: u32 = WM_USER + 52;
const EM_EXLINEFROMCHAR: u32 = WM_USER + 54;
const PATCH_BUTTONS: [i32; 2] = [ContextCommand::PrimaryLines as i32, ContextCommand::DiscardLines as i32];

pub(super) unsafe extern "system" fn diff_pointer(
    window: HWND,
    message: u32,
    parameter: WPARAM,
    data: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    let result = DefSubclassProc(window, message, parameter, data);
    if message == WM_MOUSEMOVE {
        let mut tracking = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: window,
            dwHoverTime: 0,
        };
        TrackMouseEvent(&mut tracking);
    }
    if matches!(
        message,
        WM_MOUSEMOVE | WM_MOUSELEAVE | WM_LBUTTONUP | WM_KEYUP | WM_VSCROLL | WM_MOUSEWHEEL | WM_SIZE
    ) {
        queue(GetParent(window), Event::DiffPointer);
    }
    result
}

fn range(lines: (usize, usize)) -> Range<usize> {
    lines.0..lines.1
}

impl Window {
    pub fn set_patch_actions(&self, actions: [Option<Action>; 2]) {
        if self.patch_actions.replace(actions) == actions {
            return;
        }
        let primary = if actions[0] == Some(Action::Unstage) {
            "Unstage"
        }
        else {
            "Stage"
        };
        self.set_text(PATCH_BUTTONS[0], primary);
        self.set_text(PATCH_BUTTONS[1], "Discard…");
        self.update_patch_buttons();
    }

    // A right-click menu captures its lines so moving the mouse onto the menu cannot change them.
    // Button clicks drop that capture in main_proc, so a dismissed menu never redirects a button.
    pub fn patch_target(&self) -> Option<(Arc<FormattedDiff>, Range<usize>)> {
        let lines = self.surface.borrow_mut().menu_patch_target.take().or(self.patch_target.get())?;
        Some((self.displayed_diff.clone()?, range(lines)))
    }

    pub(super) fn hide_patch_buttons(&self) {
        self.hide_conflict_buttons();
        self.patch_target.set(None);
        let focus = unsafe { GetFocus() };
        for id in PATCH_BUTTONS {
            if self.control(id) == focus {
                unsafe { SetFocus(self.control(self.patch_controls()[0])) };
            }
            self.visible(id, false);
        }
    }

    fn patch_controls(&self) -> &'static [i32] {
        if self.surface.borrow().split() {
            &[SPLIT_OLD, SPLIT_NEW]
        }
        else {
            &[DIFF]
        }
    }

    fn hunks(&self) -> Option<&Hunks> {
        self.displayed_diff.as_ref()?.hunks.as_ref()
    }

    fn split_sources(&self, row: usize) -> [Option<usize>; 2] {
        self.displayed_diff
            .as_ref()
            .and_then(|document| document.split.rows.get(row))
            .map_or([None; 2], |pair| [pair[0].source, pair[1].source])
    }

    pub(super) fn diff_line_at(&self, control: i32, point: POINT) -> Option<usize> {
        if control == DIFF {
            let position = POINTL { x: point.x, y: point.y };
            let character = self.send(DIFF, EM_CHARFROMPOS, 0, &position as *const _ as isize);
            return usize::try_from(self.send(DIFF, EM_EXLINEFROMCHAR, 0, character)).ok();
        }
        let mut hit = LVHITTESTINFO { pt: point, ..unsafe { zeroed() } };
        let row = usize::try_from(self.send(control, LVM_HITTEST, 0, &mut hit as *mut _ as isize)).ok()?;
        let [old, new] = self.split_sources(row);
        if control == SPLIT_OLD {
            old.or(new)
        }
        else {
            new.or(old)
        }
    }

    pub(super) fn diff_selection(&self, control: i32) -> Option<Range<usize>> {
        if control == DIFF {
            let mut selection = [0i32; 2];
            self.send(DIFF, EM_EXGETSEL, 0, selection.as_mut_ptr() as isize);
            if selection[0] == selection[1] {
                return None;
            }
            let line = |character: i32| self.send(DIFF, EM_EXLINEFROMCHAR, 0, character as isize) as usize;
            return Some(line(selection[0])..line(selection[1] - 1) + 1);
        }
        let mut lines: Option<Range<usize>> = None;
        for row in self.selected_rows(control) {
            for source in self.split_sources(row).into_iter().flatten() {
                let current = lines.get_or_insert(source..source + 1);
                current.start = current.start.min(source);
                current.end = current.end.max(source + 1);
            }
        }
        lines
    }

    // Returns the top of the first visible line and the bottom of the last one, in control coordinates.
    pub(super) fn diff_line_span(&self, control: i32, lines: &Range<usize>) -> Option<(i32, i32)> {
        let line_top = |line: usize| -> Option<(i32, i32)> {
            if control == DIFF {
                let top_of = |line: usize| {
                    let character = self.send(DIFF, EM_LINEINDEX, line, 0);
                    let mut position = POINTL { x: 0, y: 0 };
                    self.send(DIFF, EM_POSFROMCHAR, &mut position as *mut _ as usize, character);
                    (character >= 0).then_some(position.y)
                };
                let top = top_of(line)?;
                return Some((top, top_of(line + 1).filter(|next| *next > top).unwrap_or(top + 1)));
            }
            let row = self.displayed_diff.as_ref()?.split.rows.iter().position(|pair| {
                pair.iter().any(|side| side.source == Some(line))
            })?;
            let mut bounds: RECT = unsafe { zeroed() };
            (self.send(control, LVM_GETITEMRECT, row, &mut bounds as *mut _ as isize) != 0)
                .then_some((bounds.top, bounds.bottom))
        };
        let first = (lines.start..lines.end).find_map(line_top)?;
        let last = (lines.start..lines.end).rev().find_map(line_top)?;
        Some((first.0, last.1))
    }

    fn find_patch_target(&self, cursor: POINT) -> Option<(i32, Range<usize>)> {
        if self.patch_actions.get() == [None; 2] || !self.patch_controls().iter().all(|id| self.command_enabled(*id)) {
            return None;
        }
        let hunks = self.hunks()?;
        let selection = self.patch_controls().iter().find_map(|&id| {
            self.diff_selection(id).filter(|lines| hunks.has_changes(lines)).map(|lines| (id, lines))
        });
        let hovered = self.patch_controls().iter().find_map(|&id| {
            let point = self.client_point(id, (cursor.x, cursor.y));
            let mut area: RECT = unsafe { zeroed() };
            unsafe { GetClientRect(self.control(id), &mut area) };
            (unsafe { PtInRect(&area, point) } != 0).then(|| self.diff_line_at(id, point).map(|line| (id, line))).flatten()
        });
        if let Some((id, line)) = hovered {
            if let Some((_, lines)) = selection.as_ref().filter(|(_, lines)| lines.contains(&line)) {
                return Some((id, lines.clone()));
            }
            if let Some(block) = hunks.block_at(line) {
                return Some((id, block));
            }
        }
        selection
    }

    pub fn update_patch_buttons(&self) {
        let mut cursor = POINT { x: 0, y: 0 };
        unsafe {
            GetCursorPos(&mut cursor);
            let under_cursor = WindowFromPoint(cursor);
            if PATCH_BUTTONS.iter().chain(&conflict_view::CONFLICT_BUTTONS).any(|id| self.control(*id) == under_cursor) {
                return;
            }
        }
        if self.displayed_diff.as_ref().is_some_and(|document| document.is_conflict()) {
            self.update_conflict_buttons(cursor);
            return;
        }
        let Some((control, lines)) = self.find_patch_target(cursor)
        else {
            self.hide_patch_buttons();
            return;
        };
        let mut area: RECT = unsafe { zeroed() };
        unsafe { GetClientRect(self.control(control), &mut area) };
        let height = workspace::units(self.handle, 22);
        let Some((top, _)) = self.diff_line_span(control, &lines).filter(|(top, bottom)| *bottom > 0 && *top < area.bottom)
        else {
            self.hide_patch_buttons();
            return;
        };
        let mut origin = POINT { x: area.right - workspace::units(self.handle, 8), y: top.clamp(0, (area.bottom - height).max(0)) };
        unsafe { ClientToScreen(self.control(control), &mut origin) };
        unsafe { ScreenToClient(self.handle, &mut origin) };
        self.patch_target.set(Some((lines.start, lines.end)));
        let gap = workspace::units(self.handle, 4);
        let mut right = origin.x;
        for (id, action) in PATCH_BUTTONS.into_iter().zip(self.patch_actions.get()).rev() {
            if action.is_none() {
                self.visible(id, false);
                continue;
            }
            let width = workspace::units(self.handle, if id == PATCH_BUTTONS[0] { 66 } else { 74 });
            right -= width;
            unsafe {
                SetWindowPos(
                    self.control(id),
                    HWND_TOP,
                    right,
                    origin.y,
                    width,
                    height,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
            right -= gap;
        }
    }

    pub fn blame_commit_at(&self, point: Option<(i32, i32)>) -> Option<String> {
        let line = self.diff_line_at(DIFF, self.client_point(DIFF, point?))?;
        let text = self.displayed_diff.as_ref()?.text.lines().nth(line)?;
        crate::vcs::blame::commit_of_line(text).map(str::to_owned)
    }

    pub fn patch_context(&self, control: i32, point: Option<(i32, i32)>) -> Option<(bool, (i32, i32))> {
        let hunks = self.hunks()?;
        let selection = self.diff_selection(control).filter(|lines| hunks.has_changes(lines));
        let line = point.and_then(|point| self.diff_line_at(control, self.client_point(control, point)));
        let block = line.and_then(|line| hunks.block_at(line));
        let (lines, selected) = match (selection, line, block) {
            (Some(lines), Some(line), _) if lines.contains(&line) => (lines, true),
            (_, _, Some(block)) => (block, false),
            (Some(lines), ..) => (lines, true),
            _ => return None,
        };
        self.surface.borrow_mut().menu_patch_target = Some((lines.start, lines.end));
        let anchor = point.unwrap_or_else(|| {
            let (top, _) = self.diff_line_span(control, &lines).unwrap_or((0, 0));
            let mut corner = POINT { x: 0, y: top.max(0) };
            unsafe { ClientToScreen(self.control(control), &mut corner) };
            (corner.x, corner.y)
        });
        Some((selected, anchor))
    }
}

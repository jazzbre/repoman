use super::*;
use crate::ui::conflicts::{self, Pick};
use crate::ui::palette::blend;
use windows_sys::Win32::UI::Shell::DefSubclassProc;

pub(super) const CONFLICT_BUTTONS: [i32; 3] = [
    ContextCommand::TakeOurs as i32,
    ContextCommand::TakeTheirs as i32,
    ContextCommand::TakeBoth as i32,
];

pub fn conflict_pick(command: ContextCommand) -> Option<Pick> {
    Some(match command {
        ContextCommand::TakeOurs => Pick::Ours,
        ContextCommand::TakeTheirs => Pick::Theirs,
        ContextCommand::TakeBoth => Pick::OursThenTheirs,
        ContextCommand::TakeBothTheirsFirst => Pick::TheirsThenOurs,
        _ => return None,
    })
}

impl FormattedDiff {
    pub fn source_text(&self) -> &str {
        &self.text
    }
}

impl Window {
    pub fn set_conflict_actions(&self, enabled: bool) {
        if self.conflict_actions.replace(enabled) == enabled {
            return;
        }
        if enabled {
            self.update_patch_buttons();
        }
        else {
            self.hide_conflict_buttons();
        }
    }

    pub(super) fn conflict_command_enabled(&self) -> bool {
        self.conflict_actions.get()
            && (self.surface.borrow().menu_conflict_block.is_some() || self.conflict_block.get().is_some())
    }

    fn conflict_block_at(&self, point: POINT) -> Option<usize> {
        let document = self.displayed_diff.as_ref().filter(|document| document.is_conflict())?;
        let mut area: RECT = unsafe { zeroed() };
        unsafe { GetClientRect(self.control(DIFF), &mut area) };
        if unsafe { PtInRect(&area, point) } == 0 {
            return None;
        }
        let line = self.diff_line_at(DIFF, point)?;
        document.conflicts.iter().position(|block| (block.start..=block.end).contains(&line))
    }

    pub(super) fn hide_conflict_buttons(&self) {
        self.conflict_block.set(None);
        let focus = unsafe { GetFocus() };
        for id in CONFLICT_BUTTONS {
            if self.control(id) == focus {
                unsafe { SetFocus(self.control(DIFF)) };
            }
            self.visible(id, false);
        }
    }

    pub(super) fn update_conflict_buttons(&self, cursor: POINT) {
        let point = self.client_point(DIFF, (cursor.x, cursor.y));
        let hovered = self.conflict_actions.get().then(|| self.conflict_block_at(point)).flatten();
        let current = self.conflict_actions.get().then(|| self.surface.borrow().conflict_cursor).flatten();
        let Some(index) = hovered.or(current) else {
            self.hide_conflict_buttons();
            return;
        };
        let Some(document) = self.displayed_diff.as_ref() else {
            return;
        };
        let start = document.conflicts[index].start;
        let mut area: RECT = unsafe { zeroed() };
        unsafe { GetClientRect(self.control(DIFF), &mut area) };
        let height = workspace::units(self.handle, 22);
        let Some((top, _)) = self.diff_line_span(DIFF, &(start..start + 1))
            .filter(|(top, _)| hovered.is_some() || (*top >= 0 && *top <= area.bottom - height))
        else {
            self.hide_conflict_buttons();
            return;
        };
        let mut origin = POINT { x: area.right - workspace::units(self.handle, 8), y: top.clamp(0, (area.bottom - height).max(0)) };
        unsafe {
            ClientToScreen(self.control(DIFF), &mut origin);
            ScreenToClient(self.handle, &mut origin);
        }
        let mut right = origin.x;
        for (id, caption) in CONFLICT_BUTTONS.into_iter().zip(["Take Ours", "Take Theirs", "Take Both"]).rev() {
            if self.text(id) != *caption {
                self.set_text(id, caption);
            }
            let width = workspace::units(self.handle, 18 + 7 * caption.chars().count() as i32);
            right -= width;
            unsafe {
                SetWindowPos(self.control(id), HWND_TOP, right, origin.y, width, height, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            }
            right -= workspace::units(self.handle, 4);
        }
        self.conflict_block.set(Some(index));
    }

    pub fn step_conflict(&self, forward: bool) {
        let Some(count) = self.displayed_diff.as_ref().map(|document| document.conflicts.len()).filter(|count| *count > 0) else {
            return;
        };
        let current = self.surface.borrow().conflict_cursor;
        self.surface.borrow_mut().conflict_cursor = conflicts::step(current, count, forward);
        self.show_conflict_position();
        self.scroll_to_conflict();
    }

    pub(super) fn show_conflict_position(&self) {
        let text = {
            let surface = self.surface.borrow();
            let count = surface.diff.as_ref().map_or(0, |document| document.conflicts.len());
            conflicts::position_text(surface.conflict_cursor, count)
        };
        if self.text(CONFLICT_POSITION) != text {
            self.set_text(CONFLICT_POSITION, &text);
        }
    }

    pub(super) fn scroll_to_conflict(&self) {
        let start = {
            let surface = self.surface.borrow();
            let Some(block) = surface.conflict_cursor.and_then(|index| surface.diff.as_ref()?.conflicts.get(index)) else {
                return;
            };
            block.start
        };
        let first = self.send(DIFF, EM_GETFIRSTVISIBLELINE, 0, 0);
        self.send(DIFF, EM_LINESCROLL, 0, start.saturating_sub(2) as isize - first);
        unsafe { InvalidateRect(self.control(DIFF), null(), 0) };
        self.update_patch_buttons();
    }

    pub fn conflict_target(&self) -> Option<(Arc<FormattedDiff>, usize)> {
        let index = self.surface.borrow_mut().menu_conflict_block.take().or(self.conflict_block.get())?;
        Some((self.displayed_diff.clone()?, index))
    }

    pub fn conflict_context(&self, point: Option<(i32, i32)>) -> bool {
        if !self.conflict_actions.get() {
            return false;
        }
        let index = match point {
            Some(point) => self.conflict_block_at(self.client_point(DIFF, point)),
            None => self.conflict_block.get(),
        };
        self.surface.borrow_mut().menu_conflict_block = index;
        index.is_some()
    }
}

struct ConflictColors {
    bands: [u32; 3],
    bar: u32,
    bar_ink: u32,
    current: u32,
    mark: u32,
}

fn conflict_colors() -> ConflictColors {
    let colors = palette();
    ConflictColors {
        bands: [colors.added_line, colors.inspect, colors.inactive_selection],
        bar: blend(colors.accent, colors.canvas, 70),
        bar_ink: colors.canvas,
        current: colors.accent,
        mark: blend(colors.accent, colors.canvas, 110),
    }
}

unsafe fn line_top(diff: HWND, line: usize) -> Option<i32> {
    let character = SendMessageW(diff, EM_LINEINDEX, line, 0);
    if character < 0 {
        return None;
    }
    let mut position = POINTL { x: 0, y: 0 };
    SendMessageW(diff, EM_POSFROMCHAR, &mut position as *mut _ as usize, character);
    Some(position.y)
}

unsafe fn line_end_x(diff: HWND, line: usize) -> i32 {
    let character = SendMessageW(diff, EM_LINEINDEX, line, 0);
    let length = SendMessageW(diff, EM_LINELENGTH, character as usize, 0);
    let mut position = POINTL { x: 0, y: 0 };
    SendMessageW(diff, EM_POSFROMCHAR, &mut position as *mut _ as usize, character + length);
    position.x
}

unsafe fn paint_conflicts(diff: HWND, surface: &Surface) {
    let Some(document) = surface.diff.as_ref().filter(|document| document.is_conflict()) else {
        return;
    };
    let colors = conflict_colors();
    let mut client: RECT = zeroed();
    GetClientRect(diff, &mut client);
    let first = SendMessageW(diff, EM_GETFIRSTVISIBLELINE, 0, 0).max(0) as usize;
    let line_height = match (line_top(diff, first), line_top(diff, first + 1)) {
        (Some(top), Some(next)) if next > top => next - top,
        _ => workspace::units(diff, 18),
    };
    let dc = GetDC(diff);
    let strip = workspace::units(diff, 4);
    let marks_width = workspace::units(diff, 6);
    let text_right = client.right - marks_width;
    for (index, block) in document.conflicts.iter().enumerate() {
        let Some(block_top) = line_top(diff, block.start) else {
            continue;
        };
        if block_top > client.bottom || block_top + line_height * (block.end - block.start + 1) as i32 <= 0 {
            continue;
        }
        let roles = [(block.ours.clone(), 0), (block.base.clone().unwrap_or(0..0), 1), (block.theirs.clone(), 2)];
        for line in block.lines() {
            let Some(top) = line_top(diff, line).filter(|top| *top < client.bottom && top + line_height > 0) else {
                continue;
            };
            let bottom = top + line_height;
            if let Some(title) = block.title_of_line(line) {
                fill(dc, rect(0, top, text_right, bottom), colors.bar);
                label(dc, surface.fonts.bold, colors.bar_ink, title, rect(strip + workspace::units(diff, 6), top, text_right, bottom), 0);
            }
            else if line == block.end {
                fill(dc, rect(0, top, text_right, bottom), palette().canvas);
                let middle = (top + bottom) / 2;
                fill(dc, rect(0, middle - 1, text_right, middle + 1), colors.bar);
            }
            else if let Some((_, band)) = roles.iter().find(|(range, _)| range.contains(&line)) {
                let end = line_end_x(diff, line).max(0);
                fill(dc, rect(end, top, text_right, bottom), colors.bands[*band]);
            }
            if surface.conflict_cursor == Some(index) {
                fill(dc, rect(0, top, strip, bottom), colors.current);
            }
        }
    }
    let line_count = SendMessageW(diff, EM_GETLINECOUNT, 0, 0).max(1) as usize;
    fill(dc, rect(text_right, 0, client.right, client.bottom), palette().canvas);
    for (index, (start, end)) in conflicts::overview_marks(&document.conflicts, line_count).enumerate() {
        let top = client.top + (start * client.bottom as f64) as i32;
        let bottom = (client.top + (end * client.bottom as f64) as i32).max(top + workspace::units(diff, 3));
        let color = if surface.conflict_cursor == Some(index) { colors.current } else { colors.mark };
        fill(dc, rect(text_right + 1, top, client.right, bottom), color);
    }
    ReleaseDC(diff, dc);
}

pub(super) unsafe extern "system" fn conflict_overlay(
    window: HWND,
    message: u32,
    parameter: WPARAM,
    data: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    let result = DefSubclassProc(window, message, parameter, data);
    if message == WM_PAINT {
        if let Some(surface) = surface(GetParent(window)) {
            if let Ok(surface) = surface.try_borrow() {
                paint_conflicts(window, &surface);
            }
        }
    }
    result
}

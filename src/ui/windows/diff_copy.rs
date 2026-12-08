use super::*;
use crate::ui::diff::{copy_lines, LineKind};

const EM_EXGETSEL: u32 = WM_USER + 52;
const EM_EXLINEFROMCHAR: u32 = WM_USER + 54;
const EM_GETSELTEXT: u32 = WM_USER + 62;

impl Window {
    pub fn set_diff_menu_control(&self, control: i32) {
        self.diff_menu_control.set(control);
    }

    pub fn diff_menu_control(&self) -> i32 {
        self.diff_menu_control.get()
    }

    pub fn control_origin(&self, control: i32) -> (i32, i32) {
        let mut corner = POINT { x: 0, y: 0 };
        unsafe { ClientToScreen(self.control(control), &mut corner) };
        (corner.x, corner.y)
    }

    fn unified_selection(&self) -> Option<[i32; 2]> {
        let mut selection = [0i32; 2];
        self.send(DIFF, EM_EXGETSEL, 0, selection.as_mut_ptr() as isize);
        (selection[0] != selection[1]).then_some(selection)
    }

    pub fn diff_copy_state(&self, control: i32) -> (bool, bool) {
        let has_selection = if control == DIFF {
            self.unified_selection().is_some()
        }
        else {
            self.send(control, LVM_GETSELECTEDCOUNT, 0, 0) > 0
        };
        let plain = self.displayed_diff.as_ref().is_none_or(|document| document.plain);
        (has_selection && self.displayed_diff.is_some(), plain)
    }

    pub fn select_all_diff(&self, control: i32) {
        if control == DIFF {
            self.send(DIFF, EM_SETSEL, 0, -1);
            return;
        }
        let mut item: LVITEMW = unsafe { zeroed() };
        item.stateMask = LVIS_SELECTED;
        item.state = LVIS_SELECTED;
        self.send(control, LVM_SETITEMSTATE, usize::MAX, &item as *const _ as isize);
    }

    pub fn diff_copy_text(&self, control: i32, as_diff: bool) -> Option<String> {
        let document = self.displayed_diff.as_ref()?;
        let strip_markers = !as_diff && !document.plain;
        if control != DIFF {
            if as_diff {
                return Some(copy_lines(&document.text, self.diff_selection(control)?, false));
            }
            let side = usize::from(control == SPLIT_NEW);
            let rows = self.selected_rows(control);
            if rows.is_empty() {
                return None;
            }
            let lines: Vec<&str> = rows
                .iter()
                .filter_map(|row| document.split.rows.get(*row))
                .map(|pair| &pair[side])
                .filter(|line| !matches!(line.kind, LineKind::Padding | LineKind::Hunk))
                .map(|line| line.text.as_str())
                .collect();
            return Some(lines.join("\r\n"));
        }
        let [start, end] = self.unified_selection()?;
        let line_of = |character: i32| self.send(DIFF, EM_EXLINEFROMCHAR, 0, character as isize) as usize;
        let first = line_of(start) + document.first_displayed_line;
        let last = line_of(end - 1) + document.first_displayed_line;
        if first != last || as_diff {
            return Some(copy_lines(&document.text, first..last + 1, strip_markers));
        }
        let mut selected = vec![0u16; (end - start) as usize + 1];
        let length = self.send(DIFF, EM_GETSELTEXT, 0, selected.as_mut_ptr() as isize).max(0) as usize;
        let column = (start - self.send(DIFF, EM_LINEINDEX, line_of(start), 0) as i32).max(0) as usize;
        let skipped = document.content_column(first).saturating_sub(column).min(length);
        let text = String::from_utf16_lossy(&selected[skipped..length]);
        Some(text.trim_end_matches(['\r', '\n']).to_owned())
    }
}

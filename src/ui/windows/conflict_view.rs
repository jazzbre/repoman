use super::*;
use crate::ui::conflicts::Pick;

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

fn short_label(label: &str, fallback: &str) -> String {
    let label = if label.is_empty() { fallback } else { label };
    if label.chars().count() > 20 {
        format!("{}…", label.chars().take(19).collect::<String>())
    }
    else {
        label.to_owned()
    }
}

impl FormattedDiff {
    pub fn source_text(&self) -> &str {
        &self.text
    }

    pub fn conflict_labels(&self, block: usize) -> Option<(String, String)> {
        let block = self.conflicts.get(block)?;
        Some((short_label(&block.ours_label, "ours"), short_label(&block.theirs_label, "theirs")))
    }
}

impl Window {
    pub fn set_conflict_actions(&self, enabled: bool) {
        if self.conflict_actions.replace(enabled) != enabled && !enabled {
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
        let Some(index) = self.conflict_actions.get().then(|| self.conflict_block_at(point)).flatten() else {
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
        let Some((top, _)) = self.diff_line_span(DIFF, &(start..start + 1)) else {
            self.hide_conflict_buttons();
            return;
        };
        let (ours, theirs) = document.conflict_labels(index).unwrap_or_default();
        let mut origin = POINT { x: area.right - workspace::units(self.handle, 8), y: top.clamp(0, (area.bottom - height).max(0)) };
        unsafe {
            ClientToScreen(self.control(DIFF), &mut origin);
            ScreenToClient(self.handle, &mut origin);
        }
        let mut right = origin.x;
        for (id, caption) in CONFLICT_BUTTONS.into_iter().zip([format!("Take {ours}"), format!("Take {theirs}"), "Take Both".to_owned()]).rev() {
            if self.text(id) != caption {
                self.set_text(id, &caption);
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

    pub fn conflict_target(&self) -> Option<(Arc<FormattedDiff>, usize)> {
        let index = self.surface.borrow_mut().menu_conflict_block.take().or(self.conflict_block.get())?;
        Some((self.displayed_diff.clone()?, index))
    }

    pub fn conflict_context(&self, point: Option<(i32, i32)>) -> Option<(String, String)> {
        if !self.conflict_actions.get() {
            return None;
        }
        let index = match point {
            Some(point) => self.conflict_block_at(self.client_point(DIFF, point)),
            None => self.conflict_block.get(),
        }?;
        self.surface.borrow_mut().menu_conflict_block = Some(index);
        self.displayed_diff.as_ref()?.conflict_labels(index)
    }
}

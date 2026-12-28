use super::*;
use crate::ui::conflicts::{self, ConflictBlock, LineRole};
use crate::ui::diff::{self, Hunks, SplitDiff};
use crate::vcs::media::Preview;
use std::ops::Range;

#[derive(PartialEq, Eq)]
pub struct FormattedDiff {
    pub(crate) media: Option<Arc<Preview>>,
    pub(crate) hunks: Option<Hunks>,
    text: String,
    split: SplitDiff,
    conflicts: Vec<ConflictBlock>,
    plain: bool,
    lines: Vec<Range<usize>>,
    changed: Vec<Range<usize>>,
    roles: Vec<LineRole>,
    revision_numbers: Vec<[Option<usize>; 2]>,
}

impl FormattedDiff {
    pub fn historical(text: &str, file: bool) -> Self {
        if !file {
            if let Some(header) = text.lines().find(|line| line.starts_with("@@ ")) {
                let offset = header.as_ptr() as usize - text.as_ptr() as usize;
                let mut document = Self::formatted(&text[offset..], false);
                document.revision_numbers.resize(document.lines.len(), [None; 2]);
                for pair in &document.split.rows {
                    for (side, line) in pair.iter().enumerate() {
                        if let Some(source) = line.source {
                            document.revision_numbers[source][side] = line.number;
                        }
                    }
                }
                return document;
            }
        }
        Self::formatted(text, file)
    }
    fn formatted(text: &str, file: bool) -> Self {
        let split = if file {
            SplitDiff::default()
        }
        else {
            SplitDiff::parse(text)
        };
        let lines: Vec<_> = text
            .lines()
            .map(|line| {
                let offset = line.as_ptr() as usize - text.as_ptr() as usize;
                offset..offset + line.len()
            })
            .collect();
        let changed = split.changed_in_patch(lines.len());
        Self {
            media: None,
            hunks: None,
            text: text.into(),
            split,
            conflicts: vec![],
            plain: file,
            lines,
            changed,
            roles: vec![],
            revision_numbers: vec![],
        }
    }
    pub fn new(text: &str) -> Self {
        Self {
            hunks: Hunks::parse(text),
            ..Self::formatted(text, false)
        }
    }
    pub fn conflict(text: &str, conflicts: Vec<ConflictBlock>) -> Self {
        let mut document = Self::historical(text, true);
        document.roles = conflicts::line_roles(document.lines.len(), &conflicts);
        document.conflicts = conflicts;
        document
    }
    fn conflict_heading(&self, line: usize) -> Option<&str> {
        let index = self.conflicts.partition_point(|block| block.end < line);
        self.conflicts.get(index)?.title_of_line(line)
    }
    pub fn is_conflict(&self) -> bool {
        !self.conflicts.is_empty()
    }
    pub fn source_text(&self) -> &str {
        &self.text
    }
    pub fn partial_patch(&self, lines: Range<usize>, reverse: bool) -> Option<String> {
        self.hunks.as_ref()?.partial(lines, reverse)
    }
}

#[derive(Default)]
pub(super) struct PreviewView {
    document: Option<Arc<FormattedDiff>>,
    unified_local: bool,
    split_history: bool,
    menu: Cell<i32>,
    pub(super) generation: Cell<u64>,
    next_row: Cell<usize>,
    pending: Cell<bool>,
    patch: RefCell<Option<Range<usize>>>,
    conflict: Cell<Option<usize>>,
    allowed: Cell<bool>,
    actions: Cell<[Option<Action>; 2]>,
}

fn styled_line(text: &str, kind: u8, changed: Range<usize>, number: Option<usize>, actionable: bool) -> Value {
    let prefix = text.get(..changed.start).unwrap_or_default().encode_utf16().count();
    let length = text.get(changed).unwrap_or_default().encode_utf16().count();
    json!([text, kind, prefix, length, number, actionable])
}

impl Window {
    pub fn media_preview(&self) -> Option<Arc<Preview>> {
        self.preview.document.as_ref()?.media.clone()
    }
    pub fn preview(&mut self, text: &str) {
        self.show_diff(Arc::new(FormattedDiff::historical(text, true)));
    }
    pub fn show_diff(&mut self, document: Arc<FormattedDiff>) {
        if self
            .preview
            .document
            .as_ref()
            .is_some_and(|shown| Arc::ptr_eq(shown, &document))
        {
            return;
        }
        self.preview.document = Some(document);
        self.preview.next_row.set(0);
        self.preview.conflict.set(None);
        self.preview.patch.take();
        self.render_diff_batch();
    }
    pub fn refresh_diff(&mut self, previous: &Arc<FormattedDiff>, document: Arc<FormattedDiff>) {
        if self
            .preview
            .document
            .as_ref()
            .is_some_and(|shown| Arc::ptr_eq(shown, previous))
        {
            self.show_diff(document);
        }
    }
    pub fn switch_diff_mode(&mut self) {
        if self.browser.history {
            self.preview.split_history ^= true;
        }
        else {
            self.preview.unified_local ^= true;
        }
        self.preview.next_row.set(0);
        self.render_diff_batch();
    }
    pub fn rendering_diff(&self) -> bool {
        self.preview.pending.get()
    }
    pub fn render_diff_batch(&self) {
        let Some(document) = &self.preview.document else { return };
        let prefer_split = if self.browser.history { self.preview.split_history } else { !self.preview.unified_local };
        let split = prefer_split && !document.split.rows.is_empty();
        let start = self.preview.next_row.get();
        let total = if split {
            document.split.rows.len()
        }
        else {
            document.lines.len()
        };
        if start > 0 && start >= total {
            return;
        }
        if start == 0 {
            self.preview.generation.set(self.preview.generation.get().wrapping_add(1));
        }
        let actionable = |source| document.hunks.as_ref().and_then(|hunks| hunks.block_at(source)).is_some();
        let end = (start + 256).min(total);
        let rows: Vec<_> = if split {
            document.split.rows[start..end]
                .iter()
                .map(|pair| {
                    let changed = pair[0].source.or(pair[1].source).is_some_and(actionable);
                    json!(pair.each_ref().map(|line| styled_line(
                        &line.text,
                        line.kind as u8,
                        line.changed.clone(),
                        line.number,
                        changed
                    )))
                })
                .collect()
        }
        else {
            (start..end)
                .map(|index| {
                    let line = &document.text[document.lines[index].clone()];
                    let kind = match document.roles.get(index).copied().unwrap_or(LineRole::Plain) {
                        LineRole::Marker => 8,
                        LineRole::Ours => 5,
                        LineRole::Base => 6,
                        LineRole::Theirs => 7,
                        _ if document.plain => 0,
                        _ if line.starts_with('+') => 2,
                        _ if line.starts_with('-') => 1,
                        _ if line.starts_with("@@") => 3,
                        _ => 0,
                    };
                    let mut row = styled_line(
                        if kind == 8 { document.conflict_heading(index).unwrap_or_default() } else { line },
                        kind,
                        document.changed[index].clone(),
                        document.plain.then_some(index + 1),
                        actionable(index) || (document.is_conflict() && kind != 0)
                    );
                    if let Some(numbers) = document.revision_numbers.get(index) {
                        row[4] = json!(numbers);
                    }
                    json!([row])
                })
                .collect()
        };
        let media = document.media.as_deref();
        request(json!([
            "diff",
            rows,
            split,
            document.is_conflict(),
            media.and_then(Preview::button),
            media.map(|preview| &preview.captions),
            !document.split.rows.is_empty(),
            start,
            self.preview.generation.get(),
            (start == 0 && document.is_conflict()).then(|| {
                conflicts::overview_marks(&document.conflicts, document.lines.len()).collect::<Vec<_>>()
            })
        ]));
        self.preview.next_row.set(end);
        self.preview.pending.set(end < total);
        if end < total {
            let _ = EVENTS.get().unwrap().send(json!(["render"]));
        }
        else if document.is_conflict() && self.preview.conflict.get().is_none() {
            self.step_conflict(true);
        }
        if start > 0 {
            return;
        }
        if let Some(pictures) = media.and_then(|preview| preview.pictures.as_ref()) {
            extern "C" {
                fn repoman_picture(side: i32, width: i32, height: i32, pixels: *const u8);
            }
            for (index, picture) in pictures.iter().enumerate() {
                unsafe {
                    repoman_picture(index as i32, picture.width, picture.height, picture.pixels.as_ptr());
                }
            }
        }
    }
    pub fn set_patch_actions(&self, actions: [Option<Action>; 2]) {
        self.preview.actions.set(actions);
        self.update_patch_buttons();
    }
    pub fn update_patch_buttons(&self) {
        let [primary, discard] = self.preview.actions.get();
        request(json!([
            "actions",
            primary.map(|action| if action == Action::Stage { "Stage" } else { "Unstage" }),
            discard.is_some(),
            self.preview.allowed.get(),
            ([
                ContextCommand::PrimaryLines,
                ContextCommand::DiscardLines,
                ContextCommand::TakeOurs,
                ContextCommand::TakeTheirs,
                ContextCommand::TakeBoth
            ]
            .map(|command| command as i32))
        ]));
    }
    pub fn set_conflict_actions(&self, enabled: bool) {
        self.preview.allowed.set(enabled);
    }
    pub fn step_conflict(&self, forward: bool) {
        let Some(document) = &self.preview.document else { return };
        let index = conflicts::step(self.preview.conflict.get(), document.conflicts.len(), forward);
        self.preview.conflict.set(index);
        if let Some(index) = index {
            self.set_text(
                CONFLICT_POSITION,
                &conflicts::position_text(Some(index), document.conflicts.len()),
            );
            self.restore_top_row(DIFF, document.conflicts[index].start);
            request(json!(["conflictRow", document.conflicts[index].start, document.conflicts[index].end, index]));
        }
    }
    pub fn conflict_context(&self, point: Option<Point>) -> bool {
        if !self.preview.allowed.get() {
            return false;
        }
        let Some(document) = &self.preview.document else {
            return false;
        };
        if let Some((line, _)) = point {
            self.preview.conflict.set(
                document
                    .conflicts
                    .iter()
                    .position(|block| block.lines().contains(&(line as usize))),
            );
        }
        self.preview.conflict.get().is_some()
    }
    pub fn conflict_target(&self) -> Option<(Arc<FormattedDiff>, usize)> {
        if !self.preview.allowed.get() {
            return None;
        }
        Some((self.preview.document.clone()?, self.preview.conflict.get()?))
    }
    pub fn blame_commit_at(&self, point: Option<Point>) -> Option<String> {
        let line = self.preview.document.as_ref()?.text.lines().nth(point?.0 as usize)?;
        crate::vcs::blame::commit_of_line(line).map(str::to_owned)
    }
    fn source_line(&self, control: i32, row: usize) -> Option<usize> {
        if control == DIFF {
            return Some(row);
        }
        let pair = self.preview.document.as_ref()?.split.rows.get(row)?;
        let side = usize::from(control == SPLIT_NEW);
        pair[side].source.or(pair[1 - side].source)
    }
    fn selected_lines(&self, control: i32) -> Option<Range<usize>> {
        let rows = self.selected_rows(control);
        if rows.windows(2).any(|pair| pair[1] != pair[0] + 1) {
            return None;
        }
        if control == DIFF {
            return Some(*rows.first()?..rows.last()? + 1);
        }
        let document = self.preview.document.as_ref()?;
        let mut sources = rows
            .into_iter()
            .filter_map(|row| document.split.rows.get(row))
            .flatten()
            .filter_map(|line| line.source);
        let first = sources.next()?;
        Some(sources.fold(first..first + 1, |range, index| {
            range.start.min(index)..range.end.max(index + 1)
        }))
    }
    pub(super) fn target_hovered_block(&self, control: i32, row: usize) -> Option<()> {
        self.preview.patch.take();
        let hunks = self.preview.document.as_ref()?.hunks.as_ref()?;
        let block = hunks.block_at(self.source_line(control, row)?)?;
        self.preview.patch.replace(Some(block));
        Some(())
    }
    pub fn patch_context(&self, control: i32, point: Option<Point>) -> Option<(bool, Point)> {
        self.preview.patch.take();
        let hunks = self.preview.document.as_ref()?.hunks.as_ref()?;
        let selected = self.selected_lines(control).filter(|lines| hunks.has_changes(lines));
        let selection = selected.is_some();
        let lines = selected.or_else(|| hunks.block_at(self.source_line(control, point?.0 as usize)?))?;
        self.preview.patch.replace(Some(lines));
        Some((selection, point.unwrap_or_default()))
    }
    pub fn patch_target(&self) -> Option<(Arc<FormattedDiff>, Range<usize>)> {
        Some((self.preview.document.clone()?, self.preview.patch.take()?))
    }
    pub fn set_diff_menu_control(&self, control: i32) {
        self.preview.menu.set(control);
    }
    pub fn diff_menu_control(&self) -> i32 {
        self.preview.menu.get()
    }
    pub fn diff_copy_state(&self, control: i32) -> (bool, bool) {
        (
            self.selected_lines(control).is_some(),
            self.preview.document.as_ref().is_none_or(|document| document.plain),
        )
    }
    pub fn select_all_diff(&self, control: i32) {
        request(json!(["all", control]));
    }
    pub fn diff_copy_text(&self, control: i32, as_diff: bool) -> Option<String> {
        let document = self.preview.document.as_ref()?;
        let lines = self.selected_lines(control)?;
        if control != DIFF && !as_diff {
            let side = usize::from(control == SPLIT_NEW);
            return Some(
                self.selected_rows(control)
                    .iter()
                    .filter_map(|&row| {
                        let line = &document.split.rows.get(row)?[side];
                        line.source.map(|_| line.text.as_str())
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
        }
        Some(diff::copy_lines(&document.text, lines, !as_diff && !document.plain).replace("\r\n", "\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_words_use_appkit_utf16_offsets() {
        assert_eq!(styled_line("😀café", 2, 4..9, None, true), json!(["😀café", 2, 2, 4, null, true]));
    }

    #[test]
    fn conflict_headings_preserve_source_markers_for_resolution() {
        let source = "<<<<<<< mine\nleft\n=======\nright\n>>>>>>> theirs\n";
        let mut blocks = conflicts::parse(source.lines());
        conflicts::name_sides(&mut blocks, str::to_owned);
        let document = FormattedDiff::conflict(source, blocks);
        assert_eq!(document.conflict_heading(0), Some("Ours · mine"));
        assert_eq!(document.conflict_heading(2), Some("Theirs · theirs"));
        assert_eq!(document.conflict_heading(4), None);
        assert_eq!(document.source_text(), source);
    }

    #[test]
    fn history_gutters_follow_both_sides_of_each_hunk() {
        let patch = "--- a/f\n+++ b/f\n@@ -3,2 +5,2 @@\n same\n-gone\n+added\n@@ -20 +30 @@\n-a\n+b\n";
        let document = FormattedDiff::historical(patch, false);
        assert_eq!(document.revision_numbers[1], [Some(3), Some(5)]);
        assert_eq!(document.revision_numbers[2], [Some(4), None]);
        assert_eq!(document.revision_numbers[3], [None, Some(6)]);
        assert_eq!(document.revision_numbers[6], [None, Some(30)]);
        assert!(FormattedDiff::new(patch).revision_numbers.is_empty());
    }

    #[test]
    fn patch_sources_survive_unified_and_split_display() {
        let patch = "diff --git a/file b/file\n--- a/file\n+++ b/file\n@@ -1 +1,2 @@\n-old\n+new\n+second\n";
        let document = FormattedDiff::new(patch);
        assert_eq!(&document.text[document.lines[5].clone()], "+new");
        let replacement = document.split.rows.iter().find(|pair| pair[1].text == "new").unwrap();
        assert_eq!(replacement[0].source, Some(4));
        assert_eq!(replacement[1].source, Some(5));
        let staged = document.partial_patch(4..6, false).unwrap();
        assert!(staged.contains("-old\n+new\n"));
        assert!(!staged.contains("+second"));
        assert!(FormattedDiff::historical(patch, false)
            .partial_patch(4..6, false)
            .is_none());
    }
}

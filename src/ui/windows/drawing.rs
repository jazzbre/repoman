use super::*;
use crate::vcs::bisect::BisectMark;
use crate::ui::browser::{FilePage, Inspector, Page};
use crate::ui::diff::LineKind;
use crate::vcs::history::{History, LabelKind};
use crate::ui::palette::blend;



pub(super) use crate::ui::references::ReferenceRow;

pub(super) struct Surface {
    pub menu_items: Vec<menu::MenuItem>,
    pub snapshot: Option<Arc<WorkingFiles>>,
    pub log: Option<Arc<History>>,
    pub files: Option<Arc<FilePage>>,
    pub file_rows: Vec<usize>,
    pub expanded: std::collections::HashSet<String>,
    pub diff: Option<Arc<FormattedDiff>>,
    pub menu_patch_target: Option<(usize, usize)>,
    pub menu_conflict_block: Option<usize>,
    pub conflict_cursor: Option<usize>,
    pub search_states: [SearchState; 3],
    pub amend: bool,
    pub push_after_commit: bool,
    pub single_message_box: bool,
    pub sequence_can_skip: Option<bool>,
    pub message: String,
    pub page: Page,
    pub reflog: bool,
    pub tab: Inspector,
    pub provider: Option<ProviderKind>,
    pub panes: PaneDividers,
    pub split_local: bool,
    pub split_history: bool,
    pub revision: Option<usize>,
    pub selected_file: Option<usize>,
    pub repo_names: Vec<String>,
    pub workspaces: Vec<String>,
    pub repository_activity: Vec<Option<Instant>>,
    pub workspace_activity: Vec<Option<Instant>>,
    pub modified_tabs: Vec<bool>,
    pub reference_log: Option<Arc<History>>,
    pub reference_rows: Vec<ReferenceRow>,
    pub collapsed_reference_groups: Vec<&'static str>,
    pub fonts: fonts::Fonts,
    pub chrome: HBRUSH,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct SearchState {
    pub regex: bool,
    pub invalid: bool,
}

impl Surface {
    pub unsafe fn new(window: HWND) -> Self {
        Self {
            menu_items: Vec::new(),
            snapshot: None,
            log: None,
            files: None,
            file_rows: Vec::new(),
            expanded: Default::default(),
            diff: None,
            menu_patch_target: None,
            menu_conflict_block: None,
            conflict_cursor: None,
            search_states: Default::default(),
            amend: false,
            push_after_commit: false,
            single_message_box: false,
            sequence_can_skip: None,
            message: String::new(),
            page: Page::Local,
            reflog: false,
            tab: Inspector::Commit,
            provider: None,
            panes: PaneDividers::default(),
            split_local: true,
            split_history: false,
            revision: None,
            selected_file: None,
            repo_names: Vec::new(),
            workspaces: Vec::new(),
            repository_activity: Vec::new(),
            workspace_activity: Vec::new(),
            modified_tabs: Vec::new(),
            reference_log: None,
            reference_rows: Vec::new(),
            collapsed_reference_groups: Vec::new(),
            fonts: fonts::Fonts::new(window, &Appearance::default()),
            chrome: CreateSolidBrush(palette().chrome),
        }
    }
    pub fn bisect(&self) -> Option<&crate::vcs::bisect::Bisect> {
        self.log.as_ref()?.bisect.as_ref()
    }

    pub fn history_header_height(&self) -> i32 {
        if self.bisect().is_some() { 66 } else { 34 }
    }

    pub fn shows_staging_area(&self) -> bool {
        self.provider.is_none_or(|provider| provider == ProviderKind::Git)
    }

    pub fn toolbar_actions(&self) -> &'static [Action] {
        self.provider.map_or(&[], |provider| provider.provider().features().toolbar_actions)
    }

    pub fn diff_mode_label(&self) -> &'static str {
        if !self.split() {
            "Split"
        }
        else if self.diff.as_ref().and_then(|document| document.media.as_ref()).is_some_and(|preview| preview.pictures.is_some()) {
            "Wipe"
        }
        else {
            "Unified"
        }
    }

    pub fn split(&self) -> bool {
        let unsplittable = self.diff.as_ref().is_some_and(|document| document.is_conflict() || document.is_file());
        if self.page == Page::Local {
            self.split_local && !unsplittable
        }
        else {
            self.tab == Inspector::Changes && self.split_history && !unsplittable
        }
    }
    pub(super) fn folder_event(&self, group: usize, row: usize, expand: Option<bool>) -> Option<Event> {
        let files = self.snapshot.as_ref()?;
        let folder = files.rows[group].get(row)?.folder.as_deref()?;
        if expand.is_some_and(|expand| expand != files.collapsed[group].contains(folder)) {
            return None;
        }
        Some(Event::ToggleFolder(files.clone(), group, folder.to_owned()))
    }
    pub fn row_text(&self, control: i32, row: usize) -> &str {
        match control {
            CHANGES | STAGED => self.snapshot.as_ref().and_then(|files| {
                files.rows[usize::from(control == STAGED)].get(row).map(|row| files.row_path(row))
            }).unwrap_or(""),
            HISTORY_LIST => self
                .log
                .as_ref()
                .and_then(|log| log.revisions.get(row))
                .map_or("", |revision| &revision.subject),
            REVISION_FILES => self
                .files
                .as_ref()
                .and_then(|files| files.nodes.get(*self.file_rows.get(row)?))
                .map_or("", |node| &node.file.path),
            SPLIT_OLD | SPLIT_NEW => self
                .diff
                .as_ref()
                .and_then(|diff| diff.split.rows.get(row))
                .map_or("", |pair| &pair[(control == SPLIT_NEW) as usize].text),
            REFS => match self.reference_rows.get(row) {
                Some(ReferenceRow::Group(name)) => name,
                Some(ReferenceRow::Folder { group, index, end, .. }) => self
                    .reference_log
                    .as_ref()
                    .and_then(|log| log.tree_name(group, *index).get(..*end as usize))
                    .map_or("", |folder| folder.rsplit('/').next().unwrap_or(folder)),
                Some(ReferenceRow::Reference { index, depth }) => self
                    .reference_log
                    .as_ref()
                    .and_then(|log| log.references.get(*index))
                    .map_or("", |reference| {
                        if *depth == 0 {
                            &reference.name
                        }
                        else {
                            reference.name.rsplit('/').next().unwrap_or(&reference.name)
                        }
                    }),
                Some(ReferenceRow::Submodule { index, .. }) => self
                    .reference_log
                    .as_ref()
                    .and_then(|log| log.submodules.get(*index))
                    .map_or("", |submodule| submodule.path.rsplit('/').next().unwrap_or(&submodule.path)),
                Some(ReferenceRow::ProjectUrl) => self.reference_log.as_ref().map_or("", |log| &log.project_url),
                None => "",
            },
            _ => "",
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            DeleteObject(self.chrome);
        }
    }
}

pub(super) unsafe fn surface<'a>(window: HWND) -> Option<&'a RefCell<Surface>> {
    (GetWindowLongPtrW(window, GWLP_USERDATA) as *const RefCell<Surface>).as_ref()
}

pub(super) fn rect(x: i32, y: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left: x,
        top: y,
        right,
        bottom,
    }
}
pub(super) unsafe fn fill(dc: HDC, area: RECT, color: u32) {
    SetDCBrushColor(dc, color);
    FillRect(dc, &area, GetStockObject(DC_BRUSH) as HBRUSH);
}
pub(super) unsafe fn outline(dc: HDC, area: &RECT, color: u32) {
    SetDCBrushColor(dc, color);
    FrameRect(dc, area, GetStockObject(DC_BRUSH) as HBRUSH);
}
pub(super) unsafe fn label(
    dc: HDC,
    font: HFONT,
    color: u32,
    text: &str,
    mut area: RECT,
    flags: u32,
) {
    SelectObject(dc, font);
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, color);
    let value = wide(text);
    DrawTextW(
        dc,
        value.as_ptr(),
        (value.len() - 1) as i32,
        &mut area,
        DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS | flags,
    );
}
unsafe fn measure(dc: HDC, font: HFONT, text: &str) -> i32 {
    SelectObject(dc, font);
    let text = wide(text);
    let mut size: SIZE = zeroed();
    GetTextExtentPoint32W(dc, text.as_ptr(), (text.len() - 1) as i32, &mut size);
    size.cx
}
unsafe fn line(dc: HDC, color: u32, x: i32, y: i32, to_x: i32, to_y: i32) {
    SelectObject(dc, GetStockObject(DC_PEN));
    SetDCPenColor(dc, color);
    MoveToEx(dc, x, y, null_mut());
    LineTo(dc, to_x, to_y);
}
pub(super) fn visible_activity(activity: &[Option<Instant>], index: usize) -> Option<Instant> {
    activity.get(index).copied().flatten().filter(|started| started.elapsed() >= crate::ui::activity::DELAY)
}


pub(super) unsafe fn spinner(dc: HDC, color: u32, background: u32, x: i32, y: i32, radius: i32, dot_radius: i32, started: Instant) {
    for (dx, dy, fade) in crate::ui::activity::dots(started.elapsed()) {
        dot(
            dc,
            blend(color, background, fade),
            x + (radius as f32 * dx).round() as i32,
            y + (radius as f32 * dy).round() as i32,
            dot_radius,
        );
    }
}

pub(super) unsafe fn dot(dc: HDC, color: u32, x: i32, y: i32, r: i32) {
    SelectObject(dc, GetStockObject(DC_PEN));
    SelectObject(dc, GetStockObject(DC_BRUSH));
    SetDCPenColor(dc, color);
    SetDCBrushColor(dc, color);
    Ellipse(dc, x - r, y - r, x + r + 1, y + r + 1);
}
fn file_badge(status: &str) -> (&str, u32) {
    match status {
        "New" => ("+", rgb(70, 167, 90)),
        "Added" | "A" => ("A", rgb(51, 114, 181)),
        "Deleted" | "D" => ("D", rgb(186, 65, 64)),
        "Missing" => ("−", rgb(181, 96, 65)),
        "Ignored" => ("I", rgb(98, 109, 124)),
        "Renamed" | "R" => ("R", rgb(92, 144, 191)),
        status if crate::vcs::CONFLICT_STATUSES.contains(&status) => ("!", rgb(207, 89, 82)),
        "Modified" | "M" | "Properties" => ("M", rgb(187, 149, 43)),
        _ => ("•", rgb(105, 126, 150)),
    }
}
pub(super) fn initials(author: &str) -> String {
    author
        .split_whitespace()
        .take(2)
        .filter_map(|word| word.chars().next())
        .flat_map(char::to_uppercase)
        .collect()
}
pub(super) unsafe fn draw_row(window: HWND, control: i32, draw: &NMLVCUSTOMDRAW, data: &Surface) {
    let colors = palette();
    let list = draw.nmcd.hdr.hwndFrom;
    let row = draw.nmcd.dwItemSpec;
    let dc = draw.nmcd.hdc;
    let saved = SaveDC(dc);
    let mut bounds: RECT = zeroed();
    SendMessageW(list, LVM_GETITEMRECT, row, &mut bounds as *mut _ as isize);
    let mut client: RECT = zeroed();
    GetClientRect(list, &mut client);
    let scale = |value| workspace::units(window, value);
    let top = bounds.top;
    let bottom = bounds.bottom;
    let center_y = (top + bottom) / 2;
    let selected = SendMessageW(list, LVM_GETITEMSTATE, row, LVIS_SELECTED as isize) != 0;
    let secondary_ink = if selected {
        colors.ink
    }
    else {
        colors.muted
    };
    let background = if selected {
        if GetFocus() == list {
            colors.selected
        }
        else {
            colors.inactive_selection
        }
    }
    else if control == REVISION_FILES && data.tab == Inspector::Commit {
        colors.inspect
    }
    else if control == REFS {
        colors.panel
    }
    else {
        colors.canvas
    };
    fill(dc, rect(0, top, client.right, bottom), background);
    let mut x = bounds.left + scale(7);
    match control {
        CHANGES | STAGED | REVISION_FILES => {
            let mut name = "";
            let mut status = "";
            let mut directory = false;
            let mut tree = false;
            if control == REVISION_FILES {
                if let Some(node) = data
                    .files
                    .as_ref()
                    .and_then(|files| files.nodes.get(*data.file_rows.get(row)?))
                {
                    tree = data.tab == Inspector::Tree;
                    directory = node.directory;
                    name = if tree {
                        node.file.path.rsplit('/').next().unwrap_or(&node.file.path)
                    }
                    else {
                        &node.file.path
                    };
                    status = &node.file.status;
                    if tree {
                        x += scale(14) * node.depth.min(40) as i32;
                        let caret = if directory && data.expanded.contains(&node.file.path) {
                            "⌄"
                        }
                        else if directory {
                            "›"
                        }
                        else {
                            ""
                        };
                        label(
                            dc,
                            data.fonts.normal,
                            secondary_ink,
                            caret,
                            rect(x, top, x + scale(12), bottom),
                            0,
                        );
                        x += scale(13);
                    }
                }
            }
            else if let Some(files) = &data.snapshot {
                let group = usize::from(control == STAGED);
                if let Some(entry) = files.rows[group].get(row) {
                    let path = files.row_path(entry);
                    tree = files.options.tree;
                    name = if tree {
                        filename(path)
                    }
                    else {
                        path
                    };
                    let change = entry.change.map(|index| &files.status.changes[index]);
                    status = change.map_or("", |change| change.status.as_str());
                    directory = entry.folder.is_some() || change.is_some_and(|change| change.directory);
                    if tree {
                        x += scale(14) * entry.depth.min(40) as i32;
                        if let Some(folder) = &entry.folder {
                            let caret = if files.collapsed[group].contains(folder.as_ref()) {
                                "›"
                            }
                            else {
                                "⌄"
                            };
                            label(dc, data.fonts.normal, secondary_ink, caret,
                                rect(x, top, x + scale(12), bottom), 0);
                        }
                        x += scale(13);
                    }
                }
            }
            if !status.is_empty() && (!tree || control != REVISION_FILES) {
                let (mark, color) = file_badge(status);
                let badge = rect(x, center_y - scale(7), x + scale(15), center_y + scale(7));
                fill(dc, badge, color);
                label(dc, data.fonts.small, rgb(255, 255, 255), mark, badge, DT_CENTER);
                x += scale(20);
            }
            if !name.is_empty() {
                label(
                    dc,
                    data.fonts.icon,
                    if directory {
                        colors.accent
                    }
                    else {
                        secondary_ink
                    },
                    if directory {
                        "\u{e8b7}"
                    }
                    else {
                        "\u{e7c3}"
                    },
                    rect(x, top, x + scale(18), bottom),
                    0,
                );
                label(
                    dc,
                    data.fonts.normal,
                    colors.ink,
                    name,
                    rect(x + scale(20), top, bounds.right - scale(3), bottom),
                    0,
                );
            }
        }
        HISTORY_LIST => {
            if let Some(revision) = data.log.as_ref().and_then(|log| log.revisions.get(row)) {
                if revision.head && !selected {
                    fill(dc, rect(0, top, client.right, bottom), colors.head_row());
                }
                let graph_colors = [
                    colors.accent,
                    rgb(119, 187, 101),
                    rgb(72, 166, 228),
                    rgb(201, 124, 206),
                    rgb(238, 127, 99),
                    rgb(99, 196, 185),
                ];
                let graph = &revision.graph;
                let lane_x = |lane: usize| scale(10) + scale(13) * lane.min(15) as i32;
                let mut max_lane = graph.lane;
                for &(from, target_lane, color) in &graph.edges {
                    max_lane = max_lane.max(from).max(target_lane);
                    if from != graph.lane {
                        line(
                            dc,
                            graph_colors[color % 6],
                            lane_x(from),
                            top,
                            lane_x(from),
                            center_y,
                        );
                    }
                    line(
                        dc,
                        graph_colors[color % 6],
                        lane_x(from),
                        center_y,
                        lane_x(target_lane),
                        bottom,
                    );
                }
                if graph.incoming {
                    line(
                        dc,
                        graph_colors[graph.color % 6],
                        lane_x(graph.lane),
                        top,
                        lane_x(graph.lane),
                        center_y,
                    );
                }
                let (dot_color, dot_radius) = match data.bisect().and_then(|bisect| bisect.mark_of(&revision.id)) {
                    Some(BisectMark::Good) => (colors.added_ink, scale(5)),
                    Some(BisectMark::Bad) => (colors.removed_ink, scale(5)),
                    Some(BisectMark::Skip | BisectMark::Reset) => (colors.disabled, scale(5)),
                    None if revision.head => (colors.accent, scale(6)),
                    None => (graph_colors[graph.color % 6], scale(3)),
                };
                dot(dc, dot_color, lane_x(graph.lane), center_y, dot_radius);
                if revision.head {
                    dot(dc, if selected { background } else { colors.head_row() }, lane_x(graph.lane), center_y, scale(3));
                }
                x = lane_x(max_lane) + scale(12);
                let width = client.right;
                let date_x = width - scale(112);
                let hash_x = date_x - scale(76);
                let author_x = hash_x - (width / 7).clamp(scale(80), scale(170));
                let labels_right = author_x - scale(10) - scale(80);
                for reference in &revision.labels {
                    if x >= labels_right {
                        break;
                    }
                    let chip_style = colors.reference_chip(reference.kind);
                    let font = if reference.kind == LabelKind::Current { data.fonts.bold } else { data.fonts.small };
                    let text = reference.text();
                    let chip_width = (measure(dc, font, &text) + scale(12)).min(scale(180)).min(labels_right - x);
                    let chip = rect(x, top + scale(2), x + chip_width, bottom - scale(2));
                    fill(dc, chip, chip_style.fill);
                    if chip_style.border != chip_style.fill {
                        outline(dc, &chip, chip_style.border);
                    }
                    label(dc, font, chip_style.ink, &text, rect(chip.left + scale(4), chip.top, chip.right - scale(4), chip.bottom), DT_CENTER);
                    x += chip_width + scale(5);
                }
                label(
                    dc,
                    if selected || revision.head {
                        data.fonts.bold
                    }
                    else {
                        data.fonts.normal
                    },
                    colors.ink,
                    &revision.subject,
                    rect(x, top, author_x - scale(10), bottom),
                    0,
                );
                let avatar = rect(
                    author_x,
                    center_y - scale(8),
                    author_x + scale(18),
                    center_y + scale(8),
                );
                fill(dc, avatar, colors.selected);
                label(
                    dc,
                    data.fonts.small,
                    colors.ink,
                    &initials(&revision.author),
                    avatar,
                    DT_CENTER,
                );
                label(
                    dc,
                    data.fonts.normal,
                    colors.ink,
                    &revision.author,
                    rect(author_x + scale(23), top, hash_x - scale(4), bottom),
                    0,
                );
                label(
                    dc,
                    data.fonts.small,
                    secondary_ink,
                    revision.id.get(..8).unwrap_or(&revision.id),
                    rect(hash_x, top, date_x - scale(5), bottom),
                    0,
                );
                label(
                    dc,
                    data.fonts.small,
                    secondary_ink,
                    revision.date.get(..16).unwrap_or(&revision.date),
                    rect(date_x, top, width, bottom),
                    0,
                );
            }
        }
        SPLIT_OLD | SPLIT_NEW => {
            if let Some(pair) = data.diff.as_ref().and_then(|diff| diff.split.rows.get(row)) {
                let entry = &pair[(control == SPLIT_NEW) as usize];
                let background = if selected {
                    colors.selected
                }
                else {
                    match entry.kind {
                        LineKind::Added => colors.added_line,
                        LineKind::Removed => colors.removed_line,
                        LineKind::Hunk => colors.inspect,
                        LineKind::Padding => colors.panel,
                        _ => colors.canvas,
                    }
                };
                fill(dc, rect(0, top, client.right, bottom), background);
                let gutter = bounds.left + data.fonts.code_character_width * 6 + scale(4);
                if let Some(number) = entry.number {
                    label(
                        dc,
                        data.fonts.mono,
                        secondary_ink,
                        &number.to_string(),
                        rect(bounds.left, top, gutter - scale(5), bottom),
                        DT_RIGHT,
                    );
                }
                line(dc, colors.edge, gutter, top, gutter, bottom);
                let text = &entry.text;
                SelectObject(dc, data.fonts.mono);
                SetTextColor(
                    dc,
                    if entry.kind == LineKind::Hunk {
                        secondary_ink
                    }
                    else {
                        colors.ink
                    },
                );
                SetBkMode(dc, TRANSPARENT as i32);
                let mut area = rect(gutter + scale(5), top, bounds.right, bottom);
                if !selected && !entry.changed.is_empty() {
                    let [start, end] = [entry.changed.start, entry.changed.end].map(|position| {
                        let mut extent = area;
                        let before = wide(&text[..position]);
                        DrawTextW(
                            dc,
                            before.as_ptr(),
                            (before.len() - 1) as i32,
                            &mut extent,
                            DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX | DT_EXPANDTABS,
                        );
                        if position == 0 { area.left } else { extent.right }
                    });
                    fill(dc, rect(start, top, end, bottom), colors.changed_words()[usize::from(entry.kind == LineKind::Removed)]);
                }
                let value = wide(text);
                DrawTextW(
                    dc,
                    value.as_ptr(),
                    (value.len() - 1) as i32,
                    &mut area,
                    DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_EXPANDTABS,
                );
            }
            else if row == 0 {
                label(
                    dc,
                    data.fonts.normal,
                    secondary_ink,
                    &data.message,
                    rect(scale(8), top, client.right, bottom),
                    0,
                );
            }
        }
        REFS => {
            let text = data.row_text(REFS, row);
            match data.reference_rows.get(row) {
                Some(ReferenceRow::Group(name)) => {
                    let caret = if data.collapsed_reference_groups.contains(name) {
                        "›"
                    }
                    else {
                        "⌄"
                    };
                    label(dc, data.fonts.normal, secondary_ink, caret, rect(x - scale(4), top, x + scale(8), bottom), 0);
                    label(dc, data.fonts.bold, secondary_ink, text, rect(x + scale(8), top, bounds.right, bottom), 0);
                }
                Some(ReferenceRow::Folder { depth, expanded, .. }) => {
                    let level_left = x + scale(14) * (*depth as i32 + 1);
                    let caret = if *expanded { "⌄" } else { "›" };
                    label(dc, data.fonts.normal, secondary_ink, caret, rect(level_left - scale(4), top, level_left + scale(8), bottom), 0);
                    label(dc, data.fonts.normal, secondary_ink, text, rect(level_left + scale(8), top, bounds.right, bottom), 0);
                }
                Some(ReferenceRow::Reference { index, depth }) => {
                    let reference = data.reference_log.as_ref().and_then(|log| log.references.get(*index));
                    let current = reference.is_some_and(|reference| reference.current);
                    let (marker, font, ink) = if current {
                        ("✓", data.fonts.bold, colors.ink)
                    }
                    else {
                        ("·", data.fonts.normal, secondary_ink)
                    };
                    let note = data.reference_log.as_ref().zip(reference).map(|(log, reference)| log.branch_note(reference)).unwrap_or_default();
                    let note_left = bounds.right - scale(6) - measure(dc, data.fonts.normal, &note);
                    label(dc, data.fonts.normal, secondary_ink, &note, rect(note_left, top, bounds.right - scale(6), bottom), 0);
                    let indent = x + scale(14) * (*depth as i32 + 1);
                    label(dc, font, ink, marker, rect(indent, top, indent + scale(10), bottom), 0);
                    label(dc, font, ink, text, rect(indent + scale(10), top, note_left - scale(4), bottom), 0);
                }
                Some(ReferenceRow::Submodule { index, depth }) => {
                    let state = data
                        .reference_log
                        .as_ref()
                        .and_then(|log| log.submodules.get(*index))
                        .map_or("", |submodule| submodule.state.label());
                    let state_left = bounds.right - scale(6) - measure(dc, data.fonts.normal, state);
                    label(dc, data.fonts.normal, colors.accent, state, rect(state_left, top, bounds.right - scale(6), bottom), 0);
                    let indent = x + scale(14) * (*depth as i32 + 1);
                    label(dc, data.fonts.normal, secondary_ink, "·", rect(indent, top, indent + scale(10), bottom), 0);
                    label(dc, data.fonts.normal, colors.ink, text, rect(indent + scale(10), top, state_left - scale(4), bottom), 0);
                }
                Some(ReferenceRow::ProjectUrl) => {
                    label(dc, data.fonts.normal, secondary_ink, text, rect(x + scale(14), top, bounds.right, bottom), 0);
                }
                None => {}
            }
        }
        _ => {}
    }
    RestoreDC(dc, saved);
}

pub(super) unsafe fn draw_control(item: &DRAWITEMSTRUCT, data: &Surface) {
    let colors = palette();
    let dc = item.hDC;
    let saved = SaveDC(dc);
    let r = item.rcItem;
    let id = item.CtlID as i32;
    if id == LFS_IMAGES {
        fill(dc, r, colors.canvas);
        let media = data.diff.as_ref().and_then(|document| document.media.as_ref());
        if let Some((images, captions)) = media.and_then(|preview| Some((preview.pictures.as_ref()?, &preview.captions))) {
            let split = data.split();
            let fraction = GetWindowLongPtrW(item.hwndItem, GWLP_USERDATA) as i32;
            let divider = if split || fraction == 0 { r.right / 2 } else { r.right * fraction / 10000 };
            for (picture, (left, right)) in images.iter().zip([(0, divider), (divider, r.right)]) {
                let saved_clip = SaveDC(dc);
                IntersectClipRect(dc, left, 0, right, r.bottom);
                let (x, y, width, height) = if split {
                    picture.fit(left, right - left, r.bottom)
                }
                else {
                    picture.fit(0, r.right, r.bottom)
                };
                if width <= 0 || height <= 0 {
                    RestoreDC(dc, saved_clip);
                    continue;
                }
                let mut info: BITMAPINFO = zeroed();
                info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
                info.bmiHeader.biWidth = picture.width;
                info.bmiHeader.biHeight = -picture.height;
                info.bmiHeader.biPlanes = 1;
                info.bmiHeader.biBitCount = 32;
                StretchDIBits(dc, x, y, width, height, 0, 0, picture.width, picture.height,
                    picture.pixels.as_ptr().cast(), &info, DIB_RGB_COLORS, SRCCOPY);
                RestoreDC(dc, saved_clip);
            }
            fill(dc, rect(divider - 1, 0, divider + 1, r.bottom), colors.accent);
            let caption_height = data.fonts.code_character_width * 3;
            for (index, caption) in captions.iter().enumerate().filter(|(_, caption)| !caption.is_empty()) {
                let width = measure(dc, data.fonts.small, caption) + caption_height;
                let left = match (index, split) {
                    (0, _) => 0,
                    (_, true) => divider + 1,
                    (_, false) => r.right - width,
                };
                let area = rect(left, 0, left + width, caption_height);
                fill(dc, area, colors.canvas);
                label(dc, data.fonts.small, colors.ink, caption, area, DT_CENTER);
            }
        }
        RestoreDC(dc, saved);
        return;
    }
    let on = match id {
        AMEND => data.amend,
        PUSH_AFTER_COMMIT => data.push_after_commit,
        LOCAL_PAGE => data.page == Page::Local,
        HISTORY_PAGE_BUTTON => data.page == Page::History && !data.reflog,
        REFLOG_PAGE => data.page == Page::History && data.reflog,
        TAB_COMMIT => data.tab == Inspector::Commit,
        TAB_CHANGES => data.tab == Inspector::Changes,
        TAB_TREE => data.tab == Inspector::Tree,
        _ => false,
    };
    let disabled = item.itemState & ODS_DISABLED != 0;
    let pressed = item.itemState & ODS_SELECTED != 0;
    let fg = if disabled {
        colors.disabled
    }
    else {
        colors.ink
    };
    let text = handle_text(item.hwndItem);
    let s = |value| workspace::units(item.hwndItem, value);
    match id {
        WORKSPACE => {
            fill(
                dc,
                r,
                if pressed {
                    colors.selected
                }
                else {
                    colors.panel
                },
            );
            if let Some(name) = data.workspaces.get(item.itemID as usize) {
                let activity = visible_activity(&data.workspace_activity, item.itemID as usize);
                let spinner_space = if activity.is_some() {
                    s(18)
                }
                else {
                    0
                };
                label(
                    dc,
                    data.fonts.normal,
                    colors.ink,
                    name,
                    rect(r.left + s(6), r.top, r.right - s(4) - spinner_space, r.bottom),
                    0,
                );
                if let Some(started) = activity {
                    let background = if pressed {
                        colors.selected
                    }
                    else {
                        colors.panel
                    };
                    spinner(dc, colors.accent, background, r.right - s(12), (r.top + r.bottom) / 2, s(5), s(1), started);
                }
            }
        }
        REPOSITORIES => {
            let selected = item.itemState & ODS_SELECTED != 0;
            fill(
                dc,
                r,
                if selected {
                    colors.panel
                }
                else {
                    colors.chrome
                },
            );
            if let Some(name) = data.repo_names.get(item.itemID as usize) {
                let marker_color = if selected {
                    colors.accent
                }
                else {
                    colors.muted
                };
                let background = if selected {
                    colors.panel
                }
                else {
                    colors.chrome
                };
                match visible_activity(&data.repository_activity, item.itemID as usize) {
                    Some(started) => spinner(dc, colors.accent, background, r.left + s(10), (r.top + r.bottom) / 2, s(5), s(1), started),
                    None => dot(dc, marker_color, r.left + s(10), (r.top + r.bottom) / 2, s(3)),
                }
                let name_color = if selected {
                    colors.ink
                }
                else {
                    colors.muted
                };
                let mut area = rect(r.left + s(19), r.top, r.right - s(7), r.bottom);
                if data.modified_tabs.get(item.itemID as usize) == Some(&true) {
                    let star_width = measure(dc, data.fonts.normal, "*");
                    let star = (area.left + measure(dc, data.fonts.normal, name)).min(area.right - star_width);
                    label(dc, data.fonts.normal, name_color, "*", rect(star, r.top, star + star_width, r.bottom), 0);
                    area.right = star;
                }
                label(dc, data.fonts.normal, name_color, name, area, 0);
            }
            fill(
                dc,
                rect(r.right - 1, r.top + s(3), r.right, r.bottom - s(3)),
                colors.edge,
            );
            if selected {
                fill(dc, rect(r.left, r.bottom - s(2), r.right, r.bottom), colors.accent);
            }
        }
        FILE_LIST_MENU | HISTORY_MENU => {
            let background = if pressed {
                colors.selected
            }
            else {
                colors.button
            };
            fill(dc, r, background);
            label(dc, data.fonts.icon, fg, "\u{e8fd}", r, DT_CENTER);
        }
        ADD_REPO | REFRESH | FETCH | PULL | PUSH | UPDATE | NEW_BRANCH | STASH => {
            fill(
                dc,
                r,
                if pressed {
                    colors.edge
                }
                else {
                    colors.chrome
                },
            );
            let (glyph, caption) = match id {
                ADD_REPO => ("\u{e8f4}", "Open repo"),
                FETCH => ("\u{e896}", "Fetch"),
                PULL => ("\u{e74b}", "Pull"),
                PUSH => ("\u{e74a}", "Push"),
                UPDATE => ("\u{e895}", "Update"),
                NEW_BRANCH => ("\u{e710}", "Branch"),
                STASH => ("\u{e7b8}", "Stash"),
                _ => ("\u{e72c}", text.as_str()),
            };
            let split = r.top + (r.bottom - r.top) * 55 / 100;
            label(
                dc,
                data.fonts.icon,
                fg,
                glyph,
                rect(r.left, r.top + s(1), r.right, split + s(2)),
                DT_CENTER,
            );
            label(
                dc,
                data.fonts.small,
                fg,
                caption,
                rect(r.left, split, r.right, r.bottom),
                DT_CENTER,
            );
        }
        LOCAL_PAGE | HISTORY_PAGE_BUTTON | REFLOG_PAGE => {
            fill(
                dc,
                r,
                if on || pressed {
                    colors.inactive_selection
                }
                else {
                    colors.panel
                },
            );
            label(
                dc,
                data.fonts.icon,
                if on {
                    colors.accent
                }
                else {
                    colors.muted
                },
                match id {
                    LOCAL_PAGE => "\u{e8a5}",
                    REFLOG_PAGE => "\u{e7a7}",
                    _ => "\u{e81c}",
                },
                rect(r.left + s(10), r.top, r.left + s(29), r.bottom),
                0,
            );
            label(
                dc,
                data.fonts.normal,
                fg,
                &text,
                rect(r.left + s(34), r.top, r.right - s(5), r.bottom),
                0,
            );
        }
        AMEND | PUSH_AFTER_COMMIT => {
            fill(dc, r, colors.panel);
            let (glyph, ink) = if on { ("\u{e73a}", colors.accent) } else { ("\u{e739}", fg) };
            label(dc, data.fonts.small_icon, ink, glyph, rect(r.left, r.top, r.left + s(20), r.bottom), DT_CENTER);
            label(dc, data.fonts.normal, fg, &text, rect(r.left + s(24), r.top, r.right, r.bottom), 0);
        }
        TAB_COMMIT | TAB_CHANGES | TAB_TREE => {
            fill(dc, r, colors.panel);
            label(
                dc,
                data.fonts.bold,
                if on {
                    colors.accent
                }
                else {
                    fg
                },
                &text,
                r,
                DT_CENTER,
            );
            if on {
                fill(dc, rect(r.left, r.bottom - s(2), r.right, r.bottom), colors.accent);
            }
        }
        CHIP => {
            fill(dc, r, colors.inspect);
            if let Some(revision) = data
                .log
                .as_ref()
                .and_then(|log| log.revisions.get(data.revision?))
            {
                let square = rect(
                    r.left + s(5),
                    r.top + s(8),
                    r.right - s(5),
                    r.top + s(8) + r.right - r.left - s(10),
                );
                fill(dc, square, colors.selected);
                label(
                    dc,
                    data.fonts.bold,
                    colors.ink,
                    &initials(&revision.author),
                    square,
                    DT_CENTER,
                );
            }
        }
        _ => {
            fill(
                dc,
                r,
                if disabled {
                    colors.inspect
                }
                else if pressed {
                    colors.selected
                }
                else {
                    colors.button
                },
            );
            let caption = match id {
                CONFLICT_PREVIOUS => "↑",
                CONFLICT_NEXT => "↓",
                _ => &text,
            };
            label(dc, data.fonts.normal, fg, caption, r, DT_CENTER);
        }
    }
    if item.itemState & ODS_FOCUS != 0 {
        let focus = rect(r.left + 2, r.top + 2, r.right - 2, r.bottom - 2);
        outline(dc, &focus, colors.accent);
    }
    RestoreDC(dc, saved);
}

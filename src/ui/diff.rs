use std::fmt::Write;
use super::platform::FormattedDiff;
use crate::vcs::media::Origin;

pub fn format_patch(repository: &crate::vcs::Repository, path: &str, patch: &str, origin: &Origin, options: crate::vcs::DiffOptions) -> FormattedDiff {
    if let Some((preview, text)) = crate::vcs::media::preview(repository, path, patch, origin) {
        // Content hunks cannot be applied to the pointer in Git's index.
        let mut document = FormattedDiff::historical(&text, false);
        document.media = Some(std::sync::Arc::new(preview));
        return document;
    }
    if options.ignore_whitespace && patch == crate::vcs::NO_DIFFERENCES {
        return FormattedDiff::historical("No differences apart from whitespace.", true);
    }
    if !matches!(origin, Origin::Working) {
        return FormattedDiff::historical(patch, false);
    }
    let mut document = FormattedDiff::new(patch);
    if options.ignore_whitespace {
        // Without the whitespace changes the hunks no longer match the file and cannot be staged.
        document.hunks = None;
    }
    document
}
use std::ops::Range;

pub fn copy_lines(text: &str, lines: Range<usize>, strip_markers: bool) -> String {
    let mut in_hunk = false;
    let mut copied = Vec::new();
    for (index, line) in text.lines().enumerate().take(lines.end) {
        let content = if strip_markers {
            code_content(line, &mut in_hunk)
        }
        else {
            Some(line)
        };
        if index >= lines.start {
            copied.extend(content);
        }
    }
    copied.join("\r\n")
}

pub fn is_marked_line(text: &str, line_index: usize) -> bool {
    let mut in_hunk = false;
    text.lines()
        .take(line_index + 1)
        .map(|line| !line.is_empty() && code_content(line, &mut in_hunk).is_some())
        .last()
        .unwrap_or(false)
}

fn code_content<'a>(line: &'a str, in_hunk: &mut bool) -> Option<&'a str> {
    if line.starts_with("@@") {
        *in_hunk = true;
        return None;
    }
    if line.starts_with("diff ") || line.starts_with("Index: ") {
        *in_hunk = false;
        return None;
    }
    if !*in_hunk && (line.starts_with("+++ ") || line.starts_with("--- ")) {
        return None;
    }
    match line.as_bytes().first() {
        Some(b'+' | b'-' | b' ') => Some(&line[1..]),
        None if *in_hunk => Some(line),
        _ => None,
    }
}

pub fn hunk_start(header: &str) -> (usize, usize) {
    let mut ranges = header.split_whitespace();
    let mut next = || {
        ranges
            .next()
            .and_then(|range| range.get(1..)?.split(',').next()?.parse().ok())
            .unwrap_or(1)
    };
    (next(), next())
}

fn hunk_ranges(header: &str) -> Option<[(usize, usize); 2]> {
    let mut ranges = header.strip_prefix("@@ ")?.split_whitespace();
    let mut next = |sign| -> Option<(usize, usize)> {
        let range = ranges.next()?.strip_prefix(sign)?;
        let (start, count) = range.split_once(',').unwrap_or((range, "1"));
        Some((start.parse().ok()?, count.parse().ok()?))
    };
    Some([next('-')?, next('+')?])
}

#[derive(PartialEq, Eq)]
struct Hunk {
    header: usize,
    old_start: usize,
    new_start: usize,
    end: usize,
}

#[derive(PartialEq, Eq)]
pub struct Hunks {
    lines: Vec<String>,
    hunks: Vec<Hunk>,
    blocks: Vec<Range<usize>>,
}

impl Hunks {
    // A partial patch must reproduce the file exactly, so only complete, lossless, plain content diffs qualify.
    pub fn parse(patch: &str) -> Option<Self> {
        if patch.starts_with("+++ ") || patch.contains('\u{FFFD}') || patch.ends_with("\n[Preview truncated]") {
            return None;
        }
        let lines: Vec<String> = patch.split_inclusive('\n').map(str::to_owned).collect();
        let first_hunk = lines.iter().position(|line| line.starts_with("@@ "))?;
        let whole_file_only = ["new file mode", "deleted file mode", "rename from", "copy from", "old mode", "Binary files"];
        if lines[..first_hunk].iter().any(|line| {
            whole_file_only.iter().any(|prefix| line.starts_with(prefix)) || line.trim_end().ends_with("(nonexistent)")
        }) {
            return None;
        }
        let mut hunks = Vec::new();
        let mut blocks = Vec::new();
        let mut index = first_hunk;
        while lines.get(index).is_some_and(|line| line.starts_with("@@ ")) {
            let [(old_start, mut old_left), (new_start, mut new_left)] = hunk_ranges(&lines[index])?;
            let header = index;
            index += 1;
            let mut block_start = None;
            while old_left + new_left > 0 || lines.get(index).is_some_and(|line| line.starts_with('\\')) {
                let marker = lines.get(index)?.as_bytes()[0];
                match marker {
                    b' ' if old_left > 0 && new_left > 0 => {
                        old_left -= 1;
                        new_left -= 1;
                        if let Some(start) = block_start.take() {
                            blocks.push(start..index);
                        }
                    }
                    b'-' if old_left > 0 => {
                        old_left -= 1;
                        block_start.get_or_insert(index);
                    }
                    b'+' if new_left > 0 => {
                        new_left -= 1;
                        block_start.get_or_insert(index);
                    }
                    b'\\' => {}
                    _ => return None,
                }
                index += 1;
            }
            if let Some(start) = block_start {
                blocks.push(start..index);
            }
            hunks.push(Hunk { header, old_start, new_start, end: index });
        }
        (!blocks.is_empty()).then_some(Self { lines, hunks, blocks })
    }

    pub fn block_at(&self, line: usize) -> Option<Range<usize>> {
        let index = self.blocks.partition_point(|block| block.end <= line);
        self.blocks.get(index).filter(|block| block.contains(&line)).cloned()
    }

    pub fn has_changes(&self, lines: &Range<usize>) -> bool {
        self.blocks.iter().any(|block| {
            (block.start.max(lines.start)..block.end.min(lines.end)).any(|index| !self.lines[index].starts_with('\\'))
        })
    }

    // Unselected changes become context on the side the patch applies to and disappear from the other.
    // Reverse patches apply to the new side, so their removed and added lines swap roles.
    pub fn partial(&self, selected: Range<usize>, reverse: bool) -> Option<String> {
        if !self.has_changes(&selected) {
            return None;
        }
        let first_hunk = self.hunks.first()?.header;
        let mut output = self.lines[..first_hunk].concat();
        let mut body = String::new();
        let mut line_delta = 0isize;
        for hunk in &self.hunks {
            body.clear();
            let mut counts = [0usize; 2];
            let mut changed = false;
            let mut kept_previous = false;
            for index in hunk.header + 1..hunk.end {
                let line = &self.lines[index];
                let (marker, text) = line.split_at(1);
                let chosen = selected.contains(&index);
                let kept_as = match (marker, chosen, reverse) {
                    ("\\", ..) => {
                        if kept_previous {
                            body.push_str(line);
                        }
                        continue;
                    }
                    (" ", ..) | ("-", false, false) | ("+", false, true) => Some(' '),
                    ("-", true, _) => Some('-'),
                    ("+", true, _) => Some('+'),
                    _ => None,
                };
                kept_previous = kept_as.is_some();
                if let Some(kept_as) = kept_as {
                    changed |= kept_as != ' ';
                    counts[0] += usize::from(kept_as != '+');
                    counts[1] += usize::from(kept_as != '-');
                    body.push(kept_as);
                    body.push_str(text);
                }
            }
            if !changed {
                continue;
            }
            let [old_count, new_count] = counts;
            let (anchor_start, anchor_count, other_count, shift) = if reverse {
                (hunk.new_start, new_count, old_count, -line_delta)
            }
            else {
                (hunk.old_start, old_count, new_count, line_delta)
            };
            let anchor_before = if anchor_count == 0 { anchor_start } else { anchor_start.saturating_sub(1) };
            let other_start = (anchor_before as isize + shift).max(0) as usize + usize::from(other_count > 0);
            let (old_start, new_start) = if reverse {
                (other_start, anchor_start)
            }
            else {
                (anchor_start, other_start)
            };
            let header = &self.lines[hunk.header];
            let tail = header[2..].find("@@").map_or("\n", |position| &header[position + 4..]);
            let _ = write!(output, "@@ -{old_start},{old_count} +{new_start},{new_count} @@{tail}");
            output.push_str(&body);
            line_delta += new_count as isize - old_count as isize;
        }
        if !output.ends_with('\n') {
            output.push('\n');
        }
        Some(output)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Context,
    Removed,
    Added,
    Hunk,
    Padding,
}

#[derive(PartialEq, Eq)]
pub struct DiffLine {
    pub number: Option<usize>,
    pub text: String,
    pub kind: LineKind,
    pub source: Option<usize>,
    pub changed: Range<usize>,
}

fn changed_words(old: &str, new: &str) -> [Range<usize>; 2] {
    let is_word = |character: char| character.is_alphanumeric() || character == '_';
    let splits_word = |text: &str, position: usize| {
        text[..position].chars().next_back().is_some_and(is_word) && text[position..].chars().next().is_some_and(is_word)
    };
    let solid = |text: &str| text.chars().filter(|character| !character.is_whitespace()).count();

    let equal_length = |pairs: &mut dyn Iterator<Item = (char, char)>| -> usize {
        pairs.take_while(|(left, right)| left == right).map(|(character, _)| character.len_utf8()).sum()
    };
    let mut start = equal_length(&mut old.chars().zip(new.chars()));
    let mut tail = equal_length(&mut old[start..].chars().rev().zip(new[start..].chars().rev()));
    let shared = solid(&old[..start]) + solid(&old[old.len() - tail..]);
    if shared * 3 < solid(old).max(solid(new)) {
        return [0..0, 0..0];
    }
    while splits_word(old, start) || splits_word(new, start) {
        start -= old[..start].chars().next_back().map_or(0, char::len_utf8);
    }
    while splits_word(old, old.len() - tail) || splits_word(new, new.len() - tail) {
        tail -= old[old.len() - tail..].chars().next().map_or(0, char::len_utf8);
    }
    [start..old.len() - tail, start..new.len() - tail]
}

impl DiffLine {
    fn new(number: Option<usize>, text: &str, kind: LineKind, source: Option<usize>) -> Self {
        Self {
            number,
            text: text.into(),
            kind,
            source,
            changed: 0..0,
        }
    }

    fn padding() -> Self {
        Self::new(None, "", LineKind::Padding, None)
    }
}

const TAB_COLUMNS: usize = 8;

#[derive(Default, PartialEq, Eq)]
pub struct SplitDiff {
    pub rows: Vec<[DiffLine; 2]>,
    pub widths: [usize; 2],
}

impl SplitDiff {
    pub fn parse(patch: &str) -> Self {
        let mut rows = Vec::new();
        let mut removed = Vec::new();
        let mut added = Vec::new();
        let mut old = 1;
        let mut new = 1;
        let mut in_hunk = false;
        let mut saw_header = false;
        let flush = |rows: &mut Vec<[DiffLine; 2]>,
                     removed: &mut Vec<DiffLine>,
                     added: &mut Vec<DiffLine>| {
            let count = removed.len().max(added.len());
            let mut left = removed.drain(..);
            let mut right = added.drain(..);
            for _ in 0..count {
                let mut pair = [
                    left.next().unwrap_or_else(DiffLine::padding),
                    right.next().unwrap_or_else(DiffLine::padding),
                ];
                [pair[0].changed, pair[1].changed] = changed_words(&pair[0].text, &pair[1].text);
                rows.push(pair);
            }
        };
        let mut lines = patch.lines().enumerate();
        if patch.starts_with("+++ ") {
            lines.next();
            in_hunk = true;
        }
        for (index, line) in lines {
            let source = Some(index);
            if let Some(header) = line.strip_prefix("@@ ") {
                flush(&mut rows, &mut removed, &mut added);
                (old, new) = hunk_start(header);
                rows.push([
                    DiffLine::new(None, line, LineKind::Hunk, source),
                    DiffLine::new(None, line, LineKind::Hunk, source),
                ]);
                in_hunk = true;
            }
            else if !in_hunk
                && (line.starts_with("+++ ")
                    || line.starts_with("--- ")
                    || line.starts_with("diff --git ")
                    || line.starts_with("index ")
                    || line.starts_with("Index: ")
                    || line.starts_with("===="))
            {
                saw_header = true;
            }
            else if (in_hunk || saw_header) && line.starts_with('+') {
                in_hunk = true;
                added.push(DiffLine::new(Some(new), &line[1..], LineKind::Added, source));
                new += 1;
            }
            else if in_hunk && line.starts_with('-') {
                if !added.is_empty() {
                    flush(&mut rows, &mut removed, &mut added);
                }
                removed.push(DiffLine::new(Some(old), &line[1..], LineKind::Removed, source));
                old += 1;
            }
            else {
                flush(&mut rows, &mut removed, &mut added);
                if let Some(context) = line.strip_prefix(' ').filter(|_| in_hunk) {
                    rows.push([
                        DiffLine::new(Some(old), context, LineKind::Context, source),
                        DiffLine::new(Some(new), context, LineKind::Context, source),
                    ]);
                    old += 1;
                    new += 1;
                }
                else {
                    rows.push([
                        DiffLine::new(None, line, LineKind::Hunk, source),
                        DiffLine::new(None, line, LineKind::Hunk, source),
                    ]);
                }
            }
        }
        flush(&mut rows, &mut removed, &mut added);
        if rows.is_empty() {
            rows.push([
                DiffLine::padding(),
                DiffLine::new(None, "Empty file.", LineKind::Hunk, None),
            ]);
        }
        let mut widths = [0; 2];
        for pair in &rows {
            for (side, line) in pair.iter().enumerate() {
                let width = line.text.chars().fold(0, |column, character| {
                    if character == '\t' {
                        (column / TAB_COLUMNS + 1) * TAB_COLUMNS
                    }
                    else {
                        column + 1
                    }
                });
                widths[side] = widths[side].max(width);
            }
        }
        Self { rows, widths }
    }

    pub fn changed_in_patch(&self, line_count: usize) -> Vec<Range<usize>> {
        let mut changed = vec![0..0; line_count];
        for line in self.rows.iter().flatten().filter(|line| !line.changed.is_empty()) {
            if let Some(source) = line.source {
                changed[source] = line.changed.start + 1..line.changed.end + 1;
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_words_are_found_in_similar_lines_only() {
        let changed = |old: &'static str, new: &'static str| {
            let [left, right] = changed_words(old, new);
            [&old[left], &new[right]]
        };
        assert_eq!(changed("let total = price * count;", "let total = price * amount;"), ["count", "amount"]);
        assert_eq!(changed("open(path)", "open(path, mode)"), ["", ", mode"]);
        assert_eq!(changed("value_one = 1", "value_two = 1"), ["value_one", "value_two"]);
        assert_eq!(changed("naïve café = 1", "naïve cafés = 1"), ["café", "cafés"]);
        assert_eq!(changed("aa aa", "aa aa aa"), ["", " aa"]);
        assert_eq!(changed("return first;", "while running {"), ["", ""]);
        assert_eq!(changed("", "added"), ["", ""]);

        let patch = "@@ -1,2 +1,2 @@\n same\n-old name here\n+new name here\n";
        let ranges = SplitDiff::parse(patch).changed_in_patch(patch.lines().count());
        assert_eq!(ranges, [0..0, 0..0, 1..4, 1..4]);
        assert_eq!(SplitDiff::parse("@@ -1 +1 @@\n-\tone\n+ab\ttwo\tx\n").widths, [11, 17]);
    }
}

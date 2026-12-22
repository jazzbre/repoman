use super::platform::FormattedDiff;
use crate::vcs::{Area, Change, DiffOptions, Outcome, Repository};
use std::ops::Range;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictBlock {
    pub start: usize,
    pub ours: Range<usize>,
    pub base: Option<Range<usize>>,
    pub theirs: Range<usize>,
    pub end: usize,
    pub ours_label: String,
    pub theirs_label: String,
    pub titles: [String; 2],
}

impl ConflictBlock {
    pub fn lines(&self) -> std::ops::RangeInclusive<usize> {
        self.start..=self.end
    }

    pub fn title_of_line(&self, line: usize) -> Option<&str> {
        if line == self.start {
            Some(&self.titles[0])
        }
        else if line == self.theirs.start.saturating_sub(1) && line != self.start {
            Some(&self.titles[1])
        }
        else if self.base.as_ref().is_some_and(|base| line + 1 == base.start) {
            Some("Base")
        }
        else {
            None
        }
    }
}

fn side_title(side: &str, name: &str) -> String {
    if name.is_empty() {
        side.to_owned()
    }
    else {
        format!("{side} · {name}")
    }
}

pub fn name_sides(blocks: &mut [ConflictBlock], mut side_name: impl FnMut(&str) -> String) {
    let mut names: Vec<(String, String)> = Vec::new();
    for block in blocks {
        let mut name_of = |label: &str| {
            if let Some((_, name)) = names.iter().find(|(known, _)| known == label) {
                return name.clone();
            }
            let name = side_name(label);
            names.push((label.to_owned(), name.clone()));
            name
        };
        block.titles = [side_title("Ours", &name_of(&block.ours_label)), side_title("Theirs", &name_of(&block.theirs_label))];
    }
}

pub fn step(current: Option<usize>, count: usize, forward: bool) -> Option<usize> {
    if count == 0 {
        return None;
    }
    Some(match (current, forward) {
        (None, true) => 0,
        (None, false) => count - 1,
        (Some(index), true) => (index + 1) % count,
        (Some(index), false) => (index + count - 1) % count,
    })
}

pub fn position_text(current: Option<usize>, count: usize) -> String {
    match (current, count) {
        (_, 0) => String::new(),
        (Some(index), _) => format!("Conflict {} of {count}", index.min(count - 1) + 1),
        (None, 1) => "1 conflict".to_owned(),
        (None, _) => format!("{count} conflicts"),
    }
}

pub fn overview_marks(blocks: &[ConflictBlock], line_count: usize) -> impl Iterator<Item = (f64, f64)> + '_ {
    let total = line_count.max(1) as f64;
    blocks.iter().map(move |block| (block.start as f64 / total, (block.end + 1) as f64 / total))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Ours,
    Theirs,
    OursThenTheirs,
    TheirsThenOurs,
}

pub const PICKS: [(Pick, &str); 4] = [
    (Pick::Ours, "Take Ours"),
    (Pick::Theirs, "Take Theirs"),
    (Pick::OursThenTheirs, "Take Both (Ours First)"),
    (Pick::TheirsThenOurs, "Take Both (Theirs First)"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LineRole {
    Plain,
    Marker,
    Ours,
    Base,
    Theirs,
}

fn marker<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    let rest = line.trim_end_matches(['\r', '\n']).strip_prefix(prefix)?;
    (rest.is_empty() || rest.starts_with(' ')).then(|| rest.trim())
}

pub fn parse<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<ConflictBlock> {
    let mut blocks = Vec::new();
    let mut open: Option<(usize, String, Option<usize>, Option<usize>)> = None;
    for (index, line) in lines.enumerate() {
        if let Some(label) = marker(line, "<<<<<<<") {
            open = Some((index, label.to_owned(), None, None));
            continue;
        }
        let Some((start, ours_label, base, separator)) = &mut open else {
            continue;
        };
        if separator.is_none() && base.is_none() && marker(line, "|||||||").is_some() {
            *base = Some(index);
        }
        else if separator.is_none() && line.trim_end_matches(['\r', '\n']) == "=======" {
            *separator = Some(index);
        }
        else if let (Some(separator), Some(label)) = (*separator, marker(line, ">>>>>>>")) {
            let ours_end = base.unwrap_or(separator);
            blocks.push(ConflictBlock {
                start: *start,
                ours: *start + 1..ours_end,
                base: base.map(|base| base + 1..separator),
                theirs: separator + 1..index,
                end: index,
                titles: [side_title("Ours", ours_label), side_title("Theirs", label)],
                ours_label: std::mem::take(ours_label),
                theirs_label: label.to_owned(),
            });
            open = None;
        }
    }
    blocks
}

pub fn line_roles(line_count: usize, blocks: &[ConflictBlock]) -> Vec<LineRole> {
    let mut roles = vec![LineRole::Plain; line_count];
    for block in blocks {
        roles[block.start..=block.end].fill(LineRole::Marker);
        for (range, role) in [
            (Some(&block.ours), LineRole::Ours),
            (block.base.as_ref(), LineRole::Base),
            (Some(&block.theirs), LineRole::Theirs),
        ] {
            for index in range.into_iter().flat_map(|range| range.clone()) {
                roles[index] = role;
            }
        }
    }
    roles
}

pub fn resolve(content: &str, shown: &str, block_index: usize, pick: Pick) -> Result<String, String> {
    let lines: Vec<&str> = content.split_inclusive('\n').collect();
    let blocks = parse(lines.iter().copied());
    let shown_lines: Vec<&str> = shown.lines().collect();
    let (Some(block), Some(expected)) =
        (blocks.get(block_index), parse(shown_lines.iter().copied()).get(block_index).cloned())
    else {
        return Err("The conflict has changed on disk. Review the refreshed file.".into());
    };
    let unchanged = block == &expected
        && (block.start..=block.end)
            .all(|index| lines[index].trim_end_matches(['\r', '\n']) == shown_lines[index].trim_end_matches('\r'));
    if !unchanged {
        return Err("The conflict has changed on disk. Review the refreshed file.".into());
    }
    let sections: &[&Range<usize>] = match pick {
        Pick::Ours => &[&block.ours],
        Pick::Theirs => &[&block.theirs],
        Pick::OursThenTheirs => &[&block.ours, &block.theirs],
        Pick::TheirsThenOurs => &[&block.theirs, &block.ours],
    };
    let mut resolved = String::with_capacity(content.len());
    lines[..block.start].iter().for_each(|line| resolved.push_str(line));
    for section in sections {
        lines[(*section).clone()].iter().for_each(|line| resolved.push_str(line));
    }
    lines[block.end + 1..].iter().for_each(|line| resolved.push_str(line));
    Ok(resolved)
}

fn conflict_text(repository: &Repository, relative: &str) -> Outcome<String> {
    let path = repository.root.join(relative);
    let metadata = path.symlink_metadata().map_err(|error| error.to_string())?;
    if !metadata.is_file() || metadata.len() > 4 * 1024 * 1024 {
        return Err("The file changed on disk. Refresh the diff.".into());
    }
    std::fs::read_to_string(path).map_err(|error| error.to_string())
}

pub(super) fn working_diff(repository: &Repository, keys: &[PathBuf], change: &Change, options: DiffOptions) -> Outcome<FormattedDiff> {
    if change.area == Area::Blocked && !change.directory {
        if let Ok(text) = conflict_text(repository, &change.path) {
            let mut blocks = parse(text.lines());
            if !blocks.is_empty() {
                if repository.kind == crate::vcs::ProviderKind::Git {
                    name_sides(&mut blocks, |label| crate::vcs::conflict_side_name(repository, keys, label));
                }
                return Ok(FormattedDiff::conflict(&text, blocks));
            }
        }
    }
    let text = repository.kind.provider().diff(repository, keys, change, options)?;
    Ok(super::diff::format_patch(repository, &change.path, &text, &crate::vcs::media::Origin::Working, options))
}

pub(super) fn resolve_file(
    repository: &Repository,
    relative: &str,
    shown: &str,
    index: usize,
    pick: Pick,
) -> Outcome<String> {
    let content = conflict_text(repository, relative)?;
    let resolved = resolve(&content, shown, index, pick)?;
    std::fs::write(repository.root.join(relative), &resolved).map_err(|error| error.to_string())?;
    Ok(if parse(resolved.lines()).is_empty() {
        format!("No conflicts left in {relative}. Right-click it and choose Mark as Resolved.")
    }
    else {
        format!("Resolved a conflict in {relative}.")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolution_rejects_stale_blocks_and_preserves_line_endings() {
        let shown = "<<<<<<< HEAD\r\nours\r\n=======\r\ntheirs\r\n>>>>>>> topic\r\n";
        let changed = shown.replace("ours", "edited");
        assert!(resolve(&changed, shown, 0, Pick::Theirs).is_err());
        assert_eq!(resolve(shown, shown, 0, Pick::OursThenTheirs).unwrap(), "ours\r\ntheirs\r\n");
    }

    #[test]
    fn titles_name_each_side_once_and_mark_header_lines() {
        let text = "a\n<<<<<<< HEAD\nmine\n||||||| base\nold\n=======\ntheirs\n>>>>>>> 9d8d8dac\nb\n<<<<<<< HEAD\nx\n=======\ny\n>>>>>>> 9d8d8dac\n";
        let mut blocks = parse(text.lines());
        assert_eq!(blocks[0].titles, ["Ours · HEAD".to_owned(), "Theirs · 9d8d8dac".to_owned()]);
        let mut asked = Vec::new();
        name_sides(&mut blocks, |label| {
            asked.push(label.to_owned());
            if label == "HEAD" { "HEAD (main)".into() } else { "feature".into() }
        });
        assert_eq!(asked, ["HEAD", "9d8d8dac"]);
        assert_eq!(blocks[1].titles, ["Ours · HEAD (main)".to_owned(), "Theirs · feature".to_owned()]);
        assert_eq!(blocks[0].title_of_line(1), Some("Ours · HEAD (main)"));
        assert_eq!(blocks[0].title_of_line(5), Some("Theirs · feature"));
        assert_eq!(blocks[0].title_of_line(3), Some("Base"));
        assert_eq!(blocks[0].title_of_line(2), None);
        assert_eq!(blocks[0].title_of_line(7), None);
    }

    #[test]
    fn navigation_wraps_and_describes_the_position() {
        assert_eq!(step(None, 3, true), Some(0));
        assert_eq!(step(None, 3, false), Some(2));
        assert_eq!(step(Some(2), 3, true), Some(0));
        assert_eq!(step(Some(0), 3, false), Some(2));
        assert_eq!(step(None, 0, true), None);
        assert_eq!(position_text(Some(1), 3), "Conflict 2 of 3");
        assert_eq!(position_text(None, 1), "1 conflict");
        assert_eq!(position_text(None, 0), "");
    }
}

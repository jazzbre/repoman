use super::platform::FormattedDiff;
use crate::vcs::{Area, Change, Outcome, Repository};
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Ours,
    Theirs,
    OursThenTheirs,
    TheirsThenOurs,
}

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

pub(super) fn working_diff(repository: &Repository, keys: &[PathBuf], change: &Change) -> Outcome<FormattedDiff> {
    if change.area == Area::Blocked && !change.directory {
        if let Ok(text) = conflict_text(repository, &change.path) {
            if !parse(text.lines()).is_empty() {
                return Ok(FormattedDiff::conflict(&text));
            }
        }
    }
    let text = repository.kind.provider().diff(repository, keys, change)?;
    Ok(super::diff::format_patch(repository, &change.path, &text, &crate::vcs::media::Origin::Working))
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
}

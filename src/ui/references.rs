use crate::vcs::history::History;
use std::collections::HashSet;

pub(super) const REFERENCE_GROUPS: [&str; 6] = ["Branches", "Remotes", "Tags", "Stashes", "Worktrees", "Submodules"];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReferenceRow {
    Group(&'static str),
    Folder { group: &'static str, index: usize, depth: u8, end: u16, expanded: bool },
    Remote { index: usize },
    Reference { index: usize, depth: u8 },
    Submodule { index: usize, depth: u8 },
    ProjectUrl,
}

pub(super) fn append_group(
    rows: &mut Vec<ReferenceRow>,
    log: &History,
    group: &'static str,
    pattern: Option<&regex::Regex>,
    toggles: &HashSet<String>,
) {
    let references = &log.references;
    let member_count = if group == "Submodules" { log.submodules.len() } else { references.len() };
    let mut members: Vec<usize> = (0..member_count)
        .filter(|&index| {
            (group == "Submodules" || references[index].group == group)
                && pattern.is_none_or(|pattern| pattern.is_match(log.tree_name(group, index)))
        })
        .collect();
    if matches!(group, "Stashes" | "Worktrees") {
        members.iter().for_each(|&index| rows.push(ReferenceRow::Reference { index, depth: 0 }));
        return;
    }
    members.sort_by(|&left, &right| reference_order(log.tree_name(group, left), log.tree_name(group, right)));
    let filtering = pattern.is_some();

    let current_branch = references
        .iter()
        .find(|reference| reference.group == group && reference.current)
        .map(|reference| reference.name.as_str());
    let expanded = |folder: &str| {
        let opened_by_default =
            current_branch.and_then(|name| name.strip_prefix(folder)).is_some_and(|rest| rest.starts_with('/'));
        filtering || toggles.contains(&format!("{group}/{folder}")) != opened_by_default
    };
    push_reference_tree(rows, log, group, &members, expanded);
    if group == "Remotes" {
        // A newly configured remote can have no tracking branches to create its folder.
        for (index, remote) in log.remotes.iter().enumerate() {
            if pattern.is_some_and(|pattern| !pattern.is_match(&remote.name)) {
                continue;
            }
            let has_folder = members.iter().any(|&member| {
                references[member].name.strip_prefix(&remote.name).is_some_and(|suffix| suffix.starts_with('/'))
            });
            if !has_folder {
                rows.push(ReferenceRow::Remote { index });
            }
        }
    }
}

fn reference_order(left: &str, right: &str) -> std::cmp::Ordering {
    let left_depth = left.matches('/').count();
    let right_depth = right.matches('/').count();
    for (depth, (left_segment, right_segment)) in left.split('/').zip(right.split('/')).enumerate() {
        let (left_leaf, right_leaf) = (depth == left_depth, depth == right_depth);
        if left_leaf != right_leaf {
            return left_leaf.cmp(&right_leaf);
        }
        let order = left_segment
            .bytes()
            .map(|byte| byte.to_ascii_lowercase())
            .cmp(right_segment.bytes().map(|byte| byte.to_ascii_lowercase()))
            .then_with(|| left_segment.cmp(right_segment));
        if order.is_ne() {
            return order;
        }
    }
    left_depth.cmp(&right_depth)
}

fn push_reference_tree(
    rows: &mut Vec<ReferenceRow>,
    log: &crate::vcs::history::History,
    group: &'static str,
    members: &[usize],
    expanded: impl Fn(&str) -> bool,
) {
    let mut open_folders: Vec<(&str, bool)> = Vec::new();
    for &index in members {
        let name = log.tree_name(group, index);
        let segments: Vec<&str> = name.split('/').collect();
        let folders = &segments[..segments.len() - 1];
        let shared = open_folders.iter().zip(folders).take_while(|((open, _), folder)| open == *folder).count();
        open_folders.truncate(shared);
        let mut end: usize = folders[..shared].iter().map(|folder| folder.len() + 1).sum();
        for (depth, folder) in folders.iter().enumerate().skip(shared) {
            end += folder.len();
            let folder_expanded = expanded(&name[..end]);
            if open_folders.iter().all(|(_, open)| *open) {
                rows.push(ReferenceRow::Folder {
                    group,
                    index,
                    depth: depth as u8,
                    end: end as u16,
                    expanded: folder_expanded,
                });
            }
            open_folders.push((folder, folder_expanded));
            end += 1;
        }
        if open_folders.iter().all(|(_, open)| *open) {
            let depth = folders.len() as u8;
            rows.push(if group == "Submodules" {
                ReferenceRow::Submodule { index, depth }
            }
            else {
                ReferenceRow::Reference { index, depth }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vcs::history::Reference;
    use crate::vcs::remotes::Remote;

    #[test]
    fn remotes_have_one_row_with_or_without_matching_branches() {
        let mut history = History::default();
        history.remotes = ["origin", "orig"].map(|name| Remote { name: name.into(), url: String::new() }).into();
        history.references = ["origin/main", "origin/work/task"]
            .map(|name| Reference {
                group: "Remotes",
                name: name.into(),
                target: String::new(),
                current: false,
                upstream: None,
                symbolic: false,
            })
            .into();
        let mut rows = Vec::new();
        let toggles = HashSet::new();
        append_group(&mut rows, &history, "Remotes", None, &toggles);
        assert!(matches!(rows.as_slice(), [
            ReferenceRow::Folder { depth: 0, expanded: false, .. },
            ReferenceRow::Remote { index: 1 },
        ]));
        rows.clear();
        let filter = regex::Regex::new("task$").unwrap();
        append_group(&mut rows, &history, "Remotes", Some(&filter), &toggles);
        assert!(matches!(rows.as_slice(), [
            ReferenceRow::Folder { depth: 0, expanded: true, .. },
            ReferenceRow::Folder { depth: 1, expanded: true, .. },
            ReferenceRow::Reference { index: 1, depth: 2 },
        ]));
    }

    #[test]
    fn folders_follow_current_branch_and_filters_reveal_hidden_matches() {
        let mut history = History::default();
        history.references = ["main", "work/task", "archive/old"]
            .map(|name| Reference {
                group: "Branches",
                name: name.into(),
                target: String::new(),
                current: name == "work/task",
                upstream: None,
                symbolic: false,
            })
            .into();
        let mut rows = Vec::new();
        let mut toggles = HashSet::new();
        append_group(&mut rows, &history, "Branches", None, &toggles);
        assert!(matches!(
            rows.as_slice(),
            [
                ReferenceRow::Folder { expanded: false, .. },
                ReferenceRow::Folder { expanded: true, .. },
                ReferenceRow::Reference { index: 1, depth: 1 },
                ReferenceRow::Reference { index: 0, depth: 0 }
            ]
        ));
        toggles.insert("Branches/work".into());
        rows.clear();
        append_group(&mut rows, &history, "Branches", None, &toggles);
        assert_eq!(rows.len(), 3);
        rows.clear();
        let filter = regex::Regex::new("task$").unwrap();
        append_group(&mut rows, &history, "Branches", Some(&filter), &toggles);
        assert!(matches!(
            rows.as_slice(),
            [ReferenceRow::Folder { expanded: true, .. }, ReferenceRow::Reference { index: 1, depth: 1 }]
        ));
    }
}

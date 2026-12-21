use crate::settings::{FileListOptions, FileSort};
use crate::vcs::compile_search;
use crate::vcs::{Action, Area, Change, CommitSource, Snapshot};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::path::{is_separator, Path};
use std::sync::Arc;

pub type CollapsedFolders = [HashSet<String>; 2];

pub struct FileRow {
    pub change: Option<usize>,
    pub folder: Option<Box<str>>,
    pub depth: usize,
}

pub(super) struct Refresh {
    pub snapshot: Arc<WorkingFiles>,
    pub previous_rows: Option<Vec<Option<usize>>>,
}

impl Refresh {
    pub fn restore_selection(&self, selection: &mut Vec<usize>, select_if_empty: bool) {
        let had_selection = !selection.is_empty();
        if let Some(mapping) = &self.previous_rows {
            selection.retain_mut(|index| {
                if let Some(mapped) = mapping[*index] {
                    *index = mapped;
                    return true;
                }
                false
            });
        }
        let select_first = (select_if_empty || had_selection) && selection.is_empty();
        selection.retain(|&index| self.snapshot.positions[index].is_some());
        if select_first {
            selection.extend(self.snapshot.rows.iter().flatten().find_map(|row| row.change));
        }
        if let Some(&first) = selection.first() {
            let changes = &self.snapshot.status.changes;
            let staged = changes[first].area == Area::Staged;
            selection.retain(|&index| (changes[index].area == Area::Staged) == staged);
            selection.sort_unstable_by_key(|&index| self.snapshot.positions[index]);
            selection.dedup();
        }
    }

    pub fn prepare(
        snapshot: Arc<Snapshot>,
        previous: Option<&WorkingFiles>,
        options: FileListOptions,
        collapsed: Arc<CollapsedFolders>,
        filter_text: Arc<str>,
    ) -> Self {
        let previous_rows = previous.filter(|previous| !Arc::ptr_eq(&previous.status, &snapshot)).map(|previous| {
            let rows: HashMap<_, _> = snapshot
                .changes
                .iter()
                .enumerate()
                .map(|(index, change)| ((change.path.as_str(), change.area == Area::Staged), index))
                .collect();
            previous
                .status
                .changes
                .iter()
                .map(|change| {
                    let staged = change.area == Area::Staged;
                    rows.get(&(change.path.as_str(), staged))
                        .or_else(|| rows.get(&(change.path.as_str(), !staged)))
                        .copied()
                })
                .collect()
        });
        Self { snapshot: Arc::new(WorkingFiles::build(snapshot, options, collapsed, filter_text)), previous_rows }
    }
}

pub struct WorkingFiles {
    pub conflicts: usize,
    pub can_stash: bool,
    pub visible_areas: [HashSet<Area>; 2],
    pub status: Arc<Snapshot>,
    pub options: FileListOptions,
    pub collapsed: Arc<CollapsedFolders>,
    pub filter_text: Arc<str>,
    pub filter_error: Option<String>,
    pub rows: [Vec<FileRow>; 2],
    pub positions: Vec<Option<usize>>,
    pub file_counts: [usize; 2],
    pub matched_counts: [usize; 2],
    pub visible_changes: [usize; 2],
}

pub fn filename(path: &str) -> &str {
    path.trim_end_matches(is_separator).rsplit(is_separator).next().unwrap_or(path)
}

fn sort_key<'a>(path: &'a str, status: &str, sort: FileSort) -> (String, &'a str) {
    let value = match sort {
        FileSort::Path => path,
        FileSort::Filename => filename(path),
        FileSort::Status => status,
        FileSort::Extension => Path::new(path).extension().and_then(|text| text.to_str()).unwrap_or(""),
    };
    (value.to_lowercase(), path)
}

pub(super) fn transfer_action(source: CommitSource, areas: &HashSet<Area>) -> Option<Action> {
    let only = |area| areas.len() == 1 && areas.contains(&area);
    match source {
        CommitSource::Index if only(Area::Staged) => Some(Action::Unstage),
        CommitSource::Index
            if !areas.is_empty() && areas.iter().all(|area| matches!(area, Area::Working | Area::Untracked)) =>
        {
            Some(Action::Stage)
        }
        CommitSource::Selection if only(Area::Untracked) => Some(Action::Add),
        CommitSource::Selection if only(Area::Missing) => Some(Action::MarkDeleted),
        _ => None,
    }
}

impl WorkingFiles {
    pub fn selection_areas(&self, indices: &[usize], areas: &mut HashSet<Area>) {
        areas.clear();
        let Some(&first) = indices.first() else {
            return;
        };
        let group = usize::from(self.status.changes[first].area == Area::Staged);
        if indices.len() == self.visible_changes[group] {
            areas.clone_from(&self.visible_areas[group]);
        }
        else {
            areas.extend(indices.iter().map(|&index| self.status.changes[index].area));
        }
    }

    pub fn can_amend(&self, subject: &str) -> bool {
        !subject.trim().is_empty() && self.conflicts == 0
    }

    pub fn sequence(&self) -> Option<(String, bool)> {
        let state = self.status.in_progress.as_ref()?;
        let progress = match self.conflicts {
            0 => "Ready to continue".to_owned(),
            1 => "1 conflict".to_owned(),
            count => format!("{count} conflicts"),
        };
        Some((format!("{progress} · {}", state.description), state.kind != crate::vcs::SequenceKind::Merge))
    }

    pub fn can_commit(&self, source: CommitSource, areas: &HashSet<Area>, subject: &str) -> bool {
        !subject.trim().is_empty()
            && match source {
                CommitSource::Index => !self.status.groups[1].is_empty() && self.conflicts == 0,
                CommitSource::Selection => areas.len() == 1 && areas.contains(&Area::Versioned),
            }
    }

    pub fn build(
        status: Arc<Snapshot>,
        options: FileListOptions,
        collapsed: Arc<CollapsedFolders>,
        filter_text: Arc<str>,
    ) -> Self {
        let mut visible_areas: [HashSet<Area>; 2] = Default::default();
        let mut positions = vec![None; status.changes.len()];
        let mut file_counts = [0; 2];
        let mut matched_counts = [0; 2];
        let mut visible_changes = [0; 2];
        let (filter, filter_error) = match compile_search(&filter_text, options.regex_filter) {
            Ok(filter) => (filter, None),
            Err(error) => (None, Some(error)),
        };
        let rows = std::array::from_fn(|group| {
            let mut indices: Vec<_> = status.groups[group]
                .iter()
                .copied()
                .filter(|&index| match status.changes[index].area {
                    Area::Untracked => !options.hide_untracked,
                    Area::Ignored => options.show_ignored,
                    _ => true,
                })
                .collect();
            file_counts[group] = indices.len();
            if let Some(filter) = &filter {
                indices.retain(|&index| filter.is_match(&status.changes[index].path));
            }
            matched_counts[group] = indices.len();
            let rows = if options.tree {
                tree_rows(&status.changes, &indices, options, &collapsed[group])
            }
            else {
                let key = |&index: &usize| {
                    let change = &status.changes[index];
                    sort_key(&change.path, &change.status, options.sort)
                };
                if options.descending {
                    indices.sort_by_cached_key(|index| Reverse(key(index)));
                }
                else {
                    indices.sort_by_cached_key(key);
                }
                indices.into_iter().map(|index| FileRow { change: Some(index), folder: None, depth: 0 }).collect()
            };
            for (position, row) in rows.iter().enumerate() {
                if let Some(index) = row.change {
                    visible_areas[group].insert(status.changes[index].area);
                    positions[index] = Some(position);
                    visible_changes[group] += 1;
                }
            }
            rows
        });
        Self {
            conflicts: status.changes.iter().filter(|change| change.area == Area::Blocked).count(),
            can_stash: status.in_progress.is_none() && status.has_commits() && status.changes.iter().any(|change| matches!(change.area, Area::Working | Area::Staged | Area::Untracked)),
            visible_areas,
            status,
            options,
            collapsed,
            filter_text,
            filter_error,
            rows,
            positions,
            file_counts,
            matched_counts,
            visible_changes,
        }
    }

    pub fn is_filtered(&self) -> bool {
        !self.filter_text.is_empty() && self.filter_error.is_none()
    }

    pub fn row_path<'a>(&'a self, row: &'a FileRow) -> &'a str {
        row.folder.as_deref().unwrap_or_else(|| row.change.map_or("", |index| self.status.changes[index].path.as_str()))
    }

    pub fn folder_at(&self, group: usize, row: usize) -> Option<&str> {
        self.rows[group].get(row)?.folder.as_deref()
    }
}

struct Node<'a> {
    path: &'a str,
    change: Option<usize>,
    children: Vec<usize>,
}

fn tree_rows(
    changes: &[Change],
    indices: &[usize],
    options: FileListOptions,
    collapsed: &HashSet<String>,
) -> Vec<FileRow> {
    let mut nodes = vec![Node { path: "", change: None, children: Vec::new() }];
    let mut by_path = HashMap::new();
    for &index in indices {
        let path = changes[index].path.trim_end_matches(is_separator);
        let mut parent = 0;
        for end in path.match_indices(is_separator).map(|(offset, _)| offset).chain(Some(path.len())) {
            let prefix = &path[..end];
            let child = *by_path.entry(prefix).or_insert_with(|| {
                let child = nodes.len();
                nodes[parent].children.push(child);
                nodes.push(Node { path: prefix, change: None, children: Vec::new() });
                child
            });
            parent = child;
        }
        nodes[parent].change = Some(index);
    }

    let mut rows = Vec::with_capacity(nodes.len() - 1);
    let mut pending = vec![(0, 0usize)];
    while let Some((index, depth)) = pending.pop() {
        let mut children = std::mem::take(&mut nodes[index].children);
        let node = &nodes[index];
        if index != 0 {
            let folder = (!children.is_empty()).then(|| Box::from(node.path));
            rows.push(FileRow { folder, change: node.change, depth: depth - 1 });
            if collapsed.contains(node.path) {
                continue;
            }
        }
        let key = |&child: &usize| {
            let entry = &nodes[child];
            let change = entry.change.map(|index| &changes[index]);
            let is_file = entry.children.is_empty() && !change.is_some_and(|change| change.directory);
            (is_file, sort_key(entry.path, change.map_or("", |change| &change.status), options.sort))
        };
        if options.descending {
            children.sort_by_cached_key(|child| {
                let (is_file, sort) = key(child);
                (is_file, Reverse(sort))
            });
        }
        else {
            children.sort_by_cached_key(key);
        }
        pending.extend(children.into_iter().rev().map(|child| (child, depth + 1)));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use Area::*;
    use CommitSource::*;

    fn refresh(changes: &[(&str, Area)], previous: Option<&WorkingFiles>) -> Refresh {
        let changes = changes
            .iter()
            .map(|&(path, area)| Change {
                path: path.into(),
                area,
                status: String::new(),
                directory: false,
                previous_path: None,
            })
            .collect();
        Refresh::prepare(
            Arc::new(Snapshot::new(String::new(), changes, false)),
            previous,
            FileListOptions::default(),
            Arc::default(),
            "".into(),
        )
    }

    #[test]
    fn transfer_requires_a_compatible_selection() {
        assert_eq!(transfer_action(Index, &HashSet::new()), None);
        assert_eq!(transfer_action(Index, &HashSet::from([Working, Untracked])), Some(Action::Stage));
        assert_eq!(transfer_action(Index, &HashSet::from([Working, Blocked])), None);
        assert_eq!(transfer_action(Index, &HashSet::from([Staged])), Some(Action::Unstage));
        assert_eq!(transfer_action(Selection, &HashSet::from([Untracked, Missing])), None);
        assert_eq!(transfer_action(Selection, &HashSet::from([Missing])), Some(Action::MarkDeleted));
    }

    #[test]
    fn commit_checks_subject_conflicts_and_all_selected_svn_files() {
        let staged = refresh(&[("a", Staged)], None);
        let conflicted = refresh(&[("a", Staged), ("b", Blocked)], None);
        let areas = HashSet::new();
        assert!(staged.snapshot.can_commit(Index, &areas, "message"));
        assert!(!staged.snapshot.can_commit(Index, &areas, "  "));
        assert!(!conflicted.snapshot.can_commit(Index, &areas, "message"));
        let svn = refresh(&[("a", Versioned), ("b", Untracked)], None);
        let mut selected = HashSet::new();
        svn.snapshot.selection_areas(&[0], &mut selected);
        assert!(svn.snapshot.can_commit(Selection, &selected, "message"));
        svn.snapshot.selection_areas(&[0, 1], &mut selected);
        assert!(!svn.snapshot.can_commit(Selection, &selected, "message"));
    }

    #[test]
    fn refresh_maps_the_latest_selection_even_after_staging_and_reordering() {
        let old = refresh(&[("a", Working), ("b", Working)], None);
        let new = refresh(&[("b", Staged), ("a", Staged), ("a", Working)], Some(&old.snapshot));
        let mut selection = vec![1];
        new.restore_selection(&mut selection, false);
        assert_eq!(selection, [0]);
        selection = vec![0];
        new.restore_selection(&mut selection, false);
        assert_eq!(selection, [2]);
    }
}

use crate::settings::{FileListOptions, FileSort};
use crate::vcs::{Area, Change, Snapshot};
use regex::{Regex, RegexBuilder};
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

pub struct WorkingFiles {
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

fn compile_filter(text: &str, regex: bool) -> Result<Option<Regex>, String> {
    if text.is_empty() {
        return Ok(None);
    }
    let pattern = if regex {
        text.to_owned()
    }
    else {
        regex::escape(text)
    };
    RegexBuilder::new(&pattern)
        .case_insensitive(true)
        .size_limit(1 << 20)
        .build()
        .map(Some)
        .map_err(|error| format!("Invalid filter pattern. {error}"))
}

pub fn filename(path: &str) -> &str {
    path.trim_end_matches(is_separator)
        .rsplit(is_separator)
        .next()
        .unwrap_or(path)
}

fn sort_key<'a>(path: &'a str, status: &str, sort: FileSort) -> (String, &'a str) {
    let value = match sort {
        FileSort::Path => path,
        FileSort::Filename => filename(path),
        FileSort::Status => status,
        FileSort::Extension => Path::new(path)
            .extension()
            .and_then(|text| text.to_str())
            .unwrap_or(""),
    };
    (value.to_lowercase(), path)
}

impl WorkingFiles {
    pub fn build(
        status: Arc<Snapshot>,
        options: FileListOptions,
        collapsed: Arc<CollapsedFolders>,
        filter_text: Arc<str>,
    ) -> Self {
        let mut positions = vec![None; status.changes.len()];
        let mut file_counts = [0; 2];
        let mut matched_counts = [0; 2];
        let mut visible_changes = [0; 2];
        let (filter, filter_error) = match compile_filter(&filter_text, options.regex_filter) {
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
                indices
                    .into_iter()
                    .map(|index| FileRow {
                        change: Some(index),
                        folder: None,
                        depth: 0,
                    })
                    .collect()
            };
            for (position, row) in rows.iter().enumerate() {
                if let Some(index) = row.change {
                    positions[index] = Some(position);
                    visible_changes[group] += 1;
                }
            }
            rows
        });
        Self {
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
        row.folder.as_deref().unwrap_or_else(|| {
            row.change
                .map_or("", |index| self.status.changes[index].path.as_str())
        })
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
    let mut nodes = vec![Node {
        path: "",
        change: None,
        children: Vec::new(),
    }];
    let mut by_path = HashMap::new();
    for &index in indices {
        let path = changes[index].path.trim_end_matches(is_separator);
        let mut parent = 0;
        for end in path
            .match_indices(is_separator)
            .map(|(offset, _)| offset)
            .chain(Some(path.len()))
        {
            let prefix = &path[..end];
            let child = *by_path.entry(prefix).or_insert_with(|| {
                let child = nodes.len();
                nodes[parent].children.push(child);
                nodes.push(Node {
                    path: prefix,
                    change: None,
                    children: Vec::new(),
                });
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
            rows.push(FileRow {
                folder,
                change: node.change,
                depth: depth - 1,
            });
            if collapsed.contains(node.path) {
                continue;
            }
        }
        let key = |&child: &usize| {
            let entry = &nodes[child];
            let change = entry.change.map(|index| &changes[index]);
            let is_file =
                entry.children.is_empty() && !change.is_some_and(|change| change.directory);
            (
                is_file,
                sort_key(
                    entry.path,
                    change.map_or("", |change| &change.status),
                    options.sort,
                ),
            )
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

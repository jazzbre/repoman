use super::*;
use crate::ui::browser::{Browser, Inspector, Page};
use crate::ui::references::{self, ReferenceRow, REFERENCE_GROUPS};
use crate::ui::working_files::filename;
use crate::vcs::history::{History, HistoryScope, Reference};
use crate::vcs::submodules::Submodule;

#[derive(Default)]
pub(super) struct BrowserView {
    log: Option<Arc<History>>,
    pub(super) history: bool,
    references: Vec<ReferenceRow>,
    collapsed: HashSet<&'static str>,
    toggles: HashSet<String>,
    pattern: Option<regex::Regex>,
    file_rows: Vec<usize>,
    active_group: Cell<usize>,
}

impl Window {
    fn table(&self, id: i32, rows: Vec<Value>, selection: &[usize]) {
        request(json!(["table", id, rows, selection]));
    }
    pub(super) fn selected_rows(&self, id: i32) -> Vec<usize> {
        serde_json::from_value(request(json!(["selected", id]))).unwrap_or_default()
    }
    pub fn top_row(&self, id: i32) -> usize {
        request(json!(["top", id])).as_u64().unwrap_or_default() as usize
    }
    pub fn restore_top_row(&self, id: i32, top: usize) {
        request(json!(["scroll", id, top]));
    }
    pub fn shows_files(&self, files: &Arc<WorkingFiles>) -> bool {
        self.snapshot.as_ref().is_some_and(|shown| Arc::ptr_eq(shown, files))
    }
    pub fn show_snapshot(&mut self, snapshot: Option<Arc<WorkingFiles>>, selection: &[usize]) {
        self.snapshot = snapshot;
        self.browser.active_group.set(0);
        for (group, id) in [CHANGES, STAGED].into_iter().enumerate() {
            let mut selected = Vec::new();
            let mut rows = Vec::new();
            if let Some(files) = &self.snapshot {
                for row in &files.rows[group] {
                    let path = files.row_path(row);
                    let label = if files.options.tree { filename(path) } else { path };
                    let marker = match row.change {
                        Some(index) => files.status.changes[index].status.as_str(),
                        None if files.collapsed[group].contains(path) => "▸",
                        None => "▾",
                    };
                    let badge = row.change.map(|_| crate::ui::palette::file_badge(marker));
                    rows.push(json!([label, marker, row.depth, row.folder.is_some(), badge]));
                }
                selected.extend(selection.iter().filter_map(|&index| {
                    let change = files.status.changes.get(index)?;
                    (usize::from(change.area == crate::vcs::Area::Staged) == group)
                        .then_some(files.positions[index])
                        .flatten()
                }));
            }
            if !selected.is_empty() {
                self.browser.active_group.set(group);
            }
            self.table(id, rows, &selected);
        }
    }
    pub fn refresh_snapshot(
        &mut self,
        snapshot: Arc<WorkingFiles>,
        selection: &[usize],
        previous: Option<&[Option<usize>]>,
    ) {
        let tops = [CHANGES, STAGED].map(|id| {
            let top = self.top_row(id);
            let group = usize::from(id == STAGED);
            let change = self.snapshot.as_ref()?.rows[group].get(top)?.change?;
            let mapped = match previous {
                Some(rows) => *rows.get(change)?.as_ref()?,
                None => change,
            };
            snapshot.positions.get(mapped).copied().flatten()
        });
        self.show_snapshot(Some(snapshot), selection);
        for (id, top) in [CHANGES, STAGED].into_iter().zip(tops) {
            if let Some(row) = top {
                self.restore_top_row(id, row);
            }
        }
    }
    pub fn selection_changed(&self, id: i32) {
        self.browser.active_group.set(usize::from(id == STAGED));
    }
    pub fn selected(&self) -> Vec<usize> {
        let group = self.browser.active_group.get();
        self.selected_rows([CHANGES, STAGED][group])
            .into_iter()
            .filter_map(|row| self.snapshot.as_ref()?.rows[group].get(row)?.change)
            .collect()
    }
    pub fn select_all_changes(&self) {
        request(json!(["all", ([CHANGES, STAGED][self.browser.active_group.get()])]));
    }
    pub fn history_selection(&self) -> (Option<usize>, Vec<usize>) {
        let rows = self.selected_rows(HISTORY_LIST);
        let focused = request(json!(["focused", HISTORY_LIST])).as_u64().map(|index| index as usize);
        (focused.filter(|row| rows.contains(row)).or_else(|| rows.first().copied()), rows)
    }
    pub fn file_selection(&self) -> Option<usize> {
        self.browser
            .file_rows
            .get(*self.selected_rows(REVISION_FILES).first()?)
            .copied()
    }
    pub fn context_row(&self, id: i32, point: Option<Point>) -> Option<Point> {
        self.selected_rows(id).first().map(|_| point.unwrap_or_default())
    }
    pub fn context_files(&self, id: i32, point: Option<Point>) -> Option<(bool, Point)> {
        let anchor = self.context_row(id, point)?;
        self.selection_changed(id);
        Some((true, anchor))
    }
    pub fn display_browser(
        &mut self,
        browser: &Browser,
        provider: Option<ProviderKind>,
        name: &str,
        reference_regex: bool,
    ) {
        let git = provider == Some(ProviderKind::Git);
        let history = browser.page == Page::History;
        let log = browser.log.as_deref();
        let tab = match browser.tab {
            Inspector::Commit => TAB_COMMIT,
            Inspector::Tree => TAB_TREE,
            Inspector::Changes => TAB_CHANGES,
        };
        self.browser.history = history;
        let svn = provider == Some(ProviderKind::Svn);
        let (sidebar, history_title, changes_tab) = browser.headings(name, !svn);
        self.set_text(SIDEBAR_TITLE, &sidebar);
        self.set_text(HISTORY_TITLE, &history_title);
        self.set_text(TAB_CHANGES, changes_tab);
        self.set_text(TAB_COMMIT, if svn { "Revision" } else { "Commit" });
        self.set_text(LOAD_MORE, if svn { "Load older revisions" } else { "Load older commits" });
        self.set_text(HISTORY_PAGE_BUTTON, if svn { "All Revisions" } else { "All Commits" });
        let pattern = crate::vcs::compile_search(&self.text(REF_FILTER), reference_regex);
        self.show_search(SearchBox::References, reference_regex, pattern.is_err());
        let changed = !matches!((&self.browser.log,&browser.log),(Some(left),Some(right)) if Arc::ptr_eq(left,right));
        let pattern = pattern.ok().flatten();
        let sidebar_changed = changed
            || self.browser.toggles != browser.reference_toggles
            || self.browser.pattern.as_ref().map(regex::Regex::as_str) != pattern.as_ref().map(regex::Regex::as_str);
        self.browser.log = browser.log.clone();
        self.browser.pattern = pattern;
        self.browser.toggles.clone_from(&browser.reference_toggles);
        if sidebar_changed {
            self.rebuild_references();
        }
        if let Some(bisect) = log.and_then(|log| log.bisect.as_ref()) {
            self.set_text(BISECT_LABEL, &bisect.description());
        }
        let actions = provider.map_or(&[][..], |kind| kind.provider().features().toolbar_actions);
        let toolbar: Vec<_> = actions.iter().filter_map(|action| {
            TOOLBAR_BUTTONS.iter().find(|(_, candidate)| candidate == action).map(|(id, _)| *id)
        }).collect();
        request(json!([
            "page",
            history,
            git,
            tab,
            log.is_some_and(|log| log.more),
            log.is_some_and(|log| log.bisect.is_some()),
            provider.is_some(),
            toolbar,
            log.and_then(|log| log.bisect.as_ref()).is_some_and(|bisect| bisect.found()),
            browser.scope == HistoryScope::Reflog
        ]));
        if changed {
            let rows = log
                .into_iter()
                .flat_map(|log| &log.revisions)
                .map(|revision| {
                    let graph = &revision.graph;
                    json!([
                        revision.subject,
                        revision.id.chars().take(8).collect::<String>(),
                        revision.author,
                        revision.date,
                        revision
                            .labels
                            .iter()
                            .map(|label| json!([label.text(), label.kind as usize]))
                            .collect::<Vec<_>>(),
                        graph.lane,
                        graph.edges,
                        graph.color,
                        revision.head,
                        graph.incoming,
                        log.and_then(|history| history.bisect.as_ref())
                            .and_then(|bisect| bisect.mark_of(&revision.id))
                            .map(|mark| match mark {
                                crate::vcs::bisect::BisectMark::Good => "added_ink",
                                crate::vcs::bisect::BisectMark::Bad => "removed_ink",
                                _ => "disabled",
                            })
                    ])
                })
                .collect();
            self.table(HISTORY_LIST, rows, &browser.selected_revisions);
        }
        if !history {
            return;
        }
        let mut selected = browser.selected_revisions.clone();
        if selected.is_empty() {
            selected.extend(browser.revision);
        }
        request(json!(["selection", HISTORY_LIST, selected]));
        let revision = log.and_then(|log| log.revisions.get(browser.revision?));
        let empty = browser.log_error.as_deref().or(browser.error.as_deref())
            .unwrap_or(if log.is_some() { "No revisions." } else { "Loading history…" });
        let title = match browser.comparison().filter(|_| tab == TAB_CHANGES) {
            Some(comparison) => comparison.title(),
            None => revision.map_or_else(|| empty.to_owned(), |revision| format!(
                "{}     {}     {}     {}", revision.author, revision.id.chars().take(8).collect::<String>(),
                revision.date.chars().take(16).collect::<String>(), revision.subject
            )),
        };
        self.set_text(REVISION_TITLE, &title);
        let initials: String = revision.into_iter().flat_map(|revision| revision.author.split_whitespace())
            .filter_map(|word| word.chars().next()).take(2).collect();
        self.set_text(CHIP, &initials.to_uppercase());
        self.set_text(FILES_HEADER, &browser.error.clone().unwrap_or_else(|| format!(
            "Changed files ({})", browser.files.as_ref().map_or(0, |files| files.nodes.len())
        )));
        let summary = revision
            .map(|revision| {
                format!(
                    "{}\n{}  <{}>    {}\n{}\n\n{}\n{}",
                    revision.id,
                    revision.author,
                    revision.email,
                    revision.date,
                    revision.refs,
                    revision.subject,
                    revision.body
                )
            })
            .unwrap_or_else(|| empty.to_owned());
        self.set_text(REVISION_SUMMARY, &summary);
        let mut rows = Vec::new();
        let mut selected = Vec::new();
        self.browser.file_rows.clear();
        if let Some(files) = &browser.files {
            self.browser.file_rows = files.visible_rows(&browser.expanded);
            for (row, &index) in self.browser.file_rows.iter().enumerate() {
                let node = &files.nodes[index];
                let path = &node.file.path;
                let marker = if !node.directory {
                    node.file.status.as_str()
                }
                else if browser.expanded.contains(path) {
                    "▾"
                }
                else {
                    "▸"
                };
                rows.push(json!([
                    if tab == TAB_TREE { filename(path) } else { path },
                    marker,
                    node.depth,
                    node.directory,
                    (!node.directory && tab != TAB_TREE && !marker.is_empty()).then(|| crate::ui::palette::file_badge(marker))
                ]));
                if Some(index) == browser.file {
                    selected.push(row);
                }
            }
        }
        self.table(REVISION_FILES, rows, &selected);
        self.set_text(
            DIFF_LABEL,
            browser
                .file
                .and_then(|index| browser.files.as_ref()?.nodes.get(index))
                .map_or("Diff", |node| &node.file.path),
        );
        if let Some(document) = &browser.preview {
            self.show_diff(document.clone());
        }
        else {
            self.preview(
                browser
                    .error
                    .as_ref()
                    .or(browser.log_error.as_ref())
                    .map_or(if browser.busy.is_some() { "Loading…" } else { "" }, String::as_str),
            );
        }
    }
    fn rebuild_references(&mut self) {
        let state = &mut self.browser;
        state.references.clear();
        let Some(log) = state.log.as_ref() else {
            self.table(REFS, vec![], &[]);
            return;
        };
        if !log.project_url.is_empty() {
            state.references.push(ReferenceRow::ProjectUrl);
        }
        for group in REFERENCE_GROUPS {
            if !log.project_url.is_empty() && log.references.is_empty() && log.submodules.is_empty() {
                break;
            }
            state.references.push(ReferenceRow::Group(group));
            if !state.collapsed.contains(group) || state.pattern.is_some() {
                references::append_group(
                    &mut state.references,
                    log,
                    group,
                    state.pattern.as_ref(),
                    &state.toggles,
                );
            }
        }
        let rows = state
            .references
            .iter()
            .map(|row| match *row {
                ReferenceRow::ProjectUrl => json!([log.project_url, "", 0, false]),
                ReferenceRow::Remote { index } => json!([log.remotes[index].name, "·", 1, false]),
                ReferenceRow::Group(group) => {
                    json!([group, if state.collapsed.contains(group) { "▸" } else { "▾" }, 0, true])
                }
                ReferenceRow::Folder {
                    group,
                    index,
                    end,
                    depth,
                    expanded,
                } => json!([
                    filename(&log.tree_name(group, index)[..end as usize]),
                    if expanded { "▾" } else { "▸" },
                    depth + 1,
                    true
                ]),
                ReferenceRow::Reference { index, depth } => {
                    let reference = &log.references[index];
                    json!([
                        format!("{} {}", filename(&reference.name), log.branch_note(reference)),
                        if reference.current { "●" } else { "" },
                        depth + 1,
                        false
                    ])
                }
                ReferenceRow::Submodule { index, depth } => {
                    let module = &log.submodules[index];
                    json!([
                        format!("{} {}", filename(&module.path), module.state.label()),
                        "◇",
                        depth + 1,
                        false,
                        true
                    ])
                }
            })
            .collect();
        let selected=state.references.iter().position(|row|matches!(row,ReferenceRow::Reference{index,..} if matches!(&log.scope,HistoryScope::Reference(name) if log.references[*index].target==*name)));
        self.table(REFS, rows, selected.as_slice());
    }
    pub fn toggle_reference_group(&mut self, row: usize, expand: Option<bool>) -> Option<String> {
        let state = &mut self.browser;
        let key = match *state.references.get(row)? {
            ReferenceRow::Group(group) => {
                if expand == Some(!state.collapsed.contains(group)) {
                    return None;
                }
                if !state.collapsed.remove(group) {
                    state.collapsed.insert(group);
                }
                None
            }
            ReferenceRow::Folder {
                group,
                index,
                end,
                expanded,
                ..
            } if state.pattern.is_none() && expand != Some(expanded) => {
                let key = format!(
                    "{group}/{}",
                    &state.log.as_ref()?.tree_name(group, index)[..end as usize]
                );
                if !state.toggles.remove(&key) {
                    state.toggles.insert(key.clone());
                }
                Some(key)
            }
            _ => return None,
        };
        self.rebuild_references();
        key
    }
    fn reference_row(&self) -> Option<ReferenceRow> {
        self.browser.references.get(*self.selected_rows(REFS).first()?).copied()
    }
    pub fn reference_selection(&self) -> Option<String> {
        let ReferenceRow::Reference { index, .. } = self.reference_row()? else {
            return None;
        };
        let log = self.browser.log.as_ref()?;
        let reference = log.references.get(index)?;
        if reference.group == "Worktrees" {
            let tree = log.worktrees.iter().find(|tree| tree.path == reference.target)?;
            return Some(
                tree.branch
                    .as_ref()
                    .map_or_else(|| "HEAD".into(), |branch| format!("refs/heads/{branch}")),
            );
        }
        Some(reference.target.clone())
    }
    pub fn context_branch(&self, point: Option<Point>) -> Option<(Reference, Point)> {
        let ReferenceRow::Reference { index, .. } = self.reference_row()? else {
            return None;
        };
        let reference = self.browser.log.as_ref()?.references.get(index)?;
        (!reference.symbolic).then(|| (reference.clone(), point.unwrap_or_default()))
    }
    pub fn context_group(&self, point: Option<Point>) -> Option<(&'static str, Point)> {
        let ReferenceRow::Group(group) = self.reference_row()? else {
            return None;
        };
        Some((group, point.unwrap_or_default()))
    }
    pub fn context_remote(&self, point: Option<Point>) -> Option<(Option<String>, Point)> {
        let name = match self.reference_row()? {
            ReferenceRow::Group("Remotes") => None,
            ReferenceRow::Remote { index } => Some(self.browser.log.as_ref()?.remotes.get(index)?.name.clone()),
            ReferenceRow::Folder {
                group: "Remotes",
                index,
                depth: 0,
                end,
                ..
            } => Some(self.browser.log.as_ref()?.tree_name("Remotes", index)[..end as usize].into()),
            _ => return None,
        };
        Some((name, point.unwrap_or_default()))
    }
    pub fn submodule_selection(&self) -> Option<Submodule> {
        let ReferenceRow::Submodule { index, .. } = self.reference_row()? else {
            return None;
        };
        self.browser.log.as_ref()?.submodules.get(index).cloned()
    }
    pub fn context_submodule(&self, point: Option<Point>) -> Option<(Option<Submodule>, Point)> {
        let module = match self.reference_row()? {
            ReferenceRow::Group("Submodules") => None,
            ReferenceRow::Submodule { .. } => self.submodule_selection(),
            _ => return None,
        };
        Some((module, point.unwrap_or_default()))
    }
}

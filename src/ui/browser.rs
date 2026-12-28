use super::platform::FormattedDiff;
use crate::vcs::history::{History, HistoryFilter, HistoryOptions, HistoryScope, RevisionFile, HISTORY_PAGE};
use crate::vcs::{DiffOptions, Outcome, ProviderKind, Repository};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Local,
    History,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Inspector {
    #[default]
    Commit,
    Changes,
    Tree,
}

pub struct FileNode {
    pub file: RevisionFile,
    pub directory: bool,
    pub depth: usize,
    pub subtree_end: usize,
}

pub struct FilePage {
    pub nodes: Vec<FileNode>,
}

impl FilePage {
    fn build(files: Vec<RevisionFile>, tree: bool) -> Self {
        if !tree {
            return Self {
                nodes: files
                    .into_iter()
                    .map(|file| FileNode {
                        file,
                        directory: false,
                        depth: 0,
                        subtree_end: 0,
                    })
                    .collect(),
            };
        }
        let mut paths = BTreeMap::new();
        for file in files {
            for (separator, _) in file.path.match_indices('/') {
                let folder = &file.path[..separator];
                paths
                    .entry(format!("{folder}/"))
                    .or_insert_with(|| RevisionFile {
                        path: folder.into(),
                        status: "dir".into(),
                        ..RevisionFile::default()
                    });
            }
            if file.status == "dir" {
                paths.insert(format!("{}/", file.path), file);
            }
            else {
                paths.insert(file.path.clone(), file);
            }
        }
        let mut nodes: Vec<FileNode> = Vec::with_capacity(paths.len());
        let mut ancestors: Vec<usize> = Vec::new();
        for (_, file) in paths {
            let depth = file.path.matches('/').count();
            while ancestors.len() > depth {
                let parent = ancestors.pop().unwrap();
                nodes[parent].subtree_end = nodes.len();
            }
            let directory = file.status == "dir";
            if directory {
                ancestors.push(nodes.len());
            }
            nodes.push(FileNode {
                file,
                directory,
                depth,
                subtree_end: nodes.len() + 1,
            });
        }
        while let Some(index) = ancestors.pop() {
            nodes[index].subtree_end = nodes.len();
        }
        Self { nodes }
    }

    pub fn visible_rows(&self, expanded: &HashSet<String>) -> Vec<usize> {
        let mut rows = Vec::new();
        let mut index = 0;
        while let Some(node) = self.nodes.get(index) {
            rows.push(index);
            index = if node.directory && !expanded.contains(&node.file.path) {
                node.subtree_end
            }
            else {
                index + 1
            };
        }
        rows
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comparison {
    pub base: String,
    pub target: Option<String>,
}

#[derive(Clone, PartialEq, Eq)]
pub enum FileSource {
    Revision { row: usize, tree: bool },
    Comparison(Comparison),
}

#[derive(Clone, PartialEq, Eq)]
pub enum Read {
    Log {
        scope: HistoryScope,
        filter: HistoryFilter,
        limit: usize,
    },
    Files {
        source: FileSource,
    },
    Preview {
        source: FileSource,
        file: usize,
        options: DiffOptions,
    },
}

impl Read {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Log { filter, .. } if filter.is_searching() => "Searching history",
            Self::Log { .. } => "Loading history",
            Self::Files { source: FileSource::Revision { tree: true, .. } } => "Loading file tree",
            Self::Files { source: FileSource::Comparison(_) } => "Comparing",
            Self::Files { .. } => "Loading changed paths",
            Self::Preview { .. } => "Reading historical file",
        }
    }
}

pub enum ReadResult {
    Log(Arc<History>, Vec<Option<usize>>),
    Files(Arc<FilePage>),
    Preview(Arc<FormattedDiff>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HistoryRefresh {
    Idle,
    Revisions,
    RevisionsAndReferences,
}

pub struct Browser {
    pub page: Page,
    pub tab: Inspector,
    pub log: Option<Arc<History>>,
    pub revision: Option<usize>,
    pub selected_revisions: Vec<usize>,
    pub files: Option<Arc<FilePage>>,
    files_source: Option<FileSource>,
    pub compare: Option<Comparison>,
    pub file: Option<usize>,
    pub preview: Option<Arc<FormattedDiff>>,
    diff_options: DiffOptions,
    pub scope: HistoryScope,
    pub search: Arc<str>,
    pub limit: usize,
    log_requests: Arc<AtomicU64>,
    pub expanded: HashSet<String>,
    pub reference_toggles: HashSet<String>,
    pending_history: HistoryRefresh,
    sought_revision: Option<SoughtRevision>,
    pub loading_log: bool,
    pub log_error: Option<String>,
    pub generation: u64,
    pub busy: Option<Read>,
    pub error: Option<String>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum SoughtRevision {
    Head,
    Id(String),
}

impl Default for Browser {
    fn default() -> Self {
        Self {
            page: Page::Local,
            tab: Inspector::Commit,
            log: None,
            revision: None,
            selected_revisions: Vec::new(),
            files: None,
            files_source: None,
            compare: None,
            file: None,
            preview: None,
            diff_options: DiffOptions::default(),
            scope: HistoryScope::All,
            search: Arc::from(""),
            limit: HISTORY_PAGE,
            log_requests: Arc::default(),
            expanded: HashSet::new(),
            reference_toggles: HashSet::new(),
            pending_history: HistoryRefresh::RevisionsAndReferences,
            sought_revision: None,
            loading_log: false,
            log_error: None,
            generation: 0,
            busy: None,
            error: None,
        }
    }
}

#[cfg(any(windows, target_os = "macos"))]
impl Comparison {
    pub fn title(&self) -> String {
        let short = |id: &str| {
            if !id.starts_with("refs/") {
                return id.chars().take(8).collect::<String>();
            }
            id.strip_prefix("refs/heads/").or_else(|| id.strip_prefix("refs/remotes/")).unwrap_or(id).to_owned()
        };
        let target = self.target.as_deref().map_or_else(|| "local changes".to_owned(), short);
        format!("Comparing {} with {target}", short(&self.base))
    }
}

impl Browser {
    #[cfg(any(windows, target_os = "macos"))]
    pub fn headings(&self, name: &str, git: bool) -> (String, String, &'static str) {
        let displayed_scope = self.log.as_ref().map_or(&self.scope, |log| &log.scope);
        let sidebar = match (&self.page, displayed_scope) {
            (Page::History, HistoryScope::File(path)) => format!("File history · {path}"),
            _ => name.to_owned(),
        };
        let scope_name = match displayed_scope {
            HistoryScope::All if git => "All Commits",
            HistoryScope::All => "All Revisions",
            HistoryScope::Reference(reference) => ["refs/heads/", "refs/remotes/", "refs/tags/"]
                .into_iter()
                .find_map(|prefix| reference.strip_prefix(prefix))
                .unwrap_or(reference),
            HistoryScope::File(path) => crate::ui::working_files::filename(path),
            HistoryScope::Reflog => "Reflog",
        };
        let history_title = match &self.log {
            Some(log) => {
                let count = format!("{}{}", log.revisions.len(), if log.more { "+" } else { "" });
                if log.filter.is_searching() {
                    match &log.searched_back_to {
                        Some(oldest) => format!("{scope_name} · {count} found · back to {oldest}"),
                        None => format!("{scope_name} · {count} found"),
                    }
                }
                else {
                    format!("{scope_name} ({count})")
                }
            }
            None => scope_name.to_owned(),
        };
        let changes_tab = if self.comparison().is_some() { "Comparison" } else { "Changes" };
        (sidebar, history_title, changes_tab)
    }

    pub fn set_diff_options(&mut self, options: DiffOptions) {
        if std::mem::replace(&mut self.diff_options, options) != options {
            self.preview = None;
        }
    }

    pub fn show_history(&mut self, scope: HistoryScope) {
        self.page = Page::History;
        self.sought_revision = None;
        if self.scope != scope || self.log_error.is_some() {
            self.scope = scope;
            self.compare = None;
            self.limit = HISTORY_PAGE;
            self.request_log(HistoryRefresh::Revisions);
        }
    }

    pub fn search_history(&mut self, search: &str) {
        if *self.search != *search {
            self.sought_revision = None;
            self.search = Arc::from(search);
            self.restart_history();
        }
    }

    pub fn restart_history(&mut self) {
        self.limit = HISTORY_PAGE;
        self.request_log(HistoryRefresh::Revisions);
    }

    pub fn after_action(&mut self, action: crate::vcs::Action) {
        use crate::vcs::{Action, branches::BranchAction, remotes::RemoteAction, stashes::StashAction, submodules::SubmoduleAction, tags::TagAction};
        if action == Action::DownloadLfs {
            self.preview = None;
        }
        let reset_reference = matches!(
            action,
            Action::Branch(BranchAction::Switch | BranchAction::Track | BranchAction::Create
                | BranchAction::Rename | BranchAction::Delete | BranchAction::Merge)
                | Action::Stash(StashAction::Pop | StashAction::Drop | StashAction::Rename)
                | Action::Tag(TagAction::Delete)
                | Action::Remote(RemoteAction::Rename | RemoteAction::Remove)
        );
        let shown_entry_is_gone = match self.scope {
            HistoryScope::Reference(_) => reset_reference,
            HistoryScope::File(_) => matches!(action, Action::Submodule(SubmoduleAction::Remove) | Action::Remote(RemoteAction::Relocate)),
            HistoryScope::All | HistoryScope::Reflog => false,
        };
        if shown_entry_is_gone {
            self.scope = HistoryScope::All;
        }
        if matches!(
            action,
            Action::Tag(_) | Action::Remote(_) | Action::Worktree(_) | Action::Bisect(_)
                | Action::Commit | Action::Amend | Action::Fetch | Action::Update | Action::Branch(_)
                | Action::Submodule(_) | Action::Sequence(_) | Action::Revision(_) | Action::Stash(_)
        ) {
            self.reload_history();
        }
    }

    pub fn reload_history(&mut self) {
        self.request_log(HistoryRefresh::RevisionsAndReferences);
    }

    fn request_log(&mut self, refresh: HistoryRefresh) {
        self.generation += 1;
        self.log_requests.fetch_add(1, Ordering::Relaxed);
        if self.pending_history != HistoryRefresh::RevisionsAndReferences {
            self.pending_history = refresh;
        }
        self.log_error = None;
        self.error = None;
    }

    pub fn jump_to_head(&mut self) {
        self.show_history_at(HistoryScope::All, SoughtRevision::Head);
    }

    pub fn show_history_at(&mut self, scope: HistoryScope, sought: SoughtRevision) {
        self.compare = None;
        self.show_history(scope);
        self.sought_revision = Some(sought);
        if self.pending_history == HistoryRefresh::Idle {
            self.select_sought_revision();
        }
    }

    fn select_sought_revision(&mut self) {
        let (Some(log), Some(sought)) = (&self.log, &self.sought_revision) else {
            return;
        };
        let found = log.revisions.iter().position(|revision| match sought {
            SoughtRevision::Head => revision.head,
            SoughtRevision::Id(id) => revision.id == *id,
        });
        match found {
            Some(row) => {
                self.sought_revision = None;
                self.selected_revisions = vec![row];
                self.select_revision(Some(row));
            }
            None if log.more && self.search.is_empty() => {
                self.limit += HISTORY_PAGE;
                self.request_log(HistoryRefresh::Revisions);
            }
            None => self.sought_revision = None,
        }
    }

    pub fn select_revision(&mut self, revision: Option<usize>) {
        self.revision = revision;
        self.files = None;
        self.files_source = None;
        self.expanded.clear();
        self.select_file(None);
    }

    pub fn select_file(&mut self, file: Option<usize>) {
        self.file = file;
        self.preview = None;
        self.error = None;
    }

    pub fn select_tab(&mut self, tab: Inspector) {
        self.error = None;
        self.tab = tab;
        self.refresh_file_source();
    }

    pub fn comparison(&self) -> Option<Comparison> {
        if let Some(compare) = &self.compare {
            return Some(compare.clone());
        }
        let log = self.log.as_ref()?;
        let [first, second] = self.selected_revisions[..] else {
            return None;
        };
        let (newer, older) = (first.min(second), first.max(second));
        Some(Comparison { base: log.revisions.get(older)?.id.clone(), target: Some(log.revisions.get(newer)?.id.clone()) })
    }

    fn wanted_file_source(&self) -> Option<FileSource> {
        match self.comparison().filter(|_| self.tab == Inspector::Changes) {
            Some(comparison) => Some(FileSource::Comparison(comparison)),
            None => Some(FileSource::Revision { row: self.revision?, tree: self.tab == Inspector::Tree }),
        }
    }

    pub fn refresh_file_source(&mut self) {
        if self.files_source.is_some() && self.files_source != self.wanted_file_source() {
            self.select_revision(self.revision);
        }
    }

    pub fn wanted_log(&self, kind: ProviderKind, options: HistoryOptions) -> Option<Read> {
        (self.pending_history != HistoryRefresh::Idle && (self.page == Page::History || kind == ProviderKind::Git))
            .then(|| Read::Log {
                scope: self.scope.clone(),
                filter: HistoryFilter { options, search: self.search.clone() },
                limit: self.limit,
            })
    }

    pub fn wanted_detail(&self) -> Option<Read> {
        if self.error.is_some() || self.page != Page::History {
            return None;
        }
        let source = self.wanted_file_source()?;
        if self.files.is_none() || self.files_source.as_ref() != Some(&source) {
            return Some(Read::Files { source });
        }
        let file = self.file?;
        if self.tab != Inspector::Commit
            && self.preview.is_none()
            && !self.files.as_ref()?.nodes.get(file)?.directory
        {
            return Some(Read::Preview { source, file, options: self.diff_options });
        }
        None
    }

    pub fn accept(&mut self, read: &Read, result: Outcome<ReadResult>) {
        if matches!(read, Read::Log { .. }) {
            self.pending_history = HistoryRefresh::Idle;
        }
        match result {
            Ok(ReadResult::Log(log, previous_rows)) => {
                if self.log.as_ref().is_some_and(|previous| Arc::ptr_eq(previous, &log)) {
                    return;
                }
                self.generation += 1;
                let previous_id = self.log.as_ref().and_then(|history| history.revisions.get(self.revision?))
                    .map(|revision| &revision.id);
                let selection = self.revision.and_then(|index| previous_rows.get(index).copied().flatten())
                    .or_else(|| (!log.revisions.is_empty()).then_some(0));
                if previous_id == selection.map(|index| &log.revisions[index].id) {
                    self.revision = selection;
                }
                else {
                    self.select_revision(selection);
                }
                self.selected_revisions.retain_mut(|row| match previous_rows.get(*row).copied().flatten() {
                    Some(moved) => {
                        *row = moved;
                        true
                    }
                    None => false,
                });
                if let Some(revision) = self.revision.filter(|revision| !self.selected_revisions.contains(revision)) {
                    self.selected_revisions = vec![revision];
                }
                self.log = Some(log);
                self.select_sought_revision();
            }
            Ok(ReadResult::Files(files)) => {
                self.select_file((!files.nodes.is_empty()).then_some(0));
                self.files = Some(files);
                if let Read::Files { source } = read {
                    self.files_source = Some(source.clone());
                }
            }
            Ok(ReadResult::Preview(preview)) => self.preview = Some(preview),
            Err(error) if matches!(read, Read::Log { .. }) => self.log_error = Some(error),
            Err(error) => self.error = Some(error),
        }
    }

    pub fn reader(
        &self,
        read: Read,
        repository: Repository,
        keys: Vec<PathBuf>,
    ) -> impl FnOnce() -> Outcome<ReadResult> + Send + 'static {
        let log = self.log.clone();
        let files = self.files.clone();
        let reuse_references = self.pending_history == HistoryRefresh::Revisions;
        let log_requests = self.log_requests.clone();
        let request = log_requests.load(Ordering::Relaxed);
        move || {
            let cancelled = || log_requests.load(Ordering::Relaxed) != request;
            let provider = repository.kind.provider();
            match read {
                Read::Log { scope, filter, limit } => provider
                    .history(&repository, &keys, &scope, &filter, limit,
                        log.as_deref().filter(|_| reuse_references), &cancelled)
                    .map(|mut result| {
                        if let Some(previous) = log {
                            if *previous == result {
                                return ReadResult::Log(previous, Vec::new());
                            }
                            if previous.references == result.references {
                                result.references = previous.references.clone();
                            }
                            if previous.scope != result.scope || previous.filter != result.filter {
                                return ReadResult::Log(Arc::new(result), Vec::new());
                            }
                            let positions: HashMap<_, _> = result.revisions.iter().enumerate()
                                .map(|(index, revision)| (revision.id.as_str(), index)).collect();
                            let previous_rows = previous.revisions.iter()
                                .map(|revision| positions.get(revision.id.as_str()).copied()).collect();
                            ReadResult::Log(Arc::new(result), previous_rows)
                        }
                        else {
                            ReadResult::Log(Arc::new(result), Vec::new())
                        }
                    }),
                Read::Files { source } => {
                    let log = log.ok_or("History is unavailable.")?;
                    let (files, tree) = match source {
                        FileSource::Revision { row, tree } => (provider.revision_files(&repository, &keys, &log, &log.revisions[row], tree)?, tree),
                        FileSource::Comparison(comparison) => {
                            (provider.comparison_files(&repository, &keys, &log, &comparison.base, comparison.target.as_deref())?, false)
                        }
                    };
                    Ok(ReadResult::Files(Arc::new(FilePage::build(files, tree))))
                }
                Read::Preview { source, file, options } => {
                    let log = log.ok_or("History is unavailable.")?;
                    let files = files.ok_or("File listing is unavailable.")?;
                    let file = &files.nodes[file].file;
                    let (text, tree, origin) = match source {
                        FileSource::Revision { row, tree } => {
                            let revision = &log.revisions[row];
                            let text = provider.revision_preview(&repository, &keys, &log, revision, file, tree, options)?;
                            let before = revision.id.parse::<u64>().map_or(String::new(), |number| number.saturating_sub(1).to_string());
                            (text, tree, media_origin(&log.root_url, &file.path, [&before, &revision.id]))
                        }
                        FileSource::Comparison(comparison) => {
                            let target = comparison.target.as_deref();
                            let text = provider.comparison_preview(&repository, &keys, &log, &comparison.base, target, file, options)?;
                            let url = if log.root_url.is_empty() { "" } else { log.project_url.as_str() };
                            (text, false, media_origin(url, &file.path, [&comparison.base, target.unwrap_or_default()]))
                        }
                    };
                    let document = if tree {
                        FormattedDiff::historical(&text, true)
                    }
                    else {
                        super::diff::format_patch(&repository, &file.path, &text, &origin, options)
                    };
                    Ok(ReadResult::Preview(Arc::new(document)))
                }
            }
        }
    }
}

impl Browser {
    pub(super) fn show_commit(&mut self, kind: ProviderKind, id: &str) -> Outcome<()> {
        let row = self.log.as_ref().and_then(|log| log.revisions.iter().position(|revision| match kind {
            ProviderKind::Svn => revision.id == id,
            ProviderKind::Git => revision.id.starts_with(id),
        }));
        self.compare = None;
        match row {
            Some(row) => {
                self.page = Page::History;
                self.selected_revisions = vec![row];
                self.select_revision(Some(row));
            }
            None if kind == ProviderKind::Git => self.show_history(HistoryScope::Reference(id.into())),
            None => return Err(format!("r{id} is older than the loaded history. Load older revisions to see it.")),
        }
        self.select_tab(Inspector::Commit);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vcs::{Action, branches::BranchAction};

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn desktop_headings_follow_provider_and_history_scope() {
        let mut browser = Browser::default();
        browser.show_history(HistoryScope::All);
        assert_eq!(browser.headings("project", true).1, "All Commits");
        assert_eq!(browser.headings("project", false).1, "All Revisions");
        browser.show_history(HistoryScope::File("src/example.txt".into()));
        assert_eq!(
            browser.headings("project", true),
            ("File history · src/example.txt".into(), "example.txt".into(), "Changes")
        );
        browser.show_history(HistoryScope::Reference("refs/remotes/origin/main".into()));
        assert_eq!(browser.headings("project", true).1, "origin/main");
        let comparison = Comparison { base: "refs/heads/topic".into(), target: None };
        assert_eq!(comparison.title(), "Comparing topic with local changes");
        let comparison = Comparison { base: "refs/tags/release".into(), target: Some("1234567890".into()) };
        assert_eq!(comparison.title(), "Comparing refs/tags/release with 12345678");
    }

    #[test]
    fn switching_branch_resets_reference_scope_and_keeps_file_history() {
        let mut browser = Browser::default();
        browser.show_history(HistoryScope::Reference("feature".into()));
        browser.after_action(Action::Stage);
        assert!(matches!(browser.scope, HistoryScope::Reference(_)));
        browser.after_action(Action::Branch(BranchAction::Switch));
        assert!(browser.scope == HistoryScope::All);
        browser.show_history(HistoryScope::File("example.txt".into()));
        browser.after_action(Action::Branch(BranchAction::Switch));
        assert!(browser.scope == HistoryScope::File("example.txt".into()));
    }

    fn page_of_history(head_row: Option<usize>, more: bool) -> Arc<History> {
        let mut log = History::default();
        log.revisions = (0..3)
            .map(|index| crate::vcs::history::Revision { id: index.to_string(), head: head_row == Some(index), ..Default::default() })
            .collect();
        log.more = more;
        Arc::new(log)
    }

    #[test]
    fn jump_to_head_loads_older_pages_until_the_checked_out_commit_appears() {
        let mut browser = Browser::default();
        let read = Read::Log { scope: HistoryScope::All, filter: HistoryFilter::default(), limit: HISTORY_PAGE };
        browser.accept(&read, Ok(ReadResult::Log(page_of_history(None, true), Vec::new())));
        browser.jump_to_head();
        assert_eq!(browser.limit, 2 * HISTORY_PAGE);
        assert!(browser.wanted_log(crate::vcs::ProviderKind::Git, HistoryOptions::default()).is_some());
        browser.accept(&read, Ok(ReadResult::Log(page_of_history(Some(2), false), Vec::new())));
        assert_eq!(browser.revision, Some(2));
        assert_eq!(browser.selected_revisions, [2]);
        browser.select_revision(Some(0));
        browser.accept(&read, Ok(ReadResult::Log(page_of_history(Some(1), false), Vec::new())));
        assert_eq!(browser.revision, Some(0));
    }

    #[test]
    fn file_history_selects_the_requested_commit_once_its_page_loads() {
        let mut browser = Browser::default();
        let scope = HistoryScope::File("example.txt".into());
        browser.show_history_at(scope.clone(), SoughtRevision::Id("2".into()));
        assert!(browser.scope == scope);
        let read = Read::Log { scope, filter: HistoryFilter::default(), limit: HISTORY_PAGE };
        browser.accept(&read, Ok(ReadResult::Log(page_of_history(None, false), Vec::new())));
        assert_eq!(browser.revision, Some(2));
        assert_eq!(browser.selected_revisions, [2]);
    }
}

fn media_origin(svn_url: &str, path: &str, revisions: [&str; 2]) -> crate::vcs::media::Origin {
    if svn_url.is_empty() {
        return crate::vcs::media::Origin::Committed;
    }
    let url = crate::vcs::history::escaped_url(svn_url, path);
    crate::vcs::media::Origin::Svn(revisions.map(|revision| format!("{url}@{revision}")))
}

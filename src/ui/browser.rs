use super::platform::FormattedDiff;
use crate::vcs::history::{History, RevisionFile, HISTORY_PAGE};
use crate::vcs::{Outcome, ProviderKind, Repository};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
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

#[derive(Clone, PartialEq, Eq)]
pub enum Read {
    Log {
        reference: Option<String>,
        limit: usize,
    },
    Files {
        revision: usize,
        tree: bool,
    },
    Preview {
        revision: usize,
        file: usize,
        tree: bool,
    },
}

impl Read {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Log { .. } => "Loading history",
            Self::Files { tree: true, .. } => "Loading file tree",
            Self::Files { .. } => "Loading changed paths",
            Self::Preview { .. } => "Reading historical file",
        }
    }
}

pub enum ReadResult {
    Log(Arc<History>),
    Files(Arc<FilePage>),
    Preview(Arc<FormattedDiff>),
}

pub struct Browser {
    pub page: Page,
    pub tab: Inspector,
    pub log: Option<Arc<History>>,
    pub revision: Option<usize>,
    pub files: Option<Arc<FilePage>>,
    pub file: Option<usize>,
    pub preview: Option<Arc<FormattedDiff>>,
    pub reference: Option<String>,
    pub limit: usize,
    pub expanded: HashSet<String>,
    restore_revision: Option<String>,
    pub generation: u64,
    pub busy: Option<Read>,
    pub error: Option<String>,
}

impl Default for Browser {
    fn default() -> Self {
        Self {
            page: Page::Local,
            tab: Inspector::Commit,
            log: None,
            revision: None,
            files: None,
            file: None,
            preview: None,
            reference: None,
            limit: HISTORY_PAGE,
            expanded: HashSet::new(),
            restore_revision: None,
            generation: 0,
            busy: None,
            error: None,
        }
    }
}

impl Browser {
    pub fn refresh(&mut self) {
        self.restore_revision = None;
        self.generation += 1;
        self.log = None;
        self.select_revision(None);
    }

    pub fn reload_history(&mut self) {
        let previous = self
            .log
            .as_ref()
            .and_then(|log| Some(log.revisions.get(self.revision?)?.id.clone()));
        self.refresh();
        self.restore_revision = previous;
    }

    pub fn select_revision(&mut self, revision: Option<usize>) {
        self.revision = revision;
        self.files = None;
        self.expanded.clear();
        self.select_file(None);
    }

    pub fn select_file(&mut self, file: Option<usize>) {
        self.file = file;
        self.preview = None;
        self.error = None;
    }

    pub fn select_tab(&mut self, tab: Inspector) {
        if (self.tab == Inspector::Tree) != (tab == Inspector::Tree) {
            self.select_revision(self.revision);
        }
        self.error = None;
        self.tab = tab;
    }

    pub fn wanted(&self, kind: ProviderKind) -> Option<Read> {
        if self.error.is_some() {
            return None;
        }
        if self.log.is_none() && (self.page == Page::History || kind == ProviderKind::Git) {
            return Some(Read::Log {
                reference: self.reference.clone(),
                limit: self.limit,
            });
        }
        if self.page != Page::History {
            return None;
        }
        let revision = self.revision?;
        let tree = self.tab == Inspector::Tree;
        if self.files.is_none() {
            return Some(Read::Files { revision, tree });
        }
        let file = self.file?;
        if self.tab != Inspector::Commit
            && self.preview.is_none()
            && !self.files.as_ref()?.nodes.get(file)?.directory
        {
            return Some(Read::Preview {
                revision,
                file,
                tree,
            });
        }
        None
    }

    pub fn accept(&mut self, result: Outcome<ReadResult>) {
        match result {
            Ok(ReadResult::Log(log)) => {
                let selected = self
                    .restore_revision
                    .take()
                    .and_then(|id| log.revisions.iter().position(|revision| revision.id == id));
                self.select_revision(selected.or_else(|| (!log.revisions.is_empty()).then_some(0)));
                self.log = Some(log);
            }
            Ok(ReadResult::Files(files)) => {
                self.select_file((!files.nodes.is_empty()).then_some(0));
                self.files = Some(files);
            }
            Ok(ReadResult::Preview(preview)) => self.preview = Some(preview),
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
        move || {
            let provider = repository.kind.provider();
            match read {
                Read::Log { reference, limit } => provider
                    .history(&repository, &keys, reference.as_deref(), limit)
                    .map(|result| ReadResult::Log(Arc::new(result))),
                Read::Files { revision, tree } => {
                    let log = log.ok_or("History is unavailable.")?;
                    let files = provider.revision_files(
                        &repository,
                        &keys,
                        &log,
                        &log.revisions[revision],
                        tree,
                    )?;
                    Ok(ReadResult::Files(Arc::new(FilePage::build(files, tree))))
                }
                Read::Preview {
                    revision,
                    file,
                    tree,
                } => {
                    let log = log.ok_or("History is unavailable.")?;
                    let files = files.ok_or("File listing is unavailable.")?;
                    let text = provider.revision_preview(
                        &repository,
                        &keys,
                        &log,
                        &log.revisions[revision],
                        &files.nodes[file].file,
                        tree,
                    )?;
                    Ok(ReadResult::Preview(Arc::new(FormattedDiff::historical(
                        &text, tree,
                    ))))
                }
            }
        }
    }
}

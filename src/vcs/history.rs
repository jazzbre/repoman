use super::process::Client;
use super::*;
use std::fmt::Write;
use std::sync::Arc;

pub const HISTORY_PAGE: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    pub group: &'static str,
    pub name: String,
    pub target: String,
    pub current: bool,
    pub upstream: Option<super::branches::Upstream>,
    pub symbolic: bool,
}

#[derive(Default, PartialEq, Eq)]
pub struct Revision {
    pub id: String,
    pub parents: Vec<String>,
    pub author: String,
    pub email: String,
    pub date: String,
    pub refs: String,
    pub subject: String,
    pub body: String,
    pub graph: GraphRow,
}

#[derive(Default, PartialEq, Eq)]
pub struct GraphRow {
    pub lane: usize,
    pub color: usize,
    pub edges: Vec<(usize, usize, usize)>,
    pub incoming: bool,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub enum HistoryScope {
    #[default]
    All,
    Reference(String),
    File(String),
}

#[derive(Default, PartialEq, Eq)]
pub struct History {
    pub scope: HistoryScope,
    current_branch_index: Option<usize>,
    pub revisions: Vec<Revision>,
    pub references: Arc<[Reference]>,
    pub more: bool,
    pub project_url: String,
    pub root_url: String,
}

impl History {
    pub fn current_branch(&self) -> Option<&Reference> {
        self.references.get(self.current_branch_index?)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RevisionFile {
    pub path: String,
    pub previous: Option<String>,
    pub status: String,
    pub object: String,
}

pub trait RevisionReader {
    fn history(
        &self,
        repository: &Repository,
        keys: &[PathBuf],
        scope: &HistoryScope,
        limit: usize,
        cached_references: Option<&History>,
    ) -> Outcome<History>;
    fn revision_files(
        &self,
        repository: &Repository,
        keys: &[PathBuf],
        history: &History,
        revision: &Revision,
        tree: bool,
    ) -> Outcome<Vec<RevisionFile>>;
    fn revision_preview(
        &self,
        repository: &Repository,
        keys: &[PathBuf],
        history: &History,
        revision: &Revision,
        file: &RevisionFile,
        tree: bool,
    ) -> Outcome<String>;
}

fn utf8(bytes: &[u8]) -> Outcome<&str> {
    std::str::from_utf8(bytes).map_err(|error| error.to_string())
}

fn message_parts(message: &str) -> (String, String) {
    let (subject, body) = message
        .trim_end()
        .split_once('\n')
        .unwrap_or((message.trim_end(), ""));
    (
        subject.trim_end().to_owned(),
        body.trim_start_matches(['\r', '\n']).to_owned(),
    )
}

fn graph_rows(revisions: &mut [Revision]) {
    let mut lanes: Vec<(String, usize)> = Vec::new();
    let mut next_color = 0;
    for revision in revisions {
        let existing = lanes.iter().position(|(id, _)| id == &revision.id);
        let lane = existing.unwrap_or(lanes.len());
        if existing.is_none() {
            lanes.push((revision.id.clone(), next_color));
            next_color += 1;
        }
        let color = lanes[lane].1;
        let mut next = lanes.clone();
        next.remove(lane);
        for (index, parent) in revision.parents.iter().enumerate() {
            if !next.iter().any(|(id, _)| id == parent) {
                let parent_color = if index == 0 {
                    color
                }
                else {
                    let new = next_color;
                    next_color += 1;
                    new
                };
                next.insert(
                    (lane + index).min(next.len()),
                    (parent.clone(), parent_color),
                );
            }
        }
        let mut edges = Vec::new();
        for (from, (id, line_color)) in lanes.iter().enumerate() {
            if from != lane {
                if let Some(to) = next.iter().position(|(target, _)| target == id) {
                    edges.push((from, to, *line_color));
                }
            }
        }
        for parent in &revision.parents {
            if let Some(to) = next.iter().position(|(id, _)| id == parent) {
                edges.push((lane, to, next[to].1));
            }
        }
        revision.graph = GraphRow {
            lane,
            color,
            edges,
            incoming: existing.is_some(),
        };
        lanes = next;
    }
}

impl super::git::Git {
    fn history_references(repository: &Repository, keys: &[PathBuf]) -> Outcome<Vec<Reference>> {
        let git = || Client::new(ProviderKind::Git, &repository.root, keys);
        let refs = git()
            .args(&[
                "for-each-ref",
                super::branches::REFERENCE_FORMAT,
                "refs/heads",
                "refs/remotes",
                "refs/tags",
            ])
            .output()?;
        let mut references = Vec::new();
        for line in utf8(&refs)?.lines() {
            let Some(reference) = super::branches::parse_reference(line) else {
                continue;
            };
            references.push(reference);
        }
        let stashes = git()
            .args(&["stash", "list", "--format=%H%x09%gd%x09%gs"])
            .output()?;
        for line in utf8(&stashes)?.lines() {
            let mut fields = line.splitn(3, '\t');
            if let (Some(hash), Some(label), Some(title)) =
                (fields.next(), fields.next(), fields.next())
            {
                references.push(Reference {
                    group: "Stashes",
                    name: format!("{label}  {title}"),
                    target: hash.into(),
                    current: false,
                    upstream: None,
                    symbolic: false,
                });
            }
        }
        Ok(references)
    }
}

impl RevisionReader for super::git::Git {
    fn history(
        &self,
        repository: &Repository,
        keys: &[PathBuf],
        scope: &HistoryScope,
        limit: usize,
        cached_references: Option<&History>,
    ) -> Outcome<History> {
        let (references, current_branch_index) = if let Some(previous) = cached_references {
            (previous.references.clone(), previous.current_branch_index)
        }
        else {
            let references = Self::history_references(repository, keys)?;
            let current = references.iter().position(|reference| reference.current);
            (references.into(), current)
        };
        let count = format!("--max-count={}", limit.saturating_add(1));
        let mut log = Client::new(ProviderKind::Git, &repository.root, keys).args(&[
            "log",
            "--topo-order",
            "--decorate=short",
            "--no-show-signature",
            "--no-notes",
            "-z",
            "--format=%H%x00%P%x00%an%x00%ae%x00%ai%x00%D%x00%B",
            &count,
        ]);
        log = match scope {
            HistoryScope::File(path) => log.args(&["--follow", "HEAD", "--", path]),
            HistoryScope::Reference(reference) => log.args(&[reference, "--"]),
            HistoryScope::All => log.args(&["--all", "--"]),
        };
        let output = log.output()?;
        let mut fields = utf8(&output)?.split_terminator('\0');
        let mut revisions = Vec::new();
        while let Some(id) = fields.next() {
            let mut field = || fields.next().ok_or("Incomplete Git log entry.");
            let parents = field()?.split_whitespace().map(str::to_owned).collect();
            let author = field()?.into();
            let email = field()?.into();
            let date = field()?.into();
            let refs = field()?.replace("HEAD -> ", "");
            let (subject, body) = message_parts(field()?);
            revisions.push(Revision {
                id: id.into(),
                parents,
                author,
                email,
                date,
                refs,
                subject,
                body,
                graph: GraphRow::default(),
            });
        }
        let more = revisions.len() > limit;
        revisions.truncate(limit);
        graph_rows(&mut revisions);
        Ok(History {
            scope: scope.clone(),
            current_branch_index,
            revisions,
            references,
            more,
            ..History::default()
        })
    }

    fn revision_files(
        &self,
        repository: &Repository,
        keys: &[PathBuf],
        _: &History,
        revision: &Revision,
        tree: bool,
    ) -> Outcome<Vec<RevisionFile>> {
        let git = Client::new(ProviderKind::Git, &repository.root, keys);
        let mut files = Vec::new();
        if tree {
            let output = git
                .args(&["ls-tree", "-r", "-z", "--full-tree", &revision.id])
                .output()?;
            for entry in utf8(&output)?.split_terminator('\0') {
                let (meta, path) = entry.split_once('\t').ok_or("Invalid Git tree entry.")?;
                let mut fields = meta.split_whitespace();
                let _mode = fields.next();
                let kind = fields.next().unwrap_or_default();
                files.push(RevisionFile {
                    path: path.into(),
                    status: kind.into(),
                    object: fields.next().unwrap_or_default().into(),
                    previous: None,
                });
            }
        }
        else {
            let mut command = if let Some(parent) = revision.parents.first() {
                git.args(&[
                    "diff",
                    "--name-status",
                    "-z",
                    "-M",
                    parent,
                    &revision.id,
                    "--",
                ])
            }
            else {
                git.args(&[
                    "diff-tree",
                    "--root",
                    "--no-commit-id",
                    "-r",
                    "-M",
                    "--name-status",
                    "-z",
                    &revision.id,
                    "--",
                ])
            };
            let output = command.output()?;
            let mut entries = utf8(&output)?.split_terminator('\0');
            while let Some(code) = entries.next() {
                let mut path = entries.next().ok_or("Missing changed path.")?;
                let mut previous = None;
                if code.starts_with(['R', 'C']) {
                    previous = Some(path.to_owned());
                    path = entries.next().ok_or("Missing renamed path.")?;
                }
                files.push(RevisionFile {
                    path: path.into(),
                    previous,
                    status: code.chars().take(1).collect(),
                    object: String::new(),
                });
            }
        }
        Ok(files)
    }

    fn revision_preview(
        &self,
        repository: &Repository,
        keys: &[PathBuf],
        _: &History,
        revision: &Revision,
        file: &RevisionFile,
        tree: bool,
    ) -> Outcome<String> {
        let git = Client::new(ProviderKind::Git, &repository.root, keys);
        if tree {
            if file.status == "commit" {
                return Ok(format!("Submodule at {}", file.object));
            }
            return git.args(&["cat-file", "blob", &file.object]).file_preview();
        }
        let mut command = if let Some(parent) = revision.parents.first() {
            git.args(&[
                "diff",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "-M",
                parent,
                &revision.id,
            ])
        }
        else {
            git.args(&[
                "show",
                "--format=",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                &revision.id,
            ])
        };
        command = command.args(&["--", &file.path]);
        if let Some(previous) = &file.previous {
            command = command.args(&[previous]);
        }
        command.preview()
    }
}

fn child_text<'a>(node: roxmltree::Node<'a, 'a>, name: &str) -> &'a str {
    node.children()
        .find(|child| child.has_tag_name(name))
        .and_then(|child| child.text())
        .unwrap_or_default()
}

fn escaped_url(root: &str, path: &str) -> String {
    let mut url = root.trim_end_matches('/').to_owned();
    url.push('/');
    for byte in path.trim_start_matches('/').bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            url.push(byte as char);
        }
        else {
            let _ = write!(url, "%{byte:02X}");
        }
    }
    url
}

impl RevisionReader for super::svn::Subversion {
    fn history(
        &self,
        repository: &Repository,
        keys: &[PathBuf],
        scope: &HistoryScope,
        limit: usize,
        _: Option<&History>,
    ) -> Outcome<History> {
        let svn = || Client::new(ProviderKind::Svn, &repository.root, keys);
        let info_bytes = svn().args(&["info", "--xml", "."]).output()?;
        let info =
            roxmltree::Document::parse(utf8(&info_bytes)?).map_err(|error| error.to_string())?;
        let entry = info
            .descendants()
            .find(|node| node.has_tag_name("entry"))
            .ok_or("Missing SVN working copy information.")?;
        let project_url = child_text(entry, "url").to_owned();
        let root_url = entry
            .descendants()
            .find(|node| node.has_tag_name("root"))
            .and_then(|node| node.text())
            .ok_or("Missing SVN repository root.")?
            .to_owned();
        let (target, range) = match scope {
            HistoryScope::File(path) => (super::svn::target(path), "BASE:0"),
            _ => (format!("{project_url}@HEAD"), "HEAD:0"),
        };
        let output = svn()
            .args(&[
                "log",
                "--xml",
                "--limit",
                &(limit + 1).to_string(),
                "-r",
                range,
                "--",
                &target,
            ])
            .output()?;
        let log = roxmltree::Document::parse(utf8(&output)?).map_err(|error| error.to_string())?;
        let mut revisions = Vec::new();
        for node in log
            .descendants()
            .filter(|node| node.has_tag_name("logentry"))
        {
            let (subject, body) = message_parts(child_text(node, "msg"));
            let id = node
                .attribute("revision")
                .ok_or("Missing SVN revision.")?
                .to_owned();
            let date = child_text(node, "date").replace('T', " ");
            revisions.push(Revision {
                id,
                author: child_text(node, "author").into(),
                date,
                subject,
                body,
                ..Revision::default()
            });
        }
        for index in 1..revisions.len() {
            let previous = revisions[index].id.clone();
            revisions[index - 1].parents.push(previous);
        }
        let more = revisions.len() > limit;
        revisions.truncate(limit);
        graph_rows(&mut revisions);
        Ok(History {
            revisions,
            more,
            project_url,
            scope: scope.clone(),
            root_url,
            references: Arc::default(),
            current_branch_index: None,
        })
    }

    fn revision_files(
        &self,
        repository: &Repository,
        keys: &[PathBuf],
        history: &History,
        revision: &Revision,
        tree: bool,
    ) -> Outcome<Vec<RevisionFile>> {
        let svn = || Client::new(ProviderKind::Svn, &repository.root, keys);
        let mut files = Vec::new();
        if tree {
            let url = format!("{}@HEAD", history.project_url);
            let output = svn()
                .args(&[
                    "list",
                    "--xml",
                    "--recursive",
                    "-r",
                    &revision.id,
                    "--",
                    &url,
                ])
                .output()?;
            let list =
                roxmltree::Document::parse(utf8(&output)?).map_err(|error| error.to_string())?;
            let info = svn()
                .args(&["info", "--xml", "-r", &revision.id, "--", &url])
                .output()?;
            let historic =
                roxmltree::Document::parse(utf8(&info)?).map_err(|error| error.to_string())?;
            let base = historic
                .descendants()
                .find(|node| node.has_tag_name("url"))
                .and_then(|node| node.text())
                .ok_or("Missing historical repository URL.")?;
            for entry in list.descendants().filter(|node| node.has_tag_name("entry")) {
                let path = child_text(entry, "name");
                let kind = entry.attribute("kind").unwrap_or("file");
                files.push(RevisionFile {
                    path: path.into(),
                    object: escaped_url(base, path),
                    status: kind.into(),
                    previous: None,
                });
            }
        }
        else {
            let output = svn()
                .args(&[
                    "log",
                    "--xml",
                    "-v",
                    "-r",
                    &revision.id,
                    "--",
                    &format!("{}@{}", history.root_url, revision.id),
                ])
                .output()?;
            let log =
                roxmltree::Document::parse(utf8(&output)?).map_err(|error| error.to_string())?;
            for entry in log.descendants().filter(|node| node.has_tag_name("path")) {
                files.push(RevisionFile {
                    path: entry
                        .text()
                        .unwrap_or_default()
                        .trim_start_matches('/')
                        .into(),
                    previous: entry.attribute("copyfrom-path").map(str::to_owned),
                    status: entry.attribute("action").unwrap_or("M").into(),
                    object: String::new(),
                });
            }
        }
        Ok(files)
    }

    fn revision_preview(
        &self,
        repository: &Repository,
        keys: &[PathBuf],
        history: &History,
        revision: &Revision,
        file: &RevisionFile,
        tree: bool,
    ) -> Outcome<String> {
        let svn = Client::new(ProviderKind::Svn, &repository.root, keys);
        if tree {
            return svn
                .args(&[
                    "cat",
                    "-r",
                    &revision.id,
                    "--",
                    &format!("{}@{}", file.object, revision.id),
                ])
                .file_preview();
        }
        let before = revision
            .id
            .parse::<u64>()
            .map_err(|error| error.to_string())?
            .saturating_sub(1);
        svn.args(&[
            "diff",
            "--internal-diff",
            "--depth",
            "empty",
            &format!("--old={}@{before}", history.root_url),
            &format!("--new={}@{}", history.root_url, revision.id),
            "--",
            &file.path,
        ])
        .preview()
    }
}

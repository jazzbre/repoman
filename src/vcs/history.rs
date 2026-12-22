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
    pub labels: Vec<ReferenceLabel>,
    pub head: bool,
    pub subject: String,
    pub body: String,
    pub graph: GraphRow,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LabelKind {
    Current,
    #[default]
    Branch,
    Remote,
    Tag,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ReferenceLabel {
    pub kind: LabelKind,
    pub name: String,
    pub counts: String,
}

impl ReferenceLabel {
    pub fn text(&self) -> String {
        if self.counts.is_empty() {
            self.name.clone()
        }
        else {
            format!("{}  {}", self.name, self.counts)
        }
    }
}

#[derive(Default, PartialEq, Eq)]
pub struct GraphRow {
    pub lane: usize,
    pub color: usize,
    pub edges: Vec<(usize, usize, usize)>,
    pub incoming: bool,
}

#[cfg_attr(target_os = "linux", derive(Debug, Serialize, Deserialize))]
#[derive(Clone, Default, PartialEq, Eq)]
pub enum HistoryScope {
    #[default]
    All,
    Reference(String),
    File(String),
    Reflog,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SearchRange {
    Loaded,
    LastThousand,
    LastTenThousand,
    LastMonth,
    LastYear,
    #[default]
    All,
}

pub const SEARCH_RANGES: [SearchRange; 6] = [
    SearchRange::Loaded,
    SearchRange::LastThousand,
    SearchRange::LastTenThousand,
    SearchRange::LastMonth,
    SearchRange::LastYear,
    SearchRange::All,
];

impl SearchRange {
    fn revision_limit(self, loaded: usize) -> Option<usize> {
        match self {
            Self::Loaded => Some(loaded),
            Self::LastThousand => Some(1_000),
            Self::LastTenThousand => Some(10_000),
            Self::LastMonth | Self::LastYear | Self::All => None,
        }
    }

    fn since_days(self) -> Option<u64> {
        match self {
            Self::LastMonth => Some(30),
            Self::LastYear => Some(365),
            _ => None,
        }
    }

    fn since_date(self) -> Option<String> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
        Some(super::blame::civil_date(now.saturating_sub(self.since_days()? * 86_400) as i64))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoryOptions {
    pub show_stashes: bool,
    pub show_other_refs: bool,
    pub show_remotes: bool,
    pub show_tags: bool,
    pub first_parent: bool,
    pub regex_search: bool,
    pub search_range: SearchRange,
    pub search_contents: bool,
}

impl Default for HistoryOptions {
    fn default() -> Self {
        Self {
            show_stashes: false,
            show_other_refs: false,
            show_remotes: true,
            show_tags: true,
            first_parent: false,
            regex_search: false,
            search_range: SearchRange::All,
            search_contents: false,
        }
    }
}

impl HistoryOptions {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistoryFilter {
    pub options: HistoryOptions,
    pub search: Arc<str>,
}

impl HistoryFilter {
    pub fn is_searching(&self) -> bool {
        !self.search.is_empty()
    }

    fn pattern(&self) -> Outcome<Option<regex::Regex>> {
        compile_search(&self.search, self.options.regex_search)
    }
}

#[derive(Default, PartialEq, Eq)]
pub struct History {
    pub scope: HistoryScope,
    pub filter: HistoryFilter,
    current_branch_index: Option<usize>,
    pub detached_head: bool,
    pub revisions: Vec<Revision>,
    pub references: Arc<[Reference]>,
    pub submodules: Arc<[super::submodules::Submodule]>,
    pub remotes: Arc<[super::remotes::Remote]>,
    pub worktrees: Arc<[super::worktrees::Worktree]>,
    pub bisect: Option<super::bisect::Bisect>,
    pub searched_back_to: Option<String>,
    pub more: bool,
    pub project_url: String,
    pub root_url: String,
}

impl History {
    pub fn shows_same_sidebar(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.references, &other.references)
            && self.submodules == other.submodules
            && self.remotes == other.remotes
            && self.project_url == other.project_url
    }

    pub fn current_branch(&self) -> Option<&Reference> {
        self.references.get(self.current_branch_index?)
    }

    pub fn branch_note(&self, reference: &Reference) -> String {
        let in_worktree = reference.group == "Branches"
            && self.worktrees.iter().any(|worktree| !worktree.current && worktree.branch.as_deref() == Some(reference.name.as_str()));
        let counts = reference.upstream.as_ref().map(tracking_counts).unwrap_or_default();
        match (in_worktree, counts.is_empty()) {
            (true, true) => "worktree".into(),
            (true, false) => format!("worktree {counts}"),
            (false, _) => counts,
        }
    }

    pub fn tree_name(&self, group: &str, index: usize) -> &str {
        if group == "Submodules" {
            &self.submodules[index].path
        }
        else {
            &self.references[index].name
        }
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
        filter: &HistoryFilter,
        limit: usize,
        cached_references: Option<&History>,
        cancelled: &dyn Fn() -> bool,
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
        options: DiffOptions,
    ) -> Outcome<String>;
    fn comparison_files(&self, repository: &Repository, keys: &[PathBuf], history: &History, base: &str, target: Option<&str>) -> Outcome<Vec<RevisionFile>>;
    fn comparison_preview(
        &self,
        repository: &Repository,
        keys: &[PathBuf],
        history: &History,
        base: &str,
        target: Option<&str>,
        file: &RevisionFile,
        options: DiffOptions,
    ) -> Outcome<String>;
}

fn parse_name_status(output: &[u8]) -> Outcome<Vec<RevisionFile>> {
    let mut files = Vec::new();
    let mut entries = utf8(output)?.split_terminator('\0');
    while let Some(code) = entries.next() {
        let mut path = entries.next().ok_or("Missing changed path.")?;
        let mut previous = None;
        if code.starts_with(['R', 'C']) {
            previous = Some(path.to_owned());
            path = entries.next().ok_or("Missing renamed path.")?;
        }
        files.push(RevisionFile { path: path.into(), previous, status: code.chars().take(1).collect(), object: String::new() });
    }
    Ok(files)
}

fn utf8(bytes: &[u8]) -> Outcome<&str> {
    std::str::from_utf8(bytes).map_err(|error| error.to_string())
}

fn next_revision<'a>(id: &str, fields: &mut impl Iterator<Item = &'a str>) -> Outcome<Revision> {
    let mut field = || fields.next().ok_or("Incomplete Git log entry.");
    let parents = field()?.split_whitespace().map(str::to_owned).collect();
    let author = field()?.into();
    let email = field()?.into();
    let date = field()?.into();
    let decoration = field()?;
    let head = decoration == "HEAD" || decoration.starts_with("HEAD -> ") || decoration.starts_with("HEAD, ");
    let refs = decoration.replace("HEAD -> ", "");
    let (subject, body) = message_parts(field()?);
    Ok(Revision {
        id: id.into(),
        parents,
        author,
        email,
        date,
        refs,
        labels: Vec::new(),
        head,
        subject,
        body,
        graph: GraphRow::default(),
    })
}

fn tracking_counts(upstream: &super::branches::Upstream) -> String {
    let mut counts = String::new();
    if upstream.behind > 0 {
        let _ = write!(counts, "↓{}", upstream.behind);
    }
    if upstream.ahead > 0 {
        if !counts.is_empty() {
            counts.push(' ');
        }
        let _ = write!(counts, "↑{}", upstream.ahead);
    }
    counts
}

pub(super) fn reference_labels(refs: &str, head: bool, references: &[Reference]) -> Vec<ReferenceLabel> {
    let current = references.iter().find(|reference| reference.current);
    let current_upstream = current.and_then(|reference| reference.upstream.as_ref());
    let mut labels: Vec<ReferenceLabel> = refs
        .split(", ")
        .filter(|name| !name.is_empty())
        .filter_map(|name| {
            if let Some(tag) = name.strip_prefix("tag: ") {
                return Some(ReferenceLabel { kind: LabelKind::Tag, name: tag.into(), counts: String::new() });
            }
            let reference = references.iter().find(|reference| reference.name == name && reference.group != "Tags");
            if reference.is_some_and(|reference| reference.symbolic) {
                return None;
            }
            let is_current = head && (name == "HEAD" || current.is_some_and(|branch| branch.name == name));
            let is_remote = reference.is_some_and(|reference| reference.group == "Remotes");
            let (kind, counts) = if is_current {
                (LabelKind::Current, current.and_then(|branch| branch.upstream.as_ref()).map(tracking_counts).unwrap_or_default())
            }
            else if is_remote {
                let behind = current_upstream.filter(|upstream| upstream.name == name && upstream.behind > 0);
                (LabelKind::Remote, behind.map(|upstream| format!("↓{}", upstream.behind)).unwrap_or_default())
            }
            else {
                (LabelKind::Branch, reference.and_then(|reference| reference.upstream.as_ref()).map(tracking_counts).unwrap_or_default())
            };
            Some(ReferenceLabel { kind, name: name.into(), counts })
        })
        .collect();
    labels.sort_by_key(|label| label.kind != LabelKind::Current);
    labels
}

fn revision_matches(pattern: &regex::Regex, revision: &Revision) -> bool {
    [&revision.id, &revision.refs, &revision.author, &revision.email, &revision.subject, &revision.body]
        .into_iter()
        .any(|field| pattern.is_match(field))
}

fn log_targets(scope: &HistoryScope, options: HistoryOptions, references: &[Reference], detached_head: bool, has_commits: bool) -> Vec<String> {
    let mut targets: Vec<String> = Vec::new();
    if options.first_parent && *scope != HistoryScope::Reflog {
        targets.push("--first-parent".into());
    }
    match scope {
        HistoryScope::File(path) => targets.extend(["--follow".into(), "HEAD".into(), "--".into(), path.clone()]),
        HistoryScope::Reference(reference) => targets.extend([reference.clone(), "--".into()]),
        HistoryScope::Reflog => targets.extend([if has_commits { "HEAD" } else { "--branches" }.into(), "--".into()]),
        HistoryScope::All => {
            if detached_head {
                targets.push("HEAD".into());
            }
            targets.push("--branches".into());
            if options.show_remotes {
                targets.push("--remotes".into());
            }
            if options.show_tags {
                targets.push("--tags".into());
            }
            if options.show_stashes {
                targets.extend(references.iter().filter(|reference| reference.group == "Stashes").map(|reference| reference.target.clone()));
            }
            if options.show_other_refs {
                for excluded in ["refs/heads/*", "refs/remotes/*", "refs/tags/*", "refs/stash"] {
                    targets.push(format!("--exclude={excluded}"));
                }
                targets.push("--all".into());
            }
            targets.push("--".into());
        }
    }
    targets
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
        filter: &HistoryFilter,
        limit: usize,
        cached_references: Option<&History>,
        cancelled: &dyn Fn() -> bool,
    ) -> Outcome<History> {
        let git = || Client::new(ProviderKind::Git, &repository.root, keys);
        let (references, current_branch_index, submodules, remotes, worktrees) = if let Some(previous) = cached_references {
            (previous.references.clone(), previous.current_branch_index, previous.submodules.clone(), previous.remotes.clone(), previous.worktrees.clone())
        }
        else {
            let mut references = Self::history_references(repository, keys)?;
            let current = references.iter().position(|reference| reference.current);
            let worktrees = super::worktrees::list(repository, keys)?;
            for worktree in worktrees.iter().filter(|worktree| !worktree.current) {
                let folder = worktree.path.rsplit(['/', '\\']).next().unwrap_or(&worktree.path);
                references.push(Reference {
                    group: "Worktrees",
                    name: format!("{folder}  {}", worktree.branch.as_deref().unwrap_or("detached")),
                    target: worktree.path.clone(),
                    current: false,
                    upstream: None,
                    symbolic: false,
                });
            }
            (references.into(), current, super::submodules::list(repository, keys)?.into(), super::remotes::list(repository, keys)?.into(), worktrees.into())
        };
        let detached_head = current_branch_index.is_none()
            && git().args(&["rev-parse", "-q", "--verify", "HEAD"]).output().is_ok();
        let has_commits = current_branch_index.is_some() || detached_head;
        let targets = log_targets(scope, filter.options, &references, detached_head, has_commits);
        let targets: Vec<&str> = targets.iter().map(String::as_str).collect();
        let log = git().args(&["log", "--decorate=short", "--no-show-signature", "--no-notes"]);
        let mut revisions = Vec::new();
        let searching = filter.pattern()?;
        let reflog = *scope == HistoryScope::Reflog;
        let mut searched_back_to = None;
        if let Some(pattern) = searching.as_ref().filter(|_| !reflog) {
            let mut failure = None;
            let range = filter.options.search_range;
            let range_arguments: Vec<String> = range.revision_limit(limit).map(|count| format!("--max-count={count}"))
                .into_iter()
                .chain(range.since_date().map(|date| format!("--since={date}")))
                .collect();
            let range_arguments: Vec<&str> = range_arguments.iter().map(String::as_str).collect();
            let contents = filter.options.search_contents;
            let content_pattern = if filter.options.regex_search { filter.search.to_string() } else { regex::escape(&filter.search) };
            let content_arguments: &[&str] = if contents { &["--perl-regexp", "--regexp-ignore-case", "-G", &content_pattern] } else { &[] };
            log.args(content_arguments).args(&["--name-only", "--format=%x1e%H%x00%P%x00%an%x00%ae%x00%ai%x00%D%x00%B%x00"])
                .args(&range_arguments)
                .args(&targets)
                .each_record(0x1e, |record| {
                    if cancelled() {
                        failure = Some("A newer search replaced this one.".to_owned());
                        return false;
                    }
                    let text = String::from_utf8_lossy(record);
                    let mut fields = text.split('\0');
                    let Some(id) = fields.next() else {
                        return true;
                    };
                    match next_revision(id, &mut fields) {
                        Ok(revision) => {
                            searched_back_to = Some(revision.date.chars().take(10).collect::<String>());
                            if contents
                                || revision_matches(pattern, &revision)
                                || fields.any(|path| pattern.is_match(path.trim_start_matches('\n')))
                            {
                                revisions.push(revision);
                            }
                            revisions.len() <= limit
                        }
                        Err(error) => {
                            failure = Some(error.to_owned());
                            false
                        }
                    }
                })?;
            if let Some(error) = failure {
                return Err(error);
            }
        }
        else {
            let count = format!("--max-count={}", limit.saturating_add(1));
            let (order, format) = if reflog {
                ("--walk-reflogs", "--format=%H%x00%P%x00%an%x00%ae%x00%ai%x00%gs%x00%B")
            }
            else {
                ("--topo-order", "--format=%H%x00%P%x00%an%x00%ae%x00%ai%x00%D%x00%B")
            };
            let output = log.args(&[order, "-z", format, &count]).args(&targets).output()?;
            let mut fields = utf8(&output)?.split_terminator('\0');
            while let Some(id) = fields.next() {
                revisions.push(next_revision(id, &mut fields)?);
            }
            if reflog {
                for revision in &mut revisions {
                    let message = if revision.body.is_empty() { revision.subject.clone() } else { format!("{}\n\n{}", revision.subject, revision.body) };
                    revision.head = false;
                    revision.subject = std::mem::take(&mut revision.refs);
                    revision.body = message;
                }
                if let Some(pattern) = &searching {
                    revisions.retain(|revision| revision_matches(pattern, revision));
                }
            }
        }
        let more = revisions.len() > limit;
        revisions.truncate(limit);
        for revision in &mut revisions {
            revision.labels = reference_labels(&revision.refs, revision.head, &references);
        }
        if searching.is_none() && !reflog {
            graph_rows(&mut revisions);
        }
        Ok(History {
            scope: scope.clone(),
            filter: filter.clone(),
            current_branch_index,
            detached_head,
            revisions,
            references,
            submodules,
            remotes,
            worktrees,
            bisect: super::bisect::state(repository, keys)?,
            searched_back_to: searched_back_to.filter(|_| filter.options.search_range != SearchRange::All),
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
            files = parse_name_status(&command.output()?)?;
        }
        Ok(files)
    }

    fn comparison_files(&self, repository: &Repository, keys: &[PathBuf], _: &History, base: &str, target: Option<&str>) -> Outcome<Vec<RevisionFile>> {
        let output = Client::new(ProviderKind::Git, &repository.root, keys)
            .args(&["diff", "--name-status", "-z", "-M", base])
            .args(target.as_slice())
            .args(&["--"])
            .output()?;
        parse_name_status(&output)
    }

    fn comparison_preview(
        &self,
        repository: &Repository,
        keys: &[PathBuf],
        _: &History,
        base: &str,
        target: Option<&str>,
        file: &RevisionFile,
        options: DiffOptions,
    ) -> Outcome<String> {
        Client::new(ProviderKind::Git, &repository.root, keys)
            .args(&["diff", "--no-color", "--no-ext-diff", "--no-textconv", "-M"])
            .args(options.arguments(ProviderKind::Git))
            .args(&[base])
            .args(target.as_slice())
            .args(&["--", &file.path])
            .args(file.previous.as_deref().as_slice())
            .preview()
    }

    fn revision_preview(
        &self,
        repository: &Repository,
        keys: &[PathBuf],
        _: &History,
        revision: &Revision,
        file: &RevisionFile,
        tree: bool,
        options: DiffOptions,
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
        command = command.args(options.arguments(ProviderKind::Git)).args(&["--", &file.path]);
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

pub fn escaped_url(root: &str, path: &str) -> String {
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
        filter: &HistoryFilter,
        limit: usize,
        _: Option<&History>,
        _: &dyn Fn() -> bool,
    ) -> Outcome<History> {
        let searching = filter.pattern()?;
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
        let search_range = filter.options.search_range;
        let (target, newest) = match scope {
            HistoryScope::File(url) if url.contains("://") => (format!("{url}@HEAD"), "HEAD"),
            HistoryScope::File(path) => (super::svn::target(path), "BASE"),
            _ => (format!("{project_url}@HEAD"), "HEAD"),
        };
        let oldest = match search_range.since_date().filter(|_| searching.is_some()) {
            Some(date) => format!("{{{date}}}"),
            None => "0".to_owned(),
        };
        let examined_limit = match &searching {
            Some(_) => search_range.revision_limit(limit),
            None => Some(limit),
        };
        let limit_text = examined_limit.map(|count| (count + 1).to_string());
        let limit_arguments: Vec<&str> = limit_text.as_deref().map(|count| vec!["--limit", count]).unwrap_or_default();
        let output = svn()
            .args(&["log", "--xml"])
            .args(&limit_arguments)
            .args(&["-r", &format!("{newest}:{oldest}"), "--", &target])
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
        let more = examined_limit == Some(limit) && revisions.len() > limit;
        if let Some(count) = examined_limit {
            revisions.truncate(count);
        }
        let searched_back_to = searching.as_ref().filter(|_| search_range != SearchRange::All).and_then(|_| revisions.last()).map(|revision| format!("r{}", revision.id));
        match &searching {
            Some(pattern) => revisions.retain(|revision| revision_matches(pattern, revision)),
            None => graph_rows(&mut revisions),
        }
        Ok(History {
            revisions,
            more,
            project_url,
            scope: scope.clone(),
            filter: filter.clone(),
            root_url,
            references: Arc::default(),
            submodules: Arc::default(),
            remotes: Arc::default(),
            worktrees: Arc::default(),
            bisect: None,
            searched_back_to,
            current_branch_index: None,
            detached_head: false,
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
        options: DiffOptions,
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
        ])
        .args(options.arguments(ProviderKind::Svn))
        .args(&["--", &file.path])
        .preview()
    }

    fn comparison_files(&self, repository: &Repository, keys: &[PathBuf], history: &History, base: &str, target: Option<&str>) -> Outcome<Vec<RevisionFile>> {
        let target = target.ok_or("SVN compares two selected revisions only.")?;
        let output = Client::new(ProviderKind::Svn, &repository.root, keys)
            .args(&[
                "diff",
                "--summarize",
                "--xml",
                &format!("--old={}@{base}", history.project_url),
                &format!("--new={}@{target}", history.project_url),
            ])
            .output()?;
        let document = roxmltree::Document::parse(utf8(&output)?).map_err(|error| error.to_string())?;
        let prefix = format!("{}/", history.project_url.trim_end_matches('/'));
        Ok(document
            .descendants()
            .filter(|node| node.has_tag_name("path") && node.attribute("kind") != Some("dir"))
            .map(|node| {
                let url = node.text().unwrap_or_default();
                let relative = url.strip_prefix(&prefix).unwrap_or(url);
                RevisionFile {
                    path: percent_decoded(relative),
                    previous: None,
                    status: node.attribute("item").and_then(|item| item.chars().next()).map_or("M".into(), |letter| letter.to_ascii_uppercase().to_string()),
                    object: String::new(),
                }
            })
            .collect())
    }

    fn comparison_preview(
        &self,
        repository: &Repository,
        keys: &[PathBuf],
        history: &History,
        base: &str,
        target: Option<&str>,
        file: &RevisionFile,
        options: DiffOptions,
    ) -> Outcome<String> {
        let target = target.ok_or("SVN compares two selected revisions only.")?;
        Client::new(ProviderKind::Svn, &repository.root, keys)
            .args(&[
                "diff",
                "--internal-diff",
                &format!("--old={}@{base}", history.project_url),
                &format!("--new={}@{target}", history.project_url),
            ])
            .args(options.arguments(ProviderKind::Svn))
            .args(&["--", &file.path])
            .preview()
    }
}

pub fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let hex = bytes.get(index + 1..index + 3).and_then(|pair| std::str::from_utf8(pair).ok()).and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match (bytes[index], hex) {
            (b'%', Some(value)) => {
                decoded.push(value);
                index += 3;
            }
            (byte, _) => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_is_rebuilt_for_every_entry_it_shows() {
        use crate::vcs::remotes::Remote;
        use crate::vcs::submodules::{Submodule, SubmoduleState};
        let references: Arc<[Reference]> = references().into();
        let log = |url: &str, branch: &str, project_url: &str| History {
            references: references.clone(),
            remotes: [Remote { name: "origin".into(), url: url.into() }].into(),
            submodules: [Submodule {
                name: "lib".into(),
                path: "lib".into(),
                url: "../lib".into(),
                branch: branch.into(),
                recorded: String::new(),
                checked_out: String::new(),
                state: SubmoduleState::Ready,
            }]
            .into(),
            project_url: project_url.into(),
            ..History::default()
        };
        let shown = log("old", "", "");
        assert!(shown.shows_same_sidebar(&log("old", "", "")));
        for changed in [log("new", "", ""), log("old", "dev", ""), log("old", "", "https://example.com/svn")] {
            assert!(!shown.shows_same_sidebar(&changed));
        }
    }

    fn references() -> Vec<Reference> {
        [
            "refs/heads/master\t*\t\torigin/master\torigin\trefs/heads/master\trefs/remotes/origin/master\tahead 1, behind 3",
            "refs/heads/feature\t \t\torigin/feature\torigin\trefs/heads/feature\trefs/remotes/origin/feature\tbehind 2",
            "refs/remotes/origin/master\t \t\t\t\t\t\t",
            "refs/remotes/origin/HEAD\t \trefs/remotes/origin/master\t\t\t\t\t",
            "refs/tags/v1\t \t\t\t\t\t\t",
        ]
        .into_iter()
        .filter_map(super::super::branches::parse_reference)
        .collect()
    }

    fn summary(labels: &[ReferenceLabel]) -> Vec<(LabelKind, String)> {
        labels.iter().map(|label| (label.kind, label.text())).collect()
    }

    #[test]
    fn checked_out_branch_leads_labels_with_tracking_counts() {
        let references = references();
        let mut fields = "\0a\0a@example.com\02026-01-01\0HEAD -> master, tag: v1, origin/HEAD\0Subject".split('\0');
        let revision = next_revision("1", &mut fields).unwrap();
        assert!(revision.head);
        assert_eq!(revision.refs, "master, tag: v1, origin/HEAD");
        assert_eq!(
            summary(&reference_labels(&revision.refs, revision.head, &references)),
            [(LabelKind::Current, "master  ↓3 ↑1".to_owned()), (LabelKind::Tag, "v1".to_owned())]
        );
    }

    #[test]
    fn upstream_ahead_of_head_shows_how_far_behind_the_branch_is() {
        let references = references();
        let labels = reference_labels("feature, origin/master", false, &references);
        assert_eq!(
            summary(&labels),
            [(LabelKind::Branch, "feature  ↓2".to_owned()), (LabelKind::Remote, "origin/master  ↓3".to_owned())]
        );
    }

    #[test]
    fn detached_head_is_the_current_label() {
        let mut fields = "\0a\0a@example.com\02026-01-01\0HEAD, origin/master\0Subject".split('\0');
        let revision = next_revision("1", &mut fields).unwrap();
        assert!(revision.head);
        let detached: Vec<Reference> = references().into_iter().map(|reference| Reference { current: false, ..reference }).collect();
        let labels = reference_labels(&revision.refs, revision.head, &detached);
        assert_eq!(summary(&labels), [(LabelKind::Current, "HEAD".to_owned()), (LabelKind::Remote, "origin/master".to_owned())]);
        let mut fields = "\0a\0a@example.com\02026-01-01\0HEADS-UP\0Subject".split('\0');
        assert!(!next_revision("1", &mut fields).unwrap().head);
    }
}

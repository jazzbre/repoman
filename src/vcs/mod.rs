mod git;
pub mod branches;
pub mod cleanup;
pub mod history;
pub mod revisions;
pub mod stashes;
pub mod tags;
pub mod remotes;
pub mod blame;
pub mod worktrees;
pub mod bisect;
pub mod lfs;
pub mod media;
pub mod rebase;
pub mod submodules;
pub mod info;
mod process;
pub use process::activity_report;
mod svn;

pub use git::open_merge_tool;
pub use git::conflict_side_name;
pub use git::UntrustedFolder;

pub fn compile_search(text: &str, regex: bool) -> Result<Option<regex::Regex>, String> {
    if text.is_empty() {
        return Ok(None);
    }
    let pattern = if regex {
        text.to_owned()
    }
    else {
        regex::escape(text)
    };
    regex::RegexBuilder::new(&pattern)
        .case_insensitive(true)
        .size_limit(1 << 20)
        .build()
        .map(Some)
        .map_err(|error| format!("Invalid search pattern. {error}"))
}
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

pub const PREVIEW_LIMIT: usize = 256 * 1024;
pub const NO_DIFFERENCES: &str = "No text differences.";
pub type Outcome<T> = Result<T, String>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CommitSource {
    Index,
    Selection,
}

#[derive(Clone, Copy)]
pub struct ProviderFeatures {
    pub commit_source: CommitSource,
    pub toolbar_actions: &'static [Action],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProviderKind {
    Git,
    Svn,
}

impl ProviderKind {
    pub fn checkout_label(self) -> &'static str {
        match self {
            Self::Git => "Clone",
            Self::Svn => "Check out",
        }
    }

    pub fn checkout_progress(self) -> &'static str {
        match self {
            Self::Git => "Cloning",
            Self::Svn => "Checking out",
        }
    }

    pub fn provider(self) -> &'static dyn Provider {
        match self {
            Self::Git => &git::Git,
            Self::Svn => &svn::Subversion,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Git => "Git",
            Self::Svn => "SVN",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckoutDepth {
    Full,
    Commits(u32),
    Tree(&'static str),
}

pub const SVN_DEPTHS: [(&str, &str); 4] = [("Full", "infinity"), ("Immediate children", "immediates"), ("Files only", "files"), ("Empty", "empty")];

impl CheckoutDepth {
    fn parse(kind: ProviderKind, text: &str) -> Result<Self, &'static str> {
        let text = text.trim();
        match kind {
            ProviderKind::Git if text.is_empty() => Ok(Self::Full),
            ProviderKind::Git => match text.parse::<u32>() {
                Ok(commits) if commits > 0 => Ok(Self::Commits(commits)),
                _ => Err("Enter the history depth as a whole number of commits, or leave it empty for the full history."),
            },
            ProviderKind::Svn => match SVN_DEPTHS.iter().find(|(label, _)| *label == text) {
                Some((_, "infinity")) => Ok(Self::Full),
                Some((_, depth)) => Ok(Self::Tree(depth)),
                None => Err("Choose a checkout depth."),
            },
        }
    }

    fn arguments(&self) -> Vec<String> {
        match self {
            Self::Full => Vec::new(),
            Self::Commits(commits) => vec!["--depth".into(), commits.to_string(), "--no-single-branch".into()],
            Self::Tree(depth) => vec!["--depth".into(), (*depth).into()],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckoutDefaults {
    pub kind: ProviderKind,
    pub commits: Option<u32>,
    pub svn_depth: usize,
    pub parent: PathBuf,
}

impl CheckoutDefaults {
    pub fn new(parent: PathBuf) -> Self {
        Self { kind: ProviderKind::Git, commits: None, svn_depth: 0, parent }
    }

    pub fn remember(&mut self, checkout: &RemoteCheckout) {
        self.kind = checkout.kind;
        if let Some(parent) = checkout.destination.parent() {
            self.parent = parent.to_path_buf();
        }
        match (checkout.kind, checkout.depth) {
            (ProviderKind::Git, CheckoutDepth::Commits(commits)) => self.commits = Some(commits),
            (ProviderKind::Git, _) => self.commits = None,
            (ProviderKind::Svn, CheckoutDepth::Tree(depth)) => {
                self.svn_depth = SVN_DEPTHS.iter().position(|(_, argument)| *argument == depth).unwrap_or(0);
            }
            (ProviderKind::Svn, _) => self.svn_depth = 0,
        }
    }

    pub fn provider_index(&self) -> usize {
        RemoteCheckout::PROVIDERS.iter().position(|kind| *kind == self.kind).unwrap_or(0)
    }

    pub fn git_depth_text(&self) -> String {
        self.commits.map(|commits| commits.to_string()).unwrap_or_default()
    }
}

pub struct RemoteCheckout {
    pub kind: ProviderKind,
    pub url: String,
    pub destination: PathBuf,
    pub depth: CheckoutDepth,
}

impl RemoteCheckout {
    pub const PROVIDERS: [ProviderKind; 2] = [ProviderKind::Git, ProviderKind::Svn];

    pub fn suggested_folder(url: &str) -> String {
        submodules::suggested_path(url.split(['?', '#']).next().unwrap_or_default())
    }

    pub fn from_fields(kind: ProviderKind, url: &str, parent: &str, name: &str, depth: &str) -> Result<Self, &'static str> {
        let url = url.trim();
        let parent = Path::new(parent.trim().trim_matches('"'));
        let name = name.trim();
        if url.is_empty() || url.starts_with('-') {
            return Err("Enter the repository URL.");
        }
        if !parent.is_absolute() {
            return Err("Choose an absolute path for the parent folder.");
        }
        if name.is_empty() || name.ends_with('.') || name.chars().any(|character| {
            character.is_control() || r#"<>:"/\|?*"#.contains(character)
        }) {
            return Err("Enter a new folder name without a path or a trailing period.");
        }
        Ok(Self { kind, url: url.into(), destination: parent.join(name), depth: CheckoutDepth::parse(kind, depth)? })
    }

    pub fn run(&self, keys: &[PathBuf]) -> Outcome<Repository> {
        let parent = self.destination.parent().ok_or("Choose a parent folder.")?;
        let name = self.destination.file_name().ok_or("Enter a folder name.")?;
        let parent = dunce::canonicalize(parent)
            .map_err(|error| format!("Could not open {}. {error}", parent.display()))?;
        let destination = parent.join(name);
        fs::create_dir(&destination).map_err(|error| match error.kind() {
            std::io::ErrorKind::AlreadyExists => format!("{} already exists. Choose a new folder name.", destination.display()),
            _ => format!("Could not create {}. {error}", destination.display()),
        })?;
        if let Err(error) = self.kind.provider().checkout(&self.url, &destination, keys, &self.depth.arguments()) {
            let _ = fs::remove_dir(&destination);
            return Err(if destination.exists() {
                format!("Kept the unfinished download in {}. {error}", destination.display())
            }
            else {
                error
            });
        }
        Ok(Repository { kind: self.kind, root: destination })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repository {
    pub root: PathBuf,
    pub kind: ProviderKind,
}

impl Repository {
    pub fn local_changes(&self, keys: &[PathBuf]) -> Outcome<LocalChanges> {
        self.kind.provider().status(self, keys, false).map(|status| status.local_changes())
    }

    pub fn detect_folders(folders: &[PathBuf], confirm: impl Fn(String, &'static str) -> Outcome<bool>) -> (Vec<Self>, Vec<String>) {
        let mut repositories = Vec::new();
        let mut errors = Vec::new();
        for folder in folders {
            match Self::detect(folder, &confirm) {
                Ok(Some(repository)) => repositories.push(repository),
                Ok(None) => {}
                Err(error) => errors.push(format!("Could not open {}. {error}", folder.display())),
            }
        }
        (repositories, errors)
    }

    fn detect(directory: &Path, confirm: &impl Fn(String, &'static str) -> Outcome<bool>) -> Outcome<Option<Self>> {
        let directory = dunce::canonicalize(directory).map_err(|error| error.to_string())?;
        if !directory.is_dir() {
            return Err("Choose a folder inside a Git repository or an SVN working copy.".into());
        }
        let ceilings: Vec<PathBuf> = std::env::var_os("GIT_CEILING_DIRECTORIES").map_or_else(Vec::new, |folders| std::env::split_paths(&folders).collect());
        for root in directory.ancestors().take_while(|&folder| folder == directory || !ceilings.iter().any(|ceiling| ceiling == folder)) {
            for kind in [ProviderKind::Git, ProviderKind::Svn] {
                if root.join(kind.provider().marker()).exists() {
                    let root = match kind.provider().working_root(root) {
                        Ok(path) => path,
                        Err(error) if kind == ProviderKind::Git => {
                            let Some(folder) = UntrustedFolder::detect(root, &error) else {
                                return Err(error);
                            };
                            if !confirm(folder.question(), "Trust folder")? {
                                return Ok(None);
                            }
                            folder.trust(root)?;
                            kind.provider().working_root(root)?
                        }
                        Err(error) => return Err(error),
                    };
                    return Ok(Some(Self { root, kind }));
                }
            }
        }
        if directory.join("HEAD").is_file() && directory.join("objects").is_dir() {
            return Err("This is a bare Git repository without files to work on. Clone it with Add from URL.".into());
        }
        let question = format!(
            "{} is not inside a Git repository or an SVN working copy. Create a Git repository there?\n\nThis runs: git init",
            directory.display()
        );
        if !confirm(question, "Create repository")? {
            return Ok(None);
        }
        Ok(Some(Self { root: git::create_repository(&directory)?, kind: ProviderKind::Git }))
    }

    pub fn name(&self) -> String {
        self.root
            .file_name()
            .unwrap_or(self.root.as_os_str())
            .to_string_lossy()
            .into_owned()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Area {
    Staged,
    Working,
    Untracked,
    Ignored,
    Versioned,
    Missing,
    Blocked,
}

impl Area {
    pub fn label(self) -> &'static str {
        match self {
            Self::Staged => "Staged",
            Self::Working => "Unstaged",
            Self::Untracked => "Untracked",
            Self::Ignored => "Ignored",
            Self::Versioned => "Versioned",
            Self::Missing => "Missing",
            Self::Blocked => "Attention",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    pub directory: bool,
    pub previous_path: Option<String>,
    pub status: String,
    pub area: Area,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SequenceKind {
    Merge,
    Rebase,
    CherryPick,
    Revert,
}

impl SequenceKind {
    pub fn command_name(self) -> &'static str {
        match self {
            Self::Merge => "merge",
            Self::Rebase => "rebase",
            Self::CherryPick => "cherry-pick",
            Self::Revert => "revert",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InProgress {
    pub kind: SequenceKind,
    pub description: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    Mine,
    Theirs,
    Resolved,
    KeepFile,
    DeleteFile,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SequenceStep {
    Continue,
    Skip,
    Abort,
    DiscardAndAbort,
}

const CHANGED_SINCE_START: &str = "Changed since it started:";

pub fn abort_blocked_error(error: &str, paths: &[String]) -> String {
    format!("{error}\n{CHANGED_SINCE_START}\n{}", paths.join("\n"))
}

pub fn abort_blocked_by(error: &str) -> Option<Vec<String>> {
    let (_, listing) = error.split_once(CHANGED_SINCE_START)?;
    let paths: Vec<String> = listing.lines().filter(|line| !line.is_empty()).map(str::to_owned).collect();
    (!paths.is_empty()).then_some(paths)
}

#[test]
fn abort_blockers_survive_the_error_text() {
    let error = abort_blocked_error("fatal: Could not reset index file to revision 'HEAD'.", &["a.h".into(), "dir/b.h".into()]);
    assert_eq!(abort_blocked_by(&error), Some(vec!["a.h".to_owned(), "dir/b.h".to_owned()]));
    assert_eq!(abort_blocked_by("fatal: other"), None);
}

pub const CONFLICT_STATUSES: [&str; 8] = [
    "Conflict",
    "Tree conflict",
    "Both added",
    "Both deleted",
    "Added by us",
    "Added by them",
    "Deleted by us",
    "Deleted by them",
];

pub fn has_conflict_markers(path: &Path) -> bool {
    let Ok(bytes) = fs::read(path) else {
        return false;
    };
    let text = String::from_utf8_lossy(&bytes);
    let mut started = false;
    for line in text.lines() {
        if line.starts_with("<<<<<<< ") {
            started = true;
        }
        else if started && line.starts_with(">>>>>>> ") {
            return true;
        }
    }
    false
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LocalChanges {
    Clean,
    OnlyUntracked,
    Modified,
}

#[derive(Default, PartialEq, Eq)]
pub struct Snapshot {
    pub in_progress: Option<InProgress>,
    pub lfs: lfs::Availability,
    pub includes_ignored: bool,
    pub reference: String,
    pub changes: Vec<Change>,
    pub groups: [Vec<usize>; 2],
}

impl Snapshot {
    pub fn local_changes(&self) -> LocalChanges {
        self.changes
            .iter()
            .map(|change| match change.area {
                Area::Ignored => LocalChanges::Clean,
                Area::Untracked => LocalChanges::OnlyUntracked,
                _ => LocalChanges::Modified,
            })
            .max()
            .unwrap_or(LocalChanges::Clean)
    }

    pub fn new(reference: String, changes: Vec<Change>, includes_ignored: bool) -> Self {
        let mut groups = [Vec::new(), Vec::new()];
        for (index, change) in changes.iter().enumerate() {
            groups[usize::from(change.area == Area::Staged)].push(index);
        }
        Self {
            in_progress: None,
            lfs: lfs::Availability::Unused,
            includes_ignored,
            reference,
            changes,
            groups,
        }
    }

    pub fn has_commits(&self) -> bool {
        !self.reference.starts_with("No commits yet on ")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Stage,
    Unstage,
    Add,
    MarkDeleted,
    Commit,
    Amend,
    Fetch,
    Update,
    Ignore(IgnoreRule),
    Discard,
    Revert,
    ResetAll,
    Resolve(Resolution),
    Sequence(SequenceStep),
    Branch(branches::BranchAction),
    Submodule(submodules::SubmoduleAction),
    Revision(revisions::RevisionAction),
    Stash(stashes::StashAction),
    Tag(tags::TagAction),
    Remote(remotes::RemoteAction),
    Worktree(worktrees::WorktreeAction),
    Bisect(bisect::BisectMark),
    Lfs(lfs::LfsAction),
    DownloadLfs,
    ExternalDiff,
    ApplyPatch,
    CleanUp,
    DeleteFromDisk,
}

impl Action {
    pub fn progress(self) -> &'static str {
        match self {
            Self::Stage => "Staging",
            Self::Unstage => "Unstaging",
            Self::Add => "Scheduling additions",
            Self::MarkDeleted => "Scheduling deletions",
            Self::Commit => "Committing",
            Self::Amend => "Amending the last commit",
            Self::Fetch => "Fetching",
            Self::Update => "Updating working copy",
            Self::Ignore(IgnoreRule::StopTracking) => "Untracking and ignoring file",
            Self::Ignore(_) => "Ignoring",
            Self::Discard => "Discarding unstaged changes",
            Self::Revert => "Reverting changes",
            Self::ResetAll => "Resetting all changes",
            Self::Resolve(_) => "Resolving conflicts",
            Self::Sequence(SequenceStep::Continue) => "Continuing",
            Self::Sequence(SequenceStep::Skip) => "Skipping commit",
            Self::Sequence(SequenceStep::Abort) => "Aborting",
            Self::Sequence(SequenceStep::DiscardAndAbort) => "Discarding later changes and aborting",
            Self::Branch(action) => action.progress(),
            Self::Submodule(action) => action.progress(),
            Self::Revision(action) => action.progress(),
            Self::Stash(action) => action.progress(),
            Self::Tag(action) => action.progress(),
            Self::Remote(action) => action.progress(),
            Self::Worktree(action) => action.progress(),
            Self::Bisect(mark) => mark.progress(),
            Self::Lfs(action) => action.progress(),
            Self::DownloadLfs => "Downloading LFS content",
            Self::ExternalDiff => "Opening the external diff",
            Self::CleanUp => "Cleaning up",
            Self::ApplyPatch => "Applying patch",
            Self::DeleteFromDisk => "Moving files to the Recycle Bin",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiffOptions {
    pub ignore_whitespace: bool,
}

impl DiffOptions {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    fn arguments(self, kind: ProviderKind) -> &'static [&'static str] {
        match (self.ignore_whitespace, kind) {
            (false, _) => &[],
            (true, ProviderKind::Git) => &["--ignore-all-space"],
            (true, ProviderKind::Svn) => &["--extensions", "--ignore-all-space"],
        }
    }
}

pub trait Provider: Sync + history::RevisionReader {
    fn checkout(&self, url: &str, destination: &Path, keys: &[PathBuf], depth: &[String]) -> Outcome<()>;
    fn features(&self) -> ProviderFeatures;
    fn marker(&self) -> &'static str;
    fn working_root(&self, directory: &Path) -> Outcome<PathBuf>;
    fn status(&self, repository: &Repository, keys: &[PathBuf], include_ignored: bool) -> Outcome<Snapshot>;
    fn diff(&self, repository: &Repository, keys: &[PathBuf], change: &Change, options: DiffOptions) -> Outcome<String>;
    fn apply(
        &self,
        repository: &Repository,
        keys: &[PathBuf],
        action: Action,
        changes: &[Change],
        message: &str,
        temporary_directory: &Path,
    ) -> Outcome<String>;
    fn apply_patch(
        &self,
        repository: &Repository,
        keys: &[PathBuf],
        action: Action,
        patch: &[u8],
        temporary_directory: &Path,
    ) -> Outcome<String>;
    fn create_patch(&self, repository: &Repository, keys: &[PathBuf], source: PatchSource) -> Outcome<Vec<u8>>;
}

#[derive(Clone, Copy)]
pub enum PatchSource<'a> {
    Changes(&'a [Change]),
    Revisions(&'a [String]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IgnoreRule {
    File,
    Extension,
    Folder,
    StopTracking,
}

pub struct IgnoreEntry {
    pub directory: String,
    pub name: String,
}

impl IgnoreRule {
    pub fn entry(self, path: &str) -> Outcome<IgnoreEntry> {
        let path = Path::new(path);
        let parent = path.parent().unwrap_or(Path::new(""));
        let (directory, name) = match self {
            Self::File | Self::StopTracking => (parent, path.file_name()),
            Self::Extension => (parent, path.extension()),
            Self::Folder => (parent.parent().unwrap_or(Path::new("")), parent.file_name()),
        };
        let name = name.and_then(|name| name.to_str()).filter(|name| !name.is_empty()).ok_or("There is nothing to ignore for this path.")?;
        if name.contains(['\n', '\r']) {
            return Err("This name cannot be written to an ignore list.".into());
        }
        let directory = directory.to_str().ok_or("Invalid folder name.")?.replace('\\', "/");
        Ok(IgnoreEntry { directory, name: name.to_owned() })
    }
}

pub fn can_save_as_patch(kind: ProviderKind, area: Area) -> bool {
    match kind {
        ProviderKind::Git => matches!(area, Area::Staged | Area::Working | Area::Untracked),
        ProviderKind::Svn => area == Area::Versioned,
    }
}

pub fn patch_paths(patch: &[u8]) -> Vec<String> {
    fn clean(header: &str) -> &str {
        let path = header.split('\t').next().unwrap_or(header).trim_end();
        path.strip_prefix("a/").or_else(|| path.strip_prefix("b/")).unwrap_or(path)
    }
    let text = String::from_utf8_lossy(patch);
    let mut paths: Vec<String> = Vec::new();
    let mut previous_line = "";
    for line in text.lines() {
        let path = if let Some(header) = line.strip_prefix("diff --git ") {
            header.rsplit_once(" b/").map(|(_, path)| path)
        }
        else if let (Some(new), Some(old)) = (line.strip_prefix("+++ "), previous_line.strip_prefix("--- ")) {
            Some(if clean(new) == "/dev/null" { clean(old) } else { clean(new) })
        }
        else {
            None
        };
        if let Some(path) = path.filter(|path| !path.is_empty() && *path != "/dev/null") {
            if !paths.iter().any(|known| known == path) {
                paths.push(path.to_owned());
            }
        }
        previous_line = line;
    }
    paths
}

fn checked_root(output: Vec<u8>) -> Outcome<PathBuf> {
    let path = std::str::from_utf8(&output)
        .map_err(|error| error.to_string())?
        .trim_end_matches(['\r', '\n']);
    dunce::canonicalize(path).map_err(|error| error.to_string())
}

fn new_file_preview(root: &Path, change: &Change) -> Outcome<String> {
    let path = root.join(&change.path);
    let metadata = fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
    if metadata.is_symlink() {
        return fs::read_link(path)
            .map(|target| format!("Symbolic link to {}", target.display()))
            .map_err(|error| error.to_string());
    }
    if metadata.is_dir() {
        return Ok("Directory".into());
    }
    if !metadata.is_file() {
        return Ok("No file preview available.".into());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(PREVIEW_LIMIT as u64 + 1).read_to_end(&mut bytes))
        .map_err(|error| error.to_string())?;
    if bytes.contains(&0) {
        return Ok(format!("Binary file ({} bytes)", metadata.len()));
    }
    let contents = String::from_utf8_lossy(&bytes[..bytes.len().min(PREVIEW_LIMIT)]);
    let mut preview = format!("+++ {}\n", change.path);
    for line in contents.lines() {
        preview.push('+');
        preview.push_str(line);
        preview.push('\n');
    }
    if bytes.len() > PREVIEW_LIMIT {
        preview.push_str("\n[Preview truncated]");
    }
    Ok(preview)
}

#[cfg(test)]
mod checkout_tests {
    use super::*;

    #[test]
    fn checkout_suggests_a_name_and_requires_a_single_destination_folder() {
        let url = "ssh://example.org/group/project.git/?branch=main";
        assert_eq!(RemoteCheckout::suggested_folder(url), "project");
        let parent = std::env::current_dir().unwrap();
        let checkout = |url, name| RemoteCheckout::from_fields(ProviderKind::Git, url, parent.to_str().unwrap(), name, "");
        assert_eq!(checkout(url, "project").unwrap().destination, parent.join("project"));
        assert!(checkout("--help", "project").is_err());
        for invalid in ["", ".", "..", "sub/path", r"sub\path", "project."] {
            assert!(checkout(url, invalid).is_err());
        }
    }

    #[test]
    fn checkout_defaults_keep_the_last_choices_for_each_provider() {
        let parent = std::env::current_dir().unwrap();
        let mut defaults = CheckoutDefaults::new(PathBuf::from("home"));
        let checkout = |kind, depth| RemoteCheckout::from_fields(kind, "https://example.org/a", parent.to_str().unwrap(), "a", depth).unwrap();
        defaults.remember(&checkout(ProviderKind::Git, "5"));
        defaults.remember(&checkout(ProviderKind::Svn, "Files only"));
        assert_eq!(defaults, CheckoutDefaults { kind: ProviderKind::Svn, commits: Some(5), svn_depth: 2, parent: parent.clone() });
        assert_eq!((defaults.provider_index(), defaults.git_depth_text()), (1, "5".to_owned()));
        defaults.remember(&checkout(ProviderKind::Git, ""));
        assert_eq!((defaults.kind, defaults.commits, defaults.svn_depth), (ProviderKind::Git, None, 2));
    }

    #[test]
    fn depth_is_a_commit_count_for_git_and_a_tree_depth_for_svn() {
        let parse = CheckoutDepth::parse;
        assert_eq!(parse(ProviderKind::Git, " "), Ok(CheckoutDepth::Full));
        assert_eq!(parse(ProviderKind::Git, "25"), Ok(CheckoutDepth::Commits(25)));
        for invalid in ["0", "-1", "1.5", "many"] {
            assert!(parse(ProviderKind::Git, invalid).is_err(), "{invalid}");
        }
        assert_eq!(parse(ProviderKind::Svn, "Full"), Ok(CheckoutDepth::Full));
        assert_eq!(parse(ProviderKind::Svn, "Files only"), Ok(CheckoutDepth::Tree("files")));
        assert!(parse(ProviderKind::Svn, "25").is_err());
        assert_eq!(CheckoutDepth::Commits(3).arguments(), ["--depth", "3", "--no-single-branch"]);
        assert_eq!(CheckoutDepth::Tree("empty").arguments(), ["--depth", "empty"]);
        assert!(CheckoutDepth::Full.arguments().is_empty());
    }

    #[test]
    fn shallow_clone_keeps_the_requested_commits_and_every_branch() {
        let root = std::env::current_dir().unwrap().join(".temp").join("shallow-clone");
        let _ = std::fs::remove_dir_all(&root);
        let source = root.join("source");
        std::fs::create_dir_all(&source).unwrap();
        use super::process::run_git as git;
        git(&source, &["init", "-q", "-b", "main"]);
        for message in ["one", "two", "three"] {
            git(&source, &["-c", "user.name=Test", "-c", "user.email=test@example.com", "commit", "-q", "--allow-empty", "-m", message]);
        }
        git(&source, &["switch", "-q", "--orphan", "side"]);
        git(&source, &["-c", "user.name=Test", "-c", "user.email=test@example.com", "commit", "-q", "--allow-empty", "-m", "side"]);
        git(&source, &["switch", "-q", "main"]);
        let url = format!("file:///{}", source.to_string_lossy().replace('\\', "/").trim_start_matches('/'));
        let checkout = RemoteCheckout::from_fields(ProviderKind::Git, &url, root.to_str().unwrap(), "copy", "2").unwrap();
        let repository = checkout.run(&[]).unwrap();
        assert_eq!(git(&repository.root, &["rev-list", "--count", "HEAD"]), "2");
        assert_eq!(git(&repository.root, &["rev-parse", "--is-shallow-repository"]), "true");
        assert!(git(&repository.root, &["branch", "-r"]).contains("origin/side"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_failed_clone_keeps_only_what_was_downloaded() {
        let root = std::env::current_dir().unwrap().join(".temp").join("failed-clone");
        let _ = std::fs::remove_dir_all(&root);
        let source = root.join("source");
        std::fs::create_dir_all(&source).unwrap();
        use super::process::run_git as git;
        git(&source, &["init", "-q", "-b", "main"]);
        git(&source, &["update-index", "--add", "--cacheinfo", "100644,1111111111111111111111111111111111111111,lost.txt"]);
        let tree = git(&source, &["write-tree", "--missing-ok"]);
        let commit = git(&source, &["-c", "user.name=Test", "-c", "user.email=test@example.com", "commit-tree", "-m", "lost file", &tree]);
        git(&source, &["update-ref", "refs/heads/main", &commit]);
        let clone = |kind, url: &str, depth| {
            RemoteCheckout::from_fields(kind, url, root.to_str().unwrap(), "copy", depth).unwrap().run(&[]).unwrap_err()
        };
        let absent = format!("file:///{}/absent", root.to_string_lossy().replace('\\', "/").trim_start_matches('/'));
        for (kind, depth) in [(ProviderKind::Git, ""), (ProviderKind::Svn, "Full")] {
            let error = clone(kind, &absent, depth);
            assert!(error.contains("absent") && !error.contains("Kept"), "{error}");
            assert!(!root.join("copy").exists());
        }
        let source = source.to_str().unwrap();
        let error = clone(ProviderKind::Git, source, "");
        assert!(error.starts_with("Kept the unfinished download in ") && error.contains("lost.txt"), "{error}");
        assert_eq!(git(&root.join("copy"), &["rev-parse", "HEAD"]), commit);
        std::fs::write(root.join("copy").join("mine.txt"), "mine").unwrap();
        assert!(clone(ProviderKind::Git, source, "").contains("already exists"));
        assert_eq!(std::fs::read_to_string(root.join("copy").join("mine.txt")).unwrap(), "mine");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn cloning_checks_out_files_with_long_paths() {
        let root = std::env::current_dir().unwrap().join(".temp").join("long-paths");
        let _ = std::fs::remove_dir_all(&root);
        let source = root.join("source");
        let long_path = format!("{}/mesh.txt", ["a_folder_name_of_thirty_letters"; 7].join("/"));
        use super::process::run_git as git;
        std::fs::create_dir_all(source.join(&long_path).parent().unwrap()).unwrap();
        std::fs::write(source.join(&long_path), "first\n").unwrap();
        git(&source, &["init", "-q", "-b", "main"]);
        git(&source, &["config", "core.longpaths", "true"]);
        git(&source, &["add", "."]);
        git(&source, &["-c", "user.name=Test", "-c", "user.email=test@example.com", "commit", "-q", "-m", "first"]);
        let checkout = RemoteCheckout::from_fields(ProviderKind::Git, source.to_str().unwrap(), root.to_str().unwrap(), "copy", "").unwrap();
        let repository = checkout.run(&[]).unwrap();
        let cloned_file = repository.root.join(&long_path);
        assert!(cloned_file.as_os_str().len() > 260);
        assert_eq!(git(&repository.root, &["status", "--porcelain"]), "");
        if cfg!(windows) {
            assert_eq!(git(&repository.root, &["config", "--local", "core.longpaths"]), "true");
            git(&repository.root, &["config", "--local", "--unset", "core.longpaths"]);
        }
        assert_eq!(repository.local_changes(&[]), Ok(LocalChanges::Clean));
        std::fs::write(&cloned_file, "second\n").unwrap();
        assert_eq!(repository.local_changes(&[]), Ok(LocalChanges::Modified));
        std::fs::remove_dir_all(&root).unwrap();
    }
}

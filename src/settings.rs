use crate::vcs::branches::BranchOptions;
use crate::vcs::history::HistoryOptions;
use crate::vcs::{DiffOptions, Repository};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub enum KeyScope {
    Global,
    Workspace(String),
    Repository(PathBuf),
}

pub fn parse_keys(text: &str) -> Vec<PathBuf> {
    text.lines().map(str::trim).filter(|line| !line.is_empty()).map(PathBuf::from).collect()
}

mod key_permissions;

pub fn validate_keys(keys: &[PathBuf], confirm: impl FnOnce(String) -> Result<bool, String>) -> Result<(), String> {
    for key in keys {
        if !key.is_absolute() || !key.is_file() {
            return Err(format!("Choose an existing SSH key file with an absolute path. {}", key.display()));
        }
    }
    key_permissions::check(keys, confirm)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Workspace {
    pub name: String,
    #[serde(default)]
    pub repositories: Vec<Repository>,
    #[serde(default, skip_serializing)]
    pub active_repository: Option<PathBuf>,
    #[serde(default)]
    pub ssh_keys: Vec<PathBuf>,
}

#[derive(Default)]
pub struct WorkspaceChange {
    pub selection: bool,
    pub membership: bool,
}

impl Workspace {
    pub fn add_repositories(&mut self, repositories: Vec<Repository>) -> WorkspaceChange {
        let Some(last) = repositories.last() else {
            return WorkspaceChange::default();
        };
        let selection = self.active_repository.as_ref() != Some(&last.root);
        self.active_repository = Some(last.root.clone());
        let count = self.repositories.len();
        for repository in repositories {
            if !self.repositories.iter().any(|entry| entry.root == repository.root) {
                self.repositories.push(repository);
            }
        }
        WorkspaceChange { selection, membership: count != self.repositories.len() }
    }

    pub fn remove_repository(&mut self, root: &Path) {
        self.repositories.retain(|entry| entry.root != root);
        if self.active_repository.as_deref() == Some(root) {
            self.active_repository = self.repositories.first().map(|entry| entry.root.clone());
        }
    }

    pub fn new(name: String) -> Self {
        Self { name, repositories: Vec::new(), active_repository: None, ssh_keys: Vec::new() }
    }

    pub fn active(&self) -> Option<&Repository> {
        self.repositories.iter().find(|repository| Some(&repository.root) == self.active_repository.as_ref())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColorScheme {
    Light,
    Repo,
    #[default]
    #[serde(other)]
    Dark,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FontChoice {
    #[serde(default)]
    pub family: String,
    #[serde(default = "default_font_size")]
    pub points: u16,
}

const fn default_font_size() -> u16 {
    9
}

impl FontChoice {
    pub const MIN_POINTS: u16 = 7;
    pub const MAX_INTERFACE_POINTS: u16 = 18;
    pub const MAX_DIFF_POINTS: u16 = 36;
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub scheme: ColorScheme,
    pub interface_font: FontChoice,
    pub diff_font: FontChoice,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            scheme: ColorScheme::Dark,
            interface_font: FontChoice { family: "Segoe UI".into(), points: 9 },
            diff_font: FontChoice { family: "Consolas".into(), points: 9 },
        }
    }
}

impl Appearance {
    fn normalize(&mut self) {
        let defaults = Self::default();
        for (font, fallback, largest) in [
            (&mut self.interface_font, defaults.interface_font, FontChoice::MAX_INTERFACE_POINTS),
            (&mut self.diff_font, defaults.diff_font, FontChoice::MAX_DIFF_POINTS),
        ] {
            if font.family.trim().is_empty()
                || font.family.encode_utf16().count() > 31
                || font.family.chars().any(char::is_control)
            {
                font.family = fallback.family;
            }
            font.points = font.points.clamp(FontChoice::MIN_POINTS, largest);
        }
    }

    fn is_default(&self) -> bool {
        self == &Self::default()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileSort {
    Filename,
    Status,
    Extension,
    #[default]
    #[serde(other)]
    Path,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileListOptions {
    pub tree: bool,
    pub hide_untracked: bool,
    pub show_ignored: bool,
    pub sort: FileSort,
    pub descending: bool,
    pub regex_filter: bool,
}

impl FileListOptions {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PullOptions {
    pub rebase: bool,
    pub autostash: bool,
}

impl Default for PullOptions {
    fn default() -> Self {
        Self { rebase: true, autostash: false }
    }
}

impl PullOptions {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

pub const RECENT_SEARCH_LIMIT: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchBox {
    References,
    Files,
    History,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentSearch {
    pub text: String,
    #[serde(default)]
    pub regex: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Searches {
    pub reference_regex: bool,
    pub references: Vec<RecentSearch>,
    pub files: Vec<RecentSearch>,
    pub history: Vec<RecentSearch>,
}

impl Searches {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn recent(&self, search: SearchBox) -> &[RecentSearch] {
        match search {
            SearchBox::References => &self.references,
            SearchBox::Files => &self.files,
            SearchBox::History => &self.history,
        }
    }

    pub fn remember(&mut self, search: SearchBox, text: &str, regex: bool) -> bool {
        let recent = match search {
            SearchBox::References => &mut self.references,
            SearchBox::Files => &mut self.files,
            SearchBox::History => &mut self.history,
        };
        if text.is_empty() || recent.first().is_some_and(|newest| newest.text == text && newest.regex == regex) {
            return false;
        }
        let lowercase = text.to_lowercase();
        recent.retain(|entry| entry.text.to_lowercase() != lowercase);
        recent.insert(0, RecentSearch { text: text.to_owned(), regex });
        recent.truncate(RECENT_SEARCH_LIMIT);
        true
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CommitOptions {
    pub push_after_commit: bool,
    pub single_message_box: bool,
}

impl CommitOptions {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default, skip_serializing_if = "CommitOptions::is_default")]
    pub commit: CommitOptions,
    #[serde(default, skip_serializing_if = "Searches::is_default")]
    pub searches: Searches,
    #[serde(default, skip_serializing_if = "FileListOptions::is_default")]
    pub file_list: FileListOptions,
    #[serde(default, skip_serializing_if = "PullOptions::is_default")]
    pub pull: PullOptions,
    #[serde(default, skip_serializing_if = "BranchOptions::is_default")]
    pub branch: BranchOptions,
    #[serde(default, skip_serializing_if = "HistoryOptions::is_default")]
    pub history: HistoryOptions,
    #[serde(default, skip_serializing_if = "DiffOptions::is_default")]
    pub diff: DiffOptions,
    #[serde(default, skip_serializing_if = "Appearance::is_default")]
    pub appearance: Appearance,
    pub workspaces: Vec<Workspace>,
    #[serde(default, skip_serializing)]
    pub active_workspace: usize,
    #[serde(default)]
    pub ssh_keys: Vec<PathBuf>,
    #[serde(default)]
    pub repository_ssh_keys: BTreeMap<PathBuf, Vec<PathBuf>>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            appearance: Appearance::default(),
            file_list: FileListOptions::default(),
            pull: PullOptions::default(),
            branch: BranchOptions::default(),
            history: HistoryOptions::default(),
            diff: DiffOptions::default(),
            searches: Searches::default(),
            commit: CommitOptions::default(),
            workspaces: vec![Workspace::new("Personal".into())],
            active_workspace: 0,
            ssh_keys: Vec::new(),
            repository_ssh_keys: BTreeMap::new(),
        }
    }
}

impl Settings {
    pub fn edit_workspace(&mut self, original: Option<&str>, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Enter a workspace name.".into());
        }
        if self
            .workspaces
            .iter()
            .any(|workspace| Some(workspace.name.as_str()) != original && workspace.name.eq_ignore_ascii_case(name))
        {
            return Err(format!("A workspace named “{name}” already exists."));
        }
        if let Some(original) = original {
            let workspace = self
                .workspaces
                .iter_mut()
                .find(|workspace| workspace.name == original)
                .ok_or("The workspace no longer exists.")?;
            workspace.name = name.to_owned();
        }
        else {
            self.active_workspace = self.workspaces.len();
            self.workspaces.push(Workspace::new(name.to_owned()));
        }
        Ok(())
    }

    pub fn remove_workspace(&mut self, name: &str) -> bool {
        let Some(index) = self.workspaces.iter().position(|workspace| workspace.name == name) else {
            return false;
        };
        if self.workspaces.len() == 1 {
            return false;
        }
        self.workspaces.remove(index);
        if self.active_workspace > index || self.active_workspace == self.workspaces.len() {
            self.active_workspace -= 1;
        }
        true
    }

    pub fn workspace(&self) -> &Workspace {
        &self.workspaces[self.active_workspace]
    }

    pub fn workspace_mut(&mut self) -> &mut Workspace {
        &mut self.workspaces[self.active_workspace]
    }

    pub fn key_editor(&self, scope: &KeyScope) -> Option<(String, String, &[PathBuf])> {
        let workspace = self.workspace();
        let (title, hint, keys): (String, String, &[PathBuf]) = match scope {
            KeyScope::Global => {
                ("Global SSH keys".into(), "Leave empty to use your SSH client's configuration.".into(), &self.ssh_keys)
            }
            KeyScope::Workspace(name) => {
                let target = self.workspaces.iter().find(|workspace| &workspace.name == name)?;
                (
                    format!("Workspace SSH keys — {name}"),
                    format!("Leave empty to inherit global settings ({} configured keys).", self.ssh_keys.len()),
                    &target.ssh_keys,
                )
            }
            KeyScope::Repository(root) => {
                let source = if workspace.ssh_keys.is_empty() {
                    "global settings".to_owned()
                }
                else {
                    format!("workspace “{}”", workspace.name)
                };
                (
                    format!("Repository SSH keys — {}", root.file_name().unwrap_or(root.as_os_str()).to_string_lossy()),
                    format!("Applies in every workspace. Leave empty to inherit {source} here."),
                    self.repository_ssh_keys.get(root).map_or(&[], Vec::as_slice),
                )
            }
        };
        Some((title, hint, keys))
    }

    pub fn set_keys(&mut self, scope: KeyScope, keys: Vec<PathBuf>) -> Result<(), String> {
        match scope {
            KeyScope::Global => self.ssh_keys = keys,
            KeyScope::Workspace(name) => {
                let workspace = self
                    .workspaces
                    .iter_mut()
                    .find(|workspace| workspace.name == name)
                    .ok_or("The workspace no longer exists.")?;
                workspace.ssh_keys = keys;
            }
            KeyScope::Repository(root) if keys.is_empty() => {
                self.repository_ssh_keys.remove(&root);
            }
            KeyScope::Repository(root) => {
                self.repository_ssh_keys.insert(root, keys);
            }
        }
        Ok(())
    }

    pub fn effective_keys(&self, repository: &Path) -> &[PathBuf] {
        if let Some(keys) = self.repository_ssh_keys.get(repository).filter(|keys| !keys.is_empty()) {
            return keys;
        }
        self.workspace_keys()
    }

    pub fn search_regex(&self, search: SearchBox) -> bool {
        match search {
            SearchBox::References => self.searches.reference_regex,
            SearchBox::Files => self.file_list.regex_filter,
            SearchBox::History => self.history.regex_search,
        }
    }

    pub fn search_regex_mut(&mut self, search: SearchBox) -> &mut bool {
        match search {
            SearchBox::References => &mut self.searches.reference_regex,
            SearchBox::Files => &mut self.file_list.regex_filter,
            SearchBox::History => &mut self.history.regex_search,
        }
    }

    pub fn workspace_keys(&self) -> &[PathBuf] {
        if !self.workspace().ssh_keys.is_empty() {
            return &self.workspace().ssh_keys;
        }
        &self.ssh_keys
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedWindow {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PaneDividers {
    pub sidebar_width: Option<i32>,
    pub files_percent: i32,
    pub history_percent: i32,
    pub unstaged_percent: i32,
}

impl Default for PaneDividers {
    fn default() -> Self {
        Self { sidebar_width: None, files_percent: 43, history_percent: 49, unstaged_percent: 50 }
    }
}

#[cfg_attr(not(target_os = "linux"), derive(Copy))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionLayout {
    pub window: Option<SavedWindow>,
    pub panes: PaneDividers,
    #[cfg(target_os = "linux")]
    pub views: BTreeMap<PathBuf, SavedView>,
}

#[cfg(target_os = "linux")]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedView {
    pub history: bool,
    pub inspector: usize,
    pub scope: crate::vcs::history::HistoryScope,
    pub history_limit: usize,
    pub historical_file: Option<String>,
    pub revision: Option<String>,
    pub file: Option<String>,
    pub staged: bool,
    pub dividers: BTreeMap<String, i32>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Session {
    active_workspace: String,
    active_repositories: BTreeMap<String, PathBuf>,
    #[serde(flatten)]
    layout: SessionLayout,
}

pub struct LoadedSettings {
    pub store: SettingsStore,
    pub settings: Settings,
    pub layout: Option<SessionLayout>,
    pub migrate_library: bool,
    pub session_warning: Option<String>,
}

pub struct SettingsStore {
    directory: PathBuf,
    _session_lock: File,
}

const LIBRARY: &str = "workspaces.json";
const LIBRARY_BACKUP: &str = "workspaces.backup.json";
const UNREADABLE_LIBRARY: &str = "workspaces.unreadable.json";

pub struct LoadError {
    pub message: String,
    pub restore_question: Option<String>,
}

impl From<String> for LoadError {
    fn from(message: String) -> Self {
        Self { message, restore_question: None }
    }
}

fn lock_library(directory: &Path) -> Result<File, String> {
    fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    let session_lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(directory.join("session.lock"))
        .map_err(|error| error.to_string())?;
    fs2::FileExt::try_lock_exclusive(&session_lock).map_err(|error| {
        format!("Could not open this workspace library. Another repoman window may have it open.\n{error}")
    })?;
    Ok(session_lock)
}

fn read_backup(directory: &Path) -> Option<Settings> {
    let backup: Settings = serde_json::from_slice(&fs::read(directory.join(LIBRARY_BACKUP)).ok()?).ok()?;
    (!backup.workspaces.is_empty()).then_some(backup)
}

fn age_text(seconds: u64) -> String {
    let (count, unit) = match seconds {
        0..=59 => return "less than a minute ago".into(),
        60..=3599 => (seconds / 60, "minute"),
        3600..=172_799 => (seconds / 3600, "hour"),
        _ => (seconds / 86_400, "day"),
    };
    format!("{count} {unit}{} ago", if count == 1 { "" } else { "s" })
}

fn restore_question(directory: &Path, error: &str) -> Option<String> {
    let backup = read_backup(directory)?;
    let seconds = fs::metadata(directory.join(LIBRARY_BACKUP)).ok()?.modified().ok()?.elapsed().map_or(0, |age| age.as_secs());
    let names = backup.workspaces.iter().map(|workspace| workspace.name.as_str()).collect::<Vec<_>>().join(", ");
    Some(format!(
        "{error}\n\nRestore the backup saved {}? It has these workspaces: {names}.\n\nThe unreadable file is kept as {UNREADABLE_LIBRARY}.",
        age_text(seconds)
    ))
}

pub fn restore_library_backup(directory: &Path) -> Result<(), String> {
    let _session_lock = lock_library(directory)?;
    if read_backup(directory).is_none() {
        return Err("The workspace backup is missing or unreadable.".into());
    }
    let library = directory.join(LIBRARY);
    let failed = |error: std::io::Error| format!("Could not restore the workspace backup.\n{error}");
    if library.exists() {
        fs::rename(&library, directory.join(UNREADABLE_LIBRARY)).map_err(failed)?;
    }
    fs::copy(directory.join(LIBRARY_BACKUP), &library).map_err(failed)?;
    Ok(())
}

impl SettingsStore {
    pub fn open(directory: PathBuf) -> Result<LoadedSettings, LoadError> {
        let session_lock = lock_library(&directory)?;
        let store = Self { directory, _session_lock: session_lock };
        let library = store.read::<Settings>(LIBRARY).map_err(|message| LoadError {
            restore_question: restore_question(&store.directory, &message),
            message,
        })?;
        let (session, session_warning) = match store.read::<Session>("session.json") {
            Ok(session) => (session, None),
            Err(error) => (None, Some(error)),
        };
        let migrate_library = library.is_some() && session.is_none() && session_warning.is_none();
        let mut settings = library.unwrap_or_default();
        settings.appearance.normalize();
        if settings.workspaces.is_empty() {
            return Err(String::from("The workspace library contains no workspaces.").into());
        }
        settings.active_workspace = settings.active_workspace.min(settings.workspaces.len() - 1);
        if let Some(session) = &session {
            if let Some(index) =
                settings.workspaces.iter().position(|workspace| workspace.name == session.active_workspace)
            {
                settings.active_workspace = index;
            }
        }
        for workspace in &mut settings.workspaces {
            if let Some(root) = session.as_ref().and_then(|session| session.active_repositories.get(&workspace.name)) {
                workspace.active_repository = Some(root.clone());
            }
            if workspace.active().is_none() {
                workspace.active_repository = workspace.repositories.first().map(|repository| repository.root.clone());
            }
        }
        Ok(LoadedSettings {
            store,
            settings,
            layout: session.map(|session| session.layout),
            migrate_library,
            session_warning,
        })
    }

    fn read<T: serde::de::DeserializeOwned>(&self, filename: &str) -> Result<Option<T>, String> {
        let path = self.directory.join(filename);
        match fs::read(&path) {
            Ok(contents) => serde_json::from_slice(&contents)
                .map(Some)
                .map_err(|error| format!("Could not read {}.\n{error}", path.display())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("Could not read {}.\n{error}", path.display())),
        }
    }

    pub fn temporary_directory(&self) -> PathBuf {
        self.directory.join(".temp")
    }

    pub fn save(&self, settings: &Settings, layout: SessionLayout, save_library: bool) -> Result<(), String> {
        let session = Session {
            active_workspace: settings.workspace().name.clone(),
            active_repositories: settings
                .workspaces
                .iter()
                .filter_map(|workspace| Some((workspace.name.clone(), workspace.active_repository.clone()?)))
                .collect(),
            layout,
        };
        self.write("session.json", &session)?;
        if save_library {
            self.back_up_library()?;
            self.write(LIBRARY, settings)?;
        }
        Ok(())
    }

    fn back_up_library(&self) -> Result<(), String> {
        let Ok(current) = fs::read(self.directory.join(LIBRARY)) else {
            return Ok(());
        };
        if serde_json::from_slice::<Settings>(&current).is_err() {
            return Ok(());
        }
        self.write_bytes(LIBRARY_BACKUP, &current)
    }

    fn write(&self, filename: &str, value: &impl Serialize) -> Result<(), String> {
        let contents = serde_json::to_vec_pretty(value).map_err(|error| format!("Could not save {filename}.\n{error}"))?;
        self.write_bytes(filename, &contents)
    }

    fn write_bytes(&self, filename: &str, contents: &[u8]) -> Result<(), String> {
        let path = self.directory.join(filename);
        let write_error = |error: std::io::Error| format!("Could not save {}.\n{error}", path.display());
        let mut pending = tempfile::NamedTempFile::new_in(&self.directory).map_err(write_error)?;
        pending.write_all(contents).map_err(write_error)?;
        pending.flush().and_then(|_| pending.as_file().sync_all()).map_err(write_error)?;
        pending.persist(&path).map_err(|error| write_error(error.error))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vcs::ProviderKind;

    #[test]
    fn saving_keeps_the_previous_library_and_offers_it_when_the_library_breaks() {
        let directory = std::env::current_dir().unwrap().join(".temp").join("library-backup");
        let _ = fs::remove_dir_all(&directory);
        let first = SettingsStore::open(directory.clone()).ok().unwrap();
        let mut settings = first.settings.clone();
        first.store.save(&settings, SessionLayout::default(), true).unwrap();
        assert!(!directory.join(LIBRARY_BACKUP).exists(), "nothing to back up before the first save");
        settings.edit_workspace(None, "Second").unwrap();
        first.store.save(&settings, SessionLayout::default(), true).unwrap();
        drop(first);
        fs::write(directory.join(LIBRARY), "{ broken").unwrap();
        let Err(error) = SettingsStore::open(directory.clone()) else {
            panic!("a broken library must not load");
        };
        let question = error.restore_question.unwrap();
        assert!(question.starts_with(&error.message) && question.contains("less than a minute ago"), "{question}");
        assert!(!question.contains("Second"), "the backup is the library before the last save: {question}");
        restore_library_backup(&directory).unwrap();
        assert_eq!(fs::read_to_string(directory.join(UNREADABLE_LIBRARY)).unwrap(), "{ broken");
        let restored = SettingsStore::open(directory.clone()).ok().unwrap();
        assert!(restored.settings.workspaces.iter().all(|workspace| workspace.name != "Second"));
        drop(restored);
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn backup_age_reads_naturally() {
        assert_eq!(age_text(5), "less than a minute ago");
        assert_eq!(age_text(60), "1 minute ago");
        assert_eq!(age_text(7200), "2 hours ago");
        assert_eq!(age_text(3 * 86_400), "3 days ago");
    }

    #[test]
    fn opening_an_existing_tab_selects_it_without_duplicating_it() {
        let repository = |root: &str| Repository { root: root.into(), kind: ProviderKind::Git };
        let mut workspace = Workspace::new("Development".into());
        workspace.add_repositories(vec![repository("one"), repository("two")]);
        let change = workspace.add_repositories(vec![repository("one")]);
        assert!(change.selection && !change.membership);
        workspace.remove_repository(Path::new("two"));
        assert_eq!(workspace.active_repository.as_deref(), Some(Path::new("one")));
        workspace.remove_repository(Path::new("one"));
        assert!(workspace.active_repository.is_none());
    }

    #[test]
    fn workspace_edits_are_case_insensitive_and_keep_the_active_workspace() {
        let mut settings = Settings::default();
        settings.edit_workspace(None, " Development ").unwrap();
        assert!(settings.edit_workspace(None, "development").is_err());
        assert!(settings.edit_workspace(Some("Development"), " ").is_err());
        assert!(settings.remove_workspace("Personal"));
        assert_eq!(settings.workspace().name, "Development");
        assert!(!settings.remove_workspace("Development"));
    }

    #[test]
    fn delayed_key_validation_targets_the_original_workspace() {
        let mut settings = Settings::default();
        let scope = KeyScope::Workspace(settings.workspace().name.clone());
        settings.set_keys(KeyScope::Global, parse_keys("global")).unwrap();
        settings.edit_workspace(None, "Other").unwrap();
        settings.set_keys(scope.clone(), parse_keys(" first \r\n\nsecond")).unwrap();
        let root = Path::new("project");
        assert_eq!(settings.effective_keys(root), parse_keys("global"));
        settings.active_workspace = 0;
        assert_eq!(settings.effective_keys(root), parse_keys("first\nsecond"));
        let project = KeyScope::Repository(root.into());
        settings.set_keys(project.clone(), parse_keys("private")).unwrap();
        assert_eq!(settings.effective_keys(root), parse_keys("private"));
        settings.set_keys(project, vec![]).unwrap();
        assert_eq!(settings.effective_keys(root), parse_keys("first\nsecond"));
        settings.remove_workspace("Personal");
        assert!(settings.set_keys(scope, vec![]).is_err());
    }
}

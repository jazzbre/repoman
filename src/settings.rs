use crate::vcs::branches::BranchOptions;
use crate::vcs::history::HistoryOptions;
use crate::vcs::Repository;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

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

impl Workspace {
    pub fn new(name: String) -> Self {
        Self {
            name,
            repositories: Vec::new(),
            active_repository: None,
            ssh_keys: Vec::new(),
        }
    }

    pub fn active(&self) -> Option<&Repository> {
        self.repositories
            .iter()
            .find(|repository| Some(&repository.root) == self.active_repository.as_ref())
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
            interface_font: FontChoice {
                family: "Segoe UI".into(),
                points: 9,
            },
            diff_font: FontChoice {
                family: "Consolas".into(),
                points: 9,
            },
        }
    }
}

impl Appearance {
    fn normalize(&mut self) {
        let defaults = Self::default();
        for (font, fallback, largest) in [
            (
                &mut self.interface_font,
                defaults.interface_font,
                FontChoice::MAX_INTERFACE_POINTS,
            ),
            (
                &mut self.diff_font,
                defaults.diff_font,
                FontChoice::MAX_DIFF_POINTS,
            ),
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
    pub fn workspace(&self) -> &Workspace {
        &self.workspaces[self.active_workspace]
    }

    pub fn workspace_mut(&mut self) -> &mut Workspace {
        &mut self.workspaces[self.active_workspace]
    }

    pub fn effective_keys(&self, repository: &Path) -> &[PathBuf] {
        if let Some(keys) = self
            .repository_ssh_keys
            .get(repository)
            .filter(|keys| !keys.is_empty())
        {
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
        Self {
            sidebar_width: None,
            files_percent: 43,
            history_percent: 49,
            unstaged_percent: 50,
        }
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

impl SettingsStore {
    pub fn open(directory: PathBuf) -> Result<LoadedSettings, String> {
        fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        let session_lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(directory.join("session.lock"))
            .map_err(|error| error.to_string())?;
        fs2::FileExt::try_lock_exclusive(&session_lock).map_err(|error| format!("Could not open this workspace library. Another RepoMan window may have it open.\n{error}"))?;
        let store = Self {
            directory,
            _session_lock: session_lock,
        };
        let library = store.read::<Settings>("workspaces.json")?;
        let (session, session_warning) = match store.read::<Session>("session.json") {
            Ok(session) => (session, None),
            Err(error) => (None, Some(error)),
        };
        let migrate_library = library.is_some() && session.is_none() && session_warning.is_none();
        let mut settings = library.unwrap_or_default();
        settings.appearance.normalize();
        if settings.workspaces.is_empty() {
            return Err("The workspace library contains no workspaces.".into());
        }
        settings.active_workspace = settings.active_workspace.min(settings.workspaces.len() - 1);
        if let Some(session) = &session {
            if let Some(index) = settings
                .workspaces
                .iter()
                .position(|workspace| workspace.name == session.active_workspace)
            {
                settings.active_workspace = index;
            }
        }
        for workspace in &mut settings.workspaces {
            if let Some(root) = session
                .as_ref()
                .and_then(|session| session.active_repositories.get(&workspace.name))
            {
                workspace.active_repository = Some(root.clone());
            }
            if workspace.active().is_none() {
                workspace.active_repository = workspace
                    .repositories
                    .first()
                    .map(|repository| repository.root.clone());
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

    pub fn save(
        &self,
        settings: &Settings,
        layout: SessionLayout,
        save_library: bool,
    ) -> Result<(), String> {
        let session = Session {
            active_workspace: settings.workspace().name.clone(),
            active_repositories: settings
                .workspaces
                .iter()
                .filter_map(|workspace| {
                    Some((workspace.name.clone(), workspace.active_repository.clone()?))
                })
                .collect(),
            layout,
        };
        self.write("session.json", &session)?;
        if save_library {
            self.write("workspaces.json", settings)?;
        }
        Ok(())
    }

    fn write(&self, filename: &str, value: &impl Serialize) -> Result<(), String> {
        let path = self.directory.join(filename);
        let write_error =
            |error: std::io::Error| format!("Could not save {}.\n{error}", path.display());
        let mut pending = tempfile::NamedTempFile::new_in(&self.directory).map_err(write_error)?;
        serde_json::to_writer_pretty(&mut pending, value)
            .map_err(|error| write_error(error.into()))?;
        pending
            .flush()
            .and_then(|_| pending.as_file().sync_all())
            .map_err(write_error)?;
        pending
            .persist(&path)
            .map_err(|error| write_error(error.error))?;
        Ok(())
    }
}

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
    #[serde(default)]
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

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    pub workspaces: Vec<Workspace>,
    pub active_workspace: usize,
    #[serde(default)]
    pub ssh_keys: Vec<PathBuf>,
    #[serde(default)]
    pub repository_ssh_keys: BTreeMap<PathBuf, Vec<PathBuf>>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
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
        if !self.workspace().ssh_keys.is_empty() {
            return &self.workspace().ssh_keys;
        }
        &self.ssh_keys
    }
}

pub struct SettingsStore {
    directory: PathBuf,
    _session_lock: File,
}

impl SettingsStore {
    pub fn open(directory: PathBuf) -> Result<(Self, Settings), String> {
        fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        let session_lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(directory.join("session.lock"))
            .map_err(|error| error.to_string())?;
        fs2::FileExt::try_lock_exclusive(&session_lock).map_err(|error| format!("Could not open this workspace library. Another RepoMan window may have it open.\n{error}"))?;
        let settings_path = directory.join("workspaces.json");
        let mut settings: Settings = match fs::read(&settings_path) {
            Ok(contents) => serde_json::from_slice(&contents)
                .map_err(|error| format!("Could not read {}.\n{error}", settings_path.display()))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Settings::default(),
            Err(error) => return Err(error.to_string()),
        };
        if settings.workspaces.is_empty() {
            return Err("The workspace library contains no workspaces.".into());
        }
        settings.active_workspace = settings.active_workspace.min(settings.workspaces.len() - 1);
        for workspace in &mut settings.workspaces {
            if workspace.active().is_none() {
                workspace.active_repository = workspace
                    .repositories
                    .first()
                    .map(|repository| repository.root.clone());
            }
        }
        Ok((
            Self {
                directory,
                _session_lock: session_lock,
            },
            settings,
        ))
    }

    pub fn temporary_directory(&self) -> PathBuf {
        self.directory.join(".temp")
    }

    pub fn save(&self, settings: &Settings) -> Result<(), String> {
        let mut pending =
            tempfile::NamedTempFile::new_in(&self.directory).map_err(|error| error.to_string())?;
        serde_json::to_writer_pretty(&mut pending, settings).map_err(|error| error.to_string())?;
        pending
            .flush()
            .and_then(|_| pending.as_file().sync_all())
            .map_err(|error| error.to_string())?;
        pending
            .persist(self.directory.join("workspaces.json"))
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

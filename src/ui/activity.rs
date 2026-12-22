use crate::settings::{Settings, Workspace};
use crate::vcs::{LocalChanges, Outcome, Repository};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub(super) const DELAY: Duration = Duration::from_millis(400);
pub(super) const FRAME_MS: u32 = 90;

pub(super) fn starts(
    settings: &Settings,
    working_since: impl Fn(&Repository) -> Option<Instant>,
) -> (Vec<Option<Instant>>, Vec<Option<Instant>>) {
    let repositories = settings.workspace().repositories.iter().map(&working_since).collect();
    let workspaces = settings.workspaces.iter().map(|workspace| {
        workspace.repositories.iter().filter_map(&working_since).min()
    }).collect();
    (repositories, workspaces)
}

#[derive(Default)]
pub(super) struct LocalChangesMonitor {
    known: HashMap<PathBuf, LocalChanges>,
    up_to_date: HashSet<PathBuf>,
    checking: Option<Repository>,
}

impl LocalChangesMonitor {
    pub fn expire(&mut self) {
        self.up_to_date.clear();
    }

    pub fn refreshed(&mut self, root: &Path, changes: LocalChanges) {
        self.up_to_date.insert(root.to_owned());
        self.known.insert(root.to_owned(), changes);
    }

    pub fn start_next_check(&mut self, workspace: &Workspace, is_busy: impl Fn(&Repository) -> bool) -> Option<Repository> {
        if self.checking.is_some() {
            return None;
        }
        self.checking = workspace.repositories.iter().find(|repository| {
            workspace.active_repository.as_ref() != Some(&repository.root)
                && !self.up_to_date.contains(&repository.root)
                && !is_busy(repository)
        }).cloned();
        self.checking.clone()
    }

    pub fn finish_check(&mut self, result: Outcome<LocalChanges>) {
        let Some(repository) = self.checking.take() else {
            return;
        };
        let refreshed_meanwhile = !self.up_to_date.insert(repository.root.clone());
        if let Some(changes) = result.ok().filter(|_| !refreshed_meanwhile) {
            self.known.insert(repository.root, changes);
        }
    }

    pub fn progress(&self) -> Option<String> {
        self.checking.as_ref().map(|repository| format!("Checking {} for local changes…", repository.name()))
    }

    pub fn modified_tabs(&self, settings: &Settings) -> Vec<bool> {
        settings.workspace().repositories.iter().map(|repository| match self.known.get(&repository.root) {
            Some(LocalChanges::Modified) => true,
            Some(LocalChanges::OnlyUntracked) => !settings.file_list.hide_untracked,
            Some(LocalChanges::Clean) | None => false,
        }).collect()
    }
}

pub(super) fn dots(elapsed: Duration) -> impl Iterator<Item = (f32, f32, u32)> {
    const SPOKES: u32 = 8;
    let head = (elapsed.as_millis() / u128::from(FRAME_MS)) as u32 % SPOKES;
    (0..SPOKES).map(move |spoke| {
        let trail = (head + SPOKES - spoke) % SPOKES;
        let angle = spoke as f32 * std::f32::consts::TAU / SPOKES as f32;
        (angle.cos(), angle.sin(), trail * 230 / SPOKES)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vcs::ProviderKind;

    #[test]
    fn spinner_advances_one_dot_per_frame_and_wraps() {
        let brightest = |millis| dots(Duration::from_millis(millis)).position(|(_, _, fade)| fade == 0);
        assert_eq!(brightest(89), Some(0));
        assert_eq!(brightest(90), Some(1));
        assert_eq!(brightest(720), Some(0));
    }

    #[test]
    fn workspace_tracks_oldest_active_repository_even_when_another_workspace_is_selected() {
        let mut settings = Settings::default();
        let repository = |root: &str| Repository { kind: ProviderKind::Git, root: root.into() };
        settings.workspace_mut().add_repositories(vec![repository("one"), repository("shared")]);
        settings.edit_workspace(None, "Other").unwrap();
        settings.workspace_mut().add_repositories(vec![repository("shared"), repository("idle")]);
        let first = Instant::now();
        let later = first + DELAY;
        let (tabs, workspaces) = starts(&settings, |repo| match repo.root.to_str()? {
            "one" => Some(first),
            "shared" => Some(later),
            _ => None,
        });
        assert_eq!(tabs, [Some(later), None]);
        assert_eq!(workspaces, [Some(first), Some(later)]);
    }

    #[test]
    fn other_tabs_are_checked_one_at_a_time_and_a_newer_refresh_wins() {
        let mut settings = Settings::default();
        let repository = |root: &str| Repository { kind: ProviderKind::Git, root: root.into() };
        settings.workspace_mut().add_repositories(vec![repository("one"), repository("two"), repository("busy"), repository("active")]);
        let mut monitor = LocalChangesMonitor::default();
        let next = |monitor: &mut LocalChangesMonitor| {
            monitor.start_next_check(settings.workspace(), |repository| repository.root.ends_with("busy")).map(|repository| repository.root)
        };
        assert_eq!(next(&mut monitor), Some("one".into()));
        assert_eq!(next(&mut monitor), None);
        monitor.finish_check(Ok(LocalChanges::Modified));
        assert_eq!(next(&mut monitor), Some("two".into()));
        monitor.refreshed(Path::new("two"), LocalChanges::Clean);
        monitor.finish_check(Ok(LocalChanges::Modified));
        assert_eq!(next(&mut monitor), None);
        monitor.expire();
        assert_eq!(next(&mut monitor), Some("one".into()));
        monitor.finish_check(Err("The folder is missing.".into()));
        monitor.refreshed(Path::new("active"), LocalChanges::OnlyUntracked);
        assert_eq!(monitor.modified_tabs(&settings), [true, false, false, true]);
        settings.file_list.hide_untracked = true;
        assert_eq!(monitor.modified_tabs(&settings), [true, false, false, false]);
    }
}

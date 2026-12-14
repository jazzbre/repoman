use crate::settings::Settings;
use crate::vcs::Repository;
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
}

use super::controls::{FormButton, Field, Form};
use crate::settings::{FileSort, PullOptions, Settings};
use crate::vcs::history::SearchRange;
use crate::vcs::{
    branches::{BranchAction, PullRequest},
    history::History,
    Action, Area, CommitSource, Outcome, ProviderKind, Repository,
};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ViewOption {
    Tree(bool),
    HideUntracked,
    Ignored,
    Sort(FileSort),
    Descending,
    Remotes,
    Tags,
    Stashes,
    OtherRefs,
    FirstParent,
    Range(SearchRange),
    SearchContents,
}

impl ViewOption {
    pub fn available(self, kind: ProviderKind) -> bool {
        use ViewOption::*;
        kind == ProviderKind::Git || !matches!(self, Remotes | Tags | Stashes | OtherRefs | FirstParent | SearchContents)
    }

    pub fn checked(self, settings: &Settings) -> bool {
        use ViewOption::*;
        let files = settings.file_list;
        let history = settings.history;
        match self {
            Tree(value) => files.tree == value,
            HideUntracked => files.hide_untracked,
            Ignored => files.show_ignored,
            Sort(value) => files.sort == value,
            Descending => files.descending,
            Remotes => history.show_remotes,
            Tags => history.show_tags,
            Stashes => history.show_stashes,
            OtherRefs => history.show_other_refs,
            FirstParent => history.first_parent,
            Range(value) => history.search_range == value,
            SearchContents => history.search_contents,
        }
    }

    pub fn apply(self, settings: &mut Settings) {
        use ViewOption::*;
        let files = &mut settings.file_list;
        match self {
            Tree(tree) => files.tree = tree,
            Sort(sort) => files.sort = sort,
            HideUntracked => files.hide_untracked ^= true,
            Ignored => files.show_ignored ^= true,
            Descending => files.descending ^= true,
            Remotes => settings.history.show_remotes ^= true,
            Tags => settings.history.show_tags ^= true,
            Stashes => settings.history.show_stashes ^= true,
            OtherRefs => settings.history.show_other_refs ^= true,
            FirstParent => settings.history.first_parent ^= true,
            Range(range) => settings.history.search_range = range,
            SearchContents => settings.history.search_contents ^= true,
        }
    }
}

pub(super) fn branch_available(log: &History, action: BranchAction) -> bool {
    match log.current_branch() {
        Some(branch) => action.available(branch, Some(&branch.target)),
        None => action == BranchAction::Create && !log.revisions.is_empty(),
    }
}

pub(super) fn pull_form(
    repository: &Repository,
    log: Option<&History>,
    preferred: Option<String>,
    options: PullOptions,
) -> Outcome<(String, Form)> {
    let log = log.ok_or_else(|| {
        format!("{} is still loading its branches. Try pulling again in a moment.", repository.name())
    })?;
    let Some(current) = log.current_branch() else {
        return Err("Switch to a local branch before pulling.".into());
    };
    let branches: Vec<String> = log
        .references
        .iter()
        .filter(|reference| reference.group == "Remotes" && !reference.symbolic)
        .map(|reference| reference.name.clone())
        .collect();
    if branches.is_empty() {
        return Err(format!("{} has no remote branches. Fetch first.", repository.name()));
    }
    let mut remotes: Vec<String> = Vec::new();
    for branch in &branches {
        let remote = branch.split_once('/').map_or(branch.as_str(), |(remote, _)| remote);
        if !remotes.iter().any(|known| known == remote) {
            remotes.push(remote.to_owned());
        }
    }
    let branch = preferred
        .or_else(|| current.upstream.as_ref().map(|upstream| upstream.name.clone()))
        .unwrap_or_else(|| branches[0].clone());
    let remote = remotes
        .iter()
        .find(|remote| branch.strip_prefix(remote.as_str()).is_some_and(|rest| rest.starts_with('/')))
        .unwrap_or(&remotes[0])
        .clone();
    let form = Form {
        title: "Pull".into(),
        intro: "Pull a remote branch into your local branch".into(),
        confirm: FormButton::Accept("Pull"),
        fields: vec![
            Field::Choice { label: "&Remote:", options: remotes, selected: remote, filtered_by: None, required: None },
            Field::Choice {
                label: "&Branch:",
                options: branches,
                selected: branch,
                filtered_by: Some(0),
                required: Some("Choose a remote branch to pull."),
            },
            Field::Value { label: "Into:", value: current.name.clone() },
            Field::Check { label: "R&ebase instead of merge", checked: options.rebase, enabled_by: None },
            Field::Check { label: "&Stash and reapply local changes", checked: options.autostash, enabled_by: None },
        ],
    };
    Ok((current.target.clone(), form))
}

pub(super) fn pull_request(form: &Form) -> PullRequest {
    PullRequest {
        remote: form.text(0).to_owned(),
        branch: form.text(1).to_owned(),
        rebase: form.checked(3),
        autostash: form.checked(4),
    }
}

pub(super) fn choice_options<'a>(
    options: &'a [String],
    preferred: &str,
    parent: Option<&str>,
) -> (Vec<&'a str>, usize) {
    let visible: Vec<_> = options
        .iter()
        .map(String::as_str)
        .filter(|option| {
            parent.is_none_or(|remote| option.strip_prefix(remote).is_some_and(|rest| rest.starts_with('/')))
        })
        .collect();
    let chosen = visible
        .iter()
        .position(|&option| option == preferred)
        .or_else(|| {
            let (_, branch) = preferred.split_once('/')?;
            visible.iter().position(|option| option.split_once('/').is_some_and(|(_, name)| name == branch))
        })
        .unwrap_or(0);
    (visible, chosen)
}

#[derive(Clone)]
pub(super) enum PatchOrigin {
    File(PathBuf),
    Clipboard,
}

impl PatchOrigin {
    fn describe(&self) -> String {
        match self {
            Self::File(path) => path.display().to_string(),
            Self::Clipboard => "The clipboard".to_owned(),
        }
    }

    pub(super) fn review(
        self,
        repository: &Repository,
        clipboard: impl FnOnce() -> Outcome<Vec<u8>>,
    ) -> Outcome<(Vec<u8>, String)> {
        const LISTED_PATHS: usize = 15;
        let patch = match &self {
            Self::File(path) => {
                std::fs::read(path).map_err(|error| format!("Could not read {}. {error}", path.display()))?
            }
            Self::Clipboard => clipboard()?,
        };
        let paths = crate::vcs::patch_paths(&patch);
        if paths.is_empty() {
            return Err(format!("{} does not contain a patch.", self.describe()));
        }
        let file_name = match &self {
            PatchOrigin::File(path) => {
                path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
            }
            PatchOrigin::Clipboard => "the patch from the clipboard".to_owned(),
        };
        let count = if paths.len() == 1 { String::new() } else { format!(" {} files", paths.len()) };
        let mut question = format!("Apply {file_name} to {}?\n\nIt changes{count}:\n", repository.name());
        for path in paths.iter().take(LISTED_PATHS) {
            question.push_str(path);
            question.push('\n');
        }
        if paths.len() > LISTED_PATHS {
            question.push_str(&format!("…and {} more\n", paths.len() - LISTED_PATHS));
        }
        Ok((patch, question))
    }
}

pub(super) fn patch_actions(kind: ProviderKind, area: Option<Area>) -> [Option<Action>; 2] {
    match (kind, area) {
        (ProviderKind::Git, Some(Area::Working)) => [Some(Action::Stage), Some(Action::Discard)],
        (ProviderKind::Git, Some(Area::Staged)) => [Some(Action::Unstage), None],
        (ProviderKind::Svn, Some(Area::Versioned)) => [None, Some(Action::Revert)],
        _ => [None; 2],
    }
}

pub(super) fn clipboard_lines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

pub(super) fn subject_paste(text: &str, has_description: bool) -> (&str, String) {
    let (subject, body) = text.split_once('\n').unwrap_or((text, ""));
    let body = body.trim_start_matches('\n');
    let separator = if has_description && !body.is_empty() { "\n" } else { "" };
    (subject, format!("{separator}{body}"))
}

#[test]
fn multiline_subject_paste_keeps_body_lines() {
    for ending in ["\n", "\r\n", "\r"] {
        let text = clipboard_lines(&["Fix", "", "One", "", "Two"].join(ending));
        assert_eq!(subject_paste(&text, false), ("Fix", "One\n\nTwo".into()));
        assert_eq!(subject_paste(&text, true), ("Fix", "\nOne\n\nTwo".into()));
    }
}

pub(super) fn split_message(message: &str) -> (String, String) {
    let (subject, body) = message.split_once('\n').unwrap_or((message, ""));
    (subject.trim_end().to_owned(), body.trim_start_matches(['\r', '\n']).trim_end().to_owned())
}

pub(super) fn join_message(subject: &str, body: &str) -> String {
    if body.trim().is_empty() {
        return subject.to_owned();
    }
    format!("{subject}\n\n{body}")
}

pub(super) fn commit_message(subject: &str, body: &str) -> String {
    join_message(subject.trim_end(), body.trim_end()).replace("\r\n", "\n")
}

pub(super) fn clean_up_question(repository: &Repository, failed: Option<Action>, retry: bool) -> String {
    let name = repository.name();
    let cause = match (failed, repository.kind) {
        (Some(action), ProviderKind::Svn) => {
            format!("{} failed because {name} is locked by an SVN command that didn't finish.\n\n", action.progress())
        }
        (Some(action), ProviderKind::Git) => format!(
            "{} failed because a Git command that didn't finish left a lock file in {name}.\n\n",
            action.progress()
        ),
        (None, _) => String::new(),
    };
    let again = if retry { " and try again" } else { "" };
    match repository.kind {
        ProviderKind::Svn => format!("{cause}Run svn cleanup on {name}{again}?\n\nMake sure no other SVN client is working on {name} right now."),
        ProviderKind::Git => format!("{cause}Remove leftover Git lock files from {name}{again}?\n\nLock files that a running Git process still has open are left alone."),
    }
}

pub(super) enum FileSelection<'a> {
    Rows(&'a [usize]),
    #[cfg(target_os = "linux")]
    Visible(usize),
    #[cfg(target_os = "linux")]
    All,
}

pub(super) fn apply(
    repository: &Repository,
    keys: &[PathBuf],
    action: Action,
    files: Option<&super::working_files::WorkingFiles>,
    selection: FileSelection<'_>,
    message: &str,
    temporary: &std::path::Path,
) -> Outcome<String> {
    let provider = repository.kind.provider();
    let needs_files = matches!(action, Action::Stage | Action::Unstage | Action::Add | Action::MarkDeleted)
        || (action == Action::Commit && provider.features().commit_source == CommitSource::Selection);
    let changes = if needs_files {
        let files = files.ok_or("Refresh the repository first.")?;
        let changes = &files.status.changes;
        match selection {
            FileSelection::Rows(indices) => indices.iter().map(|&index| changes[index].clone()).collect(),
            #[cfg(target_os = "linux")]
            FileSelection::Visible(group) => {
                files.rows[group].iter().filter_map(|row| row.change.map(|index| changes[index].clone())).collect()
            }
            #[cfg(target_os = "linux")]
            FileSelection::All => changes
                .iter()
                .filter(|change| {
                    matches!(
                        (action, change.area),
                        (Action::Stage, Area::Working | Area::Untracked) | (Action::Unstage, Area::Staged)
                    )
                })
                .cloned()
                .collect(),
        }
    }
    else {
        Vec::new()
    };
    provider.apply(repository, keys, action, &changes, message, temporary)
}

pub(super) fn refresh_due(started: Option<std::time::Instant>) -> bool {
    started.is_none_or(|started| started.elapsed() >= std::time::Duration::from_secs(2))
}

pub(super) fn amend_question(upstream: &str) -> String {
    format!("The last commit is already on {upstream}.\n\nAmending rewrites it, so you will have to force push. Amend anyway?")
}

pub(super) fn sequence_question(repository: &Repository, step: crate::vcs::SequenceStep) -> Option<String> {
    use crate::vcs::SequenceStep::*;
    match step {
        Continue => None,
        Skip => Some(format!("Skip the current commit in {}? Its changes are dropped.", repository.name())),
        Abort => Some(format!(
            "Abort and return {} to the state before it started? Resolved conflicts are lost.",
            repository.name()
        )),
        DiscardAndAbort => None,
    }
}

pub(super) fn discard_and_abort_question(paths: &[String]) -> String {
    const SHOWN: usize = 10;
    let mut listing: Vec<&str> = paths.iter().take(SHOWN).map(String::as_str).collect();
    let more = paths.len().saturating_sub(SHOWN);
    let more_line = format!("and {more} more");
    if more > 0 {
        listing.push(&more_line);
    }
    format!(
        "Abort can't finish because these files changed after it started:\n\n{}\n\nDiscard those changes and abort? They cannot be recovered.",
        listing.join("\n")
    )
}

pub(super) fn push_after_commit(
    repository: &Repository,
    keys: &[PathBuf],
    action: Action,
    push: bool,
    result: &Outcome<String>,
) -> Option<Outcome<String>> {
    if push
        && result.is_ok()
        && repository.kind == ProviderKind::Git
        && matches!(action, Action::Commit | Action::Amend)
    {
        return Some(crate::vcs::branches::push_current(repository, keys, action == Action::Amend));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_checks_follow_settings_and_provider_support() {
        let mut settings = Settings::default();
        for option in [ViewOption::HideUntracked, ViewOption::Descending, ViewOption::Tags, ViewOption::FirstParent] {
            let checked = option.checked(&settings);
            option.apply(&mut settings);
            assert_ne!(option.checked(&settings), checked);
        }
        let range = ViewOption::Range(SearchRange::LastMonth);
        range.apply(&mut settings);
        assert!(range.checked(&settings) && range.available(ProviderKind::Svn));
        assert!(!ViewOption::Tags.available(ProviderKind::Svn));
        assert!(ViewOption::Tags.available(ProviderKind::Git));
    }

    #[test]
    fn changing_remote_preserves_branch_name_and_excludes_similar_remotes() {
        let options = ["origin/main", "origin2/main", "origin/topic/work"].map(String::from);
        let (choices, selected) = choice_options(&options, "upstream/topic/work", Some("origin"));
        assert_eq!(choices, ["origin/main", "origin/topic/work"]);
        assert_eq!(selected, 1);
    }

    #[test]
    fn switching_commit_editors_preserves_paragraphs_and_normalizes_line_endings() {
        let (subject, body) = split_message("Subject\r\n\r\nFirst\r\n\r\nSecond\r\n");
        assert_eq!(commit_message(&subject, &body), "Subject\n\nFirst\n\nSecond");
        assert_eq!(join_message("Subject", "  "), "Subject");
    }

    #[test]
    fn patch_review_rejects_plain_text_and_lists_affected_paths() {
        let repository = Repository { root: "project".into(), kind: ProviderKind::Git };
        assert!(PatchOrigin::Clipboard.review(&repository, || Ok(b"plain text".to_vec())).is_err());
        let patch = b"--- a/file.txt\n+++ b/file.txt\n@@ -1 +1 @@\n-old\n+new\n";
        let (bytes, question) = PatchOrigin::Clipboard.review(&repository, || Ok(patch.to_vec())).unwrap();
        assert_eq!(bytes, patch);
        assert!(question.contains("project") && question.contains("file.txt"));
    }

    #[test]
    fn failed_commits_and_unrelated_actions_never_push() {
        let mut repository = Repository { root: PathBuf::new(), kind: ProviderKind::Git };
        let success = Ok(String::new());
        let failure = Err("commit failed".into());
        for action in [Action::Commit, Action::Amend] {
            assert!(push_after_commit(&repository, &[], action, true, &failure).is_none());
            assert!(push_after_commit(&repository, &[], action, false, &success).is_none());
        }
        assert!(push_after_commit(&repository, &[], Action::Stage, true, &success).is_none());
        repository.kind = ProviderKind::Svn;
        assert!(push_after_commit(&repository, &[], Action::Commit, true, &success).is_none());
    }
}

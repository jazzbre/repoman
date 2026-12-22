use super::process::{Client, LONG_PATHS};
use super::*;
use std::io::Write;

pub struct Git;

fn client(root: &Path, keys: &[PathBuf]) -> Client {
    Client::new(ProviderKind::Git, root, keys)
}

impl Provider for Git {
    fn checkout(&self, url: &str, working_copy: &Path, destination: &Path, keys: &[PathBuf], depth: &[String]) -> Outcome<()> {
        let depth: Vec<&str> = depth.iter().map(String::as_str).collect();
        let saved_settings: &[&str] = if cfg!(windows) {
            &["--config", LONG_PATHS]
        }
        else {
            &[]
        };
        client(destination, keys).in_directory(working_copy)
            .args(&["clone", "--quiet"]).args(saved_settings).args(&depth).args(&["--", url, "."]).output()?;
        Ok(())
    }

    fn features(&self) -> ProviderFeatures {
        ProviderFeatures {
            commit_source: CommitSource::Index,
            toolbar_actions: &[
                Action::Fetch,
                Action::Branch(branches::BranchAction::Pull),
                Action::Branch(branches::BranchAction::Push),
                Action::Branch(branches::BranchAction::Create),
                Action::Stash(super::stashes::StashAction::Save),
            ],
        }
    }

    fn marker(&self) -> &'static str {
        ".git"
    }
    fn working_root(&self, directory: &Path) -> Outcome<PathBuf> {
        checked_root(
            client(directory, &[])
                .args(&["rev-parse", "--show-toplevel"])
                .output()?,
        )
    }

    fn status(&self, repository: &Repository, keys: &[PathBuf], include_ignored: bool) -> Outcome<Snapshot> {
        let mut command = client(&repository.root, keys)
            .args(&[
                "--no-optional-locks",
                "status",
                "--porcelain=v1",
                "--branch",
                "-z",
                "--untracked-files=all",
            ]);
        if include_ignored {
            command = command.args(&["--ignored"]);
        }
        let mut snapshot = parse_status(&command.output()?, include_ignored)?;
        snapshot.in_progress = sequence_in_progress(&repository.root);
        snapshot.lfs = super::lfs::availability(&repository.root);
        Ok(snapshot)
    }

    fn diff(&self, repository: &Repository, keys: &[PathBuf], change: &Change, options: DiffOptions) -> Outcome<String> {
        if matches!(change.area, Area::Untracked | Area::Ignored) {
            return new_file_preview(&repository.root, change);
        }
        let mut command = client(&repository.root, keys).args(&[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--submodule=log",
        ]).args(options.arguments(ProviderKind::Git));
        if change.area == Area::Staged {
            command = command.args(&["--cached"]);
        }
        command = command.args(&["--", &change.path]);
        if let Some(previous) = &change.previous_path {
            command = command.args(&[previous]);
        }
        command.preview()
    }

    fn apply(
        &self,
        repository: &Repository,
        keys: &[PathBuf],
        action: Action,
        changes: &[Change],
        message: &str,
        _temporary_directory: &Path,
    ) -> Outcome<String> {
        let root = &repository.root;
        let command = || client(root, keys);
        match action {
            Action::Commit => {
                if message.trim().is_empty() {
                    return Err("Enter a commit message.".into());
                }
                command()
                    .args(&["commit", "-F", "-"])
                    .with_input(message.as_bytes())?;
                Ok("Committed staged changes.".into())
            }
            Action::Amend => {
                if message.trim().is_empty() {
                    return Err("Enter a commit message.".into());
                }
                command()
                    .args(&["commit", "--amend", "-F", "-"])
                    .with_input(message.as_bytes())?;
                Ok("Amended the last commit.".into())
            }
            Action::Fetch => {
                command().args(&["fetch", "--all"]).output()?;
                Ok("Fetch complete.".into())
            }
            Action::ResetAll => {
                if let Some(state) = sequence_in_progress(root) {
                    return Err(format!("Abort the {} before resetting all changes.", state.kind.command_name()));
                }
                command().args(&["reset", "--hard", "-q", "HEAD"]).output()?;
                Ok("Reset all changes.".into())
            }
            Action::Ignore(rule) => {
                let [change] = changes else {
                    return Err("Select one path.".into());
                };
                let tracked = matches!(change.area, Area::Working | Area::Staged);
                if (rule == IgnoreRule::StopTracking) != tracked || !(tracked || change.area == Area::Untracked) {
                    return Err("Only untracked paths can be ignored. Stop tracking a tracked file first.".into());
                }
                let entry = rule.entry(&change.path)?;
                let escaped = escape_ignore_name(&entry.name);
                let (directory, pattern) = match rule {
                    IgnoreRule::File | IgnoreRule::StopTracking => (entry.directory.as_str(), format!("/{escaped}")),
                    IgnoreRule::Extension => ("", format!("*.{escaped}")),
                    IgnoreRule::Folder => (entry.directory.as_str(), format!("/{escaped}/")),
                };
                if rule == IgnoreRule::StopTracking {
                    command().args(&["rm", "--cached", "-q", "--", &change.path]).output()?;
                }
                append_ignore_pattern(&root.join(directory).join(".gitignore"), &pattern)?;
                let ignore_file = if directory.is_empty() { ".gitignore".to_owned() } else { format!("{directory}/.gitignore") };
                Ok(format!("Added {pattern} to {ignore_file}."))
            }
            Action::Stage | Action::Unstage | Action::Discard => {
                if changes.is_empty() {
                    return Err("Select one or more files.".into());
                }
                let mut paths = Vec::new();
                for change in changes {
                    if !matches!((action, change.area),
                        (Action::Unstage, Area::Staged) | (Action::Stage, Area::Working | Area::Untracked)
                        | (Action::Discard, Area::Working)) {
                        return Err("Choose files from the same staging area.".into());
                    }
                    for path in std::iter::once(&change.path).chain(change.previous_path.iter()) {
                        paths.extend_from_slice(path.as_bytes());
                        paths.push(0);
                    }
                }
                let operation = if action == Action::Stage {
                    command().args(&["add", "-A"])
                }
                else if action == Action::Discard {
                    command().args(&["restore", "--worktree"])
                }
                else {
                    command().args(&["reset", "-q"])
                };
                operation
                    .args(&["--pathspec-from-file=-", "--pathspec-file-nul"])
                    .with_input(&paths)?;
                Ok(if action == Action::Stage {
                    "Changes staged."
                }
                else if action == Action::Discard {
                    "Unstaged changes discarded."
                }
                else {
                    "Changes unstaged."
                }
                .into())
            }
            Action::Resolve(resolution) => {
                if changes.is_empty() || changes.iter().any(|change| change.area != Area::Blocked) {
                    return Err("Choose conflicted files.".into());
                }
                let mut paths = vec!["--"];
                paths.extend(changes.iter().map(|change| change.path.as_str()));
                if matches!(resolution, Resolution::Resolved | Resolution::KeepFile) {
                    if let Some(change) = changes.iter().find(|change| has_conflict_markers(&root.join(&change.path))) {
                        return Err(format!("{} still has conflict markers. Resolve them first, or use Mine or Theirs.", change.path));
                    }
                }
                match resolution {
                    Resolution::Mine | Resolution::Theirs => {
                        let rebasing = sequence_in_progress(root).is_some_and(|state| state.kind == SequenceKind::Rebase);
                        let ours = (resolution == Resolution::Mine) != rebasing;
                        command().args(&["checkout", if ours { "--ours" } else { "--theirs" }]).args(&paths).output()?;
                        command().args(&["add", "-A"]).args(&paths).output()?;
                    }
                    Resolution::Resolved | Resolution::KeepFile => {
                        command().args(&["add", "-A"]).args(&paths).output()?;
                    }
                    Resolution::DeleteFile => {
                        command().args(&["rm", "-q", "--ignore-unmatch"]).args(&paths).output()?;
                    }
                }
                Ok(match resolution {
                    Resolution::Mine => "Resolved using your version.",
                    Resolution::Theirs => "Resolved using their version.",
                    Resolution::DeleteFile => "Resolved by deleting the file.",
                    _ => "Marked as resolved.",
                }
                .into())
            }
            Action::Sequence(step) => {
                let state = sequence_in_progress(root)
                    .ok_or("No merge, rebase, cherry-pick or revert is in progress.")?;
                let name = state.kind.command_name();
                match (step, state.kind) {
                    (SequenceStep::Continue, SequenceKind::Merge) => {
                        command().without_editor().args(&["commit", "--no-edit"]).output()?;
                    }
                    (SequenceStep::Skip, SequenceKind::Merge) => return Err("A merge cannot skip commits.".into()),
                    (SequenceStep::Continue, _) => {
                        command().without_editor().args(&[name, "--continue"]).output()?;
                    }
                    (SequenceStep::Skip, _) => {
                        command().without_editor().args(&[name, "--skip"]).output()?;
                    }
                    (SequenceStep::Abort | SequenceStep::DiscardAndAbort, _) => {
                        let changed_since_start = || -> Outcome<Vec<String>> {
                            let names = |arguments: &[&str]| -> Outcome<Vec<String>> {
                                let output = command().args(&["diff", "--name-only", "-z"]).args(arguments).output()?;
                                Ok(String::from_utf8_lossy(&output).split_terminator('\0').map(str::to_owned).collect())
                            };
                            let unmerged = names(&["--diff-filter=U"])?;
                            let edited = names(&[])?;
                            Ok(names(&["--cached"])?.into_iter()
                                .filter(|path| edited.contains(path) && !unmerged.contains(path))
                                .collect())
                        };
                        if step == SequenceStep::DiscardAndAbort {
                            let paths = changed_since_start()?;
                            if !paths.is_empty() {
                                let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
                                command().args(&["checkout", "--"]).args(&paths).output()?;
                            }
                        }
                        if let Err(error) = command().args(&[name, "--abort"]).output() {
                            let paths = changed_since_start().unwrap_or_default();
                            return Err(if paths.is_empty() || step == SequenceStep::DiscardAndAbort {
                                error
                            }
                            else {
                                super::abort_blocked_error(&error, &paths)
                            });
                        }
                    }
                }
                Ok(match step {
                    SequenceStep::Continue => "Continued.",
                    SequenceStep::Skip => "Skipped the commit.",
                    SequenceStep::Abort => "Aborted.",
                    SequenceStep::DiscardAndAbort => "Discarded the later changes and aborted.",
                }
                .into())
            }
            Action::Bisect(mark) => super::bisect::apply(repository, keys, mark, None),
            Action::Lfs(action) => {
                let paths: Vec<&str> = changes.iter().map(|change| change.path.as_str()).collect();
                super::lfs::apply(repository, keys, action, &paths)
            }
            _ => Err("Unsupported Git operation.".into()),
        }
    }

    fn apply_patch(
        &self,
        repository: &Repository,
        keys: &[PathBuf],
        action: Action,
        patch: &[u8],
        _temporary_directory: &Path,
    ) -> Outcome<String> {
        let run_apply = |arguments: &[&str]| {
            client(&repository.root, keys)
                .args(&["apply"])
                .args(arguments)
                .args(&["--whitespace=nowarn", "-"])
                .with_input(patch)
        };
        let (arguments, message): (&[&str], &str) = match action {
            Action::Stage => (&["--cached"], "Staged the selected changes."),
            Action::Unstage => (&["--cached", "--reverse"], "Unstaged the selected changes."),
            Action::Discard => (&["--reverse"], "Discarded the selected changes."),
            Action::ApplyPatch => {
                let Err(direct_error) = run_apply(&[]) else {
                    return Ok("Applied the patch.".into());
                };
                return match run_apply(&["--3way"]) {
                    Ok(_) => Ok("Applied the patch with a 3-way merge. The merged files are staged.".into()),
                    Err(error) if error.contains("with conflicts") => {
                        Ok("Applied the patch with conflicts. Resolve them in the file list.".into())
                    }
                    Err(error) if error.contains("does not match index") => Err(format!(
                        "The patch does not apply cleanly, and unstaged changes in the same files block a 3-way merge. Stage or stash them first.\n{direct_error}"
                    )),
                    Err(_) => Err(direct_error),
                };
            }
            _ => return Err("Unsupported Git operation.".into()),
        };
        run_apply(arguments)?;
        Ok(message.into())
    }

    fn create_patch(&self, repository: &Repository, keys: &[PathBuf], source: PatchSource) -> Outcome<Vec<u8>> {
        const DIFF: [&str; 5] = ["diff", "--binary", "--no-color", "--no-ext-diff", "--no-textconv"];
        let changes = match source {
            PatchSource::Revisions(revisions) => {
                let mut patch = Vec::new();
                for revision in revisions.iter().rev() {
                    let commit = client(&repository.root, keys)
                        .args(&["format-patch", "-1", "--stdout", "--binary", "--no-color", revision])
                        .output()?;
                    if commit.is_empty() {
                        return Err("Merge commits cannot be saved as a patch.".into());
                    }
                    patch.extend(commit);
                }
                return Ok(patch);
            }
            PatchSource::Changes(changes) => changes,
        };
        let mut patch = Vec::new();
        for (area, cached) in [(Area::Staged, &["--cached"][..]), (Area::Working, &[][..])] {
            let paths: Vec<&str> = changes
                .iter()
                .filter(|change| change.area == area)
                .flat_map(|change| std::iter::once(change.path.as_str()).chain(change.previous_path.as_deref()))
                .collect();
            if !paths.is_empty() {
                patch.extend(client(&repository.root, keys).args(&DIFF).args(cached).args(&["--"]).args(&paths).output()?);
            }
        }
        for change in changes.iter().filter(|change| change.area == Area::Untracked) {
            patch.extend(
                client(&repository.root, keys)
                    .args(&DIFF)
                    .args(&["--no-index", "--", "/dev/null", &change.path])
                    .diff_output()?,
            );
        }
        if patch.is_empty() {
            return Err("There are no changes to put in a patch.".into());
        }
        Ok(patch)
    }
}

pub fn git_directory(root: &Path) -> PathBuf {
    let dot_git = root.join(".git");
    if let Some(linked) = fs::read_to_string(&dot_git)
        .ok()
        .and_then(|text| text.trim().strip_prefix("gitdir: ").map(str::to_owned))
    {
        return root.join(linked);
    }
    dot_git
}

pub fn sequence_in_progress(root: &Path) -> Option<InProgress> {
    let directory = git_directory(root);
    let read = |name: &str| fs::read_to_string(directory.join(name)).ok().map(|text| text.trim().to_owned());
    for (folder, step, total) in [("rebase-merge", "msgnum", "end"), ("rebase-apply", "next", "last")] {
        if !directory.join(folder).is_dir() || directory.join(folder).join("applying").exists() {
            continue;
        }
        let branch = read(&format!("{folder}/head-name")).unwrap_or_default();
        let branch = branch.trim_start_matches("refs/heads/");
        let mut description = format!("Rebasing {branch}");
        if let (Some(step), Some(total)) = (read(&format!("{folder}/{step}")), read(&format!("{folder}/{total}"))) {
            description.push_str(&format!(" (commit {step} of {total})"));
        }
        return Some(InProgress { kind: SequenceKind::Rebase, description });
    }
    let commit = |name: &str| read(name).map(|hash| hash.chars().take(8).collect::<String>());
    if directory.join("MERGE_HEAD").exists() {
        let message = read("MERGE_MSG").and_then(|text| text.lines().next().map(str::to_owned));
        return Some(InProgress {
            kind: SequenceKind::Merge,
            description: message.unwrap_or_else(|| "Merging".into()),
        });
    }
    if let Some(hash) = commit("CHERRY_PICK_HEAD") {
        return Some(InProgress { kind: SequenceKind::CherryPick, description: format!("Cherry-picking {hash}") });
    }
    if let Some(hash) = commit("REVERT_HEAD") {
        return Some(InProgress { kind: SequenceKind::Revert, description: format!("Reverting {hash}") });
    }
    None
}

pub fn conflict_side_name(repository: &Repository, keys: &[PathBuf], label: &str) -> String {
    let read = |arguments: &[&str]| {
        client(&repository.root, keys).args(arguments).output().ok()
            .map(|output| String::from_utf8_lossy(&output).trim().to_owned())
            .filter(|text| !text.is_empty() && text != "undefined")
    };
    let branch_of = |revision: &str| {
        read(&["name-rev", "--name-only", "--no-undefined", "--refs=refs/heads/*", "--refs=refs/remotes/*", "--exclude=refs/remotes/*/HEAD", revision])
            .map(|name| name.strip_prefix("remotes/").map_or(name.clone(), str::to_owned))
    };
    let is_commit_id = label.len() >= 7 && label.len() <= 64 && label.chars().all(|character| character.is_ascii_hexdigit());
    if label == "HEAD" {
        let branch = read(&["symbolic-ref", "--short", "-q", "HEAD"]).or_else(|| branch_of("HEAD"));
        return branch.map_or_else(|| "HEAD".to_owned(), |branch| format!("HEAD ({branch})"));
    }
    if is_commit_id {
        if let Some(branch) = branch_of(label) {
            return branch;
        }
        if let Some(subject) = read(&["log", "-1", "--format=%s", label]) {
            return format!("{} {subject}", &label[..8]);
        }
    }
    label.to_owned()
}

pub fn open_merge_tool(repository: &Repository, keys: &[PathBuf], path: &str) -> Outcome<()> {
    let configured = client(&repository.root, keys).args(&["config", "merge.tool"]).output().unwrap_or_default();
    if String::from_utf8_lossy(&configured).trim().is_empty() {
        return Err("Set a merge tool in Git first, for example: git config --global merge.tool vscode".into());
    }
    client(&repository.root, keys).args(&["mergetool", "--no-prompt", "--", path]).output()?;
    Ok(())
}

pub(super) fn create_repository(directory: &Path) -> Outcome<PathBuf> {
    client(directory, &[]).args(&["init", "--quiet"]).output()?;
    Git.working_root(directory)
}

pub struct UntrustedFolder {
    pub path: String,
    pub owner: String,
}

impl UntrustedFolder {
    pub fn detect(root: &Path, error: &str) -> Option<Self> {
        if !root.is_absolute() || !error.starts_with("fatal: detected dubious ownership in repository at ") {
            return None;
        }
        // Never take a global config value from command output.
        let path = root.to_str()?.replace(std::path::MAIN_SEPARATOR, "/");
        if path.ends_with("/*") || path.chars().any(char::is_control) {
            return None;
        }
        let owner = error
            .lines()
            .skip_while(|line| !line.trim_end().ends_with("is owned by:"))
            .nth(1)
            .map(|line| line.trim().trim_matches('\'').to_owned())
            .unwrap_or_default();
        Some(Self { path, owner })
    }

    pub fn question(&self) -> String {
        let owner = match self.owner.as_str() {
            "S-1-5-32-544" => "S-1-5-32-544, the Administrators group",
            "" => "unknown owner",
            owner => owner,
        };
        format!("Git won't open {} because the folder is owned by another account ({owner}). Trust this folder?\n\nThis runs: git config --global --add safe.directory {}", self.path, self.path)
    }

    pub fn trust(&self, root: &Path) -> Outcome<()> {
        client(root, &[])
            .args(&["config", "--global", "--add", "safe.directory", &self.path])
            .output()?;
        Ok(())
    }
}

#[test]
fn trust_uses_only_the_selected_root() {
    let root = std::env::current_dir().unwrap().join("Git project");
    let error = "fatal: detected dubious ownership in repository at 'Git project'\n\
                 'Git project' is owned by:\n\t'S-1-5-32-544'\n\
                 git config --global --add safe.directory *";
    let folder = UntrustedFolder::detect(&root, error).unwrap();
    assert_eq!(folder.path, root.to_str().unwrap().replace(std::path::MAIN_SEPARATOR, "/"));
    assert_eq!(folder.owner, "S-1-5-32-544");
    assert!(UntrustedFolder::detect(&root.join("*"), error).is_none());
    assert!(UntrustedFolder::detect(&root, "fatal: not a git repository").is_none());
}

fn parse_status(bytes: &[u8], includes_ignored: bool) -> Outcome<Snapshot> {
    let text =
        std::str::from_utf8(bytes).map_err(|_| "A Git path cannot be represented as UTF-8.")?;
    let mut records = text.split_terminator('\0');
    let reference = records
        .next()
        .and_then(|header| header.strip_prefix("## "))
        .ok_or("Invalid Git status header.")?
        .to_owned();
    let mut changes = Vec::new();
    while let Some(record) = records.next() {
        let fields = record.as_bytes();
        if fields.len() < 4 || fields[2] != b' ' {
            return Err("Invalid Git status entry.".into());
        }
        let (index, worktree) = (fields[0], fields[1]);
        let path = &record[3..];
        let previous_path = if [index, worktree]
            .iter()
            .any(|code| matches!(code, b'R' | b'C'))
        {
            Some(
                records
                    .next()
                    .ok_or("Missing source path in Git status.")?
                    .to_string(),
            )
        }
        else {
            None
        };
        let mut insert = |area, status: &str, previous_path| {
            changes.push(Change {
                path: path.into(),
                directory: path.ends_with('/'),
                previous_path,
                status: status.into(),
                area,
            })
        };
        if (index, worktree) == (b'?', b'?') {
            insert(Area::Untracked, "New", None);
            continue;
        }
        if (index, worktree) == (b'!', b'!') {
            insert(Area::Ignored, "Ignored", None);
            continue;
        }
        let conflict = match (index, worktree) {
            (b'U', b'U') => Some("Conflict"),
            (b'A', b'A') => Some("Both added"),
            (b'D', b'D') => Some("Both deleted"),
            (b'A', b'U') => Some("Added by us"),
            (b'U', b'A') => Some("Added by them"),
            (b'D', b'U') => Some("Deleted by us"),
            (b'U', b'D') => Some("Deleted by them"),
            _ => None,
        };
        if let Some(status) = conflict {
            insert(Area::Blocked, status, None);
            continue;
        }
        for (code, area) in [(index, Area::Staged), (worktree, Area::Working)] {
            if code == b' ' {
                continue;
            }
            let status = match code {
                b'M' => "Modified",
                b'A' => "Added",
                b'D' => "Deleted",
                b'R' => "Renamed",
                b'C' => "Copied",
                b'T' => "Type changed",
                _ => "Changed",
            };
            insert(
                area,
                status,
                if matches!(code, b'R' | b'C') {
                    previous_path.clone()
                }
                else {
                    None
                },
            );
        }
    }
    Ok(Snapshot::new(reference, changes, includes_ignored))
}

fn escape_ignore_name(name: &str) -> String {
    let mut escaped = String::with_capacity(name.len());
    for character in name.chars() {
        if matches!(character, '*' | '?' | '[' | ']' | '\\' | ' ' | '!' | '#') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

fn append_ignore_pattern(ignore_file: &Path, pattern: &str) -> Outcome<()> {
    if fs::symlink_metadata(ignore_file).is_ok_and(|entry| !entry.is_file() || entry.is_symlink()) {
        return Err("The .gitignore path must be a regular file.".into());
    }
    let existing = fs::read(ignore_file).unwrap_or_default();
    if existing.split(|byte| *byte == b'\n').any(|line| line.strip_suffix(b"\r").unwrap_or(line) == pattern.as_bytes()) {
        return Ok(());
    }
    let separator = if existing.is_empty() || existing.ends_with(b"\n") { "" } else { "\n" };
    let mut file = fs::OpenOptions::new().append(true).create(true).open(ignore_file).map_err(|error| error.to_string())?;
    file.write_all(format!("{separator}{pattern}\n").as_bytes()).map_err(|error| error.to_string())
}

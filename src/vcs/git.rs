use super::process::Client;
use super::*;
use std::io::{Seek, SeekFrom, Write};

pub struct Git;

fn client(root: &Path, keys: &[PathBuf]) -> Client {
    Client::new(ProviderKind::Git, root, keys)
}

impl Provider for Git {
    fn checkout(&self, url: &str, working_copy: &Path, destination: &Path, keys: &[PathBuf]) -> Outcome<()> {
        client(destination, keys).in_directory(working_copy)
            .args(&["clone", "--quiet", "--", url, "."]).output()?;
        Ok(())
    }

    fn features(&self) -> ProviderFeatures {
        ProviderFeatures {
            commit_source: CommitSource::Index,
            remote_actions: &[
                Action::Fetch,
                Action::Branch(branches::BranchAction::Pull),
                Action::Branch(branches::BranchAction::Push),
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
        parse_status(&command.output()?, include_ignored)
    }

    fn diff(&self, repository: &Repository, keys: &[PathBuf], change: &Change) -> Outcome<String> {
        if matches!(change.area, Area::Untracked | Area::Ignored) {
            return new_file_preview(&repository.root, change);
        }
        let mut command = client(&repository.root, keys).args(&[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
        ]);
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
            Action::Fetch => {
                command().args(&["fetch"]).output()?;
                Ok("Fetch complete.".into())
            }
            Action::Ignore => {
                let [change] = changes else {
                    return Err("Select one untracked path.".into());
                };
                if change.area != Area::Untracked {
                    return Err("Only untracked paths can be ignored.".into());
                }
                let path = Path::new(&change.path);
                let parent = path.parent().ok_or("Missing parent directory.")?;
                let name = path.file_name().and_then(|name| name.to_str()).ok_or("Invalid filename.")?;
                if name.contains(['\n', '\r']) {
                    return Err("This filename cannot be represented in .gitignore.".into());
                }
                let ignore_file = root.join(parent).join(".gitignore");
                if fs::symlink_metadata(&ignore_file).is_ok_and(|entry| !entry.is_file() || entry.is_symlink()) {
                    return Err("The .gitignore path must be a regular file.".into());
                }
                let mut pattern = String::from("/");
                for character in name.chars() {
                    if matches!(character, '*' | '?' | '[' | ']' | '\\' | ' ') {
                        pattern.push('\\');
                    }
                    pattern.push(character);
                }
                let mut file = fs::OpenOptions::new().read(true).append(true).create(true)
                    .open(ignore_file).map_err(|error| error.to_string())?;
                if file.metadata().map_err(|error| error.to_string())?.len() > 0 {
                    let mut last_byte = [0];
                    file.seek(SeekFrom::End(-1)).and_then(|_| file.read_exact(&mut last_byte))
                        .map_err(|error| error.to_string())?;
                    if last_byte != [b'\n'] {
                        pattern.insert(0, '\n');
                    }
                }
                pattern.push('\n');
                file.write_all(pattern.as_bytes()).map_err(|error| error.to_string())?;
                Ok(format!("Ignored {}.", change.path))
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
            _ => Err("Unsupported Git operation.".into()),
        }
    }

    fn apply_patch(
        &self,
        repository: &Repository,
        keys: &[PathBuf],
        action: Action,
        patch: &str,
        _temporary_directory: &Path,
    ) -> Outcome<String> {
        let (arguments, message): (&[&str], &str) = match action {
            Action::Stage => (&["apply", "--cached"], "Staged the selected changes."),
            Action::Unstage => (&["apply", "--cached", "--reverse"], "Unstaged the selected changes."),
            Action::Discard => (&["apply", "--reverse"], "Discarded the selected changes."),
            _ => return Err("Unsupported Git operation.".into()),
        };
        client(&repository.root, keys)
            .args(arguments)
            .args(&["--whitespace=nowarn", "-"])
            .with_input(patch.as_bytes())?;
        Ok(message.into())
    }
}

pub struct UntrustedFolder {
    pub path: String,
    pub owner: String,
}

impl UntrustedFolder {
    pub fn detect(error: &str) -> Option<Self> {
        if !error.contains("detected dubious ownership") {
            return None;
        }
        let path = error.lines().find_map(|line| line.trim().strip_prefix("git config --global --add safe.directory "))?;
        let owner = error
            .lines()
            .skip_while(|line| !line.trim_end().ends_with("is owned by:"))
            .nth(1)
            .map(|line| line.trim().trim_matches('\'').to_owned())
            .unwrap_or_default();
        Some(Self { path: path.trim().to_owned(), owner })
    }

    pub fn trust(&self, root: &Path) -> Outcome<()> {
        client(root, &[])
            .args(&["config", "--global", "--add", "safe.directory", &self.path])
            .output()?;
        Ok(())
    }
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
        if index == b'U'
            || worktree == b'U'
            || matches!((index, worktree), (b'A', b'A') | (b'D', b'D'))
        {
            insert(Area::Blocked, "Conflict", None);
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

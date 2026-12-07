use super::process::Client;
use super::*;

pub struct Git;

fn client(root: &Path, keys: &[PathBuf]) -> Client {
    Client::new(ProviderKind::Git, root, keys)
}

impl Provider for Git {
    fn features(&self) -> ProviderFeatures {
        ProviderFeatures {
            commit_source: CommitSource::Index,
            fetch: true,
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

    fn status(&self, repository: &Repository, keys: &[PathBuf]) -> Outcome<Snapshot> {
        let output = client(&repository.root, keys)
            .args(&[
                "--no-optional-locks",
                "status",
                "--porcelain=v1",
                "--branch",
                "-z",
                "--untracked-files=all",
            ])
            .output()?;
        parse_status(&output)
    }

    fn diff(&self, repository: &Repository, keys: &[PathBuf], change: &Change) -> Outcome<String> {
        if change.area == Area::Untracked {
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
            Action::Stage | Action::Unstage => {
                if changes.is_empty() {
                    return Err("Select one or more files.".into());
                }
                let mut paths = Vec::new();
                for change in changes {
                    if (action == Action::Unstage) != (change.area == Area::Staged) {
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
                else {
                    command().args(&["reset", "-q"])
                };
                operation
                    .args(&["--pathspec-from-file=-", "--pathspec-file-nul"])
                    .with_input(&paths)?;
                Ok(if action == Action::Stage {
                    "Changes staged."
                }
                else {
                    "Changes unstaged."
                }
                .into())
            }
            _ => Err("Unsupported Git operation.".into()),
        }
    }
}

fn parse_status(bytes: &[u8]) -> Outcome<Snapshot> {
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
                previous_path,
                status: status.into(),
                area,
            })
        };
        if (index, worktree) == (b'?', b'?') {
            insert(Area::Untracked, "New", None);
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
    Ok(Snapshot::new(reference, changes))
}

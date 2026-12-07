use super::process::Client;
use super::*;
use std::io::Write;

pub struct Subversion;

fn client(root: &Path, keys: &[PathBuf]) -> Client {
    Client::new(ProviderKind::Svn, root, keys)
}

fn target(path: &str) -> String {
    if path.contains('@') {
        format!("./{path}@")
    }
    else {
        format!("./{path}")
    }
}

impl Provider for Subversion {
    fn features(&self) -> ProviderFeatures {
        ProviderFeatures {
            commit_source: CommitSource::Selection,
            fetch: false,
        }
    }

    fn marker(&self) -> &'static str {
        ".svn"
    }

    fn working_root(&self, directory: &Path) -> Outcome<PathBuf> {
        let output = client(directory, &[])
            .args(&["info", "--xml", "."])
            .output()?;
        let text = std::str::from_utf8(&output).map_err(|error| error.to_string())?;
        let info = roxmltree::Document::parse(text).map_err(|error| error.to_string())?;
        let root = info
            .descendants()
            .find(|node| node.has_tag_name("wcroot-abspath"))
            .and_then(|node| node.text())
            .ok_or("SVN did not report a working copy root.")?;
        dunce::canonicalize(root).map_err(|error| error.to_string())
    }

    fn status(&self, repository: &Repository, keys: &[PathBuf]) -> Outcome<Snapshot> {
        let output = client(&repository.root, keys)
            .args(&["status", "--xml", "--ignore-externals", "."])
            .output()?;
        parse_status(&output)
    }

    fn diff(&self, repository: &Repository, keys: &[PathBuf], change: &Change) -> Outcome<String> {
        if change.area == Area::Untracked {
            return new_file_preview(&repository.root, change);
        }
        if change.area == Area::Missing {
            return Ok(
                "Missing from disk. Schedule the deletion to include it in a commit.".into(),
            );
        }
        client(&repository.root, keys)
            .args(&[
                "diff",
                "--old=.",
                "--internal-diff",
                "--depth",
                "empty",
                "--",
                &change.path,
            ])
            .preview()
    }

    fn apply(
        &self,
        repository: &Repository,
        keys: &[PathBuf],
        action: Action,
        changes: &[Change],
        message: &str,
        temporary_directory: &Path,
    ) -> Outcome<String> {
        if changes.is_empty() {
            return Err("Select one or more paths.".into());
        }
        let mut command = client(&repository.root, keys);
        let (area, result) = match action {
            Action::Add => {
                command = command.args(&["add", "--depth", "empty"]);
                (Area::Untracked, "Additions scheduled.")
            }
            Action::MarkDeleted => {
                command = command.args(&["delete", "--keep-local"]);
                (Area::Missing, "Deletions scheduled.")
            }
            Action::Commit => {
                if message.trim().is_empty() {
                    return Err("Enter a commit message.".into());
                }
                command = command.args(&[
                    "commit",
                    "--depth",
                    "empty",
                    "--encoding",
                    "UTF-8",
                    "-F",
                    "-",
                ]);
                (Area::Versioned, "Committed selected changes.")
            }
            _ => return Err("Unsupported SVN operation.".into()),
        };
        if changes.iter().any(|change| change.area != area) {
            return Err(format!(
                "Select only {} paths for this operation.",
                area.label().to_lowercase()
            ));
        }
        let estimated_length: usize = changes.iter().map(|change| change.path.len() + 5).sum();
        let targets_path;
        if estimated_length > 24000 {
            let mut list = String::with_capacity(estimated_length);
            for change in changes {
                list.push_str(&target(&change.path));
                list.push('\n');
            }
            fs::create_dir_all(temporary_directory).map_err(|error| error.to_string())?;
            let mut file = tempfile::NamedTempFile::new_in(temporary_directory)
                .map_err(|error| error.to_string())?;
            file.write_all(&target_file_bytes(list)?)
                .map_err(|error| error.to_string())?;
            targets_path = file.into_temp_path();
            command = command.args(&["--targets", &targets_path.to_string_lossy()]);
        }
        else {
            command = command.args(&["--"]);
            for change in changes {
                command = command.args(&[&target(&change.path)]);
            }
        }
        let output = if action == Action::Commit {
            command.with_input(message.as_bytes())?
        }
        else {
            command.output()?
        };
        let summary = String::from_utf8_lossy(&output);
        Ok(if action == Action::Commit {
            summary.lines().last().unwrap_or(result)
        }
        else {
            result
        }
        .into())
    }
}

#[cfg(not(windows))]
fn target_file_bytes(list: String) -> Outcome<Vec<u8>> {
    Ok(list.into_bytes())
}

#[cfg(windows)]
fn target_file_bytes(list: String) -> Outcome<Vec<u8>> {
    use windows_sys::Win32::Globalization::{
        GetACP, WideCharToMultiByte, CP_UTF8, WC_NO_BEST_FIT_CHARS,
    };
    // The Windows SVN CLI reads --targets in its ANSI code page, even though its XML is UTF-8.
    let code_page = unsafe { GetACP() };
    if list.is_ascii() || code_page == CP_UTF8 {
        return Ok(list.into_bytes());
    }
    let wide: Vec<_> = list.encode_utf16().collect();
    let mut buffer = vec![0; wide.len() * 4];
    let mut substituted = 0;
    let length = unsafe {
        WideCharToMultiByte(
            code_page,
            WC_NO_BEST_FIT_CHARS,
            wide.as_ptr(),
            wide.len() as i32,
            buffer.as_mut_ptr(),
            buffer.len() as i32,
            std::ptr::null(),
            &mut substituted,
        )
    };
    if length <= 0 || substituted != 0 {
        return Err("The SVN client cannot represent this selection in a bulk targets file. Select fewer paths to pass their names directly.".into());
    }
    buffer.truncate(length as usize);
    Ok(buffer)
}

fn parse_status(bytes: &[u8]) -> Outcome<Snapshot> {
    let text = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
    let document = roxmltree::Document::parse(text).map_err(|error| error.to_string())?;
    let mut changes = Vec::new();
    for entry in document
        .descendants()
        .filter(|node| node.has_tag_name("entry"))
    {
        let path = entry
            .attribute("path")
            .ok_or("Missing path in SVN status.")?;
        let status = entry
            .children()
            .find(|node| node.has_tag_name("wc-status"))
            .ok_or("Missing working copy status.")?;
        let props = status.attribute("props").unwrap_or("none");
        let item = status.attribute("item").unwrap_or("unknown");
        let (area, label) =
            if status.attribute("tree-conflicted") == Some("true") || props == "conflicted" {
                (Area::Blocked, "Conflict")
            }
            else {
                match item {
                    "external" | "ignored" => continue,
                    "normal" | "none" if props == "modified" => (Area::Versioned, "Properties"),
                    "normal" | "none" => continue,
                    "unversioned" => (Area::Untracked, "New"),
                    "missing" => (Area::Missing, "Missing"),
                    "modified" => (Area::Versioned, "Modified"),
                    "added" => (Area::Versioned, "Added"),
                    "deleted" => (Area::Versioned, "Deleted"),
                    "replaced" => (Area::Versioned, "Replaced"),
                    "conflicted" => (Area::Blocked, "Conflict"),
                    other => (Area::Blocked, other),
                }
            };
        changes.push(Change {
            path: path.into(),
            previous_path: None,
            area,
            status: label.into(),
        });
    }
    Ok(Snapshot::new("Working copy".into(), changes))
}

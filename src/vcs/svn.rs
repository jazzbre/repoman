use super::process::Client;
use super::*;
use std::io::Write;

pub struct Subversion;

fn client(root: &Path, keys: &[PathBuf]) -> Client {
    Client::new(ProviderKind::Svn, root, keys)
}

pub(super) fn target(path: &str) -> String {
    if path.contains('@') {
        format!("./{path}@")
    }
    else {
        format!("./{path}")
    }
}

impl Provider for Subversion {
    fn checkout(&self, url: &str, working_copy: &Path, destination: &Path, keys: &[PathBuf], depth: &[String]) -> Outcome<()> {
        let depth: Vec<&str> = depth.iter().map(String::as_str).collect();
        client(destination, keys).in_directory(working_copy)
            .args(&["checkout", "--quiet"]).args(&depth).args(&["--", url, "."]).output()?;
        Ok(())
    }

    fn features(&self) -> ProviderFeatures {
        ProviderFeatures {
            commit_source: CommitSource::Selection,
            toolbar_actions: &[Action::Update],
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

    fn status(&self, repository: &Repository, keys: &[PathBuf], include_ignored: bool) -> Outcome<Snapshot> {
        let mut command = client(&repository.root, keys).args(&["status", "--xml", "--ignore-externals"]);
        if include_ignored {
            command = command.args(&["--no-ignore"]);
        }
        parse_status(&command.args(&["."]).output()?, &repository.root, include_ignored)
    }

    fn diff(&self, repository: &Repository, keys: &[PathBuf], change: &Change, options: DiffOptions) -> Outcome<String> {
        if matches!(change.area, Area::Untracked | Area::Ignored) {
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
            ])
            .args(options.arguments(ProviderKind::Svn))
            .args(&["--", &change.path])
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
        let mut command = client(&repository.root, keys);
        if action == Action::Update {
            let output = command.args(&["update", "--accept", "postpone", "--", "."]).output()?;
            let summary = String::from_utf8_lossy(&output);
            if let Some((_, conflicts)) = summary.rsplit_once("Summary of conflicts:") {
                return Ok(format!("Update finished with conflicts.\n{}", conflicts.trim()));
            }
            return Ok("Update complete.".into());
        }
        if let Action::Resolve(resolution) = action {
            if changes.is_empty() || changes.iter().any(|change| change.area != Area::Blocked) {
                return Err("Choose conflicted paths.".into());
            }
            let (accept, result) = match resolution {
                Resolution::Mine => ("mine-full", "Resolved using your version."),
                Resolution::Theirs => ("theirs-full", "Resolved using their version."),
                Resolution::Resolved | Resolution::KeepFile => ("working", "Marked as resolved."),
                Resolution::DeleteFile => return Err("SVN cannot resolve a conflict by deleting the file here.".into()),
            };
            if accept == "working" {
                if let Some(change) = changes.iter().find(|change| has_conflict_markers(&repository.root.join(&change.path))) {
                    return Err(format!("{} still has conflict markers. Resolve them first, or use Mine or Theirs.", change.path));
                }
            }
            let mut arguments = vec!["resolve", "--accept", accept, "--depth", "empty", "--"];
            arguments.extend(changes.iter().map(|change| change.path.as_str()));
            command.args(&arguments).output()?;
            return Ok(result.into());
        }
        if changes.is_empty() {
            return Err("Select one or more paths.".into());
        }
        let (area, result) = match action {
            Action::Ignore(rule) => {
                let [change] = changes else {
                    return Err("Select one untracked path.".into());
                };
                if change.area != Area::Untracked || rule == IgnoreRule::StopTracking {
                    return Err("Only untracked paths can be ignored.".into());
                }
                return ignore_path(repository, keys, rule, &change.path);
            }
            Action::Revert => {
                command = command.args(&["revert", "--depth", "empty"]);
                (Area::Versioned, "Reverted selected changes.")
            }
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
        if changes.iter().any(|change| change.area != area
            && !(action == Action::Revert && change.area == Area::Missing)) {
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

    fn apply_patch(
        &self,
        repository: &Repository,
        keys: &[PathBuf],
        action: Action,
        patch: &[u8],
        temporary_directory: &Path,
    ) -> Outcome<String> {
        let (arguments, blocked_message, message): (&[&str], &str, &str) = match action {
            Action::Revert => (
                &["patch", "--reverse-diff"],
                "The file changed since the diff was shown. Refresh and try again.",
                "Discarded the selected changes.",
            ),
            Action::ApplyPatch => (
                &["patch"],
                "The patch does not apply cleanly. Nothing was changed.",
                "Applied the patch.",
            ),
            _ => return Err("Unsupported SVN operation.".into()),
        };
        fs::create_dir_all(temporary_directory).map_err(|error| error.to_string())?;
        let mut file = tempfile::NamedTempFile::new_in(temporary_directory).map_err(|error| error.to_string())?;
        file.write_all(patch).map_err(|error| error.to_string())?;
        let patch_path = file.into_temp_path();
        let patch_path = patch_path.to_string_lossy();
        let run_patch = |extra: &[&str]| {
            client(&repository.root, keys)
                .args(arguments)
                .args(extra)
                .args(&["--", patch_path.as_ref(), "."])
                .output()
        };
        // svn patch reports rejected or fuzzy hunks but still succeeds and leaves .rej files behind.
        let report = String::from_utf8_lossy(&run_patch(&["--dry-run"])?).into_owned();
        if report.lines().any(|line| {
            line.contains("rejected")
                || line.starts_with('C')
                || line.starts_with("Skipped")
                || (action == Action::Revert && line.contains("fuzz"))
        }) {
            return Err(format!("{blocked_message}\n{}", report.trim()));
        }
        run_patch(&[])?;
        Ok(message.into())
    }

    fn create_patch(&self, repository: &Repository, keys: &[PathBuf], source: PatchSource) -> Outcome<Vec<u8>> {
        let patch = match source {
            PatchSource::Revisions(revisions) => {
                let mut patch = Vec::new();
                for revision in revisions.iter().rev() {
                    patch.extend(client(&repository.root, keys).args(&["diff", "--git", "-c", revision]).output()?);
                }
                patch
            }
            PatchSource::Changes(changes) => {
                let targets: Vec<String> = changes.iter().map(|change| target(&change.path)).collect();
                let targets: Vec<&str> = targets.iter().map(String::as_str).collect();
                client(&repository.root, keys)
                    .args(&["diff", "--git", "--"])
                    .args(&targets)
                    .output()?
            }
        };
        if patch.is_empty() {
            return Err("There are no changes to put in a patch.".into());
        }
        Ok(patch)
    }
}

fn ignore_path(repository: &Repository, keys: &[PathBuf], rule: IgnoreRule, path: &str) -> Outcome<String> {
    let entry = rule.entry(path)?;
    let parent = target(&entry.directory);
    let svn = || client(&repository.root, keys);
    let properties = svn().args(&["proplist", "--verbose", "--xml", "--", &parent]).output()?;
    let xml = std::str::from_utf8(&properties).map_err(|error| error.to_string())?;
    let document = roxmltree::Document::parse(xml).map_err(|error| error.to_string())?;
    let property = document.descendants().find(|node| node.has_tag_name("property")
        && node.attribute("name") == Some("svn:ignore"));
    if property.is_some_and(|node| node.has_attribute("encoding")) {
        return Err("The existing svn:ignore property is not plain text.".into());
    }
    let mut pattern = if rule == IgnoreRule::Extension { "*.".to_owned() } else { String::new() };
    for character in entry.name.chars() {
        match character {
            '*' => pattern.push_str("[*]"),
            '?' => pattern.push_str("[?]"),
            '[' => pattern.push_str("[[]"),
            '\\' => pattern.push_str("\\\\"),
            other => pattern.push(other),
        }
    }
    let mut patterns = property.and_then(|node| node.text()).unwrap_or_default().to_owned();
    if patterns.lines().any(|line| line == pattern) {
        return Ok(format!("{pattern} is already ignored."));
    }
    if !patterns.is_empty() && !patterns.ends_with('\n') {
        patterns.push('\n');
    }
    patterns.push_str(&pattern);
    patterns.push('\n');
    svn().args(&["propset", "svn:ignore", "-F", "-", "--", &parent]).with_input(patterns.as_bytes())?;
    let folder = if entry.directory.is_empty() { "the working copy root".to_owned() } else { entry.directory.clone() };
    Ok(format!("Added {pattern} to svn:ignore on {folder}."))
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

fn parse_status(bytes: &[u8], root: &Path, includes_ignored: bool) -> Outcome<Snapshot> {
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
            if status.attribute("tree-conflicted") == Some("true") {
                (Area::Blocked, "Tree conflict")
            }
            else if props == "conflicted" {
                (Area::Blocked, "Conflict")
            }
            else {
                match item {
                    "external" => continue,
                    "ignored" => (Area::Ignored, "Ignored"),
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
            directory: matches!(item, "unversioned" | "ignored" | "added" | "normal")
                && root.join(path).is_dir(),
            previous_path: None,
            area,
            status: label.into(),
        });
    }
    Ok(Snapshot::new("Working copy".into(), changes, includes_ignored))
}

use super::lfs::{self, Availability};
use super::process::Client;
use super::{ProviderKind, Repository};
use std::fmt::Write;
use std::path::PathBuf;

pub fn repository_info(repository: &Repository, keys: &[PathBuf]) -> String {
    let mut text = String::new();
    let mut line = |label: &str, value: &str| {
        let _ = writeln!(text, "{label}: {value}");
    };
    line("Name", &repository.name());
    line("Path", &repository.root.to_string_lossy());
    line("Type", repository.kind.name());
    let read = |arguments: &[&str]| {
        Client::new(repository.kind, &repository.root, keys)
            .args(arguments)
            .output()
            .ok()
            .map(|output| String::from_utf8_lossy(&output).trim().to_owned())
            .filter(|value| !value.is_empty())
    };
    match repository.kind {
        ProviderKind::Git => {
            let branch = read(&["symbolic-ref", "--short", "-q", "HEAD"]);
            line("Branch", branch.as_deref().unwrap_or("Detached HEAD"));
            line("HEAD", &read(&["log", "-1", "--format=%h  %s"]).unwrap_or_else(|| "No commits yet".into()));
            if read(&["rev-parse", "--is-shallow-repository"]).as_deref() == Some("true") {
                line("Shallow clone", "Yes, older history isn't downloaded");
            }
            let upstream = read(&["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"]);
            let counts = upstream.as_ref().and_then(|_| read(&["rev-list", "--left-right", "--count", "HEAD...@{upstream}"]));
            let upstream = match (upstream, counts.as_deref().and_then(|counts| counts.split_once('\t'))) {
                (Some(name), Some((ahead, behind))) => format!("{name} ({ahead} ahead, {behind} behind)"),
                (Some(name), None) => name,
                (None, _) => "None".into(),
            };
            line("Upstream", &upstream);
            let remotes = read(&["remote", "-v"]).unwrap_or_default();
            if remotes.is_empty() {
                line("Remotes", "None");
            }
            for entry in remotes.lines() {
                let mut fields = entry.split_whitespace();
                let (Some(name), Some(url), Some(direction)) = (fields.next(), fields.next(), fields.next()) else {
                    continue;
                };
                let fetch_url = remotes.lines().find_map(|other| other.strip_prefix(&format!("{name}\t"))?.strip_suffix(" (fetch)"));
                match direction {
                    "(fetch)" => line(&format!("Remote {name}"), url),
                    _ if fetch_url != Some(url) => line(&format!("Remote {name} (push)"), url),
                    _ => {}
                }
            }
            let user = match (read(&["config", "user.name"]), read(&["config", "user.email"])) {
                (Some(name), Some(email)) => format!("{name} <{email}>"),
                (Some(name), None) => name,
                (None, Some(email)) => format!("<{email}>"),
                (None, None) => "Not set".into(),
            };
            line("Commit author", &user);
            let directories = read(&["rev-parse", "--path-format=absolute", "--git-dir", "--git-common-dir"]).unwrap_or_default();
            if let Some((_, common)) = directories.split_once('\n').filter(|(own, common)| own.trim() != common.trim()) {
                let common = PathBuf::from(common.trim());
                let main = common.parent().unwrap_or(&common).to_string_lossy();
                line("Worktree", &format!("Linked worktree of {main}"));
            }
            if let Some(superproject) = read(&["rev-parse", "--show-superproject-working-tree"]) {
                line("Submodule of", &superproject);
            }
            line("Git LFS", match lfs::availability(&repository.root) {
                Availability::Unused => "Not used",
                Availability::Available => "Used",
                Availability::Unavailable => "Used, but Git LFS isn't installed",
            });
        }
        ProviderKind::Svn => {
            let info = Client::new(repository.kind, &repository.root, keys).args(&["info", "--xml", "."]).output();
            let info = info.ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).unwrap_or_default();
            let document = roxmltree::Document::parse(&info).ok();
            let entry = document.as_ref().and_then(|document| document.descendants().find(|node| node.has_tag_name("entry")));
            let Some(entry) = entry else {
                line("Working copy", "Could not read svn info");
                return finish(text, keys);
            };
            let text_of = |path: &[&str]| {
                let mut node = entry;
                for name in path {
                    node = node.children().find(|child| child.has_tag_name(*name))?;
                }
                node.text().map(str::to_owned)
            };
            let commit = entry.children().find(|child| child.has_tag_name("commit"));
            let date = text_of(&["commit", "date"]).map(|date| format!("{} UTC", date.get(..19).unwrap_or(&date).replace('T', " ")));
            for (label, value) in [
                ("URL", text_of(&["url"])),
                ("Relative URL", text_of(&["relative-url"])),
                ("Repository root", text_of(&["repository", "root"])),
                ("Repository UUID", text_of(&["repository", "uuid"])),
                ("Revision", entry.attribute("revision").map(str::to_owned)),
                ("Last changed revision", commit.and_then(|commit| commit.attribute("revision")).map(str::to_owned)),
                ("Last changed author", text_of(&["commit", "author"])),
                ("Last changed date", date),
                ("Depth", text_of(&["wc-info", "depth"])),
            ] {
                if let Some(value) = value {
                    line(label, &value);
                }
            }
        }
    }
    finish(text, keys)
}

fn finish(mut text: String, keys: &[PathBuf]) -> String {
    let keys = keys.iter().map(|key| key.to_string_lossy()).collect::<Vec<_>>().join("; ");
    let _ = writeln!(text, "SSH keys: {}", if keys.is_empty() { "None selected" } else { &keys });
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::process::Command;

    fn run_git(directory: &Path, arguments: &[&str]) {
        let output = Command::new("git").arg("-C").arg(directory).args(arguments).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    }

    #[test]
    fn git_info_lists_branch_upstream_remotes_and_author() {
        let root = std::env::current_dir().unwrap().join(".temp").join("repository-info");
        let _ = std::fs::remove_dir_all(&root);
        let work = root.join("work");
        std::fs::create_dir_all(&work).unwrap();
        run_git(&root, &["init", "-q", "--bare", "remote.git"]);
        run_git(&work, &["init", "-q", "-b", "main"]);
        run_git(&work, &["config", "user.name", "Test Person"]);
        run_git(&work, &["config", "user.email", "test@example.com"]);
        run_git(&work, &["commit", "-q", "--allow-empty", "-m", "First commit"]);
        run_git(&work, &["remote", "add", "origin", &root.join("remote.git").to_string_lossy()]);
        run_git(&work, &["push", "-q", "-u", "origin", "main"]);
        run_git(&work, &["remote", "set-url", "--push", "origin", "https://example.com/push.git"]);
        run_git(&work, &["commit", "-q", "--allow-empty", "-m", "Second commit"]);
        let repository = Repository { root: work.clone(), kind: ProviderKind::Git };
        let info = repository_info(&repository, &[PathBuf::from("keys/id_test")]);
        let lines: Vec<&str> = info.lines().collect();
        for expected in [
            "Name: work",
            "Type: Git",
            "Branch: main",
            "Upstream: origin/main (1 ahead, 0 behind)",
            &format!("Remote origin: {}", root.join("remote.git").to_string_lossy()),
            "Remote origin (push): https://example.com/push.git",
            "Commit author: Test Person <test@example.com>",
            "Git LFS: Not used",
            "SSH keys: keys/id_test",
        ] {
            assert!(lines.contains(&expected), "{expected:?} missing from\n{info}");
        }
        assert!(lines.iter().any(|line| line.starts_with("HEAD: ") && line.ends_with("  Second commit")), "{info}");
        assert!(!info.contains("Worktree") && !info.contains("Submodule of"), "{info}");
        std::fs::remove_dir_all(&root).unwrap();
    }
}

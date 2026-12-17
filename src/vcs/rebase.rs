use super::process::Client;
use super::{Outcome, ProviderKind, Repository};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TodoAction {
    Pick,
    Reword,
    Edit,
    Squash,
    Fixup,
    Drop,
}

pub const TODO_ACTIONS: [(TodoAction, &str, char); 6] = [
    (TodoAction::Pick, "Pick", 'p'),
    (TodoAction::Reword, "Reword", 'r'),
    (TodoAction::Edit, "Edit", 'e'),
    (TodoAction::Squash, "Squash", 's'),
    (TodoAction::Fixup, "Fixup", 'f'),
    (TodoAction::Drop, "Drop", 'd'),
];

impl TodoAction {
    pub fn label(self) -> &'static str {
        TODO_ACTIONS.iter().find(|(action, ..)| *action == self).map_or("", |(_, label, _)| label)
    }

    pub fn from_key(key: char) -> Option<Self> {
        TODO_ACTIONS.iter().find(|(.., shortcut)| *shortcut == key.to_ascii_lowercase()).map(|(action, ..)| *action)
    }

    fn keyword(self) -> &'static str {
        match self {
            Self::Pick | Self::Reword => "pick",
            Self::Edit => "edit",
            Self::Squash => "squash",
            Self::Fixup => "fixup",
            Self::Drop => "drop",
        }
    }

    fn melds(self) -> bool {
        matches!(self, Self::Squash | Self::Fixup)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TodoItem {
    pub commit: String,
    pub subject: String,
    pub message: String,
    pub action: TodoAction,
}

impl TodoItem {
    pub fn row_label(&self) -> String {
        format!("{}   {}", super::revisions::short(&self.commit), self.subject)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RebaseKind {
    Onto { target: String, label: String },
    Interactive { from: String, plan: Vec<TodoItem> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RebaseRequest {
    pub kind: RebaseKind,
    pub autostash: bool,
    pub update_refs: bool,
}

pub struct InteractivePlan {
    pub items: Vec<TodoItem>,
    pub pushed: usize,
}

fn git(repository: &Repository, keys: &[PathBuf]) -> Client {
    Client::new(ProviderKind::Git, &repository.root, keys)
}

fn text(client: &mut Client) -> Outcome<String> {
    Ok(String::from_utf8_lossy(&client.output()?).trim().to_owned())
}

pub fn pushed_count(repository: &Repository, keys: &[PathBuf], base: Option<&str>) -> usize {
    let exclusion = base.map(|base| format!("^{base}"));
    let count = |only_unpushed: bool| -> Option<usize> {
        let mut arguments = vec!["rev-list", "--count", "HEAD"];
        arguments.extend(exclusion.as_deref());
        if only_unpushed {
            arguments.extend(["--not", "--remotes"]);
        }
        text(&mut git(repository, keys).args(&arguments)).ok()?.parse().ok()
    };
    match (count(false), count(true)) {
        (Some(all), Some(unpushed)) => all.saturating_sub(unpushed),
        _ => 0,
    }
}

pub fn pushed_note(pushed: usize) -> String {
    match pushed {
        0 => String::new(),
        1 => "1 of these commits is already pushed. Rebasing rewrites it, so anyone who pulled it will have to recover.".into(),
        count => format!("{count} of these commits are already pushed. Rebasing rewrites them, so anyone who pulled them will have to recover."),
    }
}

pub fn interactive_plan(repository: &Repository, keys: &[PathBuf], from: &str) -> Outcome<InteractivePlan> {
    if git(repository, keys).args(&["merge-base", "--is-ancestor", from, "HEAD"]).output().is_err() {
        return Err(format!("{} is not part of the current branch.", super::revisions::short(from)));
    }
    let base = parent_of(repository, keys, from);
    let range = base.as_ref().map_or("HEAD".to_owned(), |base| format!("{base}..HEAD"));
    let output = git(repository, keys).args(&["log", "--reverse", "--no-merges", "--format=%H%x00%s%x00%B%x1e", &range, "--"]).output()?;
    let items = String::from_utf8_lossy(&output)
        .split('\x1e')
        .filter_map(|record| {
            let mut fields = record.trim_start_matches('\n').splitn(3, '\0');
            let commit = fields.next()?.to_owned();
            let subject = fields.next()?.to_owned();
            let message = fields.next()?.trim_end().to_owned();
            (!commit.is_empty()).then_some(TodoItem { commit, subject, message, action: TodoAction::Pick })
        })
        .collect::<Vec<_>>();
    if items.is_empty() {
        return Err("There are no commits to rebase.".into());
    }
    let pushed = pushed_count(repository, keys, base.as_deref());
    Ok(InteractivePlan { items, pushed })
}

fn parent_of(repository: &Repository, keys: &[PathBuf], commit: &str) -> Option<String> {
    let parent = format!("{commit}^");
    text(&mut git(repository, keys).args(&["rev-parse", "--verify", "--quiet", &parent])).ok().filter(|hash| !hash.is_empty())
}

pub fn validate(plan: &[TodoItem]) -> Result<(), &'static str> {
    if plan.is_empty() {
        return Err("There are no commits to rebase.");
    }
    if plan.iter().find(|item| item.action != TodoAction::Drop).is_some_and(|item| item.action.melds()) {
        return Err("The first commit can't be squashed or fixed up into an earlier one.");
    }
    if plan.iter().any(|item| item.action == TodoAction::Reword && item.message.trim().is_empty()) {
        return Err("Enter a message for every reworded commit.");
    }
    Ok(())
}

fn quoted(path: &Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    format!("'{}'", path.trim_start_matches("//?/").replace('\'', "'\\''"))
}

fn todo_text(plan: &[TodoItem], branches: &HashMap<String, Vec<String>>, message_path: impl Fn(usize) -> PathBuf) -> String {
    let mut todo = String::new();
    let mut pending_refs: Vec<&String> = Vec::new();
    for (index, item) in plan.iter().enumerate() {
        if !item.action.melds() {
            for reference in pending_refs.drain(..) {
                todo.push_str(&format!("update-ref {reference}\n"));
            }
        }
        todo.push_str(&format!("{} {} {}\n", item.action.keyword(), item.commit, item.subject));
        if item.action == TodoAction::Reword {
            todo.push_str(&format!("exec git commit --amend --allow-empty --quiet --file={}\n", quoted(&message_path(index))));
        }
        pending_refs.extend(branches.get(&item.commit).into_iter().flatten());
    }
    for reference in pending_refs {
        todo.push_str(&format!("update-ref {reference}\n"));
    }
    todo
}

fn other_branches(repository: &Repository, keys: &[PathBuf]) -> Outcome<HashMap<String, Vec<String>>> {
    let current = text(&mut git(repository, keys).args(&["symbolic-ref", "--quiet", "HEAD"])).unwrap_or_default();
    let listing = text(&mut git(repository, keys).args(&["for-each-ref", "--format=%(objectname) %(refname)", "refs/heads"]))?;
    let mut branches: HashMap<String, Vec<String>> = HashMap::new();
    for (commit, reference) in listing.lines().filter_map(|line| line.split_once(' ')).filter(|(_, reference)| *reference != current) {
        branches.entry(commit.to_owned()).or_default().push(reference.to_owned());
    }
    Ok(branches)
}

pub fn run(repository: &Repository, keys: &[PathBuf], request: &RebaseRequest) -> Outcome<String> {
    let mut arguments: Vec<String> = Vec::new();
    let mut configuration: Vec<String> = Vec::new();
    let summary = match &request.kind {
        RebaseKind::Onto { target, label } => {
            arguments.push(target.clone());
            format!("Rebased onto {label}.")
        }
        RebaseKind::Interactive { from, plan } => {
            validate(plan)?;
            let folder = super::git::git_directory(&repository.root).join("repoman-rebase");
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
            let message_path = |index: usize| folder.join(format!("message-{index}.txt"));
            for (index, item) in plan.iter().enumerate().filter(|(_, item)| item.action == TodoAction::Reword) {
                std::fs::write(message_path(index), format!("{}\n", item.message.trim_end())).map_err(|error| error.to_string())?;
            }
            let branches = if request.update_refs { other_branches(repository, keys)? } else { HashMap::new() };
            let todo = folder.join("todo.txt");
            std::fs::write(&todo, todo_text(plan, &branches, message_path)).map_err(|error| error.to_string())?;
            configuration.push(format!("sequence.editor=cp {}", quoted(&todo)));
            arguments.push("--interactive".into());
            arguments.push(parent_of(repository, keys, from).unwrap_or_else(|| "--root".into()));
            let kept = plan.iter().filter(|item| item.action != TodoAction::Drop).count();
            format!("Rebased {kept} of {} commits.", plan.len())
        }
    };
    if request.autostash {
        arguments.insert(0, "--autostash".into());
    }
    if request.update_refs {
        arguments.insert(0, "--update-refs".into());
    }
    let mut command: Vec<&str> = Vec::new();
    for setting in &configuration {
        command.extend(["-c", setting.as_str()]);
    }
    command.push("rebase");
    command.extend(arguments.iter().map(String::as_str));
    let result = git(repository, keys).without_editor().args(&command).output();
    match (result, super::git::sequence_in_progress(&repository.root)) {
        (Err(_), Some(state)) => Ok(format!("{} stopped on conflicts. Resolve them, then continue.", state.description)),
        (Err(error), None) => Err(error),
        (Ok(_), Some(state)) => Ok(format!("{} stopped for editing. Amend the commit, then continue.", state.description)),
        (Ok(_), None) => Ok(summary),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(commit: &str, action: TodoAction) -> TodoItem {
        TodoItem { commit: commit.into(), subject: format!("subject {commit}"), message: format!("message {commit}"), action }
    }

    #[test]
    fn todo_keeps_branches_after_their_melded_group() {
        let plan = [item("a", TodoAction::Pick), item("b", TodoAction::Reword), item("c", TodoAction::Fixup), item("d", TodoAction::Drop)];
        let branches = HashMap::from([("b".to_owned(), vec!["refs/heads/side".to_owned()])]);
        let todo = todo_text(&plan, &branches, |index| PathBuf::from(format!("/m/{index}")));
        assert_eq!(todo, "pick a subject a\npick b subject b\nexec git commit --amend --allow-empty --quiet --file='/m/1'\nfixup c subject c\nupdate-ref refs/heads/side\ndrop d subject d\n");
    }

    #[test]
    fn first_kept_commit_cannot_meld() {
        assert!(validate(&[item("a", TodoAction::Drop), item("b", TodoAction::Squash)]).is_err());
        assert!(validate(&[item("a", TodoAction::Pick), item("b", TodoAction::Squash)]).is_ok());
        let mut reword = item("a", TodoAction::Reword);
        reword.message = " ".into();
        assert!(validate(&[reword]).is_err());
        assert_eq!(TodoAction::from_key('F'), Some(TodoAction::Fixup));
    }
}

use super::process::Client;
use super::{Outcome, ProviderKind, Repository};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BisectMark {
    Good,
    Bad,
    Skip,
    Reset,
}

impl BisectMark {
    pub fn progress(self) -> &'static str {
        match self {
            Self::Good => "Marking commit good",
            Self::Bad => "Marking commit bad",
            Self::Skip => "Skipping commit",
            Self::Reset => "Ending bisect",
        }
    }

    fn verb(self) -> &'static str {
        match self {
            Self::Good => "good",
            Self::Bad => "bad",
            Self::Skip => "skip",
            Self::Reset => "reset",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BisectProgress {
    WaitingFor(&'static str),
    Testing { steps_left: u32 },
    Found { first_bad: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bisect {
    pub progress: BisectProgress,
    pub marks: Vec<(String, BisectMark)>,
}

impl Bisect {
    pub fn found(&self) -> bool {
        matches!(self.progress, BisectProgress::Found { .. })
    }

    pub fn mark_of(&self, commit: &str) -> Option<BisectMark> {
        self.marks.iter().find(|(id, _)| id == commit).map(|(_, mark)| *mark)
    }

    pub fn description(&self) -> String {
        match &self.progress {
            BisectProgress::WaitingFor(wanted) => format!("Bisecting · mark {wanted}"),
            BisectProgress::Testing { steps_left: 1 } => "Bisecting · about 1 step left · test this commit and mark it".into(),
            BisectProgress::Testing { steps_left } => format!("Bisecting · about {steps_left} steps left · test this commit and mark it"),
            BisectProgress::Found { first_bad } => format!("Bisect found the first bad commit {}", super::revisions::short(first_bad)),
        }
    }
}

fn git(repository: &Repository, keys: &[PathBuf]) -> Client {
    Client::new(ProviderKind::Git, &repository.root, keys)
}

pub fn state(repository: &Repository, keys: &[PathBuf]) -> Outcome<Option<Bisect>> {
    if !super::git::git_directory(&repository.root).join("BISECT_START").is_file() {
        return Ok(None);
    }
    let listing = git(repository, keys).args(&["for-each-ref", "--format=%(objectname) %(refname)", "refs/bisect"]).output()?;
    let mut marks = Vec::new();
    for line in String::from_utf8_lossy(&listing).lines() {
        let Some((id, name)) = line.split_once(' ') else {
            continue;
        };
        let mark = match name.strip_prefix("refs/bisect/") {
            Some("bad") => BisectMark::Bad,
            Some(rest) if rest.starts_with("good-") => BisectMark::Good,
            Some(rest) if rest.starts_with("skip-") => BisectMark::Skip,
            _ => continue,
        };
        marks.push((id.to_owned(), mark));
    }
    let bad = marks.iter().find(|(_, mark)| *mark == BisectMark::Bad).map(|(id, _)| id.clone());
    let good: Vec<&str> = marks.iter().filter(|(_, mark)| *mark == BisectMark::Good).map(|(id, _)| id.as_str()).collect();
    let progress = match (bad, good.is_empty()) {
        (None, true) => BisectProgress::WaitingFor("a good and a bad commit"),
        (None, false) => BisectProgress::WaitingFor("a bad commit"),
        (Some(_), true) => BisectProgress::WaitingFor("a good commit"),
        (Some(bad), false) => {
            let variables = git(repository, keys).args(&["rev-list", "--bisect-vars", &bad, "--not"]).args(&good).output()?;
            let variables = String::from_utf8_lossy(&variables);
            let value = |name: &str| variables.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix('=')?.trim_matches('\'').parse::<u32>().ok());
            if value("bisect_all") == Some(1) {
                BisectProgress::Found { first_bad: bad }
            }
            else {
                BisectProgress::Testing { steps_left: value("bisect_steps").unwrap_or(0) + 1 }
            }
        }
    };
    Ok(Some(Bisect { progress, marks }))
}

pub fn apply(repository: &Repository, keys: &[PathBuf], mark: BisectMark, commit: Option<&str>) -> Outcome<String> {
    let bisecting = super::git::git_directory(&repository.root).join("BISECT_START").is_file();
    if mark == BisectMark::Reset {
        if bisecting {
            git(repository, keys).args(&["bisect", "reset"]).output()?;
        }
        return Ok("Ended bisect and returned to the starting commit.".into());
    }
    if !bisecting {
        git(repository, keys).args(&["bisect", "start"]).output()?;
    }
    let output = git(repository, keys).args(&["bisect", mark.verb()]).args(commit.as_slice()).output()?;
    let output = String::from_utf8_lossy(&output);
    let summary = output.lines().find(|line| line.starts_with("Bisecting:") || line.contains("is the first bad commit"));
    Ok(summary.map_or_else(|| format!("Marked {} {}.", commit.map_or("HEAD", super::revisions::short), mark.verb()), str::to_owned))
}

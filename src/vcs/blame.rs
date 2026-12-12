use super::process::Client;
use super::{Outcome, ProviderKind, Repository};
use std::collections::HashMap;
use std::path::PathBuf;

pub const BLAME_SEPARATOR: &str = " │ ";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlameRequest {
    pub path: String,
    pub svn_url: String,
    pub revision: Option<String>,
}

struct BlameLine<'a> {
    id: String,
    author: &'a str,
    date: String,
    text: &'a str,
}

pub fn blame(repository: &Repository, keys: &[PathBuf], request: &BlameRequest) -> Outcome<String> {
    match repository.kind {
        ProviderKind::Git => git_blame(repository, keys, request),
        ProviderKind::Svn => svn_blame(repository, keys, request),
    }
}

pub fn commit_of_line(line: &str) -> Option<&str> {
    let (margin, _) = line.split_once(BLAME_SEPARATOR)?;
    let id = margin.split_whitespace().next()?;
    let id = id.strip_prefix('r').unwrap_or(id);
    (!id.is_empty() && id.bytes().all(|byte| byte.is_ascii_hexdigit())).then_some(id)
}

fn format_lines(lines: &[BlameLine]) -> String {
    let author_width = lines.iter().map(|line| line.author.chars().count()).max().unwrap_or(0).min(20);
    let mut text = String::new();
    for line in lines {
        let author: String = line.author.chars().take(author_width).collect();
        text.push_str(&format!("{:<8}  {author:<author_width$}  {:<10}{BLAME_SEPARATOR}{}\n", line.id, line.date, line.text));
    }
    text
}

fn git_blame(repository: &Repository, keys: &[PathBuf], request: &BlameRequest) -> Outcome<String> {
    let output = Client::new(ProviderKind::Git, &repository.root, keys)
        .args(&["blame", "--porcelain"])
        .args(request.revision.as_deref().as_slice())
        .args(&["--", &request.path])
        .output()?;
    let text = String::from_utf8_lossy(&output);
    let mut authors: HashMap<&str, (&str, String)> = HashMap::new();
    let mut lines = Vec::new();
    let mut current = "";
    for line in text.lines() {
        if let Some(content) = line.strip_prefix('\t') {
            let (author, date) = authors.get(current).cloned().unwrap_or_default();
            let id = if current.bytes().all(|byte| byte == b'0') { "--------".to_owned() } else { current.chars().take(8).collect() };
            lines.push(BlameLine { id, author, date, text: content });
        }
        else if let Some(author) = line.strip_prefix("author ") {
            authors.entry(current).or_default().0 = author;
        }
        else if let Some(time) = line.strip_prefix("author-time ") {
            authors.entry(current).or_default().1 = time.parse().map(civil_date).unwrap_or_default();
        }
        else if line.len() > 40 && line.as_bytes()[40] == b' ' && line[..40].bytes().all(|byte| byte.is_ascii_hexdigit()) {
            current = &line[..40];
        }
    }
    Ok(format_lines(&lines))
}

fn svn_blame(repository: &Repository, keys: &[PathBuf], request: &BlameRequest) -> Outcome<String> {
    let svn = || Client::new(ProviderKind::Svn, &repository.root, keys);
    let target = match &request.revision {
        Some(revision) => format!("{}@{revision}", request.svn_url),
        None => super::svn::target(&request.path),
    };
    let annotations = svn().args(&["blame", "--xml", "--", &target]).output()?;
    let content = svn().args(&["cat", "--", &target]).output()?;
    let xml = String::from_utf8_lossy(&annotations);
    let document = roxmltree::Document::parse(&xml).map_err(|error| error.to_string())?;
    let content = String::from_utf8_lossy(&content);
    let entries: Vec<_> = document.descendants().filter(|node| node.has_tag_name("entry")).collect();
    let lines = entries
        .iter()
        .zip(content.lines())
        .map(|(entry, text)| {
            let commit = entry.children().find(|node| node.has_tag_name("commit"));
            let field = |name: &str| commit.and_then(|commit| commit.children().find(|node| node.has_tag_name(name))).and_then(|node| node.text()).unwrap_or("");
            BlameLine {
                id: commit.and_then(|commit| commit.attribute("revision")).map_or("-".to_owned(), |revision| format!("r{revision}")),
                author: field("author"),
                date: field("date").chars().take(10).collect(),
                text,
            }
        })
        .collect::<Vec<_>>();
    Ok(format_lines(&lines))
}

pub(super) fn civil_date(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400) + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days - era * 146_097;
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 { month_index + 3 } else { month_index - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

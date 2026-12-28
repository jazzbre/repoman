use super::process::Client;
use super::{Outcome, ProviderKind, Repository};
use std::path::{Path, PathBuf};

const POINTER_VERSION: &str = "version https://git-lfs.github.com/spec/v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LfsAction {
    Fetch,
    Pull,
    Prune,
    Lock,
    Unlock,
    ForceUnlock,
}

impl LfsAction {
    pub fn progress(self) -> &'static str {
        match self {
            Self::Fetch => "Fetching LFS objects",
            Self::Pull => "Pulling LFS objects",
            Self::Prune => "Pruning LFS objects",
            Self::Lock => "Locking files",
            Self::Unlock | Self::ForceUnlock => "Unlocking files",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct LfsLock {
    pub id: String,
    pub path: String,
    #[serde(default)]
    pub owner: LfsOwner,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
pub struct LfsOwner {
    #[serde(default)]
    pub name: String,
}

impl LfsLock {
    pub fn label(&self) -> String {
        format!("{}  ·  {}  ·  #{}", self.path, if self.owner.name.is_empty() { "unknown owner" } else { &self.owner.name }, self.id)
    }
}

fn git(root: &Path, keys: &[PathBuf]) -> Client {
    Client::new(ProviderKind::Git, root, keys)
}

pub const INSTALL_GUIDE: &str = if cfg!(windows) {
    "Git LFS is unavailable. Install Git LFS from git-lfs.com, run git lfs install, then refresh."
}
else if cfg!(target_os = "macos") {
    "Git LFS is unavailable. Run brew install git-lfs and git lfs install, then refresh."
}
else {
    "Git LFS is unavailable. Install git-lfs (Ubuntu: sudo apt install git-lfs), run git lfs install, then refresh."
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Availability {
    #[default]
    Unused,
    Available,
    Unavailable,
}

pub fn availability(root: &Path) -> Availability {
    let uses_lfs = std::fs::read_to_string(root.join(".gitattributes")).is_ok_and(|attributes| {
        attributes.lines().map(str::trim_start).any(|line| {
            !line.starts_with('#') && line.split_whitespace().any(|field| field == "filter=lfs")
        })
    });
    if !uses_lfs {
        return Availability::Unused;
    }
    if git(root, &[]).args(&["lfs", "version"]).output().is_ok() {
        Availability::Available
    }
    else {
        Availability::Unavailable
    }
}

pub fn locks(repository: &Repository, keys: &[PathBuf]) -> Outcome<Vec<LfsLock>> {
    let output = git(&repository.root, keys).args(&["lfs", "locks", "--json"]).output()?;
    serde_json::from_slice(&output).map_err(|error| format!("Could not read the LFS lock list: {error}"))
}

pub fn apply(repository: &Repository, keys: &[PathBuf], action: LfsAction, paths: &[&str]) -> Outcome<String> {
    let arguments: &[&str] = match action {
        LfsAction::Fetch => &["lfs", "fetch"],
        LfsAction::Pull => &["lfs", "pull"],
        LfsAction::Prune => &["lfs", "prune"],
        LfsAction::Lock => &["lfs", "lock", "--"],
        LfsAction::Unlock => &["lfs", "unlock", "--"],
        LfsAction::ForceUnlock => &["lfs", "unlock", "--force", "--"],
    };
    let per_path = matches!(action, LfsAction::Lock | LfsAction::Unlock | LfsAction::ForceUnlock);
    if per_path && paths.is_empty() {
        return Err("Select files first.".into());
    }
    if per_path {
        for path in paths {
            git(&repository.root, keys).args(arguments).args(&[path]).output()?;
        }
    }
    else {
        git(&repository.root, keys).args(arguments).output()?;
    }
    let files = if paths.len() == 1 { paths[0].to_owned() } else { format!("{} files", paths.len()) };
    Ok(match action {
        LfsAction::Fetch => "Fetched LFS objects.".into(),
        LfsAction::Pull => "Pulled LFS objects.".into(),
        LfsAction::Prune => "Pruned old LFS objects.".into(),
        LfsAction::Lock => format!("Locked {files}."),
        LfsAction::Unlock | LfsAction::ForceUnlock => format!("Unlocked {files}."),
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Object {
    pub(super) oid: String,
    pub(super) size: u64,
}

impl Object {
    fn parse(lines: &[&str]) -> Option<Self> {
        let [POINTER_VERSION, hash, size] = lines else {
            return None;
        };
        let oid = hash.strip_prefix("oid sha256:")?;
        if oid.len() != 64 || !oid.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        Some(Self { oid: oid.to_ascii_lowercase(), size: size.strip_prefix("size ")?.parse().ok()? })
    }

    pub(super) fn location(&self, media: &Path) -> PathBuf {
        media.join(&self.oid[..2]).join(&self.oid[2..4]).join(&self.oid)
    }

    pub(super) fn available(&self, media: &Path) -> bool {
        self.location(media).symlink_metadata().is_ok_and(|info| info.is_file() && info.len() == self.size)
    }
}

pub(super) fn pointers(patch: &str) -> Option<[Option<Object>; 2]> {
    if patch.len() > 8192 || !patch.contains(POINTER_VERSION) {
        return None;
    }
    let mut lines = patch.lines().skip_while(|line| !line.starts_with("@@ "));
    lines.next()?;
    let mut sides = [Vec::new(), Vec::new()];
    for line in lines {
        let (marker, body) = line.split_at_checked(1)?;
        match marker {
            " " | "+" | "-" => {
                if marker != "+" {
                    sides[0].push(body);
                }
                if marker != "-" {
                    sides[1].push(body);
                }
            }
            _ => return None,
        }
    }
    let mut objects = [None, None];
    for (index, side) in sides.iter().enumerate() {
        if !side.is_empty() {
            objects[index] = Some(Object::parse(side)?);
        }
    }
    objects.iter().any(Option::is_some).then_some(objects)
}

pub(super) fn media_directory(root: &Path) -> Outcome<PathBuf> {
    let output = git(root, &[]).args(&["lfs", "env"]).output()?;
    String::from_utf8_lossy(&output).lines().find_map(|line| line.strip_prefix("LocalMediaDir="))
        .filter(|path| !path.is_empty()).map(|path| root.join(path)).ok_or_else(|| INSTALL_GUIDE.into())
}

pub(super) fn download(root: &Path, keys: &[PathBuf], objects: &[Option<Object>; 2]) -> Outcome<()> {
    let media = media_directory(root)?;
    for object in objects.iter().flatten().filter(|item| !item.available(&media)) {
        let pointer = format!("{POINTER_VERSION}\noid sha256:{}\nsize {}\n", object.oid, object.size);
        git(root, keys).args(&["lfs", "smudge"]).input_to_cache(pointer.as_bytes())?;
        if !object.available(&media) {
            return Err("Object still missing. Check Git LFS filters and remote access.".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchanged_size_belongs_to_both_pointers() {
        let old = "a".repeat(64);
        let new = "b".repeat(64);
        let patch = format!("@@ -1,3 +1,3 @@\n {POINTER_VERSION}\n-oid sha256:{old}\n+oid sha256:{new}\n size 77\n");
        assert_eq!(pointers(&patch), Some([Some(Object { oid: old, size: 77 }), Some(Object { oid: new, size: 77 })]));
    }

    #[test]
    fn additions_and_deletions_keep_the_absent_side_empty() {
        let hash = "c".repeat(64);
        for (marker, absent) in [('+', 0), ('-', 1)] {
            let patch = format!("@@ -1 +1 @@\n{marker}{POINTER_VERSION}\n{marker}oid sha256:{hash}\n{marker}size 0\n");
            let parsed = pointers(&patch).unwrap();
            assert!(parsed[absent].is_none());
            assert_eq!(parsed[1 - absent].as_ref().unwrap().size, 0);
            assert!(pointers(&patch.replace(&hash, &"../x".repeat(16))).is_none());
            assert!(pointers(&format!("{patch} extra line\n")).is_none());
        }
    }
}

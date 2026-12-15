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

fn readable_size(bytes: u64) -> String {
    let mut size = bytes as f64;
    for unit in ["bytes", "KB", "MB", "GB"] {
        if size < 1024.0 || unit == "GB" {
            return if unit == "bytes" { format!("{bytes} bytes") } else { format!("{size:.1} {unit}") };
        }
        size /= 1024.0;
    }
    unreachable!()
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Object {
    oid: String,
    size: u64,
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

    fn location(&self, media: &Path) -> PathBuf {
        media.join(&self.oid[..2]).join(&self.oid[2..4]).join(&self.oid)
    }

    fn available(&self, media: &Path) -> bool {
        self.location(media).symlink_metadata().is_ok_and(|info| info.is_file() && info.len() == self.size)
    }
}

fn pointers(patch: &str) -> Option<[Option<Object>; 2]> {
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

#[derive(PartialEq, Eq)]
pub struct Picture {
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u8>,
}

impl Picture {
    fn decode(bytes: &[u8]) -> Option<Self> {
        let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(128 << 20);
        reader.limits(limits);
        let image = reader.decode().ok()?;
        let mut bitmap = if image.width().max(image.height()) > 1600 {
            image.thumbnail(1600, 1600).into_rgba8()
        }
        else {
            image.into_rgba8()
        };
        for (x, y, pixel) in bitmap.enumerate_pixels_mut() {
            let background = if (x / 8 + y / 8) % 2 == 0 { 180 } else { 225 };
            let alpha = pixel[3] as u16;
            for channel in &mut pixel.0[..3] {
                *channel = ((*channel as u16 * alpha + background * (255 - alpha)) / 255) as u8;
            }
            #[cfg(windows)]
            pixel.0.swap(0, 2);
            pixel[3] = 255;
        }
        Some(Self { width: bitmap.width() as i32, height: bitmap.height() as i32, pixels: bitmap.into_raw() })
    }

    pub fn fit(&self, left: i32, width: i32, height: i32) -> (i32, i32, i32, i32) {
        let scale = (width as f64 / self.width as f64).min(height as f64 / self.height as f64);
        let w = (self.width as f64 * scale) as i32;
        let h = (self.height as f64 * scale) as i32;
        (left + (width - w) / 2, (height - h) / 2, w, h)
    }
}

#[derive(PartialEq, Eq)]
pub struct Preview {
    objects: [Option<Object>; 2],
    extension: String,
    pub missing: bool,
    pub pictures: Option<[Picture; 2]>,
}

fn media_directory(root: &Path) -> Outcome<PathBuf> {
    let output = git(root, &[]).args(&["lfs", "env"]).output()?;
    String::from_utf8_lossy(&output).lines().find_map(|line| line.strip_prefix("LocalMediaDir="))
        .filter(|path| !path.is_empty()).map(|path| root.join(path)).ok_or_else(|| INSTALL_GUIDE.into())
}

fn preview_text(bytes: &[u8]) -> Option<&str> {
    if bytes.len() > 4 << 20 || bytes.contains(&0) {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    (text.lines().take(100_001).count() <= 100_000).then_some(text)
}

pub fn preview(repository: &Repository, path: &str, patch: &str) -> Option<(Preview, String)> {
    if repository.kind != ProviderKind::Git {
        return None;
    }
    let objects = pointers(patch)?;
    let media = media_directory(&repository.root).ok();
    let missing = objects.iter().flatten().any(|object| !media.as_ref().is_some_and(|dir| object.available(dir)));
    let extension = Path::new(path).extension().and_then(|value| value.to_str())
        .filter(|value| value.len() <= 32 && value.bytes().all(|byte| byte.is_ascii_alphanumeric())).unwrap_or_default().to_owned();
    let mut preview = Preview { objects, extension, missing, pictures: None };
    let mut text = String::new();
    let [old, new] = preview.objects.each_ref().map(|object| object.as_ref().map_or(0, |item| item.size));
    let delta = if new >= old { '+' } else { '-' };
    text.push_str(&format!("@@ -1,1 +1,1 @@ Git LFS  {delta}{}\n", readable_size(new.abs_diff(old))));
    for (marker, object) in ['-', '+'].into_iter().zip(&preview.objects) {
        if let Some(object) = object {
            text.push_str(&format!("{marker}LFS object ({})  {}\n", readable_size(object.size), &object.oid[..12]));
        }
    }
    if missing {
        text.push_str(" LFS content missing locally. Click Download to retrieve it.\n");
    }
    else if let Some(media) = media {
        let read = |object: &Option<Object>| -> Option<Vec<u8>> {
            use std::io::Read;
            let Some(object) = object else {
                return Some(Vec::new());
            };
            if object.size > 32 << 20 {
                return None;
            }
            let mut bytes = Vec::new();
            std::fs::File::open(object.location(&media)).ok()?.take(object.size).read_to_end(&mut bytes).ok()?;
            (bytes.len() as u64 == object.size).then_some(bytes)
        };
        if let [Some(before), Some(after)] = preview.objects.each_ref().map(read) {
            if let (Some(left), Some(right)) = (preview_text(&before), preview_text(&after)) {
                let diff = similar::TextDiff::configure().timeout(std::time::Duration::from_millis(300)).diff_lines(left, right);
                for hunk in diff.unified_diff().iter_hunks() {
                    use std::fmt::Write;
                    let _ = write!(text, "{hunk}");
                    if text.len() > super::PREVIEW_LIMIT {
                        let mut end = super::PREVIEW_LIMIT;
                        while !text.is_char_boundary(end) {
                            end -= 1;
                        }
                        text.truncate(end);
                        text.push_str("\n[Preview truncated]");
                        break;
                    }
                }
                return Some((preview, text));
            }
            if let (Some(left), Some(right)) = (Picture::decode(&before), Picture::decode(&after)) {
                preview.pictures = Some([left, right]);
            }
        }
    }
    Some((preview, text))
}

impl Preview {
    pub fn action(&self) -> super::Action {
        if self.missing {
            super::Action::DownloadLfs
        }
        else {
            super::Action::ExternalDiff
        }
    }

    pub fn button(&self) -> Option<&'static str> {
        if self.missing {
            Some("Download")
        }
        else {
            self.objects.iter().all(Option::is_some).then_some("External diff")
        }
    }

    pub fn run(&self, repository: &Repository, keys: &[PathBuf]) -> Outcome<String> {
        let root = &repository.root;
        let media = media_directory(root)?;
        if self.missing {
            for object in self.objects.iter().flatten().filter(|item| !item.available(&media)) {
                let pointer = format!("{POINTER_VERSION}\noid sha256:{}\nsize {}\n", object.oid, object.size);
                git(root, keys).args(&["lfs", "smudge"]).input_to_cache(pointer.as_bytes())?;
                if !object.available(&media) {
                    return Err("Object still missing. Check Git LFS filters and remote access.".into());
                }
            }
            return Ok("Downloaded LFS content.".into());
        }
        let tool = git(root, &[]).args(&["config", "--get", "diff.tool"]).output().unwrap_or_default();
        if tool.is_empty() {
            return Err("Set Git's diff.tool to your comparison tool first.".into());
        }
        let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        let paths = ["before", "after"].map(|name| directory.path().join(name).with_extension(&self.extension));
        for (object, path) in self.objects.iter().zip(&paths) {
            let object = object.as_ref().filter(|object| object.available(&media)).ok_or("Missing LFS content.")?;
            std::fs::copy(object.location(&media), path).map_err(|error| error.to_string())?;
        }
        git(root, &[]).args(&["difftool", "--no-prompt", "--no-index", "--", &paths[0].to_string_lossy(), &paths[1].to_string_lossy()]).diff_output()?;
        Ok("Compared LFS content.".into())
    }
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

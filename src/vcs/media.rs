use super::lfs::{self, Object};
use super::process::Client;
use super::{Outcome, ProviderKind, Repository};
use std::path::{Path, PathBuf};

const IMAGE_EXTENSIONS: [&str; 10] = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "tga", "tif", "tiff", "ico"];
const SIDE_LIMIT: u64 = 32 << 20;

pub enum Origin {
    Working,
    Committed,
    Svn([String; 2]),
}

#[derive(PartialEq, Eq)]
enum Content {
    Lfs(Object),
    Bytes(Vec<u8>),
}

#[derive(PartialEq, Eq)]
pub struct Picture {
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u8>,
    dimensions: (u32, u32),
}

impl Picture {
    const ABSENT: Self = Self { width: 0, height: 0, pixels: Vec::new(), dimensions: (0, 0) };

    fn decode(bytes: &[u8], extension: &str) -> Option<Self> {
        let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
        if reader.format().is_none() {
            reader.set_format(image::ImageFormat::from_extension(extension)?);
        }
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(128 << 20);
        reader.limits(limits);
        let image = reader.decode().ok()?;
        let dimensions = (image.width(), image.height());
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
        Some(Self { width: bitmap.width() as i32, height: bitmap.height() as i32, pixels: bitmap.into_raw(), dimensions })
    }

    pub fn fit(&self, left: i32, width: i32, height: i32) -> (i32, i32, i32, i32) {
        if self.width <= 0 || self.height <= 0 {
            return (left, 0, 0, 0);
        }
        let scale = (width as f64 / self.width as f64).min(height as f64 / self.height as f64);
        let w = (self.width as f64 * scale) as i32;
        let h = (self.height as f64 * scale) as i32;
        (left + (width - w) / 2, (height - h) / 2, w, h)
    }
}

#[derive(PartialEq, Eq)]
pub struct Preview {
    contents: [Option<Content>; 2],
    extension: String,
    pub missing: bool,
    pub pictures: Option<[Picture; 2]>,
    pub captions: [String; 2],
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

fn preview_text(bytes: &[u8]) -> Option<&str> {
    if bytes.len() > 4 << 20 || bytes.contains(&0) {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    (text.lines().take(100_001).count() <= 100_000).then_some(text)
}

fn text_side(side: &Option<Vec<u8>>) -> Option<&str> {
    side.as_deref().map_or(Some(""), preview_text)
}

fn append_text_diff(text: &mut String, before: &str, after: &str) {
    use std::fmt::Write;
    let diff = similar::TextDiff::configure().timeout(std::time::Duration::from_millis(300)).diff_lines(before, after);
    for hunk in diff.unified_diff().iter_hunks() {
        let _ = write!(text, "{hunk}");
        if text.len() > super::PREVIEW_LIMIT {
            let mut end = super::PREVIEW_LIMIT;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            text.push_str("\n[Preview truncated]");
            return;
        }
    }
}

fn header(text: &mut String, title: &str, sizes: [Option<u64>; 2]) {
    let [old, new] = sizes.map(Option::unwrap_or_default);
    let delta = if new >= old { '+' } else { '-' };
    text.push_str(&format!("@@ -1,1 +1,1 @@ {title}  {delta}{}\n", readable_size(new.abs_diff(old))));
}

fn read_limited(path: &Path, size: u64) -> Option<Vec<u8>> {
    use std::io::Read;
    if size > SIDE_LIMIT {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(size).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 == size).then_some(bytes)
}

fn read_working(repository: &Repository, path: &str) -> Option<Vec<u8>> {
    let location = repository.root.join(path);
    let metadata = location.symlink_metadata().ok().filter(|info| info.is_file())?;
    read_limited(&location, metadata.len())
}

fn command_bytes(repository: &Repository, arguments: &[&str]) -> Option<Vec<u8>> {
    Client::new(repository.kind, &repository.root, &[]).args(arguments).output().ok().filter(|bytes| bytes.len() as u64 <= SIDE_LIMIT)
}

fn git_blob_names(patch: &str) -> Option<[&str; 2]> {
    let line = patch.lines().take_while(|line| !line.starts_with("@@")).find_map(|line| line.strip_prefix("index "))?;
    let (old, new) = line.split_whitespace().next()?.split_once("..")?;
    Some([old, new])
}

fn image_sides(repository: &Repository, path: &str, patch: &str, origin: &Origin) -> [Option<Vec<u8>>; 2] {
    if patch.starts_with("Binary file (") {
        return [None, read_working(repository, path)];
    }
    if let Origin::Svn(targets) = origin {
        return targets.each_ref().map(|target| command_bytes(repository, &["cat", "--", target]));
    }
    if repository.kind == ProviderKind::Svn {
        return [command_bytes(repository, &["cat", "--", &format!("{path}@BASE")]), read_working(repository, path)];
    }
    let Some(names) = git_blob_names(patch) else {
        return [None, None];
    };
    let mut sides = names.map(|name| {
        (!name.bytes().all(|byte| byte == b'0')).then(|| command_bytes(repository, &["cat-file", "blob", name])).flatten()
    });
    if matches!(origin, Origin::Working) && sides[1].is_none() && !names[1].bytes().all(|byte| byte == b'0') {
        sides[1] = read_working(repository, path);
    }
    sides
}

fn pictures(sides: &[Option<&[u8]>; 2], extension: &str) -> Option<[Picture; 2]> {
    if sides.iter().all(Option::is_none) {
        return None;
    }
    let [before, after] = sides.map(|side| side.map_or(Some(Picture::ABSENT), |bytes| Picture::decode(bytes, extension)));
    Some([before?, after?])
}

fn lfs_preview(repository: &Repository, objects: [Option<Object>; 2], extension: String) -> (Preview, String) {
    let media = lfs::media_directory(&repository.root).ok();
    let missing = objects.iter().flatten().any(|object| !media.as_ref().is_some_and(|folder| object.available(folder)));
    let mut text = String::new();
    header(&mut text, "Git LFS", objects.each_ref().map(|object| object.as_ref().map(|item| item.size)));
    let captions = objects.each_ref().map(|object| object.as_ref().map_or(String::new(), |item| format!("LFS object ({})", readable_size(item.size))));
    for ((marker, object), caption) in ['-', '+'].into_iter().zip(&objects).zip(&captions) {
        if let Some(object) = object {
            text.push_str(&format!("{marker}{caption}  {}\n", &object.oid[..12]));
        }
    }
    let mut preview = Preview { contents: objects.map(|object| object.map(Content::Lfs)), extension, missing, pictures: None, captions };
    if missing {
        text.push_str(" LFS content missing locally. Click Download to retrieve it.\n");
        return (preview, text);
    }
    let Some(media) = media else {
        return (preview, text);
    };
    let read = |content: &Option<Content>| match content {
        Some(Content::Lfs(object)) => read_limited(&object.location(&media), object.size).map(Some),
        _ => Some(None),
    };
    let [Some(before), Some(after)] = preview.contents.each_ref().map(read) else {
        return (preview, text);
    };
    if let (Some(left), Some(right)) = (text_side(&before), text_side(&after)) {
        append_text_diff(&mut text, left, right);
        return (preview, text);
    }
    preview.pictures = pictures(&[before.as_deref(), after.as_deref()], &preview.extension);
    (preview, text)
}

fn image_preview(repository: &Repository, path: &str, patch: &str, origin: &Origin, extension: String) -> (Preview, String) {
    let sides = image_sides(repository, path, patch, origin);
    let pictures = pictures(&sides.each_ref().map(Option::as_deref), &extension);
    let mut text = String::new();
    header(&mut text, "Image", sides.each_ref().map(|side| side.as_ref().map(|bytes| bytes.len() as u64)));
    let label = extension.to_ascii_uppercase();
    let captions = [0, 1].map(|index| {
        let Some(bytes) = &sides[index] else {
            return String::new();
        };
        let size = readable_size(bytes.len() as u64);
        match pictures.as_ref().map(|items| items[index].dimensions) {
            Some((width, height)) => format!("{label} image {width} × {height}  ({size})"),
            None => format!("{label} image  ({size})"),
        }
    });
    for (marker, caption) in ['-', '+'].into_iter().zip(&captions).filter(|(_, caption)| !caption.is_empty()) {
        text.push_str(&format!("{marker}{caption}\n"));
    }
    if sides.iter().all(Option::is_none) {
        text.push_str(" Image content is unavailable.\n");
    }
    let contents = sides.map(|side| side.map(Content::Bytes));
    (Preview { contents, extension, missing: false, pictures, captions }, text)
}

fn is_binary_patch(patch: &str) -> bool {
    patch.starts_with("Binary file (")
        || patch.lines().any(|line| line.starts_with("Binary files ") || line == "Cannot display: file marked as a binary type.")
}

pub fn preview(repository: &Repository, path: &str, patch: &str, origin: &Origin) -> Option<(Preview, String)> {
    let extension = Path::new(path).extension().and_then(|value| value.to_str())
        .filter(|value| value.len() <= 32 && value.bytes().all(|byte| byte.is_ascii_alphanumeric())).unwrap_or_default().to_ascii_lowercase();
    if repository.kind == ProviderKind::Git {
        if let Some(objects) = lfs::pointers(patch) {
            return Some(lfs_preview(repository, objects, extension));
        }
    }
    if !IMAGE_EXTENSIONS.contains(&extension.as_str()) || !is_binary_patch(patch) {
        return None;
    }
    Some(image_preview(repository, path, patch, origin, extension))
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
            self.contents.iter().all(Option::is_some).then_some("External diff")
        }
    }

    pub fn run(&self, repository: &Repository, keys: &[PathBuf]) -> Outcome<String> {
        let root = &repository.root;
        if self.missing {
            let objects = self.contents.each_ref().map(|content| match content {
                Some(Content::Lfs(object)) => Some(object.clone()),
                _ => None,
            });
            lfs::download(root, keys, &objects)?;
            return Ok("Downloaded LFS content.".into());
        }
        let git = || Client::new(ProviderKind::Git, root, &[]);
        let tool = git().args(&["config", "--get", "diff.tool"]).output().unwrap_or_default();
        if tool.is_empty() {
            return Err("Set Git's diff.tool to your comparison tool first.".into());
        }
        let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        let paths = ["before", "after"].map(|name| directory.path().join(name).with_extension(&self.extension));
        for (content, path) in self.contents.iter().zip(&paths) {
            match content {
                Some(Content::Lfs(object)) => {
                    let media = lfs::media_directory(root)?;
                    if !object.available(&media) {
                        return Err("Missing LFS content.".into());
                    }
                    std::fs::copy(object.location(&media), path).map_err(|error| error.to_string())?;
                }
                Some(Content::Bytes(bytes)) => {
                    std::fs::write(path, bytes).map_err(|error| error.to_string())?;
                }
                None => return Err("Both versions are needed for an external diff.".into()),
            }
        }
        git().args(&["difftool", "--no-prompt", "--no-index", "--", &paths[0].to_string_lossy(), &paths[1].to_string_lossy()]).diff_output()?;
        Ok("Opened the external diff.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blob_names_come_from_the_index_line() {
        let patch = "diff --git a/a.png b/a.png\nindex 1234567..0000000 100644\nBinary files a/a.png and /dev/null differ\n";
        assert_eq!(git_blob_names(patch), Some(["1234567", "0000000"]));
        assert!(is_binary_patch(patch));
        assert!(!is_binary_patch("@@ -1 +1 @@\n-a\n+b\n"));
    }

    #[test]
    fn targa_decodes_by_extension() {
        let targa = [0u8, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 24, 0, 0, 0, 255];
        let picture = Picture::decode(&targa, "tga").unwrap();
        assert_eq!(picture.dimensions, (1, 1));
        assert!(Picture::decode(&targa, "png").is_none());
        assert_eq!(Picture::ABSENT.fit(5, 100, 100), (5, 0, 0, 0));
    }
}

mod browser;
mod dialogs;
mod preview;
pub mod ssh;
pub use dialogs::{ask, choose_font};
pub use preview::FormattedDiff;

use super::controls::*;
use super::working_files::WorkingFiles;
use crate::settings::{Appearance, RecentSearch, SearchBox, SessionLayout, Settings};
use crate::vcs::{Action, Outcome, ProviderKind};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ffi::{c_char, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, OnceLock};
use std::time::Instant;

extern "C" {
    fn repoman_run();
    fn repoman_request(request: *const c_char) -> *mut c_char;
    fn repoman_release(response: *mut c_char);
}

// Swift owns the response until release. Requests are copied before dispatch to AppKit.
fn request(value: Value) -> Value {
    let encoded = CString::new(value.to_string()).unwrap();
    unsafe {
        let response = repoman_request(encoded.as_ptr());
        let value = serde_json::from_slice(CStr::from_ptr(response).to_bytes());
        repoman_release(response);
        value.expect("AppKit returned invalid JSON")
    }
}

static EVENTS: OnceLock<mpsc::Sender<Value>> = OnceLock::new();

#[no_mangle]
unsafe extern "C" fn repoman_event(message: *const c_char) {
    if let Ok(value) = serde_json::from_slice(CStr::from_ptr(message).to_bytes()) {
        let _ = EVENTS.get().unwrap().send(value);
    }
}

pub fn run() {
    if let Some(success) = ssh::askpass() {
        std::process::exit(i32::from(!success));
    }
    let home = PathBuf::from(std::env::var_os("HOME").expect("Missing home directory"));
    let mut paths: Vec<_> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    for path in ["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"] {
        if !paths.iter().any(|entry| entry == Path::new(path)) {
            paths.insert(0, path.into());
        }
    }
    std::env::set_var("PATH", std::env::join_paths(paths).unwrap());
    let (sender, receiver) = mpsc::channel();
    EVENTS.set(sender).unwrap();
    std::thread::spawn(move || {
        let mut window = Window::new(receiver);
        window.set_appearance(&Appearance::default());
        super::desktop::run(window, home.join("Library/Application Support/RepoMan"));
        request(json!(["exit"]));
    });
    unsafe { repoman_run() }
}

#[no_mangle]
pub extern "C" fn repoman_splash(length: &mut usize) -> *const u8 {
    let artwork = include_bytes!("../splash.bmp");
    *length = artwork.len();
    artwork.as_ptr()
}

pub struct Window {
    receiver: mpsc::Receiver<Value>,
    enabled: RefCell<HashMap<i32, bool>>,
    snapshot: Option<Arc<WorkingFiles>>,
    browser: browser::BrowserView,
    preview: preview::PreviewView,
    context: RefCell<Vec<ContextCommand>>,
    startup_paths: RefCell<Vec<PathBuf>>,
}

type Point = (i32, i32);

impl Window {
    fn new(receiver: mpsc::Receiver<Value>) -> Self {
        Self {
            receiver,
            enabled: Default::default(),
            snapshot: None,
            browser: Default::default(),
            preview: Default::default(),
            context: Default::default(),
            startup_paths: RefCell::new(
                std::env::args_os()
                    .skip(1)
                    .filter(|path| !path.to_string_lossy().starts_with("-psn_"))
                    .map(PathBuf::from)
                    .collect(),
            ),
        }
    }
    pub fn next_event(&self) -> Option<Event> {
        loop {
            let event = self.receiver.recv().ok()?;
            let control = event[1].as_i64().unwrap_or_default() as i32;
            let row = event[2].as_u64().unwrap_or_default() as usize;
            return Some(match event[0].as_str()? {
                "command" => Event::Command(control),
                "wake" => Event::Wake,
                "render" if self.rendering_diff() => Event::RenderDiff,
                "lineAction" => {
                    if event[5].as_u64() != Some(self.preview.generation.get()) {
                        continue;
                    }
                    let Some(command) = ContextCommand::from_id(event[3].as_i64().unwrap_or_default() as i32) else {
                        continue;
                    };
                    if matches!(command, ContextCommand::PrimaryLines | ContextCommand::DiscardLines) {
                        let ready = if event[4] == true {
                            self.target_hovered_block(control, row).is_some()
                        }
                        else {
                            self.patch_context(control, None).is_some()
                        };
                        if !ready {
                            continue;
                        }
                    }
                    else if !self.conflict_context(Some((row as i32, 0))) {
                        continue;
                    }
                    Event::Command(command as i32)
                }
                "close" => Event::Close,
                "layout" => Event::SessionLayoutChanged,
                "return" => Event::ReturnedToApp,
                "paste" => Event::PasteCommitText(control),
                "remember" => Event::RememberSearch(search_controls(control)?.search),
                "context" => Event::Context {
                    control,
                    point: Some((row as i32, 0)),
                    shortcut: None,
                },
                "shortcut" => {
                    let shortcut = match event[2].as_str() {
                        Some("prepare") => ContextCommand::Prepare,
                        Some("unstage") => ContextCommand::Unstage,
                        Some("delete") => ContextCommand::DeleteFromDisk,
                        Some("copy") => ContextCommand::CopyPath,
                        Some("full") => ContextCommand::CopyFullPath,
                        Some("branch") => ContextCommand::CopyBranch,
                        Some("submodule") => ContextCommand::OpenSubmodule,
                        Some("revision") => ContextCommand::CopyRevision,
                        Some("paste") => ContextCommand::PastePatch,
                        _ => continue,
                    };
                    Event::Context {
                        control,
                        point: None,
                        shortcut: Some(shortcut),
                    }
                }
                "select" => Event::Selection(control),
                "toggle" if control == REFS => Event::ToggleReferenceGroup {
                    row,
                    expand: event[3].as_bool(),
                },
                "toggle" => {
                    let group = usize::from(control == STAGED);
                    let Some(files) = &self.snapshot else { continue };
                    let Some(folder) = files.rows[group].get(row).and_then(|entry| entry.folder.as_ref()) else {
                        continue;
                    };
                    let expanded = !files.collapsed[group].contains(folder.as_ref());
                    if event[3].as_bool() == Some(expanded) {
                        continue;
                    }
                    Event::ToggleFolder(files.clone(), group, folder.to_string())
                }
                "folders" => Event::FoldersDropped(serde_json::from_value(event[1].clone()).unwrap_or_default()),
                "patch" => Event::PatchDropped(event[1].as_str()?.into()),
                "copy" => Event::CopyDiff {
                    control,
                    as_diff: event[2] == true,
                },
                _ => continue,
            });
        }
    }
    pub fn waker(&self) -> impl Fn() + Send + Sync + 'static {
        || {
            let _ = EVENTS.get().unwrap().send(json!(["wake"]));
        }
    }
    pub fn show(&self) {
        request(json!(["show", env!("REPOMAN_BUILD_VERSION")]));
    }
    pub fn reveal(&self) {
        request(json!(["reveal"]));
    }
    pub fn session_layout(&self) -> SessionLayout {
        serde_json::from_value(request(json!(["layout"]))).unwrap_or_default()
    }
    pub fn restore_session_layout(&self, saved: SessionLayout, _startup: SessionLayout) {
        request(json!(["restore", saved]));
    }
    pub fn accept_repository_drops(&self, enabled: bool) {
        request(json!(["drops", enabled]));
        if enabled && !self.startup_paths.borrow().is_empty() {
            let _ = EVENTS
                .get()
                .unwrap()
                .send(json!(["folders", self.startup_paths.take()]));
        }
    }
    pub fn set_appearance(&mut self, appearance: &Appearance) {
        use crate::settings::ColorScheme;
        use crate::ui::palette::{DARK, LIGHT, REPO};
        use crate::vcs::history::LabelKind;
        let colors = match appearance.scheme {
            ColorScheme::Dark => &DARK,
            ColorScheme::Light => &LIGHT,
            ColorScheme::Repo => &REPO,
        };
        let chips = [LabelKind::Current, LabelKind::Branch, LabelKind::Remote, LabelKind::Tag]
            .map(|kind| colors.reference_chip(kind));
        request(json!([
            "appearance", appearance, colors, colors.head_row(), colors.changed_words(), colors.graph_colors(), chips, colors.conflict_colors()
        ]));
    }
    pub fn enable(&self, id: i32, enabled: bool) {
        if self.enabled.borrow_mut().insert(id, enabled) != Some(enabled) {
            request(json!(["enable", id, enabled]));
        }
    }
    pub fn menu_enabled(&self, id: i32, enabled: bool) {
        self.enable(id, enabled);
    }
    pub fn command_enabled(&self, id: i32) -> bool {
        let control = match id {
            COMMIT_AND_PUSH => COMMIT,
            FILE_OPEN => REVISION_FILES,
            VIEW_LIST..=SORT_DESCENDING => FILE_LIST_MENU,
            SHOW_STASHES..=FIRST_PARENT | SEARCH_RANGE_FIRST..=SEARCH_CONTENTS => HISTORY_MENU,
            IGNORE_WHITESPACE => return self.command_enabled(FILE_LIST_MENU) || self.command_enabled(HISTORY_MENU),
            _ => search_controls(id).map_or(id, |controls| controls.field),
        };
        self.enabled.borrow().get(&control).copied().unwrap_or(true)
    }
    pub fn text(&self, id: i32) -> String {
        request(json!(["text", id])).as_str().unwrap_or_default().into()
    }
    pub fn set_text(&self, id: i32, text: &str) {
        request(json!(["set", id, text]));
    }
    pub fn status(&self, text: &str) {
        self.set_text(STATUS, text);
    }
    pub fn focus(&self, id: i32) {
        request(json!(["focus", id]));
        if search_controls(id).is_some() {
            let _ = EVENTS.get().unwrap().send(json!(["command", id]));
        }
    }
    pub fn edit_selection(&self, id: i32) -> (u32, u32) {
        serde_json::from_value(request(json!(["range", id]))).unwrap_or_default()
    }
    pub fn insert_text(&self, id: i32, text: &str, append: bool) {
        request(json!(["insert", id, text, append]));
    }
    pub fn visible(&self, id: i32, visible: bool) {
        request(json!(["visible", id, visible]));
    }
    pub fn items(&self, id: i32, labels: impl Iterator<Item = String>, active: Option<usize>) {
        request(json!(["items", id, labels.collect::<Vec<_>>(), active]));
    }
    pub fn index(&self, id: i32) -> Option<usize> {
        request(json!(["index", id])).as_u64().map(|number| number as usize)
    }
    pub fn show_activity(
        &self,
        repositories: Vec<Option<Instant>>,
        workspaces: Vec<Option<Instant>>,
        modified: Vec<bool>,
    ) {
        let busy = |jobs: Vec<Option<Instant>>| jobs.iter().map(Option::is_some).collect::<Vec<_>>();
        request(json!(["activity", busy(repositories), busy(workspaces), modified]));
    }
    pub fn show_single_message_box(&self, single: bool) {
        self.visible(MESSAGE, !single);
        request(json!(["check", SINGLE_MESSAGE_BOX, single]));
    }
    pub fn show_commit_options(&self, amend: bool, push: bool) {
        request(json!(["check", AMEND, amend]));
        request(json!(["check", PUSH_AFTER_COMMIT, push]));
    }
    pub fn show_sequence(&self, sequence: Option<(&str, bool)>) {
        request(json!(["sequence", sequence]));
    }
    pub fn show_search(&self, search: SearchBox, regex: bool, invalid: bool) {
        let controls = &SEARCH_CONTROLS[search as usize];
        request(json!(["search", controls.field, controls.regex, regex, invalid]));
    }
    pub fn show_recent_searches(&self, field: i32, recent: &[RecentSearch]) {
        let entries: Vec<_> = recent
            .iter()
            .enumerate()
            .map(|(index, entry)| json!([RECENT_SEARCH_PICK + index as i32, entry.text, true, entry.regex]))
            .collect();
        request(json!(["menu", field, entries]));
    }
    fn options(&self, control: i32, settings: &Settings, kind: ProviderKind, items: &[(i32, &str)]) {
        let entries: Vec<_> = items
            .iter()
            .filter_map(|&(id, title)| {
                let option = view_option(id)?;
                Some(json!([id, title, option.available(kind), option.checked(settings)]))
            })
            .collect();
        request(json!(["menu", control, entries]));
    }
    pub fn show_file_list_menu(&self, settings: &Settings, kind: ProviderKind) {
        self.options(
            FILE_LIST_MENU,
            settings,
            kind,
            &[
                (VIEW_TREE, "Tree"),
                (VIEW_LIST, "List"),
                (HIDE_UNTRACKED, "Hide Untracked Files"),
                (SHOW_IGNORED, "Show Ignored Files"),
                (SORT_PATH, "Sort by Path"),
                (SORT_FILENAME, "Sort by Filename"),
                (SORT_STATUS, "Sort by Status"),
                (SORT_EXTENSION, "Sort by Extension"),
                (SORT_DESCENDING, "Descending"),
                (IGNORE_WHITESPACE, "Ignore Whitespace in Diffs"),
            ],
        );
    }
    pub fn show_history_menu(&self, settings: &Settings, kind: ProviderKind) {
        self.options(
            HISTORY_MENU,
            settings,
            kind,
            &[
                (SHOW_REMOTES, "Remote Branches"),
                (SHOW_TAGS, "Tags"),
                (SHOW_STASHES, "Stashes"),
                (SHOW_OTHER_REFS, "Other Refs"),
                (FIRST_PARENT, "First Parent Only"),
                (424, "Search Loaded Commits"),
                (425, "Last 1,000 Commits"),
                (426, "Last 10,000 Commits"),
                (427, "Last 30 Days"),
                (428, "Last Year"),
                (429, "All History"),
                (SEARCH_CONTENTS, "Search File Contents"),
                (IGNORE_WHITESPACE, "Ignore Whitespace in Diffs"),
            ],
        );
    }
    pub fn show_context_menu(&self, _point: Point, entries: &[(ContextCommand, String, bool)]) {
        *self.context.borrow_mut() = entries.iter().map(|entry| entry.0).collect();
        let items: Vec<_> = entries
            .iter()
            .map(|(command, title, enabled)| json!([*command as i32, title, enabled, false, command.menu_group()]))
            .collect();
        request(json!(["menu", 0, items]));
    }
    pub fn update_context_menu(&self, enabled: impl Fn(ContextCommand) -> bool) {
        let entries: Vec<_> = self
            .context
            .borrow()
            .iter()
            .map(|&command| (command as i32, enabled(command)))
            .collect();
        if !entries.is_empty() {
            request(json!(["updateMenu", entries]));
        }
    }
    pub fn clipboard_owner(&self) -> usize {
        0
    }
    pub fn dialog_owner(&self) -> usize {
        0
    }
    pub fn control_origin(&self, _control: i32) -> Point {
        (0, 0)
    }
    pub fn hold_painting(&self) -> PaintingHold {
        request(json!(["begin"]));
        PaintingHold
    }
    pub fn layout(&self) {
        request(json!(["relayout"]));
    }
}
pub struct PaintingHold;
impl Drop for PaintingHold {
    fn drop(&mut self) {
        request(json!(["end"]));
    }
}

pub(super) const REVEAL_LABEL: &str = "Show in Finder";
pub(super) const TRASH_NAME: &str = "Trash";
pub fn copy_text(_: usize, text: &str) -> Outcome<()> {
    request(json!(["copy", text]))
        .as_bool()
        .filter(|ok| *ok)
        .map(|_| ())
        .ok_or("Could not copy to the clipboard.".into())
}
pub fn paste_text(_: usize) -> Outcome<String> {
    request(json!(["paste"]))
        .as_str()
        .map(str::to_owned)
        .ok_or("The clipboard has no text.".into())
}
pub fn fits_in_trash(path: &Path) -> Outcome<bool> {
    path.symlink_metadata().map(|_| true).map_err(|error| error.to_string())
}
pub fn move_to_recycle_bin(paths: &[PathBuf]) -> Outcome<()> {
    match request(json!(["trash", paths])).as_str() {
        Some(error) => Err(error.into()),
        None => Ok(()),
    }
}
fn open(path: &Path, args: &[&str]) -> Outcome<()> {
    let status = std::process::Command::new("/usr/bin/open")
        .args(args)
        .arg(path)
        .status()
        .map_err(|error| error.to_string())?;
    if status.success() {
        Ok(())
    }
    else {
        Err(format!("Could not open {}.", path.display()))
    }
}
pub fn open_path(path: &Path, reveal: bool) -> Outcome<()> {
    open(path, if reveal { &["-R"] } else { &[] })
}
pub fn open_terminal(path: &Path) -> Outcome<()> {
    open(path, &["-a", "Terminal"])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_controls_guard_secondary_commands() {
        let window = Window::new(mpsc::channel().1);
        for (control, secondary) in [
            (COMMIT, COMMIT_AND_PUSH),
            (REVISION_FILES, FILE_OPEN),
            (FILE_LIST_MENU, VIEW_TREE),
            (HISTORY_MENU, FIRST_PARENT),
            (FILE_FILTER, FILTER_REGEX),
            (REF_FILTER, RECENT_REFERENCES),
        ] {
            window.enabled.borrow_mut().insert(control, false);
            assert!(!window.command_enabled(secondary));
        }
        assert!(!window.command_enabled(IGNORE_WHITESPACE));
        assert!(window.command_enabled(REPOSITORIES));
        assert!(window.command_enabled(WORKSPACE));
    }
}

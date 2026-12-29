use super::{
    browser::{Browser, Inspector, Page, Read},
    diff::{LineKind, SplitDiff},
    working_files::{Refresh, WorkingFiles},
};
mod actions;
mod commit;
mod search;
use super::references::{append_group, ReferenceRow, REFERENCE_GROUPS};
use crate::settings::SearchBox;
mod activity;
use super::activity::LocalChangesMonitor;
use activity::{Indicator, Indicators};
mod forms;
mod todo;
mod menubar;
use super::{commands, context::ContextRequest, controls::ContextCommand};
use actions::Operation;
use menubar::Command;
mod menus;
mod preferences;
mod view;
use crate::settings::{LoadError, LoadedSettings, PullOptions, Settings, SettingsStore};
use crate::settings::{SavedView, SessionLayout};
use crate::vcs::lfs;
use crate::vcs::{
    branches::{self, BranchAction},
    history::{History, HistoryScope, HISTORY_PAGE},
    Action, Area, Change, Outcome, ProviderKind, Repository,
};
use gtk4::{
    self as gtk, gio, glib,
    prelude::*,
    Orientation::{Horizontal, Vertical},
};

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
};
pub(super) use view::FormattedDiff;
use view::*;

fn background<T: Send + 'static>(
    task: impl FnOnce() -> Outcome<T> + Send + 'static,
    done: impl FnOnce(Outcome<T>) + 'static,
) {
    glib::spawn_future_local(async move {
        done(gio::spawn_blocking(task).await.unwrap_or_else(|_| Err("Worker stopped unexpectedly".into())));
    });
}

fn button(label: &str, clicked: impl Fn() + 'static) -> gtk::Button {
    let button = gtk::Button::with_label(label);
    button.connect_clicked(move |_| clicked());
    button
}

fn label(text: &str) -> gtk::Label {
    gtk::Label::builder().label(text).xalign(0.).ellipsize(gtk::pango::EllipsizeMode::End).build()
}

fn scroll(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder().child(child).hexpand(true).vexpand(true).build()
}

fn split(
    direction: gtk::Orientation,
    first: &impl IsA<gtk::Widget>,
    second: &impl IsA<gtk::Widget>,
    position: i32,
) -> gtk::Paned {
    gtk::Paned::builder()
        .orientation(direction)
        .vexpand(true)
        .hexpand(true)
        .start_child(first)
        .end_child(second)
        .position(position)
        .resize_start_child(false)
        .shrink_start_child(false)
        .shrink_end_child(false)
        .build()
}

fn clear(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

#[derive(Default)]
struct Activity {
    bar: gtk::Label,
    dialog: glib::WeakRef<gtk::Dialog>,
    running: RefCell<Vec<String>>,
    unsaved_settings: RefCell<String>,
    error: RefCell<String>,
    current: RefCell<String>,
    result: RefCell<String>,
    result_label: gtk::Label,
}

impl Activity {
    fn state(&self) -> String {
        let jobs = self.running.borrow();
        let state =
            if jobs.is_empty() { format!("Ready  ·  {}", self.current.borrow()) } else { jobs.join("    •    ") };
        let mut messages = vec![self.unsaved_settings.borrow().clone(), self.error.borrow().clone(), state];
        messages.retain(|message| !message.is_empty());
        messages.join("    ·    ")
    }

    fn details(&self) -> String {
        format!("{}\n{}", self.state(), self.result.borrow()).trim_end().to_owned()
    }

    fn update(&self) {
        let tooltip = format!("{}\nClick to open the activity log.", self.details());
        self.bar.set_tooltip_text(Some(&tooltip));
        self.bar.set_text(&self.state().replace('\n', " "));
        self.result_label.set_tooltip_text(Some(&tooltip));
        self.result_label.set_text(self.result.borrow().lines().next().unwrap_or_default());
    }

    fn show_log(self: &Rc<Self>, owner: &gtk::ApplicationWindow) {
        if let Some(dialog) = self.dialog.upgrade() {
            dialog.present();
            return;
        }
        let dialog = gtk::Dialog::builder()
            .title("Activity")
            .transient_for(owner)
            .destroy_with_parent(true)
            .default_width(840)
            .default_height(500)
            .build();
        self.dialog.set(Some(&dialog));
        let report = gtk::TextView::builder().editable(false).monospace(true).left_margin(12).top_margin(10).build();
        let buffer = report.buffer();
        buffer.set_text(&format!("{}\n\nCommands, newest first\n\n", self.details()));
        dialog.content_area().append(&scroll(&report));
        dialog.add_button("Close", gtk::ResponseType::Close);
        dialog.set_default_response(gtk::ResponseType::Close);
        let activity = self.clone();
        dialog.connect_response(move |dialog, _| {
            activity.dialog.set(None);
            activity.bar.notify("label");
            dialog.destroy();
        });
        self.bar.notify("label");
        dialog.present();

        let buffer = buffer.downgrade();
        background(
            || Ok(crate::vcs::activity_report().replace("\r\n", "\n")),
            move |result| {
                let commands = result.unwrap_or_else(|error| error);
                let mut start = 0;
                glib::idle_add_local(move || {
                    let Some(buffer) = buffer.upgrade() else {
                        return glib::ControlFlow::Break;
                    };
                    let mut end = (start + 16384).min(commands.len());
                    while !commands.is_char_boundary(end) {
                        end -= 1;
                    }
                    buffer.insert(&mut buffer.end_iter(), &commands[start..end]);
                    start = end;
                    glib::ControlFlow::from(end < commands.len())
                });
            },
        );
    }

    fn task<T: Send + 'static>(
        self: &Rc<Self>,
        name: String,
        work: impl FnOnce() -> Outcome<T> + Send + 'static,
        done: impl FnOnce(Outcome<T>) + 'static,
    ) {
        self.running.borrow_mut().push(name.clone());
        self.update();
        let activity = self.clone();
        background(work, move |result| {
            let mut jobs = activity.running.borrow_mut();
            if let Some(index) = jobs.iter().position(|job| job == &name) {
                jobs.remove(index);
            }
            drop(jobs);
            done(result);
            activity.update();
        });
    }
}

struct Desktop {
    application: gtk::Application,
    css: gtk::CssProvider,
    layout: RefCell<SessionLayout>,
    window: gtk::ApplicationWindow,
    settings: RefCell<Settings>,
    store: Arc<SettingsStore>,
    menus: menubar::Menus,
    opening: Cell<usize>,
    checkout_defaults: RefCell<crate::vcs::CheckoutDefaults>,
    saving: Cell<bool>,
    pending: Cell<bool>,
    tabs: gtk::Box,
    tools: gtk::Box,
    identity: gtk::Box,
    workspaces: gtk::MenuButton,
    indicators: RefCell<Indicators>,
    local_changes: RefCell<LocalChangesMonitor>,
    body: gtk::Box,
    activity: Rc<Activity>,
    panes: RefCell<HashMap<PathBuf, Rc<Pane>>>,
}

impl Desktop {
    fn start(window: gtk::ApplicationWindow, loaded: LoadedSettings) {
        let desktop = Rc::new(Self {
            application: window.application().unwrap(),
            window: window.clone(),
            css: gtk::CssProvider::new(),
            layout: RefCell::new(loaded.layout.unwrap_or_default()),
            settings: RefCell::new(loaded.settings),
            store: Arc::new(loaded.store),
            menus: Default::default(),
            opening: Cell::new(0),
            checkout_defaults: RefCell::new(crate::vcs::CheckoutDefaults::new(glib::home_dir())),
            saving: Cell::new(false),
            pending: Cell::new(false),
            tabs: gtk::Box::new(Horizontal, 0),
            tools: gtk::Box::new(Horizontal, 0),
            identity: gtk::Box::new(Vertical, 0),
            workspaces: gtk::MenuButton::new(),
            indicators: RefCell::default(),
            local_changes: RefCell::default(),
            body: gtk::Box::new(Vertical, 0),
            activity: Rc::default(),
            panes: RefCell::default(),
        });
        desktop.configure_window();
        let root = gtk::Box::new(Vertical, 0);
        let menu_bar = desktop.menu_bar();
        root.append(&menu_bar);
        let menu_bar = menu_bar.downgrade();
        let weak = Rc::downgrade(&desktop);
        desktop.activity.bar.connect_label_notify(move |_| {
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                if let Some(app) = weak.upgrade() {
                    app.sync_menus();
                }
            });
        });
        let header = gtk::CenterBox::new();
        header.add_css_class("header");
        let actions = gtk::Box::new(Horizontal, 0);
        let app = desktop.clone();
        actions.append(&tool("Open repository…", "folder-open-symbolic", move || app.dispatch(Command::Open)));
        actions.append(&desktop.tools);
        header.set_start_widget(Some(&actions));
        header.set_center_widget(Some(&desktop.identity));
        desktop.identity.add_css_class("identity");
        let workspace = gtk::Box::new(Horizontal, 4);
        workspace.set_valign(gtk::Align::Center);
        workspace.append(&desktop.workspaces);
        let app = desktop.clone();
        let create = button("+", move || app.dispatch(Command::New));
        create.set_tooltip_text(Some("New workspace"));
        workspace.append(&create);
        header.set_end_widget(Some(&workspace));
        root.append(&header);
        let strip = scroll(&desktop.tabs);
        strip.add_css_class("strip");
        strip.set_height_request(31);
        strip.set_vexpand(false);
        strip.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Never);
        desktop.drop_target(&strip);
        root.append(&strip);
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let app = Rc::downgrade(&desktop);
        keys.connect_key_pressed(move |_, key, _, state| {
            if let Some(app) = app.upgrade() {
                use gtk::gdk::{Key, ModifierType};
                if state.contains(ModifierType::CONTROL_MASK) {
                    match key {
                        Key::q => {
                            app.window.close();
                            return glib::Propagation::Stop;
                        }
                        Key::o => {
                            app.dispatch(Command::Open);
                            return glib::Propagation::Stop;
                        }
                        Key::Tab | Key::ISO_Left_Tab => {
                            app.next_tab(state.contains(ModifierType::SHIFT_MASK));
                            return glib::Propagation::Stop;
                        }
                        Key::a
                            if !app.active_pane().is_some_and(|pane| pane.in_history())
                                && !gtk::prelude::GtkWindowExt::focus(&app.window)
                                    .is_some_and(|widget| widget.is::<gtk::Text>() || widget.is::<gtk::TextView>()) =>
                        {
                            app.dispatch(Command::SelectAll);
                            return glib::Propagation::Stop;
                        }
                        Key::comma => {
                            if let Some(settings_menu) = menu_bar.upgrade().and_then(|bar| bar.last_child()) {
                                settings_menu.activate();
                            }
                            return glib::Propagation::Stop;
                        }
                        Key::S | Key::U if state.contains(ModifierType::SHIFT_MASK) => {
                            app.dispatch(Command::LocalChanges(if key == Key::S { ContextCommand::StageAll } else { ContextCommand::UnstageAll }));
                            return glib::Propagation::Stop;
                        }
                        _ => {}
                    }
                }
                if let Some(pane) = app.active_pane() {
                    if pane.shortcut(key, state) {
                        return glib::Propagation::Stop;
                    }
                }
            }
            glib::Propagation::Proceed
        });
        window.add_controller(keys);
        desktop.body.set_vexpand(true);
        root.append(&desktop.body);
        let messages = gtk::Box::new(Horizontal, 24);
        for message in [&desktop.activity.bar, &desktop.activity.result_label] {
            message.set_xalign(0.);
            message.set_ellipsize(gtk::pango::EllipsizeMode::End);
            messages.append(message);
        }
        let app = desktop.clone();
        let status = button("", move || app.activity.show_log(&app.window));
        status.set_child(Some(&messages));
        status.add_css_class("status");
        status.set_cursor_from_name(Some("pointer"));
        status.update_property(&[gtk::accessible::Property::Label("Activity log")]);
        root.append(&status);
        window.set_child(Some(&root));
        desktop.show_active();
        if let Some(warning) = loaded.session_warning {
            desktop.activity.error.replace(warning);
            desktop.activity.update();
        }
        else if loaded.migrate_library {
            desktop.save();
        }
        let paths: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
        if !paths.is_empty() {
            desktop.open(paths);
        }
    }

    fn save(self: &Rc<Self>) {
        if self.saving.replace(true) {
            self.pending.set(true);
            return;
        }
        let settings = self.settings.borrow().clone();
        let layout = self.session();
        let hold = self.application.hold();
        let store = self.store.clone();
        let app = self.clone();
        self.activity.task(
            "Saving workspace".into(),
            move || store.save(&settings, layout, true),
            move |result| {
                app.saving.set(false);
                app.activity.unsaved_settings.replace(result.err().map(|error| commands::unsaved_settings(&error)).unwrap_or_default());
                if app.pending.replace(false) {
                    app.save();
                }
                drop(hold);
            },
        );
    }

    fn choose_folder(self: &Rc<Self>) {
        let dialog = gtk::FileChooserNative::builder()
            .title("Open repository")
            .modal(true)
            .transient_for(&self.window)
            .action(gtk::FileChooserAction::SelectFolder)
            .accept_label("Open")
            .build();
        let app = self.clone();
        glib::spawn_future_local(async move {
            if dialog.run_future().await == gtk::ResponseType::Accept {
                if let Some(path) = dialog.file().and_then(|file| file.path()) {
                    app.open(vec![path]);
                }
            }
            dialog.destroy();
        });
    }

    fn open(self: &Rc<Self>, paths: Vec<PathBuf>) {
        let window = glib::SendWeakRef::from(self.window.downgrade());
        self.add_repositories("Opening repositories".into(), move || {
            Repository::detect_folders(&paths, |question, accept| {
                let owner = window.clone();
                let (sender, answer) = std::sync::mpsc::channel();
                glib::idle_add_once(move || {
                    if let Some(window) = owner.upgrade() {
                        forms::confirm(&window, &question, accept, move |approved| {
                            let _ = sender.send(approved);
                        });
                    }
                });
                Ok(answer.recv().unwrap_or(false))
            })
        });
    }

    fn add_repositories(
        self: &Rc<Self>,
        task: String,
        work: impl FnOnce() -> (Vec<Repository>, Vec<String>) + Send + 'static,
    ) {
        let index = self.settings.borrow().active_workspace;
        let name = self.settings.borrow().workspace().name.clone();
        self.opening.set(self.opening.get() + 1);
        let app = self.clone();
        let hold = self.application.hold();
        self.activity.task(
            format!("{task} into {name}"),
            move || Ok(work()),
            move |result| {
                drop(hold);
                app.opening.set(app.opening.get() - 1);
                let (repositories, errors) = result.unwrap_or_else(|error| (Vec::new(), vec![error]));
                let mut settings = app.settings.borrow_mut();
                let change = settings.workspaces[index].add_repositories(repositories);
                let active = settings.active_workspace == index;
                drop(settings);
                if change.selection || change.membership {
                    app.save();
                    if active {
                        app.show_active();
                    }
                }
                if !errors.is_empty() {
                    app.activity.error.replace(errors.join("\n"));
                }
            },
        );
    }

    fn edit_workspace(self: &Rc<Self>, rename: bool) {
        let dialog = gtk::Dialog::builder()
            .title(if rename { "Rename workspace" } else { "New workspace" })
            .transient_for(&self.window)
            .modal(true)
            .build();
        let entry = gtk::Entry::builder().placeholder_text("Workspace name").activates_default(true).build();
        let original = rename.then(|| self.settings.borrow().workspace().name.clone());
        if let Some(name) = &original {
            entry.set_text(name);
        }
        dialog.content_area().append(&entry);
        dialog.add_button("Cancel", gtk::ResponseType::Cancel);
        dialog.add_button(if rename { "Rename" } else { "Create" }, gtk::ResponseType::Accept);
        dialog.set_default_response(gtk::ResponseType::Accept);
        forms::action_keys(&dialog, false);
        let app = self.clone();
        dialog.connect_response(move |dialog, response| {
            if response == gtk::ResponseType::Accept {
                let mut settings = app.settings.borrow_mut();
                if let Err(error) = settings.edit_workspace(original.as_deref(), &entry.text()) {
                    entry.set_text("");
                    entry.set_placeholder_text(Some(&error));
                    return;
                }
                drop(settings);
                app.save();
                app.show_active();
            }
            dialog.close();
        });
        dialog.present();
    }

    fn show_active(self: &Rc<Self>) {
        let settings = self.settings.borrow();
        let workspace = settings.workspace();
        let (selector, caption) = Indicator::workspace(&workspace.name);
        let mut indicators = Indicators { selector, ..Indicators::default() };
        self.workspaces.set_always_show_arrow(true);
        self.workspaces.set_child(Some(&caption));
        self.workspaces.update_property(&[gtk::accessible::Property::Label(&workspace.name)]);
        let menu = gtk::Popover::new();
        let items = gtk::Box::new(Vertical, 2);
        for (index, workspace) in settings.workspaces.iter().enumerate() {
            let app = self.clone();
            let choice = button(&workspace.name, move || {
                app.workspaces.popdown();
                app.settings.borrow_mut().active_workspace = index;
                app.save();
                app.show_active();
            });
            let (indicator, caption) = Indicator::workspace(&workspace.name);
            indicators.workspaces.push(indicator);
            choice.set_child(Some(&caption));
            choice.update_property(&[gtk::accessible::Property::Label(&workspace.name)]);
            items.append(&choice);
        }
        items.append(&gtk::Separator::new(Horizontal));
        let app = self.clone();
        item(&items, "Activity log…", move || app.activity.show_log(&app.window));
        menu.set_child(Some(&items));
        self.workspaces.set_popover(Some(&menu));
        clear(&self.tools);
        clear(&self.identity);
        clear(&self.tabs);
        clear(&self.body);
        for repository in &workspace.repositories {
            let app = self.clone();
            let path = repository.root.clone();
            let tab = button(&repository.name(), move || {
                app.settings.borrow_mut().workspace_mut().active_repository = Some(path.clone());
                app.save();
                app.show_active();
            });
            tab.add_css_class("repo");
            let caption = gtk::Box::new(Horizontal, 7);
            indicators.tabs.push(Indicator::repository(&caption, &repository.name()));
            let name = gtk::Box::new(Horizontal, 0);
            name.append(&label(&repository.name()));
            let star = label("*");
            name.append(&star);
            caption.append(&name);
            tab.set_child(Some(&caption));
            tab.update_property(&[gtk::accessible::Property::Label(&repository.name())]);
            tab.set_focus_on_click(false);
            tab.set_tooltip_text(repository.root.to_str());
            if workspace.active_repository.as_ref() == Some(&repository.root) {
                tab.add_css_class("active");
            }
            self.tabs.append(&tab);
            indicators.stars.push((tab, star));
        }
        self.activity.error.take();
        self.activity.result.take();
        if let Some(repository) = workspace.active() {
            self.activity.current.replace(repository.name());
            let mut panes = self.panes.borrow_mut();
            let pane = panes.entry(repository.root.clone()).or_insert_with(|| {
                let pane = Pane::new(
                    Rc::downgrade(self),
                    repository.clone(),
                    self.activity.clone(),
                    &self.menus,
                    self.store.temporary_directory(),
                    self.layout.borrow().views.get(&repository.root).cloned().unwrap_or_default(),
                );
                pane.restore(&settings.appearance);
                let weak = Rc::downgrade(self);
                pane.stack.connect_visible_child_name_notify(move |_| {
                    if let Some(app) = weak.upgrade() {
                        app.sync_menus();
                    }
                });
                pane
            });
            pane.file_options.set(settings.file_list);
            pane.diff_options.set(settings.diff);
            pane.browser.borrow_mut().set_diff_options(settings.diff);
            if pane.history_options.replace(settings.history) != settings.history {
                pane.browser.borrow_mut().restart_history();
            }
            pane.single_message(settings.commit.single_message_box);
            pane.push_after.set_active(settings.commit.push_after_commit);
            self.tools.append(&pane.toolbar);
            self.identity.append(&pane.title);
            self.identity.append(&pane.reference);
            self.body.append(&pane.root);
            self.activity.result.replace(pane.last_result.borrow().clone());
            pane.keys.replace(settings.effective_keys(&repository.root).to_owned());
            pane.refresh(None);
        }
        else {
            self.activity.current.replace(workspace.name.clone());
            self.tabs.append(&styled("   Drop repository folders here", "meta"));
            let empty = gtk::Label::new(Some("Drop a Git repository or SVN working copy here to get started."));
            empty.set_vexpand(true);
            self.drop_target(&empty);
            self.body.append(&empty);
        }
        self.indicators.replace(indicators);
        self.update_indicators();
        self.activity.update();
        self.sync_menus();
    }
}

const PAGE: usize = 100;

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowSelection {
    Single,
    Files,
    Commits,
}

// Populate only one page of native widgets, even for very large working copies.
fn rows(
    parent: &gtk::Box,
    count: usize,
    selected: Option<usize>,
    row_widget: impl Fn(usize, &gtk::ListBoxRow) -> gtk::Box + 'static,
    selection: RowSelection,
    select: impl Fn(Vec<usize>) + 'static,
) -> gtk::ListBox {
    clear(parent);
    let list = gtk::ListBox::new();
    let result = list.clone();
    let multiple = selection != RowSelection::Single;
    list.set_selection_mode(if multiple { gtk::SelectionMode::Multiple } else { gtk::SelectionMode::Single });
    list.set_activate_on_single_click(!multiple);
    let page = Rc::new(Cell::new(0));
    let content = scroll(&list);
    content.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    parent.append(&content);
    let position = label("");
    let counter = position.clone();
    let offset_for_page = page.clone();
    let populate = Rc::new(move |start: usize| {
        list.unselect_all();
        page.set(start);
        while let Some(row) = list.first_child() {
            list.remove(&row);
        }
        let end = (start + PAGE).min(count);
        for index in start..end {
            let row = gtk::ListBoxRow::new();
            row.set_child(Some(&row_widget(index, &row)));
            list.append(&row);
        }
        position.set_text(&format!("{}–{} / {}", start + 1, end, count));
        content.vadjustment().set_value(0.);
    });
    let start = selected.unwrap_or(0) / PAGE * PAGE;
    populate(start);
    if let Some(index) = selected {
        result.select_row(result.row_at_index((index - start) as i32).as_ref());
        let scroller = result.clone();
        glib::idle_add_local_once(move || {
            if let Some(row) = scroller.selected_rows().first() {
                if let Some(scroll) =
                    scroller.ancestor(gtk::ScrolledWindow::static_type()).and_downcast::<gtk::ScrolledWindow>()
                {
                    let adjustment = scroll.vadjustment();
                    let top = row.allocation().y() as f64;
                    adjustment.clamp_page(top, top + row.height() as f64);
                }
            }
        });
    }
    let offset = offset_for_page.clone();
    let changed = result.connect_selected_rows_changed(move |list| {
        if list.is_mapped() && list.is_sensitive() {
            select(list.selected_rows().iter().map(|row| offset.get() + row.index() as usize).collect());
        }
    });
    if selection == RowSelection::Commits {
        bind_commit_ranges(&result, changed);
    }
    if count > PAGE {
        let controls = gtk::Box::new(Horizontal, 6);
        let previous = populate.clone();
        let current = offset_for_page.clone();
        controls.append(&button("‹", move || previous(current.get().saturating_sub(PAGE))));
        controls.append(&counter);
        controls.append(&button("›", move || {
            let next = offset_for_page.get() + PAGE;
            if next < count {
                populate(next);
            }
        }));
        parent.append(&controls);
    }
    result
}

struct Pane {
    desktop: std::rc::Weak<Desktop>,
    dividers: RefCell<HashMap<&'static str, gtk::Paned>>,
    saved: RefCell<SavedView>,
    repository: Repository,
    keys: RefCell<Vec<PathBuf>>,
    temporary: PathBuf,
    activity: Rc<Activity>,
    last_result: RefCell<String>,
    root: gtk::Box,
    toolbar: gtk::Box,
    branch_buttons: RefCell<Vec<(BranchAction, gtk::Button)>>,
    notice: gtk::Box,
    title: gtk::Label,
    reference: gtk::Label,
    references: gtk::Box,
    reference_generation: Cell<u64>,
    file_filter: gtk::SearchEntry,
    history_search: gtk::SearchEntry,
    filter: gtk::SearchEntry,
    stack: gtk::Stack,
    local_button: gtk::Button,
    history_button: gtk::Button,
    changes: [gtk::Box; 2],
    titles: [gtk::Label; 2],
    selections: [glib::WeakRef<gtk::ListBox>; 2],
    selected: RefCell<Option<Change>>,
    working: RefCell<Option<Arc<WorkingFiles>>>,
    file_options: Cell<crate::settings::FileListOptions>,
    diff_options: Cell<crate::vcs::DiffOptions>,
    history_options: Cell<crate::vcs::history::HistoryOptions>,
    collapsed: RefCell<Arc<super::working_files::CollapsedFolders>>,
    all_selected: Cell<Option<usize>>,
    selection: RefCell<Vec<usize>>,
    selected_areas: RefCell<HashSet<Area>>,
    transfers: [gtk::Button; 2],
    amend: gtk::CheckButton,
    previous_draft: RefCell<Option<(String, String)>>,
    push_after: gtk::CheckButton,
    stash: gtk::Button,
    reflog: gtk::Button,
    bisect: gtk::Box,
    commit: gtk::Button,
    message: gtk::Entry,
    description: gtk::TextView,
    preview: Rc<Preview>,
    browser: RefCell<Browser>,
    revisions: gtk::Box,
    inspector: gtk::Box,
    tabs: [gtk::Button; 3],
    historical: Rc<Preview>,
    pending_tasks: Cell<usize>,
    working_since: Cell<Option<std::time::Instant>>,
    last_scan: Cell<Option<std::time::Instant>>,
    busy: Cell<bool>,
    refreshing: Cell<bool>,
    queued_request: RefCell<Option<(ContextRequest, String)>>,
    preview_generation: Cell<u64>,
    previewed: RefCell<Option<Change>>,
}

const INSPECTORS: [Inspector; 3] = [Inspector::Commit, Inspector::Changes, Inspector::Tree];

impl Pane {
    fn new(
        desktop: std::rc::Weak<Desktop>,
        repository: Repository,
        activity: Rc<Activity>,
        menus: &menubar::Menus,
        temporary: PathBuf,
        saved: SavedView,
    ) -> Rc<Self> {
        let git = repository.kind == ProviderKind::Git;
        let column = || gtk::Box::new(Vertical, 0);
        let pane = Rc::new(Self {
            desktop,
            dividers: RefCell::default(),
            saved: RefCell::new(saved),
            title: styled(&repository.name(), "title"),
            repository,
            activity,
            last_result: RefCell::default(),
            temporary,
            keys: RefCell::default(),
            root: column(),
            branch_buttons: RefCell::default(),
            toolbar: gtk::Box::new(Horizontal, 0),
            notice: gtk::Box::new(Horizontal, 8),
            reference: styled("", "meta"),
            references: column(),
            reference_generation: Cell::new(0),
            file_filter: gtk::SearchEntry::new(),
            history_search: gtk::SearchEntry::new(),
            filter: gtk::SearchEntry::new(),
            stack: gtk::Stack::new(),
            local_button: gtk::Button::with_label("Local changes"),
            history_button: gtk::Button::with_label(if git { "All commits" } else { "All revisions" }),
            changes: [column(), column()],
            titles: [label(""), label("")],
            selections: Default::default(),
            selected: RefCell::default(),
            working: RefCell::default(),
            file_options: Default::default(),
            diff_options: Default::default(),
            history_options: Default::default(),
            collapsed: Default::default(),
            all_selected: Default::default(),
            selection: Default::default(),
            selected_areas: Default::default(),
            transfers: [gtk::Button::with_label(if git { "Stage" } else { "Add" }), gtk::Button::with_label("Unstage")],
            amend: gtk::CheckButton::with_label("Amend"),
            previous_draft: RefCell::default(),
            push_after: gtk::CheckButton::with_label("Push after commit"),
            stash: gtk::Button::new(),
            reflog: gtk::Button::with_label("Reflog"),
            bisect: gtk::Box::new(Horizontal, 6),
            commit: gtk::Button::with_label(if git { "Commit staged" } else { "Commit selected" }),
            message: gtk::Entry::builder().placeholder_text("Commit subject").build(),
            description: gtk::TextView::builder()
                .wrap_mode(gtk::WrapMode::WordChar)
                .left_margin(6)
                .top_margin(4)
                .build(),
            preview: Preview::new(true),
            historical: Preview::new(false),
            browser: RefCell::default(),
            revisions: column(),
            inspector: column(),
            tabs: ["Commit", "Changes", "File Tree"].map(gtk::Button::with_label),
            pending_tasks: Cell::new(0),
            working_since: Cell::new(None),
            last_scan: Cell::new(None),
            busy: Cell::new(false),
            refreshing: Cell::new(false),
            queued_request: RefCell::default(),
            preview_generation: Cell::new(0),
            previewed: RefCell::default(),
        });
        pane.preview.bind_context(&pane, None);
        pane.historical.bind_context(&pane, None);
        pane.title.set_xalign(0.5);
        pane.reference.set_xalign(0.5);
        let weak = Rc::downgrade(&pane);
        pane.toolbar.append(&tool("Refresh", "view-refresh-symbolic", move || {
            if let Some(pane) = weak.upgrade() {
                pane.refresh(None);
            }
        }));
        for &action in pane.repository.kind.provider().features().toolbar_actions {
            let (name, icon) = match action {
                Action::Fetch => ("Fetch", "folder-download-symbolic"),
                Action::Update => ("Update", "go-down-symbolic"),
                Action::Branch(BranchAction::Pull) => ("Pull", "go-down-symbolic"),
                Action::Branch(BranchAction::Push) => ("Push", "go-up-symbolic"),
                Action::Branch(BranchAction::Create) => ("New Branch", "list-add-symbolic"),
                Action::Stash(_) => {
                    view::style_tool(&pane.stash, "Stash", "document-save-symbolic");
                    pane.stash.set_sensitive(false);
                    pane.bind(&pane.stash, |pane| pane.stash());
                    pane.toolbar.append(&pane.stash);
                    continue;
                }
                _ => continue,
            };
            let weak = Rc::downgrade(&pane);
            let button = tool(name, icon, move || {
                if let Some(pane) = weak.upgrade() {
                    match action {
                        Action::Branch(BranchAction::Pull) => pane.pull_dialog(None),
                        Action::Branch(BranchAction::Push) => pane.push_dialog(),
                        Action::Branch(BranchAction::Create) => pane.new_branch(),
                        _ => pane.refresh(Some(action)),
                    }
                }
            });
            if let Action::Branch(branch) = action {
                button.set_sensitive(false);
                pane.branch_buttons.borrow_mut().push((branch, button.clone()));
            }
            pane.toolbar.append(&button);
        }
        let sidebar = column();
        sidebar.add_css_class("sidebar");
        let sidebar_title = styled(&pane.repository.name(), "title");
        sidebar.append(&sidebar_title);
        let weak = Rc::downgrade(&pane);
        context(&sidebar_title, move |menu| {
            if let Some(pane) = weak.upgrade() {
                pane.repository_menu(menu);
            }
        });
        pane.bind(&pane.local_button, |pane| pane.local());
        let weak = Rc::downgrade(&pane);
        context(&pane.local_button, move |menu| {
            if let Some(pane) = weak.upgrade() {
                pane.local_changes_menu(menu);
            }
        });
        pane.bind(&pane.history_button, |pane| pane.browse(HistoryScope::All));
        for nav in [&pane.local_button, &pane.history_button] {
            nav.add_css_class("nav");
            if let Some(caption) = nav.child().and_downcast::<gtk::Label>() {
                caption.set_xalign(0.);
            }
            sidebar.append(nav);
        }
        if git {
            pane.reflog.add_css_class("nav");
            pane.bind(&pane.reflog, |pane| pane.browse(HistoryScope::Reflog));
            sidebar.append(&pane.reflog);
            sidebar.append(&styled("References", "title"));
            sidebar.append(&pane.search_controls(SearchBox::References, &pane.filter));
        }
        sidebar.append(&pane.references);
        let file_group = |group: usize| {
            let list = column();
            pane.patch_drop_target(&list);
            list.set_vexpand(true);
            pane.changes[group].set_vexpand(true);
            let weak = Rc::downgrade(&pane);
            context(&pane.changes[group], move |menu| {
                if let Some(pane) = weak.upgrade() {
                    pane.empty_menu(menu);
                }
            });
            let header = gtk::Box::new(Horizontal, 4);
            header.add_css_class("heading");
            pane.titles[group].set_hexpand(true);
            header.append(&pane.titles[group]);
            if group == 0 {
                header.append(
                    &gtk::MenuButton::builder()
                        .icon_name("open-menu-symbolic")
                        .tooltip_text("File list")
                        .menu_model(&menus.files)
                        .build(),
                );
            }
            let transfer = &pane.transfers[group];
            transfer.set_sensitive(false);
            pane.bind(transfer, |pane| pane.transfer());
            header.append(transfer);
            list.append(&header);
            list.append(&pane.changes[group]);
            list
        };
        let lists = column();
        lists.append(&pane.search_controls(SearchBox::Files, &pane.file_filter));
        if git {
            let areas = pane.divider("unstaged", Vertical, &file_group(0), &file_group(1), 360);
            areas.set_resize_start_child(true);
            lists.append(&areas);
        }
        else {
            lists.append(&file_group(0));
        }
        let right = column();
        right.append(&pane.preview.root);
        let editor = gtk::Box::new(Vertical, 4);
        editor.add_css_class("editor");
        editor.append(&pane.message);
        let description = scroll(&pane.description);
        description.set_vexpand(false);
        description.set_min_content_height(44);
        editor.append(&description);
        let buffer = pane.description.buffer();
        let subject = pane.message.delegate().expect("commit subject editor");
        subject.connect_insert_text(move |entry, text, position| {
            if text.contains(['\n', '\r']) {
                entry.stop_signal_emission_by_name("insert-text");
                let lines = commands::clipboard_lines(text);
                let (subject, body) = commands::subject_paste(&lines, buffer.char_count() != 0);
                entry.insert_text(subject, position);
                buffer.insert(&mut buffer.end_iter(), &body);
            }
        });
        let owner = Rc::downgrade(&pane);
        pane.message.connect_changed(move |_| {
            if let Some(pane) = owner.upgrade() {
                pane.update_commit();
            }
        });
        let owner = Rc::downgrade(&pane);
        pane.description.buffer().connect_changed(move |_| {
            if let Some(pane) = owner.upgrade() {
                pane.update_commit();
            }
        });
        pane.commit.set_sensitive(false);
        pane.commit.set_halign(gtk::Align::End);
        pane.commit.add_css_class("primary");
        pane.bind(&pane.commit, |pane| pane.submit_commit(false));
        if git {
            pane.commit_options(&editor);
        }
        editor.append(&pane.commit);
        right.append(&editor);
        pane.stack.add_named(&pane.divider("files", Horizontal, &lists, &right, 415), Some("local"));
        let bottom = column();
        let tabs = gtk::Box::new(Horizontal, 0);
        tabs.add_css_class("strip");
        for (index, tab) in pane.tabs.iter().enumerate() {
            pane.bind(tab, move |pane| pane.inspect(INSPECTORS[index]));
            tabs.append(tab);
        }
        bottom.append(&tabs);
        bottom.append(&pane.inspector);
        let history = column();
        let controls = gtk::Box::new(Horizontal, 4);
        if git {
            let jump = gtk::Button::with_label("Jump to HEAD");
            jump.set_tooltip_text(Some("Select the checked out commit (Ctrl+H)"));
            pane.bind(&jump, |pane| pane.jump_to_head());
            controls.append(&jump);
        }
        controls.append(&pane.search_controls(SearchBox::History, &pane.history_search));
        controls.append(
            &gtk::MenuButton::builder()
                .icon_name("open-menu-symbolic")
                .tooltip_text("History")
                .menu_model(&menus.history)
                .build(),
        );
        history.append(&controls);
        history.append(&pane.revisions);
        pane.stack.add_named(&pane.divider("history", Vertical, &history, &bottom, 320), Some("history"));
        let body = pane.divider("sidebar", Horizontal, &sidebar, &pane.stack, 250);
        body.set_vexpand(true);
        pane.root.append(&pane.notice);
        pane.root.append(&pane.bisect);
        pane.root.append(&body);
        pane.local();
        pane
    }

    fn bind(self: &Rc<Self>, button: &gtk::Button, action: impl Fn(&Rc<Self>) + 'static) {
        let weak = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(pane) = weak.upgrade() {
                action(&pane);
            }
        });
    }

    fn shortcut(self: &Rc<Self>, key: gtk::gdk::Key, state: gtk::gdk::ModifierType) -> bool {
        if !self.root.is_sensitive() {
            return false;
        }
        use gtk::gdk::{Key, ModifierType};
        let control = state.contains(ModifierType::CONTROL_MASK);
        let list_focused = gtk::prelude::RootExt::focus(&self.root.root().unwrap()).is_some_and(|widget| {
            if self.in_history() {
                widget.is_ancestor(&self.revisions)
            }
            else {
                self.changes.iter().any(|group| widget.is_ancestor(group))
            }
        });
        match key {
            Key::Delete if list_focused && !self.in_history() => {
                return self.context_key(ContextCommand::DeleteFromDisk)
            }
            Key::c | Key::C if control && list_focused => {
                return self.context_key(if self.in_history() {
                    ContextCommand::CopyRevision
                }
                else if state.contains(ModifierType::SHIFT_MASK) {
                    ContextCommand::CopyFullPath
                }
                else {
                    ContextCommand::CopyPath
                })
            }
            Key::v
                if control
                    && !self.in_history()
                    && !gtk::prelude::RootExt::focus(&self.root.root().unwrap())
                        .is_some_and(|widget| widget.is::<gtk::Text>() || widget.is::<gtk::TextView>()) =>
            {
                return self.context_key(ContextCommand::PastePatch)
            }
            Key::F5 => self.refresh(None),
            Key::F7 if !self.in_history() && self.preview.has_conflicts() => {
                self.preview.step_conflict(!state.contains(ModifierType::SHIFT_MASK))
            }
            Key::r if control => self.refresh(None),
            Key::_3 if control && self.in_history() => self.inspect(Inspector::Commit),
            Key::_4 if control && self.in_history() => self.inspect(Inspector::Changes),
            Key::_5 if control && self.in_history() => self.inspect(Inspector::Tree),
            Key::h if control => self.jump_to_head(),
            Key::_1 if control => self.local(),
            Key::_2 if control => self.browse(HistoryScope::All),
            Key::f if control => {
                let field = if self.in_history() { &self.history_search } else { &self.file_filter };
                field.grab_focus();
                field.select_region(0, -1);
            }
            Key::Return if control && !self.in_history() && self.commit.is_sensitive() => {
                self.submit_commit(state.contains(ModifierType::ALT_MASK))
            }
            _ => return false,
        }
        true
    }

    fn transfer(self: &Rc<Self>) {
        if let Some(action) = self.transfer_action() {
            self.refresh(Some(action));
        }
    }

    fn transfer_action(&self) -> Option<Action> {
        self.working.borrow().as_ref()?;
        super::working_files::transfer_action(
            self.repository.kind.provider().features().commit_source,
            &self.selected_areas.borrow(),
        )
    }

    fn update_commit(&self) {
        let subject = if gtk::prelude::WidgetExt::get_visible(&self.message) {
            self.message.text()
        }
        else {
            let buffer = self.description.buffer();
            let start = buffer.start_iter();
            let mut end = start;
            if !end.ends_line() {
                end.forward_to_line_end();
            }
            buffer.text(&start, &end, false)
        };
        self.commit.set_sensitive(
            !self.busy.get()
                && self.working.borrow().as_ref().is_some_and(|files| {
                    if self.amend.is_active() {
                        return files.can_amend(&subject);
                    }
                    files.can_commit(
                        self.repository.kind.provider().features().commit_source,
                        &self.selected_areas.borrow(),
                        &subject,
                    )
                }),
        );
    }

    fn show_result(&self, message: String) {
        if self.root.parent().is_some() {
            self.activity.result.replace(message.clone());
            self.activity.update();
        }
        self.last_result.replace(message);
    }

    fn error(&self, message: String) {
        self.activity.error.replace(format!("{} · {message}", self.repository.name()));
        self.activity.update();
    }

    fn show_retry(self: &Rc<Self>, message: &str) {
        let description = gtk::Label::builder()
            .label(message.lines().next().unwrap_or(message))
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .selectable(true)
            .xalign(0.)
            .hexpand(true)
            .build();
        let retry = gtk::Button::with_label("Retry");
        self.bind(&retry, |pane| pane.refresh(None));
        self.notice.append(&description);
        self.notice.append(&retry);
    }

    fn refresh(self: &Rc<Self>, action: Option<Action>) {
        self.operate(Operation::Standard(action));
    }

    fn operate(self: &Rc<Self>, request: Operation) {
        self.run_operation(request, None);
    }

    fn run_operation(self: &Rc<Self>, request: Operation, retry: Option<Box<dyn FnOnce()>>) {
        let action = request.action();
        if self.busy.replace(true) {
            return;
        }
        self.refreshing.set(action.is_none());
        self.last_scan.set(Some(std::time::Instant::now()));
        self.toolbar.set_sensitive(false);
        self.preview.clear_actions();
        self.update_actions();
        self.root.set_sensitive(matches!(action, None | Some(Action::Fetch)));
        self.activity.error.take();
        if action.is_some() {
            self.show_result(String::new());
        }
        let repository = self.repository.clone();
        let keys = self.keys.borrow().clone();
        let temporary = self.temporary.clone();
        let push = matches!(request, Operation::Commit { push: true, .. });
        let committing = matches!(action, Some(Action::Commit | Action::Amend));
        let message = if committing {
            let buffer = self.description.buffer();
            let body = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
            if gtk::prelude::WidgetExt::get_visible(&self.message) {
                commands::commit_message(&self.message.text(), &body)
            }
            else {
                let (subject, body) = commands::split_message(&body);
                commands::commit_message(&subject, &body)
            }
        }
        else {
            String::new()
        };
        let current = self.working.borrow().clone();
        let options = self.file_options.get();
        let collapsed = self.collapsed.borrow().clone();
        let filter: Arc<str> = self.file_filter.text().as_str().into();
        let selected_group = self.all_selected.get();
        let selected_indices = self.selection.borrow().clone();
        let saved = self.saved.borrow();
        let restore = saved.file.clone().map(|path| (path, saved.staged));
        drop(saved);
        let pane = self.clone();
        let name = format!("{} {}", action.map(Action::progress).unwrap_or("Refreshing"), repository.name());
        self.task(
            name,
            move || {
                let provider = repository.kind.provider();
                let operation = match request {
                    Operation::Standard(Some(Action::CleanUp)) => {
                        crate::vcs::cleanup::clean_up(&repository, &keys)
                    }
                    Operation::Unlock(action, path) => {
                        lfs::apply(&repository, &keys, action, &[&path])
                    }
                    Operation::Task(_, job) => job(&repository, &keys, &temporary),
                    Operation::Commit { .. } | Operation::Standard(Some(_)) => {
                        let action = action.expect("repository action");
                        let selection = selected_group.map_or(
                            commands::FileSelection::Rows(&selected_indices), commands::FileSelection::Visible,
                        );
                        commands::apply(&repository, &keys, action, current.as_deref(), selection, &message, &temporary)
                    }
                    Operation::Standard(None) => Ok(String::new()),
                };
                let pushed = action.and_then(|action| commands::push_after_commit(&repository, &keys, action, push, &operation));
                let files = provider
                    .status(&repository, &keys, options.show_ignored)
                    .map(|status| {
                        if let Some(previous) = current.as_ref().filter(|files| {
                            files.options == options && files.filter_text == filter
                                && Arc::ptr_eq(&files.collapsed, &collapsed)
                                && *files.status == status
                        }) {
                            return (Refresh { snapshot: previous.clone(), previous_rows: None }, None);
                        }
                        let refresh = Refresh::prepare(Arc::new(status), current.as_deref(), options, collapsed, filter);
                        let saved_index = restore.and_then(|(path, staged)| {
                            let files = &refresh.snapshot;
                            let group = usize::from(staged);
                            [group, 1 - group].into_iter().find_map(|group| {
                                files.rows[group].iter().filter_map(|row| row.change)
                                    .find(|&index| files.status.changes[index].path == path)
                            })
                        });
                        (refresh, saved_index)
                    });
                Ok((operation, files, pushed))
            },
            move |result| {
                pane.busy.set(false);
                pane.refreshing.set(false);
                let queued = pane.queued_request.take();
                pane.root.set_sensitive(true);
                pane.toolbar.set_sensitive(true);
                pane.update_actions();
                match result {
                    Ok((operation, files, pushed)) => {
                        if operation.is_ok() && committing {
                            pane.previous_draft.take();
                            pane.amend.set_active(false);
                            pane.message.set_text("");
                            pane.description.buffer().set_text("");
                        }
                        if let Some(Err(error)) = pushed {
                            pane.error(format!("Committed locally. Push failed. {error}"));
                        }
                        clear(&pane.notice);
                        match files {
                            Ok((files, selection)) => {
                                if let Some(app) = pane.desktop.upgrade() {
                                    let changes = files.snapshot.status.local_changes();
                                    app.local_changes.borrow_mut().refreshed(&pane.repository.root, changes);
                                }
                                pane.show_files(files, selection);
                                pane.rebuild_files();
                            }
                            Err(error) => {
                                pane.working.take();
                                for button in &pane.transfers {
                                    button.set_sensitive(false);
                                }
                                pane.commit.set_sensitive(false);
                                pane.amend.set_sensitive(false);
                                pane.stash.set_sensitive(false);
                                pane.show_retry(&error);
                                if pane.root.is_mapped() && pane.repository.kind == ProviderKind::Git {
                                    if let Some(folder) = crate::vcs::UntrustedFolder::detect(&pane.repository.root, &error) {
                                        pane.ask_trust(folder);
                                    }
                                }
                                pane.error(match queued {
                                    Some(_) => format!("Cancelled the queued action because the refresh failed. {error}"),
                                    None => operation.err().unwrap_or(error),
                                });
                                return;
                            }
                        }
                        if let (Some(_), Ok(message)) = (action, &operation) {
                            pane.show_result(message.clone());
                        }
                        match operation {
                            Err(error) if retry.is_some() && pane.root.is_mapped() && branches::blocked_by_local_changes(&error) => {
                                if let Some(retry) = retry {
                                    pane.confirm("Switching branches would overwrite local changes. Stash them, switch, and reapply them?", "Stash and switch", retry);
                                }
                            }
                            Err(error) if action == Some(Action::Sequence(crate::vcs::SequenceStep::Abort)) && pane.root.is_mapped()
                                && crate::vcs::abort_blocked_by(&error).is_some() =>
                            {
                                let paths = crate::vcs::abort_blocked_by(&error).unwrap_or_default();
                                let target = pane.clone();
                                pane.error(error);
                                pane.confirm(&commands::discard_and_abort_question(&paths), "Discard and Abort", move || {
                                    target.refresh(Some(Action::Sequence(crate::vcs::SequenceStep::DiscardAndAbort)))
                                });
                            }
                            Err(error) => {
                                if action != Some(Action::CleanUp) && crate::vcs::cleanup::left_locked(pane.repository.kind, &error) {
                                    pane.offer_cleanup(action, push);
                                }
                                pane.error(error);
                            }
                            Ok(_) if action == Some(Action::Revision(crate::vcs::revisions::RevisionAction::Undo)) => pane.restore_message(),
                            _ => {}
                        }
                        if let Some(action) = action {
                            pane.browser.borrow_mut().after_action(action);
                        }
                        else {
                            pane.browser.borrow_mut().reload_history();
                        }
                        pane.read();
                        if let Some((request, value)) = queued {
                            pane.run_request(request, value);
                        }
                    }
                    Err(error) => pane.error(error),
                }
            },
        );
    }

    fn show_files(self: &Rc<Self>, refresh: Refresh, saved_index: Option<usize>) {
        let files = &refresh.snapshot;
        if files.status.lfs == lfs::Availability::Unavailable {
            self.show_retry(lfs::INSTALL_GUIDE);
        }
        if let Some(error) = &files.filter_error {
            self.notice.append(&label(error));
        }
        self.amend.set_sensitive(files.status.has_commits());
        self.stash.set_sensitive(files.can_stash);
        self.show_sequence(files);
        self.reference.set_text(&format!("{}   {}", self.repository.kind.name(), files.status.reference));
        self.local_button.set_label(&format!("Local changes  ({})", files.status.changes.len()));
        let previous = self.selected.borrow().clone();
        let git = self.repository.kind == ProviderKind::Git;
        if self.working.borrow().as_ref().is_some_and(|old| Arc::ptr_eq(old, files)) {
            self.show_diff(previous);
            return;
        }
        let mut selection = self.selection.take();
        if self.working.borrow().is_none() {
            selection.clear();
            selection.extend(saved_index);
        }
        refresh.restore_selection(&mut selection, true);
        let restore = selection.first().and_then(|&index| {
            let group = usize::from(files.status.changes[index].area == Area::Staged);
            Some((group, files.positions[index]?))
        });
        self.working.replace(Some(files.clone()));
        self.select_files(Vec::new());

        self.saved.borrow_mut().file.take();
        for group in 0..if git { 2 } else { 1 } {
            let count = files.rows[group].len();
            let title = if git { ["Unstaged", "Staged"][group] } else { "Working copy" };
            self.titles[group].set_text(&if files.is_filtered() {
                format!("{title}  ({} of {})", files.matched_counts[group], files.file_counts[group])
            }
            else {
                format!("{title}  ({})", files.file_counts[group])
            });
            let source = files.clone();
            let selection_source = source.clone();
            let weak = Rc::downgrade(self);
            let owner = weak.clone();
            let list = rows(
                &self.changes[group],
                count,
                restore.filter(|&(selected, _)| selected == group).map(|(_, index)| index),
                move |index, list_row| {
                    let data = &source.rows[group][index];
                    let path = source.row_path(data);
                    let name = if source.options.tree { super::working_files::filename(path) } else { path };
                    let row = if let Some(change) = data.change {
                        file_row(&source.status.changes[change].status, name)
                    }
                    else {
                        file_row("dir", name)
                    };
                    row.set_margin_start((data.depth.min(40) * 12) as i32);
                    if let Some(folder) = &data.folder {
                        let expanded = !source.collapsed[group].contains(folder.as_ref());
                        let toggle = gtk::Button::with_label(if expanded { "▾" } else { "▸" });
                        row.prepend(&toggle);
                        view::folder_keys(list_row, &toggle, expanded);
                        let folder = folder.to_string();
                        let pane = owner.clone();
                        toggle.connect_clicked(move |_| {
                            if let Some(pane) = pane.upgrade() {
                                if pane.busy.get() {
                                    return;
                                }
                                let mut collapsed = pane.collapsed.borrow_mut();
                                let folders = &mut Arc::make_mut(&mut collapsed)[group];
                                if !folders.remove(&folder) {
                                    folders.insert(folder.clone());
                                }
                                drop(collapsed);
                                pane.rebuild_files();
                            }
                        });
                    }
                    let Some(change) = data.change else {
                        return row;
                    };
                    let weak = owner.clone();
                    context(&row, move |menu| {
                        let Some(pane) = weak.upgrade() else {
                            return;
                        };
                        pane.file_menu(menu, change, group);
                    });
                    row
                },
                RowSelection::Files,
                move |indices| {
                    let Some(pane) = weak.upgrade() else { return };
                    if !pane.working.borrow().as_ref().is_some_and(|files| Arc::ptr_eq(files, &selection_source)) {
                        return;
                    }
                    let changes = indices
                        .iter()
                        .filter_map(|&index| selection_source.rows[group].get(index)?.change)
                        .collect::<Vec<_>>();
                    if !changes.is_empty() {
                        if let Some(other) = pane.selections[1 - group].upgrade() {
                            other.unselect_all();
                        }
                        pane.select_files(changes);
                    }
                    else if pane
                        .selected
                        .borrow()
                        .as_ref()
                        .is_some_and(|change| usize::from(change.area == Area::Staged) == group)
                    {
                        pane.select_files(Vec::new());
                    }
                },
            );
            self.selections[group].set(Some(&list));
            let weak = Rc::downgrade(self);
            list.connect_row_activated(move |_, _| {
                if let Some(pane) = weak.upgrade() {
                    pane.transfer();
                }
            });
        }
        if let Some(&first) = selection.first() {
            self.select_files(vec![first]);
        }
    }

    fn select_files(self: &Rc<Self>, indices: Vec<usize>) {
        self.all_selected.set(None);
        let change = self.working.borrow().as_ref().and_then(|files| {
            files.selection_areas(&indices, &mut self.selected_areas.borrow_mut());
            indices.first().map(|&index| files.status.changes[index].clone())
        });
        self.selection.replace(indices);
        self.selected.replace(change.clone());
        self.update_actions();
        self.show_diff(change);
    }

    fn update_actions(&self) {
        self.update_commit();
        self.amend.set_sensitive(!self.busy.get() && self.working.borrow().as_ref().is_some_and(|files| files.status.has_commits()));
        self.push_after.set_sensitive(!self.busy.get());
        let action = self.transfer_action().filter(|_| !self.busy.get());
        self.transfers[0].set_sensitive(matches!(action, Some(Action::Add | Action::MarkDeleted | Action::Stage)));
        self.transfers[1].set_sensitive(action == Some(Action::Unstage));
        if self.repository.kind == ProviderKind::Svn {
            self.transfers[0].set_label(if action == Some(Action::MarkDeleted) { "Mark deleted" } else { "Add" });
        }
    }

    fn show_diff(self: &Rc<Self>, change: Option<Change>) {
        let generation = self.preview_generation.get() + 1;
        self.preview_generation.set(generation);
        if self.previewed.replace(change.clone()) != change {
            self.preview.show(None);
        }
        let Some(file) = change else {
            self.preview.title.set_text("Diff");
            return;
        };
        self.preview.outdated.set(true);
        let previous = self.preview.document();
        let options = self.diff_options.get();
        self.preview.title.set_text(&format!("{}{}", file.path, if options.ignore_whitespace { "  ·  Whitespace ignored" } else { "" }));
        let repository = self.repository.clone();
        let keys = self.keys.borrow().clone();
        let pane = self.clone();
        self.task(
            format!("Reading diff · {}", repository.name()),
            move || {
                let document = super::conflicts::working_diff(&repository, &keys, &file, options)?;
                Ok(previous.filter(|shown| **shown == document).unwrap_or_else(|| Arc::new(document)))
            },
            move |result| {
                if pane.preview_generation.get() != generation {
                    return;
                }
                pane.preview.outdated.set(false);
                match result {
                    // An open menu and the scroll position belong to the shown document.
                    Ok(data) if pane.preview.current(&data) => {}
                    Ok(data) => pane.preview.show(Some(data)),
                    Err(error) => {
                        pane.preview.show(None);
                        pane.error(error);
                    }
                }
            },
        );
    }

    fn in_history(&self) -> bool {
        self.stack.visible_child_name().as_deref() == Some("history")
    }

    fn local(&self) {
        self.browser.borrow_mut().page = Page::Local;
        self.stack.set_visible_child_name("local");
        mark(&self.local_button, true);
        mark(&self.history_button, false);
        mark(&self.reflog, false);
    }

    fn browse(self: &Rc<Self>, scope: HistoryScope) {
        self.browser.borrow_mut().show_history(scope);
        self.display_history();
    }

    fn jump_to_head(self: &Rc<Self>) {
        if self.repository.kind != ProviderKind::Git {
            return;
        }
        self.browser.borrow_mut().jump_to_head();
        self.display_history();
    }

    fn display_history(self: &Rc<Self>) {
        self.stack.set_visible_child_name("history");
        mark(&self.local_button, false);
        let reflog = self.browser.borrow().scope == HistoryScope::Reflog;
        mark(&self.history_button, !reflog);
        mark(&self.reflog, reflog);
        self.show_log();
        self.details();
        self.read();
    }

    fn inspect(self: &Rc<Self>, tab: Inspector) {
        self.browser.borrow_mut().select_tab(tab);
        self.details();
        self.read();
    }

    fn read(self: &Rc<Self>) {
        let mut browser = self.browser.borrow_mut();
        if browser.busy.is_some() {
            return;
        }
        let Some(read) =
            browser.wanted_log(self.repository.kind, self.history_options.get()).or_else(|| browser.wanted_detail())
        else {
            return;
        };
        let generation = browser.generation;
        let worker = browser.reader(read.clone(), self.repository.clone(), self.keys.borrow().clone());
        browser.busy = Some(read.clone());
        let pane = self.clone();
        self.task(
            format!("{} · {}", read.label(), self.repository.name()),
            {
                let saved = self.saved.borrow();
                let revision = saved.revision.clone();
                let path = saved.historical_file.clone();
                move || {
                    use super::browser::ReadResult;
                    let result = worker()?;
                    let selection = match &result {
                        ReadResult::Log(log, _) => {
                            revision.and_then(|id| log.revisions.iter().position(|row| row.id == id))
                        }
                        ReadResult::Files(files) => {
                            path.and_then(|name| files.nodes.iter().position(|node| node.file.path == name))
                        }
                        _ => None,
                    };
                    Ok((result, selection))
                }
            },
            move |result| {
                let mut browser = pane.browser.borrow_mut();
                browser.busy = None;
                let log = matches!(read, Read::Log { .. });
                if browser.generation == generation && (log || browser.wanted_detail().as_ref() == Some(&read)) {
                    if let Err(error) = &result {
                        pane.error(error.clone());
                    }
                    let previous = browser.log.clone();
                    let mut selection = None;
                    browser.accept(
                        &read,
                        result.map(|(data, index)| {
                            selection = index;
                            data
                        }),
                    );
                    if log {
                        for (action, button) in pane.branch_buttons.borrow().iter() {
                            button.set_sensitive(
                                browser.log_error.is_none()
                                    && browser.log.as_ref().is_some_and(|log| commands::branch_available(log, *action)),
                            );
                        }
                    }
                    if log && browser.log.is_some() {
                        pane.saved.borrow_mut().revision.take();
                        if let Some(index) = selection {
                            browser.select_revision(Some(index));
                            browser.selected_revisions = vec![index];
                        }
                    }
                    if matches!(read, Read::Files { .. }) {
                        let path = pane.saved.borrow_mut().historical_file.take();
                        if let (Some(index), Some(path)) = (selection, path) {
                            browser.select_file(Some(index));
                            for (offset, _) in path.match_indices('/') {
                                browser.expanded.insert(path[..offset].to_owned());
                            }
                        }
                    }
                    let changed = log
                        && browser
                            .log
                            .as_ref()
                            .is_some_and(|current| previous.as_ref().is_none_or(|old| !Arc::ptr_eq(old, current)));
                    let refs = changed
                        && browser.log.as_ref().is_some_and(|current| {
                            previous.as_ref().is_none_or(|old| !old.shows_same_sidebar(current))
                        });
                    drop(browser);
                    if log {
                        pane.show_bisect();
                    }
                    if refs {
                        pane.show_references();
                    }
                    if pane.in_history() {
                        if changed {
                            pane.show_log();
                        }
                        if matches!(read, Read::Preview { .. }) {
                            pane.historical.show(pane.browser.borrow().preview.clone());
                        }
                        else if changed || !log {
                            pane.details();
                        }
                    }
                }
                else {
                    drop(browser);
                }
                pane.read();
            },
        );
    }

    fn show_references(self: &Rc<Self>) {
        let Some(log) = self.browser.borrow().log.clone() else {
            return;
        };
        let query = self.filter.text();
        let regex = self.desktop.upgrade().is_some_and(|app| app.settings.borrow().search_regex(SearchBox::References));
        let generation = self.reference_generation.get() + 1;
        self.reference_generation.set(generation);
        let toggles = self.browser.borrow().reference_toggles.clone();
        let pane = self.clone();
        if self.repository.kind == ProviderKind::Svn {
            clear(&self.references);
            let url = label(&log.project_url);
            url.set_selectable(true);
            url.set_tooltip_text(Some(&log.project_url));
            self.references.append(&url);
            return;
        }
        let source = log.clone();
        background(
            move || {
                let pattern = crate::vcs::compile_search(&query, regex)?;
                let groups = REFERENCE_GROUPS.map(|group| {
                    let mut rows = Vec::new();
                    append_group(&mut rows, &source, group, pattern.as_ref(), &toggles);
                    (group, rows)
                });
                Ok(groups)
            },
            move |result| {
                if pane.reference_generation.get() == generation {
                    match result {
                        Ok(groups) => pane.render_references(log, groups),
                        Err(error) => pane.error(error),
                    }
                }
            },
        );
    }

    fn render_references(
        self: &Rc<Self>,
        log: Arc<History>,
        matching: impl IntoIterator<Item = (&'static str, Vec<ReferenceRow>)>,
    ) {
        clear(&self.references);
        let groups = gtk::Box::new(Vertical, 0);
        for (group, indices) in matching {
            let expanded = !self.browser.borrow().reference_toggles.contains(group);
            let section = gtk::Expander::new(Some(group));
            section.set_expanded(expanded || !self.filter.text().is_empty());
            let weak = Rc::downgrade(self);
            section.connect_expanded_notify(move |section| {
                if let Some(pane) = weak.upgrade() {
                    let mut browser = pane.browser.borrow_mut();
                    if section.is_expanded() {
                        browser.reference_toggles.remove(group);
                    }
                    else {
                        browser.reference_toggles.insert(group.into());
                    }
                }
            });
            let entries = gtk::Box::new(Vertical, 0);
            self.group_actions(&section, group, &log);
            self.reference_batch(&entries, log.clone(), indices.into_iter());
            section.set_child(Some(&entries));
            groups.append(&section);
        }
        let content = scroll(&groups);
        content.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        self.references.append(&content);
    }

    fn reference_batch(
        self: &Rc<Self>,
        entries: &gtk::Box,
        log: Arc<History>,
        mut indices: std::vec::IntoIter<ReferenceRow>,
    ) {
        for item in indices.by_ref().take(PAGE) {
            let (index, depth) = match item {
                ReferenceRow::Reference { index, depth } => (index, depth),
                ReferenceRow::Folder { group, index, end, depth, expanded } => {
                    let path = &log.tree_name(group, index)[..end as usize];
                    let key = format!("{group}/{path}");
                    let leaf = path.rsplit('/').next().unwrap_or(path);
                    let arrow = if expanded { "▾" } else { "▸" };
                    let weak = Rc::downgrade(self);
                    let folder = button("", move || {
                        if let Some(pane) = weak.upgrade() {
                            if !pane.filter.text().is_empty() {
                                return;
                            }
                            let mut browser = pane.browser.borrow_mut();
                            if !browser.reference_toggles.remove(&key) {
                                browser.reference_toggles.insert(key.clone());
                            }
                            drop(browser);
                            pane.show_references();
                        }
                    });
                    folder.set_child(Some(&reference_content(depth, arrow, leaf)));
                    folder.update_property(&[gtk::accessible::Property::Label(leaf)]);
                    folder.update_state(&[gtk::accessible::State::Expanded(Some(expanded))]);
                    if group == "Remotes" {
                        if let Some(remote) = log.remotes.iter().find(|remote| remote.name == path) {
                            self.remote_actions(&folder, remote);
                        }
                    }
                    view::folder_keys(&folder, &folder, expanded);
                    entries.append(&folder);
                    continue;
                }
                ReferenceRow::Remote { index } => {
                    let remote = &log.remotes[index];
                    let row = reference_content(0, "·", &remote.name);
                    row.add_css_class("reference-leaf");
                    row.set_focusable(true);
                    self.remote_actions(&row, remote);
                    entries.append(&row);
                    continue;
                }
                ReferenceRow::Submodule { index, depth } => {
                    self.submodule_row(entries, &log.submodules[index], depth);
                    continue;
                }
                _ => continue,
            };
            let reference = &log.references[index];
            let group = reference.group;
            let row = gtk::Box::new(Horizontal, 0);
            let icon = if reference.current {
                "✓"
            }
            else {
                match group {
                    "Branches" => "⑂",
                    "Tags" => "◇",
                    "Stashes" => "▤",
                    _ => "·",
                }
            };
            let target = reference.target.clone();
            let weak = Rc::downgrade(self);
            let entry = button("", move || {
                if let Some(pane) = weak.upgrade() {
                    pane.browse(HistoryScope::Reference(target.clone()));
                }
            });
            let name =
                if depth == 0 { &reference.name } else { reference.name.rsplit('/').next().unwrap_or(&reference.name) };
            let text = reference_content(depth, icon, name);
            if reference.current {
                text.add_css_class("current");
            }
            entry.set_child(Some(&text));
            entry.update_property(&[gtk::accessible::Property::Label(name)]);
            entry.set_hexpand(true);
            entry.set_tooltip_text(Some(&reference.name));
            row.append(&entry);
            let note = log.branch_note(reference);
            if !note.is_empty() {
                let note = label(&note);
                note.add_css_class("branch-note");
                row.append(&note);
            }
            let branch = reference.clone();
            let weak = Rc::downgrade(self);
            context(&row, move |menu| {
                if let Some(pane) = weak.upgrade() {
                    pane.reference_menu(menu, branch.clone());
                }
            });
            let value = match group {
                "Worktrees" => reference.target.clone(),
                "Stashes" => crate::vcs::stashes::message_of(&reference.name).to_owned(),
                _ => reference.name.clone(),
            };
            copy_shortcut(&row, value);
            entries.append(&row);
        }
        if indices.len() > 0 {
            let more = gtk::Button::with_label("Show more…");
            let weak = Rc::downgrade(self);
            let remaining = Cell::new(Some(indices));
            more.connect_clicked(move |button| {
                if let (Some(pane), Some(parent), Some(indices)) =
                    (weak.upgrade(), button.parent().and_downcast::<gtk::Box>(), remaining.take())
                {
                    parent.remove(button);
                    pane.reference_batch(&parent, log.clone(), indices);
                }
            });
            entries.append(&more);
        }
    }

    fn show_log(self: &Rc<Self>) {
        let browser = self.browser.borrow();
        let Some(log) = browser.log.clone() else {
            return;
        };
        let data = log.clone();
        let weak = Rc::downgrade(self);
        let owner = weak.clone();
        rows(
            &self.revisions,
            log.revisions.len(),
            browser.revision,
            move |index, list_row| {
                if data.revisions[index].head {
                    list_row.add_css_class("head");
                }
                let row = revision_row(data.clone(), index);
                let owner = owner.clone();
                let log = data.clone();
                context(&row, move |menu| {
                    if let Some(pane) = owner.upgrade() {
                        let mut selected = pane.browser.borrow().selected_revisions.clone();
                        if !selected.contains(&index) {
                            selected = vec![index];
                        }
                        selected.sort_unstable();
                        pane.revision_menu(menu, &log, &selected);
                    }
                });
                row
            },
            RowSelection::Commits,
            move |indices| {
                if let Some(pane) = weak.upgrade() {
                    let mut browser = pane.browser.borrow_mut();
                    pane.saved.borrow_mut().revision.take();
                    browser.compare = None;
                    browser.select_revision(indices.first().copied());
                    browser.selected_revisions = indices;
                    drop(browser);
                    pane.details();
                    pane.read();
                }
            },
        );
        if log.more {
            let more = gtk::Button::with_label("Load older commits");
            self.bind(&more, |pane| {
                let mut browser = pane.browser.borrow_mut();
                browser.limit += HISTORY_PAGE;
                browser.reload_history();
                drop(browser);
                pane.read();
            });
            self.revisions.append(&more);
        }
    }

    fn details(self: &Rc<Self>) {
        let browser = self.browser.borrow();
        for (index, button) in self.tabs.iter().enumerate() {
            mark(button, browser.tab == INSPECTORS[index]);
        }
        clear(&self.inspector);
        let Some(revision) = browser.log.as_ref().and_then(|log| log.revisions.get(browser.revision?)) else {
            return;
        };
        let files = gtk::Box::new(Vertical, 0);
        files.set_vexpand(true);
        if browser.tab == Inspector::Commit {
            let summary = gtk::Box::new(Vertical, 5);
            summary.add_css_class("summary");
            let author = gtk::Box::new(Horizontal, 10);
            let initials = revision
                .author
                .split_whitespace()
                .take(2)
                .filter_map(|word| word.chars().next())
                .collect::<String>()
                .to_uppercase();
            author.append(&styled(&initials, "avatar"));
            let identity = gtk::Box::new(Vertical, 2);
            identity.append(&styled(&format!("{}   {}", revision.author, revision.email), "current"));
            identity.append(&styled(&revision.date, "meta"));
            author.append(&identity);
            summary.append(&author);
            let sha = styled(&format!("{}    {}", revision.id, revision.refs), "meta");
            sha.set_selectable(true);
            summary.append(&sha);
            let subject = styled(&revision.subject, "current");
            subject.set_selectable(true);
            summary.append(&subject);
            if !revision.body.is_empty() {
                let body = label(&revision.body);
                body.set_wrap(true);
                body.set_selectable(true);
                body.set_lines(4);
                summary.append(&body);
            }
            let info = scroll(&summary);
            info.set_min_content_height(125);
            info.set_vexpand(false);
            self.inspector.append(&info);
            self.inspector.append(&files);
        }
        else {
            self.historical.title.set_text(
                browser
                    .files
                    .as_ref()
                    .and_then(|page| page.nodes.get(browser.file?))
                    .map_or("Diff", |node| &node.file.path),
            );
            self.historical.show(browser.preview.clone());
            self.inspector.append(&self.divider("inspector", Horizontal, &files, &self.historical.root, 380));
        }
        let Some(page) = browser.files.clone() else {
            return;
        };
        let expanded = browser.expanded.clone();
        let pane = self.clone();
        background(
            move || {
                let visible = page.visible_rows(&expanded);
                Ok((page, visible))
            },
            move |result| {
                if files.parent().is_some() {
                    if let Ok((page, visible)) = result {
                        pane.file_nodes(&files, page, Rc::new(visible));
                    }
                }
            },
        );
    }

    fn file_nodes(self: &Rc<Self>, files: &gtk::Box, page: Arc<super::browser::FilePage>, visible: Rc<Vec<usize>>) {
        let browser = self.browser.borrow();
        let selected = browser
            .file
            .filter(|&id| browser.tab != Inspector::Commit && !page.nodes[id].directory)
            .and_then(|id| visible.binary_search(&id).ok());
        let indices = visible.clone();
        let source = page.clone();
        let weak = Rc::downgrade(self);
        let tree = browser.tab == Inspector::Tree;
        let owner = weak.clone();
        rows(
            files,
            visible.len(),
            selected,
            move |index, _| {
                let node = &source.nodes[indices[index]];
                let name = if tree {
                    format!("{}{}", "    ".repeat(node.depth), node.file.path.rsplit('/').next().unwrap_or(""))
                }
                else {
                    node.file.path.clone()
                };
                let row = file_row(&node.file.status, &name);
                if !node.directory {
                    let weak = owner.clone();
                    let page = source.clone();
                    let node_index = indices[index];
                    context(&row, move |menu| {
                        if let Some(pane) = weak.upgrade() {
                            pane.revision_file_menu(menu, &page.nodes[node_index].file);
                        }
                    });
                }
                row
            },
            RowSelection::Single,
            move |indices| {
                let Some(&index) = indices.first() else {
                    return;
                };
                let Some(pane) = weak.upgrade() else {
                    return;
                };
                let id = visible[index];
                let node = &page.nodes[id];
                let mut browser = pane.browser.borrow_mut();
                let rebuild = node.directory || browser.tab == Inspector::Commit;
                if node.directory {
                    if !browser.expanded.remove(&node.file.path) {
                        browser.expanded.insert(node.file.path.clone());
                    }
                    browser.select_file(None);
                }
                else {
                    if browser.tab == Inspector::Commit {
                        browser.select_tab(Inspector::Changes);
                    }
                    browser.select_file(Some(id));
                }
                drop(browser);
                if rebuild {
                    // GTK still owns the emitting list row until selection dispatch returns.
                    let active = pane.clone();
                    glib::idle_add_local_once(move || active.details());
                }
                else {
                    pane.historical.title.set_text(&node.file.path);
                    pane.historical.show(None);
                }
                pane.read();
            },
        );
    }
}
pub(super) const REVEAL_LABEL: &str = "Show in File Manager";
pub(super) const TRASH_NAME: &str = "Trash";

pub fn run() {
    if std::env::var_os("GSK_RENDERER").is_none()
        && (std::env::var_os("WSL_DISTRO_NAME").is_some() || std::env::var_os("WSL_INTEROP").is_some())
    {
        std::env::set_var("GSK_RENDERER", "cairo");
    }

    let application = gtk::Application::builder()
        .application_id("com.ambits.RepoMan")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    application.connect_activate(|application| {
        let window = gtk::ApplicationWindow::builder()
            .application(application)
            .title("repoman")
            .default_width(1440)
            .default_height(880)
            .build();
        load_settings(window);
    });
    application.run_with_args(&["repoman"]);
}

fn load_settings(window: gtk::ApplicationWindow) {
    window.set_child(Some(&label("Opening workspaces…")));
    window.present();
    background(
        || Ok(SettingsStore::open(library_directory())),
        move |result| match result.unwrap_or_else(|message| Err(LoadError::from(message))) {
            Ok(loaded) => Desktop::start(window, loaded),
            Err(error) => {
                let content = gtk::Box::new(Vertical, 12);
                content.set_valign(gtk::Align::Center);
                content.set_halign(gtk::Align::Center);
                content.append(&label(&error.message));
                let owner = window.downgrade();
                content.append(&button("Recover settings", move || {
                    if let Some(window) = owner.upgrade() {
                        load_settings(window);
                    }
                }));
                window.set_child(Some(&content));
                if let Some(question) = error.restore_question {
                    let owner = window.clone();
                    forms::confirm(&window, &question, "Restore backup", move |approved| {
                        if approved {
                            restore_library(owner);
                        }
                    });
                }
            }
        },
    );
}

fn restore_library(window: gtk::ApplicationWindow) {
    window.set_child(Some(&label("Restoring the workspace backup…")));
    background(
        || crate::settings::restore_library_backup(&library_directory()),
        move |result| match result {
            Ok(()) => load_settings(window),
            Err(message) => {
                let content = gtk::Box::new(Vertical, 12);
                content.set_valign(gtk::Align::Center);
                content.append(&label(&message));
                window.set_child(Some(&content));
            }
        },
    );
}

fn library_directory() -> PathBuf {
    glib::user_config_dir().join("repoman")
}

pub(super) fn fits_in_trash(_: &std::path::Path) -> Outcome<bool> {
    Ok(true)
}

pub(super) fn move_to_recycle_bin(paths: &[PathBuf]) -> Outcome<()> {
    for path in paths {
        gio::File::for_path(path).trash(gio::Cancellable::NONE).map_err(|error| error.to_string())?;
    }
    Ok(())
}

pub(super) fn open_terminal(folder: &std::path::Path) -> Outcome<()> {
    const TERMINALS: [&str; 6] = ["xdg-terminal-exec", "x-terminal-emulator", "gnome-terminal", "konsole", "xfce4-terminal", "xterm"];
    let mut terminal = std::env::var_os("TERMINAL")
        .into_iter()
        .chain(TERMINALS.map(Into::into))
        .find_map(|program| std::process::Command::new(program).current_dir(folder).spawn().ok())
        .ok_or("No terminal was found. Set the TERMINAL environment variable to the one you use.")?;
    std::thread::spawn(move || terminal.wait());
    Ok(())
}

pub(super) fn open_path(path: &std::path::Path, reveal: bool) -> Outcome<()> {
    let destination = if reveal && !path.is_dir() { path.parent().unwrap_or(path) } else { path };
    gio::AppInfo::launch_default_for_uri(&gio::File::for_path(destination).uri(), gio::AppLaunchContext::NONE)
        .map_err(|error| error.to_string())
}

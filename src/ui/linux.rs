use super::{
    browser::{Browser, Inspector, Page, Read},
    diff::{LineKind, SplitDiff},
    working_files::WorkingFiles,
};
#[path = "linux/menus.rs"]
mod menus;
#[path = "linux/preferences.rs"]
mod preferences;
#[path = "linux/view.rs"]
mod view;
use crate::settings::{LoadedSettings, PullOptions, Settings, SettingsStore, Workspace};
use crate::settings::{SavedView, SessionLayout};
use crate::vcs::revisions;
use crate::vcs::{
    branches::{self, BranchAction},
    history::{History, HistoryScope, Reference, HISTORY_PAGE},
    Action, Area, Change, Outcome, ProviderKind, Repository,
};
use gtk4::{
    self as gtk, gio, glib,
    prelude::*,
    Orientation::{Horizontal, Vertical},
};
use menus::Operation;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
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
        done(
            gio::spawn_blocking(task)
                .await
                .unwrap_or_else(|_| Err("Worker stopped unexpectedly".into())),
        );
    });
}

fn button(label: &str, clicked: impl Fn() + 'static) -> gtk::Button {
    let button = gtk::Button::with_label(label);
    button.connect_clicked(move |_| clicked());
    button
}

fn label(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build()
}

fn scroll(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .child(child)
        .hexpand(true)
        .vexpand(true)
        .build()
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
    error: RefCell<String>,
    current: RefCell<String>,
}

impl Activity {
    fn details(&self) -> String {
        let jobs = self.running.borrow();
        let state = if jobs.is_empty() {
            format!("Ready  ·  {}", self.current.borrow())
        }
        else {
            jobs.join("    •    ")
        };
        let error = self.error.borrow();
        if error.is_empty() {
            state
        }
        else {
            format!("{error}    ·    {state}")
        }
    }

    fn update(&self) {
        let text = self.details();
        self.bar.set_tooltip_text(Some(&format!("{text}\nClick to open the activity log.")));
        self.bar.set_text(&text.replace('\n', " "));
    }

    fn show_log(&self, owner: &gtk::ApplicationWindow) {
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
        let report = gtk::TextView::builder()
            .editable(false)
            .monospace(true)
            .left_margin(12)
            .top_margin(10)
            .build();
        let buffer = report.buffer();
        buffer.set_text(&format!("{}\n\nCommands, newest first\n\n", self.details()));
        dialog.content_area().append(&scroll(&report));
        dialog.add_button("Close", gtk::ResponseType::Close);
        dialog.set_default_response(gtk::ResponseType::Close);
        dialog.connect_response(|dialog, _| dialog.destroy());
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
    saving: Cell<bool>,
    pending: Cell<bool>,
    tabs: gtk::Box,
    tools: gtk::Box,
    identity: gtk::Box,
    workspaces: gtk::MenuButton,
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
            saving: Cell::new(false),
            pending: Cell::new(false),
            tabs: gtk::Box::new(Horizontal, 0),
            tools: gtk::Box::new(Horizontal, 0),
            identity: gtk::Box::new(Vertical, 0),
            workspaces: gtk::MenuButton::new(),
            body: gtk::Box::new(Vertical, 0),
            activity: Rc::default(),
            panes: RefCell::default(),
        });
        desktop.configure_window();
        let root = gtk::Box::new(Vertical, 0);
        let header = gtk::CenterBox::new();
        header.add_css_class("header");
        let actions = gtk::Box::new(Horizontal, 0);
        let app = desktop.clone();
        actions.append(&tool(
            "Open repository…",
            "folder-open-symbolic",
            move || app.choose_folder(),
        ));
        actions.append(&desktop.tools);
        header.set_start_widget(Some(&actions));
        header.set_center_widget(Some(&desktop.identity));
        desktop.identity.add_css_class("identity");
        let workspace = gtk::Box::new(Horizontal, 4);
        workspace.set_valign(gtk::Align::Center);
        let app = desktop.clone();
        workspace.append(&button("SSH keys", move || app.ssh_keys()));
        let app = desktop.clone();
        workspace.append(&button("Appearance", move || app.appearance()));
        workspace.append(&desktop.workspaces);
        let app = desktop.clone();
        let create = button("+", move || app.new_workspace());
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
                            app.choose_folder();
                            return glib::Propagation::Stop;
                        }
                        Key::Tab | Key::ISO_Left_Tab => {
                            app.next_tab(state.contains(ModifierType::SHIFT_MASK));
                            return glib::Propagation::Stop;
                        }
                        Key::comma => {
                            app.appearance();
                            return glib::Propagation::Stop;
                        }
                        _ => {}
                    }
                }
                let active = app.settings.borrow().workspace().active_repository.clone();
                let pane = active.and_then(|path| app.panes.borrow().get(&path).cloned());
                if let Some(pane) = pane {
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
        let bar = &desktop.activity.bar;
        bar.set_xalign(0.);
        bar.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let app = desktop.clone();
        let status = button("", move || app.activity.show_log(&app.window));
        status.set_child(Some(bar));
        status.add_css_class("status");
        status.set_cursor_from_name(Some("pointer"));
        status.update_property(&[gtk::accessible::Property::Label("Activity log")]);
        root.append(&status);
        window.set_child(Some(&root));
        desktop.show_active();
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
                if let Err(error) = result {
                    app.activity.error.replace(error);
                }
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
        let index = self.settings.borrow().active_workspace;
        let app = self.clone();
        self.activity.task(
            "Opening repositories".into(),
            move || {
                paths
                    .iter()
                    .map(|path| Repository::detect(path))
                    .collect::<Outcome<Vec<_>>>()
            },
            move |result| match result {
                Ok(repositories) => {
                    let mut settings = app.settings.borrow_mut();
                    let workspace = &mut settings.workspaces[index];
                    for repository in repositories {
                        workspace.active_repository = Some(repository.root.clone());
                        if !workspace
                            .repositories
                            .iter()
                            .any(|entry| entry.root == repository.root)
                        {
                            workspace.repositories.push(repository);
                        }
                    }
                    let active = settings.active_workspace == index;
                    drop(settings);
                    app.save();
                    if active {
                        app.show_active();
                    }
                }
                Err(error) => {
                    app.activity.error.replace(error);
                }
            },
        );
    }

    fn new_workspace(self: &Rc<Self>) {
        let dialog = gtk::Dialog::builder()
            .title("New workspace")
            .transient_for(&self.window)
            .modal(true)
            .build();
        let entry = gtk::Entry::builder()
            .placeholder_text("Workspace name")
            .activates_default(true)
            .build();
        dialog.content_area().append(&entry);
        dialog.add_button("Cancel", gtk::ResponseType::Cancel);
        dialog.add_button("Create", gtk::ResponseType::Accept);
        dialog.set_default_response(gtk::ResponseType::Accept);
        let app = self.clone();
        dialog.connect_response(move |dialog, response| {
            if response == gtk::ResponseType::Accept {
                let name = entry.text().trim().to_owned();
                let mut settings = app.settings.borrow_mut();
                if name.is_empty()
                    || settings
                        .workspaces
                        .iter()
                        .any(|workspace| workspace.name == name)
                {
                    entry.set_text("");
                    entry.set_placeholder_text(Some("Enter a unique name"));
                    return;
                }
                settings.active_workspace = settings.workspaces.len();
                settings.workspaces.push(Workspace::new(name));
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
        self.workspaces.set_label(&workspace.name);
        let menu = gtk::Popover::new();
        let items = gtk::Box::new(Vertical, 2);
        for (index, workspace) in settings.workspaces.iter().enumerate() {
            let app = self.clone();
            items.append(&button(&workspace.name, move || {
                app.workspaces.popdown();
                app.settings.borrow_mut().active_workspace = index;
                app.save();
                app.show_active();
            }));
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
            caption.append(&styled("●", "dot"));
            caption.append(&label(&repository.name()));
            tab.set_child(Some(&caption));
            tab.update_property(&[gtk::accessible::Property::Label(&repository.name())]);
            tab.set_focus_on_click(false);
            tab.set_tooltip_text(repository.root.to_str());
            if workspace.active_repository.as_ref() == Some(&repository.root) {
                tab.add_css_class("active");
            }
            self.tabs.append(&tab);
        }
        self.activity.error.take();
        if let Some(repository) = workspace.active() {
            self.activity.current.replace(repository.name());
            let mut panes = self.panes.borrow_mut();
            let pane = panes.entry(repository.root.clone()).or_insert_with(|| {
                let pane = Pane::new(
                    repository.clone(),
                    self.activity.clone(),
                    self.store.temporary_directory(),
                    settings.pull,
                    self.layout
                        .borrow()
                        .views
                        .get(&repository.root)
                        .cloned()
                        .unwrap_or_default(),
                );
                pane.restore(&settings.appearance);
                pane
            });
            self.tools.append(&pane.toolbar);
            self.identity.append(&pane.title);
            self.identity.append(&pane.reference);
            self.body.append(&pane.root);
            pane.keys
                .replace(settings.effective_keys(&repository.root).to_owned());
            pane.refresh(None);
        }
        else {
            self.activity.current.replace(workspace.name.clone());
            self.tabs
                .append(&styled("   Drop repository folders here", "meta"));
            let empty = gtk::Label::new(Some(
                "Drop a Git repository or SVN working copy here to get started.",
            ));
            empty.set_vexpand(true);
            self.drop_target(&empty);
            self.body.append(&empty);
        }
        self.activity.update();
    }
}

const PAGE: usize = 100;

// Populate only one page of native widgets, even for very large working copies.
fn rows(
    parent: &gtk::Box,
    count: usize,
    selected: Option<usize>,
    row_widget: impl Fn(usize) -> gtk::Box + 'static,
    select: impl Fn(usize) + 'static,
) -> gtk::ListBox {
    clear(parent);
    let list = gtk::ListBox::new();
    let result = list.clone();
    list.set_selection_mode(gtk::SelectionMode::Single);
    let page = Rc::new(Cell::new(0));
    let content = scroll(&list);
    content.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    parent.append(&content);
    let position = label("");
    let counter = position.clone();
    let offset_for_page = page.clone();
    let populate = Rc::new(move |start: usize| {
        page.set(start);
        while let Some(row) = list.first_child() {
            list.remove(&row);
        }
        let end = (start + PAGE).min(count);
        for index in start..end {
            list.append(&row_widget(index));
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
            if let Some(row) = scroller.selected_row() {
                if let Some(scroll) = scroller
                    .ancestor(gtk::ScrolledWindow::static_type())
                    .and_downcast::<gtk::ScrolledWindow>()
                {
                    let adjustment = scroll.vadjustment();
                    let top = row.allocation().y() as f64;
                    adjustment.clamp_page(top, top + row.height() as f64);
                }
            }
        });
    }
    let offset = offset_for_page.clone();
    result.connect_row_selected(move |_, row| {
        if let Some(row) = row {
            select(offset.get() + row.index() as usize);
        }
    });
    if count > PAGE {
        let controls = gtk::Box::new(Horizontal, 6);
        let previous = populate.clone();
        let current = offset_for_page.clone();
        controls.append(&button("‹", move || {
            previous(current.get().saturating_sub(PAGE))
        }));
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
    dividers: RefCell<HashMap<&'static str, gtk::Paned>>,
    saved: RefCell<SavedView>,
    repository: Repository,
    keys: RefCell<Vec<PathBuf>>,
    temporary: PathBuf,
    pull: PullOptions,
    activity: Rc<Activity>,
    root: gtk::Box,
    toolbar: gtk::Box,
    title: gtk::Label,
    reference: gtk::Label,
    references: gtk::Box,
    filter: gtk::SearchEntry,
    stack: gtk::Stack,
    local_button: gtk::Button,
    history_button: gtk::Button,
    changes: [gtk::Box; 2],
    titles: [gtk::Label; 2],
    selections: [glib::WeakRef<gtk::ListBox>; 2],
    selected: RefCell<Option<Change>>,
    working: RefCell<Option<Arc<WorkingFiles>>>,
    transfers: [gtk::Button; 2],
    commit: gtk::Button,
    message: gtk::Entry,
    description: gtk::TextView,
    preview: Rc<Preview>,
    browser: RefCell<Browser>,
    revisions: gtk::Box,
    inspector: gtk::Box,
    tabs: [gtk::Button; 3],
    historical: Rc<Preview>,
    busy: Cell<bool>,
    preview_generation: Cell<u64>,
}

const INSPECTORS: [Inspector; 3] = [Inspector::Commit, Inspector::Changes, Inspector::Tree];

impl Pane {
    fn new(
        repository: Repository,
        activity: Rc<Activity>,
        temporary: PathBuf,
        pull: PullOptions,
        saved: SavedView,
    ) -> Rc<Self> {
        let git = repository.kind == ProviderKind::Git;
        let column = || gtk::Box::new(Vertical, 0);
        let pane = Rc::new(Self {
            dividers: RefCell::default(),
            saved: RefCell::new(saved),
            title: styled(&repository.name(), "title"),
            repository,
            activity,
            temporary,
            pull,
            keys: RefCell::default(),
            root: column(),
            toolbar: gtk::Box::new(Horizontal, 0),
            reference: styled("", "meta"),
            references: column(),
            filter: gtk::SearchEntry::new(),
            stack: gtk::Stack::new(),
            local_button: gtk::Button::with_label("Local changes"),
            history_button: gtk::Button::with_label("All commits"),
            changes: [column(), column()],
            titles: [label(""), label("")],
            selections: Default::default(),
            selected: RefCell::default(),
            working: RefCell::default(),
            transfers: [
                gtk::Button::with_label(if git { "Stage" } else { "Add" }),
                gtk::Button::with_label("Unstage"),
            ],
            commit: gtk::Button::with_label(if git {
                "Commit staged"
            }
            else {
                "Commit selected"
            }),
            message: gtk::Entry::builder()
                .placeholder_text("Commit subject")
                .build(),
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
            busy: Cell::new(false),
            preview_generation: Cell::new(0),
        });
        pane.title.set_xalign(0.5);
        pane.reference.set_xalign(0.5);
        let weak = Rc::downgrade(&pane);
        pane.toolbar
            .append(&tool("Refresh", "view-refresh-symbolic", move || {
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
                _ => continue,
            };
            let weak = Rc::downgrade(&pane);
            pane.toolbar.append(&tool(name, icon, move || {
                if let Some(pane) = weak.upgrade() {
                    pane.refresh(Some(action));
                }
            }));
        }
        let sidebar = column();
        sidebar.add_css_class("sidebar");
        sidebar.append(&styled(&pane.repository.name(), "title"));
        pane.bind(&pane.local_button, |pane| pane.local());
        pane.bind(&pane.history_button, |pane| pane.browse(HistoryScope::All));
        for nav in [&pane.local_button, &pane.history_button] {
            nav.add_css_class("nav");
            if let Some(caption) = nav.child().and_downcast::<gtk::Label>() {
                caption.set_xalign(0.);
            }
            sidebar.append(nav);
        }
        if git {
            sidebar.append(&styled("References", "title"));
            pane.filter.set_placeholder_text(Some("Filter references"));
            let weak = Rc::downgrade(&pane);
            pane.filter.connect_search_changed(move |_| {
                if let Some(pane) = weak.upgrade() {
                    pane.show_references();
                }
            });
            sidebar.append(&pane.filter);
            sidebar.append(&pane.references);
        }
        let file_group = |group: usize| {
            let list = column();
            list.set_vexpand(true);
            pane.changes[group].set_vexpand(true);
            let header = gtk::Box::new(Horizontal, 4);
            header.add_css_class("heading");
            pane.titles[group].set_hexpand(true);
            header.append(&pane.titles[group]);
            let transfer = &pane.transfers[group];
            transfer.set_sensitive(false);
            pane.bind(transfer, |pane| pane.transfer());
            header.append(transfer);
            list.append(&header);
            list.append(&pane.changes[group]);
            list
        };
        let lists = column();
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
        pane.commit.set_sensitive(false);
        pane.commit.set_halign(gtk::Align::End);
        pane.commit.add_css_class("primary");
        pane.bind(&pane.commit, |pane| pane.refresh(Some(Action::Commit)));
        editor.append(&pane.commit);
        right.append(&editor);
        pane.stack.add_named(
            &pane.divider("files", Horizontal, &lists, &right, 415),
            Some("local"),
        );
        let bottom = column();
        let tabs = gtk::Box::new(Horizontal, 0);
        tabs.add_css_class("strip");
        for (index, tab) in pane.tabs.iter().enumerate() {
            pane.bind(tab, move |pane| pane.inspect(INSPECTORS[index]));
            tabs.append(tab);
        }
        bottom.append(&tabs);
        bottom.append(&pane.inspector);
        pane.stack.add_named(
            &pane.divider("history", Vertical, &pane.revisions, &bottom, 320),
            Some("history"),
        );
        let body = pane.divider("sidebar", Horizontal, &sidebar, &pane.stack, 250);
        body.set_vexpand(true);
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
        match key {
            Key::F5 => self.refresh(None),
            Key::r if control => self.refresh(None),
            Key::S if control && state.contains(ModifierType::SHIFT_MASK) && !self.in_history() => {
                self.all(false)
            }
            Key::U if control && state.contains(ModifierType::SHIFT_MASK) && !self.in_history() => {
                self.all(true)
            }
            Key::_3 if control && self.in_history() => self.inspect(Inspector::Commit),
            Key::_4 if control && self.in_history() => self.inspect(Inspector::Changes),
            Key::_5 if control && self.in_history() => self.inspect(Inspector::Tree),
            Key::_1 if control => self.local(),
            Key::_2 if control => self.browse(HistoryScope::All),
            Key::f if control && self.filter.parent().is_some() => {
                self.filter.grab_focus();
            }
            Key::Return if control && !self.in_history() && self.commit.is_sensitive() => {
                self.refresh(Some(Action::Commit))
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
        let selected = self.selected.borrow();
        match (self.repository.kind, selected.as_ref()?.area) {
            (ProviderKind::Git, Area::Staged) => Some(Action::Unstage),
            (ProviderKind::Git, Area::Working | Area::Untracked) => Some(Action::Stage),
            (ProviderKind::Svn, Area::Untracked) => Some(Action::Add),
            (ProviderKind::Svn, Area::Missing) => Some(Action::MarkDeleted),
            _ => None,
        }
    }

    fn error(&self, message: String) {
        self.activity
            .error
            .replace(format!("{} · {message}", self.repository.name()));
        self.activity.update();
    }

    fn refresh(self: &Rc<Self>, action: Option<Action>) {
        self.operate(Operation::Standard(action));
    }

    fn operate(self: &Rc<Self>, request: Operation) {
        let action = request.action();
        if self.busy.replace(true) {
            return;
        }
        self.toolbar.set_sensitive(false);
        self.root.set_sensitive(action.is_none());
        self.activity.error.take();
        let repository = self.repository.clone();
        let keys = self.keys.borrow().clone();
        let temporary = self.temporary.clone();
        let mut message = self.message.text().to_string();
        let body = self.description.buffer();
        let description = body.text(&body.start_iter(), &body.end_iter(), false);
        if !message.trim().is_empty() && !description.trim().is_empty() {
            message.push_str("\n\n");
            message.push_str(&description);
        }
        let selected = self.selected.borrow().clone();
        let branch = self
            .browser
            .borrow()
            .log
            .as_ref()
            .and_then(|log| log.current_branch())
            .cloned();
        let pull = self.pull;
        let current = self.working.borrow().clone();
        let pane = self.clone();
        let name = format!(
            "{} {}",
            action.map(Action::progress).unwrap_or("Refreshing"),
            repository.name()
        );
        self.activity.task(
            name,
            move || {
                let provider = repository.kind.provider();
                let operation = match request {
                    Operation::Branch(operation, target, name) => branches::apply(
                        &repository,
                        &keys,
                        operation,
                        &target,
                        branch.as_ref().map(|reference| reference.target.as_str()),
                        &name,
                        Default::default(),
                    ),
                    Operation::Revision(_, id, revision) => {
                        revisions::apply(&repository, &keys, &[id], &revision)
                    }
                    Operation::File(operation, file) => {
                        provider.apply(&repository, &keys, operation, &[file], "", &temporary)
                    }
                    Operation::Group(operation, files) => {
                        let paths: Vec<_> = files
                            .status
                            .changes
                            .iter()
                            .filter(|change| {
                                matches!(
                                    (operation, change.area),
                                    (Action::Stage, Area::Working | Area::Untracked)
                                        | (Action::Unstage, Area::Staged)
                                )
                            })
                            .cloned()
                            .collect();
                        provider.apply(&repository, &keys, operation, &paths, "", &temporary)
                    }
                    Operation::Standard(Some(Action::Branch(operation))) => branch
                        .ok_or_else(|| "No current branch. Refresh and try again.".to_string())
                        .and_then(|branch| {
                            if operation == BranchAction::Pull {
                                let upstream = branch
                                    .upstream
                                    .as_ref()
                                    .ok_or("Set an upstream before pulling.")?;
                                branches::pull(
                                    &repository,
                                    &keys,
                                    &branches::PullRequest {
                                        remote: upstream.remote.clone(),
                                        branch: upstream.name.clone(),
                                        rebase: pull.rebase,
                                        autostash: pull.autostash,
                                    },
                                    &branch.target,
                                )
                            }
                            else {
                                branches::apply(
                                    &repository,
                                    &keys,
                                    operation,
                                    &branch,
                                    Some(&branch.target),
                                    "",
                                    Default::default(),
                                )
                            }
                        }),
                    Operation::Standard(Some(action)) => provider.apply(
                        &repository,
                        &keys,
                        action,
                        selected.as_slice(),
                        &message,
                        &temporary,
                    ),
                    Operation::Standard(None) => Ok(String::new()),
                };
                let files = provider.status(&repository, &keys, false).map(|status| {
                    if let Some(previous) = current.filter(|files| {
                        files.status.changes == status.changes
                            && files.status.reference == status.reference
                            && files.status.in_progress == status.in_progress
                    }) {
                        return previous;
                    }
                    Arc::new(WorkingFiles::build(
                        Arc::new(status),
                        Default::default(),
                        Default::default(),
                        "".into(),
                    ))
                });
                Ok((operation, files))
            },
            move |result| {
                pane.busy.set(false);
                pane.root.set_sensitive(true);
                pane.toolbar.set_sensitive(true);
                match result {
                    Ok((operation, files)) => {
                        if operation.is_ok() && action == Some(Action::Commit) {
                            pane.message.set_text("");
                            pane.description.buffer().set_text("");
                        }
                        match files {
                            Ok(files) => pane.show_files(files),
                            Err(error) => {
                                pane.working.take();
                                for button in &pane.transfers {
                                    button.set_sensitive(false);
                                }
                                pane.commit.set_sensitive(false);
                                pane.error(error);
                            }
                        }
                        if let Err(error) = operation {
                            pane.error(error);
                        }
                        pane.browser.borrow_mut().reload_history();
                        pane.read();
                    }
                    Err(error) => pane.error(error),
                }
            },
        );
    }

    fn show_files(self: &Rc<Self>, files: Arc<WorkingFiles>) {
        if let Some(state) = &files.status.in_progress {
            self.error(state.description.clone());
        }
        self.reference.set_text(&format!(
            "{}   {}",
            self.repository.kind.name(),
            files.status.reference
        ));
        self.local_button
            .set_label(&format!("Local changes  ({})", files.status.changes.len()));
        let previous = self.selected.borrow().clone();
        let git = self.repository.kind == ProviderKind::Git;
        if self
            .working
            .borrow()
            .as_ref()
            .is_some_and(|old| Arc::ptr_eq(old, &files))
        {
            self.select_change(previous);
            return;
        }
        self.working.replace(Some(files.clone()));
        self.select_change(None);
        self.commit
            .set_sensitive(git && files.file_counts[1] > 0 && files.status.in_progress.is_none());
        let mut saved = self.saved.borrow_mut();
        let initial = saved.file.take().map(|path| (path, saved.staged));
        drop(saved);
        let restore = previous
            .map(|file| (file.path, file.area == Area::Staged))
            .or(initial)
            .and_then(|(path, staged)| {
                let key = (path.to_lowercase(), path.as_str());
                let group = usize::from(staged);
                [group, 1 - group].into_iter().find_map(|group| {
                    files.rows[group]
                        .binary_search_by(|row| {
                            let path = &files.status.changes[row.change.unwrap()].path;
                            (path.to_lowercase(), path.as_str()).cmp(&key)
                        })
                        .ok()
                        .map(|index| (group, index))
                })
            })
            .or_else(|| {
                files
                    .rows
                    .iter()
                    .position(|rows| !rows.is_empty())
                    .map(|group| (group, 0))
            });
        for group in 0..if git { 2 } else { 1 } {
            let count = files.rows[group].len();
            let title = if git {
                ["Unstaged", "Staged"][group]
            }
            else {
                "Working copy"
            };
            self.titles[group].set_text(&format!("{title}  ({count})"));
            let source = files.clone();
            let at = move |index: usize| {
                source.status.changes[source.rows[group][index].change.unwrap()].clone()
            };
            let cell = at.clone();
            let weak = Rc::downgrade(self);
            let owner = weak.clone();
            let list = rows(
                &self.changes[group],
                count,
                restore
                    .filter(|&(selected, _)| selected == group)
                    .map(|(_, index)| index),
                move |index| {
                    let change = cell(index);
                    let row = file_row(&change.status, &change.path);
                    let weak = owner.clone();
                    context(&row, move |menu| {
                        let Some(pane) = weak.upgrade() else {
                            return;
                        };
                        if let Some(list) = pane.selections[group].upgrade() {
                            list.select_row(list.row_at_index((index % PAGE) as i32).as_ref());
                        }
                        pane.file_menu(menu, &change);
                    });
                    row
                },
                move |index| {
                    if let Some(pane) = weak.upgrade() {
                        if let Some(other) = pane.selections[1 - group].upgrade() {
                            other.unselect_all();
                        }
                        pane.select_change(Some(at(index)));
                    }
                },
            );
            self.selections[group].set(Some(&list));
            let weak = Rc::downgrade(self);
            list.connect_row_selected(move |_, row| {
                if row.is_none() {
                    if let Some(pane) = weak.upgrade() {
                        pane.select_change(None);
                    }
                }
            });
            let weak = Rc::downgrade(self);
            list.connect_row_activated(move |_, _| {
                if let Some(pane) = weak.upgrade() {
                    pane.transfer();
                }
            });
            list.set_activate_on_single_click(false);
        }
        if let Some((group, index)) = restore {
            self.select_change(Some(
                files.status.changes[files.rows[group][index].change.unwrap()].clone(),
            ));
        }
    }

    fn select_change(self: &Rc<Self>, change: Option<Change>) {
        self.selected.replace(change.clone());
        let action = self.transfer_action();
        self.transfers[0].set_sensitive(matches!(
            action,
            Some(Action::Add | Action::MarkDeleted | Action::Stage)
        ));
        self.transfers[1].set_sensitive(action == Some(Action::Unstage));
        if self.repository.kind == ProviderKind::Svn {
            self.transfers[0].set_label(if action == Some(Action::MarkDeleted) {
                "Mark deleted"
            }
            else {
                "Add"
            });
            self.commit.set_sensitive(
                change
                    .as_ref()
                    .is_some_and(|file| file.area == Area::Versioned),
            );
        }
        let generation = self.preview_generation.get() + 1;
        self.preview_generation.set(generation);
        let Some(file) = change else {
            self.preview.title.set_text("Diff");
            self.preview.show(None);
            return;
        };
        self.preview.title.set_text(&file.path);
        let repository = self.repository.clone();
        let keys = self.keys.borrow().clone();
        let pane = self.clone();
        self.activity.task(
            format!("Reading diff · {}", repository.name()),
            move || {
                repository
                    .kind
                    .provider()
                    .diff(&repository, &keys, &file)
                    .map(|text| Arc::new(FormattedDiff::historical(&text, false)))
            },
            move |result| {
                if pane.preview_generation.get() != generation {
                    return;
                }
                match result {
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
    }

    fn browse(self: &Rc<Self>, scope: HistoryScope) {
        self.stack.set_visible_child_name("history");
        mark(&self.local_button, false);
        mark(&self.history_button, true);
        self.browser.borrow_mut().show_history(scope);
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
        let Some(read) = browser
            .wanted_log(self.repository.kind, Default::default())
            .or_else(|| browser.wanted_detail())
        else {
            return;
        };
        let generation = browser.generation;
        let worker = browser.reader(
            read.clone(),
            self.repository.clone(),
            self.keys.borrow().clone(),
        );
        browser.busy = Some(read.clone());
        let pane = self.clone();
        self.activity.task(
            format!("{} · {}", read.label(), self.repository.name()),
            {
                let saved = self.saved.borrow();
                let revision = saved.revision.clone();
                let path = saved.historical_file.clone();
                move || {
                    use super::browser::ReadResult;
                    let result = worker()?;
                    let selection = match &result {
                        ReadResult::Log(log, _) => revision
                            .and_then(|id| log.revisions.iter().position(|row| row.id == id)),
                        ReadResult::Files(files) => path.and_then(|name| {
                            files.nodes.iter().position(|node| node.file.path == name)
                        }),
                        _ => None,
                    };
                    Ok((result, selection))
                }
            },
            move |result| {
                let mut browser = pane.browser.borrow_mut();
                browser.busy = None;
                let log = matches!(read, Read::Log { .. });
                if browser.generation == generation
                    && (log || browser.wanted_detail().as_ref() == Some(&read))
                {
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
                        && browser.log.as_ref().is_some_and(|current| {
                            previous
                                .as_ref()
                                .is_none_or(|old| !Arc::ptr_eq(old, current))
                        });
                    let refs = changed
                        && browser.log.as_ref().is_some_and(|current| {
                            previous.as_ref().is_none_or(|old| {
                                !Arc::ptr_eq(&old.references, &current.references)
                            })
                        });
                    drop(browser);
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
        let filter = query.to_lowercase();
        let pane = self.clone();
        let references = log.references.clone();
        background(
            move || {
                let mut matching: HashMap<_, Vec<usize>> = HashMap::new();
                for (index, reference) in references.iter().enumerate() {
                    if filter.is_empty() || reference.name.to_lowercase().contains(&filter) {
                        matching.entry(reference.group).or_default().push(index);
                    }
                }
                Ok(matching)
            },
            move |result| {
                if pane.filter.text() == query
                    && pane
                        .browser
                        .borrow()
                        .log
                        .as_ref()
                        .is_some_and(|active| Arc::ptr_eq(&active.references, &log.references))
                {
                    if let Ok(groups) = result {
                        pane.render_references(log, groups);
                    }
                }
            },
        );
    }

    fn render_references(
        self: &Rc<Self>,
        log: Arc<History>,
        mut matching: HashMap<&'static str, Vec<usize>>,
    ) {
        clear(&self.references);
        let groups = gtk::Box::new(Vertical, 0);
        for group in ["Branches", "Remotes", "Tags", "Stashes"] {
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
            let indices = matching.remove(group).unwrap_or_default();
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
        mut indices: std::vec::IntoIter<usize>,
    ) {
        for index in indices.by_ref().take(PAGE) {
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
            let text = label(&format!("  {icon}   {}", reference.name));
            if reference.current {
                text.add_css_class("current");
            }
            entry.set_child(Some(&text));
            entry.set_hexpand(true);
            entry.set_tooltip_text(Some(&reference.name));
            row.append(&entry);
            let name = reference.name.clone();
            let target = reference.target.clone();
            let branch = reference.clone();
            let weak = Rc::downgrade(self);
            context(&row, move |menu| {
                let name = name.clone();
                let target = target.clone();
                let weak = weak.clone();
                if let Some(pane) = weak.upgrade() {
                    pane.branch_menu(menu, &branch);
                }
                item(menu, "Show history", move || {
                    if let Some(pane) = weak.upgrade() {
                        pane.browse(HistoryScope::Reference(target.clone()));
                    }
                });
                item(menu, "Copy reference name", move || copy(&name));
            });
            entries.append(&row);
        }
        if indices.len() > 0 {
            let more = gtk::Button::with_label("Show more…");
            let weak = Rc::downgrade(self);
            let remaining = Cell::new(Some(indices));
            more.connect_clicked(move |button| {
                if let (Some(pane), Some(parent), Some(indices)) = (
                    weak.upgrade(),
                    button.parent().and_downcast::<gtk::Box>(),
                    remaining.take(),
                ) {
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
            move |index| {
                let row = revision_row(data.clone(), index);
                let owner = owner.clone();
                let revision = &data.revisions[index];
                let id = revision.id.clone();
                let subject = revision.subject.clone();
                context(&row, move |menu| {
                    if let Some(pane) = owner.upgrade() {
                        pane.revision_menu(menu, &id, &subject);
                    }
                });
                row
            },
            move |index| {
                if let Some(pane) = weak.upgrade() {
                    let mut browser = pane.browser.borrow_mut();
                    browser.select_revision(Some(index));
                    browser.selected_revisions = vec![index];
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
        let Some(revision) = browser
            .log
            .as_ref()
            .and_then(|log| log.revisions.get(browser.revision?))
        else {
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
            identity.append(&styled(
                &format!("{}   {}", revision.author, revision.email),
                "current",
            ));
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
            self.inspector.append(&self.divider(
                "inspector",
                Horizontal,
                &files,
                &self.historical.root,
                380,
            ));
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

    fn file_nodes(
        self: &Rc<Self>,
        files: &gtk::Box,
        page: Arc<super::browser::FilePage>,
        visible: Rc<Vec<usize>>,
    ) {
        let browser = self.browser.borrow();
        let selected = browser
            .file
            .filter(|&id| browser.tab != Inspector::Commit && !page.nodes[id].directory)
            .and_then(|id| visible.binary_search(&id).ok());
        let indices = visible.clone();
        let source = page.clone();
        let weak = Rc::downgrade(self);
        let tree = browser.tab == Inspector::Tree;
        rows(
            files,
            visible.len(),
            selected,
            move |index| {
                let node = &source.nodes[indices[index]];
                let name = if tree {
                    format!(
                        "{}{}",
                        "    ".repeat(node.depth),
                        node.file.path.rsplit('/').next().unwrap_or("")
                    )
                }
                else {
                    node.file.path.clone()
                };
                file_row(&node.file.status, &name)
            },
            move |index| {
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
pub fn run() {
    if std::env::var_os("GSK_RENDERER").is_none()
        && (std::env::var_os("WSL_DISTRO_NAME").is_some()
            || std::env::var_os("WSL_INTEROP").is_some())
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
            .title("RepoMan")
            .default_width(1440)
            .default_height(880)
            .build();
        window.set_child(Some(&label("Opening workspaces…")));
        window.present();
        background(
            || SettingsStore::open(glib::user_config_dir().join("repoman")),
            move |result| match result {
                Ok(loaded) => Desktop::start(window, loaded),
                Err(message) => window.set_child(Some(&label(&message))),
            },
        );
    });
    application.run_with_args(&["repoman"]);
}

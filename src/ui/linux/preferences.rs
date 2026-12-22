use super::*;
use crate::settings::{parse_keys, Appearance, ColorScheme, FontChoice, KeyScope, SavedWindow};
use crate::ui::palette::{Palette, DARK, LIGHT, REPO};
use gtk::pango;

fn choose_private_key(owner: &gtk::Dialog, buffer: gtk::TextBuffer) {
    use gtk::ResponseType::{Accept, Cancel};

    let dialog = gtk::FileChooserDialog::new(
        Some("Private key"),
        Some(owner),
        gtk::FileChooserAction::Open,
        &[("Cancel", Cancel), ("Open", Accept)],
    );
    dialog.set_modal(true);
    dialog.set_default_response(Accept);
    forms::action_keys(&dialog, false);
    dialog.present();
    let chooser = dialog.content_area().first_child().and_downcast::<gtk::FileChooserWidget>();
    let visibility_changed = Rc::new(Cell::new(false));
    if let Some(chooser) = &chooser {
        let changed = visibility_changed.clone();
        chooser.connect_show_hidden(move |_| changed.set(!changed.get()));
        if !gio::Settings::new("org.gtk.gtk4.Settings.FileChooser").boolean("show-hidden") {
            chooser.emit_show_hidden();
        }
    }
    dialog.connect_response(move |dialog, response| {
        if response == Accept {
            if let Some(path) = dialog.file().and_then(|file| file.path()) {
                let prefix = if buffer.char_count() > 0 { "\n" } else { "" };
                buffer.insert(&mut buffer.end_iter(), &format!("{prefix}{}", path.display()));
            }
        }
        // GTK saves visibility on unmap. Hiding files earlier clears a hidden selection.
        if visibility_changed.get() {
            if let Some(chooser) = &chooser {
                chooser.emit_show_hidden();
            }
        }
        dialog.destroy();
    });
}

fn color(rgb: u32) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb & 255, (rgb >> 8) & 255, (rgb >> 16) & 255)
}

fn font_name(font: &FontChoice) -> String {
    format!("\"{}\"", font.family.replace(['"', '\\', '\r', '\n'], ""))
}

impl Preview {
    pub(super) fn colors(&self, palette: &Palette) {
        for buffer in &self.buffers {
            for (name, background, foreground) in [
                ("added", palette.added_line, palette.added_ink),
                ("removed", palette.removed_line, palette.removed_ink),
                ("hunk", palette.inspect, palette.muted),
                ("padding", palette.panel, palette.disabled),
            ] {
                if let Some(tag) = buffer.tag_table().lookup(name) {
                    tag.set_property("paragraph-background", color(background));
                    tag.set_property("foreground", color(foreground));
                }
            }
            for (name, background) in ["added-words", "removed-words"].into_iter().zip(palette.changed_words()) {
                if let Some(tag) = buffer.tag_table().lookup(name) {
                    tag.set_property("background", color(background));
                }
            }
        }
    }
}

fn palette(appearance: &Appearance) -> &'static Palette {
    match appearance.scheme {
        ColorScheme::Dark => &DARK,
        ColorScheme::Light => &LIGHT,
        ColorScheme::Repo => &REPO,
    }
}

impl Desktop {
    pub(super) fn apply_appearance(&self) {
        let settings = self.settings.borrow();
        let style = &settings.appearance;
        let theme = palette(style);
        let mut css = String::new();
        for (name, value) in [
            ("canvas", theme.canvas),
            ("ink", theme.ink),
            ("chrome", theme.chrome),
            ("edge", theme.edge),
            ("panel", theme.panel),
            ("muted", theme.muted),
            ("button", theme.button),
            ("field", theme.field),
            ("accent", theme.accent),
            ("inactive", theme.inactive_selection),
            ("selected", theme.selected),
            ("disabled", theme.disabled),
            ("inspect", theme.inspect),
            ("head", theme.head_row()),
        ] {
            css.push_str(&format!("@define-color rm_{name} {};\n", color(value)));
        }
        for (kind, class) in REFERENCE_LABEL_CLASSES {
            let chip = theme.reference_chip(kind);
            css.push_str(&format!(
                ".refs.{class} {{ background: {}; color: {}; border: 1px solid {}; }}\n",
                color(chip.fill),
                color(chip.ink),
                color(chip.border)
            ));
        }
        css.push_str(
            &include_str!("style.css")
                .replace("INTERFACE_FONT", &font_name(&style.interface_font))
                .replace("DIFF_FONT", &font_name(&style.diff_font))
                .replace("INTERFACE_SIZE", &format!("{}pt", style.interface_font.points))
                .replace("DIFF_SIZE", &format!("{}pt", style.diff_font.points)),
        );
        self.css.load_from_data(&css);
        for pane in self.panes.borrow().values() {
            pane.preview.colors(theme);
            pane.historical.colors(theme);
        }
    }

    pub(super) fn appearance(self: &Rc<Self>) {
        let style = self.settings.borrow().appearance.clone();
        let dialog = preferences_dialog(&self.window, "Appearance");
        let body = dialog.content_area();
        let scheme = gtk::DropDown::from_strings(&["Dark", "Light", "Repo"]);
        scheme.set_selected(match style.scheme {
            ColorScheme::Dark => 0,
            ColorScheme::Light => 1,
            ColorScheme::Repo => 2,
        });
        body.append(&label("Color scheme"));
        body.append(&scheme);
        let choose = |heading: &str, font: &FontChoice| {
            body.append(&label(heading));
            let picker = gtk::FontButton::with_font(&format!("{} {}", font.family, font.points));
            body.append(&picker);
            picker
        };
        let interface = choose("Interface font and size", &style.interface_font);
        let diff = choose("Diff font and size", &style.diff_font);
        let app = self.clone();
        dialog.connect_response(move |dialog, response| {
            if response == gtk::ResponseType::Accept {
                let selected = |picker: &gtk::FontButton, previous: &FontChoice, max| {
                    let Some(description) = picker.font_desc() else {
                        return previous.clone();
                    };
                    FontChoice {
                        family: description
                            .family()
                            .map(|name| name.to_string())
                            .unwrap_or_else(|| previous.family.clone()),
                        points: ((description.size() / pango::SCALE) as u16).clamp(FontChoice::MIN_POINTS, max),
                    }
                };
                app.settings.borrow_mut().appearance = Appearance {
                    scheme: match scheme.selected() {
                        1 => ColorScheme::Light,
                        2 => ColorScheme::Repo,
                        _ => ColorScheme::Dark,
                    },
                    interface_font: selected(&interface, &style.interface_font, FontChoice::MAX_INTERFACE_POINTS),
                    diff_font: selected(&diff, &style.diff_font, FontChoice::MAX_DIFF_POINTS),
                };
                app.apply_appearance();
                app.save();
            }
            dialog.close();
        });
        dialog.present();
    }

    pub(super) fn session(&self) -> SessionLayout {
        let mut layout = self.layout.borrow().clone();
        let (width, height) = self.window.default_size();
        layout.window = Some(SavedWindow { left: 0, top: 0, width, height, maximized: self.window.is_maximized() });
        for (path, pane) in self.panes.borrow().iter() {
            let browser = pane.browser.borrow();
            let view = layout.views.entry(path.clone()).or_default();
            view.history = pane.in_history();
            view.scope = browser.scope.clone();
            view.history_limit = browser.limit;
            view.inspector = INSPECTORS.iter().position(|tab| *tab == browser.tab).unwrap_or_default();
            if let Some(log) = &browser.log {
                view.revision =
                    browser.revision.and_then(|index| log.revisions.get(index)).map(|revision| revision.id.clone());
                view.historical_file = browser
                    .files
                    .as_ref()
                    .and_then(|files| files.nodes.get(browser.file?))
                    .map(|node| node.file.path.clone());
            }
            if pane.working.borrow().is_some() {
                let file = pane.selected.borrow();
                view.file = file.as_ref().map(|change| change.path.clone());
                view.staged = file.as_ref().is_some_and(|change| change.area == Area::Staged);
            }
            for (name, divider) in pane.dividers.borrow().iter() {
                if divider.position() > 0 {
                    view.dividers.insert(name.to_string(), divider.position());
                }
            }
        }
        layout
    }

    pub(super) fn configure_window(self: &Rc<Self>) {
        gtk::style_context_add_provider_for_display(
            &gtk::prelude::WidgetExt::display(&self.window),
            &self.css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        self.apply_appearance();
        if let Some(window) = self.layout.borrow().window {
            self.window.set_default_size(window.width.clamp(720, 7680), window.height.clamp(480, 4320));
            if window.maximized {
                self.window.maximize();
            }
        }
        let app = self.clone();
        let owner = Rc::downgrade(self);
        let external = Cell::new(false);
        self.window.connect_is_active_notify(move |window| {
            let Some(app) = owner.upgrade() else { return };
            if !window.is_active() {
                external.set(!app.application.windows().iter().any(|other| other != window && other.is_visible()));
            }
            else if external.replace(false) {
                if let Some(pane) = app.active_pane() {
                    if commands::refresh_due(pane.last_scan.get()) && !pane.busy.get() {
                        pane.refresh(None);
                    }
                }
            }
        });
        self.window.connect_close_request(move |_| {
            app.save();
            glib::Propagation::Proceed
        });
    }

    pub(super) fn drop_target(self: &Rc<Self>, strip: &impl IsA<gtk::Widget>) {
        let target = gtk::DropTarget::new(gtk::gdk::FileList::static_type(), gtk::gdk::DragAction::COPY);
        let app = self.clone();
        target.connect_drop(move |_, value, _, _| {
            let Ok(list) = value.get::<gtk::gdk::FileList>() else {
                return false;
            };
            let paths: Vec<_> = list.files().iter().filter_map(|file| file.path()).collect();
            if paths.is_empty() {
                return false;
            }
            app.open(paths);
            true
        });
        strip.add_controller(target);
    }

    pub(super) fn next_tab(self: &Rc<Self>, backwards: bool) {
        let mut settings = self.settings.borrow_mut();
        let workspace = settings.workspace_mut();
        let count = workspace.repositories.len();
        if count < 2 {
            return;
        }
        let current = workspace
            .repositories
            .iter()
            .position(|repo| Some(&repo.root) == workspace.active_repository.as_ref())
            .unwrap_or(0);
        let offset = if backwards { count - 1 } else { 1 };
        workspace.active_repository = Some(workspace.repositories[(current + offset) % count].root.clone());
        drop(settings);
        self.show_active();
        self.save();
    }
}

pub(super) fn preferences_dialog(window: &gtk::ApplicationWindow, name: &str) -> gtk::Dialog {
    let dialog = gtk::Dialog::builder().title(name).transient_for(window).modal(true).default_width(430).build();
    let body = dialog.content_area();
    body.set_spacing(8);
    body.set_margin_start(15);
    body.set_margin_end(15);
    body.set_margin_top(15);
    body.set_margin_bottom(15);
    dialog.add_button("Cancel", gtk::ResponseType::Cancel);
    dialog.add_button("Save", gtk::ResponseType::Accept);
    forms::action_keys(&dialog, false);
    dialog
}

impl Pane {
    pub(super) fn divider(
        &self,
        name: &'static str,
        axis: gtk::Orientation,
        first: &impl IsA<gtk::Widget>,
        second: &impl IsA<gtk::Widget>,
        default: i32,
    ) -> gtk::Paned {
        if let Some(divider) = self.dividers.borrow().get(name) {
            divider.set_start_child(Some(first));
            divider.set_end_child(Some(second));
            return divider.clone();
        }
        let position = self.saved.borrow().dividers.get(name).copied().unwrap_or(default);
        let divider = split(axis, first, second, position);
        self.dividers.borrow_mut().insert(name, divider.clone());
        divider
    }
    pub(super) fn restore(&self, style: &Appearance) {
        self.preview.colors(palette(style));
        self.historical.colors(palette(style));
        let saved = self.saved.borrow();
        self.browser.borrow_mut().scope = saved.scope.clone();
        self.browser.borrow_mut().limit = saved.history_limit.clamp(HISTORY_PAGE, 100_000);
        self.browser.borrow_mut().tab = INSPECTORS.get(saved.inspector).copied().unwrap_or_default();
        if saved.history {
            self.stack.set_visible_child_name("history");
            mark(&self.history_button, saved.scope != HistoryScope::Reflog);
            mark(&self.reflog, saved.scope == HistoryScope::Reflog);
            mark(&self.local_button, false);
            self.browser.borrow_mut().page = Page::History;
        }
    }
}

impl Desktop {
    pub(super) fn edit_keys(self: &Rc<Self>, scope: KeyScope) {
        let settings = self.settings.borrow();
        let Some((title, heading, keys)) = settings.key_editor(&scope) else {
            return;
        };
        let dialog = preferences_dialog(&self.window, &title);
        let body = dialog.content_area();
        body.append(&label("Private key paths in order, one per line."));
        let buffer = {
            let section = gtk::Box::new(Vertical, 6);
            body.append(&section);
            section.append(&label(&heading));
            let editor = gtk::TextView::new();
            editor.buffer().set_text(&keys.iter().map(|key| key.to_string_lossy()).collect::<Vec<_>>().join("\n"));
            let box_ = scroll(&editor);
            box_.set_min_content_height(65);
            section.append(&box_);
            let controls = gtk::Box::new(Horizontal, 6);
            let owner = dialog.clone();
            let buffer = editor.buffer();
            controls.append(&button("Browse…", move || {
                choose_private_key(&owner, buffer.clone());
            }));
            let buffer = editor.buffer();
            let activity = self.activity.clone();
            controls.append(&button("Forget passphrase for current line", move || {
                let cursor = buffer.iter_at_offset(buffer.cursor_position());
                let Some(start) = buffer.iter_at_line(cursor.line()) else {
                    return;
                };
                let mut end = start;
                if !end.ends_line() {
                    end.forward_to_line_end();
                }
                let key = PathBuf::from(buffer.text(&start, &end, false).trim());
                if !key.is_absolute() {
                    return;
                }
                let report = activity.clone();
                activity.task(
                    "Clearing keyring entry".into(),
                    move || crate::linux_ssh::forget(&key),
                    move |result| {
                        report.error.replace(result.err().unwrap_or_default());
                    },
                );
            }));
            section.append(&controls);
            editor.buffer()
        };
        let warning = label("");
        body.append(&warning);
        let app = self.clone();
        dialog.connect_response(move |dialog, response| {
            if response == gtk::ResponseType::Accept {
                let keys = parse_keys(&buffer.text(&buffer.start_iter(), &buffer.end_iter(), false));
                let scope = scope.clone();
                let dialog = dialog.clone();
                let warning = warning.clone();
                let desktop = app.clone();
                dialog.set_sensitive(false);
                app.activity.task(
                    "Checking SSH keys".into(),
                    move || {
                        crate::settings::validate_keys(&keys)?;
                        Ok(keys)
                    },
                    move |result| {
                        if !dialog.is_visible() {
                            return;
                        }
                        dialog.set_sensitive(true);
                        let keys = match result {
                            Ok(keys) => keys,
                            Err(error) => {
                                warning.set_text(&error);
                                return;
                            }
                        };
                        let mut settings = desktop.settings.borrow_mut();
                        if let Err(error) = settings.set_keys(scope, keys) {
                            warning.set_text(&error);
                            return;
                        }
                        for (path, pane) in desktop.panes.borrow().iter() {
                            pane.keys.replace(settings.effective_keys(path).to_owned());
                        }
                        drop(settings);
                        desktop.save();
                        dialog.close();
                    },
                );
                return;
            }
            dialog.close();
        });
        dialog.present();
    }
}

impl Desktop {
    pub(super) fn choose_font(self: &Rc<Self>, diff: bool) {
        let style = &self.settings.borrow().appearance;
        let font = if diff { &style.diff_font } else { &style.interface_font };
        let title = if diff { "Diff font and size" } else { "Interface font and size" };
        let dialog = gtk::FontChooserDialog::new(Some(title), Some(&self.window));
        forms::action_keys(&dialog, false);
        dialog.set_modal(true);
        dialog.set_font(&format!("{} {}", font.family, font.points));
        let app = self.clone();
        dialog.connect_response(move |dialog, response| {
            if response == gtk::ResponseType::Ok {
                if let Some(description) = dialog.font_desc() {
                    let mut settings = app.settings.borrow_mut();
                    let (font, max) = if diff {
                        (&mut settings.appearance.diff_font, FontChoice::MAX_DIFF_POINTS)
                    }
                    else {
                        (&mut settings.appearance.interface_font, FontChoice::MAX_INTERFACE_POINTS)
                    };
                    if let Some(name) = description.family() {
                        font.family = name.to_string();
                    }
                    font.points = ((description.size() / pango::SCALE) as u16).clamp(FontChoice::MIN_POINTS, max);
                    drop(settings);
                    app.apply_appearance();
                    app.save();
                }
            }
            dialog.close();
        });
        dialog.present();
    }

    pub(super) fn forget_key(self: &Rc<Self>) {
        let dialog = preferences_dialog(&self.window, "Forget passphrase");
        let body = dialog.content_area();
        let editor = gtk::TextView::new();
        let buffer = editor.buffer();
        let owner = dialog.clone();
        let target = buffer.clone();
        body.append(&label("Private key path"));
        body.append(&editor);
        body.append(&button("Browse…", move || {
            target.set_text("");
            choose_private_key(&owner, target.clone());
        }));
        if let Some(button) = dialog.widget_for_response(gtk::ResponseType::Accept).and_downcast::<gtk::Button>() {
            button.set_label("Forget");
        }
        let activity = self.activity.clone();
        let warning = label("");
        body.append(&warning);
        dialog.connect_response(move |dialog, response| {
            if response == gtk::ResponseType::Accept {
                let key = PathBuf::from(buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).trim());
                if !key.is_absolute() {
                    warning.set_text("Enter an absolute path.");
                    return;
                }
                let report = activity.clone();
                activity.task(
                    "Clearing keyring entry".into(),
                    move || crate::linux_ssh::forget(&key),
                    move |result| {
                        report.error.replace(result.err().unwrap_or_default());
                    },
                );
            }
            dialog.close();
        });
        dialog.present();
    }
}

use super::*;
use crate::settings::SearchBox;

impl Pane {
    pub(super) fn search_controls(self: &Rc<Self>, kind: SearchBox, entry: &gtk::SearchEntry) -> gtk::Box {
        let controls = gtk::Box::new(Horizontal, 2);
        let title = match kind {
            SearchBox::Files => "Filter files",
            SearchBox::References => "Filter references",
            SearchBox::History => "Search commits",
        };
        entry.set_placeholder_text(Some(title));
        entry.update_property(&[gtk::accessible::Property::Label(title)]);
        entry.set_hexpand(true);
        entry.set_width_chars(4);
        controls.append(entry);
        let regex = gtk::ToggleButton::with_label(".*");
        regex.set_tooltip_text(Some("Regular expression"));
        let recent = gtk::MenuButton::builder()
            .icon_name("document-open-recent-symbolic")
            .tooltip_text("Recent searches")
            .build();
        controls.append(&regex);
        controls.append(&recent);
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let popup = recent.downgrade();
        let search = entry.downgrade();
        keys.connect_key_pressed(move |_, key, _, _| {
            match key {
                gtk::gdk::Key::Down => {
                    if let Some(button) = popup.upgrade() {
                        button.popup();
                    }
                }
                gtk::gdk::Key::Escape => {
                    if let Some(entry) = search.upgrade() {
                        entry.set_text("");
                    }
                }
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        entry.add_controller(keys);
        let weak = Rc::downgrade(self);
        entry.connect_search_changed(move |_| {
            if let Some(pane) = weak.upgrade() {
                pane.search_changed(kind);
            }
        });
        let owner = self.desktop.clone();
        let remember = move |entry: &gtk::SearchEntry| {
            let Some(app) = owner.upgrade() else { return };
            let text = entry.text().to_string();
            let regex = app.settings.borrow().search_regex(kind);
            if text.trim().is_empty() {
                return;
            }
            background(
                move || {
                    crate::vcs::compile_search(&text, regex)?;
                    Ok(text)
                },
                move |result| {
                    if let Ok(text) = result {
                        if app.settings.borrow_mut().searches.remember(kind, &text, regex) {
                            app.save();
                        }
                    }
                },
            );
        };
        entry.connect_activate(remember.clone());
        let lost = gtk::EventControllerFocus::new();
        let field = entry.downgrade();
        lost.connect_leave(move |_| {
            if let Some(entry) = field.upgrade() {
                remember(&entry);
            }
        });
        entry.add_controller(lost);
        let weak = self.desktop.clone();
        regex.connect_map(move |button| {
            if let Some(app) = weak.upgrade() {
                button.set_active(app.settings.borrow().search_regex(kind));
            }
        });
        let weak = Rc::downgrade(self);
        regex.connect_toggled(move |button| {
            let Some(pane) = weak.upgrade() else { return };
            let Some(app) = pane.desktop.upgrade() else { return };
            if app.settings.borrow().search_regex(kind) == button.is_active() {
                return;
            }
            *app.settings.borrow_mut().search_regex_mut(kind) = button.is_active();
            app.save();
            pane.search_changed(kind);
        });
        let owner = self.desktop.clone();
        let weak = Rc::downgrade(self);
        let field = entry.clone();
        recent.set_create_popup_func(move |button| {
            let Some(app) = owner.upgrade() else { return };
            let menu = gtk::Popover::new();
            let items = gtk::Box::new(Vertical, 0);
            let settings = app.settings.borrow();
            let entries = settings.searches.recent(kind);
            if entries.is_empty() {
                items.append(&label("No recent searches"));
            }
            for entry in entries {
                let field = field.clone();
                let owner = weak.clone();
                let toggle = regex.clone();
                let entry = entry.clone();
                let text = if entry.regex { format!("{}   .*", entry.text) } else { entry.text.clone() };
                item(&items, &text, move || {
                    field.set_text(&entry.text);
                    toggle.set_active(entry.regex);
                    field.grab_focus();
                    if let Some(pane) = owner.upgrade() {
                        pane.search_changed(kind);
                    }
                });
            }
            menu.set_child(Some(&items));
            menu.connect_closed(|menu| {
                if let Some(button) = menu.parent().and_downcast::<gtk::MenuButton>() {
                    button.set_popover(None::<&gtk::Popover>);
                }
            });
            button.set_popover(Some(&menu));
        });
        controls
    }

    fn search_changed(self: &Rc<Self>, kind: SearchBox) {
        let Some(app) = self.desktop.upgrade() else { return };
        match kind {
            SearchBox::References => self.show_references(),
            SearchBox::Files => {
                self.file_options.set(app.settings.borrow().file_list);
                self.rebuild_files();
            }
            SearchBox::History => {
                let options = app.settings.borrow().history;
                if self.history_options.replace(options) != options {
                    self.browser.borrow_mut().restart_history();
                }
                self.browser.borrow_mut().search_history(&self.history_search.text());
                self.read();
            }
        }
    }

    pub(super) fn rebuild_files(self: &Rc<Self>) {
        if self.busy.get() {
            return;
        }
        let Some(current) = self.working.borrow().clone() else { return };
        let filter: Arc<str> = self.file_filter.text().as_str().into();
        let options = self.file_options.get();
        let collapsed = self.collapsed.borrow().clone();
        if current.options == options && current.filter_text == filter && Arc::ptr_eq(&current.collapsed, &collapsed) {
            return;
        }
        if options.show_ignored && !current.status.includes_ignored {
            self.refresh(None);
            return;
        }
        let pane = self.clone();
        let previous = current.clone();
        self.task(
            format!("Filtering files · {}", self.repository.name()),
            move || Ok(Refresh::prepare(previous.status.clone(), Some(&previous), options, collapsed, filter)),
            move |result| {
                let Ok(refresh) = result else { return };
                let files = &refresh.snapshot;
                if pane.busy.get()
                    || pane.file_options.get() != files.options
                    || !Arc::ptr_eq(&pane.collapsed.borrow(), &files.collapsed)
                    || pane.file_filter.text().as_str() != &*files.filter_text
                    || !pane
                        .working
                        .borrow()
                        .as_ref()
                        .is_some_and(|active| Arc::ptr_eq(&active.status, &current.status))
                {
                    return;
                }
                clear(&pane.notice);
                pane.show_files(refresh, None);
            },
        );
    }
}

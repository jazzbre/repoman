use super::*;
use crate::settings::{ColorScheme, FileSort, KeyScope};
use crate::vcs::{history::SearchRange, lfs::LfsAction, RemoteCheckout, SVN_DEPTHS};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Command {
    Checkout,
    New,
    Rename,
    RemoveWorkspace,
    Exit,
    Open,
    RemoveRepository,
    Refresh,
    SelectAll,
    Cleanup,
    LocalChanges(ContextCommand),
    Info,
    Lfs(LfsAction),
    Locks,
    Log,
    GlobalKeys,
    WorkspaceKeys,
    RepositoryKeys,
    Forget,
    Scheme(ColorScheme),
    InterfaceFont,
    DiffFont,
    Single,
    SaveSettingsAgain,
    View(ViewOption),
}
use crate::ui::commands::{ViewOption, ViewOption::*};
use Command::*;

impl Command {
    fn checked(self, settings: &Settings) -> Option<bool> {
        Some(match self {
            Scheme(value) => settings.appearance.scheme == value,
            Single => settings.commit.single_message_box,
            View(option) => option.checked(settings),
            _ => return None,
        })
    }
}

#[derive(Default)]
pub(super) struct Menus {
    pub files: gio::Menu,
    pub history: gio::Menu,
    actions: RefCell<Vec<(Command, gio::SimpleAction)>>,
}

impl Desktop {
    fn section(self: &Rc<Self>, menu: &gio::Menu, entries: &[(&str, Command)]) {
        let section = gio::Menu::new();
        for &(name, command) in entries {
            let id = format!("menu{}", self.menus.actions.borrow().len());
            let action = match command.checked(&self.settings.borrow()) {
                Some(checked) => gio::SimpleAction::new_stateful(&id, None, &checked.to_variant()),
                None => gio::SimpleAction::new(&id, None),
            };
            let weak = Rc::downgrade(self);
            action.connect_activate(move |_, _| {
                if let Some(app) = weak.upgrade() {
                    app.dispatch(command);
                }
            });
            self.window.add_action(&action);
            self.menus.actions.borrow_mut().push((command, action));
            let item = gio::MenuItem::new(Some(name), Some(&format!("win.{id}")));
            let shortcut = match command {
                Open => Some("<Control>o"),
                Refresh => Some("F5"),
                SelectAll => Some("<Control>a"),
                LocalChanges(ContextCommand::StageAll) => Some("<Control><Shift>s"),
                LocalChanges(ContextCommand::UnstageAll) => Some("<Control><Shift>u"),
                Exit => Some("<Control>q"),
                _ => None,
            };
            if let Some(shortcut) = shortcut {
                item.set_attribute_value("accel", Some(&shortcut.to_variant()));
            }
            section.append_item(&item);
        }
        menu.append_section(None, &section);
    }

    pub(super) fn menu_bar(self: &Rc<Self>) -> gtk::PopoverMenuBar {
        let bar = gio::Menu::new();
        let submenu = |name| {
            let menu = gio::Menu::new();
            bar.append_submenu(Some(name), &menu);
            menu
        };
        let workspace = submenu("_Workspace");
        self.section(&workspace, &[("_Add from URL…", Checkout)]);
        self.section(
            &workspace,
            &[("_New workspace…", New), ("_Rename workspace…", Rename), ("Re_move workspace…", RemoveWorkspace)],
        );
        self.section(&workspace, &[("E_xit", Exit)]);
        let repository = submenu("_Repository");
        self.section(&repository, &[("_Add local repository…", Open), ("_Remove from workspace…", RemoveRepository)]);
        self.section(
            &repository,
            &[("Re_fresh", Refresh), ("Select all c_hanges", SelectAll), ("_Clean up…", Cleanup)],
        );
        self.section(
            &repository,
            &[
                ("_Stage all", LocalChanges(ContextCommand::StageAll)),
                ("U_nstage all", LocalChanges(ContextCommand::UnstageAll)),
                ("R_eset all changes…", LocalChanges(ContextCommand::ResetAllChanges)),
                ("Clean _untracked files…", LocalChanges(ContextCommand::CleanUntracked)),
            ],
        );
        let lfs = gio::Menu::new();
        self.section(
            &lfs,
            &[
                ("_Fetch LFS objects", Lfs(LfsAction::Fetch)),
                ("_Pull LFS objects", Lfs(LfsAction::Pull)),
                ("P_rune LFS objects", Lfs(LfsAction::Prune)),
            ],
        );
        self.section(&lfs, &[("_Locks…", Locks)]);
        repository.append_submenu(Some("_LFS"), &lfs);
        self.section(&repository, &[("Repository _info…", Info), ("Activity lo_g…", Log)]);
        let keys = submenu("_SSH keys");
        self.section(
            &keys,
            &[("_Global…", GlobalKeys), ("_Workspace…", WorkspaceKeys), ("_Repository…", RepositoryKeys)],
        );
        self.section(&keys, &[("_Forget passphrase…", Forget)]);
        let preferences = submenu("Se_ttings");
        self.section(
            &preferences,
            &[
                ("_Dark", Scheme(ColorScheme::Dark)),
                ("_Light", Scheme(ColorScheme::Light)),
                ("_Repo", Scheme(ColorScheme::Repo)),
            ],
        );
        self.section(&preferences, &[("_Interface font and size…", InterfaceFont), ("Di_ff font and size…", DiffFont)]);
        self.section(&preferences, &[("_Single commit message box", Single)]);
        self.section(&preferences, &[("Sa_ve settings again", SaveSettingsAgain)]);
        let files = &self.menus.files;
        self.section(files, &[("View as _Tree", View(Tree(true))), ("View as _List", View(Tree(false)))]);
        self.section(files, &[("_Hide Untracked Files", View(HideUntracked)), ("Show _Ignored Files", View(Ignored))]);
        self.section(
            files,
            &[
                ("Sort by _Path", View(Sort(FileSort::Path))),
                ("Sort by _Filename", View(Sort(FileSort::Filename))),
                ("Sort by _Status", View(Sort(FileSort::Status))),
                ("Sort by _Extension", View(Sort(FileSort::Extension))),
            ],
        );
        self.section(files, &[("_Descending", View(Descending))]);
        self.section(files, &[("Ignore _Whitespace in Diffs", View(IgnoreWhitespace))]);
        let history = &self.menus.history;
        self.section(
            history,
            &[
                ("Show _Remote Branches", View(Remotes)),
                ("Show _Tags", View(Tags)),
                ("Show _Stashes", View(Stashes)),
                ("Show _Other Refs", View(OtherRefs)),
            ],
        );
        self.section(history, &[("_First Parent Only", View(FirstParent))]);
        self.section(
            history,
            &[
                ("Search _Loaded Commits", View(Range(SearchRange::Loaded))),
                ("Search Last 1,000 Commits", View(Range(SearchRange::LastThousand))),
                ("Search Last 10,000 Commits", View(Range(SearchRange::LastTenThousand))),
                ("Search Last 30 _Days", View(Range(SearchRange::LastMonth))),
                ("Search Last _Year", View(Range(SearchRange::LastYear))),
                ("Search _All History", View(Range(SearchRange::All))),
            ],
        );
        self.section(history, &[("Search File _Contents", View(SearchContents))]);
        self.section(history, &[("Ignore _Whitespace in Diffs", View(IgnoreWhitespace))]);
        gtk::PopoverMenuBar::from_model(Some(&bar))
    }

    pub(super) fn active_pane(&self) -> Option<Rc<Pane>> {
        let settings = self.settings.borrow();
        self.panes.borrow().get(&settings.workspace().active()?.root).cloned()
    }

    fn enabled(&self, command: Command, pane: Option<&Pane>) -> bool {
        let ready = pane.is_some_and(|pane| !pane.busy.get());
        match command {
            RemoveWorkspace => {
                self.opening.get() == 0
                    && self.settings.borrow().workspaces.len() > 1
                    && !self
                        .settings
                        .borrow()
                        .workspace()
                        .repositories
                        .iter()
                        .any(|repo| self.panes.borrow().get(&repo.root).is_some_and(|pane| pane.busy.get()))
            }
            Rename | Open => self.opening.get() == 0,
            SaveSettingsAgain => !self.activity.unsaved_settings.borrow().is_empty() && !self.saving.get(),
            RemoveRepository | RepositoryKeys | Refresh | Cleanup => ready,
            Info => pane.is_some(),
            View(option) => ready && pane.is_some_and(|pane| option.available(pane.repository.kind)),
            SelectAll => ready && pane.is_some_and(|pane| !pane.in_history() && pane.working.borrow().is_some()),
            Lfs(_) | Locks => ready && pane.is_some_and(Pane::has_lfs),
            LocalChanges(command) => pane.is_some_and(|pane| pane.accepts_context_commands() && pane.local_changes_available(command)),
            Log | Scheme(_) | InterfaceFont | DiffFont | Single => self.activity.dialog.upgrade().is_none(),
            _ => true,
        }
    }

    pub(super) fn sync_menus(&self) {
        let pane = self.active_pane();
        for (command, action) in self.menus.actions.borrow().iter() {
            action.set_enabled(self.enabled(*command, pane.as_deref()));
            if let Some(checked) = command.checked(&self.settings.borrow()) {
                action.set_state(&checked.to_variant());
            }
        }
    }

    pub(super) fn dispatch(self: &Rc<Self>, command: Command) {
        let pane = self.active_pane();
        if !self.enabled(command, pane.as_deref()) {
            return;
        }
        match command {
            New | Rename => self.edit_workspace(command == Rename),
            RemoveWorkspace | RemoveRepository => self.remove(command == RemoveWorkspace),
            SaveSettingsAgain => self.save(),
            Exit => self.window.close(),
            Checkout => self.checkout(),
            Open => self.choose_folder(),
            Log => self.activity.show_log(&self.window),
            GlobalKeys => self.edit_keys(KeyScope::Global),
            WorkspaceKeys => self.edit_keys(KeyScope::Workspace(self.settings.borrow().workspace().name.clone())),
            RepositoryKeys => {
                if let Some(pane) = pane {
                    self.edit_keys(KeyScope::Repository(pane.repository.root.clone()));
                }
            }
            Forget => self.forget_key(),
            InterfaceFont | DiffFont => self.choose_font(command == DiffFont),
            Scheme(scheme) => {
                self.settings.borrow_mut().appearance.scheme = scheme;
                self.apply_appearance();
                self.save();
            }
            Single => {
                let single = !self.settings.borrow().commit.single_message_box;
                self.settings.borrow_mut().commit.single_message_box = single;
                for pane in self.panes.borrow().values() {
                    pane.single_message(single);
                }
                self.save();
            }
            _ => {
                let Some(pane) = pane else { return };
                match command {
                    Refresh => pane.refresh(None),
                    SelectAll => pane.select_all(),
                    Cleanup => pane.cleanup(),
                    LocalChanges(command) => pane.run_local_changes(command),
                    Info => pane.show_repository_info(),
                    Lfs(action) => pane.refresh(Some(Action::Lfs(action))),
                    Locks => self.locks(&pane),
                    View(option) => self.view_option(option, &pane),
                    _ => unreachable!(),
                }
            }
        }
        self.sync_menus();
    }

    fn view_option(self: &Rc<Self>, option: ViewOption, pane: &Rc<Pane>) {
        let mut settings = self.settings.borrow_mut();
        option.apply(&mut settings);
        let history = settings.history;
        let options = settings.file_list;
        let diff = settings.diff;
        drop(settings);
        self.save();
        if options != pane.file_options.replace(options) {
            pane.rebuild_files();
        }
        if history != pane.history_options.replace(history) {
            pane.browser.borrow_mut().restart_history();
            pane.read();
        }
        if diff != pane.diff_options.replace(diff) {
            pane.browser.borrow_mut().set_diff_options(diff);
            pane.show_diff(pane.selected.borrow().clone());
            pane.read();
        }
    }

    fn remove(self: &Rc<Self>, workspace: bool) {
        let settings = self.settings.borrow();
        let current = settings.workspace();
        let index = settings.active_workspace;
        let target = current.active_repository.clone();
        let name = current.name.clone();
        let title = if workspace {
            format!("Remove workspace “{}”?", current.name)
        }
        else {
            let Some(repository) = current.active() else {
                return;
            };
            format!("Remove “{}” from this workspace?", repository.name())
        };
        let dialog = gtk::MessageDialog::builder()
            .text(title)
            .secondary_text("Files on disk are kept.")
            .transient_for(&self.window)
            .modal(true)
            .build();
        dialog.add_button("Cancel", gtk::ResponseType::Cancel);
        dialog.add_button("Remove", gtk::ResponseType::Accept);
        forms::action_keys(&dialog, true);
        let app = self.clone();
        dialog.connect_response(move |dialog, response| {
            if response == gtk::ResponseType::Accept {
                let mut settings = app.settings.borrow_mut();
                if workspace {
                    if !settings.remove_workspace(&name) {
                        dialog.close();
                        return;
                    }
                }
                else if let Some(root) = &target {
                    settings.workspaces[index].remove_repository(root);
                }
                drop(settings);
                app.save();
                app.show_active();
            }
            dialog.close();
        });
        dialog.present();
    }

    fn checkout(self: &Rc<Self>) {
        let dialog = gtk::Dialog::builder()
            .title("Add from URL")
            .transient_for(&self.window)
            .modal(true)
            .default_width(510)
            .build();
        let body = dialog.content_area();
        body.set_spacing(8);
        let defaults = self.checkout_defaults.borrow().clone();
        let provider = gtk::DropDown::from_strings(&RemoteCheckout::PROVIDERS.map(ProviderKind::name));
        provider.set_selected(defaults.provider_index() as u32);
        body.append(&provider);
        let url = gtk::Entry::builder().placeholder_text("Repository URL").build();
        let parent = gtk::Entry::builder().placeholder_text("Parent folder").hexpand(true).build();
        parent.set_text(&defaults.parent.to_string_lossy());
        let folder = gtk::Entry::builder().placeholder_text("Folder name").build();
        body.append(&url);
        let row = gtk::Box::new(Horizontal, 6);
        row.append(&parent);
        let owner = dialog.clone();
        let destination = parent.clone();
        row.append(&button("Browse…", move || {
            let chooser = gtk::FileChooserNative::builder()
                .transient_for(&owner)
                .modal(true)
                .title("Parent folder")
                .action(gtk::FileChooserAction::SelectFolder)
                .build();
            let entry = destination.clone();
            glib::spawn_future_local(async move {
                if chooser.run_future().await == gtk::ResponseType::Accept {
                    if let Some(path) = chooser.file().and_then(|file| file.path()) {
                        entry.set_text(&path.to_string_lossy());
                    }
                }
                chooser.destroy();
            });
        }));
        body.append(&row);
        body.append(&folder);
        let git_depth = gtk::Entry::builder().placeholder_text("History depth (commits, empty for full history)").input_purpose(gtk::InputPurpose::Digits).build();
        git_depth.set_text(&defaults.git_depth_text());
        git_depth.set_visible(defaults.kind == ProviderKind::Git);
        let svn_depth = gtk::DropDown::from_strings(&SVN_DEPTHS.map(|(label, _)| label));
        svn_depth.set_selected(defaults.svn_depth as u32);
        svn_depth.set_visible(defaults.kind == ProviderKind::Svn);
        svn_depth.update_property(&[gtk::accessible::Property::Label("Depth")]);
        body.append(&git_depth);
        body.append(&svn_depth);
        let suggested = RefCell::new(String::new());
        let name = folder.clone();
        url.connect_changed(move |url| {
            let mut last = suggested.borrow_mut();
            if name.text().is_empty() || name.text().as_str() == *last {
                *last = RemoteCheckout::suggested_folder(&url.text());
                name.set_text(&last);
            }
        });
        let warning = label("");
        body.append(&warning);
        dialog.add_button("Cancel", gtk::ResponseType::Cancel);
        let selected_provider = |provider: &gtk::DropDown| {
            RemoteCheckout::PROVIDERS.get(provider.selected() as usize).copied().unwrap_or(ProviderKind::Git)
        };
        let accept = gtk::Button::with_label(selected_provider(&provider).checkout_label());
        dialog.add_action_widget(&accept, gtk::ResponseType::Accept);
        forms::action_keys(&dialog, false);
        let (git_field, svn_field) = (git_depth.clone(), svn_depth.clone());
        provider.connect_selected_notify(move |provider| {
            let kind = selected_provider(provider);
            accept.set_label(kind.checkout_label());
            git_field.set_visible(kind == ProviderKind::Git);
            svn_field.set_visible(kind == ProviderKind::Svn);
        });
        let app = self.clone();
        dialog.connect_response(move |dialog, response| {
            if response == gtk::ResponseType::Accept {
                let kind = selected_provider(&provider);
                let name = folder.text();
                let depth = match kind {
                    ProviderKind::Git => git_depth.text().to_string(),
                    ProviderKind::Svn => SVN_DEPTHS.get(svn_depth.selected() as usize).map_or("", |(label, _)| label).to_owned(),
                };
                let source = match RemoteCheckout::from_fields(kind, &url.text(), &parent.text(), &name, &depth) {
                    Ok(source) => source,
                    Err(error) => {
                        warning.set_text(error);
                        return;
                    }
                };
                app.checkout_defaults.borrow_mut().remember(&source);
                let keys = app.settings.borrow().workspace_keys().to_owned();
                app.add_repositories(format!("{} {name}", kind.checkout_progress()), move || match source.run(&keys) {
                    Ok(repository) => (vec![repository], Vec::new()),
                    Err(error) => (Vec::new(), vec![error]),
                });
            }
            dialog.close();
        });
        dialog.present();
    }

    fn locks(self: &Rc<Self>, pane: &Rc<Pane>) {
        let repository = pane.repository.clone();
        let keys = pane.keys.borrow().clone();
        let owner = self.window.clone();
        let target = pane.clone();
        pane.task(
            format!("Reading LFS locks in {}", repository.name()),
            move || lfs::locks(&repository, &keys),
            move |result| {
                let pane = target;
                let locks = match result {
                    Ok(locks) if locks.is_empty() => return pane.error("No files are locked.".into()),
                    Ok(locks) => locks,
                    Err(error) => return pane.error(error),
                };
                let dialog = gtk::Dialog::builder()
                    .title(format!("LFS locks — {}", pane.repository.name()))
                    .transient_for(&owner)
                    .modal(true)
                    .build();
                dialog.set_default_size(580, 360);
                let choices = gtk::Box::new(Vertical, 6);
                let locks = Rc::new(locks);
                let displayed = locks.clone();
                let selected = Rc::new(Cell::new(0));
                let index = selected.clone();
                let list = rows(
                    &choices,
                    locks.len(),
                    Some(0),
                    move |position, _| {
                        let row = gtk::Box::new(Horizontal, 6);
                        row.append(&label(&displayed[position].label()));
                        row
                    },
                    RowSelection::Single,
                    move |rows| {
                        if let Some(position) = rows.first() {
                            index.set(*position);
                        }
                    },
                );
                let force = gtk::CheckButton::with_label("Force unlock a lock held by someone else");
                dialog.content_area().append(&choices);
                dialog.content_area().append(&force);
                dialog.add_button("Cancel", gtk::ResponseType::Cancel);
                dialog.add_button("Unlock", gtk::ResponseType::Accept);
                forms::action_keys(&dialog, false);
                dialog.connect_response(move |dialog, response| {
                    if response == gtk::ResponseType::Accept && list.selected_row().is_some() {
                        let lock = &locks[selected.get()];
                        let action = if force.is_active() { LfsAction::ForceUnlock } else { LfsAction::Unlock };
                        pane.operate(Operation::Unlock(action, lock.path.clone()));
                    }
                    dialog.close();
                });
                dialog.present();
            },
        );
    }
}

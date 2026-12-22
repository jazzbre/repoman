use super::*;
use crate::ui::commands::PatchOrigin;
use crate::ui::context::*;
use crate::ui::controls::Prompt;
use crate::vcs::{
    blame::{self, BlameRequest},
    history::Reference,
    lfs::LfsAction,
    revisions,
};
use std::path::Path;

type Job = Box<dyn FnOnce(&Repository, &[PathBuf], &Path) -> Outcome<String> + Send>;
pub(super) enum Operation {
    Standard(Option<Action>),
    Commit { amend: bool, push: bool },
    Unlock(LfsAction, String),
    Task(Action, Job),
}
impl Operation {
    pub(super) fn action(&self) -> Option<Action> {
        match self {
            Self::Standard(action) => *action,
            Self::Commit { amend, .. } => Some(if *amend { Action::Amend } else { Action::Commit }),
            Self::Unlock(action, _) => Some(Action::Lfs(*action)),
            Self::Task(action, _) => Some(*action),
        }
    }
}

impl Pane {
    pub(super) fn job(
        self: &Rc<Self>,
        action: Action,
        job: impl FnOnce(&Repository, &[PathBuf], &Path) -> Outcome<String> + Send + 'static,
    ) {
        self.operate(Operation::Task(action, Box::new(job)));
    }

    fn selection(&self, target: Target) -> ContextSelection {
        ContextSelection { repository: self.repository.clone(), keys: self.keys.borrow().clone(), target }
    }

    pub(super) fn accepts_context_commands(&self) -> bool {
        self.working.borrow().is_some() && self.queued_request.borrow().is_none() && (!self.busy.get() || self.refreshing.get())
    }

    fn populate(self: &Rc<Self>, menu: &gtk::Box, target: Target) {
        let selection = Rc::new(self.selection(target));
        let mut group = None;
        for (command, name, enabled) in selection.entries(self.accepts_context_commands()) {
            if group.is_some_and(|group| group != command.menu_group()) {
                menu.append(&gtk::Separator::new(Horizontal));
            }
            group = Some(command.menu_group());
            let pane = self.clone();
            let selected = selection.clone();
            item(menu, &name, move || pane.execute((*selected).clone(), command)).set_sensitive(enabled);
        }
    }

    fn file_target(&self, index: usize, group: usize) -> Option<Target> {
        let files = self.working.borrow().clone()?;
        let indices: Vec<_> = if self.all_selected.get() == Some(group) {
            files.rows[group].iter().filter_map(|row| row.change).collect()
        }
        else if self.selection.borrow().contains(&index) {
            self.selection.borrow().clone()
        }
        else {
            vec![index]
        };
        if indices.is_empty() {
            return None;
        }
        let areas = indices.iter().map(|&index| files.status.changes[index].area).collect();
        Some(Target::Files { files, indices: Arc::new(indices), areas })
    }
    pub(super) fn file_menu(self: &Rc<Self>, menu: &gtk::Box, index: usize, group: usize) {
        if let Some(target) = self.file_target(index, group) {
            self.populate(menu, target);
        }
    }
    fn local_changes_selection(&self) -> Option<ContextSelection> {
        let files = self.working.borrow().clone()?;
        Some(self.selection(Target::LocalChanges(files)))
    }
    pub(super) fn local_changes_menu(self: &Rc<Self>, menu: &gtk::Box) {
        if let Some(selection) = self.local_changes_selection() {
            self.populate(menu, selection.target);
        }
    }
    pub(super) fn local_changes_available(&self, command: ContextCommand) -> bool {
        self.local_changes_selection().is_some_and(|selection| selection.available(command))
    }
    pub(super) fn run_local_changes(self: &Rc<Self>, command: ContextCommand) {
        if let Some(selection) = self.local_changes_selection() {
            self.execute(selection, command);
        }
    }
    pub(super) fn repository_menu(self: &Rc<Self>, menu: &gtk::Box) {
        self.populate(menu, Target::Repository);
    }
    pub(super) fn show_repository_info(self: &Rc<Self>) {
        self.execute(self.selection(Target::Repository), ContextCommand::RepositoryInfo);
    }
    fn show_report(&self, title: &str, text: String) {
        let Some(owner) = self.root.root().and_downcast::<gtk::Window>() else {
            return;
        };
        let dialog = gtk::Dialog::builder()
            .title(title)
            .transient_for(&owner)
            .destroy_with_parent(true)
            .default_width(720)
            .default_height(420)
            .build();
        let view = gtk::TextView::builder().editable(false).monospace(true).left_margin(12).top_margin(10).build();
        view.buffer().set_text(&text);
        dialog.content_area().append(&scroll(&view));
        dialog.add_button("Copy all", gtk::ResponseType::Apply);
        dialog.add_button("Close", gtk::ResponseType::Close);
        dialog.set_default_response(gtk::ResponseType::Close);
        dialog.connect_response(move |dialog, response| {
            if response == gtk::ResponseType::Apply {
                dialog.clipboard().set_text(&text);
                return;
            }
            dialog.destroy();
        });
        dialog.present();
    }
    pub(super) fn empty_menu(self: &Rc<Self>, menu: &gtk::Box) {
        self.populate(menu, Target::FileList);
    }
    pub(super) fn revision_menu(self: &Rc<Self>, menu: &gtk::Box, log: &History, indices: &[usize]) {
        if let Some(target) = revision_target(log, indices) {
            self.populate(menu, target);
        }
    }
    pub(super) fn revision_file_menu(self: &Rc<Self>, menu: &gtk::Box, file: &crate::vcs::history::RevisionFile) {
        if let Some(target) = Target::revision_file(&self.browser.borrow(), file) {
            self.populate(menu, target);
        }
    }

    pub(super) fn reference_menu(self: &Rc<Self>, menu: &gtk::Box, branch: Reference) {
        if let Some(log) = self.browser.borrow().log.as_ref() {
            self.populate(menu, Target::reference(log, branch));
        }
    }

    pub(super) fn group_actions(
        self: &Rc<Self>,
        section: &gtk::Expander,
        entries: &gtk::Box,
        group: &'static str,
        log: Arc<History>,
    ) {
        let target = match group {
            "Remotes" => Target::NewRemote { push_branch: unpushed_branch(&log), push_after: false },
            "Stashes" => Target::Stash(None),
            "Submodules" => Target::Submodule(None),
            "Worktrees" => Target::NewWorktree,
            "Branches" if self.repository.kind == ProviderKind::Git => Target::BranchGroup,
            "Tags" if self.repository.kind == ProviderKind::Git => Target::TagGroup,
            _ => return,
        };
        let heading = gtk::Box::new(Horizontal, 0);
        heading.append(&label(group));
        section.set_label_widget(Some(&heading));
        let weak = Rc::downgrade(self);
        context(&heading, move |menu| {
            if let Some(pane) = weak.upgrade() {
                pane.populate(menu, target.clone());
            }
        });
        let count = match group {
            "Remotes" => log.remotes.len(),
            _ => return,
        };
        let weak = Rc::downgrade(self);
        let extra = gtk::Box::new(Vertical, 0);
        entries.append(&extra);
        let parent = extra.downgrade();
        let mut next = 0;
        glib::idle_add_local(move || {
            let Some(entries) = parent.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let end = (next + PAGE).min(count);
            for index in next..end {
                let remote = &log.remotes[index];
                let (name, value, target) = (remote.name.clone(), remote.url.clone(), Target::Remote(remote.clone()));
                let row = gtk::Box::new(Horizontal, 0);
                row.set_focusable(true);
                row.append(&label(&name));
                copy_shortcut(&row, value);
                let owner = weak.clone();
                context(&row, move |menu| {
                    if let Some(pane) = owner.upgrade() {
                        pane.populate(menu, target.clone());
                    }
                });
                entries.append(&row);
            }
            next = end;
            if end == count {
                glib::ControlFlow::Break
            }
            else {
                glib::ControlFlow::Continue
            }
        });
    }
    pub(super) fn submodule_row(self: &Rc<Self>, entries: &gtk::Box, module: &crate::vcs::submodules::Submodule, depth: u8) {
        let row = gtk::Box::new(Horizontal, 0);
        row.set_focusable(true);
        row.set_margin_start(i32::from(depth) * 12);
        row.append(&label(&[module.path.as_str(), module.state.label()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("  ·  ")));
        copy_shortcut(&row, module.path.clone());
        let target = Target::Submodule(Some(module.clone()));
        let owner = Rc::downgrade(self);
        context(&row, move |menu| {
            if let Some(pane) = owner.upgrade() {
                pane.populate(menu, target.clone());
            }
        });
        entries.append(&row);
    }

    pub(super) fn context_key(self: &Rc<Self>, command: ContextCommand) -> bool {
        let target = if self.in_history() {
            let browser = self.browser.borrow();
            browser.log.as_ref().and_then(|log| revision_target(log, &browser.selected_revisions))
        }
        else if command == ContextCommand::PastePatch {
            Some(Target::FileList)
        }
        else {
            self.selected.borrow().as_ref().and_then(|change| {
                let index = *self.selection.borrow().first()?;
                self.file_target(index, usize::from(change.area == Area::Staged))
            })
        };
        let Some(target) = target else { return false };
        let selection = self.selection(target);
        let Some(command) = selection.keyboard_command(command, self.accepts_context_commands()) else {
            return false;
        };
        self.execute(selection, command);
        true
    }

    fn execute(self: &Rc<Self>, selection: ContextSelection, command: ContextCommand) {
        let Some(app) = self.desktop.upgrade() else {
            return;
        };
        if !self.root.is_mapped() {
            return;
        }
        if let Some(files) = selection.working_files() {
            if !self.working.borrow().as_ref().is_some_and(|current| Arc::ptr_eq(current, files)) {
                return self.error("The file list changed. Reopen the menu.".into());
            }
        }
        let ready = self.accepts_context_commands();
        let step = selection.prepare(command, ready, &mut self.browser.borrow_mut(), app.settings.borrow().branch);
        match step {
            None => {}
            Some(ContextStep::Open(root)) => app.open(vec![root]),
            Some(ContextStep::Browse) => self.display_history(),
            Some(ContextStep::Blame(keys, request)) => self.blame(keys, request),
            Some(ContextStep::OpenPatch) => {
                let pane = self.clone();
                self.choose_patch(None, move |path| pane.review_patch(PatchOrigin::File(path), None));
            }
            Some(ContextStep::PastePatch) => self.paste_patch(),
            Some(ContextStep::Pull(preferred)) => self.pull_dialog(preferred),
            Some(ContextStep::Request(request, prompt)) => self.ask(request, prompt),
            Some(ContextStep::Report { title, task, report }) => {
                let pane = self.clone();
                self.task(format!("{task} · {}", self.repository.name()), move || Ok(report()), move |result| match result {
                    Ok(text) => pane.show_report(&title, text),
                    Err(error) => pane.error(error),
                });
            }
            Some(ContextStep::Preview(request, task, preview)) => {
                let pane = self.clone();
                self.task(
                    format!("{task} · {}", self.repository.name()),
                    move || Ok(preview()),
                    move |result| match result {
                        Ok(form) => pane.ask(request, Some(Prompt::Form(form))),
                        Err(error) => pane.error(error),
                    },
                );
            }
        }
    }

    pub(super) fn run_request(self: &Rc<Self>, request: ContextRequest, value: String) {
        let command = request.command;
        if let Some(action) = request.selection.action(command) {
            if self.refreshing.get() {
                self.error("Starts when the refresh finishes.".into());
                self.queued_request.replace(Some((request, value)));
                return;
            }
            if self.busy.get() {
                return self.error("Repository busy. Try again when ready.".into());
            }
            if request.needs_submodule_check() {
                return self.check_submodules(request, value);
            }
            if let Target::Revisions { ids, .. } = &request.selection.target {
                if ids.len() == 1 && command != ContextCommand::UndoCommit {
                    self.saved.borrow_mut().revision = ids.first().cloned();
                }
            }
            let retry = request.stash_retry().map(|retry| {
                let pane = self.clone();
                let name = value.clone();
                Box::new(move || pane.run_request(retry, name)) as Box<dyn FnOnce()>
            });
            self.run_operation(
                Operation::Task(
                    action,
                    Box::new(move |_, _, temporary| apply_context(request, action, &value, temporary)),
                ),
                retry,
            );
            return;
        }
        let pane = self.clone();
        self.task(
            format!(
                "{} · {}",
                match command {
                    ContextCommand::MergeTool => "Opening merge tool",
                    ContextCommand::SavePatch => "Saving patch",
                    ContextCommand::Open | ContextCommand::Reveal => "Opening path",
                    ContextCommand::OpenTerminal => "Opening a terminal",
                    _ => "Copying",
                },
                self.repository.name()
            ),
            move || {
                let mut clipboard = None;
                file_tool(request.selection, command, Path::new(&value), |text| {
                    clipboard = Some(text.to_owned());
                    Ok(())
                })?;
                Ok(clipboard)
            },
            move |result| match result {
                Ok(Some(text)) => copy(&text),
                Ok(None) if command == ContextCommand::MergeTool => pane.refresh(None),
                Ok(None) => {}
                Err(error) => pane.error(error),
            },
        );
    }
}

impl Pane {
    pub(super) fn has_lfs(&self) -> bool {
        self.working.borrow().as_ref().is_some_and(|files| files.status.lfs == lfs::Availability::Available)
    }

    fn ask(self: &Rc<Self>, request: ContextRequest, prompt: Option<Prompt>) {
        match prompt {
            None => self.run_request(request, String::new()),
            Some(Prompt::SavePatch { name }) => {
                let pane = self.clone();
                self.choose_patch(Some(name), move |path| {
                    pane.run_request(request, path.to_string_lossy().into_owned())
                });
            }
            Some(Prompt::Confirm(question)) => {
                let pane = self.clone();
                self.confirm(&question, "Continue", move || pane.run_request(request, String::new()));
            }
            Some(Prompt::ReviewFiles { title, description, files, indices }) => {
                let mut listing = indices
                    .iter()
                    .take(15)
                    .map(|&index| files.status.changes[index].path.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                if indices.len() > 15 {
                    listing.push_str(&format!("\n… and {} more", indices.len() - 15));
                }
                let pane = self.clone();
                self.confirm(&format!("{description}\n\n{listing}"), &title, move || {
                    pane.run_request(request, String::new())
                });
            }
            Some(Prompt::Form(form)) => {
                let pane = self.clone();
                self.form(form, move |form| {
                    let Some(app) = pane.desktop.upgrade() else {
                        return;
                    };
                    let mut request = request;
                    let previous = app.settings.borrow().branch;
                    let value = apply_answers(&mut request, &form, &mut app.settings.borrow_mut().branch);
                    if previous != app.settings.borrow().branch {
                        app.save();
                    }
                    pane.run_request(request, value);
                });
            }
        }
    }

    fn check_submodules(self: &Rc<Self>, mut request: ContextRequest, value: String) {
        let pane = self.clone();
        self.task(
            format!("Checking submodules · {}", self.repository.name()),
            move || Ok((request.check_submodules()?, request)),
            move |result| match result {
                Err(error) => pane.error(error),
                Ok((None, request)) => pane.run_request(request, value),
                Ok((Some(question), request)) => {
                    let target = pane.clone();
                    pane.confirm(&question, "Discard", move || target.run_request(request, value));
                }
            },
        );
    }

    pub(super) fn new_branch(self: &Rc<Self>) {
        let new_branch = self.browser.borrow().log.as_deref().map(Target::new_branch);
        if let Some((target, command)) = new_branch {
            self.execute(self.selection(target), command);
        }
    }

    pub(super) fn stash(self: &Rc<Self>) {
        self.execute(self.selection(Target::Stash(None)), ContextCommand::StashChanges);
    }

    pub(super) fn push_dialog(self: &Rc<Self>) {
        let target = self.browser.borrow().log.as_deref().and_then(Target::push);
        if let Some((target, command)) = target {
            self.execute(self.selection(target), command);
        }
        else {
            self.error("Switch to a local branch before pushing.".into());
        }
    }

    pub(super) fn pull_dialog(self: &Rc<Self>, preferred: Option<String>) {
        let Some(app) = self.desktop.upgrade() else { return };
        let options = app.settings.borrow().pull;
        let result = commands::pull_form(&self.repository, self.browser.borrow().log.as_deref(), preferred, options);
        let (target, form) = match result {
            Ok(result) => result,
            Err(error) => return self.error(error),
        };
        let pane = self.clone();
        self.form(form, move |form| {
            let request = commands::pull_request(&form);
            let options = PullOptions { rebase: request.rebase, autostash: request.autostash };
            if options != app.settings.borrow().pull {
                app.settings.borrow_mut().pull = options;
                app.save();
            }
            pane.job(Action::Branch(BranchAction::Pull), move |repository, keys, _| {
                branches::pull(repository, keys, &request, &target)
            });
        });
    }

    fn choose_patch(self: &Rc<Self>, save: Option<String>, accept: impl FnOnce(PathBuf) + 'static) {
        let Some(owner) = self.root.root().and_downcast::<gtk::Window>() else {
            return;
        };
        let dialog = gtk::FileChooserNative::builder()
            .transient_for(&owner)
            .modal(true)
            .title(if save.is_some() { "Save as Patch" } else { "Apply Patch" })
            .action(if save.is_some() { gtk::FileChooserAction::Save } else { gtk::FileChooserAction::Open })
            .build();
        if let Some(name) = save {
            dialog.set_current_name(&name);
        }
        glib::spawn_future_local(async move {
            if dialog.run_future().await == gtk::ResponseType::Accept {
                if let Some(path) = dialog.file().and_then(|file| file.path()) {
                    accept(path);
                }
            }
        });
    }

    pub(super) fn patch_drop_target(self: &Rc<Self>, list: &gtk::Box) {
        let target = gtk::DropTarget::new(gtk::gdk::FileList::static_type(), gtk::gdk::DragAction::COPY);
        let owner = Rc::downgrade(self);
        target.connect_drop(move |_, value, _, _| {
            let Some(pane) = owner.upgrade().filter(|pane| !pane.busy.get()) else {
                return false;
            };
            let Some(path) = value.get::<gtk::gdk::FileList>().ok().and_then(|list| list.files().first()?.path()) else {
                return false;
            };
            pane.review_patch(PatchOrigin::File(path), None);
            true
        });
        list.add_controller(target);
    }

    fn paste_patch(self: &Rc<Self>) {
        let pane = self.clone();
        glib::spawn_future_local(async move {
            match pane.root.clipboard().read_text_future().await {
                Ok(Some(text)) => pane.review_patch(PatchOrigin::Clipboard, Some(text.to_string())),
                _ => pane.error("No patch text on the clipboard.".into()),
            }
        });
    }

    fn review_patch(self: &Rc<Self>, origin: PatchOrigin, clipboard: Option<String>) {
        let pane = self.clone();
        let repository = self.repository.clone();
        self.task(
            format!("Reading patch · {}", self.repository.name()),
            move || {
                origin.review(&repository, || {
                    clipboard.map(String::into_bytes).ok_or("No patch text on the clipboard.".into())
                })
            },
            move |result| match result {
                Err(error) => pane.error(error),
                Ok((patch, question)) => {
                    let target = pane.clone();
                    pane.confirm(&question, "Apply", move || target.apply_patch(Action::ApplyPatch, patch));
                }
            },
        );
    }
    pub(super) fn apply_patch(self: &Rc<Self>, action: Action, patch: Vec<u8>) {
        self.job(action, move |repository, keys, temporary| {
            repository.kind.provider().apply_patch(repository, keys, action, &patch, temporary)
        });
    }
}

impl Pane {
    fn blame(self: &Rc<Self>, keys: Vec<PathBuf>, request: BlameRequest) {
        let pane = self.clone();
        let repository = self.repository.clone();
        let title = format!("Blame · {}", request.path);
        self.task(
            format!("{title} · {}", repository.name()),
            move || {
                let text = blame::blame(&repository, &keys, &request)?;
                Ok(Arc::new(FormattedDiff::historical(&text, true)))
            },
            move |result| {
                let data = match result {
                    Ok(data) => data,
                    Err(error) => return pane.error(error),
                };
                let Some(owner) = pane.root.root().and_downcast::<gtk::Window>() else {
                    return;
                };
                let dialog = gtk::Dialog::builder()
                    .title(&title)
                    .transient_for(&owner)
                    .modal(true)
                    .default_width(900)
                    .default_height(600)
                    .build();
                let preview = Preview::new(false);
                preview.title.set_text(&title);
                preview.bind_context(&pane, Some(&dialog));
                preview.show(Some(data));
                dialog.content_area().append(&preview.root);
                dialog.add_button("Close", gtk::ResponseType::Close);
                glib::spawn_future_local(async move {
                    dialog.run_future().await;
                    dialog.close();
                    drop(preview);
                });
            },
        );
    }

    pub(super) fn restore_message(self: &Rc<Self>) {
        let pane = self.clone();
        let repository = self.repository.clone();
        let keys = self.keys.borrow().clone();
        self.task(
            format!("Reading undone commit · {}", repository.name()),
            move || revisions::message_of(&repository, &keys, "ORIG_HEAD"),
            move |result| {
                let message = match result {
                    Ok(message) => message,
                    Err(error) => return pane.error(error),
                };
                let buffer = pane.description.buffer();
                if pane.amend.is_active() || !pane.message.text().is_empty() || buffer.char_count() != 0 {
                    return;
                }
                if gtk::prelude::WidgetExt::get_visible(&pane.message) {
                    let (subject, body) = commands::split_message(&message);
                    pane.message.set_text(&subject);
                    buffer.set_text(&body);
                }
                else {
                    buffer.set_text(&message);
                }
            },
        );
    }

    pub(super) fn show_commit(self: &Rc<Self>, id: &str) {
        let result = self.browser.borrow_mut().show_commit(self.repository.kind, id);
        match result {
            Ok(()) => self.display_history(),
            Err(error) => self.error(error),
        }
    }
}

use super::*;

impl Pane {
    pub(super) fn all(self: &Rc<Self>, staged: bool) {
        if self.repository.kind != ProviderKind::Git {
            return;
        }
        if self.working.borrow().is_none() {
            return;
        }
        let action = if staged { Action::Unstage } else { Action::Stage };
        self.operate(Operation::Group(action));
    }

    pub(super) fn cleanup(self: &Rc<Self>) {
        let question = commands::clean_up_question(&self.repository, None, false);
        let pane = self.clone();
        self.confirm(&question, "Clean up", move || {
            pane.refresh(Some(Action::CleanUp));
        });
    }

    pub(super) fn single_message(&self, single: bool) {
        if gtk::prelude::WidgetExt::get_visible(&self.message) == !single {
            return;
        }
        let buffer = self.description.buffer();
        let body = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
        if single {
            let subject = self.message.text();
            if !subject.is_empty() {
                buffer.set_text(&commands::join_message(&subject, &body));
            }
        }
        else {
            let (subject, description) = commands::split_message(&body);
            self.message.set_text(&subject);
            buffer.set_text(&description);
        }
        self.message.set_visible(!single);
        self.update_commit();
    }

    pub(super) fn select_all(self: &Rc<Self>) {
        let group = usize::from(self.selected.borrow().as_ref().is_some_and(|change| change.area == Area::Staged));
        let Some(list) = self.selections[group].upgrade() else {
            return;
        };
        if self.selected.borrow().is_none() {
            return;
        }
        list.select_all();
        if let Some(files) = self.working.borrow().as_ref() {
            self.all_selected.set(Some(group));
            self.selected_areas.borrow_mut().clone_from(&files.visible_areas[group]);
            self.update_actions();
        }
    }
}

impl Pane {
    pub(super) fn ask_trust(self: &Rc<Self>, folder: crate::vcs::UntrustedFolder) {
        let pane = self.clone();
        let root = self.repository.root.clone();
        self.confirm(&folder.question(), "Trust folder", move || {
            let target = pane.clone();
            pane.task(
                format!("Trusting {}", pane.repository.name()),
                move || folder.trust(&root),
                move |result| match result {
                    Ok(()) => target.refresh(None),
                    Err(error) => target.error(error),
                },
            );
        });
    }

    pub(super) fn offer_cleanup(self: &Rc<Self>, failed: Option<Action>, push: bool) {
        let retry = matches!(failed, Some(Action::Commit | Action::Fetch | Action::Update));
        let question = commands::clean_up_question(&self.repository, failed, retry);
        let pane = self.clone();
        self.confirm(&question, "Clean up", move || {
            if !retry {
                pane.refresh(Some(Action::CleanUp));
                return;
            }
            if pane.busy.replace(true) {
                return;
            }
            pane.root.set_sensitive(false);
            pane.toolbar.set_sensitive(false);
            let repository = pane.repository.clone();
            let keys = pane.keys.borrow().clone();
            let target = pane.clone();
            pane.task(
                format!("Cleaning up {}", repository.name()),
                move || crate::vcs::cleanup::clean_up(&repository, &keys),
                move |result| {
                    target.busy.set(false);
                    target.root.set_sensitive(true);
                    target.toolbar.set_sensitive(true);
                    match result {
                        Err(error) => target.error(error),
                        Ok(_) if failed == Some(Action::Commit) => target.submit_commit(push),
                        Ok(_) => target.refresh(failed),
                    }
                },
            );
        });
    }
}

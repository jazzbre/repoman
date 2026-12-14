use super::*;
use crate::vcs::{bisect::BisectMark, revisions, SequenceStep};

impl Pane {
    pub(super) fn commit_options(self: &Rc<Self>, editor: &gtk::Box) {
        let options = gtk::Box::new(Horizontal, 6);
        options.append(&self.amend);
        options.append(&self.push_after);
        let once = gtk::Button::with_label("Commit and Push");
        self.commit.bind_property("sensitive", &once, "sensitive").sync_create().build();
        self.bind(&once, |pane| pane.submit_commit(true));
        options.append(&once);
        editor.append(&options);
        let owner = self.desktop.clone();
        self.push_after.connect_toggled(move |check| {
            let Some(app) = owner.upgrade() else { return };
            if app.settings.borrow().commit.push_after_commit != check.is_active() {
                app.settings.borrow_mut().commit.push_after_commit = check.is_active();
                app.save();
            }
        });
        let owner = Rc::downgrade(self);
        self.amend.connect_toggled(move |_| {
            if let Some(pane) = owner.upgrade() {
                pane.toggle_amend();
            }
        });
    }

    fn set_draft(&self, subject: &str, body: &str) {
        self.message.set_text(subject);
        let buffer = self.description.buffer();
        if gtk::prelude::WidgetExt::get_visible(&self.message) {
            buffer.set_text(body);
        }
        else {
            buffer.set_text(&commands::join_message(subject, body));
        }
    }

    fn toggle_amend(self: &Rc<Self>) {
        if !self.amend.is_active() {
            self.commit.set_label("Commit staged");
            if let Some((subject, body)) = self.previous_draft.take() {
                self.set_draft(&subject, &body);
            }
            self.update_commit();
            return;
        }
        if self.busy.get() || self.working.borrow().is_none() {
            self.amend.set_active(false);
            return;
        }
        let buffer = self.description.buffer();
        let body = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
        let draft = if gtk::prelude::WidgetExt::get_visible(&self.message) {
            (self.message.text().to_string(), body.to_string())
        }
        else {
            commands::split_message(&body)
        };
        self.previous_draft.replace(Some(draft));
        self.commit.set_label("Amend last commit");
        self.commit_check("Reading last commit", revisions::last_message, |pane, result| {
            let message = match result {
                Ok(message) => message,
                Err(error) => {
                    pane.amend.set_active(false);
                    pane.error(error);
                    return;
                }
            };
            let (subject, body) = commands::split_message(&message);
            pane.set_draft(&subject, &body);
            pane.update_commit();
        });
    }

    fn commit_check<T: Send + 'static>(
        self: &Rc<Self>,
        name: &str,
        work: fn(&Repository, &[PathBuf]) -> Outcome<T>,
        complete: impl FnOnce(&Rc<Pane>, Outcome<T>) + 'static,
    ) {
        self.busy.set(true);
        self.root.set_sensitive(false);
        self.toolbar.set_sensitive(false);
        let repository = self.repository.clone();
        let keys = self.keys.borrow().clone();
        let pane = self.clone();
        self.task(
            format!("{name} · {}", repository.name()),
            move || work(&repository, &keys),
            move |result| {
                pane.busy.set(false);
                pane.root.set_sensitive(true);
                pane.toolbar.set_sensitive(true);
                complete(&pane, result);
            },
        );
    }

    pub(super) fn submit_commit(self: &Rc<Self>, once: bool) {
        if !self.commit.is_sensitive() || self.busy.get() {
            return;
        }
        let amend = self.amend.is_active();
        let push = self.repository.kind == ProviderKind::Git && (once || self.push_after.is_active());
        let request = Operation::Commit { amend, push };
        if !amend {
            self.operate(request);
            return;
        }
        self.commit_check("Checking upstream", revisions::pushed_upstream, move |pane, result| {
            let upstream = match result {
                Ok(upstream) => upstream,
                Err(error) => {
                    pane.error(error);
                    return;
                }
            };
            if !pane.root.is_mapped() {
                return;
            }
            if let Some(upstream) = upstream {
                let target = pane.clone();
                pane.confirm(&commands::amend_question(&upstream), "Amend", move || target.operate(request));
            }
            else {
                pane.operate(request);
            }
        });
    }

    pub(super) fn show_sequence(self: &Rc<Self>, files: &WorkingFiles) {
        let Some((description, can_skip)) = files.sequence() else {
            return;
        };
        self.notice.append(&label(&description));
        for (caption, step) in
            [("Continue", SequenceStep::Continue), ("Skip…", SequenceStep::Skip), ("Abort…", SequenceStep::Abort)]
        {
            if step == SequenceStep::Skip && !can_skip {
                continue;
            }
            let button = gtk::Button::with_label(caption);
            button.set_sensitive(step != SequenceStep::Continue || files.conflicts == 0);
            self.bind(&button, move |pane| {
                let action = Some(Action::Sequence(step));
                if let Some(question) = commands::sequence_question(&pane.repository, step) {
                    let target = pane.clone();
                    pane.confirm(&question, caption.trim_end_matches('…'), move || target.refresh(action));
                }
                else {
                    pane.refresh(action);
                }
            });
            self.notice.append(&button);
        }
    }

    pub(super) fn show_bisect(self: &Rc<Self>) {
        clear(&self.bisect);
        let browser = self.browser.borrow();
        let Some(state) = browser.log.as_ref().and_then(|log| log.bisect.as_ref()) else {
            return;
        };
        self.bisect.append(&label(&state.description()));
        for (caption, mark) in [
            ("Good", BisectMark::Good),
            ("Bad", BisectMark::Bad),
            ("Skip", BisectMark::Skip),
            ("Reset", BisectMark::Reset),
        ] {
            if state.found() && mark != BisectMark::Reset {
                continue;
            }
            let button = gtk::Button::with_label(caption);
            self.bind(&button, move |pane| pane.refresh(Some(Action::Bisect(mark))));
            self.bisect.append(&button);
        }
    }
}

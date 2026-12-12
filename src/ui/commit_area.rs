use super::*;
use crate::vcs::revisions;

fn split_message(message: &str) -> (String, String) {
    let (subject, body) = message.split_once('\n').unwrap_or((message, ""));
    (subject.trim_end().to_owned(), body.trim_start_matches(['\r', '\n']).trim_end().to_owned())
}

fn windows_lines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\r\n")
}

impl Desktop {
    pub(super) fn draft_texts(&self) -> (String, String) {
        if self.settings.commit.single_message_box {
            split_message(&self.window.text(DESCRIPTION).replace("\r\n", "\n"))
        }
        else {
            (self.window.text(MESSAGE), self.window.text(DESCRIPTION))
        }
    }

    pub(super) fn show_draft_texts(&self, draft: &str, description: &str) {
        if self.settings.commit.single_message_box {
            let message = if description.trim().is_empty() { draft.to_owned() } else { format!("{draft}\n\n{description}") };
            self.window.set_text(MESSAGE, draft);
            self.window.set_text(DESCRIPTION, &windows_lines(&message));
        }
        else {
            self.window.set_text(MESSAGE, draft);
            self.window.set_text(DESCRIPTION, &windows_lines(description));
        }
    }

    fn show_draft(&self, repository: &Repository) {
        if self.active().as_ref() == Some(repository) {
            let view = &self.views[&repository.root];
            self.show_draft_texts(&view.draft, &view.description);
        }
    }

    pub(super) fn toggle_single_message_box(&mut self) {
        let (draft, description) = self.draft_texts();
        let mut settings = (*self.settings).clone();
        settings.commit.single_message_box = !settings.commit.single_message_box;
        self.save_settings(settings, true);
        self.window.show_single_message_box(self.settings.commit.single_message_box);
        if let Some(repository) = self.active() {
            let view = self.views.get_mut(&repository.root).unwrap();
            view.draft = draft;
            view.description = description;
            self.show_draft(&repository);
        }
        self.controls();
    }

    pub(super) fn toggle_amend(&mut self) {
        let Some(repository) = self.active() else {
            return;
        };
        if repository.kind != ProviderKind::Git {
            return;
        }
        let (draft, description) = self.draft_texts();
        let view = self.views.get_mut(&repository.root).unwrap();
        if !view.ready_for_command() || view.error.is_some() {
            return;
        }
        match view.amend.take() {
            Some((previous_draft, previous_description)) => {
                view.draft = previous_draft;
                view.description = previous_description;
                self.show_draft(&repository);
            }
            None => {
                view.amend = Some((draft, description));
                let keys = self.settings.effective_keys(&repository.root).to_owned();
                self.background(move || {
                    let result = revisions::last_message(&repository, &keys);
                    Reply::LastMessage(repository, result)
                });
            }
        }
        self.controls();
    }

    pub(super) fn last_message_loaded(&mut self, repository: Repository, result: Outcome<String>) {
        let Some(view) = self.views.get_mut(&repository.root) else {
            return;
        };
        if view.amend.is_none() {
            return;
        }
        match result {
            Ok(message) => {
                (view.draft, view.description) = split_message(&message);
            }
            Err(error) => {
                if let Some((draft, description)) = view.amend.take() {
                    view.draft = draft;
                    view.description = description;
                }
                self.notice = format!("Could not read the last commit message. {error}");
            }
        }
        self.show_draft(&repository);
    }

    pub(super) fn load_undone_message(&mut self, repository: Repository) {
        let keys = self.settings.effective_keys(&repository.root).to_owned();
        self.background(move || {
            let result = revisions::message_of(&repository, &keys, "ORIG_HEAD");
            Reply::UndoneMessage(repository, result)
        });
    }

    pub(super) fn undone_message_loaded(&mut self, repository: Repository, result: Outcome<String>) {
        let Some(view) = self.views.get_mut(&repository.root) else {
            return;
        };
        let message = match result {
            Ok(message) => message,
            Err(error) => {
                self.notice = format!("Could not read the undone commit's message. {error}");
                return;
            }
        };
        if !view.draft.is_empty() || !view.description.is_empty() || view.amend.is_some() {
            return;
        }
        (view.draft, view.description) = split_message(&message);
        self.show_draft(&repository);
    }

    pub(super) fn check_amend(&mut self, repository: Repository, id: i32) {
        let view = self.views.get_mut(&repository.root).unwrap();
        if view.file_task.is_some() {
            return;
        }
        view.file_task = Some("Checking whether the last commit was pushed");
        let keys = self.settings.effective_keys(&repository.root).to_owned();
        self.background(move || {
            let result = revisions::pushed_upstream(&repository, &keys);
            Reply::AmendChecked(repository, id, result)
        });
        self.controls();
    }

    pub(super) fn amend_checked(&mut self, repository: Repository, id: i32, result: Outcome<Option<String>>) {
        let Some(view) = self.views.get_mut(&repository.root) else {
            return;
        };
        view.file_task = None;
        match result {
            Ok(None) => self.amend_confirmed(repository, id),
            Ok(Some(upstream)) => {
                if self.active().as_ref() == Some(&repository) && self.dialog.is_none() {
                    let question = format!(
                        "The last commit is already on {upstream}.\n\nAmending rewrites it, so you will have to force push. Amend anyway?"
                    );
                    self.prompt(DialogTarget::Amend(repository, id), Prompt::Confirm(question));
                }
            }
            Err(error) => self.notice = format!("Could not check the last commit. {error}"),
        }
    }

    pub(super) fn amend_confirmed(&mut self, repository: Repository, id: i32) {
        if self.active().as_ref() != Some(&repository) {
            return;
        }
        if let Some(view) = self.views.get_mut(&repository.root) {
            view.amend_confirmed = true;
            self.apply(id);
        }
    }
}

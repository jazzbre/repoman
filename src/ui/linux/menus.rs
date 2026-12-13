use super::*;
use crate::vcs::revisions::{ResetMode, RevisionAction, RevisionRequest};

#[derive(Clone)]
pub(super) enum Operation {
    Standard(Option<Action>),
    Branch(BranchAction, Reference, String),
    Revision(RevisionAction, String, RevisionRequest),
    File(Action, Change),
    Group(Action, Arc<WorkingFiles>),
}

impl Operation {
    pub(super) fn action(&self) -> Option<Action> {
        match self {
            Self::Standard(action) => *action,
            Self::Branch(action, ..) => Some(Action::Branch(*action)),
            Self::Revision(action, ..) => Some(Action::Revision(*action)),
            Self::File(action, _) | Self::Group(action, _) => Some(*action),
        }
    }
}

impl Pane {
    fn prompt(
        self: &Rc<Self>,
        title: &str,
        accept: &str,
        initial: Option<&str>,
        submit: impl Fn(String) -> Operation + 'static,
    ) {
        let Some(window) = self.root.root().and_downcast::<gtk::Window>() else {
            return;
        };
        let dialog = gtk::Dialog::builder()
            .transient_for(&window)
            .title(self.repository.name())
            .modal(true)
            .default_width(430)
            .build();
        let body = dialog.content_area();
        body.set_spacing(12);
        body.set_margin_start(18);
        body.set_margin_end(18);
        body.set_margin_top(18);
        body.set_margin_bottom(18);
        let text = gtk::Label::new(Some(title));
        text.set_wrap(true);
        text.set_max_width_chars(65);
        body.append(&text);
        let entry = gtk::Entry::new();
        if let Some(value) = initial {
            entry.set_text(value);
            entry.set_activates_default(true);
            body.append(&entry);
            dialog.set_default_response(gtk::ResponseType::Accept);
        }
        dialog.add_button("Cancel", gtk::ResponseType::Cancel);
        dialog.add_button(accept, gtk::ResponseType::Accept);
        let pane = self.clone();
        dialog.connect_response(move |dialog, response| {
            if response == gtk::ResponseType::Accept {
                if entry.parent().is_some() && entry.text().trim().is_empty() {
                    return;
                }
                pane.operate(submit(entry.text().trim().to_owned()));
            }
            dialog.close();
        });
        dialog.present();
    }

    pub(super) fn branch_menu(self: &Rc<Self>, menu: &gtk::Box, branch: &Reference) {
        use BranchAction::*;
        let browser = self.browser.borrow();
        let current = browser
            .log
            .as_ref()
            .and_then(|log| log.current_branch())
            .map(|reference| reference.target.as_str());
        for (action, title, accept) in [
            (Switch, "Check out branch…", "Check out"),
            (Track, "Track remote branch…", "Create and switch"),
            (Create, "New branch…", "Create and switch"),
            (FastForward, "Fast-forward…", "Fast-forward"),
            (Merge, "Merge into current branch…", "Merge"),
            (Rename, "Rename branch…", "Rename"),
            (Delete, "Delete merged branch…", "Delete"),
        ] {
            if !action.available(branch, current) {
                continue;
            }
            let pane = self.clone();
            let branch = branch.clone();
            item(menu, title, move || {
                let initial = match action {
                    Rename => Some(branch.name.as_str()),
                    Create | Track => Some(""),
                    _ => None,
                };
                let target = branch.clone();
                pane.prompt(
                    &format!("{}  ·  {}", title.trim_end_matches('…'), branch.name),
                    accept,
                    initial,
                    move |name| Operation::Branch(action, target.clone(), name),
                );
            });
        }
    }

    pub(super) fn revision_menu(self: &Rc<Self>, menu: &gtk::Box, id: &str, subject: &str) {
        use RevisionAction::*;
        let git = self.repository.kind == ProviderKind::Git;
        let mut actions = vec![
            (
                Checkout,
                if git {
                    "Check out detached…"
                }
                else {
                    "Update to revision…"
                },
                RevisionRequest::Checkout { autostash: false },
            ),
            (
                Revert,
                "Revert commit…",
                RevisionRequest::Revert(Default::default()),
            ),
        ];
        if git {
            actions.extend([
                (
                    NewBranch,
                    "New branch here…",
                    RevisionRequest::NewBranch {
                        name: String::new(),
                        checkout: true,
                    },
                ),
                (
                    CherryPick,
                    "Cherry-pick…",
                    RevisionRequest::CherryPick(Default::default()),
                ),
                (
                    Reset,
                    "Soft reset here, keep changes staged…",
                    RevisionRequest::Reset(ResetMode::Soft),
                ),
                (
                    Undo,
                    "Undo if latest commit, keep staged…",
                    RevisionRequest::Undo,
                ),
            ]);
        }
        for (action, title, request) in actions {
            let pane = self.clone();
            let id = id.to_owned();
            let subject = subject.to_owned();
            item(menu, title, move || {
                let target = id.clone();
                let request = request.clone();
                let text = title.trim_end_matches('…');
                pane.prompt(
                    &format!("{text}?\n{}  {subject}", revisions::short(&id)),
                    text,
                    (action == NewBranch).then_some(""),
                    move |name| {
                        let mut request = request.clone();
                        if let RevisionRequest::NewBranch { name: branch, .. } = &mut request {
                            *branch = name;
                        }
                        Operation::Revision(action, target.clone(), request)
                    },
                );
            });
        }
        let subject = subject.to_owned();
        item(menu, "Copy subject", move || copy(&subject));
        let id = id.to_owned();
        item(menu, "Copy commit ID", move || copy(&id));
    }

    pub(super) fn file_menu(self: &Rc<Self>, menu: &gtk::Box, change: &Change) {
        if let Some(action) = self.transfer_action() {
            let name = match action {
                Action::Stage => "Stage",
                Action::Unstage => "Unstage",
                Action::Add => "Add",
                _ => "Mark deleted",
            };
            let pane = self.clone();
            let file = change.clone();
            item(menu, name, move || {
                pane.operate(Operation::File(action, file.clone()))
            });
        }
        if self.repository.kind == ProviderKind::Git {
            let staged = change.area == Area::Staged;
            let pane = self.clone();
            item(
                menu,
                if staged { "Unstage all" } else { "Stage all" },
                move || pane.all(staged),
            );
        }
        if matches!(change.area, Area::Working | Area::Versioned | Area::Missing) {
            let pane = self.clone();
            let file = change.clone();
            item(menu, "Discard changes…", move || {
                let target = file.clone();
                let action = if pane.repository.kind == ProviderKind::Git {
                    Action::Discard
                }
                else {
                    Action::Revert
                };
                pane.prompt(
                    &format!(
                        "Discard the working copy changes to {}? This cannot be undone.",
                        file.path
                    ),
                    "Discard",
                    None,
                    move |_| Operation::File(action, target.clone()),
                );
            });
        }
        let full = self.repository.root.join(&change.path);
        let folder = if change.directory {
            full.clone()
        }
        else {
            full.parent().unwrap_or(&self.repository.root).to_owned()
        };
        let activity = self.activity.clone();
        item(menu, "Show in file manager", move || {
            let folder = folder.clone();
            let report = activity.clone();
            activity.task(
                "Opening folder".into(),
                move || {
                    let status = std::process::Command::new("gio")
                        .arg("open")
                        .arg(folder)
                        .status()
                        .map_err(|error| error.to_string())?;
                    if !status.success() {
                        return Err("Could not open folder".into());
                    }
                    Ok(())
                },
                move |result| {
                    if let Err(error) = result {
                        report.error.replace(error);
                    }
                },
            );
        });
        if change.area != Area::Untracked {
            let pane = self.clone();
            let path = change.path.clone();
            item(menu, "File history", move || {
                pane.browse(HistoryScope::File(path.clone()))
            });
        }
        let path = change.path.clone();
        item(menu, "Copy path", move || copy(&path));
        item(menu, "Copy full path", move || {
            copy(&full.to_string_lossy())
        });
    }

    pub(super) fn all(self: &Rc<Self>, staged: bool) {
        if self.repository.kind != ProviderKind::Git {
            return;
        }
        let Some(files) = self.working.borrow().clone() else {
            return;
        };
        let action = if staged {
            Action::Unstage
        }
        else {
            Action::Stage
        };
        self.operate(Operation::Group(action, files));
    }
}

use super::*;
use crate::ui::controls::{Field, Form};

enum Input {
    Text(gtk::Entry),
    Message(gtk::TextBuffer),
    Check(gtk::CheckButton),
    Choice(gtk::ComboBoxText),
    Checklist(Vec<gtk::CheckButton>),
    Todo(Rc<super::todo::TodoEditor>),
    Static,
}

pub(super) fn action_keys(dialog: &impl IsA<gtk::Dialog>, cancel_by_default: bool) {
    use gtk::ResponseType::{Accept, Cancel, Ok};
    use gtk::gdk::Key;

    let Some(cancel) = dialog.widget_for_response(Cancel) else {
        return;
    };
    let Some(accept) = dialog.widget_for_response(Accept).or_else(|| dialog.widget_for_response(Ok)) else {
        return;
    };
    for (button, other) in [(&cancel, &accept), (&accept, &cancel)] {
        let target = other.downgrade();
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(move |controller, key, _, _| {
            match key {
                Key::Left | Key::Right | Key::KP_Left | Key::KP_Right => {
                    if let Some(target) = target.upgrade() {
                        target.grab_focus();
                    }
                }
                Key::Return | Key::KP_Enter => {
                    if let Some(button) = controller.widget().and_downcast::<gtk::Button>() {
                        button.emit_clicked();
                    }
                }
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        button.add_controller(keys);
    }
    if cancel_by_default {
        dialog.set_default_response(Cancel);
        gtk::prelude::GtkWindowExt::set_focus(dialog.as_ref(), Some(&cancel));
    }
}

pub(super) fn confirm(owner: &impl IsA<gtk::Window>, question: &str, accept: &str, respond: impl FnOnce(bool) + 'static) {
    let dialog = gtk::MessageDialog::builder().transient_for(owner).modal(true).text(question).build();
    dialog.add_button("Cancel", gtk::ResponseType::Cancel);
    dialog.add_button(accept, gtk::ResponseType::Accept);
    action_keys(&dialog, true);
    glib::spawn_future_local(async move {
        let response = dialog.run_future().await;
        dialog.close();
        respond(response == gtk::ResponseType::Accept);
    });
}

impl Pane {
    pub(super) fn confirm(self: &Rc<Self>, question: &str, accept: &str, submit: impl FnOnce() + 'static) {
        let Some(owner) = self.root.root().and_downcast::<gtk::Window>() else {
            return;
        };
        confirm(&owner, question, accept, move |approved| {
            if approved {
                submit();
            }
        });
    }

    pub(super) fn form(self: &Rc<Self>, mut form: Form, submit: impl FnOnce(Form) + 'static) {
        let Some(owner) = self.root.root().and_downcast::<gtk::Window>() else {
            return;
        };
        let dialog =
            gtk::Dialog::builder().title(&form.title).transient_for(&owner).modal(true).default_width(470).build();
        dialog.add_button("Cancel", gtk::ResponseType::Cancel);
        dialog.add_button(form.confirm.label(), gtk::ResponseType::Accept);
        dialog.set_default_response(gtk::ResponseType::Accept);
        action_keys(&dialog, form.confirm.cancel_by_default());
        let body = dialog.content_area();
        body.set_spacing(8);
        body.set_margin_start(16);
        body.set_margin_end(16);
        body.set_margin_top(12);
        body.set_margin_bottom(12);
        let explain = |value: &str| {
            let text =
                gtk::Label::builder().label(value).wrap(true).xalign(0.).max_width_chars(70).selectable(true).build();
            body.append(&text);
        };
        explain(&form.intro);
        let mut inputs = Vec::new();
        for field in &form.fields {
            let input = match field {
                Field::Text { label, value, lines, suggested_from, .. } => {
                    explain(&label.replace('&', ""));
                    if *lines > 1 {
                        let editor = gtk::TextView::builder().wrap_mode(gtk::WrapMode::WordChar).build();
                        editor.buffer().set_text(value);
                        let scroller = scroll(&editor);
                        scroller.set_min_content_height(*lines as i32 * 24);
                        body.append(&scroller);
                        Input::Message(editor.buffer())
                    }
                    else {
                        let entry = gtk::Entry::builder().text(value).activates_default(true).build();
                        if let Some((source, suggest)) = *suggested_from {
                            if let Input::Text(source) = &inputs[source] {
                                let field = entry.clone();
                                let previous = RefCell::new(value.clone());
                                source.connect_changed(move |source| {
                                    if field.text().as_str() == previous.borrow().as_str() {
                                        let suggestion = suggest(&source.text());
                                        field.set_text(&suggestion);
                                        previous.replace(suggestion);
                                    }
                                });
                            }
                        }
                        body.append(&entry);
                        Input::Text(entry)
                    }
                }
                Field::Check { label, checked, enabled_by } => {
                    let check = gtk::CheckButton::with_label(&label.replace('&', ""));
                    check.set_active(*checked);
                    if let Some(source) = enabled_by {
                        if let Input::Check(parent) = &inputs[*source] {
                            parent.bind_property("active", &check, "sensitive").sync_create().build();
                        }
                    }
                    body.append(&check);
                    Input::Check(check)
                }
                Field::Choice { label, options, selected, filtered_by, .. } => {
                    explain(&label.replace('&', ""));
                    let choice = gtk::ComboBoxText::new();
                    let control = choice.clone();
                    let options = options.clone();
                    let selected = selected.clone();
                    let fill = move |parent: Option<&gtk::ComboBoxText>| {
                        let current = control.active_text();
                        let preferred = current.as_deref().unwrap_or(&selected);
                        let remote = parent.and_then(|choice| choice.active_text());
                        let (visible, index) = commands::choice_options(&options, preferred, remote.as_deref());
                        control.remove_all();
                        for option in visible {
                            control.append_text(option);
                        }
                        control.set_active(Some(index as u32));
                    };
                    if let Some(Input::Choice(parent)) = filtered_by.map(|source| &inputs[source]) {
                        fill(Some(parent));
                        parent.connect_changed(move |parent| fill(Some(parent)));
                    }
                    else {
                        fill(None);
                    }
                    body.append(&choice);
                    Input::Choice(choice)
                }
                Field::Checklist { label, items, .. } => {
                    explain(&label.replace('&', ""));
                    let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
                    let checks: Vec<gtk::CheckButton> = items.iter().map(|item| {
                        let check = gtk::CheckButton::with_label(&item.label);
                        check.set_active(item.checked);
                        list.append(&check);
                        check
                    }).collect();
                    let scroller = scroll(&list);
                    scroller.set_min_content_height(items.len().clamp(3, 10) as i32 * 28);
                    body.append(&scroller);
                    Input::Checklist(checks)
                }
                Field::Todo(items) => Input::Todo(super::todo::TodoEditor::build(items, &body)),
                Field::Note(note) => {
                    explain(note);
                    Input::Static
                }
                Field::Value { label, value } => {
                    explain(&format!("{label} {value}"));
                    Input::Static
                }
            };
            inputs.push(input);
        }
        let warning = label("");
        body.append(&warning);
        glib::spawn_future_local(async move {
            loop {
                if dialog.run_future().await != gtk::ResponseType::Accept {
                    dialog.close();
                    return;
                }
                let mut error = None;
                for (field, input) in form.fields.iter_mut().zip(&inputs) {
                    match (field, input) {
                        (Field::Text { value, required, .. }, input) => {
                            *value = match input {
                                Input::Text(entry) => entry.text().to_string(),
                                Input::Message(buffer) => {
                                    buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).to_string()
                                }
                                _ => unreachable!(),
                            };
                            if value.trim().is_empty() {
                                error = error.or(*required);
                            }
                        }
                        (Field::Check { checked, .. }, Input::Check(check)) => {
                            *checked = check.is_active() && check.is_sensitive()
                        }
                        (Field::Checklist { items, required, .. }, Input::Checklist(checks)) => {
                            for (item, check) in items.iter_mut().zip(checks) {
                                item.checked = check.is_active();
                            }
                            if !items.iter().any(|item| item.checked) {
                                error = error.or(*required);
                            }
                        }
                        (Field::Todo(items), Input::Todo(editor)) => {
                            *items = editor.items.borrow().clone();
                            if let Err(message) = crate::vcs::rebase::validate(items) {
                                error = error.or(Some(message));
                            }
                        }
                        (Field::Choice { selected, required, .. }, Input::Choice(choice)) => {
                            *selected = choice.active_text().unwrap_or_default().to_string();
                            if selected.is_empty() {
                                error = error.or(*required);
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(message) = error {
                    warning.set_text(message);
                    continue;
                }
                dialog.close();
                submit(form);
                break;
            }
        });
    }
}

use super::*;
use crate::vcs::rebase::{TodoAction, TodoItem, TODO_ACTIONS};

pub(super) struct TodoEditor {
    pub(super) items: RefCell<Vec<TodoItem>>,
    list: gtk::ListBox,
    action: gtk::ComboBoxText,
    message: gtk::TextView,
    up: gtk::Button,
    down: gtk::Button,
    updating: Cell<bool>,
}

impl TodoEditor {
    pub(super) fn build(items: &[TodoItem], body: &gtk::Box) -> Rc<Self> {
        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::Single);
        let scroller = scroll(&list);
        scroller.set_min_content_height(240);
        body.append(&scroller);
        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        controls.append(&label("Action"));
        let action = gtk::ComboBoxText::new();
        for (_, name, _) in TODO_ACTIONS {
            action.append_text(name);
        }
        controls.append(&action);
        let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        controls.append(&spacer);
        let up = gtk::Button::with_label("Move Up");
        let down = gtk::Button::with_label("Move Down");
        controls.append(&up);
        controls.append(&down);
        body.append(&controls);
        body.append(&label("Message"));
        let message = gtk::TextView::builder().wrap_mode(gtk::WrapMode::WordChar).build();
        message.update_property(&[gtk::accessible::Property::Label("Message")]);
        let message_scroller = scroll(&message);
        message_scroller.set_min_content_height(72);
        body.append(&message_scroller);
        let editor = Rc::new(Self { items: RefCell::new(items.to_vec()), list, action, message, up, down, updating: Cell::new(false) });
        editor.rebuild(0);
        editor.connect();
        editor
    }

    fn connect(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.list.connect_row_selected(move |_, _| {
            if let Some(editor) = weak.upgrade() {
                editor.show_selected();
            }
        });
        let weak = Rc::downgrade(self);
        self.action.connect_changed(move |choice| {
            let (Some(editor), Some(index)) = (weak.upgrade(), choice.active()) else {
                return;
            };
            if !editor.updating.get() {
                editor.set_action(TODO_ACTIONS[index as usize].0);
            }
        });
        let weak = Rc::downgrade(self);
        self.message.buffer().connect_changed(move |buffer| {
            let Some(editor) = weak.upgrade() else {
                return;
            };
            let Some(row) = editor.selected().filter(|_| !editor.updating.get()) else {
                return;
            };
            let mut items = editor.items.borrow_mut();
            if items[row].action == TodoAction::Reword {
                items[row].message = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).to_string();
            }
        });
        for (button, offset) in [(&self.up, -1), (&self.down, 1)] {
            let weak = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(editor) = weak.upgrade() {
                    editor.move_selected(offset);
                }
            });
        }
        let keys = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            let Some(editor) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            use gtk::gdk::{Key, ModifierType};
            match key {
                Key::Up if modifiers.contains(ModifierType::ALT_MASK) => editor.move_selected(-1),
                Key::Down if modifiers.contains(ModifierType::ALT_MASK) => editor.move_selected(1),
                _ => match key.to_unicode().and_then(TodoAction::from_key).filter(|_| modifiers.is_empty()) {
                    Some(action) => editor.set_action(action),
                    None => return glib::Propagation::Proceed,
                },
            }
            glib::Propagation::Stop
        });
        self.list.add_controller(keys);
    }

    fn selected(&self) -> Option<usize> {
        self.list.selected_row().and_then(|row| usize::try_from(row.index()).ok()).filter(|row| *row < self.items.borrow().len())
    }

    fn rebuild(self: &Rc<Self>, selected: usize) {
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        for (index, item) in self.items.borrow().iter().enumerate() {
            let text = format!("{}   {}", item.action.label(), item.row_label());
            let row = gtk::ListBoxRow::new();
            let caption = label(&text);
            caption.set_xalign(0.);
            if item.action == TodoAction::Drop {
                caption.add_css_class("dim-label");
            }
            row.set_child(Some(&caption));
            row.update_property(&[gtk::accessible::Property::Label(&text)]);
            let source = gtk::DragSource::new();
            source.set_actions(gtk::gdk::DragAction::MOVE);
            source.connect_prepare(move |_, _, _| Some(gtk::gdk::ContentProvider::for_value(&(index as u32).to_value())));
            row.add_controller(source);
            let target = gtk::DropTarget::new(u32::static_type(), gtk::gdk::DragAction::MOVE);
            let weak = Rc::downgrade(self);
            target.connect_drop(move |_, value, _, _| {
                let (Some(editor), Ok(from)) = (weak.upgrade(), value.get::<u32>()) else {
                    return false;
                };
                editor.move_row(from as usize, index);
                true
            });
            row.add_controller(target);
            self.list.append(&row);
        }
        if let Some(row) = self.list.row_at_index(selected as i32) {
            self.list.select_row(Some(&row));
            row.grab_focus();
        }
        self.show_selected();
    }

    fn show_selected(&self) {
        let Some(row) = self.selected() else {
            return;
        };
        let items = self.items.borrow();
        let item = &items[row];
        self.updating.set(true);
        let action = TODO_ACTIONS.iter().position(|(candidate, ..)| *candidate == item.action).unwrap_or_default();
        self.action.set_active(Some(action as u32));
        let reword = item.action == TodoAction::Reword;
        self.message.buffer().set_text(if reword { &item.message } else { "" });
        self.message.set_sensitive(reword);
        self.up.set_sensitive(row > 0);
        self.down.set_sensitive(row + 1 < items.len());
        self.updating.set(false);
    }

    fn set_action(self: &Rc<Self>, action: TodoAction) {
        let Some(row) = self.selected() else {
            return;
        };
        self.items.borrow_mut()[row].action = action;
        self.rebuild(row);
    }

    fn move_selected(self: &Rc<Self>, offset: isize) {
        if let Some(row) = self.selected() {
            if let Some(target) = row.checked_add_signed(offset) {
                self.move_row(row, target);
            }
        }
    }

    fn move_row(self: &Rc<Self>, from: usize, to: usize) {
        {
            let mut items = self.items.borrow_mut();
            if from >= items.len() || to >= items.len() || from == to {
                return;
            }
            let item = items.remove(from);
            items.insert(to, item);
        }
        self.rebuild(to);
    }
}

use super::*;
use crate::ui::{conflicts, diff};
use crate::vcs::history::LabelKind;

pub(super) const REFERENCE_LABEL_CLASSES: [(LabelKind, &str); 4] = [
    (LabelKind::Current, "current-ref"),
    (LabelKind::Branch, "branch-ref"),
    (LabelKind::Remote, "remote-ref"),
    (LabelKind::Tag, "tag-ref"),
];

pub(super) fn tool(name: &str, icon: &str, clicked: impl Fn() + 'static) -> gtk::Button {
    let control = button(name, clicked);
    style_tool(&control, name, icon);
    control
}

pub(super) fn style_tool(control: &gtk::Button, name: &str, icon: &str) {
    let column = gtk::Box::new(Vertical, 1);
    column.append(&gtk::Image::from_icon_name(icon));
    column.append(&gtk::Label::new(Some(name.trim_end_matches('…'))));
    control.set_child(Some(&column));
    control.add_css_class("tool");
    control.update_property(&[gtk::accessible::Property::Label(name)]);
}

pub(super) fn styled(text: &str, class: &str) -> gtk::Label {
    let widget = label(text);
    widget.add_css_class(class);
    widget
}

pub(super) fn reference_content(depth: u8, icon: &str, name: &str) -> gtk::Box {
    let content = gtk::Box::new(Horizontal, 0);
    content.set_margin_start(7 + i32::from(depth) * 14);
    let marker = label(icon);
    marker.set_width_request(14);
    content.append(&marker);
    let caption = label(name);
    caption.set_hexpand(true);
    content.append(&caption);
    content
}

pub(super) fn mark(button: &gtk::Button, active: bool) {
    if active {
        button.add_css_class("active");
    }
    else {
        button.remove_css_class("active");
    }
}

pub(super) fn context(widget: &impl IsA<gtk::Widget>, build: impl Fn(&gtk::Box) + 'static) {
    let gesture = gtk::GestureClick::new();
    gesture.set_button(3);
    gesture.connect_pressed(move |gesture, _, x, y| {
        let Some(widget) = gesture.widget() else {
            return;
        };
        gesture.set_state(gtk::EventSequenceState::Claimed);
        if let Some(row) = widget.parent().and_downcast::<gtk::ListBoxRow>() {
            if !row.is_selected() {
                if let Some(list) = row.parent().and_downcast::<gtk::ListBox>() {
                    list.unselect_all();
                    list.select_row(Some(&row));
                }
            }
            row.grab_focus();
        }
        popup(&widget, x, y, |items| build(items));
    });
    widget.add_controller(gesture);
}
fn popup(widget: &gtk::Widget, x: f64, y: f64, build: impl FnOnce(&gtk::Box)) {
    let menu = gtk::Popover::new();
    let items = gtk::Box::new(Vertical, 1);
    items.add_css_class("context-menu");
    build(&items);
    let content = gtk::ScrolledWindow::builder()
        .propagate_natural_width(true)
        .propagate_natural_height(true)
        .max_content_height(500)
        .child(&items)
        .build();
    menu.set_child(Some(&content));
    menu.set_parent(widget);
    menu.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
    menu.set_has_arrow(false);
    menu.connect_closed(|menu| menu.unparent());
    menu.popup();
}

pub(super) fn item(menu: &gtk::Box, name: &str, action: impl Fn() + 'static) -> gtk::Button {
    let entry = gtk::Button::with_label(name.split('\t').next().unwrap_or(name));
    if let Some((title, key)) = name.split_once('\t') {
        let content = gtk::Box::new(Horizontal, 24);
        let caption = label(title);
        caption.set_hexpand(true);
        content.append(&caption);
        content.append(&styled(key, "meta"));
        entry.set_child(Some(&content));
        entry.update_property(&[gtk::accessible::Property::Label(title)]);
    }
    else if let Some(label) = entry.child().and_downcast::<gtk::Label>() {
        label.set_xalign(0.);
    }
    entry.connect_clicked(move |entry| {
        if let Some(menu) = entry.ancestor(gtk::Popover::static_type()).and_downcast::<gtk::Popover>() {
            menu.popdown();
        }
        action();
    });
    menu.append(&entry);
    entry
}

pub(super) fn copy(value: &str) {
    if let Some(display) = gtk::gdk::Display::default() {
        display.clipboard().set_text(value);
    }
}

pub(super) fn file_row(status: &str, path: &str) -> gtk::Box {
    let row = gtk::Box::new(Horizontal, 6);
    let (symbol, color) = match status {
        "Deleted" | "D" | "Missing" => ("D", "deleted"),
        "New" | "Untracked" | "?" => ("+", "new"),
        "Added" | "A" => ("A", "added"),
        "Renamed" | "R" => ("R", "added"),
        "Conflict" | "Conflicted" | "U" => ("!", "deleted"),
        "dir" => ("▸", "folder"),
        _ => ("M", "modified"),
    };
    let badge = styled(symbol, color);
    badge.add_css_class("badge");
    badge.set_xalign(0.5);
    row.append(&badge);
    row.append(&gtk::Image::from_icon_name(if status == "dir" {
        "folder-symbolic"
    }
    else {
        "text-x-generic-symbolic"
    }));
    let name = label(path);
    name.set_hexpand(true);
    name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    row.append(&name);
    row.set_tooltip_text(Some(&format!("{status}   {path}")));
    row
}

pub(super) fn bind_commit_ranges(list: &gtk::ListBox, changed: glib::SignalHandlerId) {
    use gtk::gdk::ModifierType;

    let anchor = glib::WeakRef::<gtk::ListBoxRow>::new();
    let gesture = gtk::GestureClick::new();
    gesture.set_button(1);
    gesture.set_propagation_phase(gtk::PropagationPhase::Capture);
    gesture.connect_pressed(move |gesture, _, _, y| {
        let Some(list) = gesture.widget().and_downcast::<gtk::ListBox>() else {
            return;
        };
        let Some(row) = list.row_at_y(y as i32) else {
            return;
        };
        let modifiers = gesture.current_event_state();
        if !modifiers.contains(ModifierType::SHIFT_MASK) {
            anchor.set(Some(&row));
            return;
        }
        let Some(start) = anchor.upgrade().filter(|row| row.index() >= 0) else {
            return;
        };
        gesture.set_state(gtk::EventSequenceState::Claimed);
        // Notify the inspector once, after the complete range is selected.
        list.block_signal(&changed);
        if !modifiers.contains(ModifierType::CONTROL_MASK) {
            list.unselect_all();
        }
        for index in start.index().min(row.index())..=start.index().max(row.index()) {
            list.select_row(list.row_at_index(index).as_ref());
        }
        row.grab_focus();
        list.unblock_signal(&changed);
        list.emit_by_name::<()>("selected-rows-changed", &[]);
    });
    list.add_controller(gesture);
}

pub(super) fn revision_row(log: Arc<History>, index: usize) -> gtk::Box {
    let row = gtk::Box::new(Horizontal, 7);
    let revision = &log.revisions[index];
    let graph = gtk::DrawingArea::new();
    let data = log.clone();
    let lanes = revision.graph.edges.iter().fold(revision.graph.lane, |max, (from, to, _)| max.max(*from).max(*to));
    graph.set_content_width(17 + 11 * lanes.min(18) as i32);
    graph.set_content_height(23);
    graph.set_draw_func(move |_, ctx, _, height| {
        let graph = &data.revisions[index].graph;
        let middle = height as f64 / 2.;
        let x = |lane: usize| 7. + 11. * lane as f64;
        let color = |index: usize| {
            let colors = [
                (0.82, 0.67, 0.57),
                (0.41, 0.72, 0.99),
                (0.56, 0.84, 0.64),
                (0.92, 0.56, 0.65),
                (0.78, 0.62, 0.95),
                (0.99, 0.81, 0.42),
            ];
            let (r, g, b) = colors[index % colors.len()];
            ctx.set_source_rgb(r, g, b);
        };
        ctx.set_line_width(1.6);
        for &(from, to, tint) in &graph.edges {
            color(tint);
            ctx.move_to(x(from), if from == graph.lane { middle } else { 0. });
            ctx.line_to(x(from), middle);
            ctx.curve_to(x(from), middle + 5., x(to), middle + 5., x(to), height as f64);
            let _ = ctx.stroke();
        }
        color(graph.color);
        if graph.incoming {
            ctx.move_to(x(graph.lane), 0.);
            ctx.line_to(x(graph.lane), middle);
            let _ = ctx.stroke();
        }
        if data.revisions[index].head {
            ctx.set_line_width(2.4);
            ctx.arc(x(graph.lane), middle, 4.8, 0., std::f64::consts::TAU);
            let _ = ctx.stroke();
        }
        else {
            ctx.arc(x(graph.lane), middle, 3.2, 0., std::f64::consts::TAU);
            let _ = ctx.fill();
        }
    });
    row.append(&graph);
    if let Some(mark) = log.bisect.as_ref().and_then(|state| state.mark_of(&revision.id)) {
        row.append(&styled(&format!("{mark:?}"), "refs"));
    }
    for reference in &revision.labels {
        let chip = styled(&reference.text(), "refs");
        if let Some((_, class)) = REFERENCE_LABEL_CLASSES.iter().find(|(kind, _)| *kind == reference.kind) {
            chip.add_css_class(class);
        }
        chip.set_max_width_chars(24);
        chip.set_ellipsize(gtk::pango::EllipsizeMode::End);
        row.append(&chip);
    }
    let subject = label(&revision.subject);
    if revision.head {
        subject.add_css_class("current");
    }
    subject.set_hexpand(true);
    row.append(&subject);
    for (text, width) in [
        (&revision.author[..], 130),
        (&revision.id[..revision.id.len().min(8)], 76),
        (revision.date.get(..16).unwrap_or(&revision.date), 134),
    ] {
        let field = styled(text, "meta");
        field.set_size_request(width, -1);
        field.set_width_chars(1);
        field.set_max_width_chars(1);
        row.append(&field);
    }
    row.set_tooltip_text(Some(&revision.subject));
    row
}

#[derive(PartialEq, Eq)]
pub struct FormattedDiff {
    pub(crate) media: Option<Arc<crate::vcs::media::Preview>>,
    text: String,
    pub(crate) hunks: Option<diff::Hunks>,
    conflicts: Vec<conflicts::ConflictBlock>,
    unified: Vec<(String, LineKind, std::ops::Range<usize>)>,
    split: SplitDiff,
    tree: bool,
}

impl FormattedDiff {
    pub fn historical(text: &str, tree: bool) -> Self {
        let text = text.replace('\0', "�");
        let split = if tree { SplitDiff::default() } else { SplitDiff::parse(&text) };
        let unified = text
            .split_inclusive('\n')
            .zip(split.changed_in_patch(text.lines().count()))
            .map(|(line, changed)| {
                let kind = if tree {
                    LineKind::Context
                }
                else if line.starts_with("@@") {
                    LineKind::Hunk
                }
                else if line.starts_with('+') {
                    LineKind::Added
                }
                else if line.starts_with('-') {
                    LineKind::Removed
                }
                else {
                    LineKind::Context
                };
                (line.to_owned(), kind, changed)
            })
            .collect();
        Self {
            media: None,
            hunks: None,
            conflicts: Vec::new(),
            unified,
            split,
            tree,
            text,
        }
    }
}

struct ImageBytes(Arc<crate::vcs::media::Preview>, usize);

impl AsRef<[u8]> for ImageBytes {
    fn as_ref(&self) -> &[u8] {
        &self.0.pictures.as_ref().unwrap()[self.1].pixels
    }
}

pub(super) struct Preview {
    content: gtk::Button,
    images: gtk::DrawingArea,
    divider: Cell<f64>,
    pub root: gtk::Box,
    pub title: gtk::Label,
    toggle: gtk::Button,
    actions: gtk::Box,
    conflict_position: gtk::Label,
    conflict_previous: gtk::Button,
    conflict_next: gtk::Button,
    conflict_marks: gtk::DrawingArea,
    conflict_cursor: Cell<Option<usize>>,
    owner: RefCell<std::rc::Weak<Pane>>,
    hovered: Cell<Option<(usize, usize)>>,
    stack: gtk::Stack,
    views: [gtk::TextView; 3],
    pub(super) buffers: [gtk::TextBuffer; 3],
    generation: Cell<u64>,
    side_by_side: Cell<bool>,
    data: RefCell<Option<Arc<FormattedDiff>>>,
    pub(super) outdated: Cell<bool>,
}

impl Preview {
    pub fn new(side_by_side: bool) -> Rc<Self> {
        let root = gtk::Box::new(Vertical, 0);
        let heading = gtk::Box::new(Horizontal, 4);
        heading.add_css_class("heading");
        let title = label("Diff");
        title.set_hexpand(true);
        title.set_xalign(0.5);
        let toggle = gtk::Button::new();
        heading.append(&title);
        let actions = gtk::Box::new(Horizontal, 3);
        heading.append(&actions);
        let conflict_position = label("");
        let conflict_previous = gtk::Button::from_icon_name("go-up-symbolic");
        conflict_previous.set_tooltip_text(Some("Previous conflict (Shift+F7)"));
        conflict_previous.update_property(&[gtk::accessible::Property::Label("Previous conflict")]);
        let conflict_next = gtk::Button::from_icon_name("go-down-symbolic");
        conflict_next.set_tooltip_text(Some("Next conflict (F7)"));
        conflict_next.update_property(&[gtk::accessible::Property::Label("Next conflict")]);
        for widget in [conflict_position.upcast_ref::<gtk::Widget>(), conflict_previous.upcast_ref(), conflict_next.upcast_ref()] {
            widget.set_visible(false);
            heading.append(widget);
        }
        let content = gtk::Button::new();
        heading.append(&content);
        heading.append(&toggle);
        root.append(&heading);
        let stack = gtk::Stack::new();
        let views: [gtk::TextView; 3] = std::array::from_fn(|_| {
            gtk::TextView::builder().monospace(true).editable(false).left_margin(6).top_margin(5).build()
        });
        // At fractional scales GTK can lose the top stroke of glyphs like 5 and 7.
        if let Ok(mut options) = gtk::cairo::FontOptions::new() {
            options.set_hint_style(gtk::cairo::HintStyle::Full);
            for view in &views {
                view.set_font_options(Some(&options));
            }
        }
        let buffers = std::array::from_fn(|index| {
            let buffer = views[index].buffer();
            for (name, bg, fg) in [
                ("added", "#293f38", "#b9edc3"),
                ("removed", "#482e36", "#ffb5b4"),
                ("hunk", "#202634", "#bfb4ae"),
                ("padding", "#171d2a", "#929099"),
                ("conflict-bar", "#9c7f6f", "#0e1420"),
                ("conflict-end", "#9c7f6f", "#9c7f6f"),
            ] {
                buffer.create_tag(Some(name), &[("paragraph-background", &bg), ("foreground", &fg)]);
            }
            for name in ["added-words", "removed-words"] {
                buffer.create_tag(Some(name), &[]);
            }
            if let Some(tag) = buffer.tag_table().lookup("conflict-bar") {
                tag.set_weight(700);
                tag.set_family(Some("Sans"));
            }
            if let Some(tag) = buffer.tag_table().lookup("conflict-end") {
                tag.set_scale(0.25);
            }
            buffer
        });
        let conflict_marks = gtk::DrawingArea::builder().width_request(6).halign(gtk::Align::End).can_target(false).visible(false).build();
        let unified = gtk::Overlay::new();
        unified.set_child(Some(&scroll(&views[0])));
        unified.add_overlay(&conflict_marks);
        stack.add_named(&unified, Some("unified"));
        let left = scroll(&views[1]);
        let right = scroll(&views[2]);
        left.set_vadjustment(Some(&right.vadjustment()));
        let sides = gtk::Paned::new(Horizontal);
        sides.set_start_child(Some(&left));
        sides.set_end_child(Some(&right));
        stack.add_named(&sides, Some("split"));
        let images = gtk::DrawingArea::builder().accessible_role(gtk::AccessibleRole::Img).hexpand(true).vexpand(true).build();
        stack.add_named(&images, Some("images"));
        root.append(&stack);
        let preview = Rc::new(Self {
            images,
            content,
            divider: Cell::new(0.5),
            root,
            title,
            toggle,
            actions,
            conflict_position,
            conflict_previous,
            conflict_next,
            conflict_marks,
            conflict_cursor: Cell::new(None),
            owner: RefCell::default(),
            hovered: Cell::new(None),
            stack,
            buffers,
            views,
            generation: Cell::new(0),
            side_by_side: Cell::new(side_by_side),
            data: RefCell::default(),
            outdated: Cell::new(false),
        });
        let weak = Rc::downgrade(&preview);
        preview.images.set_draw_func(move |_, context, width, height| {
            let Some(preview) = weak.upgrade() else {
                return;
            };
            let data = preview.data.borrow();
            let Some(media) = data.as_ref().and_then(|document| document.media.as_ref()) else {
                return;
            };
            let Some(pictures) = &media.pictures else {
                return;
            };
            let split = preview.side_by_side.get();
            let divider = if split { width / 2 } else { (width as f64 * preview.divider.get()) as i32 };
            for (index, picture) in pictures.iter().enumerate() {
                let (left, right) = if index == 0 { (0, divider) } else { (divider, width) };
                let (x, y, w, h) = if split {
                    picture.fit(left, right - left, height)
                }
                else {
                    picture.fit(0, width, height)
                };
                if w <= 0 || h <= 0 {
                    continue;
                }
                let bytes = glib::Bytes::from_owned(ImageBytes(media.clone(), index));
                let bitmap = gtk::gdk_pixbuf::Pixbuf::from_bytes(&bytes, gtk::gdk_pixbuf::Colorspace::Rgb, true, 8,
                    picture.width, picture.height, picture.width * 4);
                let _ = context.save();
                context.rectangle(left as f64, 0.0, (right - left) as f64, height as f64);
                context.clip();
                context.translate(x as f64, y as f64);
                context.scale(w as f64 / picture.width as f64, h as f64 / picture.height as f64);
                context.set_source_pixbuf(&bitmap, 0.0, 0.0);
                let _ = context.paint();
                let _ = context.restore();
            }
            context.set_source_rgb(0.6, 0.6, 0.6);
            context.rectangle(divider as f64 - 1.0, 0.0, 2.0, height as f64);
            let _ = context.fill();
            context.set_font_size(12.0);
            for (index, caption) in media.captions.iter().enumerate().filter(|(_, caption)| !caption.is_empty()) {
                let Ok(extents) = context.text_extents(caption) else {
                    continue;
                };
                let box_width = extents.x_advance() + 16.0;
                let left = match (index, split) {
                    (0, _) => 0.0,
                    (_, true) => divider as f64 + 1.0,
                    (_, false) => width as f64 - box_width,
                };
                context.set_source_rgba(0.1, 0.1, 0.1, 0.8);
                context.rectangle(left, 0.0, box_width, 22.0);
                let _ = context.fill();
                context.set_source_rgb(0.95, 0.95, 0.95);
                context.move_to(left + 8.0, 15.0);
                let _ = context.show_text(caption);
            }
        });
        let drag = gtk::GestureDrag::new();
        let weak = Rc::downgrade(&preview);
        drag.connect_drag_update(move |gesture, offset, _| {
            if let (Some(preview), Some((start, _))) = (weak.upgrade(), gesture.start_point()) {
                preview.divider.set(((start + offset) / preview.images.width().max(1) as f64).clamp(0.0, 1.0));
                preview.images.queue_draw();
            }
        });
        preview.images.add_controller(drag);
        for (button, forward) in [(&preview.conflict_previous, false), (&preview.conflict_next, true)] {
            let weak = Rc::downgrade(&preview);
            button.connect_clicked(move |_| {
                if let Some(preview) = weak.upgrade() {
                    preview.step_conflict(forward);
                }
            });
        }
        let weak = Rc::downgrade(&preview);
        preview.conflict_marks.set_draw_func(move |area, context, width, height| {
            let Some(preview) = weak.upgrade() else {
                return;
            };
            let data = preview.data.borrow();
            let Some(document) = data.as_ref() else {
                return;
            };
            let _ = area;
            for (index, (start, end)) in conflicts::overview_marks(&document.conflicts, document.unified.len()).enumerate() {
                let (red, green, blue) = if preview.conflict_cursor.get() == Some(index) { (0.80, 0.66, 0.57) } else { (0.55, 0.45, 0.40) };
                context.set_source_rgb(red, green, blue);
                let top = start * height as f64;
                context.rectangle(0.0, top, width as f64, (end * height as f64 - top).max(3.0));
                let _ = context.fill();
            }
        });
        let weak = Rc::downgrade(&preview);
        preview.toggle.connect_clicked(move |_| {
            if let Some(preview) = weak.upgrade() {
                preview.side_by_side.set(!preview.side_by_side.get());
                preview.paint();
            }
        });
        preview.paint();
        preview
    }

    pub fn show(self: &Rc<Self>, data: Option<Arc<FormattedDiff>>) {
        let count = data.as_ref().map_or(0, |document| document.conflicts.len());
        let same_file = self.data.borrow().as_ref().zip(data.as_ref()).is_some_and(|(old, new)| !old.conflicts.is_empty() && !new.conflicts.is_empty());
        self.conflict_cursor.set(match self.conflict_cursor.get() {
            Some(index) if same_file && count > 0 => Some(index.min(count - 1)),
            _ => (count > 0).then_some(0),
        });
        self.data.replace(data);
        self.paint();
    }

    pub(super) fn has_conflicts(&self) -> bool {
        self.data.borrow().as_ref().is_some_and(|document| !document.conflicts.is_empty())
    }

    pub(super) fn step_conflict(self: &Rc<Self>, forward: bool) {
        let count = self.data.borrow().as_ref().map_or(0, |document| document.conflicts.len());
        self.conflict_cursor.set(conflicts::step(self.conflict_cursor.get(), count, forward));
        self.show_conflict_position();
        self.scroll_to_conflict();
    }

    fn show_conflict_position(&self) {
        let count = self.data.borrow().as_ref().map_or(0, |document| document.conflicts.len());
        let unified = !self.side_by_side.get() || count > 0;
        let visible = count > 0 && unified;
        self.conflict_position.set_text(&conflicts::position_text(self.conflict_cursor.get(), count));
        for widget in [self.conflict_position.upcast_ref::<gtk::Widget>(), self.conflict_previous.upcast_ref(), self.conflict_next.upcast_ref(), self.conflict_marks.upcast_ref()] {
            widget.set_visible(visible);
        }
        self.conflict_marks.queue_draw();
    }

    fn scroll_to_conflict(self: &Rc<Self>) {
        let Some(data) = self.data.borrow().clone() else {
            return;
        };
        let Some(block) = self.conflict_cursor.get().and_then(|index| data.conflicts.get(index)) else {
            return;
        };
        if let Some(mut iter) = self.buffers[0].iter_at_line(block.start as i32) {
            self.views[0].scroll_to_iter(&mut iter, 0.0, true, 0.0, 0.15);
        }
        self.clear_actions();
        if let Some(pane) = self.owner.borrow().upgrade() {
            self.show_actions(&pane, 0, block.start);
        }
    }

    fn paint(self: &Rc<Self>) {
        self.clear_actions();
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        for buffer in &self.buffers {
            buffer.set_text("");
        }
        let tree = self.data.borrow().as_ref().is_some_and(|data| data.tree);
        let conflicted = self.has_conflicts();
        let split = self.side_by_side.get() && !tree && !conflicted;
        self.show_conflict_position();
        let preview = self.data.borrow().as_ref().and_then(|document| document.media.clone());
        let action = preview.as_ref().and_then(|item| item.button());
        self.content.set_visible(action.is_some());
        if let Some(label) = action {
            self.content.set_label(label);
        }
        self.toggle.set_visible(!tree && !conflicted);
        if let Some(media) = preview.filter(|item| item.pictures.is_some()) {
            self.images.update_property(&[gtk::accessible::Property::Label(&media.captions.join("\n"))]);
            self.toggle.set_label(if split { "Wipe" } else { "Side by side" });
            self.stack.set_visible_child_name("images");
            self.images.queue_draw();
            return;
        }
        self.toggle.set_label(if split { "Unified" } else { "Side by side" });
        self.stack.set_visible_child_name(if split { "split" } else { "unified" });
        let Some(data) = self.data.borrow().clone() else {
            return;
        };
        let preview = self.clone();
        let mut index = 0;
        glib::idle_add_local(move || {
            if preview.generation.get() != generation {
                return glib::ControlFlow::Break;
            }
            let end = if split { data.split.rows.len() } else { data.unified.len() };
            let conflict_line = |line: usize| -> Option<(&str, &str)> {
                let block = data.conflicts.iter().find(|block| block.lines().contains(&line))?;
                match block.title_of_line(line) {
                    Some(title) => Some(("conflict-bar", title)),
                    None if line == block.end => Some(("conflict-end", "")),
                    None => None,
                }
            };
            let append = |buffer: &gtk::TextBuffer, text: &str, kind: LineKind, changed: std::ops::Range<usize>| {
                let line_start = buffer.char_count();
                let tag = match kind {
                    LineKind::Added => "added",
                    LineKind::Removed => "removed",
                    LineKind::Hunk => "hunk",
                    LineKind::Padding => "padding",
                    LineKind::Context => {
                        buffer.insert(&mut buffer.end_iter(), text);
                        return;
                    }
                };
                buffer.insert_with_tags_by_name(&mut buffer.end_iter(), text, &[tag]);
                if !changed.is_empty() {
                    let [start, end] = [changed.start, changed.end]
                        .map(|position| buffer.iter_at_offset(line_start + text[..position].chars().count() as i32));
                    buffer.apply_tag_by_name(&format!("{tag}-words"), &start, &end);
                }
            };
            for _ in 0..64 {
                if index == end {
                    if !data.conflicts.is_empty() {
                        preview.scroll_to_conflict();
                    }
                    return glib::ControlFlow::Break;
                }
                if split {
                    for (side, line) in data.split.rows[index].iter().enumerate() {
                        let number = line.number.map(|n| n.to_string()).unwrap_or_default();
                        let sign = match line.kind {
                            LineKind::Added => "+",
                            LineKind::Removed => "-",
                            _ => " ",
                        };
                        let margin = format!("{number:>5}  {sign}");
                        let changed = line.changed.start + margin.len()..line.changed.end + margin.len();
                        append(&preview.buffers[side + 1], &format!("{margin}{}\n", line.text), line.kind, changed);
                    }
                }
                else if let Some((tag, title)) = conflict_line(index) {
                    let buffer = &preview.buffers[0];
                    buffer.insert_with_tags_by_name(&mut buffer.end_iter(), &format!(" {title}\n"), &[tag]);
                }
                else {
                    let (text, kind, changed) = &data.unified[index];
                    append(&preview.buffers[0], text, *kind, changed.clone());
                }
                index += 1;
            }
            glib::ControlFlow::Continue
        });
    }
}

impl FormattedDiff {
    pub fn new(text: &str) -> Self {
        let mut data = Self::historical(text, false);
        data.hunks = diff::Hunks::parse(text);
        data
    }
    pub fn conflict(text: &str, blocks: Vec<conflicts::ConflictBlock>) -> Self {
        let mut data = Self::historical(text, true);
        data.conflicts = blocks;
        for ((_, kind, _), role) in
            data.unified.iter_mut().zip(conflicts::line_roles(text.lines().count(), &data.conflicts))
        {
            use conflicts::LineRole::*;
            *kind = match role {
                Marker => LineKind::Hunk,
                Ours => LineKind::Added,
                Theirs => LineKind::Removed,
                Base => LineKind::Padding,
                Plain => LineKind::Context,
            };
        }
        data
    }
    fn source(&self, side: usize, line: usize) -> Option<usize> {
        if side == 0 {
            Some(line)
        }
        else {
            self.split.rows.get(line)?[side - 1].source
        }
    }
}
impl Preview {
    pub(super) fn clear_actions(&self) {
        self.hovered.set(None);
        clear(&self.actions);
    }

    fn show_actions(&self, pane: &Rc<Pane>, side: usize, line: usize) {
        let Some(data) = self.data.borrow().clone() else {
            return;
        };
        let in_block = data.conflicts.iter().any(|block| block.lines().contains(&line));
        let current = self.conflict_cursor.get().and_then(|index| data.conflicts.get(index)).map(|block| block.start);
        let line = if in_block { line } else { current.unwrap_or(line) };
        self.file_actions(pane, &self.actions, side, line, &data);
    }

    pub(super) fn document(&self) -> Option<Arc<FormattedDiff>> {
        self.data.borrow().clone()
    }

    pub(super) fn current(&self, source: &Arc<FormattedDiff>) -> bool {
        !self.outdated.get() && self.data.borrow().as_ref().is_some_and(|current| Arc::ptr_eq(current, source))
    }

    fn file_actions(&self, pane: &Rc<Pane>, menu: &gtk::Box, side: usize, line: usize, data: &Arc<FormattedDiff>) {
        let compact = menu == &self.actions;
        let selected = self.buffers[side].selection_bounds();
        if pane.busy.get() || self.outdated.get() || pane.all_selected.get().is_some() || pane.selection.borrow().len() > 1 {
            return;
        }
        let Some(change) = pane.selected.borrow().clone() else {
            return;
        };
        if let Some(index) = data.conflicts.iter().position(|block| block.lines().contains(&line)) {
            use conflicts::Pick::*;
            for (pick, name) in conflicts::PICKS {
                let name = match (compact, pick) {
                    (true, OursThenTheirs) => "Take Both",
                    (true, TheirsThenOurs) => continue,
                    _ => name,
                };
                let shown = data.clone();
                let file = change.path.clone();
                let target = Rc::downgrade(pane);
                item(menu, name, move || {
                    let Some(target) = target.upgrade().filter(|pane| pane.preview.current(&shown)) else {
                        return;
                    };
                    let shown = shown.clone();
                    let file = file.clone();
                    target.job(Action::Resolve(crate::vcs::Resolution::Resolved), move |repository, _, _| {
                        conflicts::resolve_file(repository, &file, &shown.text, index, pick)
                    });
                });
            }
        }
        let Some(hunks) = &data.hunks else { return };
        let lines = selected.and_then(|(start, end)| {
            let first = start.line() as usize;
            let last = (end.line() as usize).saturating_sub(usize::from(end.line_offset() == 0));
            if !(first..=last).contains(&line) {
                return None;
            }
            let start = (first..=last).find_map(|line| data.source(side, line))?;
            let end = (first..=last).rev().find_map(|line| data.source(side, line))?;
            Some(start..end + 1)
        });
        let scope = if lines.is_some() { "Selected Lines" } else { "Block" };
        let Some(lines) =
            lines.or_else(|| hunks.block_at(data.source(side, line)?)).filter(|range| hunks.has_changes(range))
        else {
            return;
        };
        let actions = commands::patch_actions(pane.repository.kind, Some(change.area));
        for action in actions.into_iter().flatten() {
            let name = match action {
                Action::Stage if compact => "Stage".into(),
                Action::Unstage if compact => "Unstage".into(),
                _ if compact => "Discard…".into(),
                Action::Stage => format!("Stage {scope}"),
                Action::Unstage => format!("Unstage {scope}"),
                _ => format!("Discard {scope}…"),
            };
            let target = Rc::downgrade(pane);
            let source = data.clone();
            let range = lines.clone();
            item(menu, &name, move || {
                let Some(target) = target.upgrade().filter(|pane| pane.preview.current(&source)) else {
                    return;
                };
                let source = source.clone();
                let range = range.clone();
                let pane = target.clone();
                let apply = move || {
                    pane.job(action, move |repo, keys, temporary| {
                        let patch = source
                            .hunks
                            .as_ref()
                            .and_then(|hunks| hunks.partial(range, action != Action::Stage))
                            .ok_or("Select changed lines first.")?;
                        repo.kind.provider().apply_patch(repo, keys, action, patch.as_bytes(), temporary)
                    })
                };
                if matches!(action, Action::Revert | Action::Discard) {
                    target.confirm("Discard these changes? This cannot be undone.", "Discard", apply);
                }
                else {
                    apply();
                }
            });
        }
    }

    fn bind_hover(self: &Rc<Self>, pane: &Rc<Pane>, side: usize) {
        let motion = gtk::EventControllerMotion::new();
        let owner = Rc::downgrade(pane);
        motion.connect_motion(move |controller, x, y| {
            let Some(pane) = owner.upgrade() else { return };
            let preview = &pane.preview;
            let Some(view) = controller.widget().and_downcast::<gtk::TextView>() else {
                return;
            };
            let (x, y) = view.window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
            let Some(iter) = view.iter_at_location(x, y) else { return };
            let line = iter.line() as usize;
            if preview.hovered.get() == Some((side, line)) {
                return;
            }
            preview.clear_actions();
            preview.hovered.set(Some((side, line)));
            preview.show_actions(&pane, side, line);
        });
        self.views[side].add_controller(motion);
        let owner = Rc::downgrade(self);
        self.buffers[side].connect_cursor_position_notify(move |_| {
            if let Some(preview) = owner.upgrade() {
                preview.clear_actions();
                if let Some(pane) = preview.owner.borrow().upgrade() {
                    preview.show_actions(&pane, side, usize::MAX);
                }
            }
        });
    }

    pub(super) fn bind_context(self: &Rc<Self>, pane: &Rc<Pane>, blame: Option<&gtk::Dialog>) {
        self.owner.replace(Rc::downgrade(pane));
        let owner = Rc::downgrade(self);
        pane.bind(&self.content, move |pane| {
            let Some(preview) = owner.upgrade().and_then(|view| view.data.borrow().as_ref()?.media.clone()) else {
                return;
            };
            pane.job(preview.action(), move |repository, keys, _| preview.run(repository, keys));
        });
        for (side, view) in self.views.iter().enumerate() {
            if Rc::ptr_eq(self, &pane.preview) {
                self.bind_hover(pane, side);
            }
            let gesture = gtk::GestureClick::new();
            gesture.set_button(3);
            gesture.set_propagation_phase(gtk::PropagationPhase::Capture);
            let owner = Rc::downgrade(self);
            let weak = Rc::downgrade(pane);
            let dialog = blame.map(|dialog| dialog.downgrade());
            gesture.connect_pressed(move |gesture, _, x, y| {
                let (Some(preview), Some(pane), Some(view)) =
                    (owner.upgrade(), weak.upgrade(), gesture.widget().and_downcast::<gtk::TextView>())
                else {
                    return;
                };
                let Some(data) = preview.data.borrow().clone() else {
                    return;
                };
                let (bx, by) = view.window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
                let Some(iter) = view.iter_at_location(bx, by) else {
                    return;
                };
                let line = iter.line() as usize;
                gesture.set_state(gtk::EventSequenceState::Claimed);
                popup(view.upcast_ref(), x, y, |menu| {
                    let buffer = view.buffer();
                    let selected = buffer.selection_bounds();
                    for (name, as_diff) in [("Copy\tCtrl+C", false), ("Copy as Diff\tCtrl+Shift+C", true)] {
                        let target = preview.clone();
                        item(menu, name, move || target.copy_selected(side, as_diff))
                            .set_sensitive(selected.is_some() && (!as_diff || !data.tree));
                    }
                    item(menu, "Select All\tCtrl+A", move || {
                        buffer.select_range(&buffer.start_iter(), &buffer.end_iter())
                    });
                    if let Some(dialog) = dialog.as_ref().and_then(|dialog| dialog.upgrade()) {
                        if let Some(id) =
                            data.unified.get(line).and_then(|(text, ..)| crate::vcs::blame::commit_of_line(text))
                        {
                            let id = id.to_owned();
                            item(menu, &format!("Show Commit {id} in History"), move || {
                                dialog.response(gtk::ResponseType::Close);
                                pane.show_commit(&id);
                            });
                        }
                        return;
                    }
                    if Rc::ptr_eq(&preview, &pane.preview) {
                        preview.file_actions(&pane, menu, side, line, &data);
                    }
                });
            });
            view.add_controller(gesture);
            let keys = gtk::EventControllerKey::new();
            keys.set_propagation_phase(gtk::PropagationPhase::Capture);
            let owner = Rc::downgrade(self);
            keys.connect_key_pressed(move |_, key, _, state| {
                if matches!(key, gtk::gdk::Key::c | gtk::gdk::Key::C)
                    && state.contains(gtk::gdk::ModifierType::CONTROL_MASK)
                {
                    if let Some(preview) = owner.upgrade() {
                        preview.copy_selected(side, state.contains(gtk::gdk::ModifierType::SHIFT_MASK));
                    }
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            });
            view.add_controller(keys);
        }
    }

    fn copy_selected(&self, side: usize, as_diff: bool) {
        let Some(data) = self.data.borrow().clone() else {
            return;
        };
        let buffer = &self.buffers[side];
        let Some((start, end)) = buffer.selection_bounds() else {
            return;
        };
        if data.tree {
            copy(&buffer.text(&start, &end, false));
            return;
        }
        let first = start.line() as usize;
        let last = end.line() as usize + usize::from(end.line_offset() != 0);
        background(
            move || {
                let lines = (first..last).filter_map(|line| data.source(side, line));
                if side == 0 || as_diff {
                    let mut lines = lines;
                    let start = lines.next().ok_or("Select a line first.")?;
                    let end = lines.next_back().unwrap_or(start);
                    Ok(diff::copy_lines(&data.text, start..end + 1, !as_diff))
                }
                else {
                    Ok((first..last)
                        .filter_map(|line| data.split.rows.get(line).map(|row| &row[side - 1]))
                        .filter(|line| line.source.is_some())
                        .map(|line| line.text.as_str())
                        .collect::<Vec<_>>()
                        .join("\n"))
                }
            },
            |result| {
                if let Ok(text) = result {
                    copy(&text);
                }
            },
        );
    }
}

pub(super) fn copy_shortcut(widget: &impl IsA<gtk::Widget>, value: String) {
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(move |_, key, _, state| {
        if key == gtk::gdk::Key::c && state.contains(gtk::gdk::ModifierType::CONTROL_MASK) {
            copy(&value);
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    widget.add_controller(keys);
}

pub(super) fn folder_keys(widget: &impl IsA<gtk::Widget>, toggle: &gtk::Button, expanded: bool) {
    use gtk::gdk::Key;
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let button = toggle.downgrade();
    keys.connect_key_pressed(move |_, key, _, state| {
        if !state.is_empty() {
            return glib::Propagation::Proceed;
        }
        let toggle = match key {
            Key::Left => expanded,
            Key::Right => !expanded,
            Key::Return | Key::KP_Enter => true,
            _ => return glib::Propagation::Proceed,
        };
        if let Some(button) = button.upgrade().filter(|_| toggle) {
            button.emit_clicked();
        }
        glib::Propagation::Stop
    });
    widget.add_controller(keys);
}

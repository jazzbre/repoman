use super::*;

pub(super) fn tool(name: &str, icon: &str, clicked: impl Fn() + 'static) -> gtk::Button {
    let control = button(name, clicked);
    let column = gtk::Box::new(Vertical, 1);
    column.append(&gtk::Image::from_icon_name(icon));
    column.append(&gtk::Label::new(Some(name.trim_end_matches('…'))));
    control.set_child(Some(&column));
    control.add_css_class("tool");
    control.update_property(&[gtk::accessible::Property::Label(name)]);
    control
}

pub(super) fn styled(text: &str, class: &str) -> gtk::Label {
    let widget = label(text);
    widget.add_css_class(class);
    widget
}

pub(super) fn mark(button: &gtk::Button, active: bool) {
    if active {
        button.add_css_class("active");
    }
    else {
        button.remove_css_class("active");
    }
}

pub(super) fn context(widget: &gtk::Box, build: impl Fn(&gtk::Box) + 'static) {
    let gesture = gtk::GestureClick::new();
    gesture.set_button(3);
    gesture.connect_pressed(move |gesture, _, x, y| {
        let Some(widget) = gesture.widget() else {
            return;
        };
        let menu = gtk::Popover::new();
        let items = gtk::Box::new(Vertical, 1);
        build(&items);
        menu.set_child(Some(&items));
        menu.set_parent(&widget);
        menu.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        menu.set_has_arrow(false);
        menu.connect_closed(|menu| menu.unparent());
        menu.popup();
    });
    widget.add_controller(gesture);
}

pub(super) fn item(menu: &gtk::Box, name: &str, action: impl Fn() + 'static) {
    let entry = button(name, || {});
    entry.connect_clicked(move |entry| {
        if let Some(menu) = entry
            .ancestor(gtk::Popover::static_type())
            .and_downcast::<gtk::Popover>()
        {
            menu.popdown();
        }
        action();
    });
    menu.append(&entry);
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

pub(super) fn revision_row(log: Arc<History>, index: usize) -> gtk::Box {
    let row = gtk::Box::new(Horizontal, 7);
    let revision = &log.revisions[index];
    let graph = gtk::DrawingArea::new();
    let data = log.clone();
    let lanes = revision
        .graph
        .edges
        .iter()
        .fold(revision.graph.lane, |max, (from, to, _)| {
            max.max(*from).max(*to)
        });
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
            ctx.curve_to(
                x(from),
                middle + 5.,
                x(to),
                middle + 5.,
                x(to),
                height as f64,
            );
            let _ = ctx.stroke();
        }
        color(graph.color);
        if graph.incoming {
            ctx.move_to(x(graph.lane), 0.);
            ctx.line_to(x(graph.lane), middle);
            let _ = ctx.stroke();
        }
        ctx.arc(x(graph.lane), middle, 3.2, 0., std::f64::consts::TAU);
        let _ = ctx.fill();
    });
    row.append(&graph);
    if !revision.refs.is_empty() {
        let refs = styled(&revision.refs, "refs");
        refs.set_max_width_chars(24);
        row.append(&refs);
    }
    let subject = label(&revision.subject);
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

pub struct FormattedDiff {
    unified: Vec<(String, LineKind)>,
    split: SplitDiff,
    tree: bool,
}

impl FormattedDiff {
    pub fn historical(text: &str, tree: bool) -> Self {
        let text = text.replace('\0', "�");
        let unified = text
            .split_inclusive('\n')
            .map(|line| {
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
                (line.to_owned(), kind)
            })
            .collect();
        Self {
            unified,
            split: if tree {
                SplitDiff::default()
            }
            else {
                SplitDiff::parse(&text)
            },
            tree,
        }
    }
}

pub(super) struct Preview {
    pub root: gtk::Box,
    pub title: gtk::Label,
    toggle: gtk::Button,
    stack: gtk::Stack,
    pub(super) buffers: [gtk::TextBuffer; 3],
    generation: Cell<u64>,
    side_by_side: Cell<bool>,
    data: RefCell<Option<Arc<FormattedDiff>>>,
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
        heading.append(&toggle);
        root.append(&heading);
        let stack = gtk::Stack::new();
        let views: [gtk::TextView; 3] = std::array::from_fn(|_| {
            gtk::TextView::builder()
                .monospace(true)
                .editable(false)
                .left_margin(6)
                .top_margin(5)
                .build()
        });
        let buffers = std::array::from_fn(|index| {
            let buffer = views[index].buffer();
            for (name, bg, fg) in [
                ("added", "#293f38", "#b9edc3"),
                ("removed", "#482e36", "#ffb5b4"),
                ("hunk", "#202634", "#bfb4ae"),
                ("padding", "#171d2a", "#929099"),
            ] {
                buffer.create_tag(
                    Some(name),
                    &[("paragraph-background", &bg), ("foreground", &fg)],
                );
            }
            buffer
        });
        stack.add_named(&scroll(&views[0]), Some("unified"));
        let left = scroll(&views[1]);
        let right = scroll(&views[2]);
        left.set_vadjustment(Some(&right.vadjustment()));
        let sides = gtk::Paned::new(Horizontal);
        sides.set_start_child(Some(&left));
        sides.set_end_child(Some(&right));
        stack.add_named(&sides, Some("split"));
        root.append(&stack);
        let preview = Rc::new(Self {
            root,
            title,
            toggle,
            stack,
            buffers,
            generation: Cell::new(0),
            side_by_side: Cell::new(side_by_side),
            data: RefCell::default(),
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
        self.data.replace(data);
        self.paint();
    }

    fn paint(self: &Rc<Self>) {
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        for buffer in &self.buffers {
            buffer.set_text("");
        }
        let tree = self.data.borrow().as_ref().is_some_and(|data| data.tree);
        let split = self.side_by_side.get() && !tree;
        self.toggle.set_visible(!tree);
        self.toggle
            .set_label(if split { "Unified" } else { "Side by side" });
        self.stack
            .set_visible_child_name(if split { "split" } else { "unified" });
        let Some(data) = self.data.borrow().clone() else {
            return;
        };
        let preview = self.clone();
        let mut index = 0;
        glib::idle_add_local(move || {
            if preview.generation.get() != generation {
                return glib::ControlFlow::Break;
            }
            let end = if split {
                data.split.rows.len()
            }
            else {
                data.unified.len()
            };
            let append = |buffer: &gtk::TextBuffer, text: &str, kind: LineKind| {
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
            };
            for _ in 0..64 {
                if index == end {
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
                        append(
                            &preview.buffers[side + 1],
                            &format!("{number:>5}  {sign}{}\n", line.text),
                            line.kind,
                        );
                    }
                }
                else {
                    let (text, kind) = &data.unified[index];
                    append(&preview.buffers[0], text, *kind);
                }
                index += 1;
            }
            glib::ControlFlow::Continue
        });
    }
}

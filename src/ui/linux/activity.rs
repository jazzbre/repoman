use super::*;
use crate::ui::activity::{dots, starts, DELAY, FRAME_MS};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Indicators {
    pub tabs: Vec<Indicator>,
    pub stars: Vec<(gtk::Button, gtk::Label)>,
    pub workspaces: Vec<Indicator>,
    pub selector: Indicator,
}

#[derive(Default)]
pub(super) struct Indicator {
    spinner: gtk::DrawingArea,
    idle: Option<gtk::Label>,
    started: Rc<Cell<Option<Instant>>>,
}

impl Indicator {
    pub fn repository(caption: &gtk::Box, name: &str) -> Self {
        let dot = styled("●", "dot");
        dot.set_width_request(14);
        caption.append(&dot);
        let marker = Self { idle: Some(dot), ..Self::default() };
        marker.append(caption, &format!("Working in repository {name}"));
        marker
    }

    pub fn workspace(name: &str) -> (Self, gtk::Box) {
        let caption = gtk::Box::new(Horizontal, 6);
        let title = label(name);
        title.set_hexpand(true);
        caption.append(&title);
        let marker = Self::default();
        marker.append(&caption, &format!("Working in workspace {name}"));
        (marker, caption)
    }

    fn append(&self, caption: &gtk::Box, description: &str) {
        self.spinner.set_content_width(14);
        self.spinner.set_content_height(14);
        self.spinner.set_visible(false);
        self.spinner.set_accessible_role(gtk::AccessibleRole::Img);
        self.spinner.update_property(&[gtk::accessible::Property::Label(description)]);
        let started = self.started.clone();
        self.spinner.set_draw_func(move |area, context, width, height| {
            let Some(started) = started.get() else {
                return;
            };
            let Some(accent) = area.style_context().lookup_color("rm_accent") else {
                return;
            };
            context.translate(width as f64 / 2., height as f64 / 2.);
            for (dx, dy, fade) in dots(started.elapsed()) {
                context.set_source_rgba(accent.red().into(), accent.green().into(), accent.blue().into(), 1. - fade as f64 / 255.);
                context.arc((dx * 5.).round().into(), (dy * 5.).round().into(), 1.5, 0., std::f64::consts::TAU);
                let _ = context.fill();
            }
        });
        caption.append(&self.spinner);
    }

    fn update(&self, start: Option<Instant>) {
        if self.started.replace(start) == start {
            return;
        }
        let visible = start.is_some_and(|time| time.elapsed() >= DELAY);
        self.spinner.set_visible(visible);
        if let Some(dot) = &self.idle {
            dot.set_visible(!visible);
        }
        let Some(start) = start else {
            return;
        };
        let spinner = self.spinner.downgrade();
        let idle = self.idle.as_ref().map(gtk::Label::downgrade);
        let started = self.started.clone();
        glib::timeout_add_local(Duration::from_millis(FRAME_MS.into()), move || {
            let Some(spinner) = spinner.upgrade().filter(|_| started.get() == Some(start)) else {
                return glib::ControlFlow::Break;
            };
            if start.elapsed() >= DELAY {
                if let Some(dot) = idle.as_ref().and_then(glib::WeakRef::upgrade) {
                    dot.set_visible(false);
                }
                spinner.set_visible(true);
                spinner.queue_draw();
            }
            glib::ControlFlow::Continue
        });
    }
}

impl Desktop {
    fn check_next_repository(self: &Rc<Self>) {
        let settings = self.settings.borrow();
        let next = self.local_changes.borrow_mut().start_next_check(settings.workspace(), |repository| {
            self.panes.borrow().get(&repository.root).is_some_and(|pane| pane.working_since.get().is_some())
        });
        let Some(repository) = next else {
            return;
        };
        let keys = settings.effective_keys(&repository.root).to_owned();
        let progress = self.local_changes.borrow().progress().unwrap_or_default();
        let app = self.clone();
        self.activity.task(progress, move || repository.local_changes(&keys), move |result| {
            app.local_changes.borrow_mut().finish_check(result);
            app.update_indicators();
        });
    }

    pub(super) fn update_indicators(self: &Rc<Self>) {
        self.check_next_repository();
        let settings = self.settings.borrow();
        let panes = self.panes.borrow();
        let (repositories, workspaces) = starts(&settings, |repo| {
            panes.get(&repo.root).and_then(|pane| pane.working_since.get())
        });
        let markers = self.indicators.borrow();
        markers.selector.update(workspaces[settings.active_workspace]);
        for (marker, start) in markers.tabs.iter().zip(repositories).chain(markers.workspaces.iter().zip(workspaces)) {
            marker.update(start);
        }
        let modified_tabs = self.local_changes.borrow().modified_tabs(&settings);
        for ((tab, star), modified) in markers.stars.iter().zip(modified_tabs) {
            star.set_visible(modified);
            let description = if modified { "Has local changes" } else { "" };
            tab.update_property(&[gtk::accessible::Property::Description(description)]);
        }
    }
}

impl Pane {
    pub(super) fn task<T: Send + 'static>(
        self: &Rc<Self>,
        name: String,
        work: impl FnOnce() -> Outcome<T> + Send + 'static,
        done: impl FnOnce(Outcome<T>) + 'static,
    ) {
        self.pending_tasks.set(self.pending_tasks.get() + 1);
        if self.working_since.get().is_none() {
            self.working_since.set(Some(Instant::now()));
            let desktop = self.desktop.clone();
            glib::idle_add_local_once(move || {
                if let Some(app) = desktop.upgrade() {
                    app.update_indicators();
                }
            });
        }
        let pane = self.clone();
        self.activity.task(name, work, move |result| {
            done(result);
            pane.pending_tasks.set(pane.pending_tasks.get() - 1);
            if pane.pending_tasks.get() == 0 {
                pane.working_since.set(None);
                if let Some(app) = pane.desktop.upgrade() {
                    app.update_indicators();
                }
            }
        });
    }
}

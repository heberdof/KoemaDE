//! The Atualizações page over PackageKit, as [`koema_shell::updates::dbus::Source`] follows it: a
//! line that says how many updates there are and how big, with "Procurar agora"; "Atualizar tudo"
//! when there are some, and while one of them runs, what it is doing and how far it is; and the
//! list (name, new version, size: to look at, no choosing). Without the service the first line is
//! dimmed and says so. The calls allow the interactive authorization: someone who is not of `wheel`
//! is asked the password by the session's polkit agent (the Koema's own prompt).
//!
//! What the service says is shown as plain text, already cut by the model. PackageKit is started
//! by the bus when it is first asked, so the page asks when it is shown, not before.
//!
//! During a Suspensão das atualizações the page says so in the place of the line that updates, and
//! before an update starts the state is fetched, so that the click itself may find one out.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use koema_painel::atualizacoes;
use koema_shell::updates::{
    Activity, Outcome, Running, Update, absent_text, dbus::Source, error_text, header_text, held, held_text,
    outcome_text, running_text, searching_text, size_text,
    suspension::{self, Suspension},
    total_size, unknown_text,
};

use crate::{
    layout::{self, Group},
    network_view::{note, wrapped},
    service::{self, ServiceLine},
};

pub(crate) struct View {
    source: Source,
    /// "Procurar atualizações": the state of the system's updates, and the button that looks.
    state: ServiceLine,
    search: gtk::Button,
    result: gtk::Label,
    /// "Atualizar tudo", there while there are updates.
    update_line: ServiceLine,
    update: gtk::Button,
    /// The Suspensão das atualizações, in the place of that line while there is one.
    suspended: ServiceLine,
    /// The state of the suspension is being fetched, before an update starts.
    fetching: Cell<bool>,
    /// Why the update asked for last did not even start.
    not_started: RefCell<Option<String>>,
    /// What is running and how far, only while one of the buttons runs.
    progress: ServiceLine,
    bar: gtk::ProgressBar,
    /// The section of the list, and its card: a line for each update.
    list_section: gtk::Box,
    list: Group,
    /// The updates the lines show, so that they are only made again when the list changed.
    shown: RefCell<Option<Vec<Update>>>,
    /// The lines of the list, to take out when it changes.
    lines: RefCell<Vec<gtk::Box>>,
    /// Why there is no "Atualizar tudo", said on its line: the live session, or what `pacman.conf`
    /// holds back (PackageKit would upgrade it all the same).
    blocked: RefCell<Option<String>>,
    /// What the Fontes of the Loja do with each change of this section (`atualizacoes_fontes.rs`).
    changed: RefCell<Option<Box<dyn Fn()>>>,
}

/// Puts the sections on `column`, following PackageKit on `system_bus`; without one, it is absent.
pub fn attach(column: &gtk::Box, system_bus: Option<&gio::DBusConnection>, dir: &std::path::Path) {
    let view = Rc::new_cyclic(|weak: &std::rc::Weak<View>| {
        let weak = weak.clone();
        let source = Source::start(system_bus, move |_| {
            if let Some(view) = weak.upgrade() {
                view.show();
            }
        });
        source.set_kernel(crate::atualizacoes_doors::kernel());
        let (list_section, list) = layout::section(&gettext("Pacotes a atualizar"));
        View {
            source,
            state: ServiceLine::new(
                "view-refresh-symbolic",
                &gettext("Procurar atualizações"),
                &searching_text(),
            ),
            search: gtk::Button::with_label(&gettext("Procurar agora")),
            result: wrapped(),
            update_line: ServiceLine::new(
                "software-update-available-symbolic",
                &gettext("Atualizar tudo"),
                &gettext("Baixa e instala todas as atualizações da lista."),
            ),
            update: gtk::Button::with_label(&gettext("Atualizar tudo")),
            suspended: ServiceLine::new("dialog-information-symbolic", &suspension::title(), ""),
            fetching: Cell::default(),
            not_started: RefCell::default(),
            progress: ServiceLine::new("emblem-system-symbolic", &gettext("Andamento"), ""),
            bar: gtk::ProgressBar::new(),
            list_section,
            list,
            shown: RefCell::default(),
            lines: RefCell::default(),
            blocked: RefCell::default(),
            changed: RefCell::default(),
        }
    });
    view.build(column);
    view.show();
    // PackageKit is started by the first call: only a page that is looked at asks, and again
    // each time it is looked at
    let weak = Rc::downgrade(&view);
    column.connect_map(move |_| {
        if let Some(view) = weak.upgrade() {
            view.read_blocked();
            view.source.refresh();
        }
    });
    crate::atualizacoes_fontes::attach(column, &view, dir, system_bus);
    // a suspension that comes or ends while the page is open
    let weak = Rc::downgrade(&view);
    let follow = suspension::follow(&suspension::state_path(), move || {
        // what changes during a fetch is said when it ends, by the window
        if let Some(view) = weak.upgrade().filter(|view| !view.fetching.get()) {
            view.show();
        }
    });
    // the page lives as long as the window: its handlers hold it weakly
    column.connect_destroy(move |_| {
        let _ = (&view, &follow);
    });
}

/// What the Fontes of the Loja ask of the system's section, which is otherwise as it was.
impl View {
    /// The section's card, to put what comes after it.
    pub(crate) fn section(&self) -> Option<gtk::Widget> {
        self.list_section.prev_sibling()
    }

    pub(crate) fn on_change(&self, changed: Box<dyn Fn()>) {
        *self.changed.borrow_mut() = Some(changed);
    }

    /// Also does this when "Procurar agora" is pressed.
    pub(crate) fn on_search(&self, search: Box<dyn Fn()>) {
        self.search.connect_clicked(move |_| search());
    }

    /// With other Fontes on the page "Atualizar tudo" is theirs too, so this one says what it does.
    pub(crate) fn set_others(&self, others: bool) {
        let text = if others { gettext("Atualizar o sistema") } else { gettext("Atualizar tudo") };
        self.update_line.line.name.set_label(&text);
        self.update.set_label(&text);
    }

    /// There is something to update and nothing is in the way.
    pub(crate) fn can_update(&self) -> bool {
        let any = self.source.updates().is_some_and(|updates| !updates.is_empty());
        any && self.blocked.borrow().is_none() && !self.running() && !self.suspended()
    }

    pub(crate) fn suspended(&self) -> bool {
        suspension::in_force().is_some()
    }

    pub(crate) fn running(&self) -> bool {
        self.fetching.get() || self.source.running().is_some()
    }

    /// Starts the update, by fetching the state of the suspension first; whether it did.
    pub(crate) fn begin_update(self: &Rc<Self>) -> bool {
        if self.running() || self.source.updates().is_none_or(|updates| updates.is_empty()) {
            return false;
        }
        self.not_started.take();
        self.fetching.set(true);
        self.show();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            suspension::fetch().await;
            if let Some(view) = weak.upgrade() {
                view.fetched();
            }
        });
        true
    }

    /// How the update ended, once it did.
    pub(crate) fn result(&self) -> Option<Result<(), String>> {
        if let Some(why) = self.not_started.borrow().clone() {
            return Some(Err(why));
        }
        match self.source.outcome()? {
            Outcome::Updated { .. } => Some(Ok(())),
            Outcome::Failed(text) if stopped(&text) && self.suspended() => Some(Err(suspension::title())),
            Outcome::Failed(text) => Some(Err(text)),
        }
    }
}

/// Whether `text` is what a transaction that a hook of pacman stopped says: PackageKit has no reason
/// of its own for it, and only the state of the suspension tells.
fn stopped(text: &str) -> bool {
    text == error_text(0)
}

impl View {
    fn build(self: &Rc<Self>, column: &gtk::Box) {
        let (section, group) = layout::section(&gettext("Atualizações do sistema"));
        self.search.set_valign(gtk::Align::Center);
        self.search.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| {
                view.not_started.take();
                view.source.check_now();
            }
        ));
        self.state.line.end.append(&self.search);
        self.state.line.text.append(&self.result);
        group.append(self.state.root());

        self.update.add_css_class("suggested-action");
        self.update.set_valign(gtk::Align::Center);
        self.update.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| {
                view.begin_update();
            }
        ));
        self.update_line.line.end.append(&self.update);
        group.append(self.update_line.root());
        self.suspended.root().set_visible(false);
        group.append(self.suspended.root());

        self.bar.set_hexpand(true);
        self.bar
            .update_property(&[gtk::accessible::Property::Label(&gettext("Andamento"))]);
        self.progress.line.strip.append(&self.bar);
        self.progress.line.strip.set_visible(true);
        // under the name, not under the icon
        self.bar.set_margin_start(36);
        group.append(self.progress.root());
        self.progress.root().set_visible(false);
        column.append(&section);

        self.list_section.set_visible(false);
        column.append(&self.list_section);
    }

    /// What is in the way of updating now; a `pacman.conf` that cannot be read holds nothing.
    fn read_blocked(&self) {
        let blocked = if atualizacoes::live_session() {
            Some(atualizacoes::live_text())
        } else {
            let conf = std::fs::read_to_string(atualizacoes::pacman_conf()).unwrap_or_default();
            let held = held(&conf);
            (!held.is_empty()).then(|| held_text(&held))
        };
        self.blocked.replace(blocked);
        self.show();
    }

    /// The fetch ended, well or not: what counts is the state that is there now.
    fn fetched(self: &Rc<Self>) {
        self.fetching.set(false);
        if let Some(suspension) = suspension::in_force() {
            self.not_started.replace(Some(suspension::title()));
            // the window says it: the page does not say it over that
            self.suspended.root().set_visible(true);
            self.show();
            self.open_notice(&suspension);
            return;
        }
        self.source.update_all();
        if self.source.running().is_none() {
            self.not_started.replace(Some(atualizacoes::not_started_text()));
            self.show();
        }
    }

    /// The suspension in a window of its own, for the click that found it out.
    fn open_notice(&self, suspension: &Suspension) {
        let title = suspension::title();
        let said = suspension.paragraphs().join("\n\n");
        let window = gtk::Window::builder()
            .title(&title)
            .modal(true)
            .default_width(460)
            .accessible_role(gtk::AccessibleRole::AlertDialog)
            .build();
        window.set_transient_for(self.update.root().and_downcast::<gtk::Window>().as_ref());
        window.update_property(&[
            gtk::accessible::Property::Label(&title),
            gtk::accessible::Property::Description(&said),
        ]);
        window.add_css_class("koema-painel");
        let column = gtk::Box::new(gtk::Orientation::Vertical, 12);
        column.add_css_class("card");
        // the title is in the title bar
        let label = gtk::Label::builder()
            .label(&said)
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .max_width_chars(60)
            .build();
        label.add_css_class("card-description");
        column.append(&label);
        let close = gtk::Button::with_label(&gettext("Fechar"));
        close.set_halign(gtk::Align::End);
        close.connect_clicked(glib::clone!(
            #[weak]
            window,
            move |_| window.close()
        ));
        column.append(&close);
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            window,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key != gdk::Key::Escape {
                    return glib::Propagation::Proceed;
                }
                window.close();
                glib::Propagation::Stop
            }
        ));
        window.add_controller(keys);
        window.set_child(Some(&column));
        window.present();
        close.grab_focus();
    }

    /// The suspension on the page; said to a screen reader when it comes while the page is seen.
    fn show_suspension(&self, suspension: Option<&Suspension>) {
        let line = self.suspended.root();
        if let Some(suspension) = suspension {
            let said = suspension.paragraphs().join("\n\n");
            self.suspended.describe(&said);
            // the line above is there whenever the card is; this one's own row is hidden with it
            if !line.is_visible() && self.state.root().is_mapped() {
                let all = format!("{}\n{said}", suspension::title());
                koema_shell::accessibility::announce(line, &all);
            }
        }
        line.set_visible(suspension.is_some());
    }

    fn show(&self) {
        // nothing is said before the service was asked: "absent" is not known yet
        let ready = self.source.ready();
        let updates = self.source.updates();
        let suspension = suspension::in_force();
        let preparing = Running { activity: Activity::Preparing, percentage: None, package: None };
        let running = self.source.running().or(self.fetching.get().then_some(preparing));
        let any = updates.as_ref().is_some_and(|updates| !updates.is_empty());
        // PackageKit did not take the work of the click; it says nothing of the list
        let refused = any && self.not_started.borrow().as_ref() == Some(&atualizacoes::not_started_text());
        let outcome = match self.source.outcome() {
            Some(Outcome::Failed(text)) => Some(Outcome::Failed(text)),
            _ if refused => Some(Outcome::Failed(error_text(0))),
            outcome => outcome,
        };
        // the notice of the suspension is the reason, in the place of "it could not be done"; with
        // no update known, what failed was the reading of the list
        let outcome = outcome.filter(|outcome| {
            !matches!(outcome, Outcome::Failed(text) if any && suspension.is_some() && stopped(text))
        });
        let absent = ready && updates.is_none();
        self.state.describe(&match &updates {
            _ if absent => absent_text(),
            Some(updates) if updates.is_empty() && matches!(outcome, Some(Outcome::Failed(_))) => unknown_text(),
            Some(updates) => header_text(updates.len(), total_size(updates)),
            // the first answer can take a while: PackageKit is started by the bus when asked
            None => searching_text(),
        });
        self.state.unavailable(absent.then(absent_text).as_deref());
        self.search.set_sensitive(ready && !absent && running.is_none());

        let blocked = self.blocked.borrow();
        self.show_suspension(suspension.as_ref());
        self.update_line.root().set_visible(any && suspension.is_none());
        self.update_line.unavailable(blocked.as_deref().filter(|_| any));
        self.update.set_sensitive(running.is_none() && blocked.is_none());

        self.progress.root().set_visible(running.is_some());
        if let Some(running) = &running {
            self.progress.describe(&running_text(running));
            match running.percentage {
                Some(percentage) => self.bar.set_fraction(f64::from(percentage) / 100.0),
                None => self.bar.pulse(),
            }
        }
        note(&self.result, outcome.as_ref().map(outcome_text).as_deref());
        if matches!(outcome, Some(Outcome::Failed(_))) {
            self.result.add_css_class("error");
        } else {
            self.result.remove_css_class("error");
        }
        self.show_list(updates.filter(|_| !absent).unwrap_or_default());
        if let Some(changed) = self.changed.borrow().as_ref() {
            changed();
        }
        // the updates of that click are gone, and "Atualizar tudo" has read how it ended: a later one is another
        if !any {
            self.not_started.take();
        }
    }

    /// One line for each update: name, new version, size.
    fn show_list(&self, updates: Vec<Update>) {
        if self.shown.borrow().as_ref() == Some(&updates) {
            return;
        }
        for line in self.lines.borrow_mut().drain(..) {
            self.list.remove(&line);
        }
        self.list_section.set_visible(!updates.is_empty());
        for update in &updates {
            let line = service::item(Some("package-x-generic-symbolic"), &update.name, &update.version);
            line.name.set_ellipsize(gtk::pango::EllipsizeMode::End);
            if let Some(bytes) = update.size {
                let size = gtk::Label::builder()
                    .label(size_text(bytes))
                    .width_chars(8)
                    .xalign(1.0)
                    .build();
                size.add_css_class("card-description");
                line.end.append(&size);
            }
            self.list.append(&line.root);
            self.lines.borrow_mut().push(line.root);
        }
        self.shown.replace(Some(updates));
    }
}

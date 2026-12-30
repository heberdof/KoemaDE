//! The Fila in the window: its row at the bottom of the sidebar (only while there is something in
//! it), its page, the line each task has (the same one on the app's page), the badges of the lists
//! and the notification that says how a task ended when the window is closed.

use std::{cell::RefCell, rc::Rc};

use gettextrs::{gettext, ngettext};
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_loja::{
    install::Kind,
    queue::{Icon, Spec, State, Task},
    repo::{Request, run},
};
use koema_painel::layout;
use koema_shell::updates::suspension;

use crate::{
    icons::icon_of,
    loja::{Loja, Route},
    views::{column, scrolled, status, tag, text},
};

/// Opens the Painel on its page Atualizações, or brings it there if it is open.
pub fn open_updates() {
    let command = koema_shell::own_program::command(
        "koema-painel",
        &format!("--pagina {}", koema_shell::updates::notice::PAGE),
    );
    let launched = gio::AppInfo::create_from_commandline(&command, None, gio::AppInfoCreateFlags::NONE)
        .and_then(|info| info.launch(&[], None::<&gio::AppLaunchContext>));
    if let Err(error) = launched {
        eprintln!("koema-loja: {} {error}", gettext("não abriu o Painel de Configurações:"));
    }
}

/// The words of a task's state for the badges.
fn short(task: &Task) -> Option<String> {
    Some(match task.state() {
        State::Waiting => gettext("Na fila"),
        State::WaitingForUpdates(_) => gettext("Esperando as atualizações"),
        State::Asking(_) => gettext("Esperando você"),
        State::Running { percentage, .. } => {
            let what = match task.removing {
                true => gettext("Removendo"),
                false => gettext("Instalando"),
            };
            match percentage {
                Some(percentage) => format!("{what} {percentage}%"),
                None => what,
            }
        }
        State::Failed { .. } => gettext("Não deu certo"),
        State::Done(_) | State::Cancelled => return None,
    })
}

/// The title and the body of the notification of a task that ended, or that needs the person.
pub fn notice_of(task: &Task) -> Option<(String, String)> {
    let body = match task.state() {
        State::Done(text) => text,
        State::Failed { what, .. } => what,
        State::Cancelled => gettext("Foi cancelado."),
        State::WaitingForUpdates(count) => waiting_text(count),
        State::Asking(ask) => ask.text,
        _ => return None,
    };
    Some((task.title.clone(), body))
}

/// What a screen reader says of a task that ended or waits, with the window open: what its line says. A
/// question is not here: the keyboard goes to it.
pub fn spoken(task: &Task) -> Option<String> {
    let said = match task.state() {
        State::Done(text) => text,
        State::Failed { what, todo } => format!("{what} {todo}"),
        State::Cancelled => format!("{} {}", task.stayed(), cancelled_text()),
        State::WaitingForUpdates(count) => waiting_text(count),
        _ => return None,
    };
    Some(format!("{}. {}", task.title, said.trim()))
}

fn cancelled_text() -> String {
    gettext("Foi cancelado. Nada ficou pela metade.")
}

fn waiting_text(count: usize) -> String {
    // the page of the Painel could do nothing about them now
    if suspension::in_force().is_some() {
        return gettext(
            "As atualizações do sistema estão suspensas por enquanto, e este aplicativo precisa delas. O pedido fica guardado e \
             continua sozinho depois que elas forem liberadas e instaladas.",
        );
    }
    ngettext(
        "Há {} atualização do sistema esperando. A Loja não atualiza o sistema: abra Atualizações e termine por lá. \
         Este pedido continua sozinho depois.",
        "Há {} atualizações do sistema esperando. A Loja não atualiza o sistema: abra Atualizações e termine por lá. \
         Este pedido continua sozinho depois.",
        count as u32,
    )
    .replace("{}", &count.to_string())
}

impl Loja {
    /// Puts the installing or the removing of the package `name` in the Fila.
    pub fn request(self: &Rc<Self>, kind: Kind, name: &str, title: &str, icon: Icon, also: Vec<String>) {
        let installed_id = self.installed_name(name).map(|package| package.id);
        let names: std::collections::HashSet<String> = match &*self.packages.borrow() {
            crate::loja::Packages::Ready(map) => map.keys().cloned().collect(),
            _ => Default::default(),
        };
        let request = Request {
            kind,
            name: name.to_owned(),
            title: title.to_owned(),
            installed_id,
            installed: Rc::new(move |name| names.contains(name)),
            protection: self.protection.borrow().clone(),
            also,
            more: Vec::new(),
        };
        self.queue.add(Spec {
            title: title.to_owned(),
            icon,
            source: gettext("Repositórios"),
            key: name.to_owned(),
            removing: kind == Kind::Remove,
            from: koema_loja::queue::Origin::Repository,
            run: run(self.pk.clone(), request),
        });
    }

    // the badges of the lists -------------------------------------------------------------

    /// What a badge of `package` says now: the Fila's state, or that it is installed.
    fn mark_text(&self, package: &str) -> Option<String> {
        match self.queue.of(package).filter(|task| task.state().active()) {
            Some(task) => short(&task),
            // a Flatpak's key: Flatpak's own word, never the repositories'
            None if koema_loja::flatpak_source::is_key(package) => self.flatpak_has(&package["flatpak:".len()..]).then(|| gettext("Instalado")),
            None => match &*self.packages.borrow() {
                crate::loja::Packages::Ready(packages) if packages.contains_key(package) => Some(gettext("Instalado")),
                _ => None,
            },
        }
    }

    /// The badge of `package` for a row or a page: it follows the Fila while the page is shown.
    pub fn badge(&self, package: &str) -> gtk::Label {
        let label = tag("", &["card-badge", "accent"]);
        self.set_mark(&label, package);
        self.marks.borrow_mut().push((package.to_owned(), label.downgrade()));
        label
    }

    fn set_mark(&self, label: &gtk::Label, package: &str) {
        let said = self.mark_text(package);
        label.set_visible(said.is_some());
        label.set_label(&said.unwrap_or_default());
    }

    pub(crate) fn update_marks(&self) {
        let marks = std::mem::take(&mut *self.marks.borrow_mut());
        let alive: Vec<_> = marks
            .into_iter()
            .filter(|(package, weak)| match weak.upgrade() {
                Some(label) => {
                    self.set_mark(&label, package);
                    true
                }
                None => false,
            })
            .collect();
        self.marks.borrow_mut().extend(alive);
    }

    // the row of the sidebar -----------------------------------------------------------------

    /// "Fila", over Configurações, and only while there is something in it: with the count of what is
    /// still to do and, when something runs, how far it is.
    pub(crate) fn sync_queue_row(&self) {
        let tasks = self.queue.tasks();
        let present = self.queue_row.borrow().is_some();
        if tasks.is_empty() && present {
            if let Some(row) = self.bottom.row_at_index(0) {
                self.bottom.remove(&row);
            }
            self.bottom_routes.borrow_mut().remove(0);
            self.queue_row.borrow_mut().take();
            self.sync_nav();
            return;
        }
        if tasks.is_empty() {
            return;
        }
        if !present {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            row.append(&layout::icon("folder-download-symbolic"));
            let name = gtk::Label::new(Some(&gettext("Fila")));
            row.append(&name);
            let count = gtk::Label::builder().hexpand(true).xalign(1.0).build();
            count.add_css_class("card-description");
            row.append(&count);
            let holder = gtk::ListBoxRow::builder().child(&row).build();
            self.bottom.insert(&holder, 0);
            self.bottom_routes.borrow_mut().insert(0, Route::Queue);
            *self.queue_row.borrow_mut() = Some(count);
            self.set_narrow_labels();
            self.sync_nav();
        }
        let active = self.queue.active();
        let failed = tasks.iter().any(|task| matches!(task.state(), State::Failed { .. }));
        let said = match (active, self.queue.percentage()) {
            (0, _) if failed => gettext("não deu certo"),
            (0, _) => gettext("pronto"),
            (n, Some(percentage)) => format!("{n} · {percentage}%"),
            (n, None) => n.to_string(),
        };
        let count = self.queue_row.borrow().clone().expect("the row was made");
        count.set_label(&said);
        let words = match active {
            0 => gettext("Fila: nada a fazer, com {} no fim").replace("{}", &tasks.len().to_string()),
            n => ngettext("Fila: {} pedido para fazer", "Fila: {} pedidos para fazer", n as u32).replace("{}", &n.to_string()),
        };
        if let Some(row) = self.bottom.row_at_index(0) {
            row.update_property(&[gtk::accessible::Property::Label(&words)]);
            row.set_tooltip_text(Some(&words));
        }
    }

    // the page ---------------------------------------------------------------------------

    pub fn queue_page(self: &Rc<Self>) -> gtk::Widget {
        let tasks = self.queue.tasks();
        if tasks.is_empty() {
            return status(
                "folder-download-symbolic",
                &gettext("A fila está vazia"),
                &gettext("O que você mandar instalar ou remover aparece aqui, com o andamento de cada pedido."),
            );
        }
        let column = column();
        let active = self.queue.active();
        let about = match active {
            0 if tasks.iter().any(|task| matches!(task.state(), State::Failed { .. })) => gettext("Nem tudo deu certo."),
            0 => gettext("Tudo pronto."),
            n => ngettext("{} pedido para fazer", "{} pedidos para fazer", n as u32).replace("{}", &n.to_string()),
        };
        column.append(&layout::page_head(&gettext("Fila"), &about));
        let card = layout::Group::new();
        for task in &tasks {
            card.append(&self.task_line(task, false));
        }
        column.append(&card.root);
        if tasks.iter().any(|task| !task.state().active()) {
            let clear = gtk::Button::with_label(&gettext("Limpar os que terminaram"));
            clear.set_halign(gtk::Align::End);
            let queue = self.queue.clone();
            clear.connect_clicked(move |_| queue.dismiss_ended());
            column.append(&clear);
        }
        // a pedido that comes or goes changes the page; the progress of each is updated in place
        let shown: Vec<u64> = tasks.iter().map(|task| task.id).collect();
        let weak = Rc::downgrade(self);
        let marker = column.downgrade();
        self.watch_page(move || {
            let (Some(loja), Some(_)) = (weak.upgrade(), marker.upgrade()) else {
                return false;
            };
            let now: Vec<u64> = loja.queue.tasks().iter().map(|task| task.id).collect();
            if now != shown {
                let weak = Rc::downgrade(&loja);
                glib::idle_add_local_once(move || {
                    if let Some(loja) = weak.upgrade()
                        && *loja.route.borrow() == Route::Queue
                    {
                        loja.refresh();
                    }
                });
                return false;
            }
            true
        });
        scrolled(&column, crate::views::WIDE).upcast()
    }

    /// One task as a line: the icon, the title and its Fonte, what it says and does, and the buttons
    /// of its state. It follows the task while it is shown.
    pub fn task_line(self: &Rc<Self>, task: &Rc<Task>, wants_focus: bool) -> gtk::Widget {
        let line = layout::line(None, &task.title, "");
        if let Some(main) = line.root.first_child().and_downcast::<gtk::Box>() {
            main.prepend(&icon_of(&self.textures, task.icon.file.clone(), task.icon.name.as_deref(), 40));
        }
        // a long name is cut, never broken into pieces, and the Fonte stays a badge
        line.name.set_wrap(false);
        line.name.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let source = tag(&task.source, &["card-badge"]);
        source.set_wrap(false);
        source.set_valign(gtk::Align::Center);
        line.heading.append(&source);
        line.root.add_css_class("task-line");
        // the keyboard rests on the line after a button of it goes: a screen reader says which it is
        crate::actions::line_may_rest(&line);
        line.strip.set_visible(true);
        line.strip.set_spacing(6);
        // the buttons under the text, at the end: they never squeeze the title
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        buttons.set_halign(gtk::Align::End);
        line.root.append(&buttons);
        // what the work printed (the AUR's build): folded, for whoever wants to read it
        let log = gtk::Label::builder().xalign(0.0).selectable(true).wrap(true).wrap_mode(gtk::pango::WrapMode::Char).build();
        log.add_css_class("monospace");
        let folded = gtk::Expander::new(Some(&gettext("Ver o que a montagem escreveu")));
        folded.set_child(Some(&log));
        folded.set_visible(false);
        line.root.append(&folded);
        let view = Rc::new(TaskView {
            folded,
            log,
            loja: Rc::downgrade(self),
            task: task.clone(),
            root: line.root.downgrade(),
            end: buttons,
            strip: line.strip.clone(),
            description: line.description.clone(),
            shape: RefCell::default(),
            bar: RefCell::default(),
            note: RefCell::default(),
            wants_focus: Rc::new(std::cell::Cell::new(wants_focus)),
        });
        view.update();
        // the line follows the task as long as it is shown
        let marker = line.root.downgrade();
        self.watch_page(move || {
            if marker.upgrade().is_none() {
                return false;
            }
            view.update();
            true
        });
        line.root.upcast()
    }
}

struct TaskView {
    folded: gtk::Expander,
    log: gtk::Label,
    loja: std::rc::Weak<Loja>,
    task: Rc<Task>,
    /// Weak: the page's watcher holds this view, and is dropped only once the line is gone.
    root: glib::WeakRef<gtk::Box>,
    end: gtk::Box,
    strip: gtk::Box,
    description: gtk::Label,
    /// What the buttons and the text were built for: rebuilt only when it changes.
    shape: RefCell<String>,
    bar: RefCell<Option<gtk::ProgressBar>>,
    note: RefCell<Option<gtk::Label>>,
    /// The keyboard was on the button that this line took the place of, and has not arrived yet.
    wants_focus: Rc<std::cell::Cell<bool>>,
}

impl TaskView {
    fn update(&self) {
        let state = self.task.state();
        let detail = self.task.detail();
        self.description.set_label(&detail);
        self.description.set_visible(!detail.is_empty());
        let log = self.task.log();
        self.log.set_label(&log);
        self.folded.set_visible(!log.is_empty());
        let shape = match &state {
            State::Waiting => "waiting".to_owned(),
            State::WaitingForUpdates(count) => format!("updates{count}{}", suspension::in_force().is_some()),
            State::Asking(ask) => format!("asking{ask:?}{:?}", self.task.tick_label()),
            State::Running { .. } => format!("running{}", self.task.can_cancel()),
            State::Done(text) => format!("done{text}"),
            State::Failed { what, todo } => format!("failed{what}{todo}"),
            State::Cancelled => "cancelled".to_owned(),
        };
        if *self.shape.borrow() != shape {
            // the button the keyboard is on is replaced: the keyboard rests on the line itself, where Enter
            // does nothing, and never on the button that comes in its place
            let root = self.root.upgrade();
            let had_focus = root.as_ref().is_some_and(|root| root.is_focus())
                || crate::loja::inside(&self.end)
                || crate::loja::inside(&self.strip)
                || (self.wants_focus.get() && root.as_ref().is_some_and(crate::actions::still_rests));
            if let (true, Some(root)) = (had_focus, &root) {
                crate::actions::rest_on(root);
            }
            self.rebuild(&state);
            // a question has its buttons inside it: an empty box would still take its space
            self.end.set_visible(self.end.first_child().is_some());
            *self.shape.borrow_mut() = shape;
            if had_focus {
                self.wants_focus.set(true);
                self.settle_focus(matches!(state, State::Asking(_)));
            }
        }
        if let State::Running { percentage, note, .. } = &state {
            if let Some(bar) = &*self.bar.borrow() {
                bar.set_fraction(f64::from(percentage.unwrap_or(0)) / 100.0);
            }
            if let Some(label) = &*self.note.borrow() {
                // what it does and how far, in words too: the bar alone says little to a screen reader
                let said = match (note, percentage) {
                    (Some(note), Some(percentage)) => format!("{note} · {percentage}%"),
                    (Some(note), None) => note.clone(),
                    (None, Some(percentage)) => format!("{percentage}%"),
                    (None, None) => String::new(),
                };
                label.set_visible(!said.is_empty());
                label.set_label(&said);
            }
        }
    }

    fn clear(&self) {
        for parent in [&self.end, &self.strip] {
            while let Some(child) = parent.first_child() {
                parent.remove(&child);
            }
        }
        self.bar.borrow_mut().take();
        self.note.borrow_mut().take();
    }

    /// The keyboard once the press is over: on the line, or on a question's default, "Cancelar" (the last
    /// button), which waits for the person.
    fn settle_focus(&self, asking: bool) {
        let button = if asking { crate::sheet::last_button(self.strip.upcast_ref()) } else { None };
        let (button, root, wants_focus) = (button.map(|button| button.downgrade()), self.root.clone(), self.wants_focus.clone());
        glib::idle_add_local_once(move || {
            wants_focus.set(false);
            let Some(root) = root.upgrade().filter(crate::actions::still_rests) else { return };
            match button.and_then(|button| button.upgrade()) {
                Some(button) => {
                    button.grab_focus();
                }
                None => crate::actions::rest_on(&root),
            }
        });
    }

    fn button(&self, label: &str, action: impl Fn() + 'static) -> gtk::Button {
        let button = gtk::Button::with_label(label);
        button.connect_clicked(move |_| action());
        button
    }

    fn cancel_button(&self) -> gtk::Button {
        let task = self.task.clone();
        self.button(&gettext("Cancelar"), move || task.cancel())
    }

    fn close_button(&self) -> gtk::Button {
        let (task, loja) = (self.task.clone(), self.loja.clone());
        self.button(&gettext("Fechar"), move || {
            if let Some(loja) = loja.upgrade() {
                loja.queue.dismiss(task.id);
            }
        })
    }

    /// A line of the question that is not appended to the strip yet.
    fn plain_label(&self, said: &str) -> gtk::Label {
        let label = text(said, &["description-text"]);
        label.set_max_width_chars(80);
        label
    }

    fn sentence(&self, said: &str) -> gtk::Label {
        let label = text(said, &["card-description"]);
        label.set_max_width_chars(80);
        self.strip.append(&label);
        label
    }

    fn rebuild(&self, state: &State) {
        self.clear();
        match state {
            State::Waiting => {
                self.sentence(&gettext("Na fila: começa quando os pedidos de antes terminarem."));
                self.end.append(&self.cancel_button());
            }
            State::WaitingForUpdates(count) => {
                self.sentence(&waiting_text(*count));
                if suspension::in_force().is_none() {
                    self.end.append(&self.button(&gettext("Abrir Atualizações"), open_updates));
                }
                self.end.append(&self.cancel_button());
            }
            State::Asking(ask) => {
                // the question, its accesses and its buttons are one thing for a screen reader
                let question = gtk::Box::new(gtk::Orientation::Vertical, 6);
                crate::sheet::as_question(&question, &ask.text, &ask.goes.iter().map(|name| format!("• {name}")).collect::<Vec<_>>());
                question.append(&self.plain_label(&ask.text));
                for name in &ask.goes {
                    question.append(&self.plain_label(&format!("• {name}")));
                }
                // the one tick a question may carry: never ticked beforehand
                if let Some(label) = self.task.tick_label() {
                    // a box built again is unticked, and so is what the task remembers
                    self.task.set_ticked(false);
                    let check = gtk::CheckButton::new();
                    check.set_child(Some(&self.plain_label(&label)));
                    check.update_property(&[gtk::accessible::Property::Label(&label)]);
                    check.set_margin_top(6);
                    check.set_margin_bottom(6);
                    let task = self.task.clone();
                    check.connect_toggled(move |check| task.set_ticked(check.is_active()));
                    question.append(&check);
                }
                let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                buttons.set_halign(gtk::Align::End);
                buttons.set_margin_top(6);
                let task = self.task.clone();
                buttons.append(&self.button(&ask.yes, move || task.answer(true)));
                // Cancelar is the default: the keyboard lands on it
                buttons.append(&self.cancel_button());
                question.append(&buttons);
                self.strip.append(&question);
            }
            State::Running { .. } => {
                let note = self.sentence("");
                *self.note.borrow_mut() = Some(note);
                let bar = gtk::ProgressBar::new();
                bar.set_hexpand(true);
                bar.update_property(&[gtk::accessible::Property::Label(&gettext("Andamento"))]);
                self.strip.append(&bar);
                *self.bar.borrow_mut() = Some(bar);
                if self.task.can_cancel() {
                    self.end.append(&self.cancel_button());
                }
            }
            State::Done(said) => {
                self.sentence(said);
                // an AppImage that was kept: the line says Abrir at the end
                if let Some(id) = crate::appimages::kept(&self.task.key) {
                    self.end.append(&self.button(&gettext("Abrir"), move || crate::appimages::open_app(&id)));
                }
                self.end.append(&self.close_button());
            }
            State::Failed { what, todo } => {
                self.sentence(what);
                if !todo.is_empty() {
                    self.sentence(todo);
                }
                self.end.append(&self.close_button());
            }
            State::Cancelled => {
                self.sentence(&cancelled_text());
                self.end.append(&self.close_button());
            }
        }
    }
}

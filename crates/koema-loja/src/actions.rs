//! What can be done with an app or a package, as its page offers it: Instalar; the progress and
//! Cancelar in its place while the Fila has it; Abrir and Remover (or why there is no Remover) once
//! it is installed. The lists' badges and the Instalados page say the same thing from the same
//! state: the Fila's and PackageKit's.

use std::{cell::RefCell, rc::Rc, time::Duration};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_loja::{
    catalog::{App, Source},
    install::Kind,
    queue::{Icon, State},
};

use crate::{
    loja::{Loja, Packages},
    views::text,
};

/// Has the screen reader say `said`, the answer to something the person did, by the window of `from`: it is
/// said too to who left the page in the second it waits, but not when `from` was out of the window before.
pub fn announce_once_settled(from: &impl IsA<gtk::Widget>, said: String) {
    let Some(window) = from.root().map(|window| window.downgrade()) else { return };
    // shortcut: a second for the keyboard to settle where the button was, since a screen reader
    // stops talking when the keyboard moves; wait for the move itself if a slow machine cuts it
    glib::timeout_add_local_once(Duration::from_secs(1), move || {
        if let Some(window) = window.upgrade() {
            koema_shell::accessibility::announce(&window, &said);
        }
    });
}

/// What the actions are about.
#[derive(Clone)]
pub struct Subject {
    /// The package's name: what the Fila and PackageKit know it by.
    pub package: String,
    pub title: String,
    pub icon: Icon,
    /// The other apps that come in the same package, which go with it.
    pub also: Vec<String>,
    /// The menu entry that Abrir starts, for an app of the catalogue.
    pub desktop_id: Option<String>,
    /// The id and branch of a Flatpak: `package` is then its Fila key, `flatpak:<id>`.
    pub flatpak: Option<(String, String)>,
}

impl Subject {
    /// What the page of `app` does with the source `source` it has chosen: that source's own
    /// package or Flatpak, never one guessed from the card.
    pub fn of(app: &App, source: &Source, also: Vec<String>) -> Self {
        let icon = Icon { file: app.icon.clone(), name: app.icon_name.clone() };
        match &source.bundle {
            Some(bundle) => Self {
                package: koema_loja::flatpak_source::key(&bundle.id),
                title: app.name.clone(),
                icon,
                also: Vec::new(),
                desktop_id: Some(format!("{}.desktop", bundle.id)),
                flatpak: Some((bundle.id.clone(), bundle.branch.clone())),
            },
            None => Self { package: source.package.clone(), title: app.name.clone(), icon, also, desktop_id: Some(app.desktop_id()), flatpak: None },
        }
    }

    /// A package of no app: no icon of its own, nothing to open.
    pub fn package(name: &str) -> Self {
        Self {
            package: name.to_owned(),
            title: name.to_owned(),
            icon: Icon { file: None, name: Some("package-x-generic".to_owned()) },
            also: Vec::new(),
            desktop_id: None,
            flatpak: None,
        }
    }
}

impl Loja {
    /// The buttons at the head of a page (`action`) and the line of the Fila under it (`slot`),
    /// kept right as the Fila, PackageKit and the protection change.
    pub fn actions(self: &Rc<Self>, subject: Subject) -> (gtk::Box, gtk::Box) {
        let action = resting_place(&subject.title);
        action.set_valign(gtk::Align::Center);
        let slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let built = Rc::new(RefCell::new(String::new()));
        let fill = {
            let (weak, action, slot, subject) = (Rc::downgrade(self), action.downgrade(), slot.downgrade(), subject.clone());
            move || -> bool {
                let (Some(loja), Some(action), Some(slot)) = (weak.upgrade(), action.upgrade(), slot.upgrade()) else {
                    return false;
                };
                loja.fill_actions(&subject, &action, &slot, &built);
                true
            }
        };
        fill();
        self.watch_page(fill);
        (action, slot)
    }

    /// The Fila's entry that decides what the page offers: one still to do, or one that failed.
    fn pending_of(&self, package: &str) -> Option<Rc<koema_loja::queue::Task>> {
        self.queue.of(package).filter(|task| task.state().active() || matches!(task.state(), State::Failed { .. }))
    }

    fn fill_actions(self: &Rc<Self>, subject: &Subject, action: &gtk::Box, slot: &gtk::Box, built: &RefCell<String>) {
        let pending = self.pending_of(&subject.package);
        let state = match &subject.flatpak {
            Some((id, _)) => self.flatpak_installed(id),
            None => match &*self.packages.borrow() {
                Packages::Ready(packages) => Some(packages.contains_key(&subject.package)),
                _ => None,
            },
        };
        // a Flatpak is never part of the system
        let can_remove = match &subject.flatpak {
            Some(_) => Some(true),
            None => self.protection.borrow().can_remove(&subject.package),
        };
        // what the account's Controle parental allows: the app that is blocked is not opened from here
        // either, and Instalar is out of reach with the reason (the Fila asks again when it starts)
        let launchable = subject
            .desktop_id
            .as_deref()
            .is_some_and(|id| menu_entry(id).is_some_and(|info| koema_loja::policy::control().allows(&info)));
        let may_install = match &subject.flatpak {
            Some(_) => koema_loja::policy::may_install_flatpak(),
            None => koema_loja::policy::may_install(),
        };
        let key = format!("{:?}", (pending.as_ref().map(|task| task.id), state, can_remove, self.protection_failed.get(), launchable, self.flatpak.live, may_install));
        if *built.borrow() == key {
            return;
        }
        *built.borrow_mut() = key;
        let had_focus = has_keyboard(action) || crate::loja::inside(slot);
        let pressed = focused_label(action);
        // the keyboard rests beside the buttons while they are replaced: it never wanders to a
        // button further down the page (which would scroll the page to it)
        if had_focus {
            rest_on(slot);
        }
        for parent in [action, slot] {
            while let Some(child) = parent.first_child() {
                parent.remove(&child);
            }
        }
        action.set_visible(true);
        if let Some(task) = pending {
            // the line of the Fila in place of the buttons: the same one the Fila's page has
            action.set_visible(false);
            let card = koema_painel::layout::Group::new();
            card.append(&self.task_line(&task, had_focus));
            slot.append(&card.root);
        } else {
            match state {
                Some(true) => self.installed_buttons(subject, action, slot, can_remove, launchable),
                Some(false) if self.flatpak.live => {
                    // the live session shows the apps and does not install them
                    let install = gtk::Button::with_label(&gettext("Instalar"));
                    install.set_sensitive(false);
                    action.append(&install);
                    let note = text(&gettext("Na sessão ao vivo a Loja só mostra os aplicativos. Instale o KoemaOS para instalar."), &["card-description"]);
                    // narrow, so that the button over it stays a button's width
                    note.set_max_width_chars(30);
                    note.set_xalign(0.5);
                    note.set_justify(gtk::Justification::Center);
                    action.append(&note);
                }
                Some(false) if !may_install => {
                    let install = gtk::Button::with_label(&gettext("Instalar"));
                    install.set_sensitive(false);
                    let said = match koema_loja::policy::may_install() {
                        true => gettext("Quem administra o computador escolheu que esta conta não instala aplicativos do Flathub."),
                        false => gettext("Quem administra o computador escolheu que esta conta não instala aplicativos."),
                    };
                    install.update_property(&[gtk::accessible::Property::Description(&said)]);
                    action.append(&install);
                    let note = text(&said, &["card-description"]);
                    note.set_max_width_chars(30);
                    note.set_xalign(0.5);
                    note.set_justify(gtk::Justification::Center);
                    action.append(&note);
                }
                Some(false) => {
                    let install = self.request_button(subject, Kind::Install, &gettext("Instalar"));
                    install.add_css_class("primary");
                    action.append(&install);
                }
                None => {
                    let install = gtk::Button::with_label(&gettext("Instalar"));
                    install.add_css_class("primary");
                    install.set_sensitive(false);
                    action.append(&install);
                }
            }
        }
        if had_focus {
            // the line of the Fila, if there is one, takes the keyboard from the slot by itself
            if action.is_visible() {
                rest(action, pressed);
            }
            let slot = slot.downgrade();
            glib::idle_add_local_once(move || {
                if let Some(slot) = slot.upgrade().filter(|slot| !slot.is_focus()) {
                    slot.set_focusable(false);
                }
            });
        }
    }

    fn installed_buttons(self: &Rc<Self>, subject: &Subject, action: &gtk::Box, slot: &gtk::Box, can_remove: Option<bool>, launchable: bool) {
        if launchable && let Some(id) = &subject.desktop_id {
            let open = gtk::Button::with_label(&gettext("Abrir"));
            open.add_css_class("primary");
            let (id, opening, slot, title) = (id.clone(), Rc::new(std::cell::Cell::new(false)), slot.downgrade(), subject.title.clone());
            open.connect_clicked(move |button| {
                // another click while the first app is coming does not start a second one
                if opening.replace(true) {
                    return;
                }
                if let Some(info) = menu_entry(&id) {
                    let (slot, title) = (slot.clone(), title.clone());
                    // an error end in the first seconds is said on the page
                    let started = crate::opening::launch(&info, move |said| {
                        if let Some(slot) = slot.upgrade() {
                            crate::opening::show_note(&slot, &title, &said);
                        }
                    });
                    if let Err(error) = started {
                        eprintln!("koema-loja: {} {error}", gettext("não abriu o aplicativo:"));
                    }
                }
                // shortcut: the Loja cannot see another program's window, so the word stays a few seconds
                // (one timer, only after the click) and not until the window shows; upgrade with a protocol
                // that lists the windows
                button.set_label(&gettext("Abrindo…"));
                let (button, opening) = (button.downgrade(), opening.clone());
                glib::timeout_add_seconds_local_once(3, move || {
                    opening.set(false);
                    if let Some(button) = button.upgrade() {
                        button.set_label(&gettext("Abrir"));
                    }
                });
            });
            action.append(&open);
        }
        match can_remove {
            Some(true) => action.append(&self.request_button(subject, Kind::Remove, &gettext("Remover"))),
            Some(false) => {
                let why = text(&gettext("Faz parte do sistema"), &["card-description"]);
                why.set_xalign(0.5);
                action.append(&why);
            }
            None => {
                let said = match self.protection_failed.get() {
                    true => gettext("Não consegui conferir se pode ser removido"),
                    false => gettext("Conferindo se pode ser removido…"),
                };
                action.append(&text(&said, &["card-description"]));
            }
        }
    }

    fn request_button(self: &Rc<Self>, subject: &Subject, kind: Kind, label: &str) -> gtk::Button {
        let button = gtk::Button::with_label(label);
        let (weak, subject) = (Rc::downgrade(self), subject.clone());
        button.connect_clicked(move |_| {
            if let Some(loja) = weak.upgrade() {
                match &subject.flatpak {
                    Some((id, branch)) => {
                        // what is removed is the branch that is there, whichever the catalogue says
                        let installed = loja.flatpak_installed_branch(id).filter(|_| kind == Kind::Remove);
                        loja.request_flatpak(kind, id, installed.as_deref().unwrap_or(branch), &subject.title, subject.icon.clone())
                    }
                    None => loja.request(kind, &subject.package, &subject.title, subject.icon.clone(), subject.also.clone()),
                }
            }
        });
        button
    }
}

/// The menu entry called `id` (`org.example.App.desktop`), if the system has it.
fn menu_entry(id: &str) -> Option<gio::AppInfo> {
    gio::AppInfo::all().into_iter().find(|info| info.id().is_some_and(|have| have == id))
}

/// The class of the box of a page's buttons.
pub const RESTING_PLACE: &str = "resting-place";

/// The box of a page's buttons, called `name`, the app's: where the keyboard rests when they change.
pub fn resting_place(name: &str) -> gtk::Box {
    let action = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).accessible_role(gtk::AccessibleRole::Group).build();
    action.add_css_class(RESTING_PLACE);
    action.update_property(&[gtk::accessible::Property::Label(name)]);
    may_rest(&action);
    action
}

/// `place` can have the keyboard by [`rest_on`], and only so: once it leaves, Tab does not stop there.
pub fn may_rest(place: &impl IsA<gtk::Widget>) {
    let focus = gtk::EventControllerFocus::new();
    focus.connect_is_focus_notify(|focus| {
        if let Some(place) = focus.widget().filter(|_| !focus.is_focus()) {
            place.set_focusable(false);
        }
    });
    place.add_controller(focus);
}

/// `line` as a place to rest, by its own name.
pub fn line_may_rest(line: &koema_painel::layout::Line) {
    line.root.update_relation(&[gtk::accessible::Relation::LabelledBy(&[line.name.upcast_ref()])]);
    may_rest(&line.root);
}

/// The keyboard on `place`, where Enter does nothing and from where Tab goes to the first control in it.
pub fn rest_on(place: &impl IsA<gtk::Widget>) {
    place.add_css_class(KEYBOARD_RESTS);
    place.set_focusable(true);
    place.grab_focus();
}

/// On what [`rest_on`] put the keyboard on, where nobody goes by themselves.
const KEYBOARD_RESTS: &str = "keyboard-rests";

/// Whether the keyboard of the window of `place` is still where a page that changed left it. To be asked at the
/// moment of giving it a place, which comes a little after the change: whoever went to the search or to the
/// sidebar meanwhile stays there.
pub fn still_rests(place: &impl IsA<gtk::Widget>) -> bool {
    let keyboard = place.root().and_then(|root| root.focus());
    keyboard.is_none_or(|on| on.has_css_class(KEYBOARD_RESTS))
}

pub fn has_keyboard(action: &gtk::Box) -> bool {
    action.is_focus() || crate::loja::inside(action)
}

/// What the button of `action` that has the keyboard says.
pub fn focused_label(action: &gtk::Box) -> Option<glib::GString> {
    let focus = action.root()?.focus()?;
    focus.downcast::<gtk::Button>().ok().filter(|button| button.parent().as_ref() == Some(action.upcast_ref()))?.label()
}

/// The first widget inside `parent`, however deep, that `is` it.
pub fn find(parent: &gtk::Widget, is: &dyn Fn(&gtk::Widget) -> bool) -> Option<gtk::Widget> {
    std::iter::successors(parent.first_child(), |widget| widget.next_sibling()).find_map(|widget| if is(&widget) { Some(widget) } else { find(&widget, is) })
}

/// The buttons of `action` were made again: the keyboard goes to the one that says the same as the one it was
/// on, or rests on the box, if it still rests where the change left it. Never on another button: a second
/// Enter would press it.
pub fn rest(action: &gtk::Box, pressed: Option<glib::GString>) {
    let same = pressed.and_then(|pressed| find(action.upcast_ref(), &|widget| widget.downcast_ref::<gtk::Button>().and_then(|button| button.label()).as_ref() == Some(&pressed)));
    let (same, action) = (same.map(|same| same.downgrade()), action.downgrade());
    // once the press is over
    glib::idle_add_local_once(move || {
        let Some(action) = action.upgrade().filter(still_rests) else { return };
        if !same.and_then(|same| same.upgrade()).is_some_and(|same| same.grab_focus()) {
            rest_on(&action);
        }
    });
}

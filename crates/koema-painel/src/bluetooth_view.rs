//! The Bluetooth page over BlueZ, as [`koema_shell::bluetooth::dbus`] follows it and
//! [`koema_shell::bluetooth`] says what to show: the switch; the paired devices with their
//! details (kind, address, battery), a button that connects or disconnects each, and Esquecer
//! with a question first. A control is in one of three states: the service is absent (dimmed,
//! saying so), the action is free, or it would ask an administrator's password; BlueZ has no
//! such action, so the third does not come up here.
//!
//! While the page is shown the Painel is BlueZ's agent: it looks for devices, lists the ones not
//! paired (the nameless left out), pairs the one clicked and asks what BlueZ asks of the user (a
//! code to compare, a PIN, a passkey) in a question of its own under the switch. The source ends
//! all of it when the page is not shown any more.
//!
//! Everything from outside (a device's name, an error) is shown as plain text, cut. What is typed
//! for a PIN is nowhere but in its field, which is emptied whenever the question goes.
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, pango, prelude::*};
use koema_shell::bluetooth::{Asking, DeviceShown, NearbyShown, Question, Shown, dbus::Source};
use koema_shell::in_view::keep_in_view;

use crate::{
    layout::{self, Group, Line},
    network_view::{escape, note, secret_line},
    service::{self, ServiceLine, hold, holding, say},
    unread::Unread,
};

struct View {
    source: Source,
    /// The switch's line: its status where its description is, and what BlueZ says went wrong.
    line: ServiceLine,
    switch: gtk::Switch,
    /// Set while the switch is given what BlueZ says, which its handler must not send.
    updating: Cell<bool>,
    error: gtk::Label,
    /// The section of the paired devices, there while Bluetooth is on, and its card.
    devices: (gtk::Box, Group),
    /// "Nenhum aparelho pareado", shown while it is on and there is none.
    nothing: Line,
    /// The devices listed, by path, made anew only when the devices change.
    rows: RefCell<Vec<Row>>,
    forget: Forget,
    /// What BlueZ asks of the user while pairing.
    ask: Ask,
    /// "Aparelhos por perto", shown while the page looks for devices, and its card.
    nearby: (gtk::Box, Group),
    nearby_note: Line,
    /// The found devices listed, in the order they were found: one that comes is added, one that
    /// goes is taken away, and the others stay as they are, so the keyboard stays where it is.
    nearby_rows: RefCell<Vec<NearbyRow>>,
}

/// A found device in its list: its name, what it is, and Parear.
struct NearbyRow {
    path: String,
    root: gtk::Box,
    name: gtk::Label,
    details: gtk::Label,
    pair: gtk::Button,
}

/// The question: what BlueZ asked, a field for a PIN or a passkey, and Parear and Cancelar.
struct Ask {
    root: gtk::Box,
    text: gtk::Label,
    typed: gtk::Box,
    entry: gtk::Entry,
    reveal: gtk::ToggleButton,
    pair: gtk::Button,
    cancel: gtk::Button,
    /// What is asked now, to change the question only when it is another.
    asking: RefCell<Option<Asking>>,
    /// Deaf to an Enter that nobody meant for it.
    unread: Unread,
}

/// A device in the list: its name and details, and the buttons.
struct Row {
    path: String,
    root: gtk::Box,
    icon: Option<gtk::Image>,
    name: gtk::Label,
    details: gtk::Label,
    connect: gtk::Button,
    forget: gtk::Button,
}

/// The question before a device is forgotten.
struct Forget {
    root: gtk::Box,
    title: gtk::Label,
    confirm: gtk::Button,
    cancel: gtk::Button,
    /// The device asked about, by path.
    asked: RefCell<Option<String>>,
}

/// The icon of a device: its own (BlueZ gives an Adwaita name without the suffix), else Bluetooth's.
fn device_icon(image: &gtk::Image, icon: &str) {
    let own = format!("{icon}-symbolic");
    image.set_from_gicon(&gio::ThemedIcon::from_names(&[
        own.as_str(),
        "bluetooth-symbolic",
        "network-bluetooth-symbolic",
    ]));
}

/// Puts the sections on `column`, following BlueZ on `system_bus`; without one, the service is
/// absent.
pub fn attach(column: &gtk::Box, system_bus: Option<&gio::DBusConnection>) {
    let view = Rc::new_cyclic(|weak: &Weak<View>| {
        let weak = weak.clone();
        View {
            // `rfkill`: the kernel's device, which lifts the system's block of the radio
            source: Source::start(system_bus, koema_shell::bluetooth::rfkill_device(), move |_| {
                if let Some(view) = weak.upgrade() {
                    view.refresh();
                }
            }),
            // what it says is the status the source gives
            line: ServiceLine::new("bluetooth-symbolic", &gettext("Bluetooth"), ""),
            switch: gtk::Switch::builder().valign(gtk::Align::Center).build(),
            updating: Cell::new(false),
            error: crate::network_view::wrapped(),
            devices: layout::section(&gettext("Aparelhos pareados")),
            nothing: service::item(None, &gettext("Nenhum aparelho pareado"), ""),
            rows: RefCell::default(),
            forget: Forget::new(),
            ask: Ask::new(),
            nearby: layout::section(&gettext("Aparelhos por perto")),
            nearby_note: service::item(None, &gettext("Procurando aparelhos…"), ""),
            nearby_rows: RefCell::default(),
        }
    });
    view.build(column);
    view.refresh();
    // the page is asked of BlueZ only while it is shown in the window
    column.connect_map(glib::clone!(
        #[weak]
        view,
        move |_| view.source.attend()
    ));
    column.connect_unmap(glib::clone!(
        #[weak]
        view,
        move |_| view.source.leave()
    ));
    // the page lives as long as the window: its handlers hold it weakly. The window going takes
    // back what the page asked of BlueZ before the program ends
    column.connect_destroy(move |_| view.source.leave_now());
}

impl View {
    fn build(self: &Rc<Self>, column: &gtk::Box) {
        let (section, group) = layout::section(&gettext("Bluetooth"));
        let name = gettext("Bluetooth");
        self.switch
            .update_property(&[gtk::accessible::Property::Label(&name)]);
        crate::view::switch_keys(&self.switch);
        self.switch.connect_active_notify(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |switch| {
                if !view.updating.get() {
                    view.source.switch(switch.is_active());
                }
            }
        ));
        self.line.switch(&self.switch);
        self.line.line.text.append(&self.error);
        // it takes the keyboard when the device that had it goes
        holding(self.line.root());
        (self.line.root()).update_property(&[gtk::accessible::Property::Label(&name)]);
        group.append(self.line.root());
        // what BlueZ asks of the user, under the switch
        self.ask.build(self);
        group.append(&self.ask.root);
        column.append(&section);

        let group = &self.devices.1;
        self.nothing.root.set_visible(false);
        holding(&self.nothing.root);
        let none = self.nothing.name.label();
        (self.nothing.root).update_property(&[gtk::accessible::Property::Label(&none)]);
        group.append(&self.nothing.root);
        // the question about forgetting is under the card
        self.forget.build(self);
        self.forget.root.add_css_class("card");
        self.devices.0.append(&self.forget.root);
        self.devices.0.set_visible(false);
        column.append(&self.devices.0);

        self.nearby.1.append(&self.nearby_note.root);
        self.nearby.0.set_visible(false);
        column.append(&self.nearby.0);
    }

    /// Shows what the source has now.
    fn refresh(self: &Rc<Self>) {
        // the paired devices are above the found ones, and push them down
        keep_in_view(&self.nearby.1.root);
        self.show(&self.source.shown());
        self.show_nearby(&self.source.nearby());
        self.show_asking(self.source.asking());
    }

    /// The found devices: one that came is added at the end, one that went is taken away, and
    /// the others are not touched, so that the keyboard does not jump while BlueZ finds more.
    fn show_nearby(self: &Rc<Self>, nearby: &[NearbyShown]) {
        let mut rows = self.nearby_rows.borrow_mut();
        // where the keyboard is, asked before the section may be hidden, which takes it away
        let held = rows.iter().enumerate().find_map(|(at, row)| {
            let on_line = row.root.is_focus();
            (on_line || row.pair.is_focus()).then(|| (at, row.path.clone(), on_line))
        });
        self.nearby.0.set_visible(self.source.attending());
        let listed = |path: &str| nearby.iter().any(|device| device.path == path);
        // how many stay before the one with the keyboard: where the next one will be
        let at = held.as_ref().map_or(0, |(at, ..)| {
            rows[..*at].iter().filter(|row| listed(&row.path)).count()
        });
        rows.retain(|row| {
            let stays = listed(&row.path);
            if !stays {
                self.nearby.1.remove(&row.root);
            }
            stays
        });
        if let Some((_, path, on_line)) = held
            && !listed(&path)
        {
            // paired: its line among the paired ones. Else from the line only the switch's line, where
            // Enter turns nothing off, and from Parear the line of the next device, or the one before it
            if let Some(line) = self.paired(&path) {
                hold(&line);
            } else if let Some(next) = rows.get(at).or_else(|| rows.last())
                && !on_line
            {
                hold(&next.root);
            } else {
                hold(self.line.root());
            }
        }
        for device in nearby {
            if !rows.iter().any(|row| row.path == device.path) {
                rows.push(self.nearby_row(&device.path));
            }
        }
        for row in rows.iter() {
            if let Some(device) = nearby.iter().find(|device| device.path == row.path) {
                row.show(device);
            }
        }
        self.nearby_note.root.set_visible(rows.is_empty());
    }

    fn nearby_row(self: &Rc<Self>, path: &str) -> NearbyRow {
        let line = service::item(Some("bluetooth-symbolic"), "", "");
        line.name.set_use_markup(false);
        line.name.set_ellipsize(pango::EllipsizeMode::End);
        line.description.set_use_markup(false);
        // a label as the child, so that the accessible name is the one given in `show`
        let pair = gtk::Button::builder().child(&gtk::Label::new(None)).build();
        pair.set_valign(gtk::Align::Center);
        line.end.append(&pair);
        holding(&line.root);
        self.nearby.1.append(&line.root);
        pair.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[strong(rename_to = device)]
            path.to_owned(),
            move |_| view.source.pair(&device)
        ));
        NearbyRow {
            path: path.to_owned(),
            root: line.root,
            name: line.name,
            details: line.description,
            pair,
        }
    }

    /// The question, when BlueZ asks one that is not the one shown; gone when it is answered.
    fn show_asking(self: &Rc<Self>, asking: Option<Asking>) {
        if *self.ask.asking.borrow() == asking {
            return;
        }
        match asking {
            Some(asking) => self.ask.open(&asking),
            None => {
                let was = self.ask.close();
                self.after_question(was);
            }
        }
    }

    /// The keyboard, if the question that went had it: on the line of the device it was about, which
    /// says which it is, or on the switch's line. Never on a button: the Enter that refused, hit twice
    /// or held, or meant for a question the device took back, would ask to pair or turn Bluetooth off.
    fn after_question(&self, was: Option<(String, bool)>) {
        let Some((path, had_the_keyboard)) = was else {
            return;
        };
        if !had_the_keyboard {
            return;
        }
        // accepted: the device is among the paired ones now
        if let Some(line) = self.paired(&path) {
            hold(&line);
            return;
        }
        let rows = self.nearby_rows.borrow();
        match rows.iter().find(|row| row.path == path) {
            Some(row) => hold(&row.root),
            None => hold(self.line.root()),
        }
    }

    /// The line of a paired device, while the list is shown: not with the adapter off.
    fn paired(&self, path: &str) -> Option<gtk::Box> {
        let rows = self.rows.borrow();
        let row = rows.iter().find(|row| row.path == path)?;
        self.devices.0.get_visible().then(|| row.root.clone())
    }

    /// Parear, in the question: what is asked is answered.
    fn answer(&self) {
        let Some(asking) = self.ask.asking.borrow().clone() else {
            return;
        };
        match asking.question {
            Question::Confirm(_) | Question::Authorize => self.source.confirm(),
            Question::Pin | Question::Passkey => {
                self.source.type_in(&self.ask.entry.text());
            }
            Question::DisplayPin(_) | Question::DisplayPasskey(_) => {}
        }
    }

    fn show(self: &Rc<Self>, shown: &Shown) {
        self.updating.set(true);
        self.switch.set_active(shown.on);
        self.updating.set(false);
        // without an adapter to switch, the line is dimmed and its status says why
        self.line.describe(&shown.status);
        self.line
            .unavailable((!shown.available).then_some(shown.status.as_str()));
        self.switch.set_sensitive(shown.available && shown.switchable);
        let why = (!shown.switchable).then_some(shown.status.as_str());
        self.switch.set_tooltip_text(why);
        self.switch
            .update_property(&[gtk::accessible::Property::Description(why.unwrap_or_default())]);
        note(&self.error, shown.error.as_deref());
        self.devices.0.set_visible(shown.on);
        let on_nothing = self.nothing.root.is_focus();
        self.nothing
            .root
            .set_visible(shown.on && shown.devices.is_empty());

        // the question goes when its device does; with the keyboard in it, as from the device
        let mut left = None;
        let asked = self.forget.asked.borrow().clone();
        if let Some(path) = asked.filter(|path| !shown.devices.iter().any(|device| device.path == *path)) {
            if self
                .forget
                .root
                .state_flags()
                .contains(gtk::StateFlags::FOCUS_WITHIN)
            {
                left = Some(path);
            }
            self.forget.close();
        }
        self.show_devices(&shown.devices, left);
        if on_nothing {
            // one came: its line, and not a button of it
            if let Some(row) = self.rows.borrow().first() {
                hold(&row.root);
            } else if !shown.on {
                self.switch.grab_focus();
            }
        }
    }

    /// The paired devices: made anew only when the devices change, so that a button keeps the
    /// keyboard through a change of state or of battery. Made anew, the keyboard stays with its
    /// device.
    fn show_devices(self: &Rc<Self>, devices: &[DeviceShown], left: Option<String>) {
        let mut rows = self.rows.borrow_mut();
        let same = rows.len() == devices.len()
            && rows
                .iter()
                .zip(devices)
                .all(|(row, device)| row.path == device.path);
        // where the keyboard is, asked before its row goes: the device, and which of its controls
        let mut held = None;
        if !same {
            held = rows.iter().enumerate().find_map(|(at, row)| {
                if left.as_ref() == Some(&row.path) {
                    return Some((at, row.path.clone(), 0));
                }
                let controls = [row.root.is_focus(), row.connect.is_focus(), row.forget.is_focus()];
                let control = controls.iter().position(|has| *has)?;
                Some((at, row.path.clone(), control))
            });
            for row in rows.drain(..) {
                self.devices.1.remove(&row.root);
            }
            *rows = (devices.iter()).map(|device| self.row(&device.path)).collect();
        }
        for (row, device) in rows.iter().zip(devices) {
            row.show(device);
        }
        let Some((at, path, control)) = held else {
            return;
        };
        match rows.iter().find(|row| row.path == path) {
            Some(row) if control == 1 && row.connect.is_sensitive() => {
                row.connect.grab_focus();
            }
            Some(row) if control == 2 => {
                row.forget.grab_focus();
            }
            Some(row) => hold(&row.root),
            // its device went: the next one's line, or the one before it, or the one that says that
            // there is none, or the switch once Bluetooth is off
            None => match rows.get(at).or_else(|| rows.last()) {
                Some(next) => hold(&next.root),
                None if self.nothing.root.is_visible() => hold(&self.nothing.root),
                None => {
                    self.switch.grab_focus();
                }
            },
        }
    }

    fn row(self: &Rc<Self>, path: &str) -> Row {
        let line = service::item(Some("bluetooth-symbolic"), "", "");
        line.name.set_use_markup(false);
        line.name.set_ellipsize(pango::EllipsizeMode::End);
        line.description.set_use_markup(false);
        // a label as the child, so that the accessible name is the one given in `show`
        let connect = gtk::Button::builder().child(&gtk::Label::new(None)).build();
        let forget = gtk::Button::builder()
            .child(&gtk::Label::new(Some(&gettext("Esquecer"))))
            .build();
        connect.set_valign(gtk::Align::Center);
        forget.set_valign(gtk::Align::Center);
        line.end.append(&connect);
        line.end.append(&forget);
        holding(&line.root);
        self.devices.1.append(&line.root);
        connect.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[strong(rename_to = device)]
            path.to_owned(),
            move |_| view.source.click(&device)
        ));
        forget.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[strong(rename_to = device)]
            path.to_owned(),
            move |_| view.ask_forget(&device)
        ));
        Row {
            path: path.to_owned(),
            root: line.root,
            icon: line.icon,
            name: line.name,
            details: line.description,
            connect,
            forget,
        }
    }

    /// A click on Esquecer: the question first, with the keyboard on its safe answer.
    fn ask_forget(&self, path: &str) {
        let shown = self.source.shown();
        if let Some(device) = shown.devices.iter().find(|device| device.path == path)
            && koema_shell::bluetooth::forgotten(&self.source.service(), path)
        {
            self.forget.open(device);
        }
    }

    /// Esquecer, in the question: the source removes the device.
    fn forget(&self) {
        let Some(path) = self.forget.close() else { return };
        // the device's row goes, and the keyboard with it to the next one's: not to the switch, where
        // a second Enter would turn off the mouse and the keyboard in use
        if let Some(row) = self.rows.borrow().iter().find(|row| row.path == path) {
            hold(&row.root);
        }
        self.source.forget(&path);
    }

    /// Cancelar, and Esc, in the question: the keyboard back on the Esquecer of its device.
    fn give_up_forgetting(&self) {
        let Some(path) = self.forget.close() else { return };
        if let Some(row) = self.rows.borrow().iter().find(|row| row.path == path) {
            row.forget.grab_focus();
        }
    }
}

impl NearbyRow {
    fn show(&self, device: &NearbyShown) {
        // plain text, whatever the name has in it
        self.name.set_label(&device.name);
        self.details.set_label(&device.kind);
        self.details.set_visible(!device.kind.is_empty());
        let (label, accessible) = if device.pairing {
            (device.state.clone(), device.state.clone())
        } else {
            (
                gettext("Parear"),
                // TRANSLATORS: the button that pairs a Bluetooth device found nearby, {device} its name
                gettext("Parear {device}").replace("{device}", &device.name),
            )
        };
        if let Some(text) = self.pair.child().and_downcast::<gtk::Label>() {
            text.set_label(&label);
        }
        self.pair.set_sensitive(!device.pairing);
        self.pair
            .update_property(&[gtk::accessible::Property::Label(&accessible)]);
        // what the line says when it has the keyboard: what is read on it
        let now = if device.pairing {
            &device.state
        } else {
            &device.kind
        };
        say(&self.root, &device.name, now);
    }
}

impl Row {
    fn show(&self, device: &DeviceShown) {
        if let Some(icon) = &self.icon {
            device_icon(icon, &device.icon);
        }
        // plain text, whatever the name has in it
        self.name.set_label(&device.name);
        let summary = device.details.summary();
        let line = if device.state.is_empty() {
            summary
        } else {
            format!("{} · {summary}", device.state)
        };
        self.details.set_label(&line);
        self.details.set_visible(!line.is_empty());
        self.details.set_tooltip_text(Some(&line));
        say(&self.root, &device.name, &line);
        // the button says what a click does; while it is tried, what is being done
        let (label, accessible) = match (device.trying, device.connected) {
            (true, _) => (device.state.clone(), device.state.clone()),
            (false, true) => (
                gettext("Desconectar"),
                // TRANSLATORS: the button that disconnects a Bluetooth device, {device} its name
                gettext("Desconectar {device}").replace("{device}", &device.name),
            ),
            (false, false) => (
                gettext("Conectar"),
                // TRANSLATORS: the button that connects a Bluetooth device, {device} its name
                gettext("Conectar {device}").replace("{device}", &device.name),
            ),
        };
        if let Some(text) = self.connect.child().and_downcast::<gtk::Label>() {
            text.set_label(&label);
        }
        let had = self.connect.is_focus();
        self.connect.set_sensitive(!device.trying);
        // greyed, it drops the keyboard: the device's line takes it
        if had && device.trying {
            hold(&self.root);
        }
        self.connect
            .update_property(&[gtk::accessible::Property::Label(&accessible)]);
        // TRANSLATORS: the button that forgets a paired Bluetooth device, {device} its name
        let forget = gettext("Esquecer {device}").replace("{device}", &device.name);
        self.forget
            .update_property(&[gtk::accessible::Property::Label(&forget)]);
    }
}

impl Forget {
    fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
        root.set_visible(false);
        let title = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .use_markup(false)
            .build();
        let note = gtk::Label::builder()
            .label(gettext(
                "Para usar o aparelho de novo, será preciso parear outra vez.",
            ))
            .xalign(0.0)
            .wrap(true)
            .build();
        note.add_css_class("card-description");
        let confirm = gtk::Button::with_label(&gettext("Esquecer"));
        confirm.add_css_class("destructive-action");
        let cancel = gtk::Button::with_label(&gettext("Cancelar"));
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        buttons.set_halign(gtk::Align::End);
        buttons.append(&cancel);
        buttons.append(&confirm);
        root.append(&title);
        root.append(&note);
        root.append(&buttons);
        Self {
            root,
            title,
            confirm,
            cancel,
            asked: RefCell::default(),
        }
    }

    fn build(&self, view: &Rc<View>) {
        self.confirm.connect_clicked(glib::clone!(
            #[weak]
            view,
            move |_| view.forget()
        ));
        self.cancel.connect_clicked(glib::clone!(
            #[weak]
            view,
            move |_| view.give_up_forgetting()
        ));
        escape(
            &self.root,
            glib::clone!(
                #[weak]
                view,
                move || view.give_up_forgetting()
            ),
        );
        self.root.connect_unmap(glib::clone!(
            #[weak]
            view,
            move |_| {
                view.forget.close();
            }
        ));
    }

    /// Asks about `device`, with the keyboard on Cancelar: nothing is forgotten by a stray Enter.
    fn open(&self, device: &DeviceShown) {
        self.close();
        *self.asked.borrow_mut() = Some(device.path.clone());
        // TRANSLATORS: asks whether to forget a paired Bluetooth device, {device} its name
        let title = gettext("Esquecer {device}?").replace("{device}", &device.name);
        self.title.set_label(&title);
        self.root.set_visible(true);
        self.cancel.grab_focus();
    }

    /// Closes the question; the device it asked about, if it was open.
    fn close(&self) -> Option<String> {
        let path = self.asked.take()?;
        self.root.set_visible(false);
        Some(path)
    }
}

impl Ask {
    fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
        root.add_css_class("pairing-question");
        root.set_visible(false);
        let text = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .use_markup(false)
            .build();
        // the field for a PIN or a passkey, which hides what is typed until asked to show it
        let (typed, entry, reveal) = secret_line();
        typed.set_visible(false);
        let pair = gtk::Button::with_label(&gettext("Parear"));
        pair.add_css_class("suggested-action");
        let cancel = gtk::Button::with_label(&gettext("Cancelar"));
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        buttons.set_halign(gtk::Align::End);
        buttons.append(&cancel);
        buttons.append(&pair);
        root.append(&text);
        root.append(&typed);
        root.append(&buttons);
        Self {
            unread: Unread::new(&root),
            root,
            text,
            typed,
            entry,
            reveal,
            pair,
            cancel,
            asking: RefCell::default(),
        }
    }

    fn build(&self, view: &Rc<View>) {
        self.pair.connect_clicked(glib::clone!(
            #[weak]
            view,
            move |_| view.answer()
        ));
        self.cancel.connect_clicked(glib::clone!(
            #[weak]
            view,
            move |_| view.source.refuse()
        ));
        self.entry.connect_changed(glib::clone!(
            #[weak]
            view,
            move |entry| view.ask.allow(&entry.text())
        ));
        self.entry.connect_activate(glib::clone!(
            #[weak]
            view,
            move |_| view.answer()
        ));
        // Esc is Cancelar, and goes no further: not to the Painel's search or anything else
        escape(
            &self.root,
            glib::clone!(
                #[weak]
                view,
                move || view.source.refuse()
            ),
        );
        // off the screen, with the page or otherwise: nothing typed stays
        self.root.connect_unmap(glib::clone!(
            #[weak]
            view,
            move |_| {
                view.ask.entry.set_text("");
                view.ask.reveal.set_active(false);
            }
        ));
    }

    /// Parear only for what can be sent; dimmed, it says the rule.
    fn allow(&self, typed: &str) {
        let Some(asking) = self.asking.borrow().clone() else {
            return;
        };
        let (allowed, rule) = match asking.question {
            Question::Pin => (
                koema_shell::bluetooth::pin_acceptable(typed),
                gettext("O PIN tem de 1 a 16 caracteres"),
            ),
            Question::Passkey => (
                koema_shell::bluetooth::passkey(typed).is_some(),
                gettext("O código tem até 6 números"),
            ),
            _ => (true, String::new()),
        };
        self.pair.set_sensitive(allowed);
        self.pair.set_tooltip_text((!allowed).then_some(rule.as_str()));
        let said = if allowed { "" } else { rule.as_str() };
        self.pair
            .update_property(&[gtk::accessible::Property::Description(said)]);
    }

    /// Shows the question, with the keyboard on it: on the field when it is for typing, or else on
    /// Cancelar, since an Enter that nobody meant for it must not say that a code is the same.
    fn open(&self, asking: &Asking) {
        self.entry.set_text("");
        self.reveal.set_active(false);
        let name = asking.text();
        self.text.set_label(&name);
        *self.asking.borrow_mut() = Some(asking.clone());
        match asking.typed() {
            true => self.unread.typed(),
            false => self.unread.asked(),
        }
        self.typed.set_visible(asking.typed());
        self.pair.set_visible(asking.answerable());
        self.entry
            .update_property(&[gtk::accessible::Property::Label(&name)]);
        // the button alone would not say what it cancels
        self.cancel
            .update_property(&[gtk::accessible::Property::Description(&name)]);
        let (hint, purpose, longest) = match asking.question {
            Question::Pin => (gettext("De 1 a 16 caracteres"), gtk::InputPurpose::Password, 16),
            _ => (gettext("De 0 a 999999"), gtk::InputPurpose::Digits, 6),
        };
        self.entry.set_placeholder_text(Some(&hint));
        self.entry.set_input_purpose(purpose);
        self.entry.set_max_length(longest);
        self.allow("");
        self.root.set_visible(true);
        match asking.question {
            Question::Pin | Question::Passkey => self.entry.grab_focus(),
            _ => self.cancel.grab_focus(),
        };
    }

    /// Closes the question and empties the field; the device it was about and whether the
    /// keyboard was in it, if it was open.
    fn close(&self) -> Option<(String, bool)> {
        // the keyboard is in the text inside the entry, never on the entry itself
        let typing = self.entry.state_flags().contains(gtk::StateFlags::FOCUS_WITHIN);
        let had_the_keyboard = typing || self.pair.is_focus() || self.cancel.is_focus();
        self.entry.set_text("");
        self.reveal.set_active(false);
        let asking = self.asking.take()?;
        self.root.set_visible(false);
        Some((asking.path, had_the_keyboard))
    }
}

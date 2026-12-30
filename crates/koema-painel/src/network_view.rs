//! The Rede page's view over NetworkManager, as [`koema_shell::network::dbus`] follows it and
//! [`koema_shell::network`] says what to show: the Wi-Fi (its switch, the networks in range with
//! their signal, a click that connects or leaves, the password of a new network, a hidden network,
//! the saved networks to forget, a company's network with its login, the details of the connection in use) and the cable.
//! Each control is in one of three states: the service is absent (dimmed, saying so), the action
//! is free, or it would ask an administrator's password (dimmed, saying so, until the Koema's own
//! password prompt exists).
//!
//! Everything from outside (a network's name, an error) is shown as plain text, cut. The
//! password of a new network, or of a hidden one, is the entry's text and nothing else: it goes from
//! there to the source, into no tooltip, description, message or log, and the entry is emptied
//! when the field closes and when it leaves the screen.

use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, pango, prelude::*};
use koema_shell::in_view::keep_in_view;
use koema_shell::network::{
    self, NetworkShown, SavedShown, Security, Shown,
    dbus::Source,
    enterprise::{Eap, Field, Form, Provisioning},
};

use crate::{
    layout::{self, Group, Line},
    service::{self, ServiceLine, hold, holding},
};

/// How a form was sent.
#[derive(Clone, Copy)]
enum Sent {
    Enter,
    Click,
}

/// Without a key for this long, a person has stopped typing.
const STOPPED: Duration = Duration::from_secs(2);

/// What is typed after the form it was for went.
#[derive(Clone, Copy)]
struct CutShort {
    /// The last key, or when the form went.
    last: Instant,
    /// Whether that was typing; otherwise a key that moved the keyboard, let through.
    typing: bool,
}

/// A network in the list: its name's bytes and whether it has a password, and its button.
type Listed = Vec<((Vec<u8>, bool), gtk::Button)>;

struct View {
    source: Source,
    /// The Wi-Fi's line: its status where its description is, its switch at its end.
    wifi: ServiceLine,
    switch: gtk::Switch,
    /// Set while the switch is given what NetworkManager says, which its handler must not send.
    updating: Cell<bool>,
    /// A form went, or was sent, with the keyboard in it, which the Wi-Fi's line has since: what is typed on
    /// is the rest of it, a password or what comes before one.
    cut_short: Cell<Option<CutShort>>,
    why: gtk::Label,
    error: gtk::Label,
    /// Why the form of a network closed by itself: it is out of range, until it is back or the person goes on to
    /// something else here.
    left: gtk::Label,
    left_network: RefCell<Option<Vec<u8>>>,
    /// The networks in range, a section while the Wi-Fi is on, and its card.
    in_range: (gtk::Box, Group),
    nothing: Line,
    list: gtk::Box,
    listed: RefCell<Listed>,
    password: Password,
    hidden_line: ServiceLine,
    hidden_open: gtk::Button,
    hidden: Hidden,
    company: Company,
    details: DetailsView,
    /// The saved networks, a section and its card; under it, the question before one is forgotten.
    saved: (gtk::Box, Group),
    /// The saved connections listed, by path, each with the button that forgets it, its line and
    /// the label of its name.
    saved_rows: RefCell<Vec<SavedRow>>,
    forget: Forget,
    /// The cable: a section with its line, and the details of its connection under it.
    cable: (gtk::Box, Group),
    cable_line: ServiceLine,
    cable_details: DetailsView,
}

/// A saved connection in its list.
struct SavedRow {
    path: String,
    button: gtk::Button,
    root: gtk::Box,
    name: gtk::Label,
}

/// Where the hidden network's name and password are asked: below the list.
struct Hidden {
    root: gtk::Box,
    name: gtk::Entry,
    security: gtk::DropDown,
    /// The password's line, there unless the network has none.
    password_line: gtk::Box,
    password: gtk::Entry,
    reveal: gtk::ToggleButton,
    connect: gtk::Button,
    cancel: gtk::Button,
}

/// The question before a saved network is forgotten.
struct Forget {
    root: gtk::Box,
    title: gtk::Label,
    confirm: gtk::Button,
    cancel: gtk::Button,
    /// The connection asked about, by path.
    asked: RefCell<Option<String>>,
}

/// What the service says of a connection that is up, read only: one line each, cut with an
/// ellipsis, the whole in its tooltip.
struct DetailsView {
    section: gtk::Box,
    group: Group,
    lines: RefCell<Vec<gtk::Box>>,
    shown: RefCell<Option<network::Details>>,
}

/// Where a new network's password is asked: below the list.
struct Password {
    root: gtk::Box,
    title: gtk::Label,
    entry: gtk::Entry,
    reveal: gtk::ToggleButton,
    connect: gtk::Button,
    cancel: gtk::Button,
    /// The network asked about: its name's bytes, and whether its password may be of any length.
    asked: RefCell<Option<(Vec<u8>, bool)>>,
}

/// Puts the page on `column`, following NetworkManager on `system_bus`; without one, the service
/// is absent.
pub fn attach(column: &gtk::Box, system_bus: Option<&gio::DBusConnection>) {
    let view = Rc::new_cyclic(|weak: &Weak<View>| {
        let weak = weak.clone();
        View {
            source: Source::start(system_bus, move |source| {
                if let Some(view) = weak.upgrade() {
                    view.show(&source.shown());
                }
            }),
            wifi: ServiceLine::new("network-wireless-symbolic", &gettext("Wi-Fi"), ""),
            switch: gtk::Switch::builder().valign(gtk::Align::Center).build(),
            updating: Cell::new(false),
            cut_short: Cell::new(None),
            why: wrapped(),
            error: wrapped(),
            left: wrapped(),
            left_network: RefCell::default(),
            in_range: layout::section(&gettext("Redes ao alcance")),
            nothing: service::item(None, &gettext("Nenhuma rede ao alcance"), ""),
            list: gtk::Box::new(gtk::Orientation::Vertical, 0),
            listed: RefCell::default(),
            password: Password::new(),
            hidden_line: ServiceLine::new(
                "list-add-symbolic",
                &gettext("Rede oculta"),
                &gettext("Entra numa rede que não aparece na lista, pelo nome dela."),
            ),
            hidden_open: gtk::Button::with_label(&gettext("Entrar em uma rede oculta…")),
            hidden: Hidden::new(),
            company: Company::new(),
            details: DetailsView::new(&gettext("Detalhes do Wi-Fi")),
            saved: layout::section(&gettext("Redes salvas")),
            saved_rows: RefCell::default(),
            forget: Forget::new(),
            cable: layout::section(&gettext("Cabo")),
            cable_line: ServiceLine::new("network-wired-symbolic", &gettext("Cabo"), ""),
            cable_details: DetailsView::new(&gettext("Detalhes do cabo")),
        }
    });
    view.build(column);
    view.show(&view.source.shown());
    // one search of networks each time the page is shown, as the Ajustes rápidos ask one when
    // they open
    column.connect_map(glib::clone!(
        #[weak]
        view,
        move |_| view.source.scan()
    ));
    // the page lives as long as the window: its handlers hold it weakly
    column.connect_destroy(move |_| {
        let _ = &view;
    });
}

/// A form that opens in a card, set under the names of the lines above it.
fn form(root: &gtk::Box) {
    root.add_css_class("form-row");
}

/// A line of one row that the page's width never grows: cut with an ellipsis.
pub(crate) fn status_label() -> gtk::Label {
    let label = gtk::Label::builder()
        .xalign(0.0)
        .ellipsize(pango::EllipsizeMode::End)
        .build();
    label.add_css_class("card-description");
    label
}

/// A note that wraps, hidden until it has something to say.
pub(crate) fn wrapped() -> gtk::Label {
    let label = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .visible(false)
        .build();
    label.add_css_class("card-why");
    label
}

impl View {
    fn build(self: &Rc<Self>, column: &gtk::Box) {
        let name = gettext("Wi-Fi");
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
        let (section, group) = layout::section(&name);
        self.wifi.switch(&self.switch);
        self.wifi.line.text.append(&self.why);
        self.wifi.line.text.append(&self.error);
        self.wifi.line.text.append(&self.left);
        // told once, not to who comes back to the page later
        self.wifi.root().connect_unmap(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.say_left(None)
        ));
        // where the keyboard goes when the network it was on does
        holding(self.wifi.root());
        self.swallow_what_was_cut_short(column);
        (self.wifi.root()).update_property(&[gtk::accessible::Property::Label(&name)]);
        group.append(self.wifi.root());
        column.append(&section);

        // the networks in range, and what opens under them
        let group = &self.in_range.1;
        self.nothing.root.set_visible(false);
        group.append(&self.nothing.root);
        self.list.add_css_class("network-list");
        group.append(&self.list);
        self.password.build(self);
        form(&self.password.root);
        group.append(&self.password.root);
        self.hidden_open.set_valign(gtk::Align::Center);
        self.hidden_open.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.open_hidden()
        ));
        self.hidden_line.line.end.append(&self.hidden_open);
        group.append(self.hidden_line.root());
        self.hidden.build(self);
        form(&self.hidden.root);
        group.append(&self.hidden.root);
        self.company.build(self);
        form(&self.company.root);
        group.append(&self.company.root);
        self.in_range.0.set_visible(false);
        column.append(&self.in_range.0);
        column.append(&self.details.section);

        // the saved networks, and under them the question before one is forgotten
        self.saved.0.set_visible(false);
        column.append(&self.saved.0);
        self.forget.build(self);
        self.forget.root.add_css_class("card");
        self.saved.0.append(&self.forget.root);

        // the cable
        self.cable.1.append(self.cable_line.root());
        column.append(&self.cable.0);
        column.append(&self.cable_details.section);
    }

    /// What is typed on after its form went goes nowhere, as a letter on the page would start a search, which
    /// shows it: for as long as the keyboard stays on the Wi-Fi's line. The keys that go on in a form (Tab, the
    /// arrows) leave the line only once the person has stopped typing, and what is typed right after them
    /// still goes nowhere. Off the line a click anywhere, Esc and any key with Ctrl or Alt end it.
    fn swallow_what_was_cut_short(self: &Rc<Self>, page: &gtk::Box) {
        let keys = gtk::EventControllerKey::new();
        // before what has the keyboard by then
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |keys, key, _, held| {
                use gtk::gdk::{Key, KeyEvent, ModifierType};
                let Some(CutShort { last, typing }) = view.cut_short.get() else {
                    return glib::Propagation::Proceed;
                };
                let stopped = last.elapsed() >= STOPPED;
                if stopped && !(typing && view.wifi.root().is_focus()) {
                    view.cut_short.set(None);
                    return glib::Propagation::Proceed;
                }
                let modifier = (keys.current_event())
                    .and_then(|event| event.downcast::<KeyEvent>().ok())
                    .is_some_and(|key| key.is_modifier());
                if modifier
                    || key == Key::Escape
                    || held.intersects(ModifierType::CONTROL_MASK | ModifierType::ALT_MASK)
                {
                    // Esc, Ctrl+F or any other of them, away from the line: what comes next was asked for
                    if !modifier && !view.wifi.root().is_focus() {
                        view.cut_short.set(None);
                    }
                    return glib::Propagation::Proceed;
                }
                let last = Instant::now();
                match key {
                    Key::Tab | Key::ISO_Left_Tab | Key::Up | Key::Down if typing && !stopped => {
                        glib::Propagation::Stop
                    }
                    Key::Tab | Key::ISO_Left_Tab | Key::Up | Key::Down => {
                        view.cut_short.set(Some(CutShort { last, typing: false }));
                        glib::Propagation::Proceed
                    }
                    // on what the person moved to
                    Key::space | Key::Return | Key::KP_Enter if !typing => {
                        view.cut_short.set(None);
                        glib::Propagation::Proceed
                    }
                    _ => {
                        view.cut_short.set(Some(CutShort { last, typing: true }));
                        glib::Propagation::Stop
                    }
                }
            }
        ));
        let clicks = gtk::GestureClick::new();
        clicks.set_button(0);
        clicks.set_propagation_phase(gtk::PropagationPhase::Capture);
        clicks.connect_pressed(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_, _, _, _| {
                if !view.wifi.root().is_focus() {
                    view.cut_short.set(None);
                }
            }
        ));
        // on the window, as those keys may lead out of the page
        page.connect_root_notify(move |page| {
            if let Some(window) = page.root()
                && keys.widget().is_none()
            {
                window.add_controller(keys.clone());
                window.add_controller(clicks.clone());
            }
        });
        let focus = gtk::EventControllerFocus::new();
        focus.connect_leave(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| {
                // by something else than a key let through; and the window may have lost the keyboard, not the line
                if !view.wifi.root().is_focus() && view.cut_short.get().is_some_and(|cut| cut.typing) {
                    view.cut_short.set(None);
                }
            }
        ));
        self.wifi.root().add_controller(focus);
    }

    /// A form was sent and went: after an Enter in a field more may be on its way, after a click on Conectar
    /// nothing is.
    fn rest_after_sending(&self, by: Sent) {
        match by {
            Sent::Enter => self.rest_from_a_form(),
            Sent::Click => hold(self.wifi.root()),
        }
    }

    /// The form the keyboard was in went: the Wi-Fi's line has it, and what is typed on goes nowhere.
    fn rest_from_a_form(&self) {
        hold(self.wifi.root());
        self.cut_short.set(Some(CutShort { last: Instant::now(), typing: true }));
    }

    fn show(self: &Rc<Self>, shown: &Shown) {
        let forms = [&self.password.root, &self.hidden.root, &self.company.root];
        // asked of the window: a form has no focus child while the window is without the keyboard
        let focus = self.wifi.root().root().and_then(|window| window.focus());
        let typing = focus.is_some_and(|focus| forms.iter().any(|form| focus.is_ancestor(*form)));
        self.updating.set(true);
        self.switch.set_active(shown.on);
        self.updating.set(false);
        // without a Wi-Fi to switch, the line is dimmed and says why where its description is
        self.wifi.describe(&shown.status);
        self.wifi
            .unavailable((!shown.available).then_some(shown.status.as_str()));
        self.switch.set_sensitive(shown.available && shown.switchable);
        self.switch
            .set_tooltip_text((!shown.why.is_empty()).then_some(shown.why.as_str()));
        self.switch
            .update_property(&[gtk::accessible::Property::Description(&shown.why)]);
        note(&self.why, Some(&shown.why));
        note(&self.error, shown.error.as_deref());
        self.in_range.0.set_visible(shown.on);
        self.nothing
            .root
            .set_visible(shown.on && shown.networks.is_empty());
        let gone = |ssid: &[u8]| shown.on && !shown.networks.iter().any(|network| network.ssid == ssid);
        if (self.left_network.borrow().as_ref()).is_some_and(|ssid| !gone(ssid)) {
            self.say_left(None);
        }
        let mut left = None;
        // the field closes when its network leaves, stops being new, or cannot be joined
        let asked = self.password.asked.borrow().clone();
        if let Some((ssid, _)) = asked
            && !(shown.networks.iter()).any(|network| network.ssid == ssid && network.asks_password)
        {
            left = self.password.close();
        }
        // so does the company's form
        let asked = self.company.asked.borrow().clone();
        if let Some(ssid) = asked
            && !(shown.networks.iter()).any(|network| network.ssid == ssid && network.enterprise)
        {
            left = self.company.close();
        }
        self.show_networks(&shown.networks);

        // a hidden network is joined while the Wi-Fi is on and saving is free
        self.hidden_line.root().set_visible(shown.on);
        self.hidden_open.set_sensitive(shown.hidden);
        self.hidden_open
            .set_tooltip_text((!shown.hidden_why.is_empty()).then_some(shown.hidden_why.as_str()));
        (self.hidden_open).update_property(&[gtk::accessible::Property::Description(&shown.hidden_why)]);
        if !shown.hidden {
            self.hidden.close();
        }
        // the form the keyboard was in went
        if typing && !forms.iter().any(|form| form.get_visible()) {
            self.rest_from_a_form();
        }
        if let Some(ssid) = left.filter(|ssid| gone(ssid)) {
            self.say_left(Some(ssid));
        }
        self.details.show(shown.details.as_ref());
        self.show_saved(&shown.saved);

        // the cable is not there for a machine without a cable's device
        self.cable.0.set_visible(shown.cable.visible);
        self.cable_line.describe(&shown.cable.status);
        self.cable_line
            .unavailable(shown.cable.dimmed.then_some(shown.cable.status.as_str()));
        self.cable_details.show(shown.cable.details.as_ref());
    }

    /// Says on the Wi-Fi's line, and once to the screen reader, that the network went; or takes it away.
    fn say_left(&self, ssid: Option<Vec<u8>>) {
        let text = ssid.as_ref().map(|ssid| {
            // TRANSLATORS: why the form that asked a Wi-Fi network's password closed, {network} its name
            gettext("A rede {network} saiu do alcance.").replace("{network}", &network::name(ssid))
        });
        note(&self.left, text.as_deref());
        if let Some(text) = text {
            koema_shell::accessibility::announce(&self.left, &text);
        }
        self.left_network.replace(ssid);
    }

    /// The saved connections, to forget: made anew only when the connections change, and then the
    /// keyboard stays with its connection.
    fn show_saved(self: &Rc<Self>, saved: &[SavedShown]) {
        // asked before the section may be hidden, which takes the keyboard away
        let held = (self.saved_rows.borrow().iter())
            .find(|row| row.button.is_focus())
            .map(|row| row.path.clone());
        self.saved.0.set_visible(!saved.is_empty());
        // the question goes when its connection does
        let asked = self.forget.asked.borrow().clone();
        if asked.is_some_and(|path| !saved.iter().any(|saved| saved.path == path)) {
            self.forget.close();
        }
        let mut rows = self.saved_rows.borrow_mut();
        let same =
            rows.len() == saved.len() && rows.iter().zip(saved).all(|(row, saved)| row.path == saved.path);
        if !same {
            for row in rows.drain(..) {
                self.saved.1.remove(&row.root);
            }
            *rows = (saved.iter())
                .map(|saved| {
                    let line = service::item(Some("network-wireless-symbolic"), "", "");
                    line.name.set_use_markup(false);
                    line.name.set_ellipsize(pango::EllipsizeMode::End);
                    let button = gtk::Button::builder()
                        .child(&gtk::Label::new(Some(&gettext("Esquecer"))))
                        .build();
                    button.set_valign(gtk::Align::Center);
                    let path = saved.path.clone();
                    button.connect_clicked(glib::clone!(
                        #[weak(rename_to = view)]
                        self,
                        move |_| view.ask_forget(&path)
                    ));
                    line.end.append(&button);
                    self.saved.1.append(&line.root);
                    SavedRow {
                        path: saved.path.clone(),
                        button,
                        root: line.root,
                        name: line.name,
                    }
                })
                .collect();
        }
        for (row, saved) in rows.iter().zip(saved) {
            // plain text, whatever the name has in it
            row.name.set_label(&saved.name);
            // TRANSLATORS: the button that forgets a saved Wi-Fi network, {network} its name
            let label = gettext("Esquecer {network}").replace("{network}", &saved.name);
            row.button.update_property(&[
                gtk::accessible::Property::Label(&label),
                gtk::accessible::Property::Description(&saved.why),
            ]);
            row.button
                .set_tooltip_text((!saved.why.is_empty()).then_some(saved.why.as_str()));
            row.button.set_sensitive(saved.forgettable);
        }
        if let Some(path) = held.filter(|_| !same) {
            let row = rows.iter().find(|row| row.path == path);
            if !row.is_some_and(|row| row.button.grab_focus()) {
                hold(self.wifi.root());
            }
        }
    }

    /// A click on Esquecer: the question first, with the keyboard on its safe answer.
    fn ask_forget(&self, path: &str) {
        let shown = self.source.shown();
        let Some(saved) = shown
            .saved
            .iter()
            .find(|saved| saved.path == path && saved.forgettable)
        else {
            return;
        };
        self.password.close();
        self.hidden.close();
        self.company.close();
        self.forget.open(saved);
    }

    /// Esquecer, in the question: the source deletes the connection.
    fn forget(&self) {
        let Some(path) = self.forget.close() else { return };
        self.source.forget(&path);
        if self.hidden_open.is_sensitive() {
            self.hidden_open.grab_focus();
        }
    }

    /// Cancelar, and Esc, in the question: the keyboard back on the Esquecer of its network.
    fn give_up_forgetting(&self) {
        let Some(path) = self.forget.close() else { return };
        if let Some(row) = self.saved_rows.borrow().iter().find(|row| row.path == path) {
            row.button.grab_focus();
        }
    }

    /// A click on the hidden network's button: the form, with the keyboard on the name.
    fn open_hidden(&self) {
        self.cut_short.set(None);
        self.say_left(None);
        self.password.close();
        self.forget.close();
        self.company.close();
        self.hidden.open();
    }

    /// Conectar, and Enter: the name and the password go to the source, and the form goes.
    fn join_hidden(&self, by: Sent) {
        let (name, password) = (self.hidden.name.text(), self.hidden.password.text());
        let security = self.hidden.kind();
        if network::hidden_acceptable(&name, security, &password) {
            self.hidden.close();
            self.rest_after_sending(by);
            self.source.join_hidden(&name, security, &password);
        }
    }

    /// Cancelar, and Esc: the form goes, the keyboard back on its button.
    fn give_up_hidden(&self) {
        if self.hidden.close() {
            self.hidden_open.grab_focus();
        }
    }

    /// The list of networks. A button stays its network's wherever the signal takes that in the
    /// list, and so the keyboard stays on it; when the network with the keyboard goes, the Wi-Fi's
    /// line has it, as the next button would act on another one.
    fn show_networks(self: &Rc<Self>, networks: &[NetworkShown]) {
        keep_in_view(&self.list);
        let mut listed = self.listed.borrow_mut();
        let is =
            |key: &(Vec<u8>, bool), network: &NetworkShown| key.0 == network.ssid && key.1 == network.secured;
        listed.retain(|(key, button)| {
            let stays = networks.iter().any(|network| is(key, network));
            if !stays {
                if button.is_focus() {
                    hold(self.wifi.root());
                }
                self.list.remove(button);
            }
            stays
        });
        let mut last = None;
        let mut next = Listed::with_capacity(networks.len());
        for network in networks {
            let (key, button) = match listed.iter().position(|(key, _)| is(key, network)) {
                Some(at) => listed.swap_remove(at),
                None => ((network.ssid.clone(), network.secured), self.item(network)),
            };
            if button.prev_sibling() != last {
                self.list.reorder_child_after(&button, last.as_ref());
            }
            show_item(&button, network);
            last = Some(button.clone().upcast::<gtk::Widget>());
            next.push((key, button));
        }
        *listed = next;
    }

    /// A new button for `network`, last in the list.
    fn item(self: &Rc<Self>, network: &NetworkShown) -> gtk::Button {
        let button = item();
        let (ssid, secured) = (network.ssid.clone(), network.secured);
        button.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.clicked(&ssid, secured)
        ));
        self.list.append(&button);
        button
    }

    /// A click on a network: a new one with a password is asked its password here first;
    /// otherwise the source connects to it or leaves it.
    fn clicked(&self, ssid: &[u8], secured: bool) {
        self.cut_short.set(None);
        self.say_left(None);
        let networks = self.source.shown().networks;
        let asked = |network: &&NetworkShown| network.ssid == ssid && network.secured == secured;
        let asks = networks
            .iter()
            .find(|network| asked(network) && network.asks_password);
        let company = networks
            .iter()
            .find(|network| asked(network) && network.enterprise);
        if let Some(network) = asks {
            self.hidden.close();
            self.forget.close();
            self.company.close();
            self.password.open(network);
        } else if let Some(network) = company {
            self.hidden.close();
            self.forget.close();
            self.password.close();
            self.company.open(network);
        } else {
            self.password.close();
            self.company.close();
            self.source.click(ssid, secured);
        }
    }

    /// Conectar, and Enter: the login goes to the source, and the form goes.
    fn join_company(&self, by: Sent) {
        let Some(ssid) = self.company.asked.borrow().clone() else {
            return;
        };
        let form = self.company.form();
        if form.acceptable() {
            self.company.close();
            self.rest_after_sending(by);
            self.source.join_enterprise(&ssid, &form);
        }
    }

    /// Cancelar, and Esc: the form goes, the keyboard back on its network.
    fn give_up_company(&self) {
        let Some(ssid) = self.company.close() else { return };
        let listed = self.listed.borrow();
        if let Some((_, button)) = listed.iter().find(|(key, _)| key.0 == ssid && key.1) {
            button.grab_focus();
        }
    }

    /// Conectar, and Enter: the password goes to the source, and the field goes.
    fn join(&self, by: Sent) {
        let Some((ssid, any_length)) = self.password.asked.borrow().clone() else {
            return;
        };
        let password = self.password.entry.text();
        if network::acceptable(&password, any_length) {
            self.password.close();
            self.rest_after_sending(by);
            self.source.join(&ssid, &password);
        }
    }

    /// Cancelar, and Esc: the field goes, the keyboard back on its network.
    fn give_up(&self) {
        let Some(ssid) = self.password.close() else { return };
        let listed = self.listed.borrow();
        if let Some((_, button)) = listed.iter().find(|(key, _)| key.0 == ssid && key.1) {
            button.grab_focus();
        }
    }
}

/// Shows `text` on `note`, which is hidden while there is none.
pub(crate) fn note(note: &gtk::Label, text: Option<&str>) {
    let text = text.filter(|text| !text.is_empty());
    note.set_label(text.unwrap_or_default());
    note.set_visible(text.is_some());
}

/// [`note`] of why something was not saved, which the screen reader says: once for the changes the disk
/// refused together, whose askers are all told in one turn of the loop.
pub(crate) fn note_refused(label: &gtk::Label, reason: &str) {
    thread_local!(static SAID: RefCell<String> = const { RefCell::new(String::new()) });
    note(label, Some(reason));
    if SAID.replace(reason.to_owned()) == reason {
        return;
    }
    glib::idle_add_local_once(|| SAID.set(String::new()));
    koema_shell::accessibility::announce(label, reason);
}

/// A network's button: its icon, its name, a lock and its state.
fn item() -> gtk::Button {
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    content.append(&gtk::Image::new());
    let name = gtk::Label::builder()
        .hexpand(true)
        .xalign(0.0)
        .ellipsize(pango::EllipsizeMode::End)
        .build();
    content.append(&name);
    content.append(&gtk::Image::from_icon_name("changes-prevent-symbolic"));
    let state = gtk::Label::new(None);
    state.add_css_class("card-description");
    content.append(&state);
    let button = gtk::Button::builder().child(&content).build();
    button.add_css_class("flat");
    button.add_css_class("network-item");
    button
}

fn show_item(button: &gtk::Button, network: &NetworkShown) {
    let content = button.child().unwrap();
    let icon = content.first_child().and_downcast::<gtk::Image>().unwrap();
    let name = icon.next_sibling().and_downcast::<gtk::Label>().unwrap();
    let lock = name.next_sibling().and_downcast::<gtk::Image>().unwrap();
    let state = lock.next_sibling().and_downcast::<gtk::Label>().unwrap();
    icon.set_icon_name(Some(network.icon));
    // plain text, whatever the name has in it
    name.set_use_markup(false);
    name.set_label(&network.name);
    lock.set_visible(network.secured);
    state.set_label(&network.state);
    let with_password = gettext("com senha");
    // a company's network is joined from here: what the Ajustes rápidos say of it is not said
    let (why, company) = match network.enterprise {
        true => ("", gettext("de empresa")),
        false => (network.why.as_str(), String::new()),
    };
    let said: Vec<&str> = [
        network.state.as_str(),
        if network.secured { &with_password } else { "" },
        company.as_str(),
        why,
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect();
    button.update_property(&[
        gtk::accessible::Property::Label(&network.name),
        gtk::accessible::Property::Description(&said.join(". ")),
    ]);
    button.set_tooltip_text((!why.is_empty()).then_some(why));
    button.set_sensitive(network.clickable || network.enterprise);
    if network.in_use {
        button.add_css_class("connected");
    } else {
        button.remove_css_class("connected");
    }
}

impl Password {
    fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
        root.set_visible(false);
        let title = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        let entry = gtk::Entry::builder()
            .visibility(false)
            .input_purpose(gtk::InputPurpose::Password)
            .hexpand(true)
            .build();
        let reveal = gtk::ToggleButton::builder()
            .icon_name("view-reveal-symbolic")
            .tooltip_text(gettext("Mostrar a senha"))
            .build();
        reveal.update_property(&[gtk::accessible::Property::Label(&gettext("Mostrar a senha"))]);
        let typed = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        typed.append(&entry);
        typed.append(&reveal);
        let connect = gtk::Button::with_label(&gettext("Conectar"));
        connect.add_css_class("suggested-action");
        let cancel = gtk::Button::with_label(&gettext("Cancelar"));
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        buttons.set_halign(gtk::Align::End);
        buttons.append(&cancel);
        buttons.append(&connect);
        root.append(&title);
        root.append(&typed);
        root.append(&buttons);
        Self {
            root,
            title,
            entry,
            reveal,
            connect,
            cancel,
            asked: RefCell::default(),
        }
    }

    fn build(&self, view: &Rc<View>) {
        self.reveal.connect_toggled(glib::clone!(
            #[weak(rename_to = entry)]
            self.entry,
            move |reveal| entry.set_visibility(reveal.is_active())
        ));
        // Conectar only for what can be a password
        self.entry.connect_changed(glib::clone!(
            #[weak]
            view,
            move |entry| view.password.allow(&entry.text())
        ));
        self.entry.connect_activate(glib::clone!(
            #[weak]
            view,
            move |_| view.join(Sent::Enter)
        ));
        self.connect.connect_clicked(glib::clone!(
            #[weak]
            view,
            move |_| view.join(Sent::Click)
        ));
        self.cancel.connect_clicked(glib::clone!(
            #[weak]
            view,
            move |_| view.give_up()
        ));
        // Esc closes the field, not the Painel's search or anything else
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            view,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key != gtk::gdk::Key::Escape {
                    return glib::Propagation::Proceed;
                }
                view.give_up();
                glib::Propagation::Stop
            }
        ));
        self.root.add_controller(keys);
        // off the screen, with the Painel or otherwise: nothing typed stays
        self.root.connect_unmap(glib::clone!(
            #[weak]
            view,
            move |_| {
                view.password.close();
            }
        ));
    }

    /// Conectar only for what can be a password; dimmed, it says the rule.
    fn allow(&self, typed: &str) {
        let any_length = (self.asked.borrow().as_ref()).is_some_and(|asked| asked.1);
        let allowed = network::acceptable(typed, any_length);
        let rule = match (allowed, any_length) {
            (true, _) => String::new(),
            (false, true) => gettext("Digite a senha da rede"),
            (false, false) => gettext("A senha tem de 8 a 63 caracteres"),
        };
        self.connect.set_sensitive(allowed);
        self.connect.set_tooltip_text((!allowed).then_some(rule.as_str()));
        (self.connect).update_property(&[gtk::accessible::Property::Description(&rule)]);
    }

    /// Asks the password of `network`, with the keyboard on the entry.
    fn open(&self, network: &NetworkShown) {
        self.close();
        *self.asked.borrow_mut() = Some((network.ssid.clone(), network.sae_only));
        // TRANSLATORS: above the field that asks a Wi-Fi network's password, {network} its name
        let title = gettext("Senha de {network}").replace("{network}", &network.name);
        self.title.set_label(&title);
        (self.entry).update_property(&[gtk::accessible::Property::Label(&title)]);
        // TRANSLATORS: what a Wi-Fi password must be, shown in the empty field
        let hint = gettext("De 8 a 63 caracteres");
        (self.entry).set_placeholder_text((!network.sae_only).then_some(hint.as_str()));
        self.allow("");
        self.root.set_visible(true);
        self.entry.grab_focus();
    }

    /// Closes the field and empties it; the network it asked about, if it was open.
    fn close(&self) -> Option<Vec<u8>> {
        self.entry.set_text("");
        self.reveal.set_active(false);
        let (ssid, _) = self.asked.take()?;
        self.root.set_visible(false);
        Some(ssid)
    }
}

/// An entry that hides what is typed, and the button that shows it while asked to.
pub(crate) fn secret_line() -> (gtk::Box, gtk::Entry, gtk::ToggleButton) {
    let entry = gtk::Entry::builder()
        .visibility(false)
        .input_purpose(gtk::InputPurpose::Password)
        .hexpand(true)
        .build();
    let reveal = gtk::ToggleButton::builder()
        .icon_name("view-reveal-symbolic")
        .tooltip_text(gettext("Mostrar a senha"))
        .build();
    reveal.update_property(&[gtk::accessible::Property::Label(&gettext("Mostrar a senha"))]);
    reveal.connect_toggled(glib::clone!(
        #[weak]
        entry,
        move |reveal| entry.set_visibility(reveal.is_active())
    ));
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    line.append(&entry);
    line.append(&reveal);
    (line, entry, reveal)
}

/// Esc, on `root`, does `then`, and goes no further: not to the Painel's search or anything else.
pub(crate) fn escape(root: &gtk::Box, then: impl Fn() + 'static) {
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key != gtk::gdk::Key::Escape {
            return glib::Propagation::Proceed;
        }
        then();
        glib::Propagation::Stop
    });
    root.add_controller(keys);
}

impl Hidden {
    fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
        root.set_visible(false);
        let title = gtk::Label::builder()
            .label(gettext("Rede oculta"))
            .xalign(0.0)
            .build();
        let name = gtk::Entry::builder()
            .placeholder_text(gettext("Nome da rede"))
            .hexpand(true)
            .build();
        name.update_property(&[gtk::accessible::Property::Label(&gettext("Nome da rede"))]);
        let security =
            gtk::DropDown::from_strings(&[&gettext("Sem senha"), &gettext("WPA e WPA2"), &gettext("WPA3")]);
        security.update_property(&[gtk::accessible::Property::Label(&gettext("Proteção"))]);
        let (password_line, password, reveal) = secret_line();
        password.update_property(&[gtk::accessible::Property::Label(&gettext("Senha da rede oculta"))]);
        // TRANSLATORS: shown in the empty password field of a hidden Wi-Fi network
        password.set_placeholder_text(Some(&gettext("Senha")));
        let connect = gtk::Button::with_label(&gettext("Conectar"));
        connect.add_css_class("suggested-action");
        let cancel = gtk::Button::with_label(&gettext("Cancelar"));
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        buttons.set_halign(gtk::Align::End);
        buttons.append(&cancel);
        buttons.append(&connect);
        root.append(&title);
        root.append(&name);
        root.append(&security);
        root.append(&password_line);
        root.append(&buttons);
        Self {
            root,
            name,
            security,
            password_line,
            password,
            reveal,
            connect,
            cancel,
        }
    }

    fn build(&self, view: &Rc<View>) {
        for entry in [&self.name, &self.password] {
            entry.connect_changed(glib::clone!(
                #[weak]
                view,
                move |_| view.hidden.allow()
            ));
            entry.connect_activate(glib::clone!(
                #[weak]
                view,
                move |_| view.join_hidden(Sent::Enter)
            ));
        }
        self.security.connect_selected_notify(glib::clone!(
            #[weak]
            view,
            move |_| {
                let hidden = &view.hidden;
                let has_password = hidden.kind() != Security::Open;
                hidden.password_line.set_visible(has_password);
                if !has_password {
                    hidden.password.set_text("");
                    hidden.reveal.set_active(false);
                }
                hidden.allow();
            }
        ));
        self.connect.connect_clicked(glib::clone!(
            #[weak]
            view,
            move |_| view.join_hidden(Sent::Click)
        ));
        self.cancel.connect_clicked(glib::clone!(
            #[weak]
            view,
            move |_| view.give_up_hidden()
        ));
        escape(
            &self.root,
            glib::clone!(
                #[weak]
                view,
                move || view.give_up_hidden()
            ),
        );
        // off the screen, with the Painel or otherwise: nothing typed stays
        self.root.connect_unmap(glib::clone!(
            #[weak]
            view,
            move |_| {
                view.hidden.close();
            }
        ));
    }

    fn kind(&self) -> Security {
        match self.security.selected() {
            0 => Security::Open,
            2 => Security::Wpa3,
            _ => Security::Wpa,
        }
    }

    /// Conectar only for what can be a name and a password; dimmed, it says the rule.
    fn allow(&self) {
        let (name, password, security) = (self.name.text(), self.password.text(), self.kind());
        let rule = if !network::hidden_name_acceptable(&name) {
            match name.len() > network::MAX_SSID {
                true => gettext("O nome tem até 32 bytes"),
                false => gettext("Digite o nome da rede"),
            }
        } else if network::hidden_acceptable(&name, security, &password) {
            String::new()
        } else if security == Security::Wpa {
            gettext("A senha tem de 8 a 63 caracteres")
        } else {
            gettext("Digite a senha da rede")
        };
        self.connect.set_sensitive(rule.is_empty());
        self.connect
            .set_tooltip_text((!rule.is_empty()).then_some(rule.as_str()));
        (self.connect).update_property(&[gtk::accessible::Property::Description(&rule)]);
    }

    /// Opens the form, empty and with the usual protection, with the keyboard on the name.
    fn open(&self) {
        self.close();
        self.root.set_visible(true);
        self.allow();
        self.name.grab_focus();
    }

    /// Closes the form and empties it; whether it was open.
    fn close(&self) -> bool {
        self.name.set_text("");
        self.password.set_text("");
        self.reveal.set_active(false);
        // WPA and WPA2, the usual one
        self.security.set_selected(1);
        self.password_line.set_visible(true);
        let was_open = self.root.is_visible();
        self.root.set_visible(false);
        was_open
    }
}

impl Forget {
    fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
        root.set_visible(false);
        let title = gtk::Label::builder().xalign(0.0).wrap(true).build();
        let note = gtk::Label::builder()
            .label(gettext("A senha salva dela também será apagada."))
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

    /// Asks about `saved`, with the keyboard on Cancelar: nothing is forgotten by a stray Enter.
    fn open(&self, saved: &SavedShown) {
        self.close();
        *self.asked.borrow_mut() = Some(saved.path.clone());
        // TRANSLATORS: asks whether to forget a saved Wi-Fi network, {network} its name
        let title = gettext("Esquecer {network}?").replace("{network}", &saved.name);
        self.title.set_use_markup(false);
        self.title.set_label(&title);
        self.root.set_visible(true);
        self.cancel.grab_focus();
    }

    /// Closes the question; the connection it asked about, if it was open.
    fn close(&self) -> Option<String> {
        let path = self.asked.take()?;
        self.root.set_visible(false);
        Some(path)
    }
}

impl DetailsView {
    fn new(title: &str) -> Self {
        let (section, group) = layout::section(title);
        section.set_visible(false);
        Self {
            section,
            group,
            lines: RefCell::default(),
            shown: RefCell::default(),
        }
    }

    /// Shows `details`, or nothing; the lines are made anew only when they change.
    fn show(&self, details: Option<&network::Details>) {
        if self.shown.borrow().as_ref() == details {
            return;
        }
        *self.shown.borrow_mut() = details.cloned();
        for line in self.lines.borrow_mut().drain(..) {
            self.group.remove(&line);
        }
        let Some(details) = details else {
            self.section.set_visible(false);
            return;
        };
        let lines = [
            (gettext("Endereço IPv4"), &details.ipv4),
            (gettext("Endereço IPv6"), &details.ipv6),
            (gettext("Roteador"), &details.gateway),
            (gettext("DNS"), &details.dns),
        ];
        for (key, values) in lines.iter().filter(|(_, values)| !values.is_empty()) {
            let all = values.join(", ");
            let line = service::item(None, key, &all);
            // plain text, cut with an ellipsis: the whole is in the tooltip
            line.description.set_use_markup(false);
            line.description.set_ellipsize(pango::EllipsizeMode::End);
            line.description.set_tooltip_text(Some(&all));
            self.group.append(&line.root);
            self.lines.borrow_mut().push(line.root);
        }
        self.section.set_visible(true);
    }
}

/// One field of the company's form: its label and its entry, with what goes beside it.
struct Row {
    root: gtk::Box,
    entry: gtk::Entry,
    /// Of a secret: the button that shows it while asked to.
    reveal: Option<gtk::ToggleButton>,
}

/// A label above what it names, as one line of the form.
pub(crate) fn labelled(text: &str, what: &impl IsA<gtk::Widget>) -> gtk::Box {
    let line = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let label = gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .ellipsize(pango::EllipsizeMode::End)
        .build();
    label.add_css_class("card-description");
    line.append(&label);
    line.append(what);
    line
}

/// Where a company's login is asked: below the list. The method chosen changes the fields; the
/// secrets are the entries' text and nothing else, emptied when the form closes and when it
/// leaves the screen.
struct Company {
    root: gtk::Box,
    title: gtk::Label,
    eap: gtk::DropDown,
    rows: Vec<(Field, Row)>,
    inner: gtk::DropDown,
    inner_line: gtk::Box,
    provisioning: gtk::DropDown,
    provisioning_line: gtk::Box,
    /// "Não conferir o servidor", for a method that checks it, with no network certificate.
    unverified: gtk::CheckButton,
    /// The danger of not checking it, while it is checked.
    unverified_why: gtk::Label,
    /// Why Conectar is not free, or nothing.
    rule: gtk::Label,
    connect: gtk::Button,
    cancel: gtk::Button,
    /// The network asked about: its name's bytes.
    asked: RefCell<Option<Vec<u8>>>,
}

impl Company {
    fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
        root.set_visible(false);
        let title = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        root.append(&title);
        let eap = gtk::DropDown::from_strings(&Eap::ALL.map(Eap::label));
        eap.update_property(&[gtk::accessible::Property::Label(&gettext("Método"))]);
        root.append(&labelled(&gettext("Método"), &eap));
        // the order of the fields is the order the form is read in
        let order = [
            Field::Identity,
            Field::AnonymousIdentity,
            Field::Password,
            Field::CaCert,
            Field::ClientCert,
            Field::PrivateKey,
            Field::PrivateKeyPassword,
            Field::PacFile,
        ];
        let rows: Vec<(Field, Row)> = order.into_iter().map(|field| (field, Self::row(field))).collect();
        // the inner method goes after the password, the provisioning before the files
        let inner = gtk::DropDown::from_strings(&[]);
        inner.update_property(&[gtk::accessible::Property::Label(&gettext("Autenticação interna"))]);
        let inner_line = labelled(&gettext("Autenticação interna"), &inner);
        let labels = Provisioning::ALL.map(|kind| kind.label());
        let provisioning =
            gtk::DropDown::from_strings(&labels.iter().map(String::as_str).collect::<Vec<_>>());
        provisioning.update_property(&[gtk::accessible::Property::Label(&gettext("Provisionamento"))]);
        let provisioning_line = labelled(&gettext("Provisionamento"), &provisioning);
        for (field, row) in &rows {
            root.append(&row.root);
            if *field == Field::Password {
                root.append(&inner_line);
            }
            if *field == Field::PrivateKeyPassword {
                root.append(&provisioning_line);
            }
        }
        let unverified = gtk::CheckButton::with_label(&gettext("Não conferir o servidor"));
        root.append(&unverified);
        let unverified_why = wrapped();
        root.append(&unverified_why);
        let rule = wrapped();
        root.append(&rule);
        let connect = gtk::Button::with_label(&gettext("Conectar"));
        connect.add_css_class("suggested-action");
        let cancel = gtk::Button::with_label(&gettext("Cancelar"));
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        buttons.set_halign(gtk::Align::End);
        buttons.append(&cancel);
        buttons.append(&connect);
        root.append(&buttons);
        Self {
            root,
            title,
            eap,
            rows,
            inner,
            inner_line,
            provisioning,
            provisioning_line,
            unverified,
            unverified_why,
            rule,
            connect,
            cancel,
            asked: RefCell::default(),
        }
    }

    fn row(field: Field) -> Row {
        let label = field.label();
        let (line, entry, reveal) = match field.is_secret() {
            true => {
                let (line, entry, reveal) = secret_line();
                (line, entry, Some(reveal))
            }
            false => {
                let entry = gtk::Entry::builder().hexpand(true).build();
                (gtk::Box::new(gtk::Orientation::Horizontal, 6), entry, None)
            }
        };
        entry.set_width_chars(1);
        entry.update_property(&[gtk::accessible::Property::Label(&label)]);
        if reveal.is_none() {
            line.append(&entry);
        }
        if field.is_path() {
            // a path may be typed or pasted; the button asks the file chooser for it
            entry.set_placeholder_text(Some(&gettext("Caminho do arquivo")));
            let choose = gtk::Button::builder()
                .child(&gtk::Label::new(Some(&gettext("Escolher…"))))
                .build();
            // TRANSLATORS: the button that opens the file chooser, {field} what the file is
            let name = gettext("{field}: escolher arquivo").replace("{field}", &label);
            choose.update_property(&[gtk::accessible::Property::Label(&name)]);
            choose.connect_clicked(glib::clone!(
                #[weak]
                entry,
                move |button| choose_file(button, &entry)
            ));
            line.append(&choose);
        }
        Row {
            root: labelled(&label, &line),
            entry,
            reveal,
        }
    }

    fn build(&self, view: &Rc<View>) {
        for (_, row) in &self.rows {
            row.entry.connect_changed(glib::clone!(
                #[weak]
                view,
                move |_| view.company.allow()
            ));
            row.entry.connect_activate(glib::clone!(
                #[weak]
                view,
                move |_| view.join_company(Sent::Enter)
            ));
        }
        self.eap.connect_selected_notify(glib::clone!(
            #[weak]
            view,
            move |_| view.company.layout()
        ));
        self.unverified.connect_toggled(glib::clone!(
            #[weak]
            view,
            move |_| view.company.allow()
        ));
        for list in [&self.inner, &self.provisioning] {
            list.connect_selected_notify(glib::clone!(
                #[weak]
                view,
                move |_| view.company.allow()
            ));
        }
        self.connect.connect_clicked(glib::clone!(
            #[weak]
            view,
            move |_| view.join_company(Sent::Click)
        ));
        self.cancel.connect_clicked(glib::clone!(
            #[weak]
            view,
            move |_| view.give_up_company()
        ));
        escape(
            &self.root,
            glib::clone!(
                #[weak]
                view,
                move || view.give_up_company()
            ),
        );
        // off the screen, with the Painel or otherwise: nothing typed stays
        self.root.connect_unmap(glib::clone!(
            #[weak]
            view,
            move |_| {
                view.company.close();
            }
        ));
    }

    fn method(&self) -> Eap {
        Eap::ALL[(self.eap.selected() as usize).min(Eap::ALL.len() - 1)]
    }

    /// What is typed, for the method chosen.
    fn form(&self) -> Form {
        let mut form = Form::new(self.method());
        form.inner = self.inner.selected() as usize;
        form.provisioning = Provisioning::ALL[(self.provisioning.selected() as usize).min(3)];
        for (field, row) in &self.rows {
            form.set(*field, &row.entry.text());
        }
        form.unverified = self.unverified.is_active();
        form
    }

    /// Shows the fields of the method chosen, and its inner methods.
    fn layout(&self) {
        let eap = self.method();
        for (field, row) in &self.rows {
            row.root.set_visible(eap.fields().contains(field));
        }
        let labels: Vec<&str> = eap.inners().iter().map(|inner| inner.label).collect();
        self.inner.set_model(Some(&gtk::StringList::new(&labels)));
        self.inner_line.set_visible(!labels.is_empty());
        self.provisioning_line.set_visible(eap.provisions());
        self.allow();
    }

    /// Conectar only for what can be sent; dimmed, it says the rule.
    fn allow(&self) {
        let form = self.form();
        // with no network certificate the system's trusted ones check the server; not checking
        // it is a choice made on purpose, said with its danger
        let unchecked = form.checks_server() && form.ca_cert.is_empty();
        self.unverified.set_visible(unchecked);
        let why = (unchecked && form.unverified).then(|| {
            gettext("Sem conferir o servidor, uma rede falsa com o mesmo nome pode pegar a sua senha.")
        });
        note(&self.unverified_why, why.as_deref());
        let rule = form.rule();
        self.connect.set_sensitive(rule.is_none());
        let text = rule.unwrap_or_default();
        note(&self.rule, Some(&text));
        self.connect
            .set_tooltip_text((!text.is_empty()).then_some(text.as_str()));
        (self.connect).update_property(&[gtk::accessible::Property::Description(&text)]);
    }

    /// Asks the login of `network`, with the keyboard on the first field.
    fn open(&self, network: &NetworkShown) {
        self.close();
        *self.asked.borrow_mut() = Some(network.ssid.clone());
        // TRANSLATORS: above the form of a company's Wi-Fi network, {network} its name
        let title = gettext("Rede de empresa: {network}").replace("{network}", &network.name);
        self.title.set_use_markup(false);
        self.title.set_label(&title);
        self.layout();
        self.root.set_visible(true);
        self.rows[0].1.entry.grab_focus();
    }

    /// Closes the form and empties it; the network it asked about, if it was open.
    fn close(&self) -> Option<Vec<u8>> {
        for (_, row) in &self.rows {
            row.entry.set_text("");
            if let Some(reveal) = &row.reveal {
                reveal.set_active(false);
            }
        }
        // PEAP, the usual one, with its usual inner method
        self.eap.set_selected(0);
        self.inner.set_selected(0);
        self.provisioning.set_selected(1);
        self.unverified.set_active(false);
        let ssid = self.asked.take()?;
        self.root.set_visible(false);
        Some(ssid)
    }
}

/// The file chooser, which puts the path of the file chosen in `entry`.
fn choose_file(button: &gtk::Button, entry: &gtk::Entry) {
    let window = button.root().and_downcast::<gtk::Window>();
    let dialog = gtk::FileDialog::builder()
        .title(gettext("Escolher o arquivo"))
        .build();
    dialog.open(
        window.as_ref(),
        gio::Cancellable::NONE,
        glib::clone!(
            #[weak]
            entry,
            move |file| {
                if let Some(path) = file.ok().and_then(|file| file.path()) {
                    entry.set_text(&path.to_string_lossy());
                }
            }
        ),
    );
}

//! The window where the Koema asks a password: an administrator's for polkit, or the one the
//! keyring or gpg asks for ([`prompter`]). A layer surface on the Overlay layer over every
//! monitor's content, with the keyboard to itself, and a card in the middle in the Tema's words
//! (`.password-backdrop`, `.password-window`). It shows what the two sources are asking, one
//! request at a time, and answers through them; the password is only ever the entry's text,
//! which goes to the source and is erased at once.
//!
//! Any program of the session can ask by [`prompter`], in any words, so its card
//! (`.session-password`) does not look like the administrator's: a key over centred texts, not a
//! padlock beside them. The title is the asker's too, so a line of ours, below every text of the
//! asker's but the buttons' and never out of sight, says that it is not the administrator's; and so does the
//! window's description, for a screen reader.

use crate::bar;
use koema_shell::accessibility::icon_follows_text;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    time::Duration,
};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use koema_shell::{
    clock,
    notifications::dbus::{NAME, PATH},
    polkit::{
        account,
        dbus::{Asking, Environment, Source, wipe},
    },
    prompter,
};

/// What the window has asked for the Tema's rules: a name for each part.
const BACKDROP: &str = "password-backdrop";
const CARD: &str = "password-window";
/// In both Adwaita and Breeze, as an action's own icon may be in neither.
const GENERIC_ICON: &str = "system-lock-screen-symbolic";
/// Of a password that is not the administrator's: a key, in both too.
const KEY_ICON: &str = "dialog-password-symbolic";

/// The key of the Aviso's button that lets the requests in again.
const RESUME: &str = "voltar";

/// Under every Tema: one written before this window existed still leaves it legible.
const FALLBACK_CSS: &str = ".password-backdrop { background: rgba(0, 0, 0, 0.45); } \
    .password-window { padding: 18px; border-radius: 12px; background: rgb(26, 31, 39); color: rgb(241, 244, 248); }";

/// The two that ask.
#[derive(Clone)]
struct Sources {
    polkit: Source,
    session: prompter::Source,
    /// Where the Aviso of the stopped requests goes, and the last one's id.
    bus: Option<gio::DBusConnection>,
    aviso: Rc<Cell<u32>>,
}

/// Which request a window is for.
#[derive(Clone, PartialEq, Eq)]
enum Key {
    /// polkitd's cookie.
    Admin(String),
    Session(u64),
}

/// What is being asked now.
enum Asked {
    Admin(Asking),
    Session(prompter::Asking),
}

impl Asked {
    fn key(&self) -> Key {
        match self {
            Self::Admin(asking) => Key::Admin(asking.request.cookie.clone()),
            Self::Session(asking) => Key::Session(asking.id),
        }
    }
}

impl Sources {
    /// What is asked now: the request of `current` until it ends, then an administrator's first.
    fn asked(&self, current: Option<&Key>) -> Option<Asked> {
        let admin = self.polkit.asking().map(Asked::Admin);
        let session = self.session.asking().map(Asked::Session);
        match current {
            Some(Key::Session(id))
                if session
                    .as_ref()
                    .is_some_and(|asked| asked.key() == Key::Session(*id)) =>
            {
                session
            }
            _ => admin.or(session),
        }
    }

    /// Whether the request `key`, shown until now, was ended by its asker and not by the person.
    fn take_withdrawn(&self, key: &Key) -> bool {
        match key {
            Key::Admin(cookie) => self.polkit.take_withdrawn(cookie),
            Key::Session(id) => self.session.take_withdrawn(*id),
        }
    }

    /// The person gives up the request `key`.
    fn cancel(&self, key: &Key) {
        match key {
            Key::Admin(_) => self.polkit.cancel(),
            Key::Session(_) => self.session.cancel(),
        }
    }

    /// The person stops the session's requests for a while: an Aviso says until when, with the
    /// way back.
    fn stop(&self) {
        self.session.stop();
        let Some(bus) = self.bus.clone() else { return };
        let until = glib::DateTime::now_local()
            .and_then(|now| now.add_seconds(prompter::PAUSE.as_secs_f64()))
            .map(|until| clock::text(&until, bar::clock::format()))
            .unwrap_or_default();
        // the format may have the date in a second line
        let until = until.lines().next().unwrap_or_default();
        // TRANSLATORS: an Aviso; {hora} is a time of the day, as 14:35
        let summary = gettext("Pedidos de senha parados até as {hora}").replace("{hora}", until);
        // TRANSLATORS: a button of the Aviso of the stopped password requests
        let actions = vec![RESUME.to_owned(), gettext("Voltar a receber")];
        let hints = HashMap::<String, glib::Variant>::new();
        let args = ("Koema Shell", 0u32, KEY_ICON, summary, "", actions, hints, -1i32).to_variant();
        let aviso = self.aviso.clone();
        glib::spawn_future_local(async move {
            let flags = gio::DBusCallFlags::NO_AUTO_START;
            let told = bus.call_future(Some(NAME), PATH, NAME, "Notify", Some(&args), None, flags, 2000);
            match told.await.map(|reply| reply.get::<(u32,)>()) {
                Ok(id) => aviso.set(id.map_or(0, |(id,)| id)),
                Err(error) => eprintln!("Koema Shell: Notify: {error}"),
            }
        });
    }

    /// Hears the way back of the last Aviso, for as long as the Shell runs. Only the Avisos' own
    /// server is heard: a program that insists must not undo the stop.
    fn hear_resume(&self) {
        let Some(bus) = &self.bus else { return };
        let (session, aviso) = (self.session.clone(), self.aviso.clone());
        std::mem::forget(bus.subscribe_to_signal(
            Some(NAME),
            Some(NAME),
            Some("ActionInvoked"),
            Some(PATH),
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| {
                let pressed = signal.parameters.get::<(u32, String)>();
                if pressed.is_some_and(|(id, key)| id != 0 && id == aviso.get() && key == RESUME) {
                    session.resume();
                }
            },
        ));
    }
}

/// How long after its window comes the button that stops the requests takes no press: the second
/// click of a double click comes in half a second at most.
const TOO_SOON: std::time::Duration = std::time::Duration::from_secs(1);

struct Shown {
    window: gtk::ApplicationWindow,
    key: Key,
    prompt: gtk::Label,
    entry: gtk::Entry,
    /// What went wrong, or that the request is over.
    message: gtk::Label,
    /// That another request waits, in a window whose own is over.
    another: gtk::Label,
    authenticate: gtk::Button,
    cancel: gtk::Button,
    card: Card,
    /// The request ended by itself: the window only says so, until the person leaves it.
    over: Cell<bool>,
    /// It has said that another request waits: they may come and go in a loop behind it.
    said_another: Cell<bool>,
    /// The try whose words the administrator's window said last.
    said_in: Cell<u32>,
}

/// What only one of the two cards has.
enum Card {
    Admin {
        users: gtk::DropDown,
        /// The uids of the dropdown's rows.
        uids: Vec<u32>,
    },
    Session {
        title: gtk::Label,
        text: gtk::Label,
        description: gtk::Label,
        repeat_prompt: gtk::Label,
        repeat: gtk::Entry,
        choice: gtk::CheckButton,
    },
}

thread_local! {
    static SHOWN: RefCell<Option<Rc<Shown>>> = const { RefCell::new(None) };
    static SOURCES: RefCell<Option<Sources>> = const { RefCell::new(None) };
    static FALLBACK: gtk::CssProvider = {
        let provider = gtk::CssProvider::new();
        provider.load_from_string(FALLBACK_CSS);
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_FALLBACK);
        }
        provider
    };
}

/// Starts the session's polkit agent on `system_bus`, with `helper`, and the prompter of the
/// keyring and gpg on `session_bus`, both only in the Koema's own session, and shows what they ask.
pub fn start(
    app: &gtk::Application,
    system_bus: Option<&gio::DBusConnection>,
    session_bus: Option<&gio::DBusConnection>,
    helper: Box<dyn koema_shell::polkit::Helper>,
    report: impl Fn(Option<String>) + 'static,
) {
    FALLBACK.with(|_| ());
    let environment = Environment::from_env();
    let session_bus = session_bus.filter(|_| koema_shell::polkit::in_koema(environment.desktop.as_deref()));
    let of = app.clone();
    let polkit = Source::start(system_bus, environment, helper, move |_| follow(&of), report);
    let of = app.clone();
    let session = session_bus.map(|bus| prompter::Source::start(bus, move || follow(&of)));
    let sources = Sources {
        polkit,
        session: session.unwrap_or_default(),
        bus: session_bus.cloned(),
        aviso: Rc::default(),
    };
    sources.hear_resume();
    SOURCES.set(Some(sources));
}

/// Brings the window to what is asked now. One whose request its asker ended by itself stays
/// until the person leaves it: they may be typing the password, and the rest of it must not go to a
/// window behind.
fn follow(app: &gtk::Application) {
    let Some(sources) = SOURCES.with_borrow(Clone::clone) else {
        return;
    };
    let current = SHOWN.with_borrow(|shown| shown.clone());
    if let Some(shown) = &current {
        if shown.over.get() {
            return say_another(shown, &sources); // `leave` comes back to what is asked
        }
        let asked = sources
            .asked(Some(&shown.key))
            .is_some_and(|asked| asked.key() == shown.key);
        if !asked && sources.take_withdrawn(&shown.key) {
            return stay(shown, &sources);
        }
    }
    show(app, &sources, current);
}

/// Shows what is asked, in `current` if that is its window, or in a new one.
fn show(app: &gtk::Application, sources: &Sources, current: Option<Rc<Shown>>) {
    let Some(asked) = sources.asked(current.as_ref().map(|shown| &shown.key)) else {
        SHOWN.take();
        if let Some(shown) = current {
            shown.empty();
            shown.window.destroy();
        }
        return;
    };
    let shown = match current {
        Some(shown) if shown.key == asked.key() => shown,
        old => {
            let shown = Rc::new(match &asked {
                Asked::Admin(asking) => build(app, sources, asking),
                Asked::Session(asking) => build_session(app, sources, asking),
            });
            SHOWN.set(Some(shown.clone()));
            if let Some(old) = old {
                // it does nothing more, but keeps the keyboard until the new one has it; not for
                // long, as that one may not get it (the session locked, or on another monitor)
                old.window.set_sensitive(false);
                old.empty();
                let window = old.window.clone();
                glib::timeout_add_local_once(Duration::from_secs(1), move || window.destroy());
                shown.window.connect_is_active_notify(move |window| {
                    if window.is_active() {
                        old.window.destroy();
                    }
                });
            }
            shown.window.present();
            shown
        }
    };
    match &asked {
        Asked::Admin(asking) => update(&shown, asking),
        Asked::Session(asking) => update_session(&shown, asking),
    }
}

impl Shown {
    /// Erases what is typed.
    fn empty(&self) {
        self.entry.set_text("");
        if let Card::Session { repeat, .. } = &self.card {
            repeat.set_text("");
        }
    }
}

/// The request of `shown` is over: the window says so, and drops what is typed until the person
/// presses Esc or Cancelar.
fn stay(shown: &Shown, sources: &Sources) {
    shown.over.set(true);
    // before it is emptied: nothing is typed in it from here on
    shown.entry.set_editable(false);
    shown.empty();
    shown.prompt.set_visible(false);
    match &shown.card {
        Card::Admin { users, .. } => users.set_sensitive(false),
        Card::Session {
            repeat_prompt,
            repeat,
            choice,
            ..
        } => {
            repeat_prompt.set_visible(false);
            repeat.set_visible(false);
            choice.set_visible(false);
            // what it asked for stays out of the way of a question with none
            shown.entry.set_visible(true);
        }
    }
    shown.authenticate.set_sensitive(false);
    // the keyboard stays on an entry of passwords: a screen reader says no letter typed there
    shown.entry.set_sensitive(true);
    shown.entry.grab_focus();
    let said = gettext("Foi cancelado.");
    shown.message.set_label(&said);
    shown.message.set_visible(true);
    koema_shell::accessibility::say(&said);
    say_another(shown, sources);
    // no key reaches the entry any more: only a test makes it answer, with a letter in it (empty, it
    // answers nothing for that alone), for what it would answer
    #[cfg(feature = "test-server")]
    if std::env::var_os("KOEMA_TEST_CANCELLED_ANSWERS").is_some() {
        let entry = shown.entry.downgrade();
        glib::timeout_add_local(Duration::from_millis(50), move || match entry.upgrade() {
            Some(entry) => {
                entry.set_text("x");
                entry.emit_activate();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
    }
}

/// Says in `shown`, whose request is over, whether another one waits for it to be left.
fn say_another(shown: &Shown, sources: &Sources) {
    let waits = sources.asked(None).is_some();
    if waits && !shown.said_another.replace(true) {
        koema_shell::accessibility::say(&shown.another.label());
    }
    shown.another.set_visible(waits);
}

/// The window whose request is over goes, and the next request, if any, is shown.
fn leave(app: &gtk::Application, sources: &Sources) {
    let current = SHOWN.take();
    if matches!(current.as_deref(), Some(Shown { key: Key::Session(_), .. })) {
        sources.session.left_withdrawn();
    }
    show(app, sources, current);
}

/// Whether the window shown only waits for the person to leave it.
fn is_over() -> bool {
    SHOWN.with_borrow(|shown| shown.as_ref().is_some_and(|shown| shown.over.get()))
}

/// The surface that covers the monitor and has the keyboard to itself; `title` is what a screen
/// reader says of it.
fn surface(app: &gtk::Application, title: &str) -> gtk::ApplicationWindow {
    let window = gtk::ApplicationWindow::new(app);
    window.init_layer_shell(); // before the window is realised
    window.set_layer(Layer::Overlay);
    window.set_namespace(Some("koema-password"));
    for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
        window.set_anchor(edge, true);
    }
    window.set_exclusive_zone(-1);
    window.set_keyboard_mode(KeyboardMode::Exclusive);
    window.remove_css_class("background");
    window.set_title(Some(title));
    window
}

/// Puts `children` in the card in the middle of `window`, and `last` below them. What is above `last`
/// is where it is without it, or the least away there is room for: under a pointer that was pressing
/// Cancelar over and over there would be another button.
fn fill(window: &gtk::ApplicationWindow, children: &[&gtk::Widget], last: Option<&gtk::Box>) -> gtk::Box {
    let card = gtk::Box::new(gtk::Orientation::Vertical, 10);
    card.add_css_class(CARD);
    card.set_halign(gtk::Align::Center);
    card.set_valign(gtk::Align::Center);
    card.set_hexpand(true);
    card.set_vexpand(true);
    for child in children {
        card.append(*child);
    }
    if let Some(last) = last {
        card.append(last);
    }
    let backdrop = gtk::Overlay::new();
    backdrop.add_css_class(BACKDROP);
    backdrop.add_overlay(&card);
    let last = last.map(|last| last.downgrade());
    backdrop.connect_get_child_position(move |backdrop, card| {
        use gtk::Orientation::{Horizontal, Vertical};
        let card = card.downcast_ref::<gtk::Box>()?;
        let last = last.as_ref().and_then(glib::WeakRef::upgrade).filter(|last| last.is_visible());
        let from = last.map_or(0, |last| {
            let children = std::iter::successors(card.first_child(), |child| child.next_sibling());
            let widths = children
                .filter(|child| child.is_visible())
                .map(|child| child.measure(Horizontal, -1).1);
            let more = last.measure(Vertical, widths.max().unwrap_or(-1)).1 + card.spacing();
            let height = card.measure(Vertical, card.measure(Horizontal, -1).1).1;
            more.min(backdrop.height() - height).max(0)
        });
        // the card is in the middle of what it is given
        let (width, height) = (backdrop.width(), backdrop.height() - from);
        Some(gdk::Rectangle::new(0, from, width, height))
    });
    window.set_child(Some(&backdrop));
    card
}

fn password_entry() -> gtk::Entry {
    gtk::Entry::builder()
        // GTK's secure memory, erased when the text changes
        .buffer(&gtk::PasswordEntryBuffer::new())
        .visibility(false)
        .input_purpose(gtk::InputPurpose::Password)
        .hexpand(true)
        .sensitive(false)
        .build()
}

/// The lines below the entry: what went wrong, or that the request is over; and that another waits.
fn messages(xalign: f32) -> (gtk::Label, gtk::Label) {
    let line = |class: &str| {
        gtk::Label::builder()
            .xalign(xalign)
            .wrap(true)
            .max_width_chars(48)
            .css_classes([class])
            .visible(false)
            .build()
    };
    let another = line("password-notice");
    // TRANSLATORS: in the window of a password request that was cancelled, while another waits
    another.set_label(&gettext("Há outro pedido de senha esperando."));
    (line("password-error"), another)
}

/// The end of a text of any program's that takes more is left out, whatever its letters; and accents
/// piled up on one of them are not drawn over the rest of the window.
fn at_most_three_lines(label: &gtk::Label) {
    label.set_overflow(gtk::Overflow::Hidden);
    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_lines(3);
}

/// Cancelar and Esc give the request `key` up, or leave the window when it is over.
fn can_be_left(
    window: &gtk::ApplicationWindow,
    cancel: &gtk::Button,
    app: &gtk::Application,
    sources: &Sources,
    key: Key,
) {
    let (giving_up, of) = (sources.clone(), app.clone());
    let give_up = move || match is_over() {
        true => leave(&of, &giving_up),
        false => giving_up.cancel(&key),
    };
    let again = give_up.clone();
    cancel.connect_clicked(move |_| again());
    let escape = gtk::EventControllerKey::new();
    escape.set_propagation_phase(gtk::PropagationPhase::Capture);
    let of = window.downgrade();
    escape.connect_key_pressed(move |_, key, _, _| {
        use gdk::Key;
        match key {
            Key::Escape => {
                give_up();
                glib::Propagation::Stop
            }
            _ if !is_over() => glib::Propagation::Proceed,
            // to the buttons, and back to the entry
            Key::Tab | Key::ISO_Left_Tab | Key::KP_Tab => glib::Propagation::Proceed,
            // of the password they were typing, the message still unread, unless they went there
            Key::space | Key::KP_Space | Key::Return | Key::KP_Enter | Key::ISO_Enter
                if of.upgrade().is_some_and(|window| {
                    GtkWindowExt::focus(&window).is_some_and(|focus| focus.is::<gtk::Button>())
                }) =>
            {
                glib::Propagation::Proceed
            }
            _ => glib::Propagation::Stop,
        }
    });
    window.add_controller(escape);
}

/// The administrator's card.
fn build(app: &gtk::Application, sources: &Sources, asking: &Asking) -> Shown {
    let source = &sources.polkit;
    let window = surface(app, &gettext("Autenticação necessária"));
    let request = &asking.request;
    let icon_name = request
        .icon
        .as_deref()
        .filter(|icon| {
            gdk::Display::default().is_some_and(|d| gtk::IconTheme::for_display(&d).has_icon(icon))
        })
        .unwrap_or(GENERIC_ICON);
    let icon = gtk::Image::from_icon_name(icon_name);
    icon_follows_text(&icon, "pixel-size", 48);
    icon.set_valign(gtk::Align::Start);
    let title = gtk::Label::builder()
        .label(gettext("Autenticação necessária"))
        .xalign(0.0)
        .css_classes(["title-3"])
        .build();
    let message = gtk::Label::builder()
        .label(&request.message)
        .xalign(0.0)
        .wrap(true)
        .max_width_chars(48)
        .selectable(false)
        .build();
    let texts = gtk::Box::new(gtk::Orientation::Vertical, 6);
    texts.append(&title);
    texts.append(&message);
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    head.append(&icon);
    head.append(&texts);

    // who types: a choice among several administrators, else the one
    let accounts: Vec<String> = request.uids.iter().map(|uid| account(*uid).shown()).collect();
    let names: Vec<&str> = accounts.iter().map(String::as_str).collect();
    let users = gtk::DropDown::from_strings(&names);
    // TRANSLATORS: names the list of administrators of whom polkit asks the password
    (users).update_property(&[gtk::accessible::Property::Label(&gettext("Quem digita a senha"))]);
    let user = gtk::Label::builder().xalign(0.0).build();
    users.set_visible(accounts.len() > 1);
    user.set_visible(accounts.len() <= 1);
    user.set_label(accounts.first().map_or("", String::as_str));

    let prompt = gtk::Label::builder().xalign(0.0).build();
    let entry = password_entry();
    let (error, another) = messages(0.0);
    let cancel = gtk::Button::with_label(&gettext("Cancelar"));
    let authenticate = gtk::Button::with_label(&gettext("Autenticar"));
    authenticate.add_css_class("suggested-action");
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    buttons.set_halign(gtk::Align::End);
    buttons.append(&cancel);
    buttons.append(&authenticate);

    fill(
        &window,
        &[
            head.upcast_ref(),
            user.upcast_ref(),
            users.upcast_ref(),
            prompt.upcast_ref(),
            entry.upcast_ref(),
            error.upcast_ref(),
            another.upcast_ref(),
            buttons.upcast_ref(),
        ],
        None,
    );

    // the password leaves the entry only here, and the entry is emptied after it
    let submit = glib::clone!(
        #[strong]
        source,
        #[weak]
        entry,
        #[strong(rename_to = cookie)]
        request.cookie,
        move || {
            // it would answer the next request
            let Some(asking) = source.asking().filter(|asking| asking.request.cookie == cookie) else {
                return;
            };
            // an empty password is no answer, and PAM would count it as a wrong one: Enter held down gave
            // one at each question, and three lock the account
            if entry.text_length() == 0 && asking.prompt.is_some_and(|prompt| !prompt.echo) {
                entry.grab_focus();
                return;
            }
            let mut typed = typed(&entry);
            source.answer(&mut typed);
            entry.set_text("");
        }
    );
    let again = submit.clone();
    entry.connect_activate(move |_| again());
    authenticate.connect_clicked(move |_| submit());
    let key = Key::Admin(request.cookie.clone());
    can_be_left(&window, &cancel, app, sources, key.clone());
    let chosen = source.clone();
    let uids = request.uids.clone();
    let of_rows = uids.clone();
    users.connect_selected_notify(move |users| {
        if let Some(uid) = of_rows.get(users.selected() as usize) {
            chosen.choose(*uid);
        }
    });

    Shown {
        window,
        key,
        prompt,
        entry,
        message: error,
        another,
        authenticate,
        cancel,
        card: Card::Admin { users, uids },
        over: Cell::new(false),
        said_another: Cell::new(false),
        said_in: Cell::default(),
    }
}

/// The card of a password that is not the administrator's; [`update_session`] gives it its texts.
fn build_session(app: &gtk::Application, sources: &Sources, asking: &prompter::Asking) -> Shown {
    let window = surface(app, "");
    let line = |class: &str| {
        gtk::Label::builder()
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .max_width_chars(40)
            .justify(gtk::Justification::Center)
            .css_classes([class])
            .build()
    };
    let icon = gtk::Image::from_icon_name(KEY_ICON);
    icon_follows_text(&icon, "pixel-size", 32);
    icon.add_css_class("session-password-key");
    icon.set_halign(gtk::Align::Center);
    let (title, text, description) = (line("title-3"), line("heading"), line("body"));
    for label in [&title, &text, &description] {
        label.set_overflow(gtk::Overflow::Hidden);
    }
    let origin = line("password-notice");
    // TRANSLATORS: always in the window where the keyring or gpg asks for a password
    let said = gettext("Pedido feito por um programa. Não é o pedido de administrador do KoemaOS.");
    origin.set_label(&said);
    window.update_property(&[gtk::accessible::Property::Description(&said)]);

    let (prompt, repeat_prompt) = (gtk::Label::builder(), gtk::Label::builder());
    let prompt = prompt.label(gettext("Senha:")).xalign(0.0).build();
    let repeat_prompt = repeat_prompt
        .label(gettext("Repita a nova senha:"))
        .xalign(0.0)
        .build();
    let (entry, repeat) = (password_entry(), password_entry());
    let named = |entry: &gtk::Entry, by: &gtk::Label| {
        entry.update_property(&[gtk::accessible::Property::Label(by.label().trim_end_matches(':'))]);
    };
    named(&entry, &prompt);
    named(&repeat, &repeat_prompt);
    let choice = gtk::CheckButton::builder().use_underline(true).build();
    // these give way, scrolling, before anything below them leaves the monitor
    let above = gtk::Box::new(gtk::Orientation::Vertical, 10);
    let above_all: [&gtk::Widget; 8] = [
        title.upcast_ref(),
        text.upcast_ref(),
        description.upcast_ref(),
        prompt.upcast_ref(),
        entry.upcast_ref(),
        repeat_prompt.upcast_ref(),
        repeat.upcast_ref(),
        choice.upcast_ref(),
    ];
    above_all.into_iter().for_each(|widget| above.append(widget));
    let above = gtk::ScrolledWindow::builder()
        .child(&above)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .propagate_natural_width(true)
        .min_content_height(64)
        .build();
    // the focus is given before there is a layout to scroll in
    if let Some(viewport) = above.child().and_downcast::<gtk::Viewport>() {
        // held by the handler the window would never be freed, nor what is typed in it
        let viewport = viewport.downgrade();
        above.vadjustment().connect_changed(move |_| {
            let viewport = viewport.clone();
            glib::idle_add_local_once(move || {
                let Some(viewport) = viewport.upgrade() else { return };
                let focus = viewport.root().and_then(|root| root.focus());
                if let Some(focus) = focus.filter(|focus| focus.is_ancestor(&viewport)) {
                    viewport.scroll_to(&focus, None);
                }
            });
        });
    }
    let (error, another) = messages(0.5);
    at_most_three_lines(&error);
    for message in [&error, &another] {
        message.set_justify(gtk::Justification::Center);
    }
    let cancel = gtk::Button::builder().use_underline(true).build();
    let authenticate = gtk::Button::builder()
        .use_underline(true)
        .sensitive(false)
        .build();
    authenticate.add_css_class("suggested-action");
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    buttons.set_homogeneous(true);
    buttons.append(&cancel);
    buttons.append(&authenticate);
    // after the others: no letter, space or Enter meant for the password falls on it
    // TRANSLATORS: a button, in the window of a password request of a program that insists
    let stop = gtk::Button::with_label(&gettext("Parar os pedidos por 5 minutos"));
    if let Some(label) = stop.child().and_downcast::<gtk::Label>() {
        label.set_wrap(true);
        label.set_justify(gtk::Justification::Center);
    }
    // it comes by itself, under a pointer that may be pressing what was there
    stop.set_can_target(false);
    let what_stops = line("password-notice");
    // TRANSLATORS: under the button "Parar os pedidos por 5 minutos"
    what_stops.set_label(&gettext(
        "Nenhum programa poderá pedir uma senha nesse tempo. Os pedidos de administrador continuam.",
    ));
    let (stopping, of) = (sources.clone(), app.clone());
    stop.connect_clicked(move |_| {
        stopping.stop();
        if is_over() {
            leave(&of, &stopping);
        }
    });
    let way_out = gtk::Box::new(gtk::Orientation::Vertical, 10);
    way_out.append(&stop);
    way_out.append(&what_stops);
    way_out.set_visible(asking.can_stop);
    if asking.can_stop {
        let (of, says) = (stop.downgrade(), what_stops.downgrade());
        let drawn = Cell::new(false);
        // the second frame is asked for once the first was on the monitor, not behind the lock screen
        window.add_tick_callback(move |_, _| {
            if !drawn.replace(true) {
                return glib::ControlFlow::Continue;
            }
            let (of, says) = (of.clone(), says.clone());
            glib::timeout_add_local_once(TOO_SOON, move || {
                if let (Some(stop), Some(says)) = (of.upgrade(), says.upgrade()) {
                    stop.set_can_target(true);
                    // by now a screen reader has said the window, which would cut it
                    let name = stop.label().unwrap_or_default();
                    koema_shell::accessibility::say(&format!("{name}. {}", says.label()));
                }
            });
            glib::ControlFlow::Break
        });
    }
    fill(
        &window,
        &[
            icon.upcast_ref(),
            above.upcast_ref(),
            error.upcast_ref(),
            another.upcast_ref(),
            origin.upcast_ref(),
            buttons.upcast_ref(),
        ],
        Some(&way_out),
    )
    .add_css_class("session-password");

    // the password leaves the entry only here, and the entries are emptied after it
    let submit = glib::clone!(
        #[strong(rename_to = source)]
        sources.session,
        #[strong(rename_to = id)]
        asking.id,
        #[weak]
        entry,
        #[weak]
        repeat,
        #[weak]
        choice,
        #[weak]
        error,
        move || {
            // it would answer the next request
            let Some(asking) = source.asking().filter(|asking| asking.id == id && asking.pending) else {
                return;
            };
            // no password is a choice for a new one, by the button; to unlock, it is no answer
            if asking.password && !asking.new && entry.text_length() == 0 {
                entry.grab_focus();
                return;
            }
            let mut password = typed(&entry);
            let mut again = typed(&repeat);
            let same = !asking.new || password == again;
            wipe(&mut again);
            entry.set_text("");
            repeat.set_text("");
            if same {
                source.answer(&mut password, choice.is_active());
            } else {
                wipe(&mut password);
                let said = gettext("As duas digitações da senha nova não são iguais.");
                error.set_label(&said);
                error.set_visible(true);
                koema_shell::accessibility::say(&said);
                entry.grab_focus();
            }
        }
    );
    // Enter in the first of two goes to the second. In an empty one it does nothing: held down, or pressed
    // twice, it answered with no password
    entry.connect_activate(glib::clone!(
        #[strong]
        submit,
        #[weak]
        repeat,
        move |entry| match WidgetExt::is_visible(&repeat) {
            _ if entry.text_length() == 0 => {}
            true => _ = repeat.grab_focus(),
            false => submit(),
        }
    ));
    let again = submit.clone();
    repeat.connect_activate(move |repeat| {
        if repeat.text_length() > 0 {
            again();
        }
    });
    authenticate.connect_clicked(move |_| submit());
    let key = Key::Session(asking.id);
    can_be_left(&window, &cancel, app, sources, key.clone());

    Shown {
        window,
        key,
        prompt,
        entry,
        message: error,
        another,
        authenticate,
        cancel,
        card: Card::Session {
            title,
            text,
            description,
            repeat_prompt,
            repeat,
            choice,
        },
        over: Cell::new(false),
        said_another: Cell::new(false),
        said_in: Cell::default(),
    }
}

/// What `asking` changes in the card of a password that is not the administrator's.
fn update_session(shown: &Shown, asking: &prompter::Asking) {
    let Card::Session {
        title,
        text,
        description,
        repeat_prompt,
        repeat,
        choice,
    } = &shown.card
    else {
        return;
    };
    let was_pending = shown.authenticate.is_sensitive();
    for widget in [shown.entry.upcast_ref::<gtk::Widget>(), repeat.upcast_ref()] {
        widget.set_sensitive(asking.pending);
    }
    shown.authenticate.set_sensitive(asking.pending);
    choice.set_sensitive(asking.pending);
    // an answer on its way changes nothing else, and a question already shown is as it was
    if !asking.pending || was_pending {
        return;
    }
    // never empty: a screen reader says it, and it is not the administrator's
    let name = [&asking.title, &asking.message, &asking.description];
    let name = name.into_iter().find(|text| !text.is_empty());
    shown
        .window
        .set_title(Some(&name.cloned().unwrap_or_else(|| gettext("Senha"))));
    for (label, said) in [
        (title, &asking.title),
        (text, &asking.message),
        (description, &asking.description),
        (&shown.message, &asking.warning),
    ] {
        label.set_label(said);
        label.set_visible(!said.is_empty());
    }
    description.set_attributes(whole_from_the_root(&asking.description).as_ref());
    shown.prompt.set_visible(asking.password);
    shown.entry.set_visible(asking.password);
    repeat_prompt.set_visible(asking.new);
    repeat.set_visible(asking.new);
    choice.set_visible(asking.choice.is_some());
    if let Some((label, ticked)) = &asking.choice {
        choice.set_label(Some(label));
        if let Some(label) = choice.last_child().and_downcast::<gtk::Label>() {
            label.set_wrap(true);
            label.set_max_width_chars(40);
            at_most_three_lines(&label);
        }
        choice.set_active(*ticked);
    }
    let or = |said: &str, own: String| if said.is_empty() { own } else { said.to_owned() };
    shown.cancel.set_label(&or(&asking.no, gettext("Cancelar")));
    shown
        .authenticate
        .set_label(&or(&asking.yes, gettext("Confirmar")));
    for button in [&shown.cancel, &shown.authenticate] {
        if let Some(label) = button.child().and_downcast::<gtk::Label>() {
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            label.set_max_width_chars(24);
            label.set_overflow(gtk::Overflow::Hidden);
        }
    }
    shown.empty();
    match asking.password {
        true => shown.entry.grab_focus(),
        // whoever was typing elsewhere as it came must not say yes with a space
        false => shown.cancel.grab_focus(),
    };
    // the keyboard stays where it was: a screen reader does not hear of the line by itself
    if !asking.warning.is_empty() {
        koema_shell::accessibility::say(&asking.warning);
    }
}

/// What `asking` changes in the window: who, the question, the last thing said, what can be
/// pressed.
fn update(shown: &Shown, asking: &Asking) {
    if let Card::Admin { users, uids } = &shown.card {
        let row = uids.iter().position(|uid| *uid == asking.uid);
        if let Some(row) = row.filter(|row| users.selected() as usize != *row) {
            users.set_selected(row as u32);
        }
    }
    match &asking.prompt {
        Some(prompt) => {
            shown.prompt.set_label(&prompt.text);
            shown.prompt.set_visible(true);
            (shown.entry).update_property(&[gtk::accessible::Property::Label(&prompt.text)]);
            shown.entry.set_visibility(prompt.echo);
            shown.entry.set_input_purpose(if prompt.echo {
                gtk::InputPurpose::FreeForm
            } else {
                gtk::InputPurpose::Password
            });
        }
        None => shown.prompt.set_visible(false),
    }
    let asked = asking.prompt.is_some();
    let was_asked = shown.entry.is_sensitive();
    let message = asking.message.as_deref().unwrap_or_default();
    let before = shown.message.label();
    // PAM's lines of one try come one by one, each with those before it; the same words of
    // another try are said again
    let news = match shown.said_in.replace(asking.said_in) == asking.said_in {
        true => message.strip_prefix(before.as_str()).unwrap_or(message).trim(),
        false => message,
    };
    shown.message.set_label(message);
    shown.message.set_visible(asking.message.is_some());
    shown.entry.set_sensitive(asked);
    shown.authenticate.set_sensitive(asked);
    // a new question: the keyboard goes to the entry, which is empty
    if asked && !was_asked {
        shown.entry.set_text("");
        shown.entry.grab_focus();
    }
    // after the keyboard has its place, as the other window does
    if !news.is_empty() {
        koema_shell::accessibility::say(news);
    }
}

/// What is typed in `entry`, copied once from its buffer's own memory into the one `String` that
/// [`koema_shell::polkit::dbus::Source::answer`] erases: `entry.text()` would leave a copy of
/// its own behind, never erased.
fn typed(entry: &gtk::Entry) -> String {
    use glib::translate::ToGlibPtr;
    let buffer = entry.buffer();
    // SAFETY: a live buffer's own NUL-ended text, read before anything can change it
    let bytes =
        unsafe { std::ffi::CStr::from_ptr(gtk::ffi::gtk_entry_buffer_get_text(buffer.to_glib_none().0)) };
    let mut typed = String::with_capacity(bytes.count_bytes());
    typed.push_str(std::str::from_utf8(bytes.to_bytes()).unwrap_or_default());
    typed
}

/// `text` drawn with no line that ends in its first `/`: a path would begin alone at the end of one,
/// `“/`. The text itself is as it was. The letter after it must be in this too, and no more of the
/// path, which may be longer than a line.
fn whole_from_the_root(text: &str) -> Option<gtk::pango::AttrList> {
    let start = text.find('/')?;
    let end = start + 1 + text[start + 1..].chars().next()?.len_utf8();
    let mut together = gtk::pango::AttrInt::new_allow_breaks(false);
    together.set_start_index(start as u32);
    together.set_end_index(end as u32);
    let all = gtk::pango::AttrList::new();
    all.insert(together);
    Some(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_slash_and_the_letter_after_it_are_kept_together() {
        let kept = |text: &str| {
            let of = whole_from_the_root(text)?.attributes();
            assert_eq!(of.len(), 1, "{text}");
            Some(text[of[0].start_index() as usize..of[0].end_index() as usize].to_owned())
        };
        assert_eq!(kept("a chave “/home/maria/.ssh/id”, mas"), Some("/h".into()));
        assert_eq!(kept("«/época/a»"), Some("/é".into()));
        assert_eq!(kept("sem caminho"), None);
        assert_eq!(kept("no fim /"), None);
        assert_eq!(kept(""), None);
    }
}

//! The Aviso that a lock did not happen, because the lock screen did not answer or, at a sleep, there
//! is none: the session is open, and whoever asked for the lock, or left the computer, may believe it
//! is locked. Koema Comp says it itself, as any program does, by `org.freedesktop.Notifications` on
//! the session bus. It is urgent, so that it stays
//! until it is closed and comes through the Não perturbe. With nobody to show it (the Koema Shell
//! is starting, or died) it waits for them, unless the session is locked first.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use gettextrs::gettext;
use gio::{
    DBusConnection, DBusSignalFlags,
    glib::{self, Variant, variant::ToVariant},
};

use koema_config::noop;

use crate::{
    State,
    session_bus::{Link, link},
};

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const URGENT: u8 = 2;

/// What the thread of the bus and Koema Comp's loop share.
#[derive(Default)]
struct Shared {
    connection: Option<DBusConnection>,
    /// What there is to say, in Portuguese.
    waits: Option<&'static str>,
    /// The one said before: the next takes its place, if it is still there.
    said: u32,
}

pub(crate) struct LockNotice {
    shared: Arc<Mutex<Shared>>,
    link: Link,
}

impl LockNotice {
    /// Says `text`, translated.
    fn tell(&self, text: &'static str) {
        self.shared.lock().unwrap().waits = Some(text);
        let shared = self.shared.clone();
        self.link.invoke(move || deliver(&shared));
    }

    /// The session is locked: what still waits to be said is no longer so.
    pub(crate) fn forget(&self) {
        self.shared.lock().unwrap().waits = None;
    }
}

impl State {
    /// A lock that was asked for ended with the session open.
    pub(crate) fn tell_not_locked(&self) {
        if let Some(notice) = &self.lock.notice {
            notice.tell(noop(
                "A sessão não foi trancada: a tela de bloqueio não respondeu.",
            ));
        }
    }

    /// The computer woke from a sleep it went to with the session open.
    pub(crate) fn tell_slept_open(&self) {
        if let Some(notice) = &self.lock.notice {
            notice.tell(noop(
                "O computador dormiu sem trancar: não há tela de bloqueio instalada.",
            ));
        }
    }

    /// Gets ready to say it on the session bus, or on the bus at `address`.
    pub fn start_lock_notice(&mut self, address: Option<String>) {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let (served, gone) = (shared.clone(), shared.clone());
        let link = link(
            address,
            // the screen saver of the same bus has said it is not there
            "",
            move |connection| serve(connection, &served),
            move || {
                let mut shared = gone.lock().unwrap();
                (shared.connection, shared.said) = (None, 0);
            },
        );
        self.lock.notice = Some(LockNotice { shared, link });
    }
}

/// Says what waits on `connection`, now and each time somebody comes to show it.
fn serve(connection: &DBusConnection, shared: &Arc<Mutex<Shared>>) -> gio::SignalSubscription {
    shared.lock().unwrap().connection = Some(connection.clone());
    let of = shared.clone();
    let coming = connection.subscribe_to_signal(
        Some("org.freedesktop.DBus"),
        Some("org.freedesktop.DBus"),
        Some("NameOwnerChanged"),
        Some("/org/freedesktop/DBus"),
        Some(NAME),
        DBusSignalFlags::NONE,
        move |signal| {
            let changed = signal.parameters.get::<(String, String, String)>();
            // the number is of the one that went: to another it may be some program's Notificação
            of.lock().unwrap().said = 0;
            if changed.is_some_and(|(_, _, owner)| !owner.is_empty()) {
                deliver(&of);
            }
        },
    );
    deliver(shared);
    coming
}

/// On the thread of the bus.
fn deliver(shared: &Arc<Mutex<Shared>>) {
    let (connection, text, replaces) = {
        let mut shared = shared.lock().unwrap();
        let Some(connection) = shared.connection.clone() else {
            return;
        };
        let Some(text) = shared.waits.take() else { return };
        (connection, text, shared.said)
    };
    let hints = HashMap::from([("urgency".to_owned(), URGENT.to_variant())]);
    let args: Variant = (
        "Koema Comp",
        replaces,
        "system-lock-screen-symbolic",
        gettext(text),
        "",
        Vec::<String>::new(),
        hints,
        0i32, // never by itself
    )
        .to_variant();
    let shared = shared.clone();
    connection.call(
        Some(NAME),
        PATH,
        NAME,
        "Notify",
        Some(&args),
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        -1,
        gio::Cancellable::NONE,
        move |told: Result<Variant, glib::Error>| {
            let mut shared = shared.lock().unwrap();
            match told.ok().and_then(|told| told.get::<(u32,)>()) {
                Some((id,)) => shared.said = id,
                // nobody to show it: it waits for them
                None => _ = shared.waits.get_or_insert(text),
            }
        },
    );
}

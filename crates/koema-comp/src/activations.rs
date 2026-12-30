//! Which programs say on the accessibility bus that a window of theirs was activated: what the
//! leitor de tela reads a window's title for. A window it heard needs no nudge
//! ([`State::nudge_screen_reader_for_window`](crate::State::nudge_screen_reader_for_window)).
//!
//! Heard on a thread of its own, only while the reader runs. Whatever goes wrong there (no bus, a
//! slow one, a program the bus does not know) is only a window not heard, which gets its nudge.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use gio::{
    DBusConnection,
    glib::{self, variant::ToVariant},
};

use crate::{
    logind::connect,
    session_bus::{Link, link_with},
};

/// How long an activation is remembered: longer than a nudge waits.
const KEPT: Duration = Duration::from_secs(10);

/// How long the reader may take to load. Until then it misses what the bus says, and a new window is
/// nudged whatever was heard. Orca, with nothing of it in memory, was measured to take 7.6 s at the
/// most.
pub const READER_LOADS: Duration = Duration::from_secs(10);

/// When each process last said a window of its was activated.
type Heard = Arc<Mutex<HashMap<u32, Instant>>>;

#[derive(Default)]
pub(crate) struct Activations {
    /// The session bus to ask for the accessibility bus: `Some(None)`, the session's own. `None`:
    /// nothing is ever connected (a test, the login screen, a window on another desktop).
    session: Option<Option<String>>,
    link: Option<Link>,
    heard: Heard,
    /// See [`READER_LOADS`].
    loads: Duration,
    /// When the reader that runs has loaded.
    loaded: Option<Instant>,
}

impl Activations {
    /// Listens while `reader` runs, and only then.
    pub(crate) fn follow(&mut self, reader: bool) {
        match (&self.session, reader) {
            (Some(session), true) if self.link.is_none() => {
                let (session, heard) = (session.clone(), self.heard.clone());
                self.link = Some(link_with(
                    move |quit| accessibility_bus(session.clone(), quit),
                    "",
                    move |connection| listen(connection, heard.clone()),
                    || {},
                ));
            }
            (_, false) => self.link = None,
            _ => {}
        }
    }

    /// The reader started at `now`.
    pub(crate) fn reader_started(&mut self, now: Instant) {
        self.loaded = Some(now + self.loads);
    }

    /// Whether the process `pid` said that a window of its was activated, at `since` or later, and
    /// the reader had loaded by then.
    // shortcut: a process is not a window, and the time is of the arrival. Of a slow program whose
    // other window had the keyboard just before, that one's word may come after `since` with the
    // new one's lost: not nudged, and not said. If it is ever seen, match the object that spoke.
    pub(crate) fn heard(&self, pid: u32, since: Instant) -> bool {
        self.loaded.is_some_and(|loaded| since >= loaded)
            && self
                .heard
                .lock()
                .unwrap()
                .get(&pid)
                .is_some_and(|&at| at >= since)
    }
}

impl crate::State {
    /// Has the accessibility bus heard while the leitor de tela runs: the one the session bus, or
    /// the bus at `address`, tells of. `loads` is how long the reader takes to load.
    pub fn start_activations(&mut self, address: Option<String>, loads: Duration) {
        self.activations.session = Some(address);
        self.activations.loads = loads;
    }

    /// Whether the process `pid` was heard at `since` or later, the reader loaded or not: what a
    /// test waits on, instead of a fixed time.
    pub fn heard_activation(&self, pid: u32, since: Instant) -> bool {
        let heard = self.activations.heard.lock().unwrap();
        heard.get(&pid).is_some_and(|&at| at >= since)
    }

    /// Whether the accessibility bus is being listened to, or a connection to it tried: for a test.
    pub fn listens_for_activations(&self) -> bool {
        self.activations.link.is_some()
    }
}

/// A connection to the accessibility bus. Nothing starts it: the reader does.
fn accessibility_bus(
    session: Option<String>,
    quit: &gio::Cancellable,
) -> Result<DBusConnection, glib::Error> {
    let reply = connect(gio::BusType::Session, session, Some(quit))?.call_sync(
        Some("org.a11y.Bus"),
        "/org/a11y/bus",
        "org.a11y.Bus",
        "GetAddress",
        None,
        Some(glib::VariantTy::new("(s)").expect("a valid type")),
        gio::DBusCallFlags::NO_AUTO_START,
        1000,
        Some(quit),
    )?;
    let (address,) = reply.get::<(String,)>().expect("the type asked for");
    connect(gio::BusType::Session, Some(address), Some(quit))
}

fn listen(connection: &DBusConnection, heard: Heard) -> gio::SignalSubscription {
    connection.subscribe_to_signal(
        None,
        Some("org.a11y.atspi.Event.Window"),
        Some("Activate"),
        None,
        None,
        gio::DBusSignalFlags::NONE,
        move |signal| {
            // the time before the bus is asked who it was, and no wait for the answer: a slow one
            // must not make this activation, or the next in line, look newer than it is
            let (at, heard) = (Instant::now(), heard.clone());
            signal.connection.call(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "GetConnectionUnixProcessID",
                Some(&(signal.sender_name,).to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                1000,
                gio::Cancellable::NONE,
                move |reply| {
                    if let Some((pid,)) = reply.ok().and_then(|reply| reply.get::<(u32,)>()) {
                        let mut heard = heard.lock().unwrap();
                        heard.retain(|_, at| at.elapsed() < KEPT);
                        heard.insert(pid, at);
                    }
                },
            );
        },
    )
}

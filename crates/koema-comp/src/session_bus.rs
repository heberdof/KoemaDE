//! A well-known name Koema Comp answers for on the session bus, on a thread of its own: the
//! pattern of [`crate::screensaver`] and [`crate::reader_keys`].

use std::{
    thread,
    time::{Duration, Instant},
};

use gio::{
    Cancellable, DBusConnection, DBusSignalFlags,
    glib::{MainContext, variant::ToVariant},
    prelude::CancellableExt,
};

use crate::logind::connect;

/// Ends the thread when dropped.
pub(crate) struct Link {
    quit: Cancellable,
    context: MainContext,
}

impl Link {
    /// Runs `what` on the thread of the connection, which may not be there now.
    pub(crate) fn invoke(&self, what: impl FnOnce() + Send + 'static) {
        self.context.invoke(what);
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.quit.cancel();
        self.context.wakeup();
    }
}

/// Runs `serve` with one connection after the other to the session bus, or to the bus at
/// `address`: it registers its objects and its name, and returns what must live as long as they
/// do. When the bus goes away (restarted), connects to the same address again, waiting from 1 s up
/// to 8 s between tries. `gone` is called each time a connection ends or cannot be made, and
/// `without`, unless empty, is said when there is no bus.
pub(crate) fn link<T>(
    address: Option<String>,
    without: &'static str,
    serve: impl Fn(&DBusConnection) -> T + Send + 'static,
    gone: impl Fn() + Send + 'static,
) -> Link {
    let session = move |quit: &Cancellable| connect(gio::BusType::Session, address.clone(), Some(quit));
    link_with(session, without, serve, gone)
}

/// [`link`] to the bus `connect` gives a connection to, or gives up when it is cancelled.
pub(crate) fn link_with<T>(
    connect: impl Fn(&Cancellable) -> Result<DBusConnection, gio::glib::Error> + Send + 'static,
    without: &'static str,
    serve: impl Fn(&DBusConnection) -> T + Send + 'static,
    gone: impl Fn() + Send + 'static,
) -> Link {
    let quit = Cancellable::new();
    let context = MainContext::new();
    let (own, stop) = (context.clone(), quit.clone());
    thread::spawn(move || {
        let _ = own.with_thread_default(|| {
            let (mut wait, mut said) = (1, false);
            while !stop.is_cancelled() {
                match connect(&stop) {
                    Ok(connection) => {
                        (wait, said) = (1, false);
                        let served = serve(&connection);
                        while !stop.is_cancelled() && !connection.is_closed() {
                            own.iteration(true);
                        }
                        drop(served);
                    }
                    // a connection cancelled because the link is let go is no missing bus
                    Err(error)
                        if !without.is_empty()
                            && !stop.is_cancelled()
                            && !std::mem::replace(&mut said, true) =>
                    {
                        crate::logind::say(without, &error)
                    }
                    Err(_) => {}
                }
                gone();
                // between tries (a bus that closes at once is not spun on); the 100 ms steps are cheap
                let until = Instant::now() + Duration::from_secs(wait);
                while !stop.is_cancelled() && Instant::now() < until {
                    thread::sleep(Duration::from_millis(100));
                }
                wait = (wait * 2).min(8);
            }
        });
    });
    Link { quit, context }
}

/// Asks the bus for `name`, not replacing another owner, nor letting itself be replaced, and
/// waiting in the queue for it to go. Whether it is Koema Comp's now. Asked of the bus by hand:
/// gio's own way calls back with no connection when the bus goes away, and its Rust wrapper panics
/// on that inside a C callback, which would abort Koema Comp with the session in it.
pub(crate) fn own_name(connection: &DBusConnection, name: &str) -> bool {
    let owned = connection
        .call_sync(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "RequestName",
            Some(&(name, 0u32).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            5000,
            gio::Cancellable::NONE,
        )
        .ok()
        .and_then(|reply| reply.get::<(u32,)>());
    // 1: the owner now; 2: in the queue behind another
    owned == Some((1,))
}

/// Calls `left` with the bus name of each program that leaves the bus.
pub(crate) fn on_leave(
    connection: &DBusConnection,
    left: impl Fn(String) + 'static,
) -> gio::SignalSubscription {
    connection.subscribe_to_signal(
        Some("org.freedesktop.DBus"),
        Some("org.freedesktop.DBus"),
        Some("NameOwnerChanged"),
        Some("/org/freedesktop/DBus"),
        None,
        DBusSignalFlags::NONE,
        move |signal| {
            if let Some((name, _, owner)) = signal.parameters.get::<(String, String, String)>()
                && owner.is_empty()
            {
                left(name);
            }
        },
    )
}

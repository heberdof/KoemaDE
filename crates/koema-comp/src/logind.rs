//! What Koema Comp asks of logind and hears from it, on the system bus (the D-Bus stack of the Koema
//! Shell, GIO's): the `Lock` signal of its session (`loginctl lock-session`), `PrepareForSleep`,
//! and a delay inhibitor, so that the session is locked, and every monitor black or with the lock
//! screen, before the computer sleeps.
//!
//! GDBus wants a GLib main context, Koema Comp's loop is calloop's: logind is spoken to from a
//! thread of its own, which tells the loop what it hears through a channel and is told what to
//! do through another.
//!
//! `Unlock` is not heard: any program of the user could then end the lock with
//! `loginctl unlock-session`, with no password.

use std::{
    os::fd::OwnedFd,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use gettextrs::gettext;
use gio::{
    DBusCallFlags, DBusConnection, DBusConnectionFlags, DBusSignalFlags, UnixFDList,
    glib::{self, MainContext, variant::ToVariant},
    prelude::*,
};
use smithay::reexports::calloop::{
    channel,
    timer::{TimeoutAction, Timer},
};

use koema_config::noop;

use crate::State;

const NAME: &str = "org.freedesktop.login1";
const MANAGER_PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const SESSION: &str = "org.freedesktop.login1.Session";

/// How long a sleep waits for the lock screen at most, and how much longer for a monitor that does
/// not show the black yet: logind gives 5 s before it sleeps anyway.
const SLEEP_WAITS: Duration = Duration::from_secs(3);
const BLACK_WAITS: Duration = Duration::from_secs(1);

/// What the thread heard.
pub(crate) enum Event {
    /// logind asks for the lock of this session.
    Lock,
    /// The computer is about to sleep, or has woken.
    Sleep(bool),
}

enum Command {
    /// Hold the sleep back (again).
    Take,
    /// Let the sleep go on.
    Release,
    Suspend,
    /// Tell logind whether the session is locked (`SetLockedHint`).
    LockedHint(bool),
    Quit,
}

struct Link {
    commands: mpsc::Sender<Command>,
    context: MainContext,
}

impl Link {
    fn send(&self, command: Command) {
        let _ = self.commands.send(command);
        self.context.wakeup();
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.send(Command::Quit);
    }
}

pub(crate) struct Logind {
    link: Option<Link>,
    /// While a sleep waits for the lock screen: until when.
    sleep_until: Option<Instant>,
    /// From `PrepareForSleep(true)` to `PrepareForSleep(false)`.
    pub(crate) asleep: bool,
    /// The computer sleeps with the session open, as there is no lock screen: said at the wake.
    slept_open: bool,
    /// Whether the computer runs on mains; it never suspends by itself then.
    on_mains: fn() -> bool,
}

impl Default for Logind {
    fn default() -> Self {
        Self {
            link: None,
            sleep_until: None,
            asleep: false,
            slept_open: false,
            on_mains: systemd_ac_power,
        }
    }
}

/// `systemd-ac-power`: a computer with no battery is on mains. When it cannot be asked, so is
/// this one: no suspend is better than one that drains a battery unseen.
fn systemd_ac_power() -> bool {
    crate::spawn::own_open_files(&mut std::process::Command::new("systemd-ac-power"))
        .status()
        .map(|status| status.success())
        .unwrap_or(true)
}

impl State {
    /// Listens to logind on the system bus, or on the bus at `address`, and holds a delay
    /// inhibitor on sleep. Needs the event loop (see [`set_loop_handle`](Self::set_loop_handle)).
    pub fn start_logind(&mut self, address: Option<String>) {
        let Some(handle) = self.loop_handle.clone() else {
            return;
        };
        let (events, incoming) = channel::channel::<Event>();
        let source = handle.insert_source(incoming, |event, _, state| {
            if let channel::Event::Msg(event) = event {
                state.heard_from_logind(event);
            }
        });
        if source.is_err() {
            return;
        }
        let (commands, told) = mpsc::channel();
        let context = MainContext::new();
        let own = context.clone();
        thread::spawn(move || {
            let _ = own.with_thread_default(|| run(&own, address, events, told));
        });
        self.logind.link = Some(Link { commands, context });
    }

    /// Replaces the check of whether the computer is on mains (a test says it is not).
    pub fn set_mains_check(&mut self, check: fn() -> bool) {
        self.logind.on_mains = check;
    }

    fn heard_from_logind(&mut self, event: Event) {
        match event {
            Event::Lock => self.ask_for_lock(),
            Event::Sleep(true) => {
                // the screen reader's nudge does not wait out a sleep: the clock that times it
                // stops with the computer, and it would come as the user wakes it and types
                self.logind.asleep = true;
                self.end_nudge();
                // a dead lock screen left the session locked: nothing to wake to
                let locked = self.is_locked() && self.lock.confirmed && self.lock_screen_lives();
                self.find_locker_again();
                if !locked && !self.can_lock() {
                    self.logind.slept_open = !self.is_locked();
                    return self.send_to_logind(Command::Release);
                }
                // at once: a lock screen that hangs or does not start must not leave the
                // session open for whoever wakes the computer
                self.lock_for_the_sleep();
                self.set_locked_hint(true);
                self.logind.sleep_until = Some(Instant::now() + SLEEP_WAITS);
                self.release_sleep_in_time();
                match locked {
                    // at once, unless a monitor drew nothing since the lock
                    true => self.release_sleep_when_locked(),
                    false => self.ask_for_lock(),
                }
            }
            Event::Sleep(false) => {
                self.logind.asleep = false;
                if self.is_locked() && !self.lock_screen_lives() {
                    // one that did not lock before the sleep is not waited for again
                    self.end_starting_locker();
                    self.ask_for_lock();
                }
                if std::mem::take(&mut self.logind.slept_open) {
                    self.tell_slept_open();
                }
                // the lock screen the user wakes to is announced, if nobody types first
                if self.is_locked() && self.lock.confirmed {
                    self.screen_reader_keys = false;
                    self.nudge_screen_reader();
                }
                self.logind.sleep_until = None;
                self.note_activity();
                self.send_to_logind(Command::Take);
            }
        }
    }

    fn send_to_logind(&self, command: Command) {
        if let Some(link) = &self.logind.link {
            link.send(command);
        }
    }

    /// The sleep goes on.
    fn release_sleep_inhibitor(&mut self) {
        if self.logind.sleep_until.take().is_some() {
            self.send_to_logind(Command::Release);
        }
    }

    /// The lock screen locked the session, or a monitor drew a locked frame: with both, of every
    /// monitor, the sleep goes on.
    pub(crate) fn release_sleep_when_locked(&mut self) {
        if self.lock.confirmed && self.every_monitor_is_black() {
            self.release_sleep_inhibitor();
        }
    }

    /// After a sleep waited for the lock screen for [`SLEEP_WAITS`] it goes on anyway, once every
    /// monitor is black: what one shows now is the first thing seen at the wake. For one that draws
    /// nothing it waits [`BLACK_WAITS`] more.
    pub(crate) fn release_sleep_when_due(&mut self, now: Instant) {
        let due = |more| self.logind.sleep_until.is_some_and(|until| now >= until + more);
        if due(BLACK_WAITS) || due(Duration::ZERO) && self.every_monitor_is_black() {
            self.release_sleep_inhibitor();
        }
    }

    /// The turn of every second could come too late for the time logind gives.
    fn release_sleep_in_time(&self) {
        let Some(handle) = &self.loop_handle else { return };
        for after in [SLEEP_WAITS, SLEEP_WAITS + BLACK_WAITS] {
            let _ = handle.insert_source(Timer::from_duration(after), |_, _, state| {
                state.release_sleep_when_due(Instant::now());
                TimeoutAction::Drop
            });
        }
    }

    /// The session is locked (every monitor has shown a locked frame) or no longer: `loginctl
    /// show-session` says so in `LockedHint`.
    pub(crate) fn set_locked_hint(&self, locked: bool) {
        self.send_to_logind(Command::LockedHint(locked));
    }

    /// Suspends the computer, unless it is on mains.
    pub(crate) fn suspend_on_battery(&mut self) {
        if !(self.logind.on_mains)() {
            self.send_to_logind(Command::Suspend);
        }
    }
}

/// A connection to the bus of this kind, or to the one at `address` (the tests' private bus). Only
/// `quit` ends the wait for a bus that accepts and never answers.
pub(crate) fn connect(
    kind: gio::BusType,
    address: Option<String>,
    quit: Option<&gio::Cancellable>,
) -> Result<DBusConnection, glib::Error> {
    match address {
        Some(address) => Ok(address.into()),
        None => gio::dbus_address_get_for_bus_sync(kind, gio::Cancellable::NONE),
    }
    .and_then(|address: glib::GString| {
        DBusConnection::for_address_sync(
            &address,
            DBusConnectionFlags::AUTHENTICATION_CLIENT | DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
            None,
            quit,
        )
    })
}

pub(crate) fn say(line: &str, error: &glib::Error) {
    eprintln!("{}", gettext(line).replace("{error}", error.message()));
}

/// The thread: signals are heard by the callbacks, the commands are read after each turn of the
/// context, which the sender wakes up.
fn run(
    context: &MainContext,
    address: Option<String>,
    events: channel::Sender<Event>,
    commands: mpsc::Receiver<Command>,
) {
    let connected = connect(gio::BusType::System, address, None);
    let connection = match connected {
        Ok(connection) => connection,
        Err(error) => {
            return say(
                noop(
                    "Koema Comp: sem o logind: o bloqueio antes de suspender e o pedido de bloqueio do sistema não funcionam ({error}).",
                ),
                &error,
            );
        }
    };
    let sleeping = events.clone();
    // dropped, a subscription ends: they live as long as this thread
    let _sleep = connection.subscribe_to_signal(
        Some(NAME),
        Some(MANAGER),
        Some("PrepareForSleep"),
        Some(MANAGER_PATH),
        None,
        DBusSignalFlags::NONE,
        move |signal| {
            if let Some((going,)) = signal.parameters.get::<(bool,)>() {
                let _ = sleeping.send(Event::Sleep(going));
            }
        },
    );
    let mut session = None;
    let _lock = match session_path(&connection) {
        Ok(path) => {
            let subscription = connection.subscribe_to_signal(
                Some(NAME),
                Some(SESSION),
                Some("Lock"),
                Some(&path),
                None,
                DBusSignalFlags::NONE,
                move |_| {
                    let _ = events.send(Event::Lock);
                },
            );
            session = Some(path);
            Some(subscription)
        }
        Err(error) => {
            say(
                noop(
                    "Koema Comp: o logind não disse qual é esta sessão: o pedido de bloqueio do sistema não funciona ({error}).",
                ),
                &error,
            );
            None
        }
    };
    let mut inhibitor = take(&connection);
    loop {
        context.iteration(true);
        loop {
            match commands.try_recv() {
                Ok(Command::Take) => {
                    if inhibitor.is_none() {
                        inhibitor = take(&connection);
                    }
                }
                Ok(Command::Release) => inhibitor = None,
                Ok(Command::Suspend) => {
                    connection.call(
                        Some(NAME),
                        MANAGER_PATH,
                        MANAGER,
                        "Suspend",
                        Some(&(false,).to_variant()),
                        None,
                        DBusCallFlags::NONE,
                        -1,
                        gio::Cancellable::NONE,
                        |reply| {
                            if let Err(error) = reply {
                                say(noop("Koema Comp: o logind recusou suspender: {error}"), &error);
                            }
                        },
                    );
                }
                Ok(Command::LockedHint(locked)) => {
                    if let Some(path) = &session {
                        connection.call(
                            Some(NAME),
                            path,
                            SESSION,
                            "SetLockedHint",
                            Some(&(locked,).to_variant()),
                            None,
                            DBusCallFlags::NONE,
                            -1,
                            gio::Cancellable::NONE,
                            |reply| {
                                if let Err(error) = reply {
                                    say(
                                        noop("Koema Comp: o logind recusou marcar a sessão como bloqueada: {error}"),
                                        &error,
                                    );
                                }
                            },
                        );
                    }
                }
                Ok(Command::Quit) | Err(mpsc::TryRecvError::Disconnected) => return,
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
    }
}

/// The object of the session of this process.
fn session_path(connection: &DBusConnection) -> Result<String, glib::Error> {
    let reply = connection.call_sync(
        Some(NAME),
        MANAGER_PATH,
        MANAGER,
        "GetSessionByPID",
        Some(&(std::process::id(),).to_variant()),
        None,
        DBusCallFlags::NONE,
        -1,
        gio::Cancellable::NONE,
    )?;
    Ok(reply.child_value(0).str().unwrap_or_default().to_owned())
}

/// A delay inhibitor on sleep: held until the returned file is dropped.
fn take(connection: &DBusConnection) -> Option<OwnedFd> {
    let reason = "Lock the session before the computer sleeps";
    let taken = connection
        .call_with_unix_fd_list_sync(
            Some(NAME),
            MANAGER_PATH,
            MANAGER,
            "Inhibit",
            Some(&("sleep", "Koema Comp", reason, "delay").to_variant()),
            None,
            DBusCallFlags::NONE,
            -1,
            None::<&UnixFDList>,
            gio::Cancellable::NONE,
        )
        .and_then(|(reply, fds)| {
            let index = reply.child_value(0).get::<glib::variant::Handle>().map(|h| h.0);
            let fds = fds.ok_or_else(|| glib::Error::new(gio::IOErrorEnum::Failed, "no file"))?;
            fds.get(index.unwrap_or(0))
        });
    match taken {
        Ok(fd) => Some(fd),
        Err(error) => {
            say(
                noop("Koema Comp: o logind recusou o inibidor de suspensão: {error}"),
                &error,
            );
            None
        }
    }
}

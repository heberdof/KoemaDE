//! The leitor de tela's own keys: `org.freedesktop.a11y.KeyboardMonitor`, at
//! `org.freedesktop.a11y.Manager` on the session bus, by which Orca (through at-spi2-core) hears
//! the keyboard and has its commands kept from the apps.
//!
//! Whoever holds this interface hears every key, passwords included, so:
//! - only the reader Koema Comp started itself may ask: the bus says which process is calling, and
//!   any other is refused (not by a bus name, which any program can take);
//! - nothing is told nor kept back while the reader is off, the session is locked or this is the
//!   login screen: [`State::reader_hears`] is asked at every key, in the one place that tells;
//! - each `KeyEvent` is addressed to the reader's connection, never to the whole bus.
//!
//! While locked the calls are still taken and remembered: Orca asks only once, and its commands
//! would be dead after the unlock.

use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

use gio::{
    DBusConnection,
    glib::variant::{ToVariant, Variant},
};
use koema_config::noop;
use smithay::{
    backend::input::{InputTime, KeyState},
    input::keyboard::{Keycode, Keysym, KeysymHandle},
    reexports::calloop::channel,
};

use crate::{
    State,
    session_bus::{Link, link, on_leave, own_name},
};

const NAME: &str = "org.freedesktop.a11y.Manager";
const PATH: &str = "/org/freedesktop/a11y/Manager";
const INTERFACE: &str = "org.freedesktop.a11y.KeyboardMonitor";
const XML: &str = r#"<node>
  <interface name="org.freedesktop.a11y.KeyboardMonitor">
    <method name="GrabKeyboard"/>
    <method name="UngrabKeyboard"/>
    <method name="WatchKeyboard"/>
    <method name="UnwatchKeyboard"/>
    <method name="SetKeyGrabs">
      <arg type="au" name="modifiers" direction="in"/>
      <arg type="a(uu)" name="keystrokes" direction="in"/>
    </method>
    <signal name="KeyEvent">
      <arg type="b" name="released"/>
      <arg type="u" name="state"/>
      <arg type="u" name="keysym"/>
      <arg type="u" name="unichar"/>
      <arg type="q" name="keycode"/>
    </signal>
  </interface>
</node>"#;

/// How long the reader's start waits for the name: at-spi2-core looks for it only once, as the
/// reader comes up. Past it the reader starts all the same, and speaks without its keys.
const NAME_WAIT: Duration = Duration::from_secs(3);

/// The second press of the reader's key within this time of the first is the key's own: how
/// Caps Lock still locks while it is the reader's.
const DOUBLE_TAP: Duration = Duration::from_millis(500);

/// The eight real modifiers of XKB, as `state` and the keystrokes' masks count them. at-spi2-core
/// adds a bit of its own for the reader's key, above these, which so never matches: those
/// commands come by the key being held.
const REAL_MODIFIERS: u32 = 0xff;

/// What the thread that answers on the bus tells the main loop.
enum Event {
    /// The name was asked for: the reader may start.
    Ready,
    /// The reader, the process `pid` at `sender`, asks for `what`.
    Asked {
        connection: DBusConnection,
        sender: String,
        pid: u32,
        what: Ask,
    },
    /// This connection left the bus.
    Left(String),
    /// There is no bus (any more).
    NoBus,
}

enum Ask {
    Grab(bool),
    Watch(bool),
    Keys {
        modifiers: Vec<u32>,
        keystrokes: Vec<(u32, u32)>,
    },
}

/// The reader's connection and what it asked for.
struct Client {
    connection: DBusConnection,
    name: String,
    /// It alone gets every key.
    grab: bool,
    /// It hears every key, which the apps get too.
    watch: bool,
    /// The keysyms of the reader's key.
    modifiers: Vec<u32>,
    /// The keysym and the exact modifiers of each key kept for it.
    keystrokes: Vec<(u32, u32)>,
}

/// A key as the keymap has it just before the event, which is how the reader wants it told.
struct Key {
    code: Keycode,
    sym: Keysym,
    /// Without Shift and the locks. `None` on the keypad, where Num Lock makes it another key.
    plain: Option<Keysym>,
    modifiers: u32,
    /// On the keypad with Num Lock on: the reader has no commands there, whatever it registered.
    /// Orca takes Num Lock for off until it sees its key, and ignores what it is then told.
    ///
    /// The other way round there is no cure here: Num Lock seen on by Orca and turned off on the lock
    /// screen, where it hears nothing. It has given its keypad commands up, so there is nothing to keep
    /// for it, and those keys go to the app until Num Lock is pressed twice.
    types: bool,
}

/// What becomes of a key once the reader was told of it.
#[derive(Debug, PartialEq)]
pub(crate) enum Fate {
    /// It goes on as if there were no reader.
    Pass,
    /// It is the reader's: only the shortcuts that get the user out still run.
    Withhold,
    /// The reader's own key: not even the keymap hears of it, or Caps Lock would lock. Its release
    /// needs no care: the seat drops that of a key it does not know as held.
    Hide,
}

#[derive(Default)]
pub(crate) struct ReaderKeys {
    /// Ends the thread when dropped.
    link: Option<Link>,
    /// The process of the reader running now, 0 for none, for the thread to compare callers with.
    reader: Arc<AtomicU32>,
    /// The reader's first start waits for the name until this time.
    starting: Option<Instant>,
    client: Option<Client>,
    /// The reader's keys held now.
    held: Vec<Keycode>,
    /// The reader's key last pressed alone, and when.
    tap: Option<(Keycode, u32)>,
    /// The presses the reader was told of without their releases.
    told: Vec<(Keycode, Keysym)>,
    /// The modifiers withheld and still down: the app is told of them as state, the release too,
    /// even if the reader is gone by then.
    kept_modifiers: Vec<Keycode>,
    /// The key being handled was withheld (see [`State::filter_shortcut`]).
    pub(crate) withheld: bool,
}

impl Client {
    fn tell(&self, released: bool, state: u32, sym: Keysym, code: Keycode) {
        let unichar = sym.key_char().map_or(0, u32::from);
        let event = (released, state, sym.raw(), unichar, code.raw() as u16);
        // a closed connection: `NoBus` is on its way
        let _ = self.connection.emit_signal(
            Some(&self.name),
            PATH,
            INTERFACE,
            "KeyEvent",
            Some(&event.to_variant()),
        );
    }

    fn keeps(&self, key: &Key) -> bool {
        !key.types
            && self.keystrokes.iter().any(|&(sym, modifiers)| {
                modifiers == key.modifiers
                    && (sym == key.sym.raw() || key.plain.is_some_and(|plain| sym == plain.raw()))
            })
    }
}

impl ReaderKeys {
    /// Whether a reader asked for keys.
    pub(crate) fn in_use(&self) -> bool {
        self.client.is_some()
    }

    /// Whether the modifier `code`, which goes to no app, is kept from them for the reader, and not
    /// by a mode of Koema Comp's own.
    pub(crate) fn keeps_modifier(&mut self, code: Keycode, state: KeyState) -> bool {
        let kept = self.kept_modifiers.contains(&code);
        self.kept_modifiers.retain(|kept| *kept != code);
        if state == KeyState::Released {
            return kept;
        }
        if self.withheld {
            self.kept_modifiers.push(code);
        }
        self.withheld
    }

    /// Whether the reader's start must still wait for the name.
    pub(crate) fn hold_start(&mut self, now: Instant) -> bool {
        self.starting = self.starting.filter(|&until| now < until);
        self.starting.is_some()
    }

    /// The reader running now, for the calls to be compared with; one that ended leaves nothing.
    pub(crate) fn set_reader(&mut self, pid: Option<u32>) {
        let pid = pid.unwrap_or(0);
        if self.reader.swap(pid, Ordering::SeqCst) != pid {
            self.forget();
        }
    }

    /// Forgets the reader's connection and everything it asked for.
    fn forget(&mut self) {
        self.release();
        self.client = None;
    }

    /// The reader stops hearing: it is told that every key it knows as held is up, or it would
    /// go on taking its own key as held, and none is held for it any more.
    pub(crate) fn release(&mut self) {
        for (code, sym) in std::mem::take(&mut self.told) {
            if let Some(client) = &self.client {
                client.tell(true, 0, sym, code);
            }
        }
        self.held.clear();
        self.tap = None;
    }

    fn pressed(&mut self, key: &Key, time: InputTime) -> Fate {
        let Some(client) = &self.client else {
            return Fate::Pass;
        };
        let mut fate = match client.grab || !self.held.is_empty() || client.keeps(key) {
            true => Fate::Withhold,
            false => Fate::Pass,
        };
        let last = self.tap.take();
        if client.modifiers.contains(&key.sym.raw()) {
            let again = last.is_some_and(|(code, at)| {
                code == key.code && u128::from(time.millis().wrapping_sub(at)) <= DOUBLE_TAP.as_millis()
            });
            if !again {
                self.tap = Some((key.code, time.millis()));
                self.held.push(key.code);
                fate = Fate::Hide;
            } else if !client.grab {
                fate = Fate::Pass;
            }
        }
        if client.watch || fate != Fate::Pass {
            client.tell(false, key.modifiers, key.sym, key.code);
            self.told.push((key.code, key.sym));
        }
        fate
    }

    /// A release is told only if its press was.
    fn released(&mut self, key: &Key) {
        if let Some(i) = self.told.iter().position(|(code, _)| *code == key.code) {
            // as it was pressed: Num Lock or Shift may have made it another key since
            let (code, sym) = self.told.swap_remove(i);
            if let Some(client) = &self.client {
                client.tell(true, key.modifiers, sym, code);
            }
        }
        self.held.retain(|code| *code != key.code);
    }
}

impl State {
    /// Answers the reader on the session bus, or on the bus at `address`, and holds its start
    /// until then. Needs the event loop (see [`set_loop_handle`](Self::set_loop_handle)). Never on
    /// the login screen, where nobody may hear the keys: the name is not even there.
    pub fn start_reader_keys(&mut self, address: Option<String>) {
        let Some(handle) = self.loop_handle.clone().filter(|_| !self.login_mode) else {
            return;
        };
        let (events, incoming) = channel::channel::<Event>();
        let source = handle.insert_source(incoming, |event, _, state| {
            if let channel::Event::Msg(event) = event {
                state.reader_keys_event(event);
            }
        });
        if source.is_err() {
            return;
        }
        let (gone, reader) = (events.clone(), self.reader_keys.reader.clone());
        self.reader_keys.starting = Some(Instant::now() + NAME_WAIT);
        self.reader_keys.link = Some(link(
            address,
            noop(
                "Koema Comp: sem o barramento da sessão: as teclas do leitor de tela não funcionam ({error}).",
            ),
            move |connection| serve(connection, events.clone(), reader.clone()),
            move || _ = gone.send(Event::NoBus),
        ));
    }

    fn reader_keys_event(&mut self, event: Event) {
        let keys = &mut self.reader_keys;
        match event {
            Event::Ready => keys.starting = None,
            Event::NoBus => {
                keys.starting = None;
                keys.forget();
            }
            Event::Left(name) => {
                if keys.client.as_ref().is_some_and(|client| client.name == name) {
                    keys.forget();
                }
            }
            // of a reader that ended since it asked
            Event::Asked { pid, .. } if pid != keys.reader.load(Ordering::SeqCst) => {}
            Event::Asked {
                connection,
                sender,
                what,
                ..
            } => {
                if keys.client.as_ref().is_none_or(|client| client.name != sender) {
                    keys.forget();
                }
                let client = keys.client.get_or_insert_with(|| Client {
                    connection,
                    name: sender,
                    grab: false,
                    watch: false,
                    modifiers: Vec::new(),
                    keystrokes: Vec::new(),
                });
                match what {
                    Ask::Grab(on) => client.grab = on,
                    Ask::Watch(on) => client.watch = on,
                    Ask::Keys {
                        modifiers,
                        keystrokes,
                    } => (client.modifiers, client.keystrokes) = (modifiers, keystrokes),
                }
            }
        }
    }

    /// Whether the reader may hear the keys now: only while it is wanted (not while its farewell
    /// is said), and never on the login screen, with the session locked, nor from the moment the
    /// lock is asked for: what is typed while the lock screen starts may be the password already.
    fn reader_hears(&self) -> bool {
        !self.is_locked()
            && !self.lock.asked
            && !self.login_mode
            && self.screen_reader.as_ref().is_some_and(|reader| reader.wanted())
    }

    /// Tells the reader of a key, when it may hear it, and says what becomes of the key.
    pub(crate) fn key_of_the_reader(&mut self, code: Keycode, state: KeyState, time: InputTime) -> Fate {
        if !self.reader_keys.in_use() {
            return Fate::Pass;
        }
        let keyboard = self.keyboard();
        let state_now = keyboard.modifier_state();
        let modifiers = state_now.serialized;
        let modifiers = (modifiers.depressed | modifiers.latched | modifiers.locked) & REAL_MODIFIERS;
        let (sym, plain) = keyboard.with_xkb_state(self, |context| {
            let key = KeysymHandle::new(context.xkb(), code);
            (key.modified_sym(), key.raw_syms().first().copied())
        });
        let key = Key {
            code,
            sym,
            plain: plain.filter(|plain| !plain.is_keypad_key()),
            modifiers,
            types: state_now.num_lock && sym.is_keypad_key(),
        };
        let hears = self.reader_hears();
        let keys = &mut self.reader_keys;
        match state {
            KeyState::Pressed if hears => return keys.pressed(&key, time),
            KeyState::Pressed => {}
            KeyState::Released => keys.released(&key),
        }
        Fate::Pass
    }
}

/// The process at the other end of `sender`, as the bus itself knows it.
///
/// shortcut: a number, which the kernel may give again: a program that connected, handed its
/// connection to another and ended has it taken for the reader's, at any time while it stays open,
/// if a later reader gets that same number, and then hears the keys. Compare the bus's `ProcessFD`
/// with a pidfd of the reader if that ever matters more than the bus being open to the user's
/// programs that listen to it, which hear the same with less work.
fn process_of(connection: &DBusConnection, sender: &str) -> Option<u32> {
    let reply = connection
        .call_sync(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "GetConnectionUnixProcessID",
            Some(&(sender,).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            1000,
            gio::Cancellable::NONE,
        )
        .ok()?;
    reply.get::<(u32,)>().map(|(pid,)| pid).filter(|&pid| pid != 0)
}

/// Offers the object and the name on `connection`, for as long as what it returns lives.
fn serve(
    connection: &DBusConnection,
    events: channel::Sender<Event>,
    reader: Arc<AtomicU32>,
) -> gio::SignalSubscription {
    let info = gio::DBusNodeInfo::for_xml(XML)
        .expect("the interface is valid")
        .lookup_interface(INTERFACE)
        .expect("the interface is there");
    let asked = events.clone();
    // the object before the name: a call that comes with the name finds it
    let registered = connection
        .register_object(PATH, &info)
        .method_call(move |connection, sender, _, _, method, args, invocation| {
            let sender = sender.unwrap_or_default().to_owned();
            let pid = process_of(&connection, &sender);
            let Some(pid) = pid.filter(|&pid| pid == reader.load(Ordering::SeqCst)) else {
                return invocation.return_dbus_error(
                    "org.freedesktop.DBus.Error.AccessDenied",
                    "only the screen reader the compositor started may ask for the keys",
                );
            };
            let Some(what) = ask(method, &args) else {
                return invocation
                    .return_dbus_error("org.freedesktop.DBus.Error.UnknownMethod", "no such method");
            };
            let _ = asked.send(Event::Asked {
                connection,
                sender,
                pid,
                what,
            });
            invocation.return_value(None);
        })
        .build();
    if let Err(error) = registered {
        crate::logind::say(noop("Koema Comp: {error}"), &error);
    }
    let left = events.clone();
    let watch = on_leave(connection, move |name| _ = left.send(Event::Left(name)));
    if !own_name(connection, NAME) {
        eprintln!(
            "{}",
            gettextrs::gettext(
                "Koema Comp: outro programa responde por org.freedesktop.a11y.Manager; as teclas do leitor de tela não funcionam."
            )
        );
    }
    let _ = events.send(Event::Ready);
    watch
}

fn ask(method: &str, args: &Variant) -> Option<Ask> {
    Some(match method {
        "GrabKeyboard" => Ask::Grab(true),
        "UngrabKeyboard" => Ask::Grab(false),
        "WatchKeyboard" => Ask::Watch(true),
        "UnwatchKeyboard" => Ask::Watch(false),
        "SetKeyGrabs" => {
            let (modifiers, keystrokes) = args.get()?;
            Ask::Keys {
                modifiers,
                keystrokes,
            }
        }
        _ => return None,
    })
}

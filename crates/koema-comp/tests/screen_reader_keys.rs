//! The leitor de tela's own keys (`org.freedesktop.a11y.KeyboardMonitor`), on a private bus. The
//! reader is this test program itself, started by Koema Comp as its child, for it is by the process
//! that Koema Comp knows the reader: no real Orca, speech or sound is ever started.

mod common;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_bus/mod.rs"]
mod private_bus;

use std::{
    cell::Cell,
    io::Write as _,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use common::*;
use glib::variant::ToVariant;
use koema_comp::{Modifier, screen_reader::ScreenReader, shell::RestartPolicy};
use private_bus::Bus;
use smithay::{
    backend::input::{InputTime, KeyState},
    input::keyboard::Keycode,
    reexports::{
        calloop::EventLoop,
        rustix::process::{Pid, Signal, kill_process},
    },
};

const NAME: &str = "org.freedesktop.a11y.Manager";
const PATH: &str = "/org/freedesktop/a11y/Manager";
const INTERFACE: &str = "org.freedesktop.a11y.KeyboardMonitor";

const BUS: &str = "KOEMA_TEST_READER_BUS";
const DIR: &str = "KOEMA_TEST_READER_DIR";

/// XKB keysyms and the evdev codes of their keys.
const INSERT: (u32, u32) = (0xff63, 110);
const CAPS_LOCK: (u32, u32) = (0xffe5, 58);
const KP_HOME: u32 = 0xff95;
const NUM_LOCK: u32 = 69;
const KP_7: u32 = 71;
const KP_INSERT: (u32, u32) = (0xff9e, 82);
/// Divide, multiply, subtract, add and Enter: the same keysym with Num Lock on and off.
const KP_OPERATORS: [(u32, u32); 5] = [(0xffaf, 98), (0xffaa, 55), (0xffad, 74), (0xffab, 78), (0xff8d, 96)];
const H: u32 = 35;
const S: u32 = 31;
const LEFTCTRL: u32 = 29;
const LEFTSHIFT: u32 = 42;
const LEFTALT: u32 = 56;
const LEFTMETA: u32 = 125;
const F3: u32 = 61;
const ESC: u32 = 1;
const PRINT: u32 = 99;

/// A call to the interface, or a ping of the object: whatever was told before its answer has come.
fn call(bus: &gio::DBusConnection, line: &str) -> Result<(), glib::Error> {
    let mut words = line.split_whitespace();
    let method = words.next().unwrap();
    let number = |word: &str| u32::from_str_radix(word, 16).unwrap();
    let (interface, args) = match method {
        "Ping" => ("org.freedesktop.DBus.Peer", None),
        "SetKeyGrabs" => {
            // modifiers as `ff63`, keystrokes as `68:1`
            let (mut modifiers, mut keystrokes) = (Vec::new(), Vec::new());
            for word in words {
                match word.split_once(':') {
                    Some((sym, mask)) => keystrokes.push((number(sym), number(mask))),
                    None => modifiers.push(number(word)),
                }
            }
            (INTERFACE, Some((modifiers, keystrokes).to_variant()))
        }
        _ => (INTERFACE, None),
    };
    let none = gio::Cancellable::NONE;
    let flags = gio::DBusCallFlags::NONE;
    bus.call_sync(
        Some(NAME),
        PATH,
        interface,
        method,
        args.as_ref(),
        None,
        flags,
        5000,
        none,
    )
    .map(|_| ())
}

/// Every `KeyEvent` that reaches `bus`, as a line: up or down, the state, the keysym and the
/// character in hexadecimal, the keycode.
fn listen(bus: &gio::DBusConnection, heard: impl Fn(String) + 'static) -> gio::SignalSubscription {
    let flags = gio::DBusSignalFlags::NONE;
    bus.subscribe_to_signal(
        None,
        Some(INTERFACE),
        Some("KeyEvent"),
        None,
        None,
        flags,
        move |signal| {
            let (released, state, sym, unichar, code): (bool, u32, u32, u32, u16) =
                signal.parameters.get().expect("(buuuq)");
            let way = if released { "up" } else { "down" };
            heard(format!("{way} {state:x} {sym:x} {unichar:x} {code}"));
        },
    )
}

/// Not a test: the reader the tests below have Koema Comp start. Does each line of the file `do`
/// and answers it in `said`; what it hears goes to `heard`.
#[test]
#[ignore = "the stand-in reader, started by the other tests"]
fn stand_in_reader() {
    let (Ok(address), Ok(dir)) = (std::env::var(BUS), std::env::var(DIR)) else {
        return;
    };
    let dir = PathBuf::from(dir);
    let write = |file: &str, line: &str| {
        let mut options = std::fs::OpenOptions::new();
        let mut file = options.append(true).create(true).open(dir.join(file)).unwrap();
        file.write_all(format!("{line}\n").as_bytes()).unwrap();
    };
    if address == "none" {
        write("said", "up");
        std::thread::sleep(Duration::from_secs(30));
        return;
    }
    let context = glib::MainContext::new();
    let body = || {
        let flags = gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
            | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION;
        let none = gio::Cancellable::NONE;
        let bus = gio::DBusConnection::for_address_sync(&address, flags, None, none).unwrap();
        let file = dir.clone();
        let _listening = listen(&bus, move |line| {
            let mut options = std::fs::OpenOptions::new();
            let mut file = options
                .append(true)
                .create(true)
                .open(file.join("heard"))
                .unwrap();
            file.write_all(format!("{line}\n").as_bytes()).unwrap();
        });
        let named = private_bus::owner(&bus, NAME).is_some();
        write("said", if named { "up" } else { "up, and no name" });
        let mut done = 0;
        loop {
            let lines = std::fs::read_to_string(dir.join("do")).unwrap_or_default();
            for line in lines.lines().skip(done) {
                if line == "Close" {
                    bus.close_sync(gio::Cancellable::NONE).unwrap();
                    write("said", "done");
                    std::thread::sleep(Duration::from_secs(30));
                    return;
                }
                let answer = call(&bus, line);
                while context.pending() {
                    context.iteration(false);
                }
                write(
                    "said",
                    &answer.map_or_else(|error| error.to_string(), |()| "done".into()),
                );
                done += 1;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    context.with_thread_default(body).unwrap();
}

struct Desk {
    koema_comp: Headless,
    event_loop: EventLoop<'static, koema_comp::State>,
    bus: Option<Bus>,
    dir: PathBuf,
    app: App,
    /// The time of the keys, in milliseconds.
    clock: u32,
}

fn stand_in(address: &str, dir: &Path) -> ScreenReader {
    ScreenReader::new(
        std::env::current_exe().unwrap().into(),
        ["--exact", "stand_in_reader", "--ignored", "--nocapture"]
            .map(Into::into)
            .to_vec(),
        vec![(BUS.into(), address.into()), (DIR.into(), dir.into())],
        RestartPolicy::default(),
    )
}

/// A configuration folder with the reader on, emptied first.
fn folder(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("reader-keys-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("appearance.toml"),
        "[accessibility]\nscreen_reader = true\n",
    )
    .unwrap();
    dir
}

impl Desk {
    /// Koema Comp with an app in focus and the reader up.
    fn new(name: &str) -> Self {
        let bus = Bus::start(&format!("reader-keys-{name}"));
        let reader = stand_in(&bus.address, &folder(name));
        Self::with(name, bus, reader)
    }

    fn with(name: &str, bus: Bus, reader: ScreenReader) -> Self {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("reader-keys-{name}"));
        let event_loop = EventLoop::<koema_comp::State>::try_new().unwrap();
        let mut koema_comp = Headless::new();
        koema_comp.state.set_loop_handle(event_loop.handle());
        koema_comp.state.set_modifier(Modifier::Super);
        // before the reader runs, for its nudge not to take the keyboard from the window
        let app = koema_comp.open_app(200, 100);
        koema_comp.state.screen_reader = Some(reader);
        koema_comp.state.load_config(&dir);
        koema_comp.state.start_reader_keys(Some(bus.address.clone()));
        // the loop did not run yet, so the name is not known to be there: the reader waits
        koema_comp.state.poll_screen_reader(Instant::now());
        assert_eq!(koema_comp.state.screen_reader.as_ref().unwrap().pid(), None);
        let mut desk = Self {
            koema_comp,
            event_loop,
            bus: Some(bus),
            dir,
            app,
            clock: 10_000,
        };
        desk.until("the reader is up", |desk| desk.lines("said").len() == 1);
        assert_eq!(desk.lines("said"), ["up"], "the name was there before the reader");
        desk
    }

    fn lines(&self, file: &str) -> Vec<String> {
        let text = std::fs::read_to_string(self.dir.join(file)).unwrap_or_default();
        // a line being written has no end yet
        let whole = &text[..text.rfind('\n').map_or(0, |end| end + 1)];
        whole.lines().map(str::to_owned).collect()
    }

    fn pump(&mut self) {
        self.event_loop
            .dispatch(Some(Duration::from_millis(5)), &mut self.koema_comp.state)
            .unwrap();
        self.koema_comp.state.poll_screen_reader(Instant::now());
        self.koema_comp.dispatch();
    }

    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let waiting = Instant::now();
        while !done(self) {
            assert!(waiting.elapsed() < Duration::from_secs(20), "never: {what}");
            self.pump();
        }
    }

    /// Has the reader do `line`, and gives its answer.
    fn ask(&mut self, line: &str) -> String {
        let before = self.lines("said").len();
        let mut asked = self.lines("do").join("\n");
        asked.push_str(&format!("\n{line}\n"));
        std::fs::write(self.dir.join("do.new"), asked.trim_start()).unwrap();
        std::fs::rename(self.dir.join("do.new"), self.dir.join("do")).unwrap();
        self.until(line, |desk| desk.lines("said").len() > before);
        // what it asked is in the loop's channel by now
        self.pump();
        self.lines("said")[before].clone()
    }

    fn asks(&mut self, line: &str) {
        assert_eq!(self.ask(line), "done", "{line}");
    }

    /// What the reader heard since the last time.
    fn heard(&mut self) -> Vec<String> {
        self.asks("Ping");
        let lines = self.lines("heard");
        let _ = std::fs::remove_file(self.dir.join("heard"));
        lines
    }

    fn key(&mut self, code: u32, state: KeyState) {
        self.clock += 10;
        let time = InputTime::from_millis(self.clock);
        self.koema_comp.state.key(Keycode::new(code + 8), state, time);
    }

    fn down(&mut self, code: u32) {
        self.key(code, KeyState::Pressed);
    }

    fn up(&mut self, code: u32) {
        self.key(code, KeyState::Released);
    }

    /// Presses the keys in order and lets them go in reverse.
    fn chord(&mut self, codes: &[u32]) {
        for &code in codes {
            self.down(code);
        }
        for &code in codes.iter().rev() {
            self.up(code);
        }
    }

    /// The keys the app got since the last time, each press and release.
    fn app_got(&mut self) -> Vec<(u32, bool)> {
        self.koema_comp.sync(&mut [&mut self.app]);
        std::mem::take(&mut self.app.client.events.key_log)
    }

    /// Whether Caps Lock is locked, as the app was last told.
    fn caps_lock(&mut self) -> bool {
        self.koema_comp.sync(&mut [&mut self.app]);
        self.app.client.events.modifiers.0 & 2 != 0
    }

    fn unlock(&mut self, mut screen: common::lock::LockScreen) {
        // a frame, for the lock screen to be told that the session is locked
        render(
            &mut self.koema_comp,
            &mut koema_comp::render::BackgroundEffects::default(),
            &mut software_renderer(),
        );
        screen.lock.unlock_and_destroy();
        self.koema_comp.roundtrip(&mut screen.client);
        assert!(!self.koema_comp.state.is_locked());
        self.app_got();
    }

    fn reader(&self) -> &ScreenReader {
        self.koema_comp.state.screen_reader.as_ref().unwrap()
    }
}

fn typed(code: u32) -> [(u32, bool); 2] {
    [(code, true), (code, false)]
}

#[test]
fn only_the_reader_koema_comp_started_may_ask_for_the_keys() {
    let mut desk = Desk::new("others");
    let other = desk.bus.as_ref().unwrap().connect();
    // the name the other compositors trust proves nothing here
    let taken = other.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "RequestName",
        Some(&("org.gnome.Orca.KeyboardMonitor", 0u32).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        5000,
        gio::Cancellable::NONE,
    );
    assert!(taken.is_ok());
    for method in [
        "GrabKeyboard",
        "UngrabKeyboard",
        "WatchKeyboard",
        "UnwatchKeyboard",
        "SetKeyGrabs ff63 68:0",
    ] {
        let refused = call(&other, method).expect_err(method);
        assert!(refused.message().contains("AccessDenied"), "{method}: {refused}");
    }
    desk.pump();
    desk.chord(&[INSERT.1, H]);
    assert_eq!(desk.app_got().len(), 4, "nothing is kept from the app");
    assert!(desk.heard().is_empty(), "and nobody hears");
}

#[test]
fn the_reader_that_watches_hears_every_key_and_so_does_the_app_and_no_other_program() {
    let mut desk = Desk::new("watch");
    let other = desk.bus.as_ref().unwrap().connect();
    let overheard = Rc::new(Cell::new(0));
    let counted = overheard.clone();
    let _listening = listen(&other, move |_| counted.set(counted.get() + 1));

    desk.asks("WatchKeyboard");
    desk.chord(&[LEFTSHIFT, H]);
    // the state is that from before each key; Shift_L, H
    assert_eq!(
        desk.heard(),
        [
            "down 0 ffe1 0 50",
            "down 1 48 48 43",
            "up 1 48 48 43",
            "up 1 ffe1 0 50"
        ]
    );
    assert_eq!(
        desk.app_got(),
        [(LEFTSHIFT, true), (H, true), (H, false), (LEFTSHIFT, false)]
    );
    call(&other, "Ping").unwrap();
    while glib::MainContext::default().iteration(false) {}
    assert_eq!(overheard.get(), 0, "addressed to the reader alone");

    desk.asks("UnwatchKeyboard");
    desk.chord(&[H]);
    assert!(desk.heard().is_empty());
    assert_eq!(desk.app_got(), typed(H));
}

#[test]
fn the_readers_key_and_what_is_pressed_with_it_are_the_readers_alone() {
    let mut desk = Desk::new("modifier");
    desk.asks("SetKeyGrabs ff63");
    desk.chord(&[INSERT.1, H]);
    assert_eq!(
        desk.heard(),
        [
            "down 0 ff63 0 118",
            "down 0 68 68 43",
            "up 0 68 68 43",
            "up 0 ff63 0 118"
        ]
    );
    assert!(desk.app_got().is_empty());

    // Shift with it is told in the state, and is still held for the app after it
    desk.down(INSERT.1);
    desk.down(LEFTSHIFT);
    desk.chord(&[H]);
    desk.up(INSERT.1);
    assert_eq!(desk.heard()[2], "down 1 48 48 43");
    desk.koema_comp.sync(&mut [&mut desk.app]);
    assert_eq!(
        desk.app.client.events.modifiers_held, 1,
        "Shift still down, the next letter is a capital"
    );
    desk.up(LEFTSHIFT);
    // without it the keys are the app's again, and nobody else hears them
    desk.chord(&[H]);
    assert_eq!(desk.app_got(), typed(H));
    assert_eq!(desk.heard(), ["up 1 ffe1 0 50"]);
}

/// A shortcut of Koema Comp's does not run with the reader's key held, nor is Super then a tap.
#[test]
fn with_the_readers_key_held_no_shortcut_runs_but_the_ways_out() {
    let mut desk = Desk::new("shortcuts");
    let went_to = Rc::new(Cell::new(0));
    let told = went_to.clone();
    desk.koema_comp.state.switch_vt = Some(Box::new(move |vt| told.set(vt)));
    desk.asks("SetKeyGrabs ff63");
    // Super+Up maximizes the window
    desk.chord(&[INSERT.1, LEFTMETA, KEY_UP.raw() - 8]);
    let window = desk.koema_comp.window(&desk.app);
    assert!(!window.is_maximized());
    desk.chord(&[INSERT.1, LEFTCTRL, LEFTALT, F3]);
    assert_eq!(went_to.get(), 3);
    desk.chord(&[LEFTMETA, KEY_UP.raw() - 8]);
    assert!(window.is_maximized(), "the shortcut is the one that maximizes");
}

#[test]
fn caps_lock_as_the_readers_key_locks_only_at_a_second_tap() {
    let mut desk = Desk::new("caps-lock");
    desk.asks("SetKeyGrabs ffe5");
    desk.chord(&[CAPS_LOCK.1]);
    // far from the tap before
    desk.clock += 2000;
    desk.chord(&[CAPS_LOCK.1]);
    desk.chord(&[H]);
    assert!(!desk.caps_lock(), "two taps far apart");
    desk.clock += 2000;
    desk.chord(&[CAPS_LOCK.1]);
    desk.chord(&[H]);
    desk.chord(&[CAPS_LOCK.1]);
    assert!(!desk.caps_lock(), "a key between them");
    desk.app_got();

    desk.clock += 2000;
    desk.chord(&[CAPS_LOCK.1]);
    desk.chord(&[CAPS_LOCK.1]);
    assert!(desk.caps_lock());
    assert_eq!(desk.app_got(), typed(CAPS_LOCK.1), "the second one is the app's");
}

#[test]
fn a_registered_key_is_kept_only_with_its_exact_modifiers() {
    let mut desk = Desk::new("keystrokes");
    // h, Shift+h and the keypad's Home, with their Num Lock and Caps Lock forms
    desk.asks(&format!(
        "SetKeyGrabs 68:0 68:10 68:2 68:12 68:1 {KP_HOME:x}:0 {KP_HOME:x}:10"
    ));
    desk.chord(&[H]);
    assert_eq!(desk.heard(), ["down 0 68 68 43", "up 0 68 68 43"]);
    desk.chord(&[LEFTSHIFT, H]);
    assert_eq!(desk.heard(), ["down 1 48 48 43", "up 1 48 48 43"]);
    assert_eq!(desk.app_got(), typed(LEFTSHIFT), "Shift alone is the app's");

    desk.chord(&[LEFTCTRL, H]);
    assert_eq!(desk.app_got().len(), 4, "Ctrl+h is another key");
    desk.chord(&[KP_7]);
    assert!(desk.app_got().is_empty(), "Home");
    desk.chord(&[NUM_LOCK]);
    desk.app_got();
    desk.chord(&[KP_7]);
    assert_eq!(desk.app_got(), typed(KP_7), "with Num Lock it types a 7");
    desk.heard();

    // Caps Lock on, h is still h
    desk.chord(&[CAPS_LOCK.1]);
    desk.app_got();
    desk.chord(&[H]);
    assert!(desk.app_got().is_empty());

    // the list is replaced whole
    desk.asks("SetKeyGrabs");
    desk.chord(&[H]);
    assert_eq!(desk.app_got(), typed(H));
}

/// Orca takes Num Lock for off until it sees its key pressed, registers its keypad commands and then
/// ignores them, because each event says that Num Lock is on.
#[test]
fn with_num_lock_on_the_keypad_types_whatever_the_reader_registered() {
    let mut desk = Desk::new("numlock");
    let kept: Vec<String> = KP_OPERATORS.iter().map(|(sym, _)| format!("{sym:x}:0 {sym:x}:10")).collect();
    desk.asks(&format!("SetKeyGrabs {:x} {}", KP_INSERT.0, kept.join(" ")));
    for (_, code) in KP_OPERATORS {
        desk.chord(&[code]);
        assert!(desk.app_got().is_empty(), "with Num Lock off {code} is a command");
    }
    desk.chord(&[KP_INSERT.1, H]);
    assert!(desk.app_got().is_empty(), "and the 0 key is the reader's own");

    desk.chord(&[NUM_LOCK]);
    desk.app_got();
    for (_, code) in KP_OPERATORS {
        desk.chord(&[code]);
        assert_eq!(desk.app_got(), typed(code), "with Num Lock on {code} types");
    }
    desk.chord(&[KP_INSERT.1]);
    assert_eq!(desk.app_got(), typed(KP_INSERT.1), "and so does the 0");

    desk.chord(&[NUM_LOCK]);
    desk.app_got();
    desk.chord(&[KP_OPERATORS[3].1]);
    assert!(desk.app_got().is_empty(), "off again, a command again");
}

/// Num Lock pressed while a key of the keypad is down makes it another key: the reader hears let go the one
/// it heard pressed, or it would go on taking its own key as held.
#[test]
fn a_key_is_let_go_as_the_one_it_was_pressed_as() {
    let mut desk = Desk::new("same-key");
    desk.asks(&format!("SetKeyGrabs {:x}", KP_INSERT.0));
    desk.down(KP_INSERT.1);
    desk.chord(&[NUM_LOCK]);
    desk.up(KP_INSERT.1);
    let heard = desk.heard();
    assert_eq!(heard[0], "down 0 ff9e 0 90");
    assert_eq!(heard[3], "up 10 ff9e 0 90", "{heard:?}");
}

#[test]
fn the_whole_keyboard_is_the_readers_until_it_gives_it_back_but_for_the_ways_out() {
    let mut desk = Desk::new("grab");
    let went_to = Rc::new(Cell::new(0));
    let told = went_to.clone();
    desk.koema_comp.state.switch_vt = Some(Box::new(move |vt| told.set(vt)));
    desk.asks("GrabKeyboard");
    desk.chord(&[H]);
    assert_eq!(desk.heard(), ["down 0 68 68 43", "up 0 68 68 43"]);
    assert!(desk.app_got().is_empty());
    // Num Lock pressed meanwhile holds for the app too
    desk.chord(&[NUM_LOCK]);
    desk.koema_comp.sync(&mut [&mut desk.app]);
    assert_eq!(desk.app.client.events.modifiers.0, 0x10);
    assert!(desk.app_got().is_empty());

    desk.chord(&[LEFTCTRL, LEFTALT, F3]);
    assert_eq!(went_to.get(), 3, "another TTY");
    desk.asks("UngrabKeyboard");
    desk.chord(&[H]);
    assert_eq!(desk.app_got(), typed(H));

    // a reader that does not give it back is turned off by its shortcut
    desk.asks("GrabKeyboard");
    desk.chord(&[LEFTMETA, LEFTALT, S]);
    assert!(!desk.reader().wanted());
    desk.chord(&[H]);
    assert_eq!(desk.app_got(), typed(H));
}

/// A reader that hangs with the whole keyboard its own: Koema Comp does not wait for it, and each
/// way out works.
#[test]
fn a_reader_that_hangs_with_the_whole_keyboard_leaves_every_way_out() {
    let mut desk = Desk::new("hangs");
    let asked = Rc::new(Cell::new(0));
    let counted = asked.clone();
    let count = move || counted.set(counted.get() + 1);
    desk.koema_comp.state.set_lock_request(Some(Box::new(count)));
    desk.asks("WatchKeyboard");
    desk.asks("GrabKeyboard");
    let pid = Pid::from_raw(desk.reader().pid().unwrap() as i32).unwrap();
    kill_process(pid, Signal::STOP).unwrap();

    let start = Instant::now();
    for _ in 0..200 {
        desk.chord(&[H]);
    }
    assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
    assert!(desk.app_got().is_empty(), "still the reader's");

    desk.chord(&[LEFTMETA, ESC]);
    assert_eq!(asked.get(), 1, "the lock is asked for");
    assert!(!desk.koema_comp.state.quit_requested);
    desk.chord(&[LEFTMETA, LEFTSHIFT, KEY_E.raw() - 8]);
    assert!(desk.koema_comp.state.quit_requested, "the session ends");
    desk.chord(&[LEFTMETA, LEFTALT, S]);
    assert!(!desk.reader().wanted());
    desk.app_got();
    desk.chord(&[H]);
    assert_eq!(desk.app_got(), typed(H));
}

/// While the Koema Shell asks a password the reader turns off and on by its shortcut, and one that has
/// the whole keyboard leaves its ways out, but for the end of the session.
#[test]
fn with_the_password_window_up_the_reader_turns_on_and_off_and_the_lock_works() {
    use wayland_protocols_wlr::layer_shell::v1::client::{
        zwlr_layer_shell_v1::Layer, zwlr_layer_surface_v1::KeyboardInteractivity,
    };
    let mut desk = Desk::new("password");
    let asked = Rc::new(Cell::new(0));
    let counted = asked.clone();
    let count = move || counted.set(counted.get() + 1);
    desk.koema_comp.state.set_lock_request(Some(Box::new(count)));
    let mut shell = desk.koema_comp.connect_shell();
    let seat: wayland_client::protocol::wl_seat::WlSeat = shell.bind(9);
    seat.get_keyboard(&shell.qh, ());
    let exclusive = KeyboardInteractivity::Exclusive;
    let _prompt = open_panel(&mut desk.koema_comp, &mut shell, Layer::Overlay, exclusive);
    let reader = [LEFTMETA, LEFTALT, S];
    for wanted in [false, true] {
        desk.chord(&reader);
        assert_eq!(desk.reader().wanted(), wanted);
    }
    desk.until("the reader is up again", |desk| desk.lines("said").len() == 2);
    desk.asks("GrabKeyboard");
    desk.chord(&[LEFTMETA, ESC]);
    assert_eq!(asked.get(), 1, "the lock is asked for");
    desk.chord(&[LEFTMETA, LEFTSHIFT, KEY_E.raw() - 8]);
    assert!(!desk.koema_comp.state.quit_requested, "the session does not end");
    desk.chord(&reader);
    assert!(!desk.reader().wanted());
    // no shortcut's key is typed in the password; a letter is
    desk.chord(&[KEY_A]);
    desk.koema_comp.roundtrip(&mut shell);
    let keys = &shell.events.keys;
    assert!(keys.ends_with(&[KEY_A]), "{keys:?}");
    assert!(![S, ESC].iter().any(|key| keys.contains(key)), "{keys:?}");
}

/// The keyboard is away from a window that opened, for the reader to hear of it, when the reader's
/// key and Shift go up; then another window takes the keyboard.
#[test]
fn the_readers_key_let_go_while_the_keyboard_is_away_is_let_go() {
    let mut desk = Desk::new("away");
    desk.asks("SetKeyGrabs ff63");
    let mut first = desk.koema_comp.open_app(200, 100);
    desk.down(LEFTSHIFT);
    desk.down(INSERT.1);
    let due = Instant::now() + Duration::from_secs(5);
    desk.koema_comp.state.poll_screen_reader(due);
    desk.koema_comp.sync(&mut [&mut first]);
    assert!(
        first.client.events.keyboard_focus.is_none(),
        "the keyboard is away"
    );
    desk.up(INSERT.1);
    desk.up(LEFTSHIFT);
    desk.chord(&[KEY_A]);

    let mut second = desk.koema_comp.open_app(200, 100);
    desk.chord(&[H]);
    desk.koema_comp.sync(&mut [&mut first, &mut second]);
    assert_eq!(second.client.events.keys, [H], "the keyboard is the apps' again");
    assert_eq!(second.client.events.modifiers_held, 0, "and Shift is up");
    assert!(
        !first.client.events.keys.contains(&KEY_A),
        "a key typed meanwhile is nobody's"
    );
}

/// The same, with the window the keyboard was taken from closed meanwhile.
#[test]
fn the_readers_key_let_go_while_a_window_closes_without_the_keyboard_is_let_go() {
    let mut desk = Desk::new("away-closed");
    desk.asks("SetKeyGrabs ff63");
    let mut first = desk.koema_comp.open_app(200, 100);
    desk.down(INSERT.1);
    let due = Instant::now() + Duration::from_secs(5);
    desk.koema_comp.state.poll_screen_reader(due);
    desk.koema_comp.sync(&mut [&mut first]);
    assert!(
        first.client.events.keyboard_focus.is_none(),
        "the keyboard is away"
    );
    desk.up(INSERT.1);
    drop(first);
    desk.pump();
    let mut second = desk.koema_comp.open_app(200, 100);
    desk.chord(&[H]);
    desk.koema_comp.sync(&mut [&mut second]);
    assert_eq!(second.client.events.keys, [H], "the keyboard is the apps' again");
}

/// With the reader off the apps are told what they were before there were reader keys, a modifier
/// Koema Comp keeps to itself included: here Shift while a screenshot's area is chosen.
#[test]
fn with_the_reader_off_an_app_is_told_of_the_keys_as_if_there_were_no_reader() {
    let mut desk = Desk::new("reader-off");
    desk.chord(&[LEFTMETA, LEFTALT, S]);
    assert!(!desk.reader().wanted());
    desk.app_got();
    desk.app.client.events.modifiers_log.clear();

    desk.chord(&[LEFTSHIFT, H]);
    assert_eq!(
        desk.app_got(),
        [(LEFTSHIFT, true), (H, true), (H, false), (LEFTSHIFT, false)]
    );
    desk.chord(&[CAPS_LOCK.1]);
    desk.chord(&[CAPS_LOCK.1]);
    desk.chord(&[INSERT.1]);
    let keys = [typed(CAPS_LOCK.1), typed(CAPS_LOCK.1), typed(INSERT.1)].concat();
    assert_eq!(desk.app_got(), keys);
    let told = std::mem::take(&mut desk.app.client.events.modifiers_log);
    assert_eq!(told, [(1, 0), (0, 0), (2, 2), (0, 2), (2, 2), (0, 0)]);

    desk.chord(&[LEFTSHIFT, PRINT]);
    assert!(desk.koema_comp.state.choosing_area());
    assert_eq!(desk.app_got(), typed(LEFTSHIFT));
    assert_eq!(
        std::mem::take(&mut desk.app.client.events.modifiers_log),
        [(1, 0), (0, 0)]
    );
    desk.chord(&[LEFTSHIFT, H]);
    assert!(desk.app_got().is_empty());
    assert_eq!(desk.app.client.events.modifiers_log, [], "the choice's alone");
    desk.chord(&[ESC]);
    assert!(!desk.koema_comp.state.choosing_area());
    desk.chord(&[H]);
    assert_eq!(desk.app_got(), typed(H));
    assert_eq!(desk.app.client.events.modifiers_log, []);
}

/// From the lock being asked for, what is typed may be the password already: the reader hears none
/// of it while the lock screen starts. One that ends without locking gives the reader its keys back.
#[test]
fn from_the_moment_the_lock_is_asked_for_the_reader_hears_nothing() {
    let mut desk = Desk::new("lock-asked");
    desk.koema_comp.state.set_locker(Some("/usr/bin/true".into()));
    desk.asks("WatchKeyboard");
    desk.asks("SetKeyGrabs ff63");
    desk.down(LEFTMETA);
    desk.down(ESC);
    assert!(
        !desk.koema_comp.state.is_locked(),
        "the lock screen is only starting"
    );
    let told = desk.heard();
    let ups = told.iter().filter(|line| line.starts_with("up")).count();
    assert_eq!(
        (told.len(), ups),
        (4, 2),
        "what it knew as held is let go: {told:?}"
    );
    desk.up(ESC);
    desk.up(LEFTMETA);
    desk.app_got();
    desk.chord(&[H, INSERT.1]);
    assert!(desk.heard().is_empty());
    assert_eq!(desk.app_got().len(), 4, "nor is a key kept for it");

    // it ended with nothing locked
    let waiting = Instant::now();
    while desk.koema_comp.state.locker_pid().is_some() {
        assert!(
            waiting.elapsed() < Duration::from_secs(20),
            "never seen to have ended"
        );
        desk.koema_comp.state.tick_session(Instant::now());
    }
    desk.chord(&[H]);
    assert_eq!(desk.heard().len(), 2);

    // it locked: the keys come back with the unlock, before that lock screen is seen to have ended
    desk.chord(&[LEFTMETA, ESC]);
    desk.heard();
    let screen = desk.koema_comp.lock_session();
    desk.chord(&[H]);
    assert!(desk.heard().is_empty());
    desk.unlock(screen);
    assert!(desk.koema_comp.state.locker_pid().is_some());
    desk.chord(&[H]);
    assert_eq!(desk.heard().len(), 2);
}

/// What is typed on the lock screen is a password: the reader hears none of it, whatever it asked
/// for, and before or while the session is locked; nothing is kept from the lock screen either.
#[test]
fn locked_the_reader_hears_nothing_and_the_lock_screen_gets_every_key() {
    let mut desk = Desk::new("locked");
    desk.asks("WatchKeyboard");
    desk.asks("SetKeyGrabs ff63 68:0");
    desk.asks("GrabKeyboard");
    // the reader's key is held as the session locks
    desk.down(INSERT.1);
    assert_eq!(desk.heard(), ["down 0 ff63 0 118"]);
    let mut screen = desk.koema_comp.lock_session();
    assert_eq!(
        desk.heard(),
        ["up 0 ff63 0 118"],
        "it must not go on taking its key as held"
    );
    desk.up(INSERT.1);
    desk.chord(&[H]);
    desk.chord(&[INSERT.1, KEY_A]);
    // asked for while locked: taken, for after the unlock, and nothing is told
    desk.asks("GrabKeyboard");
    desk.asks("WatchKeyboard");
    desk.asks("SetKeyGrabs ff63");
    desk.chord(&[KEY_B]);
    // the Enter that sends the password goes up after the unlock
    let enter = KEY_ENTER.raw() - 8;
    desk.down(enter);
    assert!(desk.heard().is_empty());
    desk.koema_comp.roundtrip(&mut screen.client);
    let password = screen.client.events.keys.clone();
    assert_eq!(password, [H, INSERT.1, KEY_A, KEY_B, enter]);
    assert!(desk.app_got().is_empty());

    desk.unlock(screen);
    desk.up(enter);
    assert!(desk.heard().is_empty(), "not even that release");
    desk.app_got();

    // and its commands are back, with nothing asked again
    desk.asks("UngrabKeyboard");
    desk.chord(&[INSERT.1, H]);
    assert_eq!(desk.heard().len(), 4);
    assert!(desk.app_got().is_empty());
}

#[test]
fn on_the_login_screen_the_name_is_not_there_and_no_key_is_told() {
    // a login screen from its start: nobody answers on the bus
    let bus = Bus::start("reader-keys-login");
    let dir = folder("login");
    let mut event_loop = EventLoop::<koema_comp::State>::try_new().unwrap();
    let mut koema_comp = Headless::new();
    koema_comp.state.login_mode = true;
    koema_comp.state.set_loop_handle(event_loop.handle());
    koema_comp.state.login_state_dir = Some(dir.clone());
    koema_comp.state.screen_reader = Some(stand_in("none", &dir));
    koema_comp.state.load_config(&dir);
    koema_comp.state.start_reader_keys(Some(bus.address.clone()));
    let probe = bus.connect();
    let waiting = Instant::now();
    while !dir.join("said").exists() {
        assert!(
            waiting.elapsed() < Duration::from_secs(20),
            "the reader still starts"
        );
        event_loop
            .dispatch(Some(Duration::from_millis(5)), &mut koema_comp.state)
            .unwrap();
        koema_comp.state.poll_screen_reader(Instant::now());
        assert_eq!(private_bus::owner(&probe, NAME), None);
    }
    drop(koema_comp);

    // and were a reader registered all the same, it hears nothing
    let mut desk = Desk::new("login-registered");
    desk.asks("GrabKeyboard");
    desk.asks("WatchKeyboard");
    desk.koema_comp.state.login_mode = true;
    desk.chord(&[H]);
    assert_eq!(desk.app_got(), typed(H));
    assert!(desk.heard().is_empty());
}

#[test]
fn turned_off_the_reader_lets_every_key_go_while_its_farewell_is_said_and_has_them_back_if_kept() {
    let bus = Bus::start("reader-keys-off");
    let reader = stand_in(&bus.address, &folder("off")).with_farewell("sleep".into(), vec!["30".into()]);
    let mut desk = Desk::with("off", bus, reader);
    let pid = desk.reader().pid();
    desk.asks("WatchKeyboard");
    desk.asks("SetKeyGrabs ff63");
    desk.asks("GrabKeyboard");
    let switch = [LEFTMETA, LEFTALT, S];
    for key in switch {
        desk.down(key);
    }
    assert!(!desk.reader().wanted());
    assert_eq!(desk.reader().pid(), pid, "its farewell is being said");
    // with the three still down
    let told = desk.heard();
    for key in switch {
        desk.up(key);
    }
    let (downs, ups): (Vec<_>, Vec<_>) = told.iter().partition(|line| line.starts_with("down"));
    assert_eq!(
        (downs.len(), ups.len()),
        (3, 3),
        "each key it knows as held is let go: {told:?}"
    );
    desk.app_got();
    desk.chord(&[INSERT.1, H]);
    assert_eq!(desk.app_got().len(), 4);
    assert!(desk.heard().is_empty());

    // turned on again before it ended: it is the same reader, which asks for nothing again
    desk.chord(&switch);
    assert!(desk.reader().wanted());
    assert_eq!(desk.reader().pid(), pid);
    desk.app_got();
    desk.chord(&[H]);
    assert!(desk.app_got().is_empty());
}

#[test]
fn a_reader_that_dies_with_its_key_held_lets_every_key_go() {
    let mut desk = Desk::new("dies");
    desk.asks("SetKeyGrabs ff63 68:0");
    desk.asks("GrabKeyboard");
    desk.down(INSERT.1);
    desk.down(LEFTSHIFT);
    let pid = desk.reader().pid().unwrap();
    kill_process(Pid::from_raw(pid as i32).unwrap(), Signal::KILL).unwrap();
    // the loop does not run: the bus has not told that the reader left it
    let waiting = Instant::now();
    while desk.reader().pid() == Some(pid) {
        assert!(
            waiting.elapsed() < Duration::from_secs(20),
            "never seen to have ended"
        );
        desk.koema_comp.state.poll_screen_reader(Instant::now());
    }
    desk.chord(&[H]);
    assert_eq!(desk.app_got(), typed(H));
    assert_eq!(desk.app.client.events.modifiers_held, 1);
    desk.up(LEFTSHIFT);
    desk.up(INSERT.1);
    assert!(desk.app_got().is_empty(), "the app never had their presses");
    assert_eq!(
        desk.app.client.events.modifiers_held, 0,
        "nor is Shift left down for it"
    );

    // the next one starts with nothing kept for it, and may ask as the first did
    for file in ["do", "said", "heard"] {
        let _ = std::fs::remove_file(desk.dir.join(file));
    }
    desk.until("the reader is back", |desk| desk.lines("said").len() == 1);
    desk.chord(&[INSERT.1]);
    assert_eq!(desk.app_got(), typed(INSERT.1));
    desk.asks("GrabKeyboard");
    desk.chord(&[H]);
    assert!(desk.app_got().is_empty());
}

/// Its connection gone, a reader that still runs keeps nothing either.
#[test]
fn a_reader_that_leaves_the_bus_lets_every_key_go() {
    let mut desk = Desk::new("leaves");
    desk.asks("GrabKeyboard");
    desk.asks("Close");
    assert!(desk.reader().pid().is_some());
    let waiting = Instant::now();
    loop {
        desk.pump();
        desk.chord(&[H]);
        if desk.app_got() == typed(H) {
            break;
        }
        assert!(
            waiting.elapsed() < Duration::from_secs(20),
            "the keys are still kept"
        );
    }
}

#[test]
fn a_bus_that_goes_away_lets_every_key_go() {
    let mut desk = Desk::new("bus-gone");
    desk.asks("GrabKeyboard");
    desk.chord(&[H]);
    assert!(desk.app_got().is_empty());
    desk.bus = None;
    let waiting = Instant::now();
    loop {
        desk.pump();
        desk.chord(&[H]);
        if desk.app_got() == typed(H) {
            break;
        }
        assert!(
            waiting.elapsed() < Duration::from_secs(20),
            "the keys are still kept"
        );
    }
}

#[test]
fn with_no_bus_the_reader_starts_all_the_same() {
    let dir = folder("no-bus");
    let mut event_loop = EventLoop::<koema_comp::State>::try_new().unwrap();
    let mut koema_comp = Headless::new();
    koema_comp.state.set_loop_handle(event_loop.handle());
    koema_comp.state.screen_reader = Some(stand_in("none", &dir));
    koema_comp.state.load_config(&dir);
    koema_comp
        .state
        .start_reader_keys(Some(format!("unix:path={}", dir.join("nothing").display())));
    // at one same instant, so it is not the end of the wait for the name that starts it
    let now = Instant::now();
    while koema_comp.state.screen_reader.as_ref().unwrap().pid().is_none() {
        assert!(now.elapsed() < Duration::from_secs(20), "never started");
        event_loop
            .dispatch(Some(Duration::from_millis(5)), &mut koema_comp.state)
            .unwrap();
        koema_comp.state.poll_screen_reader(now);
    }
}

/// A bus that does not answer holds the reader's start for a moment only.
#[test]
fn the_wait_for_the_name_ends() {
    let bus = Bus::start("reader-keys-slow");
    let dir = folder("slow");
    let event_loop = EventLoop::<koema_comp::State>::try_new().unwrap();
    let mut koema_comp = Headless::new();
    koema_comp.state.set_loop_handle(event_loop.handle());
    koema_comp.state.screen_reader = Some(stand_in("none", &dir));
    koema_comp.state.load_config(&dir);
    koema_comp.state.start_reader_keys(Some(bus.address.clone()));
    // the loop never runs, so nothing tells that the name is there
    let pid = |koema_comp: &Headless| koema_comp.state.screen_reader.as_ref().unwrap().pid();
    koema_comp.state.poll_screen_reader(Instant::now());
    assert_eq!(pid(&koema_comp), None);
    koema_comp
        .state
        .poll_screen_reader(Instant::now() + Duration::from_secs(4));
    assert!(pid(&koema_comp).is_some());
}

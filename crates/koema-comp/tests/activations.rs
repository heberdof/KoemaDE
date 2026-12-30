//! A new window whose program told the accessibility bus that it was activated is not nudged for
//! the leitor de tela; any other is. The buses are the test's own, and so is what tells their
//! address in the place of at-spi; a stand-in command plays Orca.

mod common;
#[path = "../../koema-shell/tests/private_bus/mod.rs"]
mod private_bus;
#[path = "../../koema-shell/tests/short_dir/mod.rs"]
mod short_dir;

use std::{
    io::Read,
    os::unix::net::UnixListener,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread::{self, sleep},
    time::{Duration, Instant},
};

use common::*;
use glib::variant::ToVariant;
use koema_comp::{screen_reader::ScreenReader, shell::RestartPolicy};
use private_bus::{Bus, owner};

const ANOTHER: &str = "KOEMA_TEST_ACTIVATIONS_BUS";
const SWITCHES: &str = "KOEMA_TEST_ACTIVATIONS_SWITCHES";

/// Says what a toolkit does when a window of its has the keyboard.
fn activate(bus: &gio::DBusConnection) {
    bus.emit_signal(
        None,
        "/org/a11y/atspi/accessible/1",
        "org.a11y.atspi.Event.Window",
        "Activate",
        None,
    )
    .unwrap();
    bus.flush_sync(gio::Cancellable::NONE).unwrap();
}

/// Answers for at-spi on `session` that the accessibility bus is at `address`.
fn at_spi(session: &Bus, address: &str) {
    let (bus, address) = (session.connect(), address.to_owned());
    let (ready, up) = mpsc::channel();
    thread::spawn(move || {
        let context = glib::MainContext::new();
        let _ = context.with_thread_default(|| {
            let xml = "<node><interface name='org.a11y.Bus'><method name='GetAddress'>\
                       <arg type='s' direction='out'/></method></interface></node>";
            let interface = gio::DBusNodeInfo::for_xml(xml)
                .unwrap()
                .lookup_interface("org.a11y.Bus")
                .unwrap();
            let _object = bus
                .register_object("/org/a11y/bus", &interface)
                .method_call(move |_, _, _, _, _, _, call| call.return_value(Some(&(&address,).to_variant())))
                .build()
                .unwrap();
            bus.call_sync(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "RequestName",
                Some(&("org.a11y.Bus", 0u32).to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                5000,
                gio::Cancellable::NONE,
            )
            .unwrap();
            ready.send(()).unwrap();
            while !bus.is_closed() {
                context.iteration(true);
            }
        });
    });
    up.recv().unwrap();
}

/// How many programs are on `bus` besides the one that asks.
fn others(bus: &gio::DBusConnection) -> usize {
    let names = bus
        .call_sync(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "ListNames",
            None,
            None,
            gio::DBusCallFlags::NONE,
            5000,
            gio::Cancellable::NONE,
        )
        .unwrap();
    let (names,) = names.get::<(Vec<String>,)>().unwrap();
    names.iter().filter(|name| name.starts_with(':')).count() - 1
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < end, "never: {what}");
        sleep(Duration::from_millis(10));
    }
}

/// Waits until Koema Comp listens on the accessibility bus at `address`: another program says it is
/// activated until it is heard. Not this one, whose late word could count for its next window.
fn listening(koema_comp: &Headless, address: &str) {
    let from = Instant::now();
    let another = another(address);
    until("Koema Comp listening on the accessibility bus", || {
        koema_comp.state.heard_activation(another.0.id(), from)
    });
}

/// [`another_program`], on the bus at `address`.
fn another(address: &str) -> Ended {
    let program = Command::new(std::env::current_exe().unwrap())
        .args(["another_program", "--exact"])
        .env_clear()
        .env(ANOTHER, address)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    Ended(program)
}

/// [`activate`], and waits until Koema Comp, which listens, has heard it and knows from whom.
fn said(koema_comp: &Headless, program: &gio::DBusConnection) {
    let from = Instant::now();
    activate(program);
    until("the activation heard", || {
        koema_comp.state.heard_activation(std::process::id(), from)
    });
}

/// A session with the reader on or off, that asks the session bus at `session` for the other.
fn desk(name: &str, reader: bool, session: &str) -> (Headless, PathBuf) {
    desk_loading(name, reader, session, Duration::ZERO)
}

/// [`desk`] with a reader that takes `loads` to load.
fn desk_loading(name: &str, reader: bool, session: &str, loads: Duration) -> (Headless, PathBuf) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("activations-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut koema_comp = Headless::new();
    let policy = RestartPolicy {
        delay: Duration::from_secs(1),
        max_failures: 3,
        window: Duration::from_secs(30),
    };
    koema_comp.state.screen_reader = Some(ScreenReader::new(
        "sleep".into(),
        vec!["60".into()],
        Vec::new(),
        policy,
    ));
    koema_comp
        .state
        .start_activations(Some(session.to_owned()), loads);
    turn(&mut koema_comp, &dir, reader);
    (koema_comp, dir)
}

fn turn(koema_comp: &mut Headless, dir: &std::path::Path, reader: bool) {
    std::fs::write(
        dir.join("appearance.toml"),
        format!("[accessibility]\nscreen_reader = {reader}\n"),
    )
    .unwrap();
    koema_comp.state.load_config(dir);
    // the first starts the reader, and the next finds it running
    for _ in 0..2 {
        koema_comp.state.poll_screen_reader(Instant::now());
    }
}

/// Whether the new window that has the keyboard, opened after `opened`, has it taken away when its
/// nudge is due.
fn nudged(koema_comp: &mut Headless, opened: Instant) -> bool {
    let has = |koema_comp: &Headless| {
        koema_comp
            .state
            .seat
            .get_keyboard()
            .unwrap()
            .current_focus()
            .is_some()
    };
    assert!(has(koema_comp), "the new window has the keyboard");
    // counted from before the window: a stall here does not make it due
    koema_comp
        .state
        .poll_screen_reader(opened + Duration::from_millis(500));
    assert!(has(koema_comp), "not before 1.5 s");
    let due = Instant::now() + Duration::from_secs(10);
    koema_comp.state.poll_screen_reader(due);
    let away = !has(koema_comp);
    koema_comp.state.poll_screen_reader(due + Duration::from_secs(1));
    assert!(has(koema_comp), "and the window ends with it");
    away
}

/// Opens a window and says when, from just before.
fn open(koema_comp: &mut Headless) -> (impl Sized + use<>, Instant) {
    let opened = Instant::now();
    (koema_comp.open_app(200, 100), opened)
}

/// The clients of these sessions are of this process: it is their program on the bus too.
#[test]
fn a_window_heard_after_it_got_the_keyboard_is_not_nudged_and_one_not_heard_is() {
    let (session, accessibility) = (Bus::start("act-session"), Bus::start("act-a11y"));
    at_spi(&session, &accessibility.address);
    let program = accessibility.connect();
    let (mut koema_comp, _dir) = desk("heard", true, &session.address);
    listening(&koema_comp, &accessibility.address);

    let (_first, opened) = open(&mut koema_comp);
    assert!(nudged(&mut koema_comp, opened), "nothing said: as ever");

    // the one before it was heard, just before this one opened
    said(&koema_comp, &program);
    let (_second, opened) = open(&mut koema_comp);
    assert!(
        nudged(&mut koema_comp, opened),
        "an older activation is not this window's"
    );

    let (_third, opened) = open(&mut koema_comp);
    said(&koema_comp, &program);
    assert!(
        !nudged(&mut koema_comp, opened),
        "heard: its title would only be said again"
    );

    // and the next has to be heard itself
    let (_fourth, opened) = open(&mut koema_comp);
    assert!(nudged(&mut koema_comp, opened), "the third's is spent");
}

/// Not a test of its own: another program on the bus, that says a window of its was activated.
#[test]
fn another_program() {
    let Ok(address) = std::env::var(ANOTHER) else {
        return;
    };
    let flags =
        gio::DBusConnectionFlags::AUTHENTICATION_CLIENT | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION;
    let bus = gio::DBusConnection::for_address_sync(&address, flags, None, gio::Cancellable::NONE).unwrap();
    for _ in 0..300 {
        activate(&bus);
        sleep(Duration::from_millis(100));
    }
}

struct Ended(Child);

impl Drop for Ended {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn the_activation_of_another_program_is_not_the_windows() {
    let (session, accessibility) = (Bus::start("other-session"), Bus::start("other-a11y"));
    at_spi(&session, &accessibility.address);
    let (mut koema_comp, _dir) = desk("other", true, &session.address);
    let another = another(&accessibility.address);

    let (_window, opened) = open(&mut koema_comp);
    until("the other program heard", || {
        koema_comp.state.heard_activation(another.0.id(), opened)
    });
    assert!(nudged(&mut koema_comp, opened), "it was not this window's program");
}

#[test]
fn with_no_accessibility_bus_a_window_is_nudged_and_one_that_comes_later_is_heard() {
    let session = Bus::start("late-session");
    let (mut koema_comp, _dir) = desk("late", true, &session.address);
    let (_first, opened) = open(&mut koema_comp);
    assert!(nudged(&mut koema_comp, opened), "no accessibility bus");

    let accessibility = Bus::start("late-a11y");
    at_spi(&session, &accessibility.address);
    let program = accessibility.connect();
    listening(&koema_comp, &accessibility.address);
    let (_second, opened) = open(&mut koema_comp);
    said(&koema_comp, &program);
    assert!(!nudged(&mut koema_comp, opened), "heard by now");

    // gone for good: Koema Comp goes on, as with none
    drop((program, accessibility));
    let (_third, opened) = open(&mut koema_comp);
    assert!(nudged(&mut koema_comp, opened), "the bus is gone");
}

#[test]
fn nothing_is_connected_unless_the_reader_runs() {
    let (session, accessibility) = (Bus::start("off-session"), Bus::start("off-a11y"));
    at_spi(&session, &accessibility.address);
    assert!(owner(&session.connect(), "org.a11y.Bus").is_some());
    let probe = accessibility.connect();
    let (mut koema_comp, dir) = desk("off", false, &session.address);
    assert!(!koema_comp.state.listens_for_activations(), "the reader is off");

    turn(&mut koema_comp, &dir, true);
    until("on with the reader", || others(&probe) == 1);
    turn(&mut koema_comp, &dir, false);
    until("off with it", || others(&probe) == 0);

    // the login screen has a nudge of its own
    koema_comp.state.login_mode = true;
    koema_comp
        .state
        .screen_reader
        .as_mut()
        .unwrap()
        .set_wanted(true, Instant::now(), false);
    // the one turned off may still be ending
    until("the reader of the login screen", || {
        koema_comp.state.poll_screen_reader(Instant::now());
        koema_comp.state.screen_reader.as_ref().unwrap().pid().is_some()
    });
    koema_comp.state.poll_screen_reader(Instant::now());
    assert!(!koema_comp.state.listens_for_activations(), "the login screen");
}

/// The reader loads anew at each start, one that follows a crash too.
#[test]
fn a_window_heard_while_the_reader_loads_is_nudged() {
    let (session, accessibility) = (Bus::start("load-session"), Bus::start("load-a11y"));
    at_spi(&session, &accessibility.address);
    let program = accessibility.connect();
    // the first start has loaded at once, the next one takes longer than the test
    let (mut koema_comp, _dir) = desk_loading("load", true, &session.address, Duration::ZERO);
    listening(&koema_comp, &accessibility.address);
    let (_first, opened) = open(&mut koema_comp);
    said(&koema_comp, &program);
    assert!(!nudged(&mut koema_comp, opened), "it has loaded");

    koema_comp
        .state
        .start_activations(Some(session.address.clone()), Duration::from_secs(600));
    let reader = |koema_comp: &Headless| koema_comp.state.screen_reader.as_ref().unwrap().pid();
    let first = reader(&koema_comp).expect("the reader runs");
    let ended = Command::new("kill").arg(first.to_string()).status().unwrap();
    assert!(ended.success());
    until("the reader started again", || {
        koema_comp.state.poll_screen_reader(Instant::now());
        reader(&koema_comp).is_some_and(|pid| pid != first)
    });
    listening(&koema_comp, &accessibility.address);
    let (_second, opened) = open(&mut koema_comp);
    said(&koema_comp, &program);
    assert!(nudged(&mut koema_comp, opened), "the new reader was not there to hear it");
}

/// How many entries `/proc/self/<what>` has.
fn of_this_process(what: &str) -> usize {
    std::fs::read_dir(format!("/proc/self/{what}")).unwrap().count()
}

/// Turning the reader off lets go of all that its turning on took. In a process of its own, so that
/// no other test opens or closes anything while it counts.
#[test]
fn switching_the_reader_leaves_no_descriptor() {
    if std::env::var_os(SWITCHES).is_none() {
        let alone = Command::new(std::env::current_exe().unwrap())
            .args(["switching_the_reader_leaves_no_descriptor", "--exact", "--nocapture"])
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env(SWITCHES, "1")
            .status()
            .unwrap();
        assert!(alone.success());
        return;
    }
    let (session, accessibility) = (Bus::start("switch-session"), Bus::start("switch-a11y"));
    at_spi(&session, &accessibility.address);
    let probe = accessibility.connect();
    let (mut koema_comp, dir) = desk("switches", true, &session.address);
    let off = |koema_comp: &mut Headless| {
        turn(koema_comp, &dir, false);
        until("off with the reader", || others(&probe) == 0);
    };
    let on = |koema_comp: &mut Headless| {
        turn(koema_comp, &dir, true);
        // as the timer does: the reader that was on may still be ending
        until("on with the reader", || {
            koema_comp.state.poll_screen_reader(Instant::now());
            others(&probe) == 1
        });
    };
    // to warm up: GLib keeps a thread of its own from the first connection on, and the first
    // switches may open what stays open
    until("on with the reader", || others(&probe) == 1);
    for _ in 0..2 {
        off(&mut koema_comp);
        on(&mut koema_comp);
    }
    off(&mut koema_comp);
    sleep(Duration::from_secs(1));
    let (threads, descriptors) = (of_this_process("task"), of_this_process("fd"));
    for _ in 0..20 {
        on(&mut koema_comp);
        off(&mut koema_comp);
    }
    until("the listening threads ended", || of_this_process("task") <= threads);
    // what is still closing has its time; what was left behind stays
    let end = Instant::now() + Duration::from_secs(5);
    while of_this_process("fd") > descriptors && Instant::now() < end {
        sleep(Duration::from_millis(10));
    }
    let after = of_this_process("fd");
    assert!(after <= descriptors, "{descriptors} descriptors, {after} after 20 switches");
}

/// A bus that accepts and never answers is waited for, but not after the reader is off.
#[test]
fn a_bus_that_never_answers_is_let_go_with_the_reader() {
    let session = Bus::start("mute-session");
    // short, for a socket's path holds 107 bytes
    let path = short_dir::fresh("mute").join("a11y");
    let mute = UnixListener::bind(&path).unwrap();
    at_spi(&session, &format!("unix:path={}", path.display()));
    let (mut koema_comp, dir) = desk("mute", true, &session.address);
    mute.set_nonblocking(true).unwrap();
    let mut accepted = None;
    until("Koema Comp at the mute bus", || {
        accepted = mute.accept().ok();
        accepted.is_some()
    });
    let (mut held, _) = accepted.unwrap();
    held.set_nonblocking(false).unwrap();
    let (_window, opened) = open(&mut koema_comp);
    assert!(nudged(&mut koema_comp, opened), "nothing heard");

    turn(&mut koema_comp, &dir, false);
    held.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    held.read_to_end(&mut Vec::new()).expect("let go of");
}

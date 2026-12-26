//! The idle times are Koema Comp's own, and logind is its to hear: the lock of
//! the session, the sleep and the inhibitor that holds it back until the lock screen is drawn.
//! logind is a fake on a private bus (the Koema Shell's), and the lock screen is the tests' own
//! client: what asks for the lock here is counted, as the starting of the real lock screen is
//! proved against `fake_lock` in the tests of `koema-lock`.

#[path = "../../koema-shell/tests/short_dir/mod.rs"]
mod short_dir;

mod common;
#[path = "../../koema-shell/tests/executable_file/mod.rs"]
mod executable_file;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_bus/mod.rs"]
mod private_bus;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_logind/mod.rs"]
mod private_logind;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_objects/mod.rs"]
mod private_objects;

use std::{
    cell::Cell,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use common::{input::User, *};
use glib::variant::ToVariant;
use koema_comp::render::BackgroundEffects;
use private_bus::Bus;
use private_logind::Logind;
use smithay::reexports::calloop::EventLoop;
use wayland_client::delegate_noop;
use wayland_protocols::wp::idle_inhibit::zv1::client::{
    zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1, zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1,
};

delegate_noop!(Events: ZwpIdleInhibitManagerV1);
delegate_noop!(Events: ZwpIdleInhibitorV1);

const WHY: &str = "Lock the session before the computer sleeps";

struct Session {
    koema_comp: Headless,
    event_loop: EventLoop<'static, koema_comp::State>,
    logind: Logind,
    /// How many times the lock screen was asked for.
    asked: Rc<Cell<u32>>,
    bus: Option<Bus>,
}

impl Session {
    /// Koema Comp with its loop, on the battery, listening to a fake logind, with a counter where
    /// the lock screen would be started.
    fn new(name: &str) -> Self {
        Self::on(Bus::start(&format!("session-{name}")))
    }

    fn on(bus: Bus) -> Self {
        let logind = Logind::start(&bus.address);
        let event_loop = EventLoop::<koema_comp::State>::try_new().unwrap();
        let mut koema_comp = Headless::new();
        koema_comp.state.set_loop_handle(event_loop.handle());
        koema_comp.state.set_mains_check(|| false);
        let asked = Rc::new(Cell::new(0));
        let counted = asked.clone();
        koema_comp
            .state
            .set_lock_request(Some(Box::new(move || counted.set(counted.get() + 1))));
        koema_comp.state.start_logind(Some(bus.address.clone()));
        koema_comp.state.start_screensaver(Some(bus.address.clone()));
        Self {
            koema_comp,
            event_loop,
            logind,
            asked,
            bus: Some(bus),
        }
    }

    fn pump(&mut self, millis: u64) {
        self.event_loop
            .dispatch(Some(Duration::from_millis(millis)), &mut self.koema_comp.state)
            .unwrap();
        self.koema_comp.dispatch();
    }

    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let waiting = Instant::now();
        while !done(self) {
            assert!(waiting.elapsed() < Duration::from_secs(10), "{what}");
            self.pump(10);
        }
    }

    /// Time passes for a moment, and nothing is expected to happen.
    fn quietly(&mut self) {
        for _ in 0..20 {
            self.pump(10);
        }
    }

    /// A program on the bus.
    fn app(&self) -> gio::DBusConnection {
        gio::DBusConnection::for_address_sync(
            &self.bus.as_ref().unwrap().address,
            gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
                | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
            None,
            gio::Cancellable::NONE,
        )
        .unwrap()
    }

    /// The reply of `org.freedesktop.ScreenSaver` to `method`, once the name is there; then the
    /// loop runs once, as it does when a client is heard.
    fn call(
        &mut self,
        app: &gio::DBusConnection,
        path: &str,
        method: &str,
        args: glib::Variant,
    ) -> Result<glib::Variant, glib::Error> {
        let waiting = Instant::now();
        let reply = loop {
            let reply = app.call_sync(
                Some("org.freedesktop.ScreenSaver"),
                path,
                "org.freedesktop.ScreenSaver",
                method,
                Some(&args),
                None,
                gio::DBusCallFlags::NONE,
                -1,
                gio::Cancellable::NONE,
            );
            // the thread of Koema Comp may not own the name yet
            let early = reply.as_ref().is_err_and(|error| {
                error.message().contains("ServiceUnknown") || error.message().contains("not provided")
            });
            if !early || waiting.elapsed() > Duration::from_secs(10) {
                break reply;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        self.pump(20);
        reply
    }

    fn inhibit(&mut self, app: &gio::DBusConnection, path: &str, who: &str) -> u32 {
        let reply = self.call(app, path, "Inhibit", (who, "playing a video").to_variant());
        reply.unwrap().child_value(0).get::<u32>().unwrap()
    }

    /// Whether the lock time ran out `seconds` from now with no one at the computer.
    fn locks_after(&mut self, seconds: u64) -> bool {
        let before = self.asked.get();
        self.koema_comp.state.tick_session(after(seconds));
        self.asked.get() > before
    }

    fn held(&self) -> usize {
        self.logind.inhibitors_held()
    }

    /// The lock screen: shown on the monitor, and the monitor drawn.
    fn lock_screen_drawn(&mut self) -> common::lock::LockScreen {
        let screen = self.koema_comp.lock_session();
        render(
            &mut self.koema_comp,
            &mut BackgroundEffects::default(),
            &mut software_renderer(),
        );
        screen
    }
}

fn after(seconds: u64) -> Instant {
    Instant::now() + Duration::from_secs(seconds)
}

#[test]
fn after_the_lock_time_the_session_locks_and_the_screen_goes_off_and_activity_starts_the_count_again() {
    let mut s = Session::new("idle");
    // 300 s by default
    s.koema_comp.state.tick_session(after(290));
    assert_eq!(s.asked.get(), 0);
    assert!(!s.koema_comp.state.monitors_off());
    s.koema_comp.state.tick_session(after(301));
    assert_eq!(s.asked.get(), 1);
    assert!(s.koema_comp.state.monitors_off());
    s.koema_comp.state.tick_session(after(310));
    assert_eq!(s.asked.get(), 1, "once for the time that ran out");

    // the first touch turns the screen on, and counts from there
    s.koema_comp.user(User::KeyDown);
    s.koema_comp.dispatch();
    assert!(!s.koema_comp.state.monitors_off());
    s.koema_comp.state.tick_session(after(200));
    assert_eq!(s.asked.get(), 1);
    s.koema_comp.state.tick_session(after(301));
    assert_eq!(s.asked.get(), 2);
    assert!(s.koema_comp.state.monitors_off());
}

#[test]
fn the_suspend_time_suspends_on_battery_only_and_never_on_mains() {
    let mut s = Session::new("suspend");
    s.until("logind", |s| s.held() == 1);
    s.koema_comp.state.tick_session(after(890));
    s.quietly();
    assert_eq!(s.logind.acted(), []);
    s.koema_comp.state.tick_session(after(901));
    s.until("the suspend asked of logind", |s| !s.logind.acted().is_empty());
    assert_eq!(s.logind.acted(), [("Suspend".to_owned(), false)]);

    let mut mains = Session::new("suspend-mains");
    mains.until("logind", |s| s.held() == 1);
    mains.koema_comp.state.set_mains_check(|| true);
    mains.koema_comp.state.tick_session(after(901));
    mains.quietly();
    assert_eq!(
        mains.logind.acted(),
        [],
        "on mains the computer never suspends by itself"
    );
    assert_eq!(mains.asked.get(), 1, "but it locks");
}

#[test]
fn a_times_of_zero_is_never() {
    let mut s = Session::new("never");
    s.koema_comp.configure(
        "idle-never",
        "[idle]\nlock_after = 0\nsuspend_on_battery_after = 0\n",
    );
    s.koema_comp.state.tick_session(after(100_000));
    s.quietly();
    assert_eq!(s.asked.get(), 0);
    assert!(!s.koema_comp.state.monitors_off());
    assert_eq!(s.logind.acted(), []);
}

#[test]
fn without_a_lock_screen_to_start_the_screen_neither_goes_dark_nor_suspends() {
    let mut s = Session::new("no-locker");
    s.koema_comp.state.set_lock_request(None);
    assert!(!s.koema_comp.state.can_lock());
    s.koema_comp.state.tick_session(after(100_000));
    s.quietly();
    assert!(!s.koema_comp.state.monitors_off());
    assert_eq!(s.logind.acted(), []);
}

#[test]
fn an_app_holding_the_screen_on_holds_the_times_and_they_run_again_when_it_lets_go() {
    let mut s = Session::new("inhibit");
    let mut app = s.koema_comp.open_app(400, 300);
    let manager: ZwpIdleInhibitManagerV1 = app.client.bind(1);
    let inhibitor = manager.create_inhibitor(&app.surface, &app.client.qh, ());
    s.koema_comp.roundtrip(&mut app.client);
    s.koema_comp.state.tick_session(after(1000));
    s.koema_comp.state.tick_session(after(2000));
    assert_eq!(s.asked.get(), 0, "held");
    assert!(!s.koema_comp.state.monitors_off());

    inhibitor.destroy();
    s.koema_comp.roundtrip(&mut app.client);
    s.koema_comp.state.tick_session(after(2200));
    assert_eq!(s.asked.get(), 0, "from the last time it held");
    s.koema_comp.state.tick_session(after(2400));
    assert_eq!(s.asked.get(), 1);
    assert!(s.koema_comp.state.monitors_off());
}

#[test]
fn logind_asking_for_the_lock_of_the_session_asks_for_the_lock_screen() {
    let mut s = Session::new("lock-signal");
    s.until("logind", |s| s.held() == 1);
    s.logind.lock_session();
    s.until("the lock asked", |s| s.asked.get() == 1);
}

#[test]
fn a_sleep_is_held_until_the_lock_screen_is_drawn_and_held_again_at_the_wake() {
    let mut s = Session::new("sleep");
    s.until("the inhibitor", |s| s.held() == 1);
    assert_eq!(s.logind.inhibitions(), [["sleep", "Koema Comp", WHY, "delay"]]);

    s.logind.prepare_for_sleep(true);
    s.until("the lock asked", |s| s.asked.get() == 1);
    s.quietly();
    assert_eq!(s.held(), 1, "no lock screen yet");

    // the lock screen is up, and drawn
    let _screen = s.lock_screen_drawn();
    s.until("the inhibitor released", |s| s.held() == 0);

    s.logind.prepare_for_sleep(false);
    s.until("the inhibitor taken again", |s| s.held() == 1);
    assert_eq!(s.logind.inhibitions().len(), 2);
}

/// The lock screen died, the session still locked: a sleep waits for another, and so does the wake
/// ask for one.
#[test]
fn a_sleep_with_the_lock_screen_dead_waits_for_another() {
    let mut s = Session::new("sleep-dead-lock");
    s.until("the inhibitor", |s| s.held() == 1);
    drop(s.lock_screen_drawn());
    s.quietly();
    s.logind.prepare_for_sleep(true);
    s.until("a lock screen asked", |s| s.asked.get() == 1);
    assert_eq!(s.held(), 1, "nothing to wake to yet");
    let screen = s.lock_screen_drawn();
    s.until("the inhibitor released", |s| s.held() == 0);

    drop(screen);
    s.quietly();
    s.logind.prepare_for_sleep(false);
    s.until("another asked at the wake", |s| s.asked.get() == 2);
}

/// Nobody at the computer and the lock screens dead: the idle time asks for one once, not at every
/// turn, or the limit of tries would never hold.
#[test]
fn the_idle_time_asks_for_a_dead_lock_screen_once() {
    let mut s = Session::new("idle-dead-lock");
    drop(s.lock_screen_drawn());
    s.quietly();
    assert!(s.locks_after(301));
    for seconds in 302..312 {
        assert!(!s.locks_after(seconds), "at {seconds} s");
    }
}

/// The one in the place of a dead lock screen is there, with no locked frame shown since it asked:
/// the frames of the dead one do not count for it.
#[test]
fn a_sleep_waits_for_the_new_lock_screen_to_be_drawn() {
    let mut s = Session::new("sleep-new-lock");
    s.until("the inhibitor", |s| s.held() == 1);
    drop(s.lock_screen_drawn());
    s.quietly();
    let _screen = s.koema_comp.lock_session();
    s.logind.prepare_for_sleep(true);
    s.quietly();
    assert_eq!(s.held(), 1, "still black");
    render(
        &mut s.koema_comp,
        &mut BackgroundEffects::default(),
        &mut software_renderer(),
    );
    s.until("the inhibitor released", |s| s.held() == 0);
}

/// One that died after it asked for the lock and before a frame: the frame does not let the sleep go.
#[test]
fn a_frame_after_the_lock_screen_died_does_not_let_the_sleep_go() {
    let mut s = Session::new("sleep-dead-before-frame");
    s.until("the inhibitor", |s| s.held() == 1);
    let screen = s.koema_comp.lock_session();
    s.logind.prepare_for_sleep(true);
    s.quietly();
    drop(screen);
    s.quietly();
    render(
        &mut s.koema_comp,
        &mut BackgroundEffects::default(),
        &mut software_renderer(),
    );
    s.quietly();
    assert_eq!(s.held(), 1, "nobody there to unlock it");
}

/// The leitor de tela of a session, running, for the nudge of the lock screen (`sleep` plays it).
fn with_a_reader(s: &mut Session, name: &str) {
    use koema_comp::{screen_reader::ScreenReader, shell::RestartPolicy};
    let dir = config_dir(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("appearance.toml"),
        "[accessibility]\nscreen_reader = true\n",
    )
    .unwrap();
    s.koema_comp.state.screen_reader = Some(ScreenReader::new(
        "sleep".into(),
        vec!["30".into()],
        Vec::new(),
        RestartPolicy::default(),
    ));
    s.koema_comp.state.load_config(&dir);
    s.koema_comp.state.poll_screen_reader(Instant::now());
}

fn has_the_keyboard(s: &Session) -> bool {
    s.koema_comp
        .state
        .seat
        .get_keyboard()
        .unwrap()
        .current_focus()
        .is_some()
}

#[test]
fn the_screen_reader_nudge_does_not_wait_out_a_sleep_and_comes_after_the_wake_if_nobody_types() {
    // the lock before the sleep: the nudge's clock stops with the computer and would end as the
    // user wakes it and types, so it is not armed then
    let mut s = Session::new("sleep-nudge");
    with_a_reader(&mut s, "sleep-nudge");
    s.until("the inhibitor", |s| s.held() == 1);
    s.logind.prepare_for_sleep(true);
    s.until("the lock asked", |s| s.asked.get() == 1);
    let _screen = s.lock_screen_drawn();
    s.until("the inhibitor released", |s| s.held() == 0);
    s.koema_comp.state.poll_screen_reader(after(60));
    assert!(has_the_keyboard(&s), "no nudge before the sleep");

    // the wake: the lock screen is announced, after the delay, if no key came first
    s.logind.prepare_for_sleep(false);
    s.until("the inhibitor taken again", |s| s.held() == 1);
    s.koema_comp.state.poll_screen_reader(after(60));
    assert!(!has_the_keyboard(&s), "the nudge after the wake");

    // already locked, the nudge asked for and not yet made when the computer goes to sleep: gone
    let mut s = Session::new("sleep-nudge-pending");
    with_a_reader(&mut s, "sleep-nudge-pending");
    s.until("the inhibitor", |s| s.held() == 1);
    let _screen = s.lock_screen_drawn();
    s.logind.prepare_for_sleep(true);
    s.until("the inhibitor released", |s| s.held() == 0);
    s.koema_comp.state.poll_screen_reader(after(60));
    assert!(has_the_keyboard(&s), "the pending nudge went with the sleep");
}

#[test]
fn a_sleep_does_not_wait_for_a_lock_screen_that_does_not_come_for_long() {
    let mut s = Session::new("sleep-late");
    s.until("the inhibitor", |s| s.held() == 1);
    s.logind.prepare_for_sleep(true);
    s.until("the lock asked", |s| s.asked.get() == 1);
    s.koema_comp
        .state
        .tick_session(Instant::now() + Duration::from_millis(500));
    s.quietly();
    assert_eq!(s.held(), 1, "not yet");
    s.koema_comp.state.tick_session(after(4));
    s.until("the inhibitor released", |s| s.held() == 0);
}

#[test]
fn a_sleep_already_locked_or_with_nothing_to_lock_with_goes_on_at_once() {
    let mut s = Session::new("sleep-locked");
    s.until("the inhibitor", |s| s.held() == 1);
    let _screen = s.lock_screen_drawn();
    s.logind.prepare_for_sleep(true);
    s.until("the inhibitor released", |s| s.held() == 0);
    assert_eq!(s.asked.get(), 0, "nothing to ask: it is locked");

    let mut s = Session::new("sleep-unlockable");
    s.until("the inhibitor", |s| s.held() == 1);
    s.koema_comp.state.set_lock_request(None);
    s.logind.prepare_for_sleep(true);
    s.until("the inhibitor released", |s| s.held() == 0);
}

#[test]
fn logind_is_told_the_session_is_locked_once_the_lock_screen_is_drawn_and_not_after_the_unlock() {
    let mut s = Session::new("hint");
    s.until("the inhibitor", |s| s.held() == 1);
    s.quietly();
    assert!(
        s.logind.locked_hints().is_empty(),
        "nothing is told while unlocked"
    );

    let mut screen = s.lock_screen_drawn();
    s.until("the hint yes", |s| s.logind.locked_hints() == [true]);

    screen.lock.unlock_and_destroy();
    s.koema_comp.roundtrip(&mut screen.client);
    s.until("the hint no", |s| s.logind.locked_hints() == [true, false]);
}

#[test]
fn without_logind_locking_and_unlocking_work_as_before() {
    let mut koema_comp = Headless::new();
    let mut screen = koema_comp.lock_session();
    render(
        &mut koema_comp,
        &mut BackgroundEffects::default(),
        &mut software_renderer(),
    );
    assert!(koema_comp.state.is_locked());
    screen.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut screen.client);
    assert!(!koema_comp.state.is_locked());
}

/// A lock screen that cannot check a password locks the session for good (PAM falls back to
/// denying): Koema Comp finds none unless the PAM service file of `koema-lock` exists.
#[test]
fn the_lock_screen_is_found_only_with_its_pam_service_file() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("find-locker");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let locker = dir.join("koema-lock");
    std::fs::write(&locker, "").unwrap();
    let (first, second) = (dir.join("etc-koema-lock"), dir.join("usr-koema-lock"));
    let find = || koema_comp::locker::find_locker(locker.clone(), &[&first, &second]);
    assert_eq!(find(), None, "the program is there, the PAM file is not");
    std::fs::write(&second, "").unwrap();
    assert_eq!(find(), Some(locker.clone()), "the second place counts");
    std::fs::remove_file(&locker).unwrap();
    assert_eq!(find(), None, "the PAM file is there, the program is not");
}

/// A `koema-lock` anywhere else, first in the `PATH` too, is given neither the lock nor the password.
#[test]
fn a_lock_screen_put_first_in_the_path_is_not_the_one_that_locks() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("find-locker-path");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("koema-lock"), "").unwrap();
    std::fs::write(dir.join("pam"), "").unwrap();
    // in a process of its own: the `PATH` of this one is every test's
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "find_a_lock_screen_with_only_a_fake_in_the_path",
            "--ignored",
        ])
        .env("PATH", &dir)
        .status();
    assert!(status.unwrap().success(), "the fake is found");
}

/// What the real session asks: the `koema-lock` beside the program that runs, with another in the `PATH`.
#[test]
fn the_session_locks_with_the_koema_lock_beside_its_program() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("session-locker");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("path")).unwrap();
    for file in ["koema-lock", "path/koema-lock", "pam"] {
        std::fs::write(dir.join(file), "").unwrap();
    }
    let program = dir.join("session");
    std::fs::hard_link(std::env::current_exe().unwrap(), &program).unwrap();
    let status = std::process::Command::new(&program)
        .args(["--exact", "find_the_lock_screen_of_the_session", "--ignored"])
        .env("PATH", dir.join("path"))
        .status();
    assert!(status.unwrap().success(), "it is not found, or it is another");
}

#[test]
#[ignore = "run by the test above"]
fn find_the_lock_screen_of_the_session() {
    let program = std::env::current_exe().unwrap();
    let pam = program.with_file_name("pam");
    let locker = koema_comp::locker::locker_of_the_session(&[&pam]);
    assert_eq!(locker, Some(program.with_file_name("koema-lock")));
}

#[test]
#[ignore = "run by the test above"]
fn find_a_lock_screen_with_only_a_fake_in_the_path() {
    let dir = std::path::PathBuf::from(std::env::var_os("PATH").unwrap());
    assert!(dir.join("koema-lock").is_file(), "run by the test above");
    // none beside this executable: the installed one, by its full path, if there is one
    let installed = std::path::PathBuf::from("/usr/bin/koema-lock");
    let program = koema_config::own_program::own_program("koema-lock");
    assert_eq!(program, installed);
    let found = koema_comp::locker::find_locker(program, &[&dir.join("pam")]);
    assert_eq!(found, Some(installed).filter(|program| program.is_file()));
}

#[test]
fn an_inhibit_over_dbus_holds_the_times_and_uninhibit_lets_them_run_again_from_zero() {
    let mut s = Session::new("screensaver");
    let app = s.app();
    // each path answers
    let cookie = s.inhibit(&app, "/org/freedesktop/ScreenSaver", "Firefox");
    assert_ne!(cookie, 0);
    assert!(!s.locks_after(1000));
    assert!(!s.locks_after(2000), "held");
    assert!(!s.koema_comp.state.monitors_off());

    s.call(&app, "/ScreenSaver", "UnInhibit", (cookie,).to_variant())
        .unwrap();
    assert!(!s.locks_after(2200), "from the last time it held");
    assert!(s.locks_after(2400));
    assert!(s.koema_comp.state.monitors_off());

    let other = s.inhibit(&app, "/ScreenSaver", "mpv");
    assert_ne!(other, cookie);
}

#[test]
fn a_caller_that_leaves_the_bus_releases_its_inhibition() {
    let mut s = Session::new("screensaver-gone");
    let app = s.app();
    s.inhibit(&app, "/ScreenSaver", "Firefox");
    assert!(!s.locks_after(1000));
    app.close_sync(gio::Cancellable::NONE).unwrap();
    // each try is 400 s after the last: it locks once the bus has told Koema Comp it left
    let locked = (1..200).any(|i| {
        s.pump(10);
        s.locks_after(1000 + 400 * i)
    });
    assert!(locked, "released when the caller left");
}

#[test]
fn two_callers_hold_until_both_let_go_and_a_wrong_cookie_changes_nothing() {
    let mut s = Session::new("screensaver-two");
    let (one, two) = (s.app(), s.app());
    let first = s.inhibit(&one, "/ScreenSaver", "Firefox");
    let second = s.inhibit(&two, "/org/freedesktop/ScreenSaver", "mpv");
    assert_ne!(first, second);

    let wrong = s.call(
        &one,
        "/ScreenSaver",
        "UnInhibit",
        (first + second + 100,).to_variant(),
    );
    assert!(wrong.is_err(), "no such cookie");
    assert!(!s.locks_after(1000));

    s.call(&one, "/ScreenSaver", "UnInhibit", (first,).to_variant())
        .unwrap();
    assert!(!s.locks_after(2000), "the other still holds");
    assert!(
        s.call(&one, "/ScreenSaver", "UnInhibit", (first,).to_variant())
            .is_err(),
        "a cookie is let go once"
    );
    s.call(&two, "/ScreenSaver", "UnInhibit", (second,).to_variant())
        .unwrap();
    assert!(!s.locks_after(2100));
    assert!(s.locks_after(2400));
}

#[test]
fn what_holds_the_times_does_not_stop_the_lock_by_request() {
    let mut s = Session::new("screensaver-lock");
    let app = s.app();
    s.inhibit(&app, "/ScreenSaver", "Firefox");
    s.until("logind", |s| s.held() == 1);
    s.logind.lock_session();
    s.until("the lock asked", |s| s.asked.get() == 1);
}

/// The session bus going away (a logout under way, a bus restarted) is not Koema Comp's end: GLib
/// then tells the owner of a name that it lost it with no connection at all.
#[test]
fn the_session_bus_going_away_does_not_end_koema_comp() {
    let mut s = Session::new("screensaver-bus-gone");
    let app = s.app();
    // the name is owned: the service answers
    assert_ne!(s.inhibit(&app, "/ScreenSaver", "Firefox"), 0);
    drop(app);
    drop(s.bus.take());
    // nothing to wait for but the end of the test's process, were Koema Comp to abort
    s.pump(500);
    assert!(!s.koema_comp.state.monitors_off());
}

/// The session bus restarted (same address, another daemon): Koema Comp connects again and owns the
/// name again, and what the first bus's clients held is not held any more.
#[test]
fn a_session_bus_that_comes_back_gets_the_name_of_koema_comp_again() {
    let dir = short_dir::folder("screensaver-bus-back");
    let mut s = Session::on(Bus::session(&dir));
    let app = s.app();
    s.inhibit(&app, "/ScreenSaver", "Firefox");
    assert!(!s.locks_after(1000), "held");
    drop(app);
    drop(s.bus.take());
    // the owners are gone with their bus: the screen is not held for ever
    let locked = (1..200).any(|i| {
        s.pump(10);
        s.locks_after(1000 + 400 * i)
    });
    assert!(locked, "released when the bus went away");
    s.koema_comp.user(User::KeyDown);
    s.koema_comp.dispatch();

    s.bus = Some(Bus::session(&dir));
    let app = s.app();
    // `call` waits for the name: Koema Comp must have connected again to the new bus
    let cookie = s.inhibit(&app, "/ScreenSaver", "mpv");
    assert_ne!(cookie, 0);
    assert!(!s.locks_after(5000), "held on the new bus");
    s.call(&app, "/ScreenSaver", "UnInhibit", (cookie,).to_variant())
        .unwrap();
}

/// Who shows the Avisos, on the test's bus: what it was told, each as (the one replaced, the text,
/// the urgency, the time).
type Told = Arc<Mutex<Vec<(u32, String, u8, i32)>>>;

struct Avisos {
    told: Told,
    quit: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Avisos {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::SeqCst);
        let _ = self.thread.take().unwrap().join();
    }
}

impl Avisos {
    fn start(bus: &Bus) -> Self {
        const XML: &str = r#"<node><interface name="org.freedesktop.Notifications">
          <method name="Notify">
            <arg type="s" direction="in"/><arg type="u" direction="in"/><arg type="s" direction="in"/>
            <arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="as" direction="in"/>
            <arg type="a{sv}" direction="in"/><arg type="i" direction="in"/>
            <arg type="u" direction="out"/>
          </method>
        </interface></node>"#;
        type Args = (
            String,
            u32,
            String,
            String,
            String,
            Vec<String>,
            std::collections::HashMap<String, glib::Variant>,
            i32,
        );
        let (told, quit) = (Told::default(), Arc::new(AtomicBool::new(false)));
        let (hears, stop, address) = (told.clone(), quit.clone(), bus.address.clone());
        // its callbacks run on the thread that made them
        let thread = std::thread::spawn(move || {
            let context = glib::MainContext::new();
            context
                .with_thread_default(|| {
                    let connection = gio::DBusConnection::for_address_sync(
                        &address,
                        gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
                            | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
                        None,
                        gio::Cancellable::NONE,
                    )
                    .unwrap();
                    let info = gio::DBusNodeInfo::for_xml(XML).unwrap();
                    connection
                        .register_object("/org/freedesktop/Notifications", &info.interfaces()[0])
                        .method_call(move |_, _, _, _, _, args, invocation| {
                            let (_, replaces, _, summary, _, _, hints, time) = args.get::<Args>().unwrap();
                            let urgency = hints["urgency"].get::<u8>().unwrap();
                            (hears.lock().unwrap()).push((replaces, summary, urgency, time));
                            invocation.return_value(Some(&(7u32,).to_variant()));
                        })
                        .build()
                        .unwrap();
                    connection
                        .call_sync(
                            Some("org.freedesktop.DBus"),
                            "/org/freedesktop/DBus",
                            "org.freedesktop.DBus",
                            "RequestName",
                            Some(&("org.freedesktop.Notifications", 0u32).to_variant()),
                            None,
                            gio::DBusCallFlags::NONE,
                            5000,
                            gio::Cancellable::NONE,
                        )
                        .unwrap();
                    while !stop.load(Ordering::SeqCst) {
                        while context.iteration(false) {}
                        std::thread::sleep(Duration::from_millis(5));
                    }
                })
                .unwrap();
        });
        Self {
            told,
            quit,
            thread: Some(thread),
        }
    }
}

const NOT_LOCKED: &str = "A sessão não foi trancada: a tela de bloqueio não respondeu.";

impl Session {
    /// The lock screen is a program that does `script`, `$0.n` counting its starts; and Koema Comp says a
    /// lock that did not happen.
    fn with_a_lock_screen(name: &str, script: &str) -> Self {
        let mut s = Self::new(name);
        let dir = config_dir(name);
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("lock.sh");
        let _ = std::fs::remove_file(dir.join("lock.sh.n"));
        executable_file::write_executable(&program, format!("#!/bin/sh\necho >> \"$0.n\"\n{script}\n"));
        s.koema_comp.state.set_lock_request(None);
        s.koema_comp.state.set_locker(Some(program));
        let address = s.bus.as_ref().unwrap().address.clone();
        s.koema_comp.state.start_lock_notice(Some(address));
        s
    }

    fn avisos(&self) -> Avisos {
        Avisos::start(self.bus.as_ref().unwrap())
    }

    /// The idle time locks; then the session's loop, `seconds` later by the clock of the tries.
    fn idles(&mut self) {
        self.koema_comp.state.tick_session(after(301));
    }

    fn goes_on(&mut self, seconds: u64) {
        self.koema_comp.state.clock = koema_comp::animation::Clock::Fixed(
            koema_comp::animation::monotonic_now() + Duration::from_secs(seconds),
        );
        for _ in 0..40 {
            self.pump(10);
            self.koema_comp.state.tick_session(Instant::now());
        }
        assert!(!self.koema_comp.state.is_locked());
    }
}

/// Each way a lock asked for ends with the session open is said once, urgent and with no time of
/// its own: the lock screens that hang, up to the limit; one that ends by itself; one that hung and
/// whose replacement ends; and a program that cannot be started, first or as a replacement.
#[test]
fn a_lock_that_does_not_happen_is_said_once() {
    let hangs = "exec sleep 600";
    let once = "[ $(wc -l < \"$0.n\") = 1 ] && exec sleep 600";
    // the second start finds no program
    let gone = "mv \"$0\" \"$0.gone\"; exec sleep 600";
    for (name, script, seconds) in [
        ("notice-hangs", hangs, &[0, 11, 22, 33, 44, 55][..]),
        ("notice-ends", "exit 1", &[0, 1, 11]),
        ("notice-replacement-ends", once, &[0, 11, 12, 22]),
        ("notice-replacement-does-not-start", gone, &[0, 11, 12, 22]),
    ] {
        let mut s = Session::with_a_lock_screen(name, script);
        let avisos = s.avisos();
        s.idles();
        for &at in seconds {
            s.goes_on(at);
        }
        assert_eq!(
            *avisos.told.lock().unwrap(),
            [(0, NOT_LOCKED.to_owned(), 2, 0)],
            "{name}"
        );
    }
    // asked for by the system, with no lock screen installed
    let mut s = Session::with_a_lock_screen("notice-none", "");
    s.koema_comp.state.set_locker(None);
    let avisos = s.avisos();
    s.until("logind", |s| s.held() == 1);
    s.logind.lock_session();
    s.goes_on(1);
    assert_eq!(avisos.told.lock().unwrap().len(), 1);

    let mut s = Session::with_a_lock_screen("notice-does-not-start", "");
    s.koema_comp.state.set_locker(Some("/nowhere/koema-lock".into()));
    let avisos = s.avisos();
    s.idles();
    s.goes_on(1);
    assert_eq!(avisos.told.lock().unwrap().len(), 1);
    // asked again: still one Aviso, the last in the place of the one before
    s.koema_comp.state.tick_session(Instant::now());
    s.until("logind", |s| s.held() == 1);
    s.logind.lock_session();
    s.goes_on(2);
    assert_eq!(
        avisos.told.lock().unwrap().last(),
        Some(&(7, NOT_LOCKED.to_owned(), 2, 0))
    );
}

/// With nobody to show it, it waits for them; and a session locked meanwhile makes it untrue.
#[test]
fn with_the_shell_away_it_is_said_when_the_shell_comes() {
    let mut s = Session::with_a_lock_screen("notice-waits", "exit 1");
    s.idles();
    s.goes_on(1);
    let avisos = s.avisos();
    s.goes_on(2);
    assert_eq!(avisos.told.lock().unwrap().len(), 1);
    // the Shell starts again: it numbers its own from the first, and none of them is replaced
    drop(avisos);
    let avisos = s.avisos();
    s.goes_on(3);
    assert!(avisos.told.lock().unwrap().is_empty(), "it was said already");
    s.until("logind", |s| s.held() == 1);
    s.logind.lock_session();
    s.goes_on(4);
    assert_eq!(*avisos.told.lock().unwrap(), [(0, NOT_LOCKED.to_owned(), 2, 0)]);

    let mut s = Session::with_a_lock_screen("notice-untrue", "exit 1");
    s.idles();
    s.goes_on(1);
    let mut screen = s.lock_screen_drawn();
    screen.lock.unlock_and_destroy();
    s.koema_comp.roundtrip(&mut screen.client);
    let avisos = s.avisos();
    s.goes_on(2);
    assert!(avisos.told.lock().unwrap().is_empty(), "it was locked after all");
}

const SLEPT_OPEN: &str = "O computador dormiu sem trancar: não há tela de bloqueio instalada.";

impl Session {
    fn frame(&mut self) -> Vec<u8> {
        render(
            &mut self.koema_comp,
            &mut BackgroundEffects::default(),
            &mut software_renderer(),
        )
    }

    /// The turn of every second, `millis` from now.
    fn tick_in(&mut self, millis: u64) {
        let state = &mut self.koema_comp.state;
        state.tick_session(Instant::now() + Duration::from_millis(millis));
    }
}

/// How many lock screens [`Session::with_a_lock_screen`] started.
fn starts(name: &str) -> usize {
    let starts = std::fs::read_to_string(config_dir(name).join("lock.sh.n"));
    starts.map_or(0, |starts| starts.lines().count())
}

/// Black but for the pointer, which is at the top.
fn is_black(frame: &[u8]) -> bool {
    let row = OUTPUT_SIZE.0 as usize * 4;
    let below = frame.chunks_exact(row).skip(200);
    below
        .flat_map(|row| row.as_chunks::<4>().0)
        .all(|pixel| pixel[..3] == [0, 0, 0])
}

/// A lock screen that hangs, ends or cannot be started: the session is locked as the sleep is
/// announced, the computer sleeps only with the monitor black, and what the user wakes to is black
/// too, with another lock screen started at once. Nobody is told that it was not locked.
#[test]
fn a_sleep_locks_the_session_whatever_the_lock_screen_does() {
    let (hangs, ends, does_not_start) = ("asleep-hangs", "asleep-ends", "asleep-does-not-start");
    for (name, script) in [(hangs, "exec sleep 600"), (ends, "exit 1"), (does_not_start, "")] {
        let mut s = Session::with_a_lock_screen(name, script);
        if name == does_not_start {
            s.koema_comp.state.set_locker(Some("/nowhere/koema-lock".into()));
        }
        let avisos = s.avisos();
        let mut app = s.koema_comp.open_app(400, 300);
        s.koema_comp.place(&app, 100, 300);
        s.koema_comp.motion(200.0, 400.0);
        s.koema_comp.type_key(30);
        s.koema_comp.roundtrip(&mut app.client);
        assert!(
            !app.client.events.keys.is_empty(),
            "{name}: open, it hears the keys"
        );
        assert!(
            app.client.events.pointer_focus.is_some(),
            "{name}: and the pointer"
        );
        s.koema_comp.motion(1.0, 1.0);
        assert!(!is_black(&s.frame()), "{name}: the session is seen");
        s.until("the inhibitor", |s| s.held() == 1);

        s.logind.prepare_for_sleep(true);
        s.until("the session locked", |s| s.koema_comp.state.is_locked());
        s.tick_in(3100);
        s.quietly();
        assert_eq!(s.held(), 1, "{name}: the monitor still shows the session");
        assert!(is_black(&s.frame()), "{name}: before the sleep");
        s.tick_in(3100);
        s.until("the inhibitor released", |s| s.held() == 0);

        if name != does_not_start {
            s.until("the first one started", |_| starts(name) > 0);
        }
        let (before, asleep) = (starts(name), s.koema_comp.state.locker_pid());
        let woke = Instant::now();
        s.logind.prepare_for_sleep(false);
        s.until("the inhibitor taken again", |s| s.held() == 1);
        assert!(is_black(&s.frame()), "{name}: the first frame after the wake");
        if name != does_not_start {
            s.until("another lock screen at once", |_| starts(name) > before);
            assert_ne!(s.koema_comp.state.locker_pid(), asleep, "{name}");
            // and not when the hung one runs out of time
            assert!(
                woke.elapsed() < Duration::from_secs(5),
                "{name}: {:?}",
                woke.elapsed()
            );
        }
        let heard = app.client.events.keys.len();
        s.koema_comp.type_key(30);
        s.koema_comp.click(200.0, 400.0);
        s.koema_comp.roundtrip(&mut app.client);
        assert_eq!(
            app.client.events.keys.len(),
            heard,
            "{name}: a key reached the window"
        );
        assert!(
            app.client.events.pointer_focus.is_none(),
            "{name}: the pointer reached it"
        );
        assert!(s.koema_comp.state.is_locked());
        s.quietly();
        assert!(avisos.told.lock().unwrap().is_empty(), "{name}: it was locked");
    }
}

/// A monitor that draws no frame holds the sleep a second more, and no longer: logind gives five.
#[test]
fn a_sleep_waits_a_little_longer_for_a_monitor_that_is_not_black_yet() {
    let mut s = Session::with_a_lock_screen("asleep-no-frame", "exec sleep 600");
    s.until("the inhibitor", |s| s.held() == 1);
    let announced = Instant::now();
    s.logind.prepare_for_sleep(true);
    s.until("the inhibitor released", |s| s.held() == 0);
    let took = announced.elapsed();
    assert!(took > Duration::from_millis(3900), "{took:?}");
    assert!(took < Duration::from_secs(5), "{took:?}");
}

/// With two monitors, both are black before the computer sleeps.
#[test]
fn a_sleep_waits_for_every_monitor_to_be_black() {
    let mut s = Session::with_a_lock_screen("asleep-two-monitors", "exec sleep 600");
    s.koema_comp.add_monitor("1", (1920, 1080));
    s.until("the inhibitor", |s| s.held() == 1);
    s.logind.prepare_for_sleep(true);
    s.until("the session locked", |s| s.koema_comp.state.is_locked());
    s.frame();
    s.tick_in(3100);
    s.quietly();
    assert_eq!(s.held(), 1, "the second still shows the session");
}

/// The lock screen that comes in time is the one the user wakes to: no other is asked for.
#[test]
fn a_sleep_with_a_good_lock_screen_asks_for_one() {
    let mut s = Session::new("asleep-good");
    s.until("the inhibitor", |s| s.held() == 1);
    s.logind.prepare_for_sleep(true);
    s.until("the lock asked", |s| s.asked.get() == 1);
    let _screen = s.lock_screen_drawn();
    s.until("the inhibitor released", |s| s.held() == 0);
    s.logind.prepare_for_sleep(false);
    s.until("the inhibitor taken again", |s| s.held() == 1);
    assert_eq!(s.asked.get(), 1);
}

/// With no lock screen installed the computer sleeps and wakes open, and at each wake the user is
/// told, once.
#[test]
fn a_sleep_with_no_lock_screen_installed_is_said_at_the_wake() {
    let mut s = Session::with_a_lock_screen("asleep-none", "");
    s.koema_comp.state.set_locker(None);
    let avisos = s.avisos();
    let count = |avisos: &Avisos| avisos.told.lock().unwrap().len();
    s.until("the inhibitor", |s| s.held() == 1);
    for (sleep, replaces) in [(1, 0), (2, 7)] {
        s.logind.prepare_for_sleep(true);
        s.until("the inhibitor released", |s| s.held() == 0);
        s.quietly();
        assert!(!s.koema_comp.state.is_locked());
        assert_eq!(count(&avisos), sleep - 1, "not before the wake");
        s.logind.prepare_for_sleep(false);
        s.until("it said", |_| count(&avisos) == sleep);
        s.quietly();
        assert_eq!(count(&avisos), sleep);
        let last = avisos.told.lock().unwrap().last().cloned();
        assert_eq!(last, Some((replaces, SLEPT_OPEN.to_owned(), 2, 0)));
    }
    // a wake with no sleep before it
    s.logind.prepare_for_sleep(false);
    s.quietly();
    assert_eq!(count(&avisos), 2);
}

/// The lock screen is installed, or removed, or its PAM file is, with the session running: at a sleep
/// what counts is what there is then.
#[test]
fn a_sleep_locks_only_if_there_is_a_lock_screen_then() {
    let name = "asleep-installed";
    let mut s = Session::with_a_lock_screen(name, "exec sleep 600");
    let (program, pam) = (config_dir(name).join("lock.sh"), config_dir(name).join("pam"));
    let script = std::fs::read_to_string(&program).unwrap();
    let find = {
        let (program, pam) = (program.clone(), pam.clone());
        move || koema_comp::locker::find_locker(program.clone(), &[&pam])
    };
    let _ = std::fs::remove_file(&pam);
    assert!(!s.koema_comp.state.set_locker_finder(find));
    let avisos = s.avisos();
    let count = |avisos: &Avisos| avisos.told.lock().unwrap().len();
    s.until("the inhibitor", |s| s.held() == 1);

    // installed: the session locks, and nobody is told otherwise
    std::fs::write(&pam, "").unwrap();
    s.logind.prepare_for_sleep(true);
    s.until("the session locked", |s| s.koema_comp.state.is_locked());
    s.frame();
    s.tick_in(3100);
    s.until("the inhibitor released", |s| s.held() == 0);
    s.logind.prepare_for_sleep(false);
    s.until("the inhibitor taken again", |s| s.held() == 1);
    s.quietly();
    assert_eq!(count(&avisos), 0, "it was locked");
    let mut screen = s.lock_screen_drawn();
    screen.lock.unlock_and_destroy();
    s.koema_comp.roundtrip(&mut screen.client);
    assert!(!s.koema_comp.state.is_locked());

    // without one of the two nothing could unlock it: it stays open, and that is said
    for (told, gone) in [(1, &pam), (2, &program)] {
        std::fs::remove_file(gone).unwrap();
        s.logind.prepare_for_sleep(true);
        s.until("the inhibitor released", |s| s.held() == 0);
        s.quietly();
        assert!(!s.koema_comp.state.is_locked(), "{gone:?}");
        s.logind.prepare_for_sleep(false);
        s.until("it said", |_| count(&avisos) == told);
        s.until("the inhibitor taken again", |s| s.held() == 1);
        std::fs::write(&pam, "").unwrap();
        executable_file::write_executable(&program, script.clone());
    }

    // removed with the session locked and its lock screen hung: the way out is not forgotten
    s.logind.prepare_for_sleep(true);
    s.until("the session locked", |s| s.koema_comp.state.is_locked());
    std::fs::remove_file(&program).unwrap();
    s.logind.prepare_for_sleep(true);
    s.quietly();
    executable_file::write_executable(&program, script);
    let before = s.koema_comp.state.locker_pid();
    s.logind.prepare_for_sleep(false);
    s.until("another lock screen", |s| {
        let now = s.koema_comp.state.locker_pid();
        now.is_some() && now != before
    });
    assert_eq!(count(&avisos), 2);
}

/// A lock screen that locked without a frame drawn, its time over: the sleep waits for the black.
#[test]
fn a_sleep_with_the_session_locked_and_never_drawn_waits_for_the_black() {
    let mut s = Session::new("asleep-undrawn");
    s.until("the inhibitor", |s| s.held() == 1);
    let _screen = s.koema_comp.lock_session();
    s.until("the lock confirmed", |s| s.logind.locked_hints() == [true]);
    s.logind.prepare_for_sleep(true);
    s.quietly();
    assert_eq!(s.held(), 1, "the monitor still shows the session");
    s.frame();
    s.until("the inhibitor released", |s| s.held() == 0);
}

/// A monitor that mirrors another shows the session too.
#[test]
fn a_sleep_waits_for_a_mirror_to_be_black() {
    let mut s = Session::with_a_lock_screen("asleep-mirror", "exec sleep 600");
    s.koema_comp.add_monitor("1", (1920, 1080));
    let config = config_dir("asleep-mirror");
    std::fs::write(
        config.join("koema-comp.toml"),
        "[[arrangement]]\n[[arrangement.monitor]]\nmake = \"Koema\"\nmodel = \"Headless\"\nserial = \"0\"\n\
         [[arrangement.monitor]]\nmake = \"Koema\"\nmodel = \"Headless\"\nserial = \"1\"\nx = 1280\n\
         mirror = { make = \"Koema\", model = \"Headless\", serial = \"0\" }\n",
    )
    .unwrap();
    s.koema_comp.state.load_config(&config);
    assert_eq!(s.koema_comp.state.mirrors.len(), 1);
    s.until("the inhibitor", |s| s.held() == 1);
    s.logind.prepare_for_sleep(true);
    s.until("the session locked", |s| s.koema_comp.state.is_locked());
    s.frame();
    s.tick_in(3100);
    s.quietly();
    assert_eq!(s.held(), 1, "the mirror still shows the session");
    s.tick_in(4100);
    s.until("the inhibitor released", |s| s.held() == 0);
}

/// A good lock screen that was slow to start asks for the lock as the computer wakes and it is ended:
/// the one that took its place goes on.
#[test]
#[cfg_attr(arch_container, ignore = "takes a descriptor from another process, which the Arch container refuses")]
fn a_slow_lock_screen_ended_at_the_wake_does_not_take_the_next_one_along() {
    use smithay::reexports::rustix::process::{Pid, PidfdFlags, PidfdGetfdFlags, pidfd_getfd, pidfd_open};
    let name = "asleep-slow";
    let mut s = Session::with_a_lock_screen(name, "echo $WAYLAND_SOCKET > \"$0.fd\"; exec sleep 600");
    let socket = config_dir(name).join("lock.sh.fd");
    let _ = std::fs::remove_file(&socket);
    s.until("the inhibitor", |s| s.held() == 1);
    s.logind.prepare_for_sleep(true);
    let told = |file: &std::path::Path| std::fs::read_to_string(file).ok()?.trim().parse::<i32>().ok();
    s.until("the lock screen starting", |_| told(&socket).is_some());
    s.frame();
    s.tick_in(3100);
    s.until("the inhibitor released", |s| s.held() == 0);

    // the lock screen's side of its connection, as the program would use it
    let slow = s.koema_comp.state.locker_pid().unwrap();
    let process = pidfd_open(Pid::from_raw(slow as i32).unwrap(), PidfdFlags::empty()).unwrap();
    let fd = pidfd_getfd(process, told(&socket).unwrap(), PidfdGetfdFlags::empty()).unwrap();
    let any = s.koema_comp.connect().server_client.clone();
    let mut client = common::TestClient::new(fd.into(), any);
    s.koema_comp.roundtrip(&mut client);
    let lock = common::lock::request(&client);
    client.conn.flush().unwrap();

    s.logind.prepare_for_sleep(false);
    // only the loop: what the slow one asked is read after it was ended
    let waiting = Instant::now();
    while s.koema_comp.state.locker_pid() == Some(slow) {
        assert!(waiting.elapsed() < Duration::from_secs(10));
        let (event_loop, state) = (&mut s.event_loop, &mut s.koema_comp.state);
        event_loop
            .dispatch(Some(Duration::from_millis(10)), state)
            .unwrap();
    }
    let next = s.koema_comp.state.locker_pid();
    assert!(next.is_some());
    s.quietly();
    drop((lock, client));
    s.quietly();
    assert_eq!(
        s.koema_comp.state.locker_pid(),
        next,
        "the next one was ended too"
    );
    assert!(s.koema_comp.state.is_locked());
}

/// The PAM file of the lock screen, or the program, goes with the session running: a lock asked for by
/// hand or by the idle time would lock it for good. It stays open, and that is said; back, it locks.
#[test]
fn a_lock_asked_for_looks_for_the_lock_screen_again() {
    for by_hand in [true, false] {
        let name = if by_hand { "asked-gone" } else { "idle-gone" };
        let mut s = Session::with_a_lock_screen(name, "exec sleep 600");
        let (program, pam) = (config_dir(name).join("lock.sh"), config_dir(name).join("pam"));
        std::fs::write(&pam, "").unwrap();
        let file = pam.clone();
        let find = move || koema_comp::locker::find_locker(program.clone(), &[&file]);
        assert!(s.koema_comp.state.set_locker_finder(find));
        let avisos = s.avisos();
        s.until("the inhibitor", |s| s.held() == 1);
        std::fs::remove_file(&pam).unwrap();
        match by_hand {
            true => s.logind.lock_session(),
            false => s.idles(),
        }
        s.until("it said", |_| !avisos.told.lock().unwrap().is_empty());
        s.quietly();
        assert_eq!(avisos.told.lock().unwrap().len(), 1, "{name}");
        assert_eq!(
            (starts(name), s.koema_comp.state.locker_pid()),
            (0, None),
            "{name}"
        );
        assert!(!s.koema_comp.state.monitors_off(), "{name}: open, and seen to be");
        std::fs::write(&pam, "").unwrap();
        s.logind.lock_session();
        s.until("a lock screen", |s| s.koema_comp.state.locker_pid().is_some());
    }
}

/// With no lock screen the idle time still looks for one, once in each idle period and saying nothing:
/// one that came back locks the session at the next.
#[test]
fn the_idle_time_looks_for_a_lock_screen_that_came_back() {
    let name = "idle-back";
    let mut s = Session::with_a_lock_screen(name, "exec sleep 600");
    let (program, pam) = (config_dir(name).join("lock.sh"), config_dir(name).join("pam"));
    let looked = std::rc::Rc::new(std::cell::Cell::new(0));
    let (file, count) = (pam.clone(), looked.clone());
    let find = move || {
        count.set(count.get() + 1);
        koema_comp::locker::find_locker(program.clone(), &[&file])
    };
    assert!(!s.koema_comp.state.set_locker_finder(find));
    let avisos = s.avisos();
    looked.set(0);
    for _ in 0..5 {
        s.idles();
    }
    s.quietly();
    assert_eq!((looked.get(), starts(name)), (1, 0));
    assert!(!s.koema_comp.state.monitors_off());
    std::fs::write(&pam, "").unwrap();
    s.koema_comp.user(User::KeyDown);
    s.koema_comp.dispatch();
    s.idles();
    s.until("a lock screen", |s| s.koema_comp.state.locker_pid().is_some());
    assert!(avisos.told.lock().unwrap().is_empty());
}

/// An error of the card may take the black that was on its way: one new frame is asked for in each lock,
/// however many errors come.
#[test]
fn a_locked_frame_the_card_lost_is_asked_for_again_once() {
    let mut s = Session::with_a_lock_screen("lost-frame", "exec sleep 600");
    let asked = |s: &mut Session| {
        s.koema_comp.state.redraw_queued = false;
        s.koema_comp.state.locked_frame_lost();
        s.koema_comp.state.redraw_queued
    };
    assert!(!asked(&mut s), "not locked");
    s.until("the inhibitor", |s| s.held() == 1);
    s.logind.prepare_for_sleep(true);
    s.until("the session locked", |s| s.koema_comp.state.is_locked());
    assert!(asked(&mut s));
    assert!(!asked(&mut s), "or errors in a row would draw without end");
}

/// One that came back between the lock time and the suspend time locks at the second, on mains too,
/// where nothing suspends; not where the user wants no lock.
#[test]
fn a_lock_screen_back_by_the_suspend_time_locks_on_mains_too() {
    for (lock_after, locks) in [(300, true), (0, false)] {
        let name = format!("idle-second-{lock_after}");
        let mut s = Session::with_a_lock_screen(&name, "exec sleep 600");
        let config = format!("[idle]\nlock_after = {lock_after}\nsuspend_on_battery_after = 900\n");
        s.koema_comp.configure(&name, &config);
        s.koema_comp.state.set_mains_check(|| true);
        let (program, pam) = (config_dir(&name).join("lock.sh"), config_dir(&name).join("pam"));
        let file = pam.clone();
        let find = move || koema_comp::locker::find_locker(program.clone(), &[&file]);
        assert!(!s.koema_comp.state.set_locker_finder(find));
        s.idles();
        std::fs::write(&pam, "").unwrap();
        s.koema_comp.state.tick_session(after(901));
        assert_eq!(s.koema_comp.state.locker_pid().is_some(), locks, "{name}");
        assert_eq!(s.koema_comp.state.monitors_off(), locks, "{name}");
    }
}

//! The leitor de tela. A stand-in command (`sleep`, `true`) plays Orca, so no real
//! Orca, speech or sound is ever started; time is passed in by hand.

mod common;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/executable_file/mod.rs"]
mod executable_file;

use std::{
    ffi::OsString,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use common::*;
use koema_comp::{Modifier, screen_reader::ScreenReader, shell::RestartPolicy};
use smithay::{
    backend::input::{InputTime, KeyState},
    input::keyboard::Keycode,
    reexports::rustix::process::{Pid, Signal, kill_process},
};
use wayland_client::protocol::wl_compositor;
use wayland_protocols::xdg::shell::client::xdg_wm_base;
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::Layer, zwlr_layer_surface_v1::KeyboardInteractivity,
};

const KEY_S: Keycode = Keycode::new(31 + 8);
const SHIFT: Keycode = Keycode::new(42 + 8);

const POLICY: RestartPolicy = RestartPolicy {
    delay: Duration::from_secs(1),
    max_failures: 3,
    window: Duration::from_secs(30),
};

fn reader(program: &str, args: &[&str]) -> ScreenReader {
    ScreenReader::new(
        program.into(),
        args.iter().map(OsString::from).collect(),
        Vec::new(),
        POLICY,
    )
}

fn dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("screen-reader-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Polls at the fixed instant `now` until `done`; only the stand-in takes real time.
fn poll_until(reader: &mut ScreenReader, now: Instant, mut done: impl FnMut(&ScreenReader) -> bool) {
    for _ in 0..200 {
        reader.poll(now);
        if done(reader) {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("condition not reached");
}

#[test]
fn it_starts_only_when_wanted_and_ends_when_not() {
    let mut reader = reader("sleep", &["30"]);
    let t0 = Instant::now();
    assert!(!reader.poll(t0), "off: nothing starts");
    assert_eq!(reader.pid(), None);

    reader.set_wanted(true, t0, false);
    assert!(reader.poll(t0), "started now");
    let pid = reader.pid().expect("running");
    assert!(!reader.poll(t0), "already running: not started again");

    reader.set_wanted(false, t0, false);
    assert_eq!(reader.pid(), None);
    // asked to leave, the stand-in is reaped by the reader: the signal finds no such process
    let gone = || kill_process(Pid::from_raw(pid as i32).unwrap(), Signal::TERM).is_err();
    for _ in 0..200 {
        reader.poll(t0);
        if gone() {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(gone());
    assert!(!reader.poll(t0 + Duration::from_secs(60)), "off stays off");
}

#[test]
fn a_reader_that_dies_is_started_again_after_the_delay() {
    let mut reader = reader("sleep", &["30"]);
    let t0 = Instant::now();
    reader.set_wanted(true, t0, false);
    reader.poll(t0);
    let first = reader.pid().unwrap();
    kill_process(Pid::from_raw(first as i32).unwrap(), Signal::KILL).unwrap();

    // seen to have ended, but not yet due
    for _ in 0..100 {
        reader.poll(t0);
        if reader.pid().is_none() {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(reader.pid(), None, "waiting for the delay");
    poll_until(&mut reader, t0 + Duration::from_secs(2), |r| r.pid().is_some());
    assert_ne!(reader.pid(), Some(first));
}

#[test]
fn a_reader_that_keeps_failing_is_given_up_on_until_it_is_turned_on_again() {
    let mut reader = reader("false", &[]);
    let mut now = Instant::now();
    reader.set_wanted(true, now, false);
    for _ in 0..3 {
        poll_until(&mut reader, now, |r| r.pid().is_some());
        // it exits at once: the end is seen at the next poll, the start waits for the delay
        for _ in 0..200 {
            reader.poll(now);
            if reader.pid().is_none() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        now += Duration::from_secs(2);
    }
    assert!(!reader.poll(now + Duration::from_secs(5)), "gave up");
    assert_eq!(reader.pid(), None);

    reader.set_wanted(false, now, false);
    reader.set_wanted(true, now, false);
    assert!(reader.poll(now), "turned on again, it tries again");
}

#[test]
fn turned_off_it_says_so_first_and_ends_when_the_farewell_is_said() {
    let t0 = Instant::now();
    // the farewell is a program that ends at once
    let mut reader = reader("sleep", &["30"]).with_farewell("true".into(), Vec::new());
    reader.set_wanted(true, t0, false);
    reader.poll(t0);
    assert!(reader.pid().is_some());

    reader.set_wanted(false, t0, true);
    assert!(reader.pid().is_some(), "it stays while the farewell is said");
    poll_until(&mut reader, t0, |r| r.pid().is_none());

    // a farewell that never ends: the reader is ended at the deadline anyway
    let mut reader = self::reader("sleep", &["30"]).with_farewell("sleep".into(), vec!["30".into()]);
    reader.set_wanted(true, t0, false);
    reader.poll(t0);
    reader.set_wanted(false, t0, true);
    reader.poll(t0 + Duration::from_secs(1));
    assert!(reader.pid().is_some());
    reader.poll(t0 + Duration::from_secs(60));
    assert_eq!(reader.pid(), None);
}

#[test]
fn the_shortcut_flips_the_setting_in_the_file_and_the_reader_follows() {
    let dir = dir("shortcut");
    let mut koema_comp = Headless::new();
    koema_comp.state.set_modifier(Modifier::Super);
    koema_comp.state.screen_reader = Some(reader("sleep", &["30"]));
    koema_comp.state.load_config(&dir);

    koema_comp.chord(&[KEY_LEFTMETA, KEY_LEFTALT, KEY_S]);
    let file = std::fs::read_to_string(dir.join("appearance.toml")).unwrap();
    assert!(file.contains("screen_reader = true"), "{file}");
    koema_comp.state.poll_screen_reader(Instant::now());
    assert!(koema_comp.state.screen_reader.as_ref().unwrap().pid().is_some());

    koema_comp.chord(&[KEY_LEFTMETA, KEY_LEFTALT, KEY_S]);
    let file = std::fs::read_to_string(dir.join("appearance.toml")).unwrap();
    assert!(file.contains("screen_reader = false"), "{file}");
    assert!(!koema_comp.state.screen_reader.as_ref().unwrap().wanted());
}

#[test]
fn the_file_read_again_turns_the_reader_on_as_the_painel_does() {
    let dir = dir("file");
    let mut koema_comp = Headless::new();
    koema_comp.state.screen_reader = Some(reader("sleep", &["30"]));
    koema_comp.state.load_config(&dir);
    assert!(!koema_comp.state.screen_reader.as_ref().unwrap().wanted());

    std::fs::write(
        dir.join("appearance.toml"),
        "[accessibility]\nscreen_reader = true\n",
    )
    .unwrap();
    koema_comp.state.load_config(&dir);
    assert!(koema_comp.state.screen_reader.as_ref().unwrap().wanted());

    std::fs::write(
        dir.join("appearance.toml"),
        "[accessibility]\nscreen_reader = false\n",
    )
    .unwrap();
    koema_comp.state.load_config(&dir);
    assert!(!koema_comp.state.screen_reader.as_ref().unwrap().wanted());
}

#[test]
fn the_shortcut_works_locked_and_on_the_login_screen_and_nothing_else_does_there() {
    let dir = dir("locked");
    let mut koema_comp = Headless::new();
    koema_comp.state.set_modifier(Modifier::Super);
    koema_comp.state.screen_reader = Some(reader("sleep", &["30"]));
    koema_comp.state.load_config(&dir);
    let _screen = koema_comp.lock_session();
    koema_comp.chord(&[KEY_LEFTMETA, KEY_LEFTALT, KEY_S]);
    assert!(
        koema_comp.state.screen_reader.as_ref().unwrap().wanted(),
        "locked"
    );
    koema_comp.state.screen_reader = None;

    // the login screen: its own folder and file (made by the package), written in place
    let login = self::dir("login");
    std::fs::write(login.join("appearance.toml"), "").unwrap();
    let mut koema_comp = Headless::new();
    koema_comp.state.set_modifier(Modifier::Super);
    koema_comp.state.login_mode = true;
    koema_comp.state.login_state_dir = Some(login.clone());
    koema_comp.state.screen_reader = Some(reader("sleep", &["30"]));
    koema_comp.state.load_config(&self::dir("login-admin"));
    koema_comp.chord(&[KEY_LEFTMETA, KEY_LEFTALT, KEY_S]);
    let file = std::fs::read_to_string(login.join("appearance.toml")).unwrap();
    assert!(file.contains("screen_reader = true"), "{file}");
    assert!(file.contains("text_scale = 1.0"), "{file}");
    assert!(koema_comp.state.screen_reader.as_ref().unwrap().wanted());
    // the next boot reads it
    let next = koema_config::appearance::Accessibility::for_login(&login);
    assert!(next.screen_reader);
}

#[test]
fn a_session_tells_the_login_screen_what_its_user_chose_but_makes_no_file_of_its_own() {
    let session = dir("mirror-session");
    let login = dir("mirror-login");
    std::fs::write(
        session.join("appearance.toml"),
        "[accessibility]\ntext_scale = 1.5\nscreen_reader = true\n",
    )
    .unwrap();
    let mut koema_comp = Headless::new();
    koema_comp.state.login_state_dir = Some(login.clone());
    koema_comp.state.load_config(&session);
    assert!(
        !login.join("appearance.toml").exists(),
        "the package makes the file, not a session"
    );

    std::fs::write(login.join("appearance.toml"), "").unwrap();
    std::fs::write(
        session.join("appearance.toml"),
        "[accessibility]\ntext_scale = 1.25\nhigh_contrast = true\nscreen_reader = true\n",
    )
    .unwrap();
    koema_comp.state.load_config(&session);
    let told = koema_config::appearance::Accessibility::for_login(&login);
    assert_eq!(told.text_scale, 1.25);
    assert!(told.high_contrast && told.screen_reader && !told.reduce_motion);
}

#[test]
fn the_nudge_of_the_lock_screen_is_cancelled_by_the_unlock() {
    let dir = dir("nudge");
    std::fs::write(
        dir.join("appearance.toml"),
        "[accessibility]\nscreen_reader = true\n",
    )
    .unwrap();
    let mut koema_comp = Headless::new();
    koema_comp.state.screen_reader = Some(reader("sleep", &["30"]));
    koema_comp.state.load_config(&dir);
    // the reader runs
    koema_comp.state.poll_screen_reader(Instant::now());
    assert!(koema_comp.state.screen_reader.as_ref().unwrap().pid().is_some());
    let mut app = koema_comp.open_app(200, 100);
    let focus = |koema_comp: &Headless| {
        koema_comp
            .state
            .seat
            .get_keyboard()
            .unwrap()
            .current_focus()
            .is_some()
    };
    assert!(focus(&koema_comp));

    // locked: the nudge is armed, and when due takes the keyboard from the lock screen for a moment
    let mut screen = koema_comp.lock_session();
    // the frames of the lock screen are drawn: the lock is confirmed, and the nudge armed
    render(
        &mut koema_comp,
        &mut koema_comp::render::BackgroundEffects::default(),
        &mut software_renderer(),
    );
    let due = Instant::now() + Duration::from_secs(10);
    koema_comp.state.poll_screen_reader(due);
    assert!(!focus(&koema_comp), "the keyboard is away for a moment");
    koema_comp.state.poll_screen_reader(due + Duration::from_secs(1));
    assert!(focus(&koema_comp), "and comes back");

    // a nudge asked for, then the unlock before it is due: it never runs
    koema_comp.state.nudge_screen_reader();
    screen.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut screen.client);
    koema_comp.sync(&mut [&mut app]);
    assert!(!koema_comp.state.is_locked());
    assert!(focus(&koema_comp), "the session has the keyboard back");
    koema_comp.state.poll_screen_reader(due + Duration::from_secs(60));
    assert!(focus(&koema_comp), "no nudge after the unlock");
}

fn focus(koema_comp: &Headless) -> bool {
    koema_comp
        .state
        .seat
        .get_keyboard()
        .unwrap()
        .current_focus()
        .is_some()
}

fn due() -> Instant {
    Instant::now() + Duration::from_secs(10)
}

/// A session whose reader is `program`, on, with the lock screen up and drawn: the lock is
/// confirmed, and the nudge armed when the reader runs.
fn locked(name: &str, program: &str) -> (Headless, common::lock::LockScreen, std::path::PathBuf) {
    let dir = dir(name);
    std::fs::write(
        dir.join("appearance.toml"),
        "[accessibility]\nscreen_reader = true\n",
    )
    .unwrap();
    let mut koema_comp = Headless::new();
    koema_comp.state.screen_reader = Some(reader(program, &["30"]));
    koema_comp.state.load_config(&dir);
    koema_comp.state.poll_screen_reader(Instant::now());
    let screen = koema_comp.lock_session();
    render(
        &mut koema_comp,
        &mut koema_comp::render::BackgroundEffects::default(),
        &mut software_renderer(),
    );
    (koema_comp, screen, dir)
}

/// The login screen: the reader runs, `app` is the screen and has the keyboard, `other` is a
/// client that must never hear it. The reader was started, so the nudge is armed.
fn login_screen(name: &str) -> (Headless, App, App, Instant) {
    let dir = dir(name);
    let mut koema_comp = Headless::new();
    koema_comp.state.login_mode = true;
    koema_comp.state.login_state_dir = Some(dir.clone());
    std::fs::write(
        dir.join("appearance.toml"),
        "[accessibility]\nscreen_reader = true\n",
    )
    .unwrap();
    koema_comp.state.screen_reader = Some(reader("sleep", &["30"]));
    koema_comp.state.load_config(&self::dir(&format!("{name}-admin")));
    let mut other = koema_comp.open_app(200, 100);
    let mut app = koema_comp.open_app(200, 100);
    koema_comp.sync(&mut [&mut other, &mut app]);
    let t0 = Instant::now();
    // starts the reader: on the login screen that arms the nudge
    koema_comp.state.poll_screen_reader(t0);
    assert!(focus(&koema_comp));
    (koema_comp, other, app, t0)
}

#[test]
fn the_nudge_needs_a_running_reader_when_asked_and_when_due() {
    // the reader is wanted but does not run: no keys are taken for nothing
    let (mut koema_comp, _screen, _dir) = locked("nudge-no-reader", "/nonexistent/orca");
    assert_eq!(koema_comp.state.screen_reader.as_ref().unwrap().pid(), None);
    koema_comp.state.poll_screen_reader(due());
    assert!(focus(&koema_comp), "nothing to tell: the keyboard stays");

    // asked while it ran, turned off before the nudge is due
    let (mut koema_comp, _screen, dir) = locked("nudge-turned-off", "sleep");
    assert!(koema_comp.state.screen_reader.as_ref().unwrap().pid().is_some());
    std::fs::write(
        dir.join("appearance.toml"),
        "[accessibility]\nscreen_reader = false\n",
    )
    .unwrap();
    koema_comp.state.load_config(&dir);
    koema_comp.state.poll_screen_reader(due());
    assert!(focus(&koema_comp), "turned off meanwhile: the keyboard stays");
}

#[test]
fn a_key_that_reached_the_lock_screen_ends_the_nudge_and_one_asked_for_later_is_not_made() {
    let (mut koema_comp, mut screen, _dir) = locked("nudge-key", "sleep");
    koema_comp.type_key(KEY_A);
    koema_comp.roundtrip(&mut screen.client);
    assert_eq!(
        screen.client.events.keys,
        [KEY_A],
        "the key went to the lock screen"
    );
    koema_comp.state.poll_screen_reader(due());
    assert!(focus(&koema_comp), "the user is at the keys: no nudge");
    koema_comp.state.nudge_screen_reader();
    koema_comp
        .state
        .poll_screen_reader(due() + Duration::from_secs(10));
    assert!(focus(&koema_comp), "not asked for again either");
}

#[test]
fn a_nudge_asked_for_in_the_gap_gives_the_keyboard_back_first_and_a_repeated_lock_makes_one() {
    let (mut koema_comp, _screen, _dir) = locked("nudge-gap", "sleep");
    let far = due();
    koema_comp.state.poll_screen_reader(far);
    assert!(!focus(&koema_comp), "in the gap");
    // the reader came up again meanwhile (login screen) or the lock was asked again
    koema_comp.state.nudge_screen_reader();
    assert!(focus(&koema_comp), "the keyboard is not left with nobody");
    koema_comp.state.poll_screen_reader(far + Duration::from_secs(60));
    assert!(!focus(&koema_comp), "the new nudge is made");
    koema_comp.state.poll_screen_reader(far + Duration::from_secs(61));
    assert!(focus(&koema_comp), "and ends");

    // asked three times before it is due: one nudge
    for _ in 0..3 {
        koema_comp.state.nudge_screen_reader();
    }
    let later = far + Duration::from_secs(120);
    koema_comp.state.poll_screen_reader(later);
    assert!(!focus(&koema_comp));
    koema_comp
        .state
        .poll_screen_reader(later + Duration::from_secs(1));
    assert!(focus(&koema_comp));
    koema_comp
        .state
        .poll_screen_reader(later + Duration::from_secs(60));
    assert!(focus(&koema_comp), "no second one");
}

#[test]
fn the_unlock_in_the_gap_gives_the_keyboard_to_the_session_and_a_dead_surface_is_not_restored() {
    let (mut koema_comp, mut screen, _dir) = locked("nudge-unlock", "sleep");
    let mut app = koema_comp.open_app(200, 100);
    let far = due();
    koema_comp.state.poll_screen_reader(far);
    assert!(!focus(&koema_comp), "in the gap");
    screen.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut screen.client);
    koema_comp.sync(&mut [&mut app]);
    assert!(!koema_comp.state.is_locked());
    let who = koema_comp.state.seat.get_keyboard().unwrap().current_focus();
    koema_comp.state.poll_screen_reader(far + Duration::from_secs(60));
    assert_eq!(
        koema_comp.state.seat.get_keyboard().unwrap().current_focus(),
        who,
        "the keyboard is where the unlock put it"
    );
    koema_comp.type_key(KEY_A);
    koema_comp.sync(&mut [&mut app]);
    assert!(
        screen.client.events.keys.is_empty(),
        "nothing reached the lock screen"
    );
}

#[test]
fn keys_pressed_in_the_gap_wait_and_reach_the_same_surface_in_order_and_nobody_else() {
    let (mut koema_comp, mut other, mut app, t0) = login_screen("gap-keys");
    let far = t0 + Duration::from_secs(10);
    let (shift, c, b) = (42, 46, KEY_B);
    // Shift goes down before the gap (a lone modifier is no typing: the nudge still comes)
    koema_comp
        .state
        .key(KEY_LEFTSHIFT, KeyState::Pressed, InputTime::from_millis(1));
    koema_comp.state.poll_screen_reader(far);
    assert!(!focus(&koema_comp), "in the gap");
    // Shift+C, with Shift let go inside the gap, then B
    koema_comp
        .state
        .key(Keycode::new(c + 8), KeyState::Pressed, InputTime::from_millis(2));
    koema_comp
        .state
        .key(Keycode::new(c + 8), KeyState::Released, InputTime::from_millis(3));
    koema_comp
        .state
        .key(KEY_LEFTSHIFT, KeyState::Released, InputTime::from_millis(4));
    koema_comp.type_key(b);
    koema_comp.sync(&mut [&mut other, &mut app]);
    assert_eq!(
        app.client.events.key_log,
        [(shift, true)],
        "only what came before the gap went through, the rest is held"
    );
    assert!(other.client.events.key_log.is_empty());
    koema_comp.state.poll_screen_reader(far + Duration::from_secs(1));
    koema_comp.sync(&mut [&mut other, &mut app]);
    assert_eq!(
        app.client.events.key_log,
        [
            (shift, true),
            (c, true),
            (c, false),
            (shift, false),
            (b, true),
            (b, false)
        ],
        "to the login screen, every press and release in order"
    );
    assert!(other.client.events.key_log.is_empty(), "to no other client");
    // and a key now goes straight
    koema_comp.type_key(KEY_A);
    koema_comp.sync(&mut [&mut other, &mut app]);
    assert_eq!(app.client.events.keys, [shift, c, b, KEY_A]);
}

#[test]
fn a_window_that_took_the_keyboard_in_the_gap_keeps_it_and_the_held_keys_are_dropped() {
    let (mut koema_comp, mut other, mut app, t0) = login_screen("gap-moved");
    let far = t0 + Duration::from_secs(10);
    koema_comp.state.poll_screen_reader(far);
    assert!(!focus(&koema_comp), "in the gap");
    koema_comp.type_key(KEY_A);
    let mut third = koema_comp.open_app(200, 100);
    koema_comp.sync(&mut [&mut other, &mut app, &mut third]);
    assert!(
        third.client.events.keyboard_focus.is_some(),
        "the new window has the keyboard"
    );
    koema_comp.state.poll_screen_reader(far + Duration::from_secs(1));
    koema_comp.type_key(KEY_B);
    koema_comp.sync(&mut [&mut other, &mut app, &mut third]);
    assert!(third.client.events.keyboard_focus.is_some(), "and keeps it");
    assert!(app.client.events.keyboard_focus.is_none());
    assert!(app.client.events.keys.is_empty(), "the old screen got nothing");
    assert_eq!(third.client.events.keys, [KEY_B], "the held key went to nobody");
}

#[test]
fn a_key_that_is_held_too_long_ends_the_gap() {
    let (mut koema_comp, mut other, mut app, t0) = login_screen("gap-cap");
    koema_comp.state.poll_screen_reader(t0 + Duration::from_secs(10));
    assert!(!focus(&koema_comp), "in the gap");
    // 128 presses and releases: the cap is 256 events, one more ends the gap
    for _ in 0..128 {
        koema_comp.type_key(KEY_A);
    }
    assert!(!focus(&koema_comp), "256 events are held");
    koema_comp.state.key(
        Keycode::new(KEY_A + 8),
        KeyState::Pressed,
        InputTime::from_millis(5),
    );
    assert!(focus(&koema_comp), "the cap ended the gap");
    koema_comp.sync(&mut [&mut other, &mut app]);
    assert_eq!(
        app.client.events.key_log.len(),
        257,
        "all of them, in order, to the screen"
    );
    assert!(other.client.events.key_log.is_empty());
}

/// The login screen with the reader off, `typed` letters typed on it first.
fn chord_on_the_login_screen(name: &str, typed: bool) {
    let dir = dir(name);
    std::fs::write(dir.join("appearance.toml"), "").unwrap();
    let mut koema_comp = Headless::new();
    koema_comp.state.set_modifier(Modifier::Super);
    koema_comp.state.login_mode = true;
    koema_comp.state.login_state_dir = Some(dir);
    koema_comp.state.screen_reader = Some(reader("sleep", &["30"]));
    koema_comp.state.load_config(&self::dir(&format!("{name}-admin")));
    let mut app = koema_comp.open_app(200, 100);
    koema_comp.sync(&mut [&mut app]);
    if typed {
        koema_comp.type_key(KEY_A);
    }
    koema_comp.chord(&[KEY_LEFTMETA, KEY_LEFTALT, KEY_S]);
    koema_comp.state.poll_screen_reader(Instant::now());
    assert!(koema_comp.state.screen_reader.as_ref().unwrap().pid().is_some());
    koema_comp.state.poll_screen_reader(due());
    assert!(!focus(&koema_comp), "the login screen is nudged to be announced");
}

#[test]
fn the_chord_that_turns_the_reader_on_gets_the_login_screen_announced() {
    chord_on_the_login_screen("chord-login", false);
}

#[test]
fn the_chord_after_a_typed_letter_still_gets_the_login_screen_announced() {
    chord_on_the_login_screen("chord-typed", true);
}

#[test]
fn the_chord_that_turns_the_reader_on_gets_the_lock_screen_announced() {
    let mut koema_comp = Headless::new();
    koema_comp.state.set_modifier(Modifier::Super);
    koema_comp.state.screen_reader = Some(reader("sleep", &["30"]));
    koema_comp.state.load_config(&dir("chord-lock"));
    let _screen = koema_comp.lock_session();
    render(
        &mut koema_comp,
        &mut koema_comp::render::BackgroundEffects::default(),
        &mut software_renderer(),
    );
    koema_comp.chord(&[KEY_LEFTMETA, KEY_LEFTALT, KEY_S]);
    koema_comp.state.poll_screen_reader(Instant::now());
    assert!(koema_comp.state.screen_reader.as_ref().unwrap().pid().is_some());
    koema_comp.state.poll_screen_reader(due());
    assert!(!focus(&koema_comp), "the lock screen is nudged to be announced");
}

#[test]
fn a_lone_modifier_or_a_key_with_no_surface_is_no_typing() {
    // the Super and Alt of a shortcut went to the screen, nothing else
    let (mut koema_comp, mut other, mut app, t0) = login_screen("lone-modifier");
    koema_comp
        .state
        .key(KEY_LEFTMETA, KeyState::Pressed, InputTime::from_millis(1));
    koema_comp
        .state
        .key(KEY_LEFTALT, KeyState::Pressed, InputTime::from_millis(2));
    koema_comp
        .state
        .key(KEY_LEFTALT, KeyState::Released, InputTime::from_millis(3));
    koema_comp
        .state
        .key(KEY_LEFTMETA, KeyState::Released, InputTime::from_millis(4));
    koema_comp.sync(&mut [&mut other, &mut app]);
    koema_comp.state.nudge_screen_reader();
    koema_comp.state.poll_screen_reader(t0 + Duration::from_secs(10));
    assert!(!focus(&koema_comp), "no letter was typed: the nudge is made");

    // a key at boot, before the login window has the keyboard
    let dir = self::dir("no-focus");
    let mut koema_comp = Headless::new();
    koema_comp.state.login_mode = true;
    koema_comp.state.login_state_dir = Some(dir.clone());
    std::fs::write(
        dir.join("appearance.toml"),
        "[accessibility]\nscreen_reader = true\n",
    )
    .unwrap();
    koema_comp.state.screen_reader = Some(reader("sleep", &["30"]));
    koema_comp.state.load_config(&self::dir("no-focus-admin"));
    let t0 = Instant::now();
    koema_comp.state.poll_screen_reader(t0);
    assert!(!focus(&koema_comp));
    koema_comp.type_key(KEY_A);
    let mut app = koema_comp.open_app(200, 100);
    koema_comp.sync(&mut [&mut app]);
    assert!(focus(&koema_comp));
    koema_comp.state.nudge_screen_reader();
    koema_comp.state.poll_screen_reader(t0 + Duration::from_secs(10));
    assert!(
        !focus(&koema_comp),
        "the key had no surface to type in: the nudge is made"
    );
}

#[test]
fn the_lock_screen_gets_the_keyboard_at_once_as_production_gives_it_and_nothing_is_held() {
    let (mut koema_comp, mut screen, _dir) = locked("nudge-production", "sleep");
    let entered = screen.client.events.keyboard_entered.len();
    koema_comp.state.poll_screen_reader(due());
    assert!(!focus(&koema_comp), "left");
    // a key in the moment between, then the loop's `after_dispatch`, which gives the lock screen
    // the keyboard in the same pass
    koema_comp.type_key(KEY_A);
    koema_comp.state.after_dispatch();
    assert!(focus(&koema_comp), "entered");
    koema_comp.roundtrip(&mut screen.client);
    assert_eq!(
        screen.client.events.keyboard_entered.len(),
        entered + 1,
        "left and entered once, no gap"
    );
    assert_eq!(
        screen.client.events.key_log,
        [(KEY_A, true), (KEY_A, false)],
        "the key was not kept waiting for a gap that is not there"
    );
    // so a later key goes straight
    koema_comp.type_key(KEY_B);
    koema_comp.roundtrip(&mut screen.client);
    assert_eq!(screen.client.events.keys, [KEY_A, KEY_B]);
}

#[test]
fn a_nudge_is_not_made_after_a_key_of_the_login_screen() {
    let (mut koema_comp, mut other, mut app, t0) = login_screen("login-typed");
    koema_comp.type_key(KEY_A);
    koema_comp.sync(&mut [&mut other, &mut app]);
    assert_eq!(app.client.events.keys, [KEY_A]);
    // the reader asked again while the user types the name (not a restart, which would clear the mark)
    koema_comp.state.nudge_screen_reader();
    koema_comp.state.poll_screen_reader(t0 + Duration::from_secs(10));
    assert!(focus(&koema_comp), "no key is taken from someone who types");
}

/// Waits for a file a stand-in program writes when it is set up.
fn wait_for(file: &std::path::Path) {
    for _ in 0..1000 {
        if file.exists() {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("{} never came", file.display());
}

#[test]
fn the_unlock_in_the_gap_leaves_the_keyboard_with_nobody_when_the_session_has_no_window() {
    let (mut koema_comp, mut screen, _dir) = locked("nudge-unlock-empty", "sleep");
    let far = due();
    koema_comp.state.poll_screen_reader(far);
    assert!(!focus(&koema_comp), "in the gap");
    // the lock screen's surface lives on in its client after the unlock
    screen.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut screen.client);
    assert!(!koema_comp.state.is_locked());
    koema_comp.state.poll_screen_reader(far + Duration::from_secs(60));
    assert!(
        !focus(&koema_comp),
        "the unlock ended the nudge: the old screen does not get the keyboard"
    );
    koema_comp.type_key(KEY_A);
    koema_comp.roundtrip(&mut screen.client);
    assert!(screen.client.events.keys.is_empty());
}

#[test]
fn the_reader_is_asked_to_leave_and_killed_only_when_it_does_not() {
    let dir = dir("term");
    // leaves when asked, and says so
    let polite = dir.join("polite");
    let marker = dir.join("asked-to-leave");
    let ready = dir.join("polite-ready");
    executable_file::write_executable(
        &polite,
        format!(
            "#!/bin/sh\ntrap 'echo bye > {}; exit 0' TERM\necho > {}\nwhile :; do sleep 0.05; done\n",
            marker.display(),
            ready.display()
        ),
    );
    let mut polite = reader(polite.to_str().unwrap(), &[]);
    let t0 = Instant::now();
    polite.set_wanted(true, t0, false);
    polite.poll(t0);
    let pid = polite.pid().expect("runs");
    // the trap is set a moment after the start: the program says when
    wait_for(&ready);
    polite.set_wanted(false, t0, false);
    assert_eq!(polite.pid(), None);
    let began = Instant::now();
    let gone = || kill_process(Pid::from_raw(pid as i32).unwrap(), Signal::TERM).is_err();
    // `now` stays before the deadline: it left because it was asked, not because it was killed
    while !marker.exists() || !gone() {
        polite.poll(t0);
        assert!(began.elapsed() < Duration::from_secs(60), "it was asked to leave");
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(std::fs::read_to_string(&marker).unwrap(), "bye\n");

    // ignores it: still there before the second is over, killed after, and the call never blocks
    let stubborn = dir.join("stubborn");
    executable_file::write_executable(
        &stubborn,
        format!(
            "#!/bin/sh\ntrap '' TERM\necho > {}\nwhile :; do sleep 0.05; done\n",
            dir.join("stubborn-ready").display()
        ),
    );
    let mut stubborn = reader(stubborn.to_str().unwrap(), &[]);
    stubborn.set_wanted(true, t0, false);
    stubborn.poll(t0);
    let pid = stubborn.pid().expect("runs");
    wait_for(&dir.join("stubborn-ready"));
    stubborn.set_wanted(false, t0, false);
    let alive = || kill_process(Pid::from_raw(pid as i32).unwrap(), Signal::CONT).is_ok();
    // the call did not wait for it (it would have killed it at the end of the second): time is
    // passed in, not measured
    assert!(alive(), "the loop is not held");
    stubborn.poll(t0 + Duration::from_millis(500));
    assert!(alive(), "given its second to leave");
    stubborn.poll(t0 + Duration::from_millis(1100));
    for _ in 0..200 {
        stubborn.poll(t0 + Duration::from_millis(1100));
        if !alive() {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(!alive(), "killed after it");
}

#[test]
fn a_reader_that_is_dropped_leaves_nothing_running() {
    let t0 = Instant::now();
    let mut dropped = reader("sleep", &["30"]);
    dropped.set_wanted(true, t0, false);
    dropped.poll(t0);
    let pid = dropped.pid().unwrap();
    drop(dropped);
    assert!(kill_process(Pid::from_raw(pid as i32).unwrap(), Signal::TERM).is_err());
}

#[test]
fn a_session_does_not_touch_the_login_screen_until_its_user_changes_an_option() {
    let session = dir("mirror-start");
    let login = dir("mirror-start-login");
    let told = "[accessibility]\ntext_scale = 1.0\nhigh_contrast = false\nreduce_motion = false\nscreen_reader = true\n";
    std::fs::write(login.join("appearance.toml"), told).unwrap();
    let mut koema_comp = Headless::new();
    koema_comp.state.login_state_dir = Some(login.clone());
    // no file of the user: the defaults, which would silence the login screen
    koema_comp.state.load_config(&session);
    assert_eq!(
        std::fs::read_to_string(login.join("appearance.toml")).unwrap(),
        told
    );
    // a file with options already at the start (another session, not a change)
    let mut koema_comp = Headless::new();
    koema_comp.state.login_state_dir = Some(login.clone());
    std::fs::write(
        session.join("appearance.toml"),
        "[accessibility]\ntext_scale = 1.5\n",
    )
    .unwrap();
    koema_comp.state.load_config(&session);
    assert_eq!(
        std::fs::read_to_string(login.join("appearance.toml")).unwrap(),
        told,
        "a file the session found is not a change"
    );
    // the same again: nothing changed
    koema_comp.state.load_config(&session);
    assert_eq!(
        std::fs::read_to_string(login.join("appearance.toml")).unwrap(),
        told
    );

    // a change while it runs
    std::fs::write(
        session.join("appearance.toml"),
        "[accessibility]\ntext_scale = 1.25\n",
    )
    .unwrap();
    koema_comp.state.load_config(&session);
    let after = koema_config::appearance::Accessibility::for_login(&login);
    assert_eq!(after.text_scale, 1.25);
    assert!(!after.screen_reader, "the user's choice, written whole");
}

#[test]
fn on_the_login_screen_only_the_four_options_of_the_shared_file_count_and_the_administrators_file_stays() {
    let state = dir("login-four");
    let admin = dir("login-four-admin");
    std::fs::write(
        state.join("appearance.toml"),
        "color_scheme = \"light\"\n[wallpaper]\nimage = \"/etc/shadow\"\nmode = \"x\"\n\
         [accessibility]\nscreen_reader = true\nhigh_contrast = true\ntext_scale = 9.0\nother = 1\n",
    )
    .unwrap();
    // what an administrator could always put in the greeter user's configuration folder
    std::fs::write(admin.join("koema-comp.toml"), "[keyboard]\nnumlock = true\n").unwrap();
    let mut koema_comp = Headless::new();
    koema_comp.state.login_mode = true;
    koema_comp.state.login_state_dir = Some(state);
    koema_comp.state.screen_reader = Some(reader("sleep", &["30"]));
    koema_comp.state.load_config(&admin);
    assert!(koema_comp.state.screen_reader.as_ref().unwrap().wanted());
    koema_comp.state.lock_numlock_as_configured();
    assert!(
        koema_comp
            .state
            .seat
            .get_keyboard()
            .unwrap()
            .modifier_state()
            .num_lock,
        "the administrator's koema-comp.toml still counts"
    );
}

/// The reader has the keyboard away from a window that just opened as the session is locked: the
/// keys from before the lock are the window's, those after it are not, though the lock screen
/// has shown nothing yet.
fn key_after_the_lock(monitors_off: bool) {
    const BEFORE: u32 = 30;
    const AFTER: u32 = 48;
    let dir = dir(&format!("nudge-window-lock-{monitors_off}"));
    let on = "[accessibility]\nscreen_reader = true\n";
    std::fs::write(dir.join("appearance.toml"), on).unwrap();
    let mut koema_comp = Headless::new();
    koema_comp.state.screen_reader = Some(reader("sleep", &["30"]));
    koema_comp.state.load_config(&dir);
    koema_comp.state.poll_screen_reader(Instant::now());
    let mut app = koema_comp.open_app(200, 100);
    assert!(focus(&koema_comp));
    koema_comp.state.poll_screen_reader(due());
    assert!(!focus(&koema_comp), "away for the reader to hear of the window");
    koema_comp.type_key(BEFORE);

    if monitors_off {
        koema_comp.state.power_off_monitors().unwrap();
    }
    let mut screen = koema_comp.ask_for_lock();
    assert!(koema_comp.state.is_locked());
    koema_comp.type_key(AFTER);
    koema_comp
        .state
        .poll_screen_reader(due() + Duration::from_secs(60));
    koema_comp.type_key(AFTER);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(app.client.events.keys, [BEFORE], "monitors off: {monitors_off}");
    assert_eq!(koema_comp.state.focused_window(), None);

    koema_comp.show_lock_surface(&mut screen);
    render(
        &mut koema_comp,
        &mut koema_comp::render::BackgroundEffects::default(),
        &mut software_renderer(),
    );
    screen.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut screen.client);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(app.client.events.keyboard_focus.as_ref(), Some(&app.surface));
    assert_eq!(app.client.events.keys, [BEFORE]);
}

#[test]
fn a_key_after_the_lock_never_reaches_the_window_the_reader_took_the_keyboard_from() {
    key_after_the_lock(false);
}

/// The lock is confirmed at once, with no frame to wait for, and that asks for a nudge itself.
#[test]
fn nor_does_it_as_the_lock_is_confirmed_with_the_monitors_off() {
    key_after_the_lock(true);
}

/// A session whose reader runs, with an app's window for each of `count`; the keyboard is away from
/// the last one, for the reader to hear of it.
fn away_from_a_new_window(name: &str, count: usize) -> (Headless, Vec<App>) {
    let dir = dir(name);
    let on = "[accessibility]\nscreen_reader = true\n";
    std::fs::write(dir.join("appearance.toml"), on).unwrap();
    let mut koema_comp = Headless::new();
    koema_comp.state.screen_reader = Some(reader("sleep", &["30"]));
    koema_comp.state.load_config(&dir);
    koema_comp.state.poll_screen_reader(Instant::now());
    let apps = (0..count).map(|_| koema_comp.open_app(200, 100)).collect();
    assert!(focus(&koema_comp));
    koema_comp.state.key(SHIFT, KeyState::Pressed, time());
    koema_comp.state.poll_screen_reader(due());
    assert!(!focus(&koema_comp), "away for the reader to hear of the window");
    (koema_comp, apps)
}

/// The window the keyboard was taken from closes in the gap: the next one has the keyboard at once,
/// with the modifiers as they are, and gets none of the keys typed to the one that closed.
#[test]
fn a_window_that_closes_in_the_gap_leaves_the_keyboard_to_the_next_one() {
    let (mut koema_comp, mut apps) = away_from_a_new_window("gap-close", 2);
    koema_comp.type_key(KEY_A);
    koema_comp.state.key(SHIFT, KeyState::Released, time());
    drop(apps.pop());
    koema_comp.sync(&mut [&mut apps[0]]);
    assert_eq!(
        apps[0].client.events.keyboard_focus.as_ref(),
        Some(&apps[0].surface)
    );
    apps[0].client.events.keys.clear();
    koema_comp.type_key(KEY_B);
    koema_comp
        .state
        .poll_screen_reader(due() + Duration::from_secs(60));
    koema_comp.sync(&mut [&mut apps[0]]);
    assert_eq!(apps[0].client.events.keys, [KEY_B]);
    assert_eq!(apps[0].client.events.modifiers_held, 0, "Shift is up");
}

/// The same while a program that is starting, as another test's stand-in reader, still holds a copy
/// of the closed window's socket.
#[test]
fn a_dropped_client_is_gone_at_once_whoever_holds_its_socket() {
    let (mut koema_comp, mut apps) = away_from_a_new_window("gap-close-held", 2);
    let _copy = apps[1].client.socket.0.try_clone().unwrap();
    drop(apps.pop());
    koema_comp.sync(&mut [&mut apps[0]]);
    assert_eq!(koema_comp.stacking().len(), 1);
    assert_eq!(
        apps[0].client.events.keyboard_focus.as_ref(),
        Some(&apps[0].surface)
    );
}

/// Only a guard: a window that opens takes the keyboard whatever the gap did.
#[test]
fn with_no_other_window_the_next_to_open_has_the_keyboard() {
    let (mut koema_comp, mut apps) = away_from_a_new_window("gap-close-alone", 1);
    koema_comp.state.key(SHIFT, KeyState::Released, time());
    drop(apps.pop());
    koema_comp.dispatch();
    assert!(koema_comp.stacking().is_empty(), "it closed");
    assert!(!focus(&koema_comp));
    let mut next = koema_comp.open_app(200, 100);
    koema_comp.type_key(KEY_B);
    koema_comp.sync(&mut [&mut next]);
    assert_eq!(next.client.events.keys, [KEY_B]);
}

/// Asks Koema Comp what `koemactl` asks: no key is typed, for one typed in the gap waits.
fn command(koema_comp: &mut Headless, name: &str) {
    let request = format!(r#"{{"command":"{name}"}}"#);
    let answer = koema_comp::query::answer(&mut koema_comp.state, request.as_bytes());
    let answer = String::from_utf8(answer).unwrap();
    assert!(!answer.contains("error"), "{answer}");
}

/// The keys typed from now on are `apps[index]`'s alone, in the gap if there is one still and after
/// it, and Shift, let go in the gap, is up.
fn the_keys_go_to(koema_comp: &mut Headless, apps: &mut [App], index: usize) {
    koema_comp.state.key(SHIFT, KeyState::Released, time());
    koema_comp.sync(&mut apps.iter_mut().collect::<Vec<_>>());
    for app in &mut *apps {
        app.client.events.keys.clear();
    }
    koema_comp.type_key(KEY_B);
    koema_comp
        .state
        .poll_screen_reader(due() + Duration::from_secs(60));
    koema_comp.type_key(KEY_S.raw() - 8);
    koema_comp.sync(&mut apps.iter_mut().collect::<Vec<_>>());
    for (i, app) in apps.iter().enumerate() {
        let keys: &[u32] = if i == index {
            &[KEY_B, KEY_S.raw() - 8]
        } else {
            &[]
        };
        assert_eq!(app.client.events.keys, keys, "window {i}");
    }
    assert_eq!(apps[index].client.events.modifiers_held, 0, "Shift is up");
}

/// Minimises the window in front, as its app or the taskbar asks.
fn minimise(koema_comp: &mut Headless) {
    let window = koema_comp.state.space.elements().last().unwrap().clone();
    koema_comp.state.minimize_window(&window);
}

#[test]
fn a_window_minimised_in_the_gap_leaves_the_keyboard_to_the_next_one() {
    let (mut koema_comp, mut apps) = away_from_a_new_window("gap-minimise", 2);
    koema_comp.type_key(KEY_A);
    minimise(&mut koema_comp);
    assert!(focus(&koema_comp), "at once");
    the_keys_go_to(&mut koema_comp, &mut apps, 0);
}

/// An app alone could have what is typed go to a window nobody sees: it opens one, is told that the
/// keyboard left it, and asks for it to be minimised.
#[test]
fn an_app_that_minimises_its_own_window_in_the_gap_gets_none_of_the_keys() {
    for others in [0, 1] {
        let name = format!("gap-minimises-itself-{others}");
        let (mut koema_comp, mut apps) = away_from_a_new_window(&name, others + 1);
        koema_comp.sync(&mut [&mut apps[others]]);
        assert!(apps[others].client.events.keyboard_focus.is_none(), "it is told");
        koema_comp.type_key(KEY_A);
        apps[others].toplevel.set_minimized();
        koema_comp.sync(&mut [&mut apps[others]]);
        apps[others].client.events.keys.clear();
        koema_comp.type_key(KEY_B);
        koema_comp
            .state
            .poll_screen_reader(due() + Duration::from_secs(60));
        koema_comp.type_key(KEY_A);
        koema_comp.sync(&mut [&mut apps[others]]);
        assert!(
            apps[others].client.events.keys.is_empty(),
            "beside {others}: {:?}",
            apps[others].client.events.keys
        );
        assert_eq!(
            focus(&koema_comp),
            others == 1,
            "the other window's, if there is one"
        );
    }
}

/// Nobody is left to have the keyboard: not the minimised window either.
#[test]
fn the_only_window_minimised_in_the_gap_does_not_get_the_keyboard_back() {
    let (mut koema_comp, mut apps) = away_from_a_new_window("gap-minimise-alone", 1);
    koema_comp.type_key(KEY_A);
    minimise(&mut koema_comp);
    koema_comp
        .state
        .poll_screen_reader(due() + Duration::from_secs(60));
    koema_comp.type_key(KEY_B);
    koema_comp.sync(&mut [&mut apps[0]]);
    assert!(!focus(&koema_comp));
    let keys = &apps[0].client.events.keys;
    assert!(!keys.contains(&KEY_A) && !keys.contains(&KEY_B), "{keys:?}");
}

#[test]
fn the_workspace_shown_in_the_gap_has_the_keyboard_for_its_own_window() {
    let (mut koema_comp, mut apps) = away_from_a_new_window("gap-workspace", 1);
    koema_comp
        .state
        .poll_screen_reader(due() + Duration::from_secs(60));
    command(&mut koema_comp, "new-workspace");
    apps.push(koema_comp.open_app(200, 100));
    koema_comp.state.poll_screen_reader(due());
    assert!(!focus(&koema_comp), "away for the reader to hear of the window");
    command(&mut koema_comp, "previous-workspace");
    assert!(focus(&koema_comp), "at once");
    the_keys_go_to(&mut koema_comp, &mut apps, 0);
    command(&mut koema_comp, "next-workspace");
    the_keys_go_to(&mut koema_comp, &mut apps, 1);
}

/// An empty one is shown: nobody has the keyboard, and the window is given it as its own comes back.
#[test]
fn an_empty_workspace_shown_in_the_gap_leaves_the_keyboard_with_nobody() {
    let (mut koema_comp, mut apps) = away_from_a_new_window("gap-workspace-empty", 1);
    command(&mut koema_comp, "new-workspace");
    koema_comp
        .state
        .poll_screen_reader(due() + Duration::from_secs(60));
    assert!(!focus(&koema_comp));
    command(&mut koema_comp, "previous-workspace");
    the_keys_go_to(&mut koema_comp, &mut apps, 0);
}

#[test]
fn a_window_sent_to_another_monitor_in_the_gap_keeps_the_keyboard() {
    let (mut koema_comp, mut apps) = away_from_a_new_window("gap-monitor", 2);
    koema_comp.add_output((1280, 720));
    command(&mut koema_comp, "window-to-right-monitor");
    the_keys_go_to(&mut koema_comp, &mut apps, 1);
}

/// The window's own monitor goes, or the other one: as with no gap.
#[test]
fn a_monitor_unplugged_in_the_gap_leaves_the_keyboard_where_it_would_with_no_gap() {
    for own in [false, true] {
        for gap in [false, true] {
            let name = format!("gap-unplugged-{own}-{gap}");
            let (mut koema_comp, mut apps) = away_from_a_new_window(&name, 1);
            let late = due() + Duration::from_secs(60);
            koema_comp.state.poll_screen_reader(late);
            let other = koema_comp.add_output((1280, 720));
            apps.push(koema_comp.open_app(200, 100));
            if own {
                command(&mut koema_comp, "window-to-right-monitor");
            }
            koema_comp.state.poll_screen_reader(due());
            assert!(!focus(&koema_comp), "away for the reader to hear of the window");
            if !gap {
                koema_comp.state.poll_screen_reader(late);
            }
            koema_comp.state.remove_output(&other);
            assert!(focus(&koema_comp), "at once, own: {own}, gap: {gap}");
            the_keys_go_to(&mut koema_comp, &mut apps, usize::from(!own));
        }
    }
}

/// A Painel that takes the keyboard in the gap, and closes after it, gives it back to the window,
/// or, if that one closed behind it, to the next.
#[test]
fn a_panel_opened_in_the_gap_gives_the_keyboard_back_to_the_window() {
    for closes in [false, true] {
        let name = format!("gap-panel-{closes}");
        let (mut koema_comp, mut apps) = away_from_a_new_window(&name, 2);
        let mut shell = koema_comp.connect_shell();
        let panel = open_panel(
            &mut koema_comp,
            &mut shell,
            Layer::Overlay,
            KeyboardInteractivity::OnDemand,
        );
        assert!(focus(&koema_comp));
        if closes {
            drop(apps.pop());
            koema_comp.sync(&mut [&mut apps[0]]);
        }
        koema_comp
            .state
            .poll_screen_reader(due() + Duration::from_secs(60));
        panel.layer.destroy();
        panel.surface.destroy();
        koema_comp.roundtrip(&mut shell);
        the_keys_go_to(&mut koema_comp, &mut apps, usize::from(!closes));
    }
}

/// The window that asks a password has the keyboard to itself: one that shows in the gap takes it at
/// once, and no window that opens meanwhile makes a gap in it.
#[test]
fn a_password_window_has_no_gap() {
    let (mut koema_comp, mut apps) = away_from_a_new_window("gap-password", 1);
    let mut shell = koema_comp.connect_shell();
    let exclusive = KeyboardInteractivity::Exclusive;
    let prompt = open_panel(&mut koema_comp, &mut shell, Layer::Overlay, exclusive);
    assert!(focus(&koema_comp));
    apps.push(koema_comp.open_app(200, 100));
    for wait in [0, 60] {
        koema_comp.state.poll_screen_reader(due() + Duration::from_secs(wait));
        assert!(focus(&koema_comp));
        assert!(koema_comp.state.focused_window().is_none(), "still the password window's");
    }
    prompt.layer.destroy();
    prompt.surface.destroy();
    koema_comp.roundtrip(&mut shell);
    the_keys_go_to(&mut koema_comp, &mut apps, 1);
}

/// A click on the empty desktop in the gap takes the keyboard from everybody, and it stays so.
#[test]
fn a_click_on_the_desktop_in_the_gap_leaves_the_keyboard_with_nobody() {
    let (mut koema_comp, _apps) = away_from_a_new_window("gap-desktop", 2);
    koema_comp.click(5.0, 715.0);
    koema_comp
        .state
        .poll_screen_reader(due() + Duration::from_secs(60));
    assert!(!focus(&koema_comp));
}

/// The windows of the layout draw the sizes it asks them, and the one that waits for them shows.
fn layout_shows(koema_comp: &mut Headless, apps: &mut [App]) {
    for app in apps {
        let heard = app.client.events.xdg_configures.len();
        koema_comp.roundtrip(&mut app.client);
        if app.client.events.xdg_configures.len() > heard {
            koema_comp.redraw_at_configured_size(app);
        }
    }
}

/// In a layout the window that leaves in the gap, closed or minimised, is followed by the one that
/// takes its place, not by the one used last.
#[test]
fn in_a_layout_the_window_that_takes_the_place_of_the_one_that_left_has_the_keyboard() {
    for closes in [true, false] {
        for gap in [false, true] {
            let name = format!("gap-place-{closes}-{gap}");
            let (mut koema_comp, mut apps) = away_from_a_new_window(&name, 1);
            let late = due() + Duration::from_secs(60);
            koema_comp.state.poll_screen_reader(late);
            command(&mut koema_comp, "toggle-tiling");
            apps.push(koema_comp.open_app(200, 100));
            layout_shows(&mut koema_comp, &mut apps);
            command(&mut koema_comp, "focus-left");
            // after the first, which has the keyboard, and before the second
            apps.push(koema_comp.open_app(200, 100));
            layout_shows(&mut koema_comp, &mut apps);
            koema_comp.state.poll_screen_reader(due());
            assert!(!focus(&koema_comp), "away for the reader to hear of the window");
            if !gap {
                koema_comp.state.poll_screen_reader(late);
            }
            if closes {
                drop(apps.pop());
            } else {
                apps[2].toplevel.set_minimized();
            }
            koema_comp.sync(&mut apps.iter_mut().collect::<Vec<_>>());
            assert!(focus(&koema_comp), "at once, closes: {closes}, gap: {gap}");
            the_keys_go_to(&mut koema_comp, &mut apps, 1);
        }
    }
}

/// Another, hidden, is removed in the gap: the one shown is hidden and shown again.
#[test]
fn a_hidden_workspace_removed_in_the_gap_leaves_the_keyboard_where_it_was() {
    let (mut koema_comp, mut apps) = away_from_a_new_window("gap-workspace-removed", 1);
    koema_comp
        .state
        .poll_screen_reader(due() + Duration::from_secs(60));
    command(&mut koema_comp, "new-workspace");
    let answer = koema_comp::query::answer(&mut koema_comp.state, br#"{"query":"workspaces"}"#);
    let answer: serde_json::Value = serde_json::from_slice(&answer).unwrap();
    let hidden = &answer["ok"][1]["id"];
    command(&mut koema_comp, "previous-workspace");
    apps.push(koema_comp.open_app(200, 100));
    koema_comp.state.poll_screen_reader(due());
    assert!(!focus(&koema_comp), "away for the reader to hear of the window");
    let request = format!(r#"{{"command":"remove-workspace","workspace":{hidden}}}"#);
    let answer = koema_comp::query::answer(&mut koema_comp.state, request.as_bytes());
    assert!(!String::from_utf8(answer).unwrap().contains("error"));
    assert!(focus(&koema_comp), "at once");
    the_keys_go_to(&mut koema_comp, &mut apps, 1);
}

/// In a layout a window that opens in the gap goes after the one the keyboard was taken from.
#[test]
fn a_window_that_opens_in_the_gap_is_tiled_as_with_no_gap() {
    let places = |gap: bool| {
        let (mut koema_comp, mut apps) = away_from_a_new_window(&format!("gap-tiled-{gap}"), 1);
        let late = due() + Duration::from_secs(60);
        koema_comp.state.poll_screen_reader(late);
        command(&mut koema_comp, "toggle-tiling");
        apps.push(koema_comp.open_app(200, 100));
        layout_shows(&mut koema_comp, &mut apps);
        command(&mut koema_comp, "focus-left");
        apps.push(koema_comp.open_app(200, 100));
        layout_shows(&mut koema_comp, &mut apps);
        koema_comp.state.poll_screen_reader(due());
        assert!(!focus(&koema_comp), "away for the reader to hear of the window");
        if !gap {
            koema_comp.state.poll_screen_reader(late);
        }
        apps.push(koema_comp.open_app(200, 100));
        koema_comp.sync(&mut apps.iter_mut().collect::<Vec<_>>());
        let windows = koema_comp.state.space.elements();
        let mut places: Vec<_> = windows.map(|w| (w.number(), w.tile().unwrap())).collect();
        places.sort_by_key(|(number, _)| *number);
        places.into_iter().map(|(_, place)| place).collect::<Vec<_>>()
    };
    let with_none = places(false);
    assert_eq!(with_none.len(), 4);
    assert_eq!(places(true), with_none);
}

/// With `focus_follows_mouse` the pointer takes no focus from a window with a menu open; in the gap
/// neither.
#[test]
fn the_pointer_that_leaves_in_the_gap_a_window_with_a_menu_open_takes_no_focus() {
    let (mut koema_comp, mut apps) = away_from_a_new_window("gap-hover", 1);
    let late = due() + Duration::from_secs(60);
    koema_comp.state.poll_screen_reader(late);
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("screen-reader-gap-hover");
    let text = "[tiling]\nfocus_follows_mouse = true\n";
    std::fs::write(dir.join("koema-comp.toml"), text).unwrap();
    koema_comp.state.load_config(&dir);
    command(&mut koema_comp, "toggle-tiling");
    apps.push(koema_comp.open_app(200, 100));
    // drawn at the size of its place, both are then shown in theirs
    koema_comp.sync(&mut [&mut apps[0]]);
    koema_comp.redraw(&mut apps[0], 620, 660);
    let mut middles: Vec<_> = koema_comp
        .state
        .space
        .elements()
        .map(|w| (w.number(), w.tile().unwrap().to_f64()))
        .collect();
    middles.sort_by_key(|(number, _)| *number);
    let point_at = |koema_comp: &mut Headless, index: usize| {
        let tile = middles[index].1;
        let middle = tile.loc + tile.size.downscale(2.0).to_point();
        koema_comp.state.pointer_moved_by_user(middle, time());
    };
    point_at(&mut koema_comp, 1);

    let app = &mut apps[1];
    let compositor: wl_compositor::WlCompositor = app.client.bind(6);
    let wm_base: xdg_wm_base::XdgWmBase = app.client.bind(6);
    let positioner = wm_base.create_positioner(&app.client.qh, ());
    positioner.set_size(100, 50);
    positioner.set_anchor_rect(0, 0, 1, 1);
    let surface = compositor.create_surface(&app.client.qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &app.client.qh, ());
    let _menu = xdg_surface.get_popup(Some(&app.xdg_surface), &positioner, &app.client.qh, ());
    surface.commit();
    koema_comp.roundtrip(&mut app.client);

    koema_comp.state.poll_screen_reader(due());
    assert!(!focus(&koema_comp), "away for the reader to hear of the window");
    point_at(&mut koema_comp, 0);
    the_keys_go_to(&mut koema_comp, &mut apps, 1);
}

/// Before any key or the timer: a click would count as one with Shift.
#[test]
fn a_modifier_let_go_in_the_gap_is_up_at_once_for_the_next_window() {
    let (mut koema_comp, mut apps) = away_from_a_new_window("gap-modifier", 2);
    koema_comp.state.key(SHIFT, KeyState::Released, time());
    minimise(&mut koema_comp);
    let [next, hidden] = &mut apps[..] else {
        unreachable!()
    };
    koema_comp.sync(&mut [next, hidden]);
    assert!(next.client.events.keyboard_focus.is_some());
    assert_eq!(next.client.events.modifiers_held, 0);
}

/// Each way a window leaves the sight or the front in Tiling: who has the keyboard afterwards is
/// who would have it with no gap.
#[test]
fn whatever_is_asked_in_the_gap_the_keyboard_goes_where_it_would_with_no_gap() {
    let who = |asked: &str, gap: bool| {
        let (mut koema_comp, mut apps) = away_from_a_new_window(&format!("gap-{asked}-{gap}"), 1);
        let late = due() + Duration::from_secs(60);
        koema_comp.state.poll_screen_reader(late);
        command(&mut koema_comp, "new-workspace");
        command(&mut koema_comp, "previous-workspace");
        command(&mut koema_comp, "toggle-tiling");
        apps.push(koema_comp.open_app(200, 100));
        layout_shows(&mut koema_comp, &mut apps);
        command(&mut koema_comp, "focus-left");
        apps.push(koema_comp.open_app(200, 100));
        layout_shows(&mut koema_comp, &mut apps);
        koema_comp.state.poll_screen_reader(due());
        assert!(!focus(&koema_comp), "away for the reader to hear of the window");
        if !gap {
            koema_comp.state.poll_screen_reader(late);
        }
        match asked {
            "fullscreen" => apps[2].toplevel.set_fullscreen(None),
            "another-fullscreen" => apps[0].toplevel.set_fullscreen(None),
            asked => command(&mut koema_comp, asked),
        }
        koema_comp.sync(&mut apps.iter_mut().collect::<Vec<_>>());
        koema_comp.state.poll_screen_reader(late);
        apps.iter_mut().for_each(|app| app.client.events.keys.clear());
        koema_comp.type_key(KEY_B);
        koema_comp.sync(&mut apps.iter_mut().collect::<Vec<_>>());
        let keys = apps.iter().map(|app| app.client.events.keys.clone());
        (
            keys.collect::<Vec<_>>(),
            koema_comp.state.focused_window().is_some(),
        )
    };
    for asked in [
        "send-window-to-next-workspace",
        "move-window-to-next-workspace",
        "stack-left",
        "stack-right",
        "stack-all",
        "toggle-monocle",
        "focus-right",
        "toggle-floating",
        "fullscreen",
        "another-fullscreen",
    ] {
        assert_eq!(who(asked, true), who(asked, false), "{asked}");
    }
}

/// Locked in the gap, whatever else happened in it, the lock surface has the keyboard, and the
/// unlock gives it to the window that is on screen.
#[test]
fn the_lock_screen_has_the_keyboard_when_the_lock_comes_in_the_gap() {
    for minimised in [false, true] {
        let name = format!("gap-lock-{minimised}");
        let (mut koema_comp, mut apps) = away_from_a_new_window(&name, 2);
        if minimised {
            minimise(&mut koema_comp);
        }
        let mut screen = koema_comp.lock_session();
        render(
            &mut koema_comp,
            &mut koema_comp::render::BackgroundEffects::default(),
            &mut software_renderer(),
        );
        koema_comp.state.key(SHIFT, KeyState::Released, time());
        for app in &mut apps {
            koema_comp.sync(&mut [app]);
            app.client.events.keys.clear();
        }
        screen.client.events.keys.clear();
        koema_comp.type_key(KEY_A);
        koema_comp.state.poll_screen_reader(due());
        koema_comp
            .state
            .poll_screen_reader(due() + Duration::from_secs(60));
        koema_comp.type_key(KEY_A);
        koema_comp.roundtrip(&mut screen.client);
        assert_eq!(screen.client.events.keys, [KEY_A, KEY_A]);
        for app in &mut apps {
            koema_comp.sync(&mut [app]);
            assert!(app.client.events.keys.is_empty(), "minimised: {minimised}");
        }
        screen.lock.unlock_and_destroy();
        koema_comp.roundtrip(&mut screen.client);
        the_keys_go_to(&mut koema_comp, &mut apps, usize::from(!minimised));
    }
}

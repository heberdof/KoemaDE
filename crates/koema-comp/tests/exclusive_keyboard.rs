//! A layer surface that asks for the keyboard to itself, as the window that asks an
//! administrator's password does, keeps it while it is on screen: a window that comes up while the
//! password is typed gets none of it.

mod common;

use common::*;
use koema_protocol::client::koema_shell_v1::KoemaShellV1;
use smithay::{backend::input::KeyState, input::keyboard::Keycode};
use wayland_client::protocol::wl_seat;
use wayland_protocols::xdg::{
    activation::v1::client::xdg_activation_v1, shell::client::xdg_toplevel::State as Told,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1;
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::Layer, zwlr_layer_surface_v1::KeyboardInteractivity,
};

fn key(evdev_code: u32) -> Keycode {
    Keycode::new(evdev_code + 8)
}

/// The Koema Shell, connected with a keyboard and a pointer.
fn connect_shell(koema_comp: &mut Headless) -> (TestClient, wl_seat::WlSeat) {
    let shell = koema_comp.connect_shell();
    let seat: wl_seat::WlSeat = shell.bind(9);
    seat.get_keyboard(&shell.qh, ());
    seat.get_pointer(&shell.qh, ());
    (shell, seat)
}

/// The window that asks the password: on the Overlay layer, the keyboard to itself.
fn open_prompt(koema_comp: &mut Headless, shell: &mut TestClient) -> Bar {
    open_panel(
        koema_comp,
        shell,
        Layer::Overlay,
        KeyboardInteractivity::Exclusive,
    )
}

fn close(koema_comp: &mut Headless, shell: &mut TestClient, bar: &Bar) {
    bar.layer.destroy();
    bar.surface.destroy();
    koema_comp.roundtrip(shell);
}

/// The time a prompt gone after the monitors changed is waited for is over.
fn it_is_not_made_again(koema_comp: &mut Headless) {
    use koema_comp::animation::{Clock, monotonic_now};
    koema_comp.state.clock = Clock::Fixed(monotonic_now() + std::time::Duration::from_secs(5));
    koema_comp.state.after_dispatch();
    koema_comp.state.clock = Clock::Off;
}

/// Who got the next key: "shell", the index of one of `apps`, or nobody.
fn next_key_goes_to(koema_comp: &mut Headless, shell: &mut TestClient, apps: &mut [&mut App]) -> String {
    koema_comp.roundtrip(shell);
    koema_comp.sync(apps);
    shell.events.keys.clear();
    apps.iter_mut().for_each(|app| app.client.events.keys.clear());
    koema_comp.type_key(KEY_A);
    koema_comp.roundtrip(shell);
    koema_comp.sync(apps);
    let mut got = Vec::new();
    if !shell.events.keys.is_empty() {
        got.push("shell".to_string());
    }
    got.extend(
        (0..apps.len())
            .filter(|i| !apps[*i].client.events.keys.is_empty())
            .map(|i| i.to_string()),
    );
    got.join(" and ")
}

/// `app` asks for its window to be brought to the user with a token `shell` asked for.
fn activate(koema_comp: &mut Headless, shell: &mut TestClient, app: &mut App) {
    let token = token(koema_comp, shell);
    activate_with(koema_comp, app, token);
}

fn token(koema_comp: &mut Headless, client: &mut TestClient) -> String {
    let activation: xdg_activation_v1::XdgActivationV1 = client.bind(1);
    activation.get_activation_token(&client.qh, ()).commit();
    koema_comp.roundtrip(client);
    client.events.activation_token.take().expect("a token")
}

fn activate_with(koema_comp: &mut Headless, app: &mut App, token: String) {
    let activation: xdg_activation_v1::XdgActivationV1 = app.client.bind(1);
    activation.activate(token, &app.surface);
    koema_comp.roundtrip(&mut app.client);
}

#[test]
fn a_window_that_opens_waits_for_the_password_window_to_go() {
    let mut koema_comp = Headless::new();
    let mut before = koema_comp.open_app(200, 100);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let prompt = open_prompt(&mut koema_comp, &mut shell);
    assert_eq!(
        next_key_goes_to(&mut koema_comp, &mut shell, &mut [&mut before]),
        "shell"
    );

    let mut opens = koema_comp.open_app(400, 300);
    let apps = &mut [&mut before, &mut opens];
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "shell");
    close(&mut koema_comp, &mut shell, &prompt);
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "1");
}

#[test]
fn a_window_drawn_again_waits_too() {
    let mut koema_comp = Headless::new();
    let mut before = koema_comp.open_app(200, 100);
    let mut hides = koema_comp.open_app(400, 300);
    hides.surface.attach(None, 0, 0);
    hides.surface.commit();
    koema_comp.sync(&mut [&mut hides]);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let prompt = open_prompt(&mut koema_comp, &mut shell);

    hides.surface.commit();
    koema_comp.sync(&mut [&mut hides]);
    koema_comp.redraw(&mut hides, 400, 300);
    let apps = &mut [&mut before, &mut hides];
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "shell");
    close(&mut koema_comp, &mut shell, &prompt);
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "1");
}

#[test]
fn a_window_brought_to_the_user_waits_too() {
    let mut koema_comp = Headless::new();
    let mut asks = koema_comp.open_app(200, 100);
    let mut front = koema_comp.open_app(400, 300);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let prompt = open_prompt(&mut koema_comp, &mut shell);

    activate(&mut koema_comp, &mut shell, &mut asks);
    let apps = &mut [&mut asks, &mut front];
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "shell");
    close(&mut koema_comp, &mut shell, &prompt);
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "0");
}

/// With a token of its own an app only brings back a window it had minimised, which does not take
/// the keyboard either.
#[test]
fn a_minimised_window_its_app_brings_back_waits_too() {
    let mut koema_comp = Headless::new();
    let mut before = koema_comp.open_app(200, 100);
    let mut hides = koema_comp.open_app(400, 300);
    hides.toplevel.set_minimized();
    koema_comp.sync(&mut [&mut hides]);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let _prompt = open_prompt(&mut koema_comp, &mut shell);
    let own = token(&mut koema_comp, &mut hides.client);
    activate_with(&mut koema_comp, &mut hides, own);
    assert_eq!(koema_comp.state.space.elements().count(), 2, "it is back");
    let apps = &mut [&mut before, &mut hides];
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "shell");
}

/// A window a rule sends to another Área as it opens leaves the wait to the one that had the
/// keyboard before, which looks active meanwhile.
#[test]
fn a_window_a_rule_sends_away_does_not_wait() {
    let mut koema_comp = Headless::new();
    let rule = "[[tiling.rules]]\napp_id = \"mail\"\nworkspace = 2\n";
    koema_comp.configure("exclusive-keyboard-rule", rule);
    for command in ["new-workspace", "previous-workspace"] {
        let request = format!(r#"{{"command":"{command}"}}"#);
        koema_comp::query::answer(&mut koema_comp.state, request.as_bytes());
    }
    let mut before = koema_comp.open_app(200, 100);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let prompt = open_prompt(&mut koema_comp, &mut shell);
    let mut mail = koema_comp.open_app_with(300, 200, |_, toplevel| toplevel.set_app_id("mail".into()));
    assert_eq!(koema_comp.state.space.elements().count(), 1, "on the other Área");
    koema_comp.sync(&mut [&mut before]);
    let active = Told::Activated as u32;
    assert!(
        before.client.events.toplevel_states.contains(&active),
        "the one before looks active"
    );
    assert!(
        !mail.client.events.toplevel_states.contains(&active),
        "and not this one"
    );
    let apps = &mut [&mut before, &mut mail];
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "shell");
    close(&mut koema_comp, &mut shell, &prompt);
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "0");
}

/// Nothing the person does to the windows takes it either: a click, a shortcut, a closing.
#[test]
fn it_stays_whatever_becomes_of_the_windows() {
    let mut koema_comp = Headless::new();
    let mut back = koema_comp.open_app(200, 100);
    let mut front = koema_comp.open_app(400, 300);
    koema_comp.place(&back, 700, 50);
    koema_comp.place(&front, 700, 300);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let prompt = open_prompt(&mut koema_comp, &mut shell);

    koema_comp.click(750.0, 100.0);
    let apps = &mut [&mut back, &mut front];
    assert_eq!(
        next_key_goes_to(&mut koema_comp, &mut shell, apps),
        "shell",
        "a click"
    );
    koema_comp.click(1250.0, 20.0);
    assert_eq!(
        next_key_goes_to(&mut koema_comp, &mut shell, apps),
        "shell",
        "on nothing"
    );
    for request in ["toggle-tiling", "new-workspace", "previous-workspace"] {
        let answer = koema_comp::query::answer(
            &mut koema_comp.state,
            format!(r#"{{"command":"{request}"}}"#).as_bytes(),
        );
        assert!(answer.starts_with(br#"{"ok""#), "{request}");
        assert_eq!(
            next_key_goes_to(&mut koema_comp, &mut shell, apps),
            "shell",
            "{request}"
        );
    }
    koema_comp.add_monitor("other", OUTPUT_SIZE);
    assert_eq!(
        next_key_goes_to(&mut koema_comp, &mut shell, apps),
        "shell",
        "a monitor"
    );

    let mut opens = koema_comp.open_app(100, 100);
    // the layout shows it once the others have drawn their new sizes
    for app in [&mut back, &mut front] {
        koema_comp.roundtrip(&mut app.client);
        koema_comp.redraw_at_configured_size(app);
    }
    drop(front);
    let apps = &mut [&mut back, &mut opens];
    assert_eq!(
        next_key_goes_to(&mut koema_comp, &mut shell, apps),
        "shell",
        "a closing"
    );
    drop(opens);
    close(&mut koema_comp, &mut shell, &prompt);
    it_is_not_made_again(&mut koema_comp);
    assert_eq!(
        next_key_goes_to(&mut koema_comp, &mut shell, &mut [&mut back]),
        "0"
    );
}

/// A program that destroys the surface and keeps the layer object holds nothing.
#[test]
fn a_dead_surface_does_not_hold_the_keyboard() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(200, 100);
    koema_comp.place(&app, 700, 50);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let prompt = open_prompt(&mut koema_comp, &mut shell);
    prompt.surface.destroy();
    koema_comp.roundtrip(&mut shell);
    koema_comp.click(750.0, 100.0);
    assert_eq!(
        next_key_goes_to(&mut koema_comp, &mut shell, &mut [&mut app]),
        "0"
    );
}

/// The window chosen with an Alt+Tab begun before it came, and the one the pointer goes into with `focus_follows_mouse`.
#[test]
fn neither_the_switcher_nor_the_pointer_takes_it() {
    let mut koema_comp = Headless::new();
    let file = "[shortcuts]\nswitch_windows = \"Alt+Tab\"\n[tiling]\nfocus_follows_mouse = true\n";
    koema_comp.configure("exclusive-keyboard-switcher", file);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let _: ZwlrForeignToplevelManagerV1 = shell.bind(3);
    let _: KoemaShellV1 = shell.bind(15);
    koema_comp.roundtrip(&mut shell);
    koema_comp::query::answer(&mut koema_comp.state, br#"{"command":"toggle-tiling"}"#);
    let mut left = koema_comp.open_app(200, 100);
    let mut right = koema_comp.open_app(200, 100);
    let apps = &mut [&mut left, &mut right];
    koema_comp.sync(apps);
    // the second one drew at its size as it opened
    koema_comp.redraw_at_configured_size(apps[0]);
    let at = |koema_comp: &Headless, app: &App| {
        let place = koema_comp.geometry(app);
        (place.loc + place.size.downscale(2)).to_f64()
    };
    let (in_left, in_right) = (at(&koema_comp, apps[0]), at(&koema_comp, apps[1]));
    // with no prompt the same movement does change who has the keyboard
    for (place, whose) in [(in_right, "1"), (in_left, "0"), (in_right, "1")] {
        koema_comp.state.pointer_moved_by_user(place, time());
        assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), whose);
    }
    let alt_tab = [KEY_LEFTALT, key(15)];
    for held in alt_tab {
        koema_comp.state.key(held, KeyState::Pressed, time());
    }
    let prompt = open_prompt(&mut koema_comp, &mut shell);
    for held in alt_tab.into_iter().rev() {
        koema_comp.state.key(held, KeyState::Released, time());
    }
    assert_eq!(
        next_key_goes_to(&mut koema_comp, &mut shell, apps),
        "shell",
        "Alt+Tab"
    );
    koema_comp.state.pointer_moved_by_user(in_left, time());
    assert_eq!(
        next_key_goes_to(&mut koema_comp, &mut shell, apps),
        "shell",
        "the pointer"
    );
    // one begun with it up is locked, and chooses nothing
    koema_comp.chord(&alt_tab);
    close(&mut koema_comp, &mut shell, &prompt);
    assert_eq!(
        next_key_goes_to(&mut koema_comp, &mut shell, apps),
        "0",
        "the one chosen"
    );
}

/// Its monitor goes, unplugged or turned into a mirror: it goes on on another one, never told
/// that it closed, and no window hears a key. After it the keyboard is where it is
/// with no prompt: with nobody, as the window went to an Área de Trabalho not shown.
#[test]
fn its_monitor_gone_it_moves_to_another() {
    for mirrored in [false, true] {
        let mut koema_comp = Headless::new();
        let first = koema_comp.output.clone();
        koema_comp.add_monitor("1", OUTPUT_SIZE);
        let mut app = koema_comp.open_app(200, 100);
        let (mut shell, _seat) = connect_shell(&mut koema_comp);
        let prompt = open_prompt(&mut koema_comp, &mut shell);
        let here = |koema_comp: &Headless| {
            let layer = koema_comp.server_surface(&shell, &prompt.surface);
            let on = |output: &smithay::output::Output| {
                let map = smithay::desktop::layer_map_for_output(output);
                map.layers().any(|l| *l.wl_surface() == layer)
            };
            koema_comp
                .state
                .space
                .outputs()
                .find(|output| on(output))
                .cloned()
        };
        assert_eq!(here(&koema_comp), Some(first.clone()));
        if mirrored {
            let monitor = "[[arrangement.monitor]]\nmake = \"Koema\"\nmodel = \"Headless\"\n";
            let mirror = "mirror = { make = \"Koema\", model = \"Headless\", serial = \"1\" }\n";
            let file = format!("[[arrangement]]\n{monitor}serial = \"0\"\n{mirror}{monitor}serial = \"1\"\n");
            koema_comp.configure("exclusive-keyboard-mirror", &file);
        } else {
            koema_comp.state.remove_output(&first);
        }
        assert_eq!(
            koema_comp.state.space.outputs().count(),
            1,
            "mirrored: {mirrored}"
        );
        assert!(here(&koema_comp).is_some(), "mirrored: {mirrored}");
        assert_eq!(
            next_key_goes_to(&mut koema_comp, &mut shell, &mut [&mut app]),
            "shell"
        );
        assert_eq!(shell.events.layers_closed, 0, "mirrored: {mirrored}");
        close(&mut koema_comp, &mut shell, &prompt);
        let after = next_key_goes_to(&mut koema_comp, &mut shell, &mut [&mut app]);
        assert_eq!(after, "", "mirrored: {mirrored}");
    }
    let mut koema_comp = Headless::new();
    let first = koema_comp.output.clone();
    koema_comp.add_monitor("1", OUTPUT_SIZE);
    let mut app = koema_comp.open_app(200, 100);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    assert_eq!(
        next_key_goes_to(&mut koema_comp, &mut shell, &mut [&mut app]),
        "0"
    );
    koema_comp.state.remove_output(&first);
    let with_none = next_key_goes_to(&mut koema_comp, &mut shell, &mut [&mut app]);
    assert_eq!(with_none, "", "with no prompt");
}

/// One that named its monitor is closed with it, as the protocol says; no window hears the rest of
/// what is typed either, for the while its program may take to make it again.
#[test]
fn one_that_named_its_monitor_is_closed_with_it() {
    let mut koema_comp = Headless::new();
    koema_comp.add_monitor("1", OUTPUT_SIZE);
    let (mut shell, outputs) = koema_comp.connect_shell_with_outputs_at(15);
    // on the one that goes, a window in sight on the one that stays
    let first = koema_comp.output.clone();
    let mut app = koema_comp.open_app(200, 100);
    koema_comp.place(&app, OUTPUT_SIZE.0 + 50, 50);
    koema_comp.click(f64::from(OUTPUT_SIZE.0) + 100.0, 100.0);
    let prompt = open_panel_on(
        &mut koema_comp,
        &mut shell,
        Some(&outputs[0]),
        Layer::Overlay,
        KeyboardInteractivity::Exclusive,
    );
    let apps = &mut [&mut app];
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "shell");
    koema_comp.state.remove_output(&first);
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "");
    assert_eq!(shell.events.layers_closed, 1);
    close(&mut koema_comp, &mut shell, &prompt);
    assert_eq!(
        next_key_goes_to(&mut koema_comp, &mut shell, apps),
        "",
        "destroyed"
    );
    it_is_not_made_again(&mut koema_comp);
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "0");
}

/// The monitor of the window that had the keyboard goes and comes back: the window has it again
/// unless another one took it meanwhile, and a prompt shown then, made again or not, changes nothing.
#[test]
fn as_its_monitor_comes_back_a_window_is_treated_as_with_no_prompt() {
    let cases = ["no prompt", "kept", "made again", "still there"];
    for (prompted, with_another) in cases.iter().flat_map(|case| [(*case, false), (*case, true)]) {
        let mut koema_comp = Headless::new();
        let first = koema_comp.output.clone();
        koema_comp.add_monitor("1", OUTPUT_SIZE);
        let mut its = koema_comp.open_app(200, 100);
        koema_comp.place(&its, 50, 50);
        let mut another = with_another.then(|| koema_comp.open_app(200, 100));
        if let Some(another) = &another {
            koema_comp.place(another, OUTPUT_SIZE.0 + 50, 50);
        }
        koema_comp.click(100.0, 100.0);
        let (mut shell, _seat) = connect_shell(&mut koema_comp);
        let mut apps: Vec<&mut App> = [Some(&mut its), another.as_mut()].into_iter().flatten().collect();
        assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, &mut apps), "0");
        let mut prompt = (prompted != "no prompt").then(|| open_prompt(&mut koema_comp, &mut shell));
        koema_comp.state.remove_output(&first);
        if prompted == "made again" {
            close(&mut koema_comp, &mut shell, &prompt.take().unwrap());
            prompt = Some(open_prompt(&mut koema_comp, &mut shell));
        }
        let still_there = prompt.take_if(|_| prompted == "still there");
        if let Some(prompt) = &prompt {
            close(&mut koema_comp, &mut shell, prompt);
            it_is_not_made_again(&mut koema_comp);
        }
        let away = next_key_goes_to(&mut koema_comp, &mut shell, &mut apps);
        koema_comp.add_monitor("0", OUTPUT_SIZE);
        if let Some(prompt) = &still_there {
            assert_eq!(away, "shell");
            close(&mut koema_comp, &mut shell, prompt);
            it_is_not_made_again(&mut koema_comp);
        }
        let back = next_key_goes_to(&mut koema_comp, &mut shell, &mut apps);
        let expected = if with_another { ("1", "1") } else { ("", "0") };
        let away = if still_there.is_some() { expected.0 } else { &away };
        assert_eq!(
            (away, back.as_str()),
            expected,
            "{prompted}, another: {with_another}"
        );
    }
}

/// However long the prompt stays, the ways out are there: another TTY and the lock, by their keys. The
/// end of the session is locked with the other shortcuts; behind another program's surface that has
/// the keyboard to itself it works too.
#[test]
fn the_lock_and_another_tty_are_the_ways_out_of_the_password_window() {
    use std::{cell::Cell, rc::Rc};
    for of_the_shell in [true, false] {
        let mut koema_comp = Headless::new();
        koema_comp.configure("exclusive-keyboard-out", "[shortcuts]\nlock = \"Mod+F9\"\nquit = \"Mod+Q\"\n");
        let (locks, tty) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let (asked, switched) = (locks.clone(), tty.clone());
        (koema_comp.state).set_lock_request(Some(Box::new(move || asked.set(asked.get() + 1))));
        koema_comp.state.switch_vt = Some(Box::new(move |vt| switched.set(vt)));
        let mut client = match of_the_shell {
            true => koema_comp.connect_shell(),
            false => koema_comp.connect(),
        };
        let seat: wl_seat::WlSeat = client.bind(9);
        seat.get_keyboard(&client.qh, ());
        let prompt = open_prompt(&mut koema_comp, &mut client);
        koema_comp.chord(&[key(29), KEY_LEFTALT, key(62)]);
        assert_eq!(tty.get(), 4, "another TTY");
        let out = |koema_comp: &mut Headless| {
            koema_comp.chord(&[KEY_LEFTALT, key(67)]);
            koema_comp.chord(&[KEY_LEFTALT, key(16)]);
            (locks.get(), koema_comp.state.quit_requested)
        };
        assert_eq!(out(&mut koema_comp), (1, !of_the_shell), "of the Koema Shell: {of_the_shell}");
        // the shortcut's key is not typed in the password; a letter is
        koema_comp.chord(&[key(30)]);
        koema_comp.roundtrip(&mut client);
        let keys = &client.events.keys;
        assert!(keys.ends_with(&[30]) && !keys.contains(&67), "{keys:?}");
        if of_the_shell {
            // locked, the lock's own rule holds: it brings back a lock screen that died
            koema_comp.state.power_off_monitors().unwrap();
            let _screen = koema_comp.lock_session();
            assert_eq!(out(&mut koema_comp), (2, false), "with the session locked");
        }
        drop(prompt);
    }
}

/// While the Koema Shell asks a password no shortcut acts behind its window, and its key goes
/// nowhere: Enter or Esc of one is not the window's. The window's own keys and the volume,
/// brightness and media ones work. Closed, the shortcuts act again and the keyboard is back.
#[test]
fn no_shortcut_acts_behind_the_password_window() {
    let started = config_dir("exclusive-keyboard-started");
    let _ = std::fs::remove_file(&started);
    let mut koema_comp = Headless::new();
    koema_comp.state.set_modifier(koema_comp::Modifier::Super);
    let custom = |keys: &str| {
        let started = started.display();
        format!(
            "[[shortcuts.custom]]\nkeys = \"{keys}\"\ncommand = [\"sh\", \"-c\", \"echo started >> '{started}'\"]\n"
        )
    };
    let file = ["Super+Return", "F7", "Shift+B"].map(custom).concat();
    koema_comp.configure(
        "exclusive-keyboard-shortcuts",
        &format!("[shortcuts]\nopen_terminal = \"\"\n{file}"),
    );
    let (mut shell, _) = koema_comp.connect_shell_with_outputs_at(13);
    let mut app = koema_comp.open_app(200, 100);
    // Super went down before the window came: letting it go is not a tap either
    koema_comp.state.key(KEY_LEFTMETA, KeyState::Pressed, time());
    let prompt = open_prompt(&mut koema_comp, &mut shell);
    koema_comp.state.key(KEY_LEFTMETA, KeyState::Released, time());
    koema_comp.roundtrip(&mut shell);
    assert!(shell.events.start_menus.is_empty(), "Super let go");

    shell.events.keys.clear();
    koema_comp.chord(&[KEY_LEFTMETA]);
    koema_comp.chord(&[KEY_LEFTMETA, KEY_ENTER]);
    koema_comp.chord(&[KEY_LEFTMETA, key(1)]);
    koema_comp.chord(&[KEY_LEFTALT, key(15)]);
    koema_comp.roundtrip(&mut shell);
    assert!(shell.events.start_menus.is_empty(), "a tap of Super");
    assert_eq!(shell.events.keys, [125, 125, 125, 56], "the modifiers alone");
    shell.events.keys.clear();
    // the last one is the volume's
    for own in [1, 28, 15, 14, 105, 115] {
        koema_comp.chord(&[key(own)]);
    }
    koema_comp.roundtrip(&mut shell);
    let own = "Esc, Enter, Tab, Backspace and the arrows are the window's";
    assert_eq!(shell.events.keys, [1, 28, 15, 14, 105], "{own}");
    assert_eq!(shell.events.media_keys.len(), 1, "the volume key");
    // a shortcut with no Ctrl, Alt nor Super: its key is the window's only if it types something
    shell.events.keys.clear();
    koema_comp.chord(&[key(99)]); // Print
    koema_comp.chord(&[key(65)]); // F7
    koema_comp.chord(&[KEY_LEFTSHIFT, key(48)]);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.keys, [42, 48], "a capital B of the password");
    assert!(!koema_comp.state.choosing_area(), "Print");

    // Super let go once it closed was not for the Menu Iniciar
    koema_comp.state.key(KEY_LEFTMETA, KeyState::Pressed, time());
    close(&mut koema_comp, &mut shell, &prompt);
    koema_comp.state.key(KEY_LEFTMETA, KeyState::Released, time());
    koema_comp.roundtrip(&mut shell);
    assert!(shell.events.start_menus.is_empty(), "Super let go after it");
    let apps = &mut [&mut app];
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "0");
    koema_comp.chord(&[KEY_LEFTMETA]);
    koema_comp.chord(&[KEY_LEFTMETA, KEY_ENTER]);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.start_menus.len(), 1, "a tap of Super again");
    let since = std::time::Instant::now();
    while !started.exists() {
        assert!(since.elapsed().as_secs() < 5, "the command never ran");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // one started behind the window would have written by now too
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(std::fs::read_to_string(&started).unwrap(), "started\n", "once");
}

/// The layout switches by its shortcut while the password is typed, whose next letter is already the
/// other layout's; the shortcut's own key is not in the password.
#[test]
fn the_layout_switches_while_the_password_is_typed() {
    use smithay::input::keyboard::xkb;
    let mut koema_comp = Headless::new();
    koema_comp.configure(
        "exclusive-keyboard-layout",
        "[keyboard]\nlayouts = [{ layout = \"us\" }, { layout = \"fr\" }]\n\
         [shortcuts]\nswitch_layout = \"Mod+Ctrl+Y\"\n",
    );
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let _prompt = open_prompt(&mut koema_comp, &mut shell);
    // what a program types: the keymap and the group it was told
    let mut typed = |koema_comp: &mut Headless| {
        shell.events.keys.clear();
        koema_comp.chord(&[key(16)]);
        koema_comp.roundtrip(&mut shell);
        // after the modifiers of the shortcut, but not its key
        let keys = &shell.events.keys;
        assert!(keys.ends_with(&[16]) && !keys.contains(&21), "{keys:?}");
        let (text, context) = (shell.events.keymap.clone().unwrap(), xkb::Context::new(0));
        let (format, flags) = (xkb::KEYMAP_FORMAT_TEXT_V1, xkb::KEYMAP_COMPILE_NO_FLAGS);
        let keymap = xkb::Keymap::new_from_string(&context, text, format, flags).unwrap();
        let mut state = xkb::State::new(&keymap);
        state.update_mask(0, 0, 0, 0, 0, shell.events.modifiers.1);
        state.key_get_utf8(key(16))
    };
    let switch = [KEY_LEFTALT, key(29), key(21)];
    assert_eq!(typed(&mut koema_comp), "q");
    koema_comp.chord(&switch);
    assert_eq!(typed(&mut koema_comp), "a");
    koema_comp.chord(&switch);
    assert_eq!(typed(&mut koema_comp), "q");
}

/// The Koema Shell dies with its prompt up: whoever is typing the
/// password goes on, and no window hears it, nor another program's surface, until nothing is typed
/// for a second. The lock, another TTY and the end of the session work meanwhile.
#[test]
fn the_shell_dead_with_its_prompt_up_no_window_hears_the_rest() {
    use koema_comp::animation::Clock;
    use std::{cell::Cell, rc::Rc, time::Duration};
    let mut koema_comp = Headless::new();
    koema_comp.configure("exclusive-keyboard-death", "[shortcuts]\nlock = \"Mod+F9\"\nquit = \"Mod+Q\"\n");
    let at = |koema_comp: &mut Headless, ms: u64| {
        koema_comp.state.clock = Clock::Fixed(Duration::from_millis(100_000 + ms));
        koema_comp.state.after_dispatch();
    };
    at(&mut koema_comp, 0);
    let mut app = koema_comp.open_app(200, 100);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let _prompt = open_prompt(&mut koema_comp, &mut shell);
    drop(shell);
    let mut other = koema_comp.connect();
    koema_comp.roundtrip(&mut other);
    let hears = |koema_comp: &mut Headless, app: &mut App| {
        app.client.events.keys.clear();
        koema_comp.type_key(KEY_A);
        koema_comp.sync(&mut [app]);
        !app.client.events.keys.is_empty()
    };
    // slower than a second in all, never a second without a key
    for ms in [0, 900, 1800, 2700] {
        at(&mut koema_comp, ms);
        assert!(!hears(&mut koema_comp, &mut app), "{ms}");
    }
    let (locks, tty) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let (asked, switched) = (locks.clone(), tty.clone());
    (koema_comp.state).set_lock_request(Some(Box::new(move || asked.set(asked.get() + 1))));
    koema_comp.state.switch_vt = Some(Box::new(move |vt| switched.set(vt)));
    koema_comp.chord(&[KEY_LEFTALT, key(67)]);
    koema_comp.chord(&[key(29), KEY_LEFTALT, key(62)]);
    koema_comp.chord(&[KEY_LEFTALT, key(16)]);
    assert_eq!((locks.get(), tty.get()), (1, 4), "the lock, another TTY");
    assert!(koema_comp.state.quit_requested, "the end of the session");
    at(&mut koema_comp, 3690);
    assert!(!hears(&mut koema_comp, &mut app), "still typing");
    at(&mut koema_comp, 4700);
    assert!(hears(&mut koema_comp, &mut app), "a second with no key");
}

/// The same with one of its menus open: the keyboard was in the menu.
#[test]
fn the_shell_dead_with_a_menu_of_its_prompt_open_no_window_hears_the_rest() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(200, 100);
    let (mut shell, seat) = connect_shell(&mut koema_comp);
    let prompt = open_prompt(&mut koema_comp, &mut shell);
    koema_comp.type_key(KEY_A);
    koema_comp.roundtrip(&mut shell);
    let serial = shell.events.key_press_serial;
    let (anchor, size) = ((5, 5, 10, 10), (20, 20));
    let menu = open_menu(&mut koema_comp, &mut shell, &prompt, &seat, serial, anchor, size);
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&menu.surface));
    drop(shell);
    koema_comp.sync(&mut [&mut app]);
    koema_comp.type_key(KEY_A);
    koema_comp.sync(&mut [&mut app]);
    assert!(app.client.events.keys.is_empty());
}

/// A key that never stops does not keep the keyboard from everyone for ever.
#[test]
fn typed_on_and_on_after_the_shell_died_the_window_has_the_keyboard_in_the_end() {
    use koema_comp::animation::Clock;
    use std::time::Duration;
    let mut koema_comp = Headless::new();
    koema_comp.state.clock = Clock::Fixed(Duration::from_secs(100));
    let mut app = koema_comp.open_app(200, 100);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let _prompt = open_prompt(&mut koema_comp, &mut shell);
    drop(shell);
    let mut heard = None;
    for tenths in 0..200 {
        koema_comp.state.clock = Clock::Fixed(Duration::from_millis(100_000 + tenths * 100));
        koema_comp.sync(&mut [&mut app]);
        koema_comp.type_key(KEY_A);
        koema_comp.sync(&mut [&mut app]);
        if !app.client.events.keys.is_empty() {
            heard = Some(tenths);
            break;
        }
    }
    assert_eq!(heard, Some(100), "tenths of a second");
}

/// The session locked in that wait: the lock screen hears its password at once, and the window has
/// the keyboard at the unlock.
#[test]
fn locked_after_the_shell_died_the_unlock_gives_the_window_the_keyboard() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(200, 100);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let _prompt = open_prompt(&mut koema_comp, &mut shell);
    drop(shell);
    koema_comp.sync(&mut [&mut app]);
    koema_comp.state.power_off_monitors().unwrap();
    let mut screen = koema_comp.lock_session();
    let seat: wl_seat::WlSeat = screen.client.bind(9);
    seat.get_keyboard(&screen.client.qh, ());
    koema_comp.roundtrip(&mut screen.client);
    koema_comp.type_key(KEY_A);
    koema_comp.roundtrip(&mut screen.client);
    koema_comp.sync(&mut [&mut app]);
    assert!(!screen.client.events.keys.is_empty(), "the password of the lock screen");
    assert!(app.client.events.keys.is_empty(), "locked");
    screen.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut screen.client);
    it_is_not_made_again(&mut koema_comp);
    koema_comp.type_key(KEY_A);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(app.client.events.keys.len(), 1);
}

/// The Koema Shell, back, shows a prompt in that wait, and the window is clicked: neither hears the
/// rest of the old password; then the prompt has the keyboard.
#[test]
fn a_prompt_of_the_shell_that_came_back_has_the_keyboard_when_the_wait_is_over() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(200, 100);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let _prompt = open_prompt(&mut koema_comp, &mut shell);
    drop(shell);
    koema_comp.sync(&mut [&mut app]);
    koema_comp.click(100.0, 50.0);
    assert!(koema_comp.state.seat.get_keyboard().unwrap().current_focus().is_none(), "clicked");
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let _prompt = open_prompt(&mut koema_comp, &mut shell);
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, &mut [&mut app]), "", "waiting");
    it_is_not_made_again(&mut koema_comp);
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, &mut [&mut app]), "shell");
}

/// Closed as always, by the Koema Shell or by another program that ends with it, the window has the
/// keyboard at once.
#[test]
fn closed_with_the_shell_alive_or_by_another_program_nothing_is_waited_for() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(200, 100);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let prompt = open_prompt(&mut koema_comp, &mut shell);
    close(&mut koema_comp, &mut shell, &prompt);
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, &mut [&mut app]), "0");
    // a launcher ends as it closes
    let mut other = koema_comp.connect();
    let _launcher = open_prompt(&mut koema_comp, &mut other);
    drop(other);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, &mut [&mut app]), "0");
}

/// GTK's layer shell library makes the Koema Shell's prompt again whenever a monitor comes or goes:
/// between the old surface and the new one no window hears a key, and the window that had the
/// keyboard gets it in the end.
#[test]
fn made_again_as_the_monitors_change_no_window_hears_a_key() {
    for change in ["one comes", "another goes", "two come"] {
        let mut koema_comp = Headless::new();
        let second = koema_comp.add_monitor("1", OUTPUT_SIZE);
        let mut app = koema_comp.open_app(200, 100);
        let (mut shell, _seat) = connect_shell(&mut koema_comp);
        let prompt = open_prompt(&mut koema_comp, &mut shell);
        match change {
            "another goes" => koema_comp.state.remove_output(&second),
            _ => _ = koema_comp.add_monitor("2", OUTPUT_SIZE),
        }
        close(&mut koema_comp, &mut shell, &prompt);
        let apps = &mut [&mut app];
        assert_eq!(
            next_key_goes_to(&mut koema_comp, &mut shell, apps),
            "",
            "{change}"
        );
        if change == "two come" {
            koema_comp.add_monitor("3", OUTPUT_SIZE);
            assert_eq!(
                next_key_goes_to(&mut koema_comp, &mut shell, apps),
                "",
                "{change}"
            );
        }
        let prompt = open_prompt(&mut koema_comp, &mut shell);
        assert_eq!(
            next_key_goes_to(&mut koema_comp, &mut shell, apps),
            "shell",
            "{change}"
        );
        close(&mut koema_comp, &mut shell, &prompt);
        it_is_not_made_again(&mut koema_comp);
        assert_eq!(
            next_key_goes_to(&mut koema_comp, &mut shell, apps),
            "0",
            "{change}"
        );
    }
}

/// The keyboard is kept only for a while for a prompt that does not come back, and for no other
/// program's.
#[test]
fn a_prompt_that_is_not_made_again_gives_the_keyboard_back_after_a_while() {
    use koema_comp::animation::Clock;
    use std::time::Duration;
    let mut koema_comp = Headless::new();
    koema_comp.state.clock = Clock::Fixed(Duration::from_secs(100));
    let mut app = koema_comp.open_app(200, 100);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let prompt = open_prompt(&mut koema_comp, &mut shell);
    koema_comp.add_monitor("1", OUTPUT_SIZE);
    close(&mut koema_comp, &mut shell, &prompt);
    let apps = &mut [&mut app];
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "");

    let mut other = koema_comp.connect();
    other.bind::<wl_seat::WlSeat>(9).get_keyboard(&other.qh, ());
    let others = open_prompt(&mut koema_comp, &mut other);
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "");
    koema_comp.roundtrip(&mut other);
    assert!(
        other.events.keys.is_empty(),
        "the rest of a password is not another program's"
    );
    close(&mut koema_comp, &mut other, &others);

    koema_comp.state.clock = Clock::Fixed(Duration::from_secs(110));
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "0");

    // another program's that was there as they changed and stayed: it goes as any other does
    let others = open_prompt(&mut koema_comp, &mut other);
    koema_comp.state.clock = Clock::Fixed(Duration::from_secs(111));
    koema_comp.add_monitor("2", OUTPUT_SIZE);
    koema_comp.state.clock = Clock::Fixed(Duration::from_secs(115));
    close(&mut koema_comp, &mut other, &others);
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "0", "stayed");

    // the Koema Shell's that was there as they changed, late to hear of it
    let prompt = open_prompt(&mut koema_comp, &mut shell);
    koema_comp.state.clock = Clock::Fixed(Duration::from_secs(116));
    koema_comp.add_monitor("3", OUTPUT_SIZE);
    koema_comp.state.clock = Clock::Fixed(Duration::from_secs(120));
    close(&mut koema_comp, &mut shell, &prompt);
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "", "late");
    // and the one made after the change goes as any other does
    let prompt = open_prompt(&mut koema_comp, &mut shell);
    close(&mut koema_comp, &mut shell, &prompt);
    assert_eq!(
        next_key_goes_to(&mut koema_comp, &mut shell, apps),
        "0",
        "made after"
    );
}

/// Another monitor goes: the window that had the keyboard still gets it after.
#[test]
fn another_monitor_gone_the_window_is_still_remembered() {
    let mut koema_comp = Headless::new();
    let second = koema_comp.add_monitor("1", OUTPUT_SIZE);
    let mut app = koema_comp.open_app(200, 100);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let prompt = open_prompt(&mut koema_comp, &mut shell);
    koema_comp.state.remove_output(&second);
    assert_eq!(
        next_key_goes_to(&mut koema_comp, &mut shell, &mut [&mut app]),
        "shell"
    );
    close(&mut koema_comp, &mut shell, &prompt);
    it_is_not_made_again(&mut koema_comp);
    assert_eq!(
        next_key_goes_to(&mut koema_comp, &mut shell, &mut [&mut app]),
        "0"
    );
}

/// With no monitor left it waits for the next one.
#[test]
fn with_no_monitor_it_waits_for_one() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(200, 100);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let prompt = open_prompt(&mut koema_comp, &mut shell);
    let only = koema_comp.output.clone();
    koema_comp.state.remove_output(&only);
    assert_ne!(
        next_key_goes_to(&mut koema_comp, &mut shell, &mut [&mut app]),
        "0"
    );
    koema_comp.add_monitor("1", OUTPUT_SIZE);
    assert_eq!(
        next_key_goes_to(&mut koema_comp, &mut shell, &mut [&mut app]),
        "shell"
    );
    close(&mut koema_comp, &mut shell, &prompt);
    it_is_not_made_again(&mut koema_comp);
    assert_eq!(
        next_key_goes_to(&mut koema_comp, &mut shell, &mut [&mut app]),
        "0"
    );
}

/// Both ways of leaving: hidden by a commit of no buffer, and destroyed while shown (above).
#[test]
fn hidden_it_gives_the_keyboard_to_the_window_that_waited() {
    let mut koema_comp = Headless::new();
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let prompt = open_prompt(&mut koema_comp, &mut shell);
    let mut opens = koema_comp.open_app(400, 300);
    prompt.surface.attach(None, 0, 0);
    prompt.surface.commit();
    koema_comp.roundtrip(&mut shell);
    assert_eq!(
        next_key_goes_to(&mut koema_comp, &mut shell, &mut [&mut opens]),
        "0"
    );
}

/// A Painel opened meanwhile (a click on the Barra opens the Menu Iniciar) shows, and has it after.
#[test]
fn a_panel_opened_meanwhile_gets_the_keyboard_after_it() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(400, 300);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let prompt = open_prompt(&mut koema_comp, &mut shell);
    let panel = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&prompt.surface));
    // a monitor coming meanwhile does not make it forgotten
    koema_comp.add_monitor("1", OUTPUT_SIZE);
    close(&mut koema_comp, &mut shell, &prompt);
    it_is_not_made_again(&mut koema_comp);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&panel.surface));
    close(&mut koema_comp, &mut shell, &panel);
    assert_eq!(
        next_key_goes_to(&mut koema_comp, &mut shell, &mut [&mut app]),
        "0"
    );
}

/// A Painel's open menu refuses the keyboard to everybody else, but not to the password window.
#[test]
fn it_takes_the_keyboard_from_an_open_menu() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(200, 100);
    let (mut shell, seat) = connect_shell(&mut koema_comp);
    let panel = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );
    koema_comp.click(100.0, 500.0);
    koema_comp.roundtrip(&mut shell);
    let (serial, _) = *shell.events.button_presses.last().unwrap();
    let at = (50, 100, 40, 20);
    let menu = open_menu(&mut koema_comp, &mut shell, &panel, &seat, serial, at, (100, 80));
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&menu.surface));

    let prompt = open_prompt(&mut koema_comp, &mut shell);
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&prompt.surface));
    koema_comp.click(1000.0, 400.0); // the menu closes
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&prompt.surface));
    menu.destroy();
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&prompt.surface));
    close(&mut koema_comp, &mut shell, &panel);
    close(&mut koema_comp, &mut shell, &prompt);
    assert_eq!(
        next_key_goes_to(&mut koema_comp, &mut shell, &mut [&mut app]),
        "0"
    );
}

/// Its own menu (the choice among several administrators) has the keyboard while it is open, and no
/// window takes it from there; closed, the password window has it again.
#[test]
fn its_own_menu_keeps_the_keyboard_too() {
    let mut koema_comp = Headless::new();
    let mut before = koema_comp.open_app(200, 100);
    let (mut shell, seat) = connect_shell(&mut koema_comp);
    let prompt = open_prompt(&mut koema_comp, &mut shell);
    koema_comp.click(100.0, 500.0);
    koema_comp.roundtrip(&mut shell);
    let (serial, _) = *shell.events.button_presses.last().unwrap();
    let at = (50, 100, 40, 20);
    let menu = open_menu(&mut koema_comp, &mut shell, &prompt, &seat, serial, at, (100, 80));
    let mut opens = koema_comp.open_app(400, 300);
    let apps = &mut [&mut before, &mut opens];
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "shell");
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&menu.surface));
    menu.destroy();
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "shell");
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&prompt.surface));
    close(&mut koema_comp, &mut shell, &prompt);
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "1");
}

/// The same surface of another program, opened over it, waits as well.
#[test]
fn another_programs_exclusive_surface_does_not_take_it() {
    let mut koema_comp = Headless::new();
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let prompt = open_prompt(&mut koema_comp, &mut shell);
    let mut other = koema_comp.connect();
    let seat: wl_seat::WlSeat = other.bind(9);
    seat.get_keyboard(&other.qh, ());
    let launcher = open_prompt(&mut koema_comp, &mut other);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&prompt.surface));
    assert_eq!(other.events.keyboard_focus, None);
    close(&mut koema_comp, &mut shell, &prompt);
    koema_comp.roundtrip(&mut other);
    assert_eq!(other.events.keyboard_focus.as_ref(), Some(&launcher.surface));
}

/// Shown first, and asking for the keyboard to itself after.
#[test]
fn asking_for_it_once_shown_is_enough() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(400, 300);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let bar = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Overlay,
        KeyboardInteractivity::None,
    );
    assert_eq!(
        next_key_goes_to(&mut koema_comp, &mut shell, &mut [&mut app]),
        "0"
    );
    for (asked, gets) in [
        (KeyboardInteractivity::Exclusive, "shell"),
        (KeyboardInteractivity::None, "0"),
    ] {
        bar.layer.set_keyboard_interactivity(asked);
        bar.surface.commit();
        assert_eq!(
            next_key_goes_to(&mut koema_comp, &mut shell, &mut [&mut app]),
            gets
        );
    }
}

/// The lock screen has the keyboard, and at the unlock the password window still up has it again,
/// whatever opened behind the lock.
#[test]
fn locked_the_lock_screen_has_it_and_the_unlock_gives_it_back() {
    let mut koema_comp = Headless::new();
    let mut before = koema_comp.open_app(200, 100);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let prompt = open_prompt(&mut koema_comp, &mut shell);
    // no frame is waited for
    koema_comp.state.power_off_monitors().unwrap();
    let mut screen = koema_comp.lock_session();
    let mut opens = koema_comp.open_app(400, 300);
    let apps = &mut [&mut before, &mut opens];
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "", "locked");
    screen.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut screen.client);
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "shell");
    close(&mut koema_comp, &mut shell, &prompt);
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "1");
}

/// The session locked while a prompt is waited for: at the unlock the one made again meanwhile has
/// the keyboard, or, with none, the window that had it before.
#[test]
fn locked_while_waiting_the_unlock_gives_it_to_the_next_prompt_or_the_window() {
    for again in [true, false] {
        let mut koema_comp = Headless::new();
        // not the front one, which an unlock with nobody remembered could choose
        let mut app = koema_comp.open_app(200, 100);
        let mut front = koema_comp.open_app(200, 100);
        koema_comp.place(&app, 700, 50);
        koema_comp.click(750.0, 100.0);
        koema_comp.place(&front, 100, 50);
        let (mut shell, _seat) = connect_shell(&mut koema_comp);
        let prompt = open_prompt(&mut koema_comp, &mut shell);
        koema_comp.add_monitor("1", OUTPUT_SIZE);
        close(&mut koema_comp, &mut shell, &prompt);
        koema_comp.state.power_off_monitors().unwrap();
        let mut screen = koema_comp.lock_session();
        let next = again.then(|| open_prompt(&mut koema_comp, &mut shell));
        let apps = &mut [&mut app, &mut front];
        assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "", "locked");
        it_is_not_made_again(&mut koema_comp);
        screen.lock.unlock_and_destroy();
        koema_comp.roundtrip(&mut screen.client);
        let got = next_key_goes_to(&mut koema_comp, &mut shell, apps);
        assert_eq!(got, if again { "shell" } else { "0" }, "made again: {again}");
        if let Some(next) = next {
            close(&mut koema_comp, &mut shell, &next);
            it_is_not_made_again(&mut koema_comp);
            assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "0");
        }
    }
}

/// A Painel opened behind the lock does not have the keyboard at the unlock.
#[test]
fn a_panel_opened_behind_the_lock_waits_too() {
    let mut koema_comp = Headless::new();
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let prompt = open_prompt(&mut koema_comp, &mut shell);
    koema_comp.state.power_off_monitors().unwrap();
    let mut screen = koema_comp.lock_session();
    let panel = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );
    screen.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut screen.client);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&prompt.surface));
    close(&mut koema_comp, &mut shell, &prompt);
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&panel.surface));
}

/// Nor does a menu of the bar, still within reach, take it.
#[test]
fn a_menu_of_the_bar_does_not_take_it() {
    let mut koema_comp = Headless::new();
    let (mut shell, seat) = connect_shell(&mut koema_comp);
    let bar = open_bar(&mut koema_comp, &mut shell);
    let prompt = open_prompt(&mut koema_comp, &mut shell);
    koema_comp.click(1250.0, 700.0);
    koema_comp.roundtrip(&mut shell);
    let (serial, _) = *shell.events.button_presses.last().expect("the press on the bar");
    let at = (1230, 0, 40, 48);
    let menu = open_menu(&mut koema_comp, &mut shell, &bar, &seat, serial, at, (200, 150));
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&prompt.surface));
    assert!(!shell.events.keyboard_entered.contains(&menu.surface));
}

/// The Menu Iniciar and the Painéis ask for the keyboard on demand: a new window takes it, as
/// does a click outside, which is how they know to close.
#[test]
fn a_panel_still_gives_the_keyboard_away() {
    let mut koema_comp = Headless::new();
    let mut before = koema_comp.open_app(200, 100);
    koema_comp.place(&before, 700, 50);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let _panel = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );
    assert_eq!(
        next_key_goes_to(&mut koema_comp, &mut shell, &mut [&mut before]),
        "shell"
    );
    koema_comp.click(750.0, 100.0);
    assert_eq!(
        next_key_goes_to(&mut koema_comp, &mut shell, &mut [&mut before]),
        "0"
    );
    let _other = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Overlay,
        KeyboardInteractivity::OnDemand,
    );
    assert_eq!(
        next_key_goes_to(&mut koema_comp, &mut shell, &mut [&mut before]),
        "shell"
    );
    let mut opens = koema_comp.open_app(400, 300);
    let apps = &mut [&mut before, &mut opens];
    assert_eq!(next_key_goes_to(&mut koema_comp, &mut shell, apps), "1");
}

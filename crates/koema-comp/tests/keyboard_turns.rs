//! "Koema Comp sem tela": a new window takes the keyboard at its first picture, not as it is made.
//! Until then the keys go where the user sees them go; and one that comes late, after the user went
//! elsewhere, opens behind the window in use and asks for attention.

mod common;

use std::time::{Duration, Instant};

use koema_comp::{
    BTN_LEFT,
    animation::{Clock, monotonic_now},
    screen_reader::ScreenReader,
    shell::RestartPolicy,
    window::WindowElement,
};
use smithay::{
    backend::{input::KeyState, renderer::utils::with_renderer_surface_state},
    input::keyboard::Keycode,
};
use wayland_client::protocol::{wl_compositor, wl_surface::WlSurface};
use wayland_protocols::xdg::{
    activation::v1::client::xdg_activation_v1::XdgActivationV1,
    dialog::v1::client::xdg_wm_dialog_v1::XdgWmDialogV1,
    shell::client::{xdg_surface::XdgSurface, xdg_toplevel::XdgToplevel, xdg_wm_base::XdgWmBase},
};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::Layer, zwlr_layer_surface_v1::KeyboardInteractivity,
};

use common::*;

const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
const KEY_LEFTSHIFT: Keycode = Keycode::new(42 + 8);
const KEY_ESC: Keycode = Keycode::new(1 + 8);
const KEY_TAB: Keycode = Keycode::new(15 + 8);
const KEY_A: Keycode = Keycode::new(30 + 8);
const KEY_D: Keycode = Keycode::new(32 + 8);
const KEY_F: Keycode = Keycode::new(33 + 8);
const KEY_F4: Keycode = Keycode::new(62 + 8);
const KEY_T: Keycode = Keycode::new(20 + 8);
const TOGGLE_TILING: [Keycode; 2] = [KEY_LEFTALT, KEY_T];
const MONOCLE: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTSHIFT, KEY_F];
const STACK_NEW_WINDOWS: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_A];
/// Creates an Área de Trabalho after the last and shows it, in the window mode.
const NEW_WORKSPACE: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_D];
const PREVIOUS_WORKSPACE: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFT];
const ALT_TAB: &str = "[shortcuts]\nswitch_windows = \"Alt+Tab\"\n";
/// evdev code of the letter typed.
const LETTER: u32 = 30;
const NOBODY: [usize; 0] = [];

/// A window of a new app that has not drawn yet.
fn undrawn(koema_comp: &mut Headless) -> App {
    let client = koema_comp.connect();
    koema_comp.open_undrawn_on(client, |_, _, _| {})
}

fn draw(koema_comp: &mut Headless, app: &mut App) {
    koema_comp.redraw(app, 300, 200);
}

/// The window in use of most tests: open at 100,100, with the keyboard.
fn in_use(koema_comp: &mut Headless) -> App {
    let app = koema_comp.open_app(300, 200);
    koema_comp.place(&app, 100, 100);
    app
}

/// The user clicks on `app`, placed at 100,100, where nothing covers it.
fn click_on(koema_comp: &mut Headless, app: &mut App) {
    koema_comp.click(110.0, 280.0);
    koema_comp.roundtrip(&mut app.client);
}

/// Types a letter and says which of `apps` got it.
fn typed_goes_to(koema_comp: &mut Headless, apps: &mut [&mut App]) -> Vec<usize> {
    koema_comp.sync(apps);
    apps.iter_mut().for_each(|app| app.client.events.keys.clear());
    koema_comp.type_key(LETTER);
    koema_comp.sync(apps);
    let got = apps.iter().enumerate();
    got.filter(|(_, app)| !app.client.events.keys.is_empty())
        .map(|(index, _)| index)
        .collect()
}

#[track_caller]
fn assert_focused(koema_comp: &Headless, app: &App) {
    let window = koema_comp.window(app);
    assert_eq!(
        koema_comp.state.focused_window().as_ref(),
        Some(&window),
        "the keyboard"
    );
    assert!(window.is_activated(), "it looks active");
    assert!(!window.asks_attention());
}

/// `late` opened without the keyboard: right behind `active`, asking for attention.
#[track_caller]
fn assert_left_behind(koema_comp: &Headless, late: &App, active: &App) {
    assert_focused(koema_comp, active);
    let (late, active) = (koema_comp.window(late), koema_comp.window(active));
    assert!(late.asks_attention(), "it asks for attention");
    assert!(!late.is_activated());
    let place = |window: &WindowElement| koema_comp.stacking().iter().position(|w| w == window);
    assert!(place(&late) < place(&active), "it is behind the window in use");
}

/// The token of a launch: the Koema Shell asks for it as an app is chosen in the Menu Iniciar.
fn launch(koema_comp: &mut Headless, shell: &mut TestClient) -> String {
    let activation: XdgActivationV1 = shell.bind(1);
    let token = activation.get_activation_token(&shell.qh, ());
    token.commit();
    koema_comp.roundtrip(shell);
    shell.events.activation_token.take().expect("a token")
}

fn use_token(koema_comp: &mut Headless, app: &mut App, token: String) {
    let activation: XdgActivationV1 = app.client.bind(1);
    activation.activate(token, &app.surface);
    koema_comp.roundtrip(&mut app.client);
}

/// Another window of the connection of an app, not drawn yet.
struct Second {
    surface: WlSurface,
    xdg_surface: XdgSurface,
    /// Its first configure: the parent gets some too, on the same connection.
    configured: u32,
    window: WindowElement,
}

fn second_window(koema_comp: &mut Headless, app: &mut App, modal_of: Option<&XdgToplevel>) -> Second {
    let c = &app.client;
    let compositor: wl_compositor::WlCompositor = c.bind(6);
    let wm_base: XdgWmBase = c.bind(6);
    let surface = compositor.create_surface(&c.qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &c.qh, ());
    let toplevel = xdg_surface.get_toplevel(&c.qh, ());
    if let Some(parent) = modal_of {
        toplevel.set_parent(Some(parent));
        let manager: XdgWmDialogV1 = c.bind(1);
        manager.get_xdg_dialog(&toplevel, &c.qh, ()).set_modal();
    }
    let before = koema_comp.stacking();
    surface.commit();
    koema_comp.roundtrip(&mut app.client);
    let mut windows = koema_comp.stacking().into_iter();
    let window = windows.find(|w| !before.contains(w)).expect("a window");
    let configured = *app.client.events.xdg_configures.last().unwrap();
    Second {
        surface,
        xdg_surface,
        configured,
        window,
    }
}

fn draw_second(koema_comp: &mut Headless, app: &mut App, second: &Second) {
    second.xdg_surface.ack_configure(second.configured);
    let buffer = app.client.shm_buffer(&app.shm, 80, 60);
    second.surface.attach(Some(&buffer), 0, 0);
    second.surface.commit();
    koema_comp.roundtrip(&mut app.client);
}

fn close(koema_comp: &mut Headless, app: &mut App) {
    app.toplevel.destroy();
    app.xdg_surface.destroy();
    app.surface.destroy();
    koema_comp.roundtrip(&mut app.client);
}

/// The Menu Iniciar: a Painel that takes the keyboard as it shows.
fn open_menu_iniciar(koema_comp: &mut Headless, shell: &mut TestClient) -> Bar {
    open_panel(koema_comp, shell, Layer::Top, KeyboardInteractivity::OnDemand)
}

fn close_bar(koema_comp: &mut Headless, shell: &mut TestClient, bar: Bar) {
    bar.layer.destroy();
    bar.surface.destroy();
    koema_comp.roundtrip(shell);
}

// the first picture

#[test]
fn a_window_never_drawn_does_not_get_the_keys() {
    let mut koema_comp = Headless::new();
    let mut seen = in_use(&mut koema_comp);
    let mut never = undrawn(&mut koema_comp);

    let got = typed_goes_to(&mut koema_comp, &mut [&mut seen, &mut never]);

    assert_eq!(got, [0]);
    assert_focused(&koema_comp, &seen);
    assert!(!koema_comp.window(&never).is_activated());
}

#[test]
fn its_first_picture_gives_a_window_the_keyboard() {
    let mut koema_comp = Headless::new();
    let mut seen = in_use(&mut koema_comp);
    let mut new = undrawn(&mut koema_comp);

    draw(&mut koema_comp, &mut new);

    let got = typed_goes_to(&mut koema_comp, &mut [&mut seen, &mut new]);
    assert_eq!(got, [1]);
    assert_focused(&koema_comp, &new);
}

#[test]
fn of_two_windows_the_last_made_has_the_keyboard_whichever_draws_first() {
    for first_made_draws_first in [true, false] {
        let mut koema_comp = Headless::new();
        let _seen = in_use(&mut koema_comp);
        let (mut a, mut b) = (undrawn(&mut koema_comp), undrawn(&mut koema_comp));
        if first_made_draws_first {
            draw(&mut koema_comp, &mut a);
            assert_focused(&koema_comp, &a);
            draw(&mut koema_comp, &mut b);
            assert_focused(&koema_comp, &b);
        } else {
            draw(&mut koema_comp, &mut b);
            draw(&mut koema_comp, &mut a);
            assert_left_behind(&koema_comp, &a, &b);
        }
    }
}

/// Two first pictures read at once: the keyboard goes once, to the last. The other hears of no
/// keyboard that only passes by, and is not told that it looks active for that moment.
#[test]
fn of_two_first_pictures_read_at_once_only_the_last_hears_of_the_keyboard() {
    let mut koema_comp = Headless::new();
    let mut seen = in_use(&mut koema_comp);
    let mut app = undrawn(&mut koema_comp);
    let second = second_window(&mut koema_comp, &mut app, None);
    let first = koema_comp.window(&app);
    let (entered, configures) = heard(&app);
    let old = heard(&seen);

    let serial = app.client.events.xdg_configures[0];
    app.xdg_surface.ack_configure(serial);
    let buffer = app.client.shm_buffer(&app.shm, 300, 200);
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    draw_second(&mut koema_comp, &mut app, &second);
    koema_comp.roundtrip(&mut seen.client);

    assert_eq!(koema_comp.state.focused_window().as_ref(), Some(&second.window));
    assert!(second.window.is_activated() && !first.is_activated());
    assert_eq!(&app.client.events.keyboard_entered[entered..], std::slice::from_ref(&second.surface));
    assert_eq!(app.client.events.xdg_configures.len(), configures + 1, "the one with the keyboard");
    assert_eq!(heard(&seen), (old.0, old.1 + 1), "the old window, active no more");
}

#[test]
fn a_click_on_the_window_in_use_leaves_the_late_one_behind() {
    let mut koema_comp = Headless::new();
    let mut seen = in_use(&mut koema_comp);
    let mut late = undrawn(&mut koema_comp);

    click_on(&mut koema_comp, &mut seen);
    draw(&mut koema_comp, &mut late);

    assert_left_behind(&koema_comp, &late, &seen);
}

#[test]
fn a_window_that_closes_does_not_give_the_keyboard_to_one_not_drawn() {
    let mut koema_comp = Headless::new();
    let mut under = in_use(&mut koema_comp);
    let mut front = koema_comp.open_app(300, 200);
    let mut never = undrawn(&mut koema_comp);

    close(&mut koema_comp, &mut front);
    let got = typed_goes_to(&mut koema_comp, &mut [&mut under, &mut never]);
    assert_eq!(got, [0]);

    close(&mut koema_comp, &mut under);
    assert_eq!(
        koema_comp.state.focused_window(),
        None,
        "only one not drawn is left"
    );
    draw(&mut koema_comp, &mut never);
    assert_focused(&koema_comp, &never);
}

#[test]
fn a_window_that_draws_and_leaves_at_once_never_has_the_keyboard() {
    for closes in [true, false] {
        let mut koema_comp = Headless::new();
        let seen = in_use(&mut koema_comp);
        let mut gone = undrawn(&mut koema_comp);
        let serial = *gone.client.events.xdg_configures.last().unwrap();
        gone.xdg_surface.ack_configure(serial);
        let buffer = gone.client.shm_buffer(&gone.shm, 300, 200);
        gone.surface.attach(Some(&buffer), 0, 0);
        gone.surface.commit();
        if closes {
            close(&mut koema_comp, &mut gone);
        } else {
            gone.toplevel.set_minimized();
            koema_comp.roundtrip(&mut gone.client);
        }
        assert_focused(&koema_comp, &seen);
    }
}

// nobody has the keyboard

#[test]
fn with_nobody_at_the_keyboard_the_first_picture_takes_it_whatever_was_clicked() {
    let mut koema_comp = Headless::new();
    let mut seen = in_use(&mut koema_comp);
    let mut a = undrawn(&mut koema_comp);
    let mut b = undrawn(&mut koema_comp);
    click_on(&mut koema_comp, &mut seen);
    close(&mut koema_comp, &mut seen);

    draw(&mut koema_comp, &mut a);
    assert_focused(&koema_comp, &a);
    // sent away by the same click: it does not take the keyboard from the one in use now
    draw(&mut koema_comp, &mut b);
    assert_left_behind(&koema_comp, &b, &a);
}

#[test]
fn a_window_launched_before_the_user_went_to_the_empty_desktop_gets_the_keyboard() {
    for new_area in [true, false] {
        let mut koema_comp = Headless::new();
        let mut shell = koema_comp.connect_shell();
        let _seen = in_use(&mut koema_comp);
        let token = launch(&mut koema_comp, &mut shell);
        if new_area {
            koema_comp.chord(&NEW_WORKSPACE);
        } else {
            koema_comp.click(1000.0, 600.0);
        }
        assert_eq!(koema_comp.state.focused_window(), None);

        let mut late = undrawn(&mut koema_comp);
        use_token(&mut koema_comp, &mut late, token);
        draw(&mut koema_comp, &mut late);
        assert_focused(&koema_comp, &late);
    }
}

// the launch token

/// When a program uses its token: before its first picture, in the same write, or in a later one.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Uses {
    Before,
    SameWrite,
    LaterWrite,
}

const ORDERS: [Uses; 3] = [Uses::Before, Uses::SameWrite, Uses::LaterWrite];

fn draw_and_use(koema_comp: &mut Headless, app: &mut App, token: String, uses: Uses) {
    // no time passes between the two, however busy the machine
    koema_comp.state.clock = Clock::Fixed(monotonic_now());
    let activation: XdgActivationV1 = app.client.bind(1);
    if uses == Uses::Before {
        activation.activate(token, &app.surface);
        koema_comp.roundtrip(&mut app.client);
        draw(koema_comp, app);
    } else {
        let serial = *app.client.events.xdg_configures.last().unwrap();
        app.xdg_surface.ack_configure(serial);
        let buffer = app.client.shm_buffer(&app.shm, 300, 200);
        app.surface.attach(Some(&buffer), 0, 0);
        app.surface.commit();
        if uses == Uses::LaterWrite {
            // Koema Comp reads the picture alone and goes round its loop
            app.client.conn.flush().unwrap();
            koema_comp.dispatch();
        }
        activation.activate(token, &app.surface);
        koema_comp.roundtrip(&mut app.client);
    }
    koema_comp.state.clock = Clock::Off;
}

#[test]
fn launched_and_then_given_up_for_a_click_it_opens_behind_whenever_it_uses_its_token() {
    for (uses, tiling) in ORDERS.into_iter().flat_map(|uses| [(uses, false), (uses, true)]) {
        let mut koema_comp = Headless::new();
        if tiling {
            koema_comp.chord(&TOGGLE_TILING);
        }
        let mut shell = koema_comp.connect_shell();
        let mut seen = koema_comp.open_app(300, 200);
        if !tiling {
            koema_comp.place(&seen, 100, 100);
        }
        let token = launch(&mut koema_comp, &mut shell);
        let at = koema_comp.geometry(&seen).loc;
        koema_comp.click(at.x as f64 + 10.0, at.y as f64 + 100.0);
        let mut late = undrawn(&mut koema_comp);

        draw_and_use(&mut koema_comp, &mut late, token, uses);
        // the other one draws the size the layout asks it
        if tiling {
            settle(&mut koema_comp, &mut [&mut seen, &mut late]);
        }

        let got = typed_goes_to(&mut koema_comp, &mut [&mut seen, &mut late]);
        assert_eq!(got, [0], "{uses:?}, tiling: {tiling}");
        assert_left_behind(&koema_comp, &late, &seen);
    }
}

#[test]
fn a_token_used_late_changes_nothing_for_a_third_window() {
    for uses in ORDERS {
        let mut koema_comp = Headless::new();
        let mut shell = koema_comp.connect_shell();
        let mut seen = in_use(&mut koema_comp);
        let token = launch(&mut koema_comp, &mut shell);
        click_on(&mut koema_comp, &mut seen);
        let mut third = undrawn(&mut koema_comp);
        let mut late = undrawn(&mut koema_comp);

        draw_and_use(&mut koema_comp, &mut late, token, uses);
        assert_left_behind(&koema_comp, &late, &seen);
        draw(&mut koema_comp, &mut third);

        assert_focused(&koema_comp, &third);
    }
}

/// A window that took the keyboard at its first picture, though launched before the click on the
/// one in use, which its token, not used yet, would tell.
fn drawn_before_its_token(koema_comp: &mut Headless) -> (App, App, String) {
    koema_comp.state.clock = Clock::Fixed(monotonic_now());
    let mut shell = koema_comp.connect_shell();
    let mut seen = in_use(koema_comp);
    let token = launch(koema_comp, &mut shell);
    click_on(koema_comp, &mut seen);
    let mut late = undrawn(koema_comp);
    draw(koema_comp, &mut late);
    assert_focused(koema_comp, &late);
    (seen, late, token)
}

fn time_passes(koema_comp: &mut Headless, millis: u64) {
    let now = koema_comp.state.clock.now().unwrap();
    koema_comp.state.clock = Clock::Fixed(now + Duration::from_millis(millis));
}

#[test]
fn a_token_used_long_after_the_picture_takes_the_keyboard_from_nobody() {
    let mut koema_comp = Headless::new();
    let (seen, mut late, token) = drawn_before_its_token(&mut koema_comp);
    time_passes(&mut koema_comp, 99);
    use_token(&mut koema_comp, &mut late, token);
    assert_left_behind(&koema_comp, &late, &seen);

    let mut koema_comp = Headless::new();
    let (_seen, mut late, token) = drawn_before_its_token(&mut koema_comp);
    time_passes(&mut koema_comp, 101);
    use_token(&mut koema_comp, &mut late, token);
    assert_focused(&koema_comp, &late);
}

#[test]
fn a_token_used_after_a_key_or_a_click_takes_the_keyboard_from_nobody() {
    for key in [true, false] {
        let mut koema_comp = Headless::new();
        let (_seen, mut late, token) = drawn_before_its_token(&mut koema_comp);
        let at = koema_comp.geometry(&late).loc;
        if key {
            koema_comp.type_key(LETTER);
        } else {
            koema_comp.click(at.x as f64 + 10.0, at.y as f64 + 100.0);
        }
        use_token(&mut koema_comp, &mut late, token);
        assert_focused(&koema_comp, &late);
    }

    // on a bar that takes no keyboard, which is an act all the same
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    let no_keyboard = KeyboardInteractivity::None;
    let _bar = open_panel(&mut koema_comp, &mut shell, Layer::Top, no_keyboard);
    let (_seen, mut late, token) = drawn_before_its_token(&mut koema_comp);
    // it is at the bottom left
    koema_comp.click(5.0, f64::from(OUTPUT_SIZE.1) - 5.0);
    use_token(&mut koema_comp, &mut late, token);
    assert_focused(&koema_comp, &late);

    // chosen by a command, with no key or button
    let mut koema_comp = Headless::new();
    let (_seen, mut late, token) = drawn_before_its_token(&mut koema_comp);
    let number = koema_comp.window(&late).number();
    let request = format!(r#"{{"command":"focus-window","window":{number}}}"#);
    let answer = koema_comp::query::answer(&mut koema_comp.state, request.as_bytes());
    assert!(answer.starts_with(br#"{"ok""#));
    use_token(&mut koema_comp, &mut late, token);
    assert_focused(&koema_comp, &late);

    // the pointer going over it is no use of it
    let mut koema_comp = Headless::new();
    let (seen, mut late, token) = drawn_before_its_token(&mut koema_comp);
    koema_comp.motion(600.0, 350.0);
    use_token(&mut koema_comp, &mut late, token);
    assert_left_behind(&koema_comp, &late, &seen);
}

#[test]
fn a_late_token_also_takes_back_the_keyboard_a_window_only_waits_for() {
    let mut koema_comp = Headless::new();
    koema_comp.state.clock = Clock::Fixed(monotonic_now());
    let mut shell = koema_comp.connect_shell();
    let mut seen = in_use(&mut koema_comp);
    let token = launch(&mut koema_comp, &mut shell);
    // a button held on the one in use, after the launch
    koema_comp.motion(110.0, 280.0);
    koema_comp.press(BTN_LEFT);
    let mut late = undrawn(&mut koema_comp);
    draw(&mut koema_comp, &mut late);
    use_token(&mut koema_comp, &mut late, token);

    koema_comp.release(BTN_LEFT);
    koema_comp.roundtrip(&mut seen.client);

    assert_left_behind(&koema_comp, &late, &seen);
}

#[test]
fn only_the_first_token_used_after_the_picture_counts() {
    let mut koema_comp = Headless::new();
    let (_seen, mut late, token) = drawn_before_its_token(&mut koema_comp);
    let own = launch(&mut koema_comp, &mut late.client);
    use_token(&mut koema_comp, &mut late, own);
    assert_focused(&koema_comp, &late);

    use_token(&mut koema_comp, &mut late, token);
    assert_focused(&koema_comp, &late);
}

#[test]
fn a_panel_that_a_late_token_would_not_have_moved_has_the_keyboard_back() {
    for uses in ORDERS {
        let mut koema_comp = Headless::new();
        let mut shell = koema_comp.connect_shell();
        let mut seen = in_use(&mut koema_comp);
        let token = launch(&mut koema_comp, &mut shell);
        click_on(&mut koema_comp, &mut seen);
        let menu = open_menu_iniciar(&mut koema_comp, &mut shell);
        let mut late = undrawn(&mut koema_comp);

        koema_comp.sync(&mut [&mut seen]);
        let old = heard(&seen).0;
        draw_and_use(&mut koema_comp, &mut late, token, uses);
        koema_comp.sync(&mut [&mut seen]);

        assert_eq!(heard(&seen).0, old, "{uses:?}: the keyboard passed by the old window");
        assert_eq!(
            koema_comp.state.focused_window(),
            None,
            "{uses:?}: the Painel has it"
        );
        // under the Painel already, not only once it closes
        let (old, new) = (koema_comp.window(&seen), koema_comp.window(&late));
        assert!(old.is_activated() && !new.is_activated(), "{uses:?}: the old one looks active");
        assert_eq!(koema_comp.stacking().last(), Some(&old), "{uses:?}: and is in front");
        assert!(koema_comp.window(&late).asks_attention());
        close_bar(&mut koema_comp, &mut shell, menu);
        assert_focused(&koema_comp, &seen);
    }
}

#[test]
fn two_launches_give_the_keyboard_to_the_last_whatever_the_order_of_their_windows() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    let _seen = in_use(&mut koema_comp);
    let first = launch(&mut koema_comp, &mut shell);
    let second = launch(&mut koema_comp, &mut shell);
    // the last launched makes its window first
    let mut b = undrawn(&mut koema_comp);
    let mut a = undrawn(&mut koema_comp);

    use_token(&mut koema_comp, &mut b, second);
    draw(&mut koema_comp, &mut b);
    use_token(&mut koema_comp, &mut a, first);
    draw(&mut koema_comp, &mut a);

    assert_left_behind(&koema_comp, &a, &b);
}

/// Waits for the 10 s a token is good for.
#[test]
fn an_expired_token_still_says_when_the_program_was_launched() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    let mut seen = in_use(&mut koema_comp);
    let token = launch(&mut koema_comp, &mut shell);
    click_on(&mut koema_comp, &mut seen);
    std::thread::sleep(Duration::from_millis(10_100));
    // a token made meanwhile does not make Koema Comp forget it
    launch(&mut koema_comp, &mut shell);
    let mut late = undrawn(&mut koema_comp);

    use_token(&mut koema_comp, &mut late, token);
    draw(&mut koema_comp, &mut late);

    assert_left_behind(&koema_comp, &late, &seen);
}

#[test]
fn a_token_the_program_asked_for_itself_after_the_click_does_not_help_it() {
    let mut koema_comp = Headless::new();
    let mut seen = in_use(&mut koema_comp);
    let mut late = undrawn(&mut koema_comp);
    click_on(&mut koema_comp, &mut seen);

    let own = launch(&mut koema_comp, &mut late.client);
    use_token(&mut koema_comp, &mut late, own);
    draw(&mut koema_comp, &mut late);

    assert_left_behind(&koema_comp, &late, &seen);
}

#[test]
fn a_window_about_to_draw_does_not_flash_in_the_bar_for_its_own_token() {
    let mut koema_comp = Headless::new();
    let _seen = in_use(&mut koema_comp);
    let mut new = undrawn(&mut koema_comp);

    // GTK 4 does so some milliseconds before its first picture
    let own = launch(&mut koema_comp, &mut new.client);
    use_token(&mut koema_comp, &mut new, own);

    assert!(!koema_comp.window(&new).asks_attention());
    draw(&mut koema_comp, &mut new);
    assert_focused(&koema_comp, &new);
}

#[test]
fn an_open_window_launched_again_comes_at_once_but_not_after_a_click_elsewhere() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    let mut open = koema_comp.open_app(300, 200);
    koema_comp.place(&open, 700, 100);
    let mut seen = in_use(&mut koema_comp);

    let token = launch(&mut koema_comp, &mut shell);
    use_token(&mut koema_comp, &mut open, token);
    assert_focused(&koema_comp, &open);

    let token = launch(&mut koema_comp, &mut shell);
    click_on(&mut koema_comp, &mut seen);
    use_token(&mut koema_comp, &mut open, token);
    assert_focused(&koema_comp, &seen);
    assert!(koema_comp.window(&open).asks_attention());
}

/// What `app` heard of the focus: the times it got the keyboard, and its configures.
fn heard(app: &App) -> (usize, usize) {
    let events = &app.client.events;
    (events.keyboard_entered.len(), events.xdg_configures.len())
}

/// A token used right after the first picture, as a program held up there would.
#[test]
fn a_token_that_changes_nothing_moves_nothing() {
    let mut koema_comp = Headless::new();
    koema_comp.state.clock = Clock::Fixed(monotonic_now());
    let mut shell = koema_comp.connect_shell();
    let mut seen = in_use(&mut koema_comp);
    let token = launch(&mut koema_comp, &mut shell);
    let mut late = undrawn(&mut koema_comp);
    draw(&mut koema_comp, &mut late);
    koema_comp.sync(&mut [&mut seen, &mut late]);
    let (old, new) = (heard(&seen), heard(&late));

    use_token(&mut koema_comp, &mut late, token);
    koema_comp.sync(&mut [&mut seen, &mut late]);

    assert_eq!(heard(&seen), old, "the old window");
    assert_eq!(heard(&late), new, "the new window");
    assert_focused(&koema_comp, &late);
}

#[test]
fn a_token_that_changes_nothing_still_lets_a_window_launched_after_it_come() {
    for uses in ORDERS {
        let mut koema_comp = Headless::new();
        let mut shell = koema_comp.connect_shell();
        let _seen = in_use(&mut koema_comp);
        let token = launch(&mut koema_comp, &mut shell);
        let mut third = undrawn(&mut koema_comp);
        let mut late = undrawn(&mut koema_comp);
        draw_and_use(&mut koema_comp, &mut late, token, uses);
        assert_focused(&koema_comp, &late);

        draw(&mut koema_comp, &mut third);

        assert_focused(&koema_comp, &third);
    }
}

#[test]
fn a_token_that_changes_nothing_leaves_the_monocle_ended() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    let (mut other, mut seen) = in_monocle(&mut koema_comp);
    koema_comp.state.clock = Clock::Fixed(monotonic_now());
    let token = launch(&mut koema_comp, &mut shell);
    let mut new = undrawn(&mut koema_comp);
    settle(&mut koema_comp, &mut [&mut other]);
    koema_comp.redraw_at_configured_size(&mut new);
    settle(&mut koema_comp, &mut [&mut seen, &mut other]);
    assert_focused(&koema_comp, &new);

    use_token(&mut koema_comp, &mut new, token);
    settle(&mut koema_comp, &mut [&mut other, &mut seen, &mut new]);
    // whatever the layout waits for is over
    time_passes(&mut koema_comp, 301);
    koema_comp.dispatch();

    assert_focused(&koema_comp, &new);
    for app in [&other, &seen, &new] {
        assert!(!koema_comp.window(app).behind_monocle());
    }
}

#[test]
fn a_panel_opened_since_the_launch_has_the_keyboard_whenever_the_token_is_used() {
    for uses in ORDERS {
        let mut koema_comp = Headless::new();
        let mut shell = koema_comp.connect_shell();
        let mut seen = in_use(&mut koema_comp);
        let token = launch(&mut koema_comp, &mut shell);
        let menu = open_menu_iniciar(&mut koema_comp, &mut shell);
        let mut late = undrawn(&mut koema_comp);

        koema_comp.sync(&mut [&mut seen]);
        let old = heard(&seen).0;
        draw_and_use(&mut koema_comp, &mut late, token, uses);
        koema_comp.sync(&mut [&mut seen]);

        assert_eq!(heard(&seen).0, old, "{uses:?}: the keyboard passed by the old window");
        assert_eq!(
            koema_comp.state.focused_window(),
            None,
            "{uses:?}: the Painel has it"
        );
        assert!(koema_comp.window(&late).asks_attention());
        close_bar(&mut koema_comp, &mut shell, menu);
        assert_focused(&koema_comp, &late);
    }
}

/// How the Menu Iniciar goes between the first picture and the token.
#[derive(Debug, Clone, Copy)]
enum Goes {
    Hides,
    LetsTheKeyboardGo,
    Closes,
    /// Its surface stays, with no role.
    ClosesTheLayerAlone,
    /// Its layer stays, with no surface.
    ClosesTheSurfaceAlone,
}

#[test]
fn a_late_token_gives_the_keyboard_to_no_panel_that_hid_meanwhile() {
    use Goes::*;
    let ways = [
        Hides,
        LetsTheKeyboardGo,
        Closes,
        ClosesTheLayerAlone,
        ClosesTheSurfaceAlone,
    ];
    for (goes, clicked) in ways.into_iter().flat_map(|goes| [(goes, true), (goes, false)]) {
        eprintln!("{goes:?}, clicked {clicked}");
        let mut koema_comp = Headless::new();
        koema_comp.state.clock = Clock::Fixed(monotonic_now());
        let mut shell = koema_comp.connect_shell();
        let mut seen = in_use(&mut koema_comp);
        let token = launch(&mut koema_comp, &mut shell);
        if clicked {
            click_on(&mut koema_comp, &mut seen);
        }
        let menu = open_menu_iniciar(&mut koema_comp, &mut shell);
        let mut late = undrawn(&mut koema_comp);
        draw(&mut koema_comp, &mut late);
        assert_focused(&koema_comp, &late);
        match goes {
            Hides => menu.surface.attach(None, 0, 0),
            LetsTheKeyboardGo => menu.layer.set_keyboard_interactivity(KeyboardInteractivity::None),
            Closes | ClosesTheLayerAlone => menu.layer.destroy(),
            ClosesTheSurfaceAlone => {}
        }
        match goes {
            Hides | LetsTheKeyboardGo => menu.surface.commit(),
            Closes | ClosesTheSurfaceAlone => menu.surface.destroy(),
            ClosesTheLayerAlone => {}
        }
        koema_comp.roundtrip(&mut shell);

        use_token(&mut koema_comp, &mut late, token);

        assert_focused(&koema_comp, if clicked { &seen } else { &late });
    }
}

/// With the old window gone, nobody is there to have the keyboard back.
#[test]
fn a_token_used_after_the_old_window_closed_moves_nothing() {
    let mut koema_comp = Headless::new();
    let (mut seen, mut late, token) = drawn_before_its_token(&mut koema_comp);
    close(&mut koema_comp, &mut seen);
    koema_comp.sync(&mut [&mut late]);
    let before = heard(&late);

    use_token(&mut koema_comp, &mut late, token);
    koema_comp.sync(&mut [&mut late]);

    assert_eq!(heard(&late), before);
    assert_focused(&koema_comp, &late);
}

#[test]
fn a_token_takes_the_keyboard_from_no_panel_opened_after_the_picture() {
    let mut koema_comp = Headless::new();
    let (_seen, mut late, token) = drawn_before_its_token(&mut koema_comp);
    let mut shell = koema_comp.connect_shell();
    let menu = open_menu_iniciar(&mut koema_comp, &mut shell);

    use_token(&mut koema_comp, &mut late, token);

    let focus = koema_comp.state.seat.get_keyboard().unwrap().current_focus();
    assert!(focus.is_some() && koema_comp.state.focused_window().is_none());
    close_bar(&mut koema_comp, &mut shell, menu);
    assert_focused(&koema_comp, &late);
}

// the same program

#[test]
fn a_click_on_a_splash_does_not_send_its_main_window_away() {
    for made_before_the_click in [true, false] {
        let mut koema_comp = Headless::new();
        let mut shell = koema_comp.connect_shell();
        let _seen = koema_comp.open_app(300, 200);
        let token = launch(&mut koema_comp, &mut shell);
        let mut splash = in_use(&mut koema_comp);
        let main = made_before_the_click.then(|| second_window(&mut koema_comp, &mut splash, None));
        click_on(&mut koema_comp, &mut splash);
        let main = main.unwrap_or_else(|| second_window(&mut koema_comp, &mut splash, None));
        let activation: XdgActivationV1 = splash.client.bind(1);
        activation.activate(token, &main.surface);

        draw_second(&mut koema_comp, &mut splash, &main);

        assert_eq!(koema_comp.state.focused_window(), Some(main.window));
    }
}

#[test]
fn a_click_on_a_window_of_the_same_program_counts_until_the_next_act() {
    let mut koema_comp = Headless::new();
    let mut other = koema_comp.open_app(300, 200);
    koema_comp.place(&other, 700, 100);
    let mut splash = in_use(&mut koema_comp);
    let main = second_window(&mut koema_comp, &mut splash, None);
    click_on(&mut koema_comp, &mut splash);
    koema_comp.click(710.0, 280.0);
    koema_comp.roundtrip(&mut other.client);

    draw_second(&mut koema_comp, &mut splash, &main);

    assert_focused(&koema_comp, &other);
    assert!(main.window.asks_attention());
}

#[test]
fn the_modal_dialog_of_the_window_in_use_takes_the_keyboard_at_its_picture() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    let mut other = koema_comp.open_app(300, 200);
    koema_comp.place(&other, 700, 100);
    let mut parent = in_use(&mut koema_comp);
    let toplevel = parent.toplevel.clone();
    let dialog = second_window(&mut koema_comp, &mut parent, Some(&toplevel));
    assert_focused(&koema_comp, &parent);

    // away and back, not by a click on it: only that it is its dialog counts
    koema_comp.click(710.0, 280.0);
    koema_comp.roundtrip(&mut other.client);
    let token = launch(&mut koema_comp, &mut shell);
    use_token(&mut koema_comp, &mut parent, token);
    assert_focused(&koema_comp, &parent);

    draw_second(&mut koema_comp, &mut parent, &dialog);
    assert_eq!(koema_comp.state.focused_window(), Some(dialog.window));
}

// who holds the keyboard

#[test]
fn a_panel_opened_after_the_launch_keeps_the_keyboard_and_the_window_gets_it_after() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    let mut seen = in_use(&mut koema_comp);
    let menu = open_menu_iniciar(&mut koema_comp, &mut shell);
    let token = launch(&mut koema_comp, &mut shell);
    close_bar(&mut koema_comp, &mut shell, menu);
    let menu = open_menu_iniciar(&mut koema_comp, &mut shell);

    let mut late = undrawn(&mut koema_comp);
    use_token(&mut koema_comp, &mut late, token);
    draw(&mut koema_comp, &mut late);

    let got = typed_goes_to(&mut koema_comp, &mut [&mut seen, &mut late]);
    assert_eq!(got, NOBODY);
    assert!(koema_comp.window(&late).asks_attention());
    let front = koema_comp.stacking().last().cloned();
    assert_eq!(front, Some(koema_comp.window(&late)), "it appears");
    close_bar(&mut koema_comp, &mut shell, menu);
    assert_focused(&koema_comp, &late);
}

#[test]
fn another_launch_from_the_menu_open_again_takes_the_keyboard_and_keeps_it() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    let _seen = in_use(&mut koema_comp);
    let first = launch(&mut koema_comp, &mut shell);
    let menu = open_menu_iniciar(&mut koema_comp, &mut shell);
    let mut a = undrawn(&mut koema_comp);
    use_token(&mut koema_comp, &mut a, first);
    draw(&mut koema_comp, &mut a);
    let second = launch(&mut koema_comp, &mut shell);
    let mut b = undrawn(&mut koema_comp);
    use_token(&mut koema_comp, &mut b, second);

    draw(&mut koema_comp, &mut b);

    assert_focused(&koema_comp, &b);
    close_bar(&mut koema_comp, &mut shell, menu);
    assert_focused(&koema_comp, &b);
}

#[test]
fn the_app_in_use_launched_again_from_the_menu_has_the_keyboard_at_once() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    let mut seen = in_use(&mut koema_comp);
    let _menu = open_menu_iniciar(&mut koema_comp, &mut shell);
    let token = launch(&mut koema_comp, &mut shell);

    use_token(&mut koema_comp, &mut seen, token);

    assert_eq!(typed_goes_to(&mut koema_comp, &mut [&mut seen]), [0]);
    assert_focused(&koema_comp, &seen);
}

#[test]
fn the_menu_that_launched_may_hide_at_any_time() {
    // before the window is made, before it draws, after
    for hides in 0..3 {
        let mut koema_comp = Headless::new();
        let mut shell = koema_comp.connect_shell();
        let _seen = in_use(&mut koema_comp);
        let mut menu = Some(open_menu_iniciar(&mut koema_comp, &mut shell));
        let token = launch(&mut koema_comp, &mut shell);
        let mut hide_at = |koema_comp: &mut Headless, shell: &mut TestClient, step| {
            if hides == step {
                close_bar(koema_comp, shell, menu.take().unwrap());
            }
        };
        hide_at(&mut koema_comp, &mut shell, 0);
        let mut new = undrawn(&mut koema_comp);
        use_token(&mut koema_comp, &mut new, token);
        hide_at(&mut koema_comp, &mut shell, 1);
        draw(&mut koema_comp, &mut new);
        hide_at(&mut koema_comp, &mut shell, 2);
        assert_focused(&koema_comp, &new);
    }
}

#[test]
fn a_window_that_opens_by_itself_takes_the_keyboard_from_an_older_panel() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    let _seen = in_use(&mut koema_comp);
    let _menu = open_menu_iniciar(&mut koema_comp, &mut shell);

    let mut new = undrawn(&mut koema_comp);
    draw(&mut koema_comp, &mut new);

    assert_focused(&koema_comp, &new);
}

#[test]
fn a_button_held_down_or_the_switcher_open_holds_the_keyboard_till_its_end() {
    for switcher in [true, false] {
        let mut koema_comp = Headless::new();
        koema_comp.configure("turns-switcher", ALT_TAB);
        let _other = koema_comp.open_app(300, 200);
        let mut seen = in_use(&mut koema_comp);
        if switcher {
            koema_comp.state.key(KEY_LEFTALT, KeyState::Pressed, time());
            koema_comp.chord(&[KEY_TAB]);
        } else {
            koema_comp.motion(110.0, 280.0);
            koema_comp.press(BTN_LEFT);
        }
        // the older one draws last: the newer one is still who gets it
        let (mut a, mut b) = (undrawn(&mut koema_comp), undrawn(&mut koema_comp));
        draw(&mut koema_comp, &mut b);
        draw(&mut koema_comp, &mut a);
        assert_focused(&koema_comp, &seen);

        if switcher {
            koema_comp.chord(&[KEY_ESC]);
            koema_comp.state.key(KEY_LEFTALT, KeyState::Released, time());
        } else {
            koema_comp.release(BTN_LEFT);
        }
        koema_comp.roundtrip(&mut seen.client);
        assert_focused(&koema_comp, &b);
    }
}

/// The dialog was made before the newer window, and draws after it.
#[test]
fn a_modal_dialog_does_not_replace_the_newer_window_that_waits_for_the_button() {
    let mut koema_comp = Headless::new();
    let mut seen = in_use(&mut koema_comp);
    koema_comp.motion(110.0, 280.0);
    koema_comp.press(BTN_LEFT);
    let parent = seen.toplevel.clone();
    let dialog = second_window(&mut koema_comp, &mut seen, Some(&parent));
    let mut new = undrawn(&mut koema_comp);
    draw(&mut koema_comp, &mut new);
    draw_second(&mut koema_comp, &mut seen, &dialog);
    assert_focused(&koema_comp, &seen);

    koema_comp.release(BTN_LEFT);
    koema_comp.roundtrip(&mut seen.client);

    assert_focused(&koema_comp, &new);
    assert!(dialog.window.asks_attention());
    let order = [&seen, &new].map(|app| koema_comp.window(app));
    assert_eq!(
        koema_comp.stacking(),
        [order[0].clone(), dialog.window.clone(), order[1].clone()],
        "the dialog is in front of its parent, behind the new window"
    );
}

/// The newer window closes while the button is still down: the dialog it kept from the keyboard gets
/// it, not the parent under the dialog. From a Menu Iniciar opened meanwhile it gets it after.
#[test]
fn the_modal_dialog_has_the_keyboard_when_the_newer_window_closes_first() {
    for with_menu in [false, true] {
        modal_dialog_after_the_newer_window(with_menu);
    }
}

fn modal_dialog_after_the_newer_window(with_menu: bool) {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    let mut seen = in_use(&mut koema_comp);
    koema_comp.motion(110.0, 280.0);
    koema_comp.press(BTN_LEFT);
    let parent = seen.toplevel.clone();
    let dialog = second_window(&mut koema_comp, &mut seen, Some(&parent));
    let mut new = undrawn(&mut koema_comp);
    draw(&mut koema_comp, &mut new);
    draw_second(&mut koema_comp, &mut seen, &dialog);
    let menu = with_menu.then(|| open_menu_iniciar(&mut koema_comp, &mut shell));
    close(&mut koema_comp, &mut new);
    assert_eq!(
        koema_comp.state.focused_window().is_none(),
        with_menu,
        "the Painel has it"
    );

    koema_comp.release(BTN_LEFT);
    koema_comp.roundtrip(&mut seen.client);

    if let Some(menu) = menu {
        assert_eq!(koema_comp.state.focused_window(), None, "the Painel keeps it");
        close_bar(&mut koema_comp, &mut shell, menu);
    }
    assert_eq!(koema_comp.state.focused_window(), Some(dialog.window));
}

/// The window that waits for the button was open already, behind the one in use: what comes late
/// goes right behind the one in use, and its modal dialog in front of it.
#[test]
fn what_comes_late_is_not_put_behind_an_old_window_that_waits() {
    for modal in [true, false] {
        let mut koema_comp = Headless::new();
        let mut shell = koema_comp.connect_shell();
        let mut old = in_use(&mut koema_comp);
        let mut seen = in_use(&mut koema_comp);
        let parent = seen.toplevel.clone();
        let late = second_window(&mut koema_comp, &mut seen, modal.then_some(&parent));
        koema_comp.motion(110.0, 280.0);
        koema_comp.press(BTN_LEFT);
        assert_focused(&koema_comp, &seen);
        let token = launch(&mut koema_comp, &mut shell);
        use_token(&mut koema_comp, &mut old, token);
        draw_second(&mut koema_comp, &mut seen, &late);

        let [old_window, seen_window] = [&old, &seen].map(|app| koema_comp.window(app));
        let expected = match modal {
            true => [old_window, seen_window, late.window.clone()],
            false => [old_window, late.window.clone(), seen_window],
        };
        assert_eq!(koema_comp.stacking(), expected, "modal: {modal}");
        assert!(late.window.asks_attention());
        koema_comp.release(BTN_LEFT);
        koema_comp.roundtrip(&mut seen.client);
        assert_focused(&koema_comp, &old);
    }
}

/// Kept on top, it opens in front all the same, without the keyboard; a window in tela cheia is
/// never covered.
#[test]
fn a_window_kept_on_top_that_comes_late_opens_in_front() {
    for fullscreen in [false, true] {
        let mut koema_comp = Headless::new();
        let mut seen = in_use(&mut koema_comp);
        let client = koema_comp.connect();
        let mut late = koema_comp.open_undrawn_on(client, |_, _, toplevel| {
            toplevel.set_app_id("org.koema.Onda.MiniPlayer".into());
        });
        if fullscreen {
            seen.toplevel.set_fullscreen(None);
            koema_comp.roundtrip(&mut seen.client);
            koema_comp.redraw(&mut seen, OUTPUT_SIZE.0, OUTPUT_SIZE.1);
        }
        click_on(&mut koema_comp, &mut seen);
        draw(&mut koema_comp, &mut late);

        assert_focused(&koema_comp, &seen);
        let [seen, late] = [&seen, &late].map(|app| koema_comp.window(app));
        assert!(late.is_kept_on_top() && late.asks_attention());
        assert_eq!(seen.is_fullscreen(), fullscreen);
        let expected = if fullscreen { [late, seen] } else { [seen, late] };
        assert_eq!(koema_comp.stacking(), expected, "fullscreen: {fullscreen}");
    }
}

/// The press raises the floor over the new window, and with nobody at the keyboard that is no
/// matter.
#[test]
fn a_window_that_draws_while_the_empty_desktop_is_pressed_has_the_keyboard() {
    let mut koema_comp = Headless::new();
    let _seen = in_use(&mut koema_comp);
    let mut new = undrawn(&mut koema_comp);
    koema_comp.motion(1000.0, 600.0);
    koema_comp.press(BTN_LEFT);
    draw(&mut koema_comp, &mut new);
    koema_comp.release(BTN_LEFT);
    koema_comp.roundtrip(&mut new.client);
    assert_focused(&koema_comp, &new);
}

/// Nor is it for the main window of the splash pressed, or the modal dialog of the window pressed.
#[test]
fn a_window_that_draws_while_its_splash_or_its_parent_is_pressed_has_the_keyboard() {
    let takes = [false, true].map(|modal| {
        let mut koema_comp = Headless::new();
        let mut first = in_use(&mut koema_comp);
        let toplevel = first.toplevel.clone();
        let second = second_window(&mut koema_comp, &mut first, modal.then_some(&toplevel));
        koema_comp.motion(110.0, 280.0);
        koema_comp.press(BTN_LEFT);
        draw_second(&mut koema_comp, &mut first, &second);
        koema_comp.release(BTN_LEFT);
        koema_comp.roundtrip(&mut first.client);
        koema_comp.state.focused_window() == Some(second.window)
    });
    assert_eq!(takes, [true, true], "of the splash, of the parent");
}

#[test]
fn a_window_chosen_in_the_switcher_wins_over_the_one_that_drew_meanwhile() {
    let mut koema_comp = Headless::new();
    koema_comp.configure("turns-chosen", ALT_TAB);
    let mut other = koema_comp.open_app(300, 200);
    let _seen = in_use(&mut koema_comp);
    koema_comp.state.key(KEY_LEFTALT, KeyState::Pressed, time());
    koema_comp.chord(&[KEY_TAB]);
    let mut new = undrawn(&mut koema_comp);
    draw(&mut koema_comp, &mut new);

    koema_comp.state.key(KEY_LEFTALT, KeyState::Released, time());
    koema_comp.roundtrip(&mut other.client);

    assert_focused(&koema_comp, &other);
    assert!(koema_comp.window(&new).asks_attention(), "passed over");
}

#[test]
fn behind_the_password_window_the_newest_drawn_waits_for_it() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    let mut seen = in_use(&mut koema_comp);
    let exclusive = KeyboardInteractivity::Exclusive;
    let prompt = open_panel(&mut koema_comp, &mut shell, Layer::Overlay, exclusive);
    let (mut a, mut b) = (undrawn(&mut koema_comp), undrawn(&mut koema_comp));
    draw(&mut koema_comp, &mut b);
    draw(&mut koema_comp, &mut a);
    let got = typed_goes_to(&mut koema_comp, &mut [&mut seen, &mut a, &mut b]);
    assert_eq!(got, NOBODY);

    close_bar(&mut koema_comp, &mut shell, prompt);

    assert_focused(&koema_comp, &b);
}

// off the screen

#[test]
fn minimised_before_its_picture_it_does_not_come_back_for_the_keyboard() {
    let mut koema_comp = Headless::new();
    let seen = in_use(&mut koema_comp);
    let mut new = undrawn(&mut koema_comp);
    let window = koema_comp.window(&new);
    koema_comp.state.minimize_window(&window);

    draw(&mut koema_comp, &mut new);
    assert_focused(&koema_comp, &seen);
    assert!(koema_comp.state.is_minimized(&window));

    // drawn while it was away, it has a picture as it comes back
    koema_comp.state.unminimize_window(&window);
    assert_focused(&koema_comp, &new);
}

#[test]
fn minimised_before_its_picture_and_brought_back_by_its_app_it_has_no_turn() {
    let mut koema_comp = Headless::new();
    let seen = in_use(&mut koema_comp);
    let mut new = undrawn(&mut koema_comp);
    let window = koema_comp.window(&new);
    koema_comp.state.minimize_window(&window);
    let own = launch(&mut koema_comp, &mut new.client);
    use_token(&mut koema_comp, &mut new, own);
    assert!(!koema_comp.state.is_minimized(&window));

    draw(&mut koema_comp, &mut new);

    assert_left_behind(&koema_comp, &new, &seen);
}

#[test]
fn brought_back_with_no_picture_yet_it_waits_for_it() {
    let mut koema_comp = Headless::new();
    let seen = in_use(&mut koema_comp);
    let mut new = undrawn(&mut koema_comp);
    let window = koema_comp.window(&new);
    koema_comp.state.minimize_window(&window);
    koema_comp.state.unminimize_window(&window);
    assert_focused(&koema_comp, &seen);

    draw(&mut koema_comp, &mut new);
    assert_focused(&koema_comp, &new);
}

#[test]
fn left_on_another_area_a_window_does_not_pull_the_keyboard_there() {
    let mut koema_comp = Headless::new();
    let mut late = undrawn(&mut koema_comp);
    koema_comp.chord(&NEW_WORKSPACE);
    let here = in_use(&mut koema_comp);

    draw(&mut koema_comp, &mut late);
    assert_focused(&koema_comp, &here);

    // the only one there: it has the keyboard as the user comes back
    koema_comp.chord(&PREVIOUS_WORKSPACE);
    assert_focused(&koema_comp, &late);
}

/// The window that gets the keyboard back after the Menu Iniciar, or after a password window, asks for
/// attention meanwhile: the mark is lit until the user is back at it.
#[test]
fn the_window_under_a_panel_asks_for_attention_till_the_user_is_back() {
    for (layer, keyboard) in [
        (Layer::Top, KeyboardInteractivity::OnDemand),
        (Layer::Overlay, KeyboardInteractivity::Exclusive),
    ] {
        let mut koema_comp = Headless::new();
        let mut shell = koema_comp.connect_shell();
        let mut seen = in_use(&mut koema_comp);
        let panel = open_panel(&mut koema_comp, &mut shell, layer, keyboard);

        let own = launch(&mut koema_comp, &mut seen.client);
        use_token(&mut koema_comp, &mut seen, own);

        let got = typed_goes_to(&mut koema_comp, &mut [&mut seen]);
        assert_eq!(got, NOBODY, "{keyboard:?}");
        assert!(koema_comp.window(&seen).asks_attention(), "{keyboard:?}");
        close_bar(&mut koema_comp, &mut shell, panel);
        assert_focused(&koema_comp, &seen);
    }
}

/// The same when nothing was pressed since the app's own last click, which would give it the keyboard: a
/// password window opens by itself, and keeps it.
#[test]
fn the_window_clicked_last_asks_for_attention_under_a_password_window() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    let mut seen = in_use(&mut koema_comp);
    let token = click_a_link(&mut koema_comp, &mut seen);
    let exclusive = KeyboardInteractivity::Exclusive;
    let prompt = open_panel(&mut koema_comp, &mut shell, Layer::Overlay, exclusive);

    use_token(&mut koema_comp, &mut seen, token);

    assert_eq!(koema_comp.state.focused_window(), None, "the password window keeps it");
    assert!(koema_comp.window(&seen).asks_attention());
    close_bar(&mut koema_comp, &mut shell, prompt);
    assert_focused(&koema_comp, &seen);
}

/// So does a window the Koema Shell brings, launched again just before, and one that opens.
#[test]
fn a_window_brought_or_opened_under_a_password_window_asks_for_attention() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    let mut again = koema_comp.open_app(300, 200);
    let _seen = in_use(&mut koema_comp);
    let token = launch(&mut koema_comp, &mut shell);
    let exclusive = KeyboardInteractivity::Exclusive;
    let prompt = open_panel(&mut koema_comp, &mut shell, Layer::Overlay, exclusive);

    use_token(&mut koema_comp, &mut again, token);

    assert_eq!(koema_comp.state.focused_window(), None, "the password window keeps it");
    assert!(koema_comp.window(&again).asks_attention());
    let mut opens = undrawn(&mut koema_comp);
    draw(&mut koema_comp, &mut opens);
    assert!(koema_comp.window(&opens).asks_attention());
    close_bar(&mut koema_comp, &mut shell, prompt);
    assert_focused(&koema_comp, &opens);
    assert!(!koema_comp.window(&opens).asks_attention());
    // the other one still asks, until the user goes to it
    assert!(koema_comp.window(&again).asks_attention());
    koema_comp.place(&opens, 600, 400);
    koema_comp.place(&again, 100, 100);
    click_on(&mut koema_comp, &mut again);
    assert_focused(&koema_comp, &again);
    assert!(!koema_comp.window(&again).asks_attention());
}

/// A Painel open since before the click takes nothing from it: the window that opens the link, the app's
/// own or another's, has the keyboard, and asks for no attention. The app's own has it from the click
/// already: that round proves only that the mark stays out, the other's proves both.
#[test]
fn a_link_clicked_beside_an_older_panel_gives_the_keyboard_and_no_mark() {
    for own in [true, false] {
        let mut koema_comp = Headless::new();
        let mut shell = koema_comp.connect_shell();
        let mut browser = koema_comp.open_app(300, 200);
        koema_comp.place(&browser, 500, 100);
        let mut seen = in_use(&mut koema_comp);
        let _panel = open_menu_iniciar(&mut koema_comp, &mut shell);
        assert_eq!(koema_comp.state.focused_window(), None, "the Painel has it before the click");
        let token = click_a_link(&mut koema_comp, &mut seen);

        let opens = if own { &mut seen } else { &mut browser };
        use_token(&mut koema_comp, opens, token);

        assert_focused(&koema_comp, opens);
        assert!(!koema_comp.window(opens).asks_attention(), "own: {own}");
        assert_eq!(typed_goes_to(&mut koema_comp, &mut [&mut seen, &mut browser]), [usize::from(!own)]);
    }
}

/// The token of a link clicked in `app`, which another app opens.
fn click_a_link(koema_comp: &mut Headless, app: &mut App) -> String {
    click_on(koema_comp, app);
    let (serial, _) = *app.client.events.button_presses.last().expect("the click");
    let activation: XdgActivationV1 = app.client.bind(1);
    let token = activation.get_activation_token(&app.client.qh, ());
    token.set_serial(serial, &app.seat);
    token.commit();
    koema_comp.roundtrip(&mut app.client);
    app.client.events.activation_token.take().expect("a token")
}

/// The app that opens the link has its window on the other Área, and the Menu Iniciar was opened
/// since the click: the user stays there, writing in it.
#[test]
fn a_link_opened_on_another_area_leaves_the_user_in_the_menu_opened_since() {
    for minimised in [false, true] {
        let mut koema_comp = Headless::new();
        let output = koema_comp.output.clone();
        let mut shell = koema_comp.connect_shell();
        let mut browser = in_use(&mut koema_comp);
        let window = koema_comp.window(&browser);
        if minimised {
            koema_comp.state.minimize_window(&window);
        }
        koema_comp.chord(&NEW_WORKSPACE);
        let mut mail = in_use(&mut koema_comp);
        let token = click_a_link(&mut koema_comp, &mut mail);
        let menu = open_menu_iniciar(&mut koema_comp, &mut shell);

        use_token(&mut koema_comp, &mut browser, token);

        assert_eq!(workspaces(&koema_comp, &output), (2, 1), "minimised: {minimised}");
        assert_eq!(koema_comp.state.is_minimized(&window), minimised);
        assert!(window.asks_attention());
        let focus = koema_comp.state.seat.get_keyboard().unwrap().current_focus();
        assert!(
            focus.is_some() && koema_comp.state.focused_window().is_none(),
            "the menu has it"
        );
        close_bar(&mut koema_comp, &mut shell, menu);
        assert_focused(&koema_comp, &mail);
    }
}

/// The same with the window on a hidden Área of another monitor.
#[test]
fn a_link_opened_on_another_monitor_changes_no_area_under_the_menu_opened_since() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    let external = koema_comp.add_monitor("ext", OUTPUT_SIZE);
    koema_comp.motion(1500.0, 100.0);
    let mut browser = koema_comp.open_app(300, 200);
    let window = koema_comp.window(&browser);
    assert_eq!(koema_comp.state.output_of(&window).as_ref(), Some(&external));
    koema_comp.chord(&NEW_WORKSPACE);
    assert_eq!(workspaces(&koema_comp, &external), (2, 1));
    koema_comp.motion(600.0, 600.0);
    let mut mail = in_use(&mut koema_comp);
    let token = click_a_link(&mut koema_comp, &mut mail);
    let _menu = open_menu_iniciar(&mut koema_comp, &mut shell);

    use_token(&mut koema_comp, &mut browser, token);

    assert_eq!(workspaces(&koema_comp, &external), (2, 1));
    assert!(window.asks_attention());
}

#[test]
fn a_link_opened_on_another_area_takes_the_user_there() {
    for menu_before in [false, true] {
        let mut koema_comp = Headless::new();
        let output = koema_comp.output.clone();
        let mut shell = koema_comp.connect_shell();
        let mut browser = in_use(&mut koema_comp);
        koema_comp.chord(&NEW_WORKSPACE);
        let mut mail = in_use(&mut koema_comp);
        // one still open from before the click
        let _menu = menu_before.then(|| open_menu_iniciar(&mut koema_comp, &mut shell));
        let token = click_a_link(&mut koema_comp, &mut mail);

        use_token(&mut koema_comp, &mut browser, token);

        assert_eq!(
            workspaces(&koema_comp, &output),
            (2, 0),
            "menu before: {menu_before}"
        );
        assert_focused(&koema_comp, &browser);
        assert!(!koema_comp.window(&browser).asks_attention());
    }
}

#[test]
fn back_on_an_area_whose_only_window_has_not_drawn_nobody_gets_the_keys_till_it_draws() {
    let mut koema_comp = Headless::new();
    let mut late = undrawn(&mut koema_comp);
    koema_comp.chord(&NEW_WORKSPACE);
    let mut here = in_use(&mut koema_comp);
    koema_comp.chord(&PREVIOUS_WORKSPACE);

    let got = typed_goes_to(&mut koema_comp, &mut [&mut here, &mut late]);
    assert_eq!(got, NOBODY, "not to the one left behind, out of sight");
    assert_eq!(koema_comp.state.focused_window(), None);

    draw(&mut koema_comp, &mut late);
    assert_focused(&koema_comp, &late);
}

#[test]
fn on_an_area_whose_active_window_has_not_drawn_the_front_one_has_the_keyboard_till_then() {
    let mut koema_comp = Headless::new();
    let rule = "[[tiling.rules]]\napp_id = \"mail\"\nworkspace = 2\n";
    koema_comp.configure("turns-undrawn-there", rule);
    koema_comp.chord(&NEW_WORKSPACE);
    let mut there = in_use(&mut koema_comp);
    koema_comp.chord(&PREVIOUS_WORKSPACE);
    let client = koema_comp.connect();
    let mut late = koema_comp.open_undrawn_on(client, |_, _, toplevel| toplevel.set_app_id("mail".into()));
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_RIGHT]);

    let got = typed_goes_to(&mut koema_comp, &mut [&mut there, &mut late]);
    assert_eq!(got, [0]);
    draw(&mut koema_comp, &mut late);
    assert_focused(&koema_comp, &late);
}

// a window drawn again

/// `app` takes its picture away, and is configured again, as a window that opens.
fn takes_its_picture_away(koema_comp: &mut Headless, app: &mut App) {
    app.surface.attach(None, 0, 0);
    app.surface.commit();
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
}

#[test]
fn drawn_again_and_sent_to_another_area_by_a_rule_it_does_not_take_the_keyboard_along() {
    let mut koema_comp = Headless::new();
    let rule = "[[tiling.rules]]\napp_id = \"mail\"\nworkspace = 2\n";
    koema_comp.configure("turns-drawn-again", rule);
    koema_comp.chord(&NEW_WORKSPACE);
    koema_comp.chord(&PREVIOUS_WORKSPACE);
    let mut seen = in_use(&mut koema_comp);
    let mut hides = koema_comp.open_app(300, 200);
    takes_its_picture_away(&mut koema_comp, &mut hides);
    hides.toplevel.set_app_id("mail".into());

    draw(&mut koema_comp, &mut hides);

    assert_eq!(koema_comp.state.space.elements().count(), 1, "on the other Área");
    let got = typed_goes_to(&mut koema_comp, &mut [&mut seen, &mut hides]);
    assert_eq!(got, [0]);
    assert_focused(&koema_comp, &seen);
}

#[test]
fn drawn_again_the_reader_hears_of_it() {
    let mut koema_comp = Headless::new();
    let _seen = in_use(&mut koema_comp);
    let mut hides = koema_comp.open_app(300, 200);
    takes_its_picture_away(&mut koema_comp, &mut hides);
    with_the_reader(&mut koema_comp, "turns-drawn-again-reader");

    draw(&mut koema_comp, &mut hides);

    assert_focused(&koema_comp, &hides);
    let due = Instant::now() + Duration::from_millis(1500);
    koema_comp.state.poll_screen_reader(due);
    assert!(!on_the_seat(&koema_comp), "the gap");
}

#[test]
fn drawn_again_it_ends_the_monocle() {
    let mut koema_comp = Headless::new();
    let (mut other, mut seen) = in_monocle(&mut koema_comp);
    let mut hides = koema_comp.open_app(300, 200);
    settle(&mut koema_comp, &mut [&mut other, &mut seen, &mut hides]);
    settle(&mut koema_comp, &mut [&mut other, &mut seen, &mut hides]);
    takes_its_picture_away(&mut koema_comp, &mut hides);
    settle(&mut koema_comp, &mut [&mut other, &mut seen]);
    koema_comp.chord(&MONOCLE);
    settle(&mut koema_comp, &mut [&mut other, &mut seen]);

    koema_comp.state.clock = Clock::Fixed(monotonic_now());
    draw(&mut koema_comp, &mut hides);
    settle(&mut koema_comp, &mut [&mut other, &mut seen, &mut hides]);
    // whatever the layout waits for is over
    time_passes(&mut koema_comp, 301);
    koema_comp.dispatch();

    assert_focused(&koema_comp, &hides);
    for app in [&other, &seen, &hides] {
        assert!(!koema_comp.window(app).behind_monocle());
    }
}

// Tiling

#[test]
fn windows_enter_the_layout_in_the_order_they_were_made() {
    let mut koema_comp = Headless::new();
    koema_comp.without_tiling_room();
    koema_comp.chord(&TOGGLE_TILING);
    let mut seen = koema_comp.open_app(300, 200);
    let mut a = undrawn(&mut koema_comp);
    let mut b = undrawn(&mut koema_comp);
    draw(&mut koema_comp, &mut a);
    draw(&mut koema_comp, &mut b);
    koema_comp.sync(&mut [&mut seen, &mut a, &mut b]);

    let tile = |app: &App| koema_comp.window(app).tile().unwrap().loc;
    let (first, second, third) = (tile(&seen), tile(&a), tile(&b));
    assert!(first.x < second.x, "{first:?} {second:?}");
    assert!(second.y < third.y, "{second:?} {third:?}");
}

/// Each of `apps` draws the size the layout asked it last, if it asked a new one.
fn settle(koema_comp: &mut Headless, apps: &mut [&mut App]) {
    for app in apps {
        let heard = app.client.events.xdg_configures.len();
        koema_comp.roundtrip(&mut app.client);
        if app.client.events.xdg_configures.len() > heard {
            koema_comp.redraw_at_configured_size(app);
        }
    }
}

/// The layout keeps a new window from the screen till the others have drawn their new sizes, 300 ms
/// at most. What the user presses meanwhile is for the window they see in use, even to close it.
#[test]
fn a_shortcut_pressed_while_the_layout_holds_a_new_window_is_for_the_one_in_use() {
    let mut koema_comp = Headless::new();
    koema_comp.chord(&TOGGLE_TILING);
    let mut seen = koema_comp.open_app(300, 200);
    koema_comp.state.clock = Clock::Fixed(monotonic_now());
    // it has drawn, and the one in use has not answered with its new size
    let mut held = koema_comp.open_app(300, 200);
    let on_screen = |koema_comp: &Headless, app: &App| {
        let window = koema_comp.window(app);
        with_renderer_surface_state(window.toplevel().unwrap().wl_surface(), |s| s.buffer().is_some())
            == Some(true)
    };
    time_passes(&mut koema_comp, 299);
    koema_comp.dispatch();
    assert!(!on_screen(&koema_comp, &held));
    koema_comp.chord(&[KEY_LEFTALT, KEY_F4]);
    koema_comp.sync(&mut [&mut seen, &mut held]);
    assert!(seen.client.events.close_requested);
    assert!(!held.client.events.close_requested);
    assert_focused(&koema_comp, &seen);

    // both at once: seen, and with the keyboard
    time_passes(&mut koema_comp, 2);
    koema_comp.dispatch();
    assert!(on_screen(&koema_comp, &held));
    assert_focused(&koema_comp, &held);
}

/// Two windows in Tiling, the second in monóculo with the keyboard.
fn in_monocle(koema_comp: &mut Headless) -> (App, App) {
    koema_comp.chord(&TOGGLE_TILING);
    let mut other = koema_comp.open_app(300, 200);
    let mut seen = koema_comp.open_app(300, 200);
    settle(koema_comp, &mut [&mut other, &mut seen]);
    koema_comp.chord(&MONOCLE);
    settle(koema_comp, &mut [&mut other, &mut seen]);
    (other, seen)
}

/// The monóculo a late token would have kept was on an Área whose number is gone meanwhile.
#[test]
fn a_late_token_finds_the_area_of_the_monocle_gone_from_its_number() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    koema_comp.chord(&NEW_WORKSPACE);
    let (mut other, mut seen) = in_monocle(&mut koema_comp);
    koema_comp.state.clock = Clock::Fixed(monotonic_now());
    let token = launch(&mut koema_comp, &mut shell);
    koema_comp.click(600.0, 300.0);
    let mut late = undrawn(&mut koema_comp);
    settle(&mut koema_comp, &mut [&mut other]);
    koema_comp.redraw_at_configured_size(&mut late);
    settle(&mut koema_comp, &mut [&mut seen, &mut other]);
    assert_focused(&koema_comp, &late);
    let first = koema_comp.state.workspaces[&koema_comp.output].list[0]
        .id
        .number();
    let request = format!(r#"{{"command":"remove-workspace","workspace":{first}}}"#);
    let answer = koema_comp::query::answer(&mut koema_comp.state, request.as_bytes());
    assert!(
        answer.starts_with(br#"{"ok""#),
        "{}",
        String::from_utf8_lossy(&answer)
    );

    use_token(&mut koema_comp, &mut late, token);

    assert_left_behind(&koema_comp, &late, &seen);
}

#[test]
fn a_pilha_shows_the_window_with_the_keyboard_till_the_new_one_draws() {
    let mut koema_comp = Headless::new();
    koema_comp.chord(&TOGGLE_TILING);
    koema_comp.chord(&STACK_NEW_WINDOWS);
    let mut seen = koema_comp.open_app(300, 200);
    let mut a = undrawn(&mut koema_comp);
    let mut b = undrawn(&mut koema_comp);
    // the layout waits for all three; its wait over, the two not drawn stay hidden
    koema_comp.state.clock = Clock::Fixed(monotonic_now() + Duration::from_secs(5));
    settle(&mut koema_comp, &mut [&mut seen]);
    let hidden = |koema_comp: &Headless, app: &App| koema_comp.window(app).behind_monocle();
    assert!(!hidden(&koema_comp, &seen) && hidden(&koema_comp, &a) && hidden(&koema_comp, &b));
    assert_eq!(
        koema_comp.window(&seen).tile(),
        koema_comp.window(&b).tile(),
        "one Pilha"
    );
    assert_focused(&koema_comp, &seen);

    koema_comp.redraw_at_configured_size(&mut b);
    assert_focused(&koema_comp, &b);
    assert!(!hidden(&koema_comp, &b), "seen as it gets the keyboard");
    koema_comp.redraw_at_configured_size(&mut a);
    koema_comp.sync(&mut [&mut seen, &mut b]);
    assert!(hidden(&koema_comp, &seen) && hidden(&koema_comp, &a) && !hidden(&koema_comp, &b));
    assert_focused(&koema_comp, &b);
}

#[test]
fn the_monocle_stays_on_the_window_with_the_keyboard_till_the_new_one_takes_it() {
    for clicked in [true, false] {
        let mut koema_comp = Headless::new();
        koema_comp.chord(&TOGGLE_TILING);
        let mut other = koema_comp.open_app(300, 200);
        let mut seen = koema_comp.open_app(300, 200);
        settle(&mut koema_comp, &mut [&mut other, &mut seen]);
        koema_comp.chord(&MONOCLE);
        settle(&mut koema_comp, &mut [&mut other, &mut seen]);
        let mut new = undrawn(&mut koema_comp);
        assert_focused(&koema_comp, &seen);

        if clicked {
            koema_comp.click(600.0, 300.0);
        }
        koema_comp.redraw_at_configured_size(&mut new);
        settle(&mut koema_comp, &mut [&mut other, &mut seen]);

        let hidden = |app: &App| koema_comp.window(app).behind_monocle();
        assert!(!hidden(&seen));
        assert_eq!((hidden(&other), hidden(&new)), (clicked, clicked));
        assert_focused(&koema_comp, if clicked { &seen } else { &new });
    }
}

/// In monóculo the new window ends it, and the layout waits again for the others' new sizes.
#[test]
fn a_new_window_that_ends_a_monocle_has_the_keyboard_once_it_is_seen() {
    for clicks in [false, true] {
        let mut koema_comp = Headless::new();
        let mut shell = koema_comp.connect_shell();
        koema_comp.chord(&TOGGLE_TILING);
        let mut other = koema_comp.open_app(300, 200);
        let mut seen = koema_comp.open_app(300, 200);
        settle(&mut koema_comp, &mut [&mut other, &mut seen]);
        koema_comp.chord(&MONOCLE);
        settle(&mut koema_comp, &mut [&mut other, &mut seen]);
        koema_comp.state.clock = Clock::Fixed(monotonic_now());
        let token = launch(&mut koema_comp, &mut shell);
        let mut new = undrawn(&mut koema_comp);
        settle(&mut koema_comp, &mut [&mut other]);
        koema_comp.redraw_at_configured_size(&mut new);
        // the one in monóculo has not drawn its new size: the screen is as before
        assert!(koema_comp.window(&new).behind_monocle());
        let got = typed_goes_to(&mut koema_comp, &mut [&mut other, &mut seen, &mut new]);
        assert_eq!(got, [1]);
        assert_focused(&koema_comp, &seen);

        if clicks {
            koema_comp.click(600.0, 300.0);
        }
        use_token(&mut koema_comp, &mut new, token);
        time_passes(&mut koema_comp, 301);
        koema_comp.dispatch();
        assert!(!koema_comp.window(&new).behind_monocle());
        if clicks {
            assert_focused(&koema_comp, &seen);
            assert!(koema_comp.window(&new).asks_attention());
        } else {
            assert_focused(&koema_comp, &new);
        }
    }
}

// the rules that stay as they were

#[test]
fn the_unlock_gives_the_keyboard_only_to_a_window_drawn() {
    for draws in [true, false] {
        let mut koema_comp = Headless::new();
        let mut seen = in_use(&mut koema_comp);
        let mut new = undrawn(&mut koema_comp);
        let mut screen = koema_comp.lock_session();
        if draws {
            draw(&mut koema_comp, &mut new);
        }
        let got = typed_goes_to(&mut koema_comp, &mut [&mut seen, &mut new]);
        assert_eq!(got, NOBODY);

        // the lock screen is told it is on screen once a frame shows it, and may unlock then
        render(&mut koema_comp, &mut Default::default(), &mut software_renderer());
        koema_comp.roundtrip(&mut screen.client);
        screen.lock.unlock_and_destroy();
        koema_comp.roundtrip(&mut screen.client);

        assert_focused(&koema_comp, if draws { &new } else { &seen });
    }
}

/// The first picture and the token both come behind the lock screen: what the token takes back is
/// what the unlock gives, and no key gets there before it.
#[test]
fn a_late_token_takes_the_keyboard_back_behind_the_lock_screen() {
    for with_menu in [false, true] {
        let mut koema_comp = Headless::new();
        koema_comp.state.clock = Clock::Fixed(monotonic_now());
        let mut shell = koema_comp.connect_shell();
        let mut seen = in_use(&mut koema_comp);
        let token = launch(&mut koema_comp, &mut shell);
        click_on(&mut koema_comp, &mut seen);
        let menu = with_menu.then(|| open_menu_iniciar(&mut koema_comp, &mut shell));
        let mut late = undrawn(&mut koema_comp);
        let mut screen = koema_comp.lock_session();
        draw(&mut koema_comp, &mut late);
        use_token(&mut koema_comp, &mut late, token);
        let got = typed_goes_to(&mut koema_comp, &mut [&mut seen, &mut late]);
        assert_eq!(got, NOBODY);

        render(&mut koema_comp, &mut Default::default(), &mut software_renderer());
        koema_comp.roundtrip(&mut screen.client);
        screen.lock.unlock_and_destroy();
        koema_comp.roundtrip(&mut screen.client);

        assert!(koema_comp.window(&late).asks_attention());
        if let Some(menu) = menu {
            let focus = koema_comp.state.seat.get_keyboard().unwrap().current_focus();
            assert!(
                focus.is_some() && koema_comp.state.focused_window().is_none(),
                "the Painel has it"
            );
            close_bar(&mut koema_comp, &mut shell, menu);
        }
        assert_focused(&koema_comp, &seen);
    }
}

#[test]
fn the_login_screen_has_the_keyboard_as_it_is_made() {
    let mut koema_comp = Headless::new();
    koema_comp.state.login_mode = true;
    let mut screen = undrawn(&mut koema_comp);
    assert_focused(&koema_comp, &screen);
    assert_eq!(typed_goes_to(&mut koema_comp, &mut [&mut screen]), [0]);
}

// the leitor de tela

fn with_the_reader(koema_comp: &mut Headless, name: &str) {
    let dir = config_dir(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("appearance.toml"),
        "[accessibility]\nscreen_reader = true\n",
    )
    .unwrap();
    let policy = RestartPolicy {
        delay: Duration::from_secs(1),
        max_failures: 3,
        window: Duration::from_secs(30),
    };
    let reader = ScreenReader::new("sleep".into(), vec!["60".into()], Vec::new(), policy);
    koema_comp.state.screen_reader = Some(reader);
    koema_comp.state.load_config(&dir);
    koema_comp.state.poll_screen_reader(Instant::now());
}

fn on_the_seat(koema_comp: &Headless) -> bool {
    koema_comp
        .state
        .seat
        .get_keyboard()
        .unwrap()
        .current_focus()
        .is_some()
}

#[test]
fn the_readers_gap_is_counted_from_the_picture() {
    let mut koema_comp = Headless::new();
    let _seen = in_use(&mut koema_comp);
    with_the_reader(&mut koema_comp, "turns-reader");
    let mut new = undrawn(&mut koema_comp);
    // long after it was made, not drawn yet: there is nothing to announce
    let later = Instant::now() + Duration::from_secs(5);
    koema_comp.state.poll_screen_reader(later);
    assert!(on_the_seat(&koema_comp), "the window in use keeps the keyboard");

    let before = Instant::now();
    draw(&mut koema_comp, &mut new);
    koema_comp
        .state
        .poll_screen_reader(before + Duration::from_millis(1400));
    assert!(on_the_seat(&koema_comp), "too soon");
    let due = Instant::now() + Duration::from_millis(1500);
    koema_comp.state.poll_screen_reader(due);
    assert!(!on_the_seat(&koema_comp), "the gap");
    koema_comp.state.poll_screen_reader(due + Duration::from_secs(1));
    assert!(on_the_seat(&koema_comp));
    assert_focused(&koema_comp, &new);
}

#[test]
fn in_the_readers_gap_the_window_it_is_kept_from_is_still_the_one_in_use() {
    let mut koema_comp = Headless::new();
    with_the_reader(&mut koema_comp, "turns-gap");
    let mut late = undrawn(&mut koema_comp);
    let mut seen = in_use(&mut koema_comp);
    click_on(&mut koema_comp, &mut seen);
    let gap = Instant::now() + Duration::from_secs(5);
    koema_comp.state.poll_screen_reader(gap);
    assert!(!on_the_seat(&koema_comp), "in the gap");

    draw(&mut koema_comp, &mut late);
    koema_comp.state.poll_screen_reader(gap + Duration::from_secs(1));

    assert!(on_the_seat(&koema_comp));
    assert_left_behind(&koema_comp, &late, &seen);
}

#[test]
fn a_new_window_that_draws_in_the_readers_gap_of_another_ends_it() {
    let mut koema_comp = Headless::new();
    with_the_reader(&mut koema_comp, "turns-ends-gap");
    let mut seen = in_use(&mut koema_comp);
    let mut new = undrawn(&mut koema_comp);
    koema_comp
        .state
        .poll_screen_reader(Instant::now() + Duration::from_secs(5));
    assert!(!on_the_seat(&koema_comp), "in the gap");

    draw(&mut koema_comp, &mut new);

    let got = typed_goes_to(&mut koema_comp, &mut [&mut seen, &mut new]);
    assert_eq!(got, [1]);
    assert_focused(&koema_comp, &new);
}

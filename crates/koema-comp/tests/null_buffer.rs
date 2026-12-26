//! A program takes its window's picture away, with a commit of no buffer, and keeps the window:
//! nobody sees it any more, and it is no window until it is drawn again.

mod common;

use common::*;
use koema_comp::render::BackgroundEffects;
use smithay::utils::{Logical, Rectangle};
use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::Mode;

/// What the monitor shows.
fn shown(koema_comp: &mut Headless) -> Vec<u8> {
    render(
        koema_comp,
        &mut BackgroundEffects::default(),
        &mut software_renderer(),
    )
}

/// `app` commits no buffer in place of the one it had.
fn takes_its_picture_away(koema_comp: &mut Headless, app: &mut App) {
    app.surface.attach(None, 0, 0);
    app.surface.commit();
    koema_comp.sync(&mut [app]);
}

/// The next key goes to `index` of `apps`, or to nobody.
fn the_keys_go_to(koema_comp: &mut Headless, apps: &mut [&mut App], index: Option<usize>) {
    koema_comp.sync(apps);
    apps.iter_mut().for_each(|app| app.client.events.keys.clear());
    koema_comp.type_key(KEY_A);
    koema_comp.sync(apps);
    for (i, app) in apps.iter().enumerate() {
        let keys: &[u32] = if index == Some(i) { &[KEY_A] } else { &[] };
        assert_eq!(app.client.events.keys, keys, "window {i}");
    }
}

fn windows(koema_comp: &Headless) -> Vec<u64> {
    koema_comp.state.space.elements().map(|w| w.number()).collect()
}

#[test]
fn a_window_that_takes_its_picture_away_leaves_the_keyboard_to_the_next_one() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(200, 100);
    let without = shown(&mut koema_comp);
    let mut hides = koema_comp.open_decorated_app(400, 300, Some(Mode::ServerSide));
    let with = shown(&mut koema_comp);
    assert_ne!(with, without);
    the_keys_go_to(&mut koema_comp, &mut [&mut app, &mut hides], Some(1));

    takes_its_picture_away(&mut koema_comp, &mut hides);
    assert!(hides.client.events.keyboard_focus.is_none(), "it is told");
    assert_eq!(shown(&mut koema_comp), without, "nothing of it is seen");
    the_keys_go_to(&mut koema_comp, &mut [&mut app, &mut hides], Some(0));
    assert_eq!(windows(&koema_comp).len(), 1);
}

/// It asks to be configured, as a new window does, and gets nothing else until it is drawn.
#[test]
fn drawn_again_it_is_a_new_window() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(200, 100);
    let mut hides = koema_comp.open_decorated_app(400, 300, Some(Mode::ServerSide));
    let with = shown(&mut koema_comp);
    let before = windows(&koema_comp);
    takes_its_picture_away(&mut koema_comp, &mut hides);
    let configures = hides.client.events.xdg_configures.len();

    for commit in 1..=2 {
        hides.surface.commit();
        koema_comp.sync(&mut [&mut hides]);
        let configured = hides.client.events.xdg_configures.len() - configures;
        assert_eq!(configured, 1, "one, at the first commit; commit {commit}");
        the_keys_go_to(&mut koema_comp, &mut [&mut app, &mut hides], Some(0));
    }

    koema_comp.redraw(&mut hides, 400, 300);
    the_keys_go_to(&mut koema_comp, &mut [&mut app, &mut hides], Some(1));
    let after = windows(&koema_comp);
    assert_eq!(after.len(), 2);
    assert!(!before.contains(&after[1]), "another one: {before:?}, {after:?}");
    assert_eq!(shown(&mut koema_comp), with, "with its title bar");

    // as often as it likes, and it closes as any other
    takes_its_picture_away(&mut koema_comp, &mut hides);
    hides.surface.commit();
    koema_comp.sync(&mut [&mut hides]);
    koema_comp.redraw(&mut hides, 400, 300);
    assert_eq!(windows(&koema_comp).len(), 2);
    drop(hides);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(windows(&koema_comp).len(), 1);
    the_keys_go_to(&mut koema_comp, &mut [&mut app], Some(0));
}

#[test]
fn with_no_other_window_nobody_has_the_keyboard() {
    let mut koema_comp = Headless::new();
    let mut hides = koema_comp.open_app(400, 300);
    takes_its_picture_away(&mut koema_comp, &mut hides);
    the_keys_go_to(&mut koema_comp, &mut [&mut hides], None);
    assert!(koema_comp.state.focused_window().is_none());
    // gone for good without a new picture
    drop(hides);
    let mut app = koema_comp.open_app(200, 100);
    the_keys_go_to(&mut koema_comp, &mut [&mut app], Some(0));
}

/// Minimised, or on an Área not shown, it is not there to come back to.
#[test]
fn out_of_sight_it_goes_too() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(200, 100);
    let mut hides = koema_comp.open_app(400, 300);
    let listed = |koema_comp: &mut Headless| {
        let answer = koema_comp::query::answer(&mut koema_comp.state, br#"{"query":"windows"}"#);
        let answer: serde_json::Value = serde_json::from_slice(&answer).unwrap();
        answer["ok"].as_array().unwrap().len()
    };
    hides.toplevel.set_minimized();
    koema_comp.sync(&mut [&mut hides]);
    assert_eq!(listed(&mut koema_comp), 2);
    takes_its_picture_away(&mut koema_comp, &mut hides);
    assert_eq!(listed(&mut koema_comp), 1, "minimised");

    hides.surface.commit();
    koema_comp.sync(&mut [&mut hides]);
    koema_comp.redraw(&mut hides, 400, 300);
    let request = br#"{"command":"new-workspace"}"#;
    koema_comp::query::answer(&mut koema_comp.state, request);
    assert_eq!(listed(&mut koema_comp), 2);
    takes_its_picture_away(&mut koema_comp, &mut hides);
    assert_eq!(listed(&mut koema_comp), 1, "on another Área");
    let request = br#"{"command":"previous-workspace"}"#;
    koema_comp::query::answer(&mut koema_comp.state, request);
    the_keys_go_to(&mut koema_comp, &mut [&mut app, &mut hides], Some(0));
}

/// In a layout it leaves its place, and drawn again it is given one.
#[test]
fn in_a_layout_its_place_goes_to_the_others() {
    let mut koema_comp = Headless::new();
    let request = br#"{"command":"toggle-tiling"}"#;
    koema_comp::query::answer(&mut koema_comp.state, request);
    let mut app = koema_comp.open_app(200, 100);
    let tiles = |koema_comp: &Headless| {
        let windows = koema_comp.state.space.elements();
        windows.map(|w| w.tile().unwrap().size.w).collect::<Vec<_>>()
    };
    let whole = tiles(&koema_comp);
    let mut hides = koema_comp.open_app(400, 300);
    let both = tiles(&koema_comp);
    assert!(both.iter().all(|width| *width < whole[0]), "{both:?}, {whole:?}");
    takes_its_picture_away(&mut koema_comp, &mut hides);
    // the layout changes on screen once the app has drawn at its new size
    koema_comp.sync(&mut [&mut app]);
    koema_comp.redraw(&mut app, whole[0], 700);
    assert_eq!(tiles(&koema_comp), whole);
    the_keys_go_to(&mut koema_comp, &mut [&mut app, &mut hides], Some(0));
    hides.surface.commit();
    koema_comp.sync(&mut [&mut hides]);
    koema_comp.redraw(&mut hides, 400, 300);
    koema_comp.sync(&mut [&mut app]);
    koema_comp.redraw(&mut app, both[0], 700);
    koema_comp.redraw(&mut hides, both[0], 700);
    assert_eq!(tiles(&koema_comp), both);
    the_keys_go_to(&mut koema_comp, &mut [&mut app, &mut hides], Some(1));
}

/// Only a guard: a program may commit no buffer before it draws at all, and that hides nothing.
#[test]
fn no_buffer_before_the_first_picture_is_an_ordinary_start() {
    let mut koema_comp = Headless::new();
    let client = koema_comp.connect();
    let mut app = koema_comp.open_app_on(client, 400, 300, |_, surface, _| surface.attach(None, 0, 0));
    assert_eq!(windows(&koema_comp).len(), 1);
    the_keys_go_to(&mut koema_comp, &mut [&mut app], Some(0));
}

/// With the pointer still, a click goes to what is seen under it.
#[test]
fn the_pointer_leaves_it_too() {
    let mut koema_comp = Headless::new();
    let mut hides = koema_comp.open_app(400, 300);
    let place = koema_comp.geometry(&hides);
    koema_comp.motion(f64::from(place.loc.x + 50), f64::from(place.loc.y + 50));
    let pointer = koema_comp.state.seat.get_pointer().unwrap();
    assert!(pointer.current_focus().is_some());
    takes_its_picture_away(&mut koema_comp, &mut hides);
    assert!(pointer.current_focus().is_none());
}

/// Hidden with its Área in Tiling, it leaves no empty place in the layout.
#[test]
fn hidden_with_its_layout_it_leaves_its_place() {
    let mut koema_comp = Headless::new();
    let ask = |koema_comp: &mut Headless, name: &str| {
        let request = format!(r#"{{"command":"{name}"}}"#);
        koema_comp::query::answer(&mut koema_comp.state, request.as_bytes());
    };
    ask(&mut koema_comp, "toggle-tiling");
    let mut app = koema_comp.open_app(200, 100);
    let tile = |koema_comp: &Headless| koema_comp.state.space.elements().next().unwrap().tile();
    let whole = tile(&koema_comp).unwrap();
    let mut hides = koema_comp.open_app(400, 300);
    ask(&mut koema_comp, "new-workspace");
    takes_its_picture_away(&mut koema_comp, &mut hides);
    ask(&mut koema_comp, "previous-workspace");
    koema_comp.sync(&mut [&mut app]);
    koema_comp.redraw(&mut app, whole.size.w, whole.size.h);
    assert_eq!(tile(&koema_comp), Some(whole));
    assert_eq!(windows(&koema_comp).len(), 1);
}

/// Dragged by its title bar as it goes, the pointer does not bring it back.
#[test]
fn a_drag_does_not_bring_it_back() {
    let mut koema_comp = Headless::new();
    let mut hides = koema_comp.open_decorated_app(400, 300, Some(Mode::ServerSide));
    let place = koema_comp.geometry(&hides);
    let (x, y) = (f64::from(place.loc.x + 150), f64::from(place.loc.y + 10));
    koema_comp.motion(x, y);
    koema_comp.press(koema_comp::BTN_LEFT);
    koema_comp.motion(x + 40.0, y + 40.0);
    assert_ne!(koema_comp.geometry(&hides).loc, place.loc, "it is dragged");
    takes_its_picture_away(&mut koema_comp, &mut hides);
    koema_comp.motion(x + 80.0, y + 80.0);
    koema_comp.release(koema_comp::BTN_LEFT);
    koema_comp.motion(x, y);
    assert!(windows(&koema_comp).is_empty());
}

/// Its app gives the surface another window meanwhile: that one opens, and no other.
#[test]
fn another_window_of_the_same_surface_opens_alone() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(400, 300);
    takes_its_picture_away(&mut koema_comp, &mut app);
    app.toplevel.destroy();
    app.xdg_surface.destroy();
    let wm_base: wayland_protocols::xdg::shell::client::xdg_wm_base::XdgWmBase = app.client.bind(6);
    app.xdg_surface = wm_base.get_xdg_surface(&app.surface, &app.client.qh, ());
    app.toplevel = app.xdg_surface.get_toplevel(&app.client.qh, ());
    app.surface.commit();
    koema_comp.sync(&mut [&mut app]);
    koema_comp.redraw(&mut app, 400, 300);
    assert_eq!(windows(&koema_comp).len(), 1);
    the_keys_go_to(&mut koema_comp, &mut [&mut app], Some(0));
}

/// Behind the lock screen: the unlock gives the keyboard to the one that is seen.
#[test]
fn behind_the_lock_it_does_not_get_the_keyboard_at_the_unlock() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(200, 100);
    let mut hides = koema_comp.open_app(400, 300);
    let mut screen = koema_comp.lock_session();
    shown(&mut koema_comp);
    takes_its_picture_away(&mut koema_comp, &mut hides);
    screen.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut screen.client);
    assert!(!koema_comp.state.is_locked());
    the_keys_go_to(&mut koema_comp, &mut [&mut app, &mut hides], Some(0));
}

/// Asked before the new picture, tela cheia and maximised are told with their size at once, and the
/// new window opens so.
#[test]
fn what_it_asks_before_the_new_picture_is_done() {
    for asked in ["fullscreen", "maximized", "neither"] {
        let mut koema_comp = Headless::new();
        let mut hides = koema_comp.open_app(400, 300);
        takes_its_picture_away(&mut koema_comp, &mut hides);
        match asked {
            "fullscreen" => hides.toplevel.set_fullscreen(None),
            "maximized" => hides.toplevel.set_maximized(),
            _ => {
                hides.toplevel.set_fullscreen(None);
                hides.toplevel.set_maximized();
                hides.toplevel.unset_fullscreen();
                hides.toplevel.unset_maximized();
            }
        }
        hides.surface.commit();
        koema_comp.sync(&mut [&mut hides]);
        let wanted = if asked == "neither" { (0, 0) } else { OUTPUT_SIZE };
        assert_eq!(
            hides.client.events.toplevel_sizes.last(),
            Some(&wanted),
            "{asked}"
        );

        let (width, height) = if asked == "neither" {
            (400, 300)
        } else {
            OUTPUT_SIZE
        };
        koema_comp.redraw(&mut hides, width, height);
        koema_comp.sync(&mut [&mut hides]);
        let window = koema_comp.window(&hides);
        assert_eq!(window.is_fullscreen(), asked == "fullscreen");
        assert_eq!(window.is_maximized(), asked == "maximized");
        let place = koema_comp.geometry(&hides);
        assert_eq!((place.size.w, place.size.h), (width, height), "{asked}");
        assert_eq!(
            (place.loc.x, place.loc.y) == (0, 0),
            asked != "neither",
            "{asked}"
        );
        the_keys_go_to(&mut koema_comp, &mut [&mut hides], Some(0));

        // it never floated: its app chooses the size it goes back to
        match asked {
            "fullscreen" => hides.toplevel.unset_fullscreen(),
            "maximized" => hides.toplevel.unset_maximized(),
            _ => continue,
        }
        koema_comp.sync(&mut [&mut hides]);
        assert_eq!(
            hides.client.events.toplevel_sizes.last(),
            Some(&(0, 0)),
            "{asked}"
        );
    }
}

/// On the monitor it names, not the one it would open on, and out of it again it goes where a new
/// window that did the same goes.
#[test]
fn it_goes_to_tela_cheia_on_the_monitor_it_asks_for() {
    let place_after = |comes_back: bool| {
        let mut koema_comp = Headless::new();
        koema_comp.add_monitor("other", (1920, 1080));
        let mut app = if comes_back {
            let mut app = koema_comp.open_app(400, 300);
            takes_its_picture_away(&mut koema_comp, &mut app);
            let other = app.client.bind_output(1);
            app.toplevel.set_fullscreen(Some(&other));
            app.surface.commit();
            koema_comp.sync(&mut [&mut app]);
            assert_eq!(app.client.events.toplevel_sizes.last(), Some(&(1920, 1080)));
            koema_comp.redraw(&mut app, 1920, 1080);
            app
        } else {
            koema_comp.open_app_with(1920, 1080, |client, toplevel| {
                toplevel.set_fullscreen(Some(&client.bind_output(1)));
            })
        };
        let place = koema_comp.geometry(&app);
        assert_eq!((place.loc.x, place.size.w), (OUTPUT_SIZE.0, 1920));
        app.toplevel.unset_fullscreen();
        koema_comp.sync(&mut [&mut app]);
        koema_comp.redraw(&mut app, 400, 300);
        koema_comp.geometry(&app)
    };
    assert_eq!(place_after(true), place_after(false));
}

/// The rule that keeps Onda's small window in front holds for the one that comes back.
#[test]
fn kept_on_top_it_comes_back_so() {
    let mut koema_comp = Headless::new();
    let id = "org.koema.Onda.MiniPlayer";
    let mut hides = koema_comp.open_app_with(200, 150, |_, toplevel| toplevel.set_app_id(id.into()));
    assert!(koema_comp.window(&hides).is_kept_on_top());
    takes_its_picture_away(&mut koema_comp, &mut hides);
    // as xdg-shell has it, the app says its app id again
    hides.toplevel.set_app_id(id.into());
    hides.surface.commit();
    koema_comp.sync(&mut [&mut hides]);
    koema_comp.redraw(&mut hides, 200, 150);
    assert!(koema_comp.window(&hides).is_kept_on_top());
}

/// Resized from its corner as it goes: the app gets the one configure it waits for, after it asks,
/// and the new window is where a new one opens. Another window's resize goes on.
#[test]
fn a_resize_ends_with_it() {
    for own in [true, false] {
        let mut koema_comp = Headless::new();
        let mut other = koema_comp.open_app(200, 200);
        koema_comp.place(&other, 800, 100);
        let mut hides = koema_comp.open_app(400, 300);
        let place = koema_comp.geometry(&hides);
        let corner = if own { place.loc } else { (800, 100).into() };
        let at = (f64::from(corner.x + 20), f64::from(corner.y + 20));
        koema_comp
            .state
            .key(KEY_LEFTALT, smithay::backend::input::KeyState::Pressed, time());
        koema_comp.motion(at.0, at.1);
        koema_comp.press(koema_comp::BTN_RIGHT);
        koema_comp.motion(at.0 - 50.0, at.1 - 30.0);
        koema_comp.sync(&mut [&mut hides, &mut other]);
        takes_its_picture_away(&mut koema_comp, &mut hides);
        let configures = hides.client.events.xdg_configures.len();
        koema_comp.motion(at.0 - 60.0, at.1 - 40.0);
        koema_comp.release(koema_comp::BTN_RIGHT);
        koema_comp.sync(&mut [&mut hides, &mut other]);
        assert_eq!(
            hides.client.events.xdg_configures.len(),
            configures,
            "none yet, own: {own}"
        );
        if !own {
            let size = other.client.events.toplevel_sizes.last();
            assert_eq!(size, Some(&(260, 240)), "the other went on");
        }
        hides.surface.commit();
        koema_comp.sync(&mut [&mut hides]);
        assert_eq!(
            hides.client.events.xdg_configures.len(),
            configures + 1,
            "own: {own}"
        );
        koema_comp.motion(5.0, 5.0);
        koema_comp.redraw(&mut hides, 300, 200);
        let centre = |place: Rectangle<i32, Logical>| place.loc + place.size.downscale(2);
        assert_eq!(centre(koema_comp.geometry(&hides)), centre(place), "own: {own}");
    }
}

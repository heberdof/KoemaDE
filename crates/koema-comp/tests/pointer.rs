//! The pointer Koema Comp draws: the shape in force after each app request and after a shape the
//! common code imposes ("Koema Comp sem tela"), and the pointer in the frame ("imagem
//! renderizada").

mod common;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use koema_comp::{BTN_LEFT, BTN_RIGHT, render::BackgroundEffects};
use smithay::{
    backend::{
        allocator::Fourcc,
        input::{ButtonState, InputTime, KeyState},
        renderer::{Bind, Offscreen, damage::OutputDamageTracker, gles::GlesTexture},
    },
    input::{
        keyboard::Keycode,
        pointer::{CursorIcon, CursorImageStatus},
    },
    utils::{Physical, Rectangle},
};
use wayland_client::{
    delegate_noop,
    protocol::{wl_compositor, wl_seat, wl_shm, wl_surface},
};
use wayland_protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1::{self, Shape},
    wp_cursor_shape_manager_v1,
};
use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::Mode;

use common::*;

delegate_noop!(Events: wp_cursor_shape_manager_v1::WpCursorShapeManagerV1);
delegate_noop!(Events: wp_cursor_shape_device_v1::WpCursorShapeDeviceV1);

/// An app with a window at (100, 100) and the pointer over it.
fn app_under_pointer(koema_comp: &mut Headless) -> App {
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 100, 100);
    koema_comp.motion(200.0, 200.0);
    koema_comp.roundtrip(&mut app.client);
    assert!(app.client.events.pointer_focus.is_some());
    app
}

fn shape_device(
    koema_comp: &mut Headless,
    app: &mut App,
) -> wp_cursor_shape_device_v1::WpCursorShapeDeviceV1 {
    let manager: wp_cursor_shape_manager_v1::WpCursorShapeManagerV1 = app.client.bind(2);
    let device = manager.get_pointer(&app.pointer, &app.client.qh, ());
    koema_comp.roundtrip(&mut app.client);
    device
}

#[test]
fn an_app_names_its_pointer_shape_with_the_enter_serial_only() {
    let mut koema_comp = Headless::new();
    let mut app = app_under_pointer(&mut koema_comp);
    assert_eq!(
        koema_comp.state.cursor.current(),
        CursorImageStatus::default_named()
    );
    let device = shape_device(&mut koema_comp, &mut app);

    let serial = app.client.events.pointer_enter_serial;
    device.set_shape(serial + 1000, Shape::Text);
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(
        koema_comp.state.cursor.current(),
        CursorImageStatus::default_named(),
        "a request with another serial is ignored"
    );

    device.set_shape(serial, Shape::Text);
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(
        koema_comp.state.cursor.current(),
        CursorImageStatus::Named(CursorIcon::Text)
    );
}

#[test]
fn an_app_hides_the_pointer_or_gives_its_own_surface_for_it() {
    let mut koema_comp = Headless::new();
    let mut app = app_under_pointer(&mut koema_comp);
    let serial = app.client.events.pointer_enter_serial;

    app.pointer.set_cursor(serial, None, 0, 0);
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(koema_comp.state.cursor.current(), CursorImageStatus::Hidden);

    let compositor: wl_compositor::WlCompositor = app.client.bind(6);
    let surface = compositor.create_surface(&app.client.qh, ());
    let buffer = app.client.shm_buffer(&app.shm, 16, 16);
    surface.attach(Some(&buffer), 0, 0);
    surface.commit();
    app.pointer.set_cursor(serial, Some(&surface), 3, 4);
    koema_comp.roundtrip(&mut app.client);
    let server_surface = koema_comp.server_surface(&app.client, &surface);
    assert_eq!(
        koema_comp.state.cursor.current(),
        CursorImageStatus::Surface(server_surface)
    );

    surface.destroy();
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(
        koema_comp.state.cursor.current(),
        CursorImageStatus::default_named(),
        "the default comes back when the app destroys its pointer surface"
    );
}

#[test]
fn the_apps_pointer_surface_gets_frame_callbacks_to_animate() {
    let mut koema_comp = Headless::new();
    let mut app = app_under_pointer(&mut koema_comp);
    let compositor: wl_compositor::WlCompositor = app.client.bind(6);
    let surface = compositor.create_surface(&app.client.qh, ());
    surface.attach(Some(&app.client.shm_buffer(&app.shm, 16, 16)), 0, 0);
    let done = Arc::new(AtomicBool::new(false));
    surface.frame(&app.client.qh, done.clone());
    surface.commit();
    app.pointer
        .set_cursor(app.client.events.pointer_enter_serial, Some(&surface), 0, 0);
    koema_comp.roundtrip(&mut app.client);

    let other = koema_comp.add_output((1280, 720));
    koema_comp
        .state
        .send_frame_callbacks(&other, true, Instant::now());
    koema_comp.roundtrip(&mut app.client);
    assert!(
        !done.load(Ordering::SeqCst),
        "not from a monitor the pointer is not on"
    );

    let output = koema_comp.output.clone();
    koema_comp
        .state
        .send_frame_callbacks(&output, true, Instant::now());
    koema_comp.roundtrip(&mut app.client);
    assert!(done.load(Ordering::SeqCst));
}

#[test]
fn an_imposed_shape_wins_over_the_apps_while_imposed() {
    let mut koema_comp = Headless::new();
    let mut app = app_under_pointer(&mut koema_comp);
    let device = shape_device(&mut koema_comp, &mut app);
    let serial = app.client.events.pointer_enter_serial;

    koema_comp.state.redraw_queued = false;
    koema_comp.state.impose_cursor(Some(CursorIcon::EwResize));
    assert!(koema_comp.state.redraw_queued);
    assert_eq!(
        koema_comp.state.cursor.current(),
        CursorImageStatus::Named(CursorIcon::EwResize)
    );
    device.set_shape(serial, Shape::Text);
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(
        koema_comp.state.cursor.current(),
        CursorImageStatus::Named(CursorIcon::EwResize),
        "the app's request does not override the imposed shape"
    );
    app.pointer.set_cursor(serial, None, 0, 0);
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(
        koema_comp.state.cursor.current(),
        CursorImageStatus::Named(CursorIcon::EwResize)
    );

    koema_comp.state.redraw_queued = false;
    koema_comp.state.impose_cursor(None);
    assert!(koema_comp.state.redraw_queued);
    assert_eq!(
        koema_comp.state.cursor.current(),
        CursorImageStatus::Hidden,
        "the app's latest request is back"
    );
}

#[test]
fn leaving_the_app_brings_the_default_pointer_back() {
    let mut koema_comp = Headless::new();
    let mut app = app_under_pointer(&mut koema_comp);
    let device = shape_device(&mut koema_comp, &mut app);
    device.set_shape(app.client.events.pointer_enter_serial, Shape::Text);
    koema_comp.roundtrip(&mut app.client);

    koema_comp.motion(900.0, 600.0);
    koema_comp.roundtrip(&mut app.client);
    assert!(app.client.events.pointer_focus.is_none());
    assert_eq!(
        koema_comp.state.cursor.current(),
        CursorImageStatus::default_named()
    );
}

// "Imagem renderizada": the pointer in the frame, drawn by Mesa's software EGL device. The
// built-in arrow (64x64, hotspot (1, 1)) stands for the theme, so no installed theme matters:
// its pixel (2, 2) is white and (4, 10) black.

// in the rendered image's RGBA order; buffers are painted in memory order [B, G, R, A]
const GREEN: [u8; 4] = [0, 255, 0, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// RGBA of pixel (x, y) of a rendered image.
fn px(image: &[u8], x: i32, y: i32) -> [u8; 4] {
    let i = ((y * OUTPUT_SIZE.0 + x) * 4) as usize;
    image[i..i + 4].try_into().unwrap()
}

/// `app_under_pointer` with a green window and the drawn pointer turned on.
fn green_app_under_drawn_pointer(koema_comp: &mut Headless) -> App {
    let mut app = app_under_pointer(koema_comp);
    let green = |_, _| [0, 255, 0, 255];
    let buffer = app.client.painted_buffer(&app.shm, 400, 300, Some(green));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.damage_buffer(0, 0, 400, 300);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    koema_comp.state.cursor.draw(None, 24);
    app
}

#[test]
fn the_pointer_is_drawn_over_a_window_with_its_hotspot_at_the_pointer() {
    let mut renderer = software_renderer();
    let mut koema_comp = Headless::new();
    let _app = green_app_under_drawn_pointer(&mut koema_comp);
    let image = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);

    let white = px(&image, 201, 201);
    assert!(white.iter().all(|&c| c > 240), "the arrow's edge: {white:?}");
    assert_eq!(px(&image, 203, 209), [0, 0, 0, 255], "the arrow's inside");
    assert_eq!(px(&image, 240, 240), GREEN, "the window around the arrow");
    let (x, y, size) = (190, 190, 48);
    let crop: Vec<u8> = (y..y + size)
        .flat_map(|row| (x..x + size).map(move |col| (col, row)))
        .flat_map(|(col, row)| px(&image, col, row))
        .collect();
    reference::assert_matches_reference("pointer-over-window", (size as u32, size as u32), &crop);
}

#[test]
fn a_hidden_pointer_is_not_drawn() {
    let mut renderer = software_renderer();
    let mut koema_comp = Headless::new();
    let mut app = green_app_under_drawn_pointer(&mut koema_comp);
    app.pointer
        .set_cursor(app.client.events.pointer_enter_serial, None, 0, 0);
    koema_comp.roundtrip(&mut app.client);
    let image = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);
    for (x, y) in [(201, 201), (203, 209)] {
        assert_eq!(px(&image, x, y), GREEN);
    }
}

#[test]
fn the_apps_own_pointer_surface_is_drawn_with_its_hotspot_at_the_pointer() {
    let mut renderer = software_renderer();
    let mut koema_comp = Headless::new();
    let mut app = green_app_under_drawn_pointer(&mut koema_comp);
    let compositor: wl_compositor::WlCompositor = app.client.bind(6);
    let surface = compositor.create_surface(&app.client.qh, ());
    let red = |_, _| [0, 0, 255, 255];
    surface.attach(Some(&app.client.painted_buffer(&app.shm, 8, 8, Some(red))), 0, 0);
    surface.commit();
    app.pointer
        .set_cursor(app.client.events.pointer_enter_serial, Some(&surface), 3, 4);
    koema_comp.roundtrip(&mut app.client);

    // the pointer is at (200, 200): the 8x8 square spans (197, 196) to (204, 203)
    let image = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);
    assert_eq!([px(&image, 197, 196), px(&image, 204, 203)], [RED; 2]);
    assert_eq!([px(&image, 196, 196), px(&image, 205, 203)], [GREEN; 2]);

    // wl_surface.offset moves the image by (1, 1) and so the hotspot to (2, 3)
    surface.offset(1, 1);
    surface.commit();
    koema_comp.roundtrip(&mut app.client);
    let image = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);
    assert_eq!([px(&image, 198, 197), px(&image, 205, 204)], [RED; 2]);
    assert_eq!(px(&image, 197, 196), GREEN);
}

/// The shell's bar, opaque blue, blurring what is behind it.
fn blue_bar(koema_comp: &mut Headless) -> (TestClient, Bar) {
    let mut shell = koema_comp.connect_shell();
    let (bar, effects) = open_bar_with_effects(koema_comp, &mut shell);
    let shm: wl_shm::WlShm = shell.bind(1);
    let blue = |_, _| [255, 0, 0, 255];
    let buffer = shell.painted_buffer(&shm, OUTPUT_SIZE.0, BAR_HEIGHT as i32, Some(blue));
    bar.surface.attach(Some(&buffer), 0, 0);
    effects.set_blur(0, 0, OUTPUT_SIZE.0, BAR_HEIGHT as i32, 12, 3);
    bar.surface.commit();
    koema_comp.roundtrip(&mut shell);
    (shell, bar)
}

#[test]
fn the_pointer_is_drawn_in_front_of_the_bar() {
    let mut renderer = software_renderer();
    let mut koema_comp = Headless::new();
    let _app = green_app_under_drawn_pointer(&mut koema_comp);
    let _bar = blue_bar(&mut koema_comp);
    koema_comp.motion(600.0, 680.0);
    let image = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);
    assert_eq!(px(&image, 640, 700), BLUE, "the bar");
    assert_eq!(px(&image, 603, 689), [0, 0, 0, 255], "the arrow over the bar");
}

#[test]
fn moving_the_pointer_redraws_only_where_it_was_and_where_it_is() {
    let mut renderer = software_renderer();
    let mut koema_comp = Headless::new();
    let _app = green_app_under_drawn_pointer(&mut koema_comp);
    let _bar = blue_bar(&mut koema_comp);
    let mut effects = BackgroundEffects::default();
    let mut texture: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr8888, OUTPUT_SIZE.into())
        .unwrap();
    let mut damage_tracker = OutputDamageTracker::from_output(&koema_comp.output);
    let mut draw = |koema_comp: &mut Headless, age| {
        let mut framebuffer = renderer.bind(&mut texture).unwrap();
        effects
            .draw(
                &mut koema_comp.state,
                &koema_comp.output,
                &mut renderer,
                &mut framebuffer,
                &mut damage_tracker,
                age,
            )
            .unwrap()
    };
    draw(&mut koema_comp, 0);

    // over the window, then over the bar and its Desfoque, then along the bar
    for (from, to) in [
        ((200, 200), (300, 250)),
        ((300, 250), (600, 680)),
        ((600, 680), (700, 690)),
    ] {
        koema_comp.motion(to.0 as f64, to.1 as f64);
        let damage = draw(&mut koema_comp, 1).expect("the pointer moved: a frame is drawn");
        // the arrow's 64x64 image, its hotspot (1, 1) at the pointer, within the monitor
        let rect = |(x, y): (i32, i32)| {
            Rectangle::<i32, Physical>::new((x - 1, y - 1).into(), (64, 64).into())
                .intersection(Rectangle::from_size(OUTPUT_SIZE.into()))
                .unwrap()
        };
        let (old, new) = (rect(from), rect(to));
        for r in &damage {
            assert!(
                old.contains_rect(*r) || new.contains_rect(*r),
                "{from:?} to {to:?}: {r:?} is outside {old:?} and {new:?}"
            );
        }
        let area = |r: &Rectangle<i32, Physical>| r.size.w * r.size.h;
        assert!(damage.iter().any(|r| r.overlaps(old)) && damage.iter().any(|r| r.overlaps(new)));
        assert!(damage.iter().map(area).sum::<i32>() >= area(&old) + area(&new));
    }
}

/// Who has the pointer among `app`'s surfaces and how many presses it got, after one click with
/// the mouse left where it is.
fn clicked_where_it_is(koema_comp: &mut Headless, app: &mut App) -> (Option<wl_surface::WlSurface>, usize) {
    let before = app.client.events.button_presses.len();
    koema_comp.press(BTN_LEFT);
    koema_comp.release(BTN_LEFT);
    koema_comp.roundtrip(&mut app.client);
    let events = &app.client.events;
    (events.pointer_focus.clone(), events.button_presses.len() - before)
}

/// The mouse left still over a menu that goes: the window under it has the pointer, and the next
/// click, at once. The same when the app only takes the menu's picture away, and when a submenu
/// goes and the menu it came from is under the pointer.
#[test]
fn what_a_menu_covered_has_the_still_pointer_as_the_menu_goes() {
    let mut koema_comp = Headless::new();
    let mut app = app_under_pointer(&mut koema_comp);
    let window = app.xdg_surface.clone();

    let (first, _) = menu(&mut koema_comp, &mut app, &window, (50, 50), (200, 150), SLIDE);
    koema_comp.motion(250.0, 250.0);
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(app.client.events.pointer_focus.as_ref(), Some(&first.surface));
    first.destroy();
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(
        app.client.events.pointer_focus.as_ref(),
        Some(&app.surface),
        "destroyed"
    );
    assert_eq!(
        clicked_where_it_is(&mut koema_comp, &mut app),
        (Some(app.surface.clone()), 1)
    );

    let (parent, _) = menu(&mut koema_comp, &mut app, &window, (50, 50), (200, 150), SLIDE);
    let (submenu, _) = menu(
        &mut koema_comp,
        &mut app,
        &parent.xdg_surface.clone(),
        (50, 50),
        (200, 150),
        SLIDE,
    );
    koema_comp.motion(251.0, 251.0);
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(app.client.events.pointer_focus.as_ref(), Some(&submenu.surface));
    submenu.destroy();
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(
        clicked_where_it_is(&mut koema_comp, &mut app),
        (Some(parent.surface.clone()), 1),
        "the submenu went"
    );
    parent.surface.attach(None, 0, 0);
    parent.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(
        clicked_where_it_is(&mut koema_comp, &mut app),
        (Some(app.surface.clone()), 1),
        "hidden, not destroyed"
    );
}

/// A window that goes with the still pointer on it, or on a menu of its own, leaves the pointer
/// to the window behind it, which gets the next click.
#[test]
fn the_window_behind_has_the_still_pointer_as_the_one_in_front_goes() {
    for with_a_menu in [false, true] {
        let mut koema_comp = Headless::new();
        let mut behind = app_under_pointer(&mut koema_comp);
        let mut front = koema_comp.open_app(400, 300);
        koema_comp.place(&front, 100, 100);
        if with_a_menu {
            let window = front.xdg_surface.clone();
            menu(&mut koema_comp, &mut front, &window, (50, 50), (200, 150), SLIDE);
        }
        koema_comp.motion(250.0, 250.0);
        koema_comp.sync(&mut [&mut behind, &mut front]);
        assert_eq!(behind.client.events.pointer_focus, None);
        // the whole app goes, as one that ends
        drop(front);
        for _ in 0..3 {
            koema_comp.roundtrip(&mut behind.client);
        }
        assert_eq!(
            clicked_where_it_is(&mut koema_comp, &mut behind),
            (Some(behind.surface.clone()), 1),
            "with a menu: {with_a_menu}"
        );
    }
}

/// A still screen stays still: nothing under the pointer changed, so nothing is said again, with
/// the pointer on a window, on nothing, and while a menu of the bar holds it over a window.
#[test]
fn a_still_pointer_with_nothing_changed_under_it_asks_for_no_redraw() {
    let mut koema_comp = Headless::new();
    let mut app = app_under_pointer(&mut koema_comp);
    let still = |koema_comp: &mut Headless, app: &mut App, place: &str| {
        koema_comp.roundtrip(&mut app.client);
        let before = app.client.events.pointer_motions;
        // the end of a dispatch alone: reading what a program sent asks for a redraw by itself
        koema_comp.state.redraw_queued = false;
        for _ in 0..3 {
            koema_comp.state.after_dispatch();
        }
        assert!(!koema_comp.state.redraw_queued, "{place}");
        koema_comp.roundtrip(&mut app.client);
        assert_eq!(app.client.events.pointer_motions, before, "{place}");
    };
    still(&mut koema_comp, &mut app, "on a window");
    koema_comp.motion(900.0, 200.0);
    still(&mut koema_comp, &mut app, "on nothing");

    let mut shell = koema_comp.connect();
    let bar = open_bar(&mut koema_comp, &mut shell);
    let seat: wl_seat::WlSeat = shell.bind(5);
    let _pointer = seat.get_pointer(&shell.qh, ());
    koema_comp.roundtrip(&mut shell);
    koema_comp.click(1250.0, 700.0);
    koema_comp.roundtrip(&mut shell);
    let serial = shell.events.button_presses.last().expect("a press on the bar").0;
    let button = (1230, 0, 40, 48);
    let bars = open_menu(
        &mut koema_comp,
        &mut shell,
        &bar,
        &seat,
        serial,
        button,
        (200, 150),
    );
    koema_comp.motion(200.0, 200.0);
    still(&mut koema_comp, &mut app, "on a window, a menu of the bar open");
    assert_eq!(app.client.events.pointer_focus, None, "the menu has the pointer");

    // Esc closes it with the mouse on it: the window behind has the pointer without it moving
    koema_comp.place(&app, 900, 300);
    koema_comp.motion(1150.0, 560.0);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.pointer_focus.as_ref(), Some(&bars.surface));
    bars.destroy();
    koema_comp.roundtrip(&mut shell);
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(app.client.events.pointer_focus.as_ref(), Some(&app.surface));
    assert_eq!(
        clicked_where_it_is(&mut koema_comp, &mut app),
        (Some(app.surface.clone()), 1),
        "the bar's menu closed"
    );
}

/// A window with a menu of the bar open over it and the pointer on both: the window, the shell,
/// and the menu.
fn menu_of_the_bar_over_a_window(koema_comp: &mut Headless) -> (App, TestClient, Bar, Menu) {
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 900, 300);
    let mut shell = koema_comp.connect();
    let bar = open_bar(koema_comp, &mut shell);
    let seat: wl_seat::WlSeat = shell.bind(5);
    let _pointer = seat.get_pointer(&shell.qh, ());
    koema_comp.roundtrip(&mut shell);
    koema_comp.click(1250.0, 700.0);
    koema_comp.roundtrip(&mut shell);
    let serial = shell.events.button_presses.last().expect("a press on the bar").0;
    let button = (1230, 0, 40, 48);
    let menu = open_menu(koema_comp, &mut shell, &bar, &seat, serial, button, (200, 150));
    koema_comp.motion(1150.0, 560.0);
    koema_comp.roundtrip(&mut shell);
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(shell.events.pointer_focus.as_ref(), Some(&menu.surface));
    (app, shell, bar, menu)
}

/// A menu of the bar that closes on the press, with the mouse left still or moved before the
/// button is let go: the release that belongs to the menu's press reaches no other program,
/// and the window behind has the pointer once it is let go, and the next click whole.
#[test]
fn the_release_of_a_press_that_closed_a_menu_of_the_bar_reaches_no_other_program() {
    for moved in [false, true] {
        let mut koema_comp = Headless::new();
        let (mut app, mut shell, _bar, menu) = menu_of_the_bar_over_a_window(&mut koema_comp);
        koema_comp.press(BTN_LEFT);
        koema_comp.roundtrip(&mut shell);
        menu.destroy();
        koema_comp.roundtrip(&mut shell);
        if moved {
            koema_comp.motion(1140.0, 550.0);
            koema_comp.motion(1130.0, 540.0);
        }
        koema_comp.roundtrip(&mut app.client);
        assert_eq!(app.client.events.pointer_focus, None, "held, moved: {moved}");
        koema_comp.release(BTN_LEFT);
        koema_comp.roundtrip(&mut app.client);
        assert_eq!(app.client.events.button_releases, 0, "moved: {moved}");
        assert_eq!(app.client.events.pointer_focus.as_ref(), Some(&app.surface));
        let clicked = clicked_where_it_is(&mut koema_comp, &mut app);
        assert_eq!(clicked, (Some(app.surface.clone()), 1));
        assert_eq!(app.client.events.button_releases, 1);
    }
}

/// A menu and a new window that appear under the still pointer have it at once, and the
/// keyboard goes where it goes without the pointer, `focus_follows_mouse` or not: the menu takes it
/// from nobody, and a new window has it only for being new.
#[test]
fn what_appears_under_the_still_pointer_has_it_and_not_the_keyboard() {
    for follows in [false, true] {
        let mut koema_comp = Headless::new();
        let file = format!("[tiling]\nfocus_follows_mouse = {follows}\n");
        koema_comp.configure(&format!("still-{follows}"), &file);
        let mut under = app_under_pointer(&mut koema_comp);
        let mut used = koema_comp.open_app(200, 200);
        koema_comp.place(&used, 900, 100);
        koema_comp.sync(&mut [&mut under, &mut used]);
        let in_use = koema_comp.window(&used);
        assert_eq!(koema_comp.state.focused_window(), Some(in_use.clone()));
        assert_eq!(under.client.events.pointer_focus.as_ref(), Some(&under.surface));

        // a menu of the window under the pointer
        let window = under.xdg_surface.clone();
        let (popup, _) = menu(&mut koema_comp, &mut under, &window, (50, 50), (200, 150), SLIDE);
        koema_comp.roundtrip(&mut under.client);
        assert_eq!(
            under.client.events.pointer_focus.as_ref(),
            Some(&popup.surface),
            "follows: {follows}"
        );
        assert_eq!(koema_comp.state.focused_window(), Some(in_use.clone()));

        // a window that comes there without the keyboard: moved, as one a program opens is placed
        koema_comp.place(&used, 100, 100);
        koema_comp.sync(&mut [&mut under, &mut used]);
        assert_eq!(under.client.events.pointer_focus, None);
        assert_eq!(used.client.events.pointer_focus.as_ref(), Some(&used.surface));

        // and a new one, which has the keyboard for being new, as with the pointer elsewhere
        let mut new = koema_comp.open_app(300, 200);
        koema_comp.place(&new, 150, 150);
        koema_comp.sync(&mut [&mut used, &mut new]);
        assert_eq!(new.client.events.pointer_focus.as_ref(), Some(&new.surface));
        assert_eq!(used.client.events.pointer_focus, None);
        assert_eq!(koema_comp.state.focused_window(), Some(koema_comp.window(&new)));
    }
}

/// With a button held nothing is said: a window that closes under it leaves the pointer to nobody
/// until the button is let go, and the window behind hears no release of a press it never had.
#[test]
fn a_window_that_closes_under_a_held_button_says_nothing_until_it_is_let_go() {
    let mut koema_comp = Headless::new();
    let mut behind = app_under_pointer(&mut koema_comp);
    let mut front = koema_comp.open_app(400, 300);
    koema_comp.place(&front, 100, 100);
    koema_comp.sync(&mut [&mut behind, &mut front]);
    assert_eq!(front.client.events.pointer_focus.as_ref(), Some(&front.surface));
    let entered = behind.client.events.pointer_enter_serial;

    koema_comp.press(BTN_LEFT);
    // one that opens under the held button is not told either
    let mut third = koema_comp.open_app(400, 300);
    koema_comp.place(&third, 100, 100);
    koema_comp.sync(&mut [&mut front, &mut third]);
    assert_eq!(front.client.events.pointer_focus.as_ref(), Some(&front.surface));
    assert_eq!(third.client.events.pointer_focus, None);
    drop(third);
    drop(front);
    for _ in 0..3 {
        koema_comp.roundtrip(&mut behind.client);
    }
    assert_eq!(behind.client.events.pointer_focus, None);
    assert_eq!(behind.client.events.pointer_enter_serial, entered);
    koema_comp.release(BTN_LEFT);
    koema_comp.roundtrip(&mut behind.client);
    assert_eq!(behind.client.events.button_releases, 0);
    assert_eq!(behind.client.events.pointer_focus.as_ref(), Some(&behind.surface));
}

/// Two windows one behind the other, whose «×» are at the same place, and a click there that closes
/// the front one; then another click, `after` that many ms, at (`dx`, 0) from it. `own_frame` when
/// the programs draw their title bars themselves. What the window behind heard: whether it was
/// asked to close, how many presses it got, and how many releases.
fn click_again_on_the_close_button(own_frame: bool, after: u32, dx: f64) -> (bool, usize, usize) {
    let mode = own_frame.then_some(Mode::ClientSide);
    let mut koema_comp = Headless::new();
    let mut behind = koema_comp.open_decorated_app(400, 300, mode);
    let mut front = koema_comp.open_decorated_app(400, 300, mode);
    for app in [&behind, &front] {
        koema_comp.place(app, 100, 100);
    }
    koema_comp.motion(470.0, 110.0);
    koema_comp.sync(&mut [&mut behind, &mut front]);
    koema_comp.click_at_time(470.0, 110.0, 1000);
    koema_comp.roundtrip(&mut front.client);
    // asked by Koema Comp's button, or pressed on its own
    let events = &front.client.events;
    assert_eq!(events.close_requested, !own_frame);
    assert_eq!(events.button_presses.len(), usize::from(own_frame));
    drop(front);
    for _ in 0..3 {
        koema_comp.roundtrip(&mut behind.client);
    }
    let at = 470.0 + dx;
    koema_comp.motion(at, 110.0);
    let time = InputTime::from_millis(1000 + after);
    koema_comp
        .state
        .pointer_button(BTN_LEFT, ButtonState::Pressed, time);
    koema_comp.roundtrip(&mut behind.client);
    koema_comp
        .state
        .pointer_button(BTN_LEFT, ButtonState::Released, time);
    koema_comp.roundtrip(&mut behind.client);
    // it has the pointer all the same
    let events = &behind.client.events;
    assert_eq!(events.pointer_focus.is_some(), own_frame);
    (
        events.close_requested,
        events.button_presses.len(),
        events.button_releases,
    )
}

/// The second click of a double click on a «×» that closed its window is nobody's: the window
/// behind stays, and hears neither the press nor the release, with Koema Comp's title bar or with
/// the program's own.
#[test]
fn the_second_click_on_a_close_button_does_not_reach_the_window_behind() {
    for own_frame in [false, true] {
        for (after, dx) in [(0, 0.0), (150, 0.0), (400, 0.0), (150, 5.0), (150, -5.0)] {
            let heard = click_again_on_the_close_button(own_frame, after, dx);
            assert_eq!(heard, (false, 0, 0), "own: {own_frame}, {after} ms, {dx}");
        }
    }
}

/// What a click on a title bar does to its window, which leaves the one behind under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Does {
    Minimise,
    Restore,
}

/// Two windows one behind the other, both maximised if the click is to restore one, and a click on
/// the front one's button that `does` it; then another click there, `after` ms later. `own_frame`
/// as in [`click_again_on_the_close_button`]. Whether the window behind did the same, and the
/// presses and releases it heard.
fn click_again_where_a_window_was(does: Does, own_frame: bool, after: u32) -> (bool, usize, usize) {
    let mode = own_frame.then_some(Mode::ClientSide);
    let mut koema_comp = Headless::new();
    let mut behind = koema_comp.open_decorated_app(400, 300, mode);
    let mut front = koema_comp.open_decorated_app(400, 300, mode);
    for app in [&mut behind, &mut front] {
        koema_comp.place(app, 100, 100);
        if does == Does::Restore {
            app.toplevel.set_maximized();
            koema_comp.sync(&mut [app]);
            koema_comp.redraw_at_configured_size(app);
        }
    }
    let windows = [&behind, &front].map(|app| koema_comp.window(app));
    let bar = koema_comp.geometry(&front);
    let buttons_from_the_right = if does == Does::Minimise { 2.5 } else { 1.5 };
    let x = f64::from(bar.loc.x + bar.size.w) - buttons_from_the_right * 46.0;
    let y = f64::from(bar.loc.y + 16);
    koema_comp.motion(x, y);
    koema_comp.sync(&mut [&mut behind, &mut front]);
    koema_comp.click_at_time(x, y, 1000);
    if own_frame {
        koema_comp.roundtrip(&mut front.client);
        assert_eq!(front.client.events.button_presses.len(), 1);
        match does {
            Does::Minimise => front.toplevel.set_minimized(),
            Does::Restore => front.toplevel.unset_maximized(),
        }
    }
    koema_comp.sync(&mut [&mut front, &mut behind]);
    if does == Does::Restore {
        koema_comp.redraw_at_configured_size(&mut front);
    }
    let state = &koema_comp.state;
    let done = windows.each_ref().map(|window| match does {
        Does::Minimise => state.is_minimized(window),
        Does::Restore => !window.is_maximized(),
    });
    assert_eq!(done, [false, true], "{does:?}, own: {own_frame}");
    koema_comp.click_at_time(x, y, 1000 + after);
    koema_comp.sync(&mut [&mut behind]);
    let did = match does {
        Does::Minimise => koema_comp.state.is_minimized(&windows[0]),
        Does::Restore => !windows[0].is_maximized(),
    };
    let events = &behind.client.events;
    (did, events.button_presses.len(), events.button_releases)
}

/// The second click of a double click on what minimises a window, or restores a maximised one, is
/// nobody's: the window behind stays as it is and hears nothing, with either title bar. Later, it
/// acts.
#[test]
fn the_second_click_on_minimise_or_restore_does_not_reach_the_window_behind() {
    let mut wrong = Vec::new();
    for does in [Does::Minimise, Does::Restore] {
        for own_frame in [false, true] {
            let own = usize::from(own_frame);
            for (after, expected) in [(150, (false, 0, 0)), (401, (!own_frame, own, own))] {
                let heard = click_again_where_a_window_was(does, own_frame, after);
                if heard != expected {
                    wrong.push(format!("{does:?}, own: {own_frame}, {after} ms: {heard:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// However long the button that took a window away was held, a second click within 0.3 s of letting
/// it go does nothing to the window behind. What still happens: a slower one does to that window
/// what the first did to the one in front.
#[test]
fn a_click_soon_after_a_long_hold_does_not_reach_the_window_behind() {
    let mut wrong = Vec::new();
    // how far from the right of the title bar, in buttons
    for (button, from_the_right) in [("minimise", 2.5), ("close", 0.5)] {
        for (held, after, reaches) in [
            (200, 150, false),
            (500, 150, false),
            (2000, 150, false),
            (2000, 300, false),
            (2000, 350, true),
        ] {
            let mut koema_comp = Headless::new();
            let mut behind = koema_comp.open_decorated_app(400, 300, None);
            let mut front = koema_comp.open_decorated_app(400, 300, None);
            for app in [&behind, &front] {
                koema_comp.place(app, 100, 100);
            }
            let windows = [&front, &behind].map(|app| koema_comp.window(app));
            let bar = koema_comp.geometry(&front);
            let x = f64::from(bar.loc.x + bar.size.w) - from_the_right * 46.0;
            koema_comp.motion(x, f64::from(bar.loc.y + 16));
            let click = |koema_comp: &mut Headless, pressed: u32, released: u32| {
                for (state, at) in [(ButtonState::Pressed, pressed), (ButtonState::Released, released)] {
                    let time = InputTime::from_millis(at);
                    koema_comp.state.pointer_button(BTN_LEFT, state, time);
                }
            };
            let gone = |koema_comp: &Headless, app: &App, at: usize| {
                app.client.events.close_requested || koema_comp.state.is_minimized(&windows[at])
            };
            click(&mut koema_comp, 1000, 1000 + held);
            koema_comp.sync(&mut [&mut front, &mut behind]);
            assert!(gone(&koema_comp, &front, 0) && !gone(&koema_comp, &behind, 1));
            if front.client.events.close_requested {
                drop(front);
                for _ in 0..3 {
                    koema_comp.sync(&mut [&mut behind]);
                }
            }
            let again = 1000 + held + after;
            click(&mut koema_comp, again, again + 50);
            koema_comp.sync(&mut [&mut behind]);
            let did = gone(&koema_comp, &behind, 1);
            if did != reaches {
                wrong.push(format!("{button}, held {held} ms, {after} ms after: {did}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The limit of the rule: the time counts from the click that took the window away alone. The next one,
/// nobody's, may be held past it, and one more right after acts on the window behind.
#[test]
fn a_third_click_right_after_a_second_long_hold_reaches_the_window_behind() {
    let mut koema_comp = Headless::new();
    let [behind, front] = [(); 2].map(|()| {
        let app = koema_comp.open_decorated_app(400, 300, None);
        koema_comp.place(&app, 100, 100);
        app
    });
    let windows = [&behind, &front].map(|app| koema_comp.window(app));
    let bar = koema_comp.geometry(&front);
    let x = f64::from(bar.loc.x + bar.size.w) - 2.5 * 46.0;
    koema_comp.motion(x, f64::from(bar.loc.y + 16));
    let mut click = |pressed: u32, released: u32| {
        for (state, at) in [(ButtonState::Pressed, pressed), (ButtonState::Released, released)] {
            let time = InputTime::from_millis(at);
            koema_comp.state.pointer_button(BTN_LEFT, state, time);
        }
        windows.each_ref().map(|window| koema_comp.state.is_minimized(window))
    };
    assert_eq!(click(1000, 1100), [false, true]);
    assert_eq!(click(1300, 1800), [false, true], "nobody's");
    assert_eq!(click(1850, 1900), [true, true], "50 ms after it");
}

/// A click whose release is never seen (a mouse unplugged with another still there) costs the next one, whenever it comes, and no
/// more: the rule does not stay armed.
#[test]
fn a_release_that_never_comes_does_not_leave_the_rule_armed() {
    for after in [400, 401, 5000] {
        let mut koema_comp = Headless::new();
        let mut behind = koema_comp.open_app(400, 300);
        let front = koema_comp.open_app(400, 300);
        for app in [&behind, &front] {
            koema_comp.place(app, 100, 100);
        }
        koema_comp.motion(200.0, 200.0);
        let pressed = InputTime::from_millis(1000);
        koema_comp
            .state
            .pointer_button(BTN_LEFT, ButtonState::Pressed, pressed);
        drop(front);
        for _ in 0..3 {
            koema_comp.sync(&mut [&mut behind]);
        }
        let clicks = [0, 500, 1000].map(|later| {
            koema_comp.click_at_time(200.0, 200.0, 1000 + after + later);
            koema_comp.sync(&mut [&mut behind]);
            behind.client.events.button_presses.len()
        });
        assert_eq!(clicks, [0, 1, 2], "{after} ms after");
    }
}

/// How many clicks minimise the first five of twelve windows in the same place, and how long that
/// takes, by the time from one press to the next and by how long each is held.
#[test]
#[ignore = "measures; run with --ignored --nocapture"]
fn a_pile_of_windows_minimised_click_after_click() {
    for held in [0, 50, 100, 150, 200, 300, 500] {
        // from one press to the next, the first pace that loses none
        let mut loses_none = None;
        for step in (200..=850).step_by(5).filter(|step| *step > held) {
            let mut koema_comp = Headless::new();
            let pile = [(); 12].map(|()| koema_comp.open_decorated_app(400, 300, None));
            for app in &pile {
                koema_comp.place(app, 100, 100);
            }
            let windows = pile.each_ref().map(|app| koema_comp.window(app));
            let bar = koema_comp.geometry(&pile[0]);
            let x = f64::from(bar.loc.x + bar.size.w) - 2.5 * 46.0;
            koema_comp.motion(x, f64::from(bar.loc.y + 16));
            let mut clicks = 0;
            let gone = |koema_comp: &Headless| {
                let state = &koema_comp.state;
                windows.iter().filter(|window| state.is_minimized(window)).count()
            };
            while gone(&koema_comp) < 5 {
                clicks += 1;
                assert!(clicks < 60, "held {held} ms, every {step} ms");
                let at = 1000 + clicks * step;
                for (state, at) in [(ButtonState::Pressed, at), (ButtonState::Released, at + held)] {
                    let time = InputTime::from_millis(at);
                    koema_comp.state.pointer_button(BTN_LEFT, state, time);
                }
            }
            let took = (clicks - 1) * step;
            eprintln!("PILE held {held} ms, every {step} ms: {clicks} clicks, {took} ms");
            loses_none = loses_none.or((clicks == 5).then_some(step));
        }
        eprintln!("PILE held {held} ms loses none from {loses_none:?} ms on");
    }
}

/// Only a click that did it: a window minimised from the bar right after a click on it leaves its
/// place to the next click, which the window behind gets.
#[test]
fn a_click_where_a_window_was_minimised_from_the_bar_is_the_window_behinds() {
    let mut koema_comp = Headless::new();
    let mut behind = koema_comp.open_app(400, 300);
    let mut front = koema_comp.open_app(400, 300);
    for app in [&behind, &front] {
        koema_comp.place(app, 100, 100);
    }
    koema_comp.click_at_time(200.0, 200.0, 1000);
    let window = koema_comp.window(&front);
    // what the bar's request does
    koema_comp.state.minimize_window(&window);
    koema_comp.sync(&mut [&mut behind, &mut front]);
    koema_comp.click_at_time(200.0, 200.0, 1150);
    koema_comp.sync(&mut [&mut behind]);
    let events = &behind.client.events;
    assert_eq!((events.button_presses.len(), events.button_releases), (1, 1));
}

/// The tile that takes the room of one minimised by a click is not minimised by the second click.
#[test]
fn the_second_click_on_minimise_does_not_minimise_the_tile_that_takes_its_room() {
    let mut koema_comp = Headless::new();
    let mut tiles = [(); 2].map(|()| koema_comp.open_decorated_app(400, 300, None));
    koema_comp.chord(&[KEY_LEFTALT, Keycode::new(20 + 8)]);
    for tile in &mut tiles {
        koema_comp.sync(&mut [tile]);
        koema_comp.redraw_at_configured_size(tile);
    }
    let windows = tiles.each_ref().map(|tile| koema_comp.window(tile));
    assert!(windows.iter().all(|window| window.is_tiled()));
    // the front one is at the left: the button of the other, at the right, is where its own will be
    let bar = koema_comp.geometry(&tiles[0]);
    let x = f64::from(bar.loc.x + bar.size.w) - 2.5 * 46.0;
    let y = f64::from(bar.loc.y + 16);
    koema_comp.click_at_time(x, y, 1000);
    for tile in &mut tiles {
        koema_comp.sync(&mut [tile]);
    }
    assert!(koema_comp.state.is_minimized(&windows[0]));
    koema_comp.redraw_at_configured_size(&mut tiles[1]);
    koema_comp.click_at_time(x, y, 1150);
    assert!(!koema_comp.state.is_minimized(&windows[1]));
    koema_comp.click_at_time(x, y, 1600);
    assert!(koema_comp.state.is_minimized(&windows[1]), "later, it is");
}

/// The click nobody gets raises no window and gives none the keyboard, at any scale: the window it
/// falls on is behind another, which has the keyboard and keeps it.
#[test]
fn the_click_nobody_gets_neither_raises_nor_focuses_a_window() {
    for scale in [1.0, 1.5, 2.0] {
        for (dx, reaches) in [(5.0, false), (6.0, true)] {
            let mut koema_comp = Headless::new();
            let output = koema_comp.output.clone();
            koema_comp.state.set_output_scale(&output, scale);
            let mut under = koema_comp.open_app(200, 150);
            koema_comp.place(&under, 20, 50);
            let mut used = koema_comp.open_app(200, 150);
            koema_comp.place(&used, 240, 50);
            let front = koema_comp.open_app(200, 150);
            koema_comp.place(&front, 20, 50);
            koema_comp.click_at_time(60.0, 100.0, 1000);
            drop(front);
            for _ in 0..3 {
                koema_comp.sync(&mut [&mut under, &mut used]);
            }
            let in_use = koema_comp.window(&used);
            assert_eq!(koema_comp.state.focused_window().as_ref(), Some(&in_use));
            let order = koema_comp.stacking();
            koema_comp.click_at_time(60.0 + dx, 100.0, 1150);
            koema_comp.sync(&mut [&mut under]);
            let kept =
                koema_comp.stacking() == order && koema_comp.state.focused_window().as_ref() == Some(&in_use);
            assert_eq!(kept, !reaches, "scale {scale}, {dx}");
            assert_eq!(under.client.events.button_presses.len(), usize::from(reaches));
        }
    }
}

/// After a double click on its title restored a window, the next press within 0.4 s is nobody's: it
/// neither moves the window nor counts for another double click. Later ones maximise it again.
#[test]
fn a_press_right_after_the_double_click_that_restores_a_window_is_nobodys() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_decorated_app(400, 300, None);
    koema_comp.place(&app, 100, 0);
    let window = koema_comp.window(&app);
    let floating = koema_comp.geometry(&app);
    let mut double_click = |koema_comp: &mut Headless, at: u32| {
        koema_comp.click_at_time(200.0, 16.0, at);
        koema_comp.click_at_time(200.0, 16.0, at + 100);
        koema_comp.sync(&mut [&mut app]);
        koema_comp.redraw_at_configured_size(&mut app);
        window.is_maximized()
    };
    assert!(double_click(&mut koema_comp, 1000));
    assert!(!double_click(&mut koema_comp, 2000));

    koema_comp.motion(200.0, 16.0);
    let time = InputTime::from_millis(2200);
    koema_comp
        .state
        .pointer_button(BTN_LEFT, ButtonState::Pressed, time);
    koema_comp.motion(260.0, 80.0);
    koema_comp.release(BTN_LEFT);
    let place = |koema_comp: &Headless| koema_comp.state.space.element_location(&window).unwrap();
    assert_eq!(place(&koema_comp), floating.loc, "not dragged");
    koema_comp.click_at_time(200.0, 16.0, 2550);
    assert!(!window.is_maximized(), "the press at 2200 is no first click");
    assert!(double_click(&mut koema_comp, 3000));
}

/// A window its program hides and shows again at once has the second click of a double click on it.
#[test]
fn a_window_hidden_and_shown_again_has_the_second_click() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 100, 100);
    koema_comp.click_at_time(200.0, 200.0, 1000);
    app.surface.attach(None, 0, 0);
    app.surface.commit();
    koema_comp.sync(&mut [&mut app]);
    assert!(koema_comp.state.space.elements().next().is_none(), "hidden");
    app.surface.commit();
    koema_comp.sync(&mut [&mut app]);
    koema_comp.redraw(&mut app, 400, 300);
    koema_comp.place(&app, 100, 100);
    koema_comp.click_at_time(200.0, 200.0, 1200);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(app.client.events.button_presses.len(), 2);
}

/// A click later than a double click, or elsewhere, acts as any other.
#[test]
fn a_later_click_or_one_elsewhere_reaches_the_window_behind_a_closed_one() {
    for (after, dx) in [(401, 0.0), (150, 6.0)] {
        let heard = click_again_on_the_close_button(false, after, dx);
        assert_eq!(heard, (true, 0, 0), "{after} ms, {dx}");
        let heard = click_again_on_the_close_button(true, after, dx);
        assert_eq!(heard, (false, 1, 1), "own title bar, {after} ms, {dx}");
    }
}

/// Only what closed its window: a second click on a window still there is its own, as a double
/// click must be; and the click after the one nobody got is anybody's again.
#[test]
fn a_double_click_on_a_window_that_stays_is_its_own() {
    let mut koema_comp = Headless::new();
    let mut behind = koema_comp.open_app(400, 300);
    let mut front = koema_comp.open_app(400, 300);
    for app in [&behind, &front] {
        koema_comp.place(app, 100, 100);
    }
    koema_comp.click_at_time(200.0, 200.0, 1000);
    koema_comp.click_at_time(200.0, 200.0, 1100);
    koema_comp.roundtrip(&mut front.client);
    assert_eq!(front.client.events.button_presses.len(), 2);
    drop(front);
    for _ in 0..3 {
        koema_comp.roundtrip(&mut behind.client);
    }
    koema_comp.click_at_time(200.0, 200.0, 1200);
    koema_comp.roundtrip(&mut behind.client);
    assert_eq!(behind.client.events.button_presses.len(), 0);
    // another button, held over a click nobody gets, is heard whole
    let events = |app: &App| {
        (
            app.client.events.button_presses.len(),
            app.client.events.button_releases,
        )
    };
    koema_comp.press(BTN_RIGHT);
    koema_comp.release(BTN_RIGHT);
    koema_comp.roundtrip(&mut behind.client);
    assert_eq!(events(&behind), (1, 1));
    koema_comp.click_at_time(200.0, 200.0, 1700);
    koema_comp.roundtrip(&mut behind.client);
    assert_eq!(events(&behind), (2, 2));
}

/// The menu of the bar closed on the press: the bar, of the same program, still has the pointer
/// with the button held, and hears it let go. Another button pressed over a window meanwhile
/// reaches it no more than the first, until both are let go.
#[test]
fn after_a_press_that_closed_its_menu_the_bar_has_the_pointer_and_no_other_program_a_button() {
    for another in [false, true] {
        let mut koema_comp = Headless::new();
        let (mut app, mut shell, bar, menu) = menu_of_the_bar_over_a_window(&mut koema_comp);
        koema_comp.press(BTN_LEFT);
        koema_comp.roundtrip(&mut shell);
        menu.destroy();
        koema_comp.roundtrip(&mut shell);
        if another {
            koema_comp.press(BTN_RIGHT);
            koema_comp.release(BTN_RIGHT);
            koema_comp.motion(1140.0, 550.0);
            koema_comp.release(BTN_LEFT);
        } else {
            koema_comp.motion(1250.0, 700.0);
            koema_comp.roundtrip(&mut shell);
            assert_eq!(shell.events.pointer_focus.as_ref(), Some(&bar.surface));
            let released = shell.events.button_releases;
            koema_comp.release(BTN_LEFT);
            koema_comp.roundtrip(&mut shell);
            assert_eq!(shell.events.button_releases, released + 1, "let go on the bar");
        }
        koema_comp.roundtrip(&mut app.client);
        let events = &app.client.events;
        assert_eq!((events.button_presses.len(), events.button_releases), (0, 0));
        koema_comp.motion(1150.0, 560.0);
        let clicked = clicked_where_it_is(&mut koema_comp, &mut app);
        assert_eq!(clicked, (Some(app.surface.clone()), 1), "another: {another}");
    }
}

/// Pressed in an open menu of the bar, dragged and let go in it: the menu has it all. And with
/// the button held from one menu of the bar, closed by it, to the next one, which gets the release.
#[test]
fn a_press_dragged_in_the_menus_of_the_bar_is_let_go_in_them() {
    let mut koema_comp = Headless::new();
    let (mut app, mut shell, bar, first) = menu_of_the_bar_over_a_window(&mut koema_comp);
    let heard = |shell: &TestClient| (shell.events.button_presses.len(), shell.events.button_releases);
    let (presses, releases) = heard(&shell);
    koema_comp.press(BTN_LEFT);
    koema_comp.motion(1160.0, 600.0);
    koema_comp.release(BTN_LEFT);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(heard(&shell), (presses + 1, releases + 1));
    assert_eq!(shell.events.pointer_focus.as_ref(), Some(&first.surface));

    koema_comp.press(BTN_LEFT);
    koema_comp.roundtrip(&mut shell);
    let serial = shell.events.button_presses.last().unwrap().0;
    first.destroy();
    koema_comp.roundtrip(&mut shell);
    let seat: wl_seat::WlSeat = shell.bind(5);
    let place = (1230, 0, 40, 48);
    let second = open_menu(
        &mut koema_comp,
        &mut shell,
        &bar,
        &seat,
        serial,
        place,
        (200, 150),
    );
    koema_comp.motion(1150.0, 560.0);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.pointer_focus.as_ref(), Some(&second.surface));
    koema_comp.release(BTN_LEFT);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(heard(&shell), (presses + 2, releases + 2));
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(app.client.events.button_releases, 0);
}

/// Print pressed with the button of such a press still held, let go while the area is chosen:
/// after the choice the pointer is the programs' again, at once and for every button.
#[test]
fn a_button_let_go_while_an_area_is_chosen_is_not_held_after_it() {
    for host_lost in [false, true] {
        a_button_ends_while_an_area_is_chosen(host_lost);
    }
}

/// Let go by the user or, `host_lost`, by the host's focus going away from the nested window.
fn a_button_ends_while_an_area_is_chosen(host_lost: bool) {
    let mut koema_comp = Headless::new();
    let (mut app, mut shell, _bar, menu) = menu_of_the_bar_over_a_window(&mut koema_comp);
    koema_comp.press(BTN_LEFT);
    koema_comp.roundtrip(&mut shell);
    menu.destroy();
    koema_comp.roundtrip(&mut shell);
    let (print, esc) = (Keycode::new(99 + 8), Keycode::new(1 + 8));
    koema_comp.chord(&[KEY_LEFTSHIFT, print]);
    assert!(koema_comp.state.choosing_area());
    match host_lost {
        true => koema_comp.state.host_focus_lost(),
        false => koema_comp.release(BTN_LEFT),
    }
    koema_comp.chord(&[esc]);
    assert!(!koema_comp.state.choosing_area());
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(app.client.events.pointer_focus.as_ref(), Some(&app.surface));

    // a right click there ends with its own release, and does not keep the pointer
    koema_comp.press(BTN_RIGHT);
    koema_comp.release(BTN_RIGHT);
    koema_comp.motion(200.0, 200.0);
    koema_comp.roundtrip(&mut app.client);
    let events = &app.client.events;
    assert_eq!((events.button_presses.len(), events.button_releases), (1, 1));
    assert_eq!(events.pointer_focus, None, "the pointer left the window");
}

/// A program may close its window on the press: the window behind, under the pointer from then on,
/// hears nothing of that click's release, nor of the click after it.
#[test]
fn a_window_that_closes_on_the_press_leaves_no_release_to_the_one_behind() {
    let mut koema_comp = Headless::new();
    let mut behind = koema_comp.open_app(400, 300);
    let front = koema_comp.open_app(400, 300);
    for app in [&behind, &front] {
        koema_comp.place(app, 100, 100);
    }
    koema_comp.motion(200.0, 200.0);
    let at = InputTime::from_millis;
    koema_comp
        .state
        .pointer_button(BTN_LEFT, ButtonState::Pressed, at(1000));
    drop(front);
    for _ in 0..3 {
        koema_comp.roundtrip(&mut behind.client);
    }
    koema_comp
        .state
        .pointer_button(BTN_LEFT, ButtonState::Released, at(1050));
    koema_comp.click_at_time(200.0, 200.0, 1200);
    koema_comp.roundtrip(&mut behind.client);
    let events = &behind.client.events;
    assert_eq!((events.button_presses.len(), events.button_releases), (0, 0));
    assert_eq!(events.pointer_focus.as_ref(), Some(&behind.surface));
}

/// A program's window, or a menu of its own, goes with the button held on it and the mouse moves
/// before it is let go: the window of another program behind hears no release of a press it never
/// had, and has the pointer and the next click whole after. A window of the same program, which heard
/// the press, hears it let go.
#[test]
fn a_release_goes_to_no_program_that_did_not_hear_the_press() {
    for (of_a_menu, own) in [(false, false), (true, false), (true, true)] {
        let case = format!("a menu: {of_a_menu}, over its own window: {own}");
        let mut koema_comp = Headless::new();
        let mut behind = app_under_pointer(&mut koema_comp);
        let mut front = koema_comp.open_app(400, 300);
        // its menu is off it, over the other window
        koema_comp.place(&front, if of_a_menu && !own { 520 } else { 100 }, 100);
        let window = front.xdg_surface.clone();
        let menu = of_a_menu.then(|| {
            let at = if own { (50, 50) } else { (-350, 50) };
            menu(&mut koema_comp, &mut front, &window, at, (200, 150), SLIDE).0
        });
        koema_comp.motion(250.0, 220.0);
        koema_comp.sync(&mut [&mut behind, &mut front]);
        let pressed = menu.as_ref().map_or(&front.surface, |menu| &menu.surface).clone();
        assert_eq!(front.client.events.pointer_focus, Some(pressed), "{case}");
        koema_comp.press(BTN_LEFT);
        koema_comp.roundtrip(&mut front.client);
        assert_eq!(front.client.events.button_presses.len(), 1, "{case}");
        let mut front = match menu {
            Some(menu) => {
                menu.destroy();
                koema_comp.roundtrip(&mut front.client);
                Some(front)
            }
            None => {
                drop(front);
                None
            }
        };
        for _ in 0..3 {
            koema_comp.roundtrip(&mut behind.client);
        }
        koema_comp.motion(240.0, 210.0);
        koema_comp.motion(230.0, 200.0);
        koema_comp.roundtrip(&mut behind.client);
        assert_eq!(behind.client.events.pointer_focus, None, "held, {case}");
        koema_comp.release(BTN_LEFT);
        koema_comp.roundtrip(&mut behind.client);
        assert_eq!(behind.client.events.button_releases, 0, "{case}");
        if let Some(front) = &mut front {
            koema_comp.roundtrip(&mut front.client);
            assert_eq!(front.client.events.button_releases, usize::from(own), "{case}");
        }
        let under = if own { front.as_mut().unwrap() } else { &mut behind };
        let clicked = clicked_where_it_is(&mut koema_comp, under);
        assert_eq!(clicked, (Some(under.surface.clone()), 1), "{case}");
    }
}

/// The same for a button pressed to choose an area, given up with Esc before it is let go.
#[test]
fn a_press_that_chose_an_area_leaves_no_release_to_the_window_under_it() {
    let mut koema_comp = Headless::new();
    let mut app = app_under_pointer(&mut koema_comp);
    let (print, esc) = (Keycode::new(99 + 8), Keycode::new(1 + 8));
    koema_comp.chord(&[KEY_LEFTSHIFT, print]);
    assert!(koema_comp.state.choosing_area());
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(app.client.events.pointer_focus, None);
    koema_comp.press(BTN_LEFT);
    koema_comp.chord(&[esc]);
    assert!(!koema_comp.state.choosing_area());
    koema_comp.release(BTN_LEFT);
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(app.client.events.button_releases, 0);
    assert_eq!(
        clicked_where_it_is(&mut koema_comp, &mut app),
        (Some(app.surface.clone()), 1)
    );
    assert_eq!(app.client.events.button_releases, 1);
}

/// Koema Comp ends the hold of a click while what was pressed lives on: another window is minimised, a
/// monitor goes, the session is locked. The release goes to no program that did not hear the
/// press, on a window or on the wallpaper, whether it is read at once or later.
#[test]
fn a_hold_koema_comp_ends_leaves_no_release_to_another_program() {
    let mut wrong = Vec::new();
    for (ends, on_a_window, at_once) in ["minimised", "monitor"]
        .into_iter()
        .flat_map(|ends| [true, false].map(|on| (ends, on)))
        .flat_map(|(ends, on)| [true, false].map(|at_once| (ends, on, at_once)))
    {
        let case = format!("{ends}, on a window: {on_a_window}, at once: {at_once}");
        let mut koema_comp = Headless::new();
        let second = koema_comp.add_output(OUTPUT_SIZE);
        let mut pressed = koema_comp.open_app(400, 300);
        koema_comp.place(&pressed, 100, 100);
        let mut other = koema_comp.open_app(300, 300);
        koema_comp.place(&other, 700, 100);
        let third = koema_comp.open_app(100, 100);
        koema_comp.place(&third, 1100, 500);
        let third = koema_comp.window(&third);
        koema_comp.motion(200.0, if on_a_window { 200.0 } else { 600.0 });
        koema_comp.sync(&mut [&mut pressed, &mut other]);
        koema_comp.press(BTN_LEFT);
        koema_comp.motion(800.0, 200.0);
        koema_comp.sync(&mut [&mut pressed, &mut other]);
        let presses = usize::from(on_a_window);
        assert_eq!(pressed.client.events.button_presses.len(), presses, "{case}");
        assert_eq!(other.client.events.pointer_focus, None, "{case}");
        match ends {
            "minimised" => koema_comp.state.minimize_window(&third),
            _ => koema_comp.state.remove_output(&second),
        }
        if !at_once {
            koema_comp.sync(&mut [&mut pressed, &mut other]);
            koema_comp.motion(810.0, 210.0);
        }
        koema_comp.release(BTN_LEFT);
        koema_comp.sync(&mut [&mut pressed, &mut other]);
        if other.client.events.button_releases != 0 {
            wrong.push(case);
            continue;
        }
        let clicked = clicked_where_it_is(&mut koema_comp, &mut other);
        assert_eq!(clicked, (Some(other.surface.clone()), 1), "{case}");
        assert_eq!(other.client.events.button_releases, 1, "{case}");
    }
    assert!(wrong.is_empty(), "a release was heard:\n{}", wrong.join("\n"));
}

/// A window moved with the modifier held never hears the press, nor the release if Koema Comp ends
/// the move first.
#[test]
fn a_move_koema_comp_ends_leaves_no_release_to_the_window_moved() {
    let mut koema_comp = Headless::new();
    let mut app = app_under_pointer(&mut koema_comp);
    let third = koema_comp.open_app(100, 100);
    koema_comp.place(&third, 1100, 500);
    let third = koema_comp.window(&third);
    koema_comp.state.key(KEY_LEFTALT, KeyState::Pressed, InputTime::now());
    koema_comp.press(BTN_LEFT);
    koema_comp.motion(220.0, 220.0);
    koema_comp.state.minimize_window(&third);
    koema_comp.motion(230.0, 230.0);
    koema_comp.release(BTN_LEFT);
    koema_comp.state.key(KEY_LEFTALT, KeyState::Released, InputTime::now());
    koema_comp.roundtrip(&mut app.client);
    let events = &app.client.events;
    assert_eq!((events.button_presses.len(), events.button_releases), (0, 0));
    let clicked = clicked_where_it_is(&mut koema_comp, &mut app);
    assert_eq!(clicked, (Some(app.surface.clone()), 1));
}

/// The session locked with a button held on a window: the lock screen hears no release of it, and has
/// the next click whole.
#[test]
fn a_button_held_as_the_session_is_locked_is_not_let_go_on_the_lock_screen() {
    let mut koema_comp = Headless::new();
    let mut app = app_under_pointer(&mut koema_comp);
    koema_comp.press(BTN_LEFT);
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(app.client.events.button_presses.len(), 1);
    let mut screen = koema_comp.lock_session();
    koema_comp.motion(210.0, 210.0);
    koema_comp.release(BTN_LEFT);
    koema_comp.roundtrip(&mut screen.client);
    assert_eq!(screen.client.events.button_releases, 0);
    koema_comp.click(210.0, 210.0);
    koema_comp.roundtrip(&mut screen.client);
    let events = &screen.client.events;
    assert_eq!((events.button_presses.len(), events.button_releases), (1, 1));
}

/// A release that never comes, the window pressed gone with it: the next click of that button is
/// nobody's, and the one after is whole. Nothing keeps the pointer for good.
#[test]
fn a_release_that_never_comes_costs_one_click() {
    let mut koema_comp = Headless::new();
    let mut behind = app_under_pointer(&mut koema_comp);
    let front = koema_comp.open_app(400, 300);
    koema_comp.place(&front, 100, 100);
    koema_comp.sync(&mut [&mut behind]);
    koema_comp.press(BTN_LEFT);
    drop(front);
    for _ in 0..3 {
        koema_comp.roundtrip(&mut behind.client);
    }
    koema_comp.motion(300.0, 300.0);
    // a click of another button does not end the wait
    koema_comp.press(BTN_RIGHT);
    koema_comp.release(BTN_RIGHT);
    for heard in [0, 1, 2] {
        koema_comp.click(300.0, 300.0);
        koema_comp.roundtrip(&mut behind.client);
        let events = &behind.client.events;
        assert_eq!((events.button_presses.len(), events.button_releases), (heard, heard));
    }
}

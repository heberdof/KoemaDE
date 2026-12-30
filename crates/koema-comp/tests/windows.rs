//! "Koema Comp sem tela": windows, focus and input.

mod common;

use std::collections::HashMap;

use koema_comp::{BTN_LEFT, BTN_RIGHT};
use smithay::{
    backend::input::{Axis, KeyState},
    input::pointer::AxisFrame,
    reexports::wayland_server::protocol::wl_surface::WlSurface as ServerSurface,
    utils::Rectangle,
};
use wayland_client::{
    Proxy,
    protocol::{wl_compositor, wl_shm},
};
use wayland_protocols::xdg::shell::client::{
    xdg_positioner::{self, ConstraintAdjustment as May},
    xdg_toplevel, xdg_wm_base,
};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::Anchor;

use common::*;

#[test]
fn headless_compositor_offers_the_globals_a_window_needs() {
    let mut koema_comp = Headless::new();
    let client = koema_comp.connect();

    let globals = client.global_names();
    for needed in ["wl_compositor", "wl_shm", "xdg_wm_base", "wl_seat"] {
        assert!(globals.contains(&needed), "missing {needed} in {globals:?}");
    }
}

#[test]
fn an_app_is_told_koema_comp_maximises_goes_fullscreen_and_minimises_but_has_no_window_menu() {
    let mut koema_comp = Headless::new();
    let app = koema_comp.open_app(400, 300);
    let mut told = app.client.events.wm_capabilities.clone();
    told.sort();
    let expected = [
        xdg_toplevel::WmCapabilities::Maximize,
        xdg_toplevel::WmCapabilities::Fullscreen,
        xdg_toplevel::WmCapabilities::Minimize,
    ];
    assert_eq!(told, expected.map(u32::from));
}

#[test]
fn new_window_gets_initial_configure_and_is_mapped() {
    let mut koema_comp = Headless::new();
    let mut client = koema_comp.connect();
    let compositor: wl_compositor::WlCompositor = client.bind(6);
    let wm_base: xdg_wm_base::XdgWmBase = client.bind(6);
    let shm: wl_shm::WlShm = client.bind(1);

    let surface = compositor.create_surface(&client.qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &client.qh, ());
    let _toplevel = xdg_surface.get_toplevel(&client.qh, ());
    surface.commit(); // first commit has no buffer: the compositor must answer with a configure
    koema_comp.roundtrip(&mut client);

    assert_eq!(
        client.events.xdg_configures.len(),
        1,
        "expected exactly one initial configure"
    );
    xdg_surface.ack_configure(client.events.xdg_configures[0]);
    surface.attach(Some(&client.shm_buffer(&shm, 100, 80)), 0, 0);
    surface.commit();
    koema_comp.roundtrip(&mut client);

    let server_surface: ServerSurface = client
        .server_client
        .object_from_protocol_id(&koema_comp.state.display_handle, surface.id().protocol_id())
        .unwrap();
    let window = koema_comp
        .state
        .space
        .elements()
        .find(|w| w.toplevel().unwrap().wl_surface() == &server_surface)
        .cloned()
        .expect("window is in the space");
    assert_eq!(
        koema_comp.state.space.element_geometry(&window),
        // in the middle of the monitor
        Some(Rectangle::new((590, 320).into(), (100, 80).into())),
        "the window is mapped with its buffer's size"
    );
}

#[test]
fn clicking_a_window_focuses_and_raises_it_and_keys_reach_only_that_app() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(100, 100);
    let mut b = koema_comp.open_app(100, 100);
    koema_comp.place(&a, 300, 0);
    koema_comp.place(&b, 0, 0);
    let (window_a, window_b) = (koema_comp.window(&a), koema_comp.window(&b));

    koema_comp.click(350.0, 50.0);
    koema_comp.type_key(KEY_A);
    koema_comp.sync(&mut [&mut a, &mut b]);

    assert_eq!(a.client.events.keyboard_focus.as_ref(), Some(&a.surface));
    assert_eq!(b.client.events.keyboard_focus, None);
    assert_eq!(
        koema_comp.stacking(),
        vec![window_b.clone(), window_a.clone()],
        "A is on top"
    );
    assert_eq!(a.client.events.keys, vec![KEY_A]);
    assert_eq!(
        b.client.events.keys,
        Vec::<u32>::new(),
        "B is not focused and gets no keys"
    );

    koema_comp.click(50.0, 50.0);
    koema_comp.type_key(KEY_B);
    koema_comp.sync(&mut [&mut a, &mut b]);

    assert_eq!(
        koema_comp.stacking(),
        vec![window_a, window_b],
        "B is back on top"
    );
    assert_eq!(a.client.events.keys, vec![KEY_A]);
    assert_eq!(b.client.events.keys, vec![KEY_B]);
}

#[test]
fn a_new_window_opens_in_front_with_keyboard_focus() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(100, 100);
    koema_comp.place(&a, 300, 0);
    let mut b = koema_comp.open_app(100, 100);
    koema_comp.type_key(KEY_B);
    koema_comp.sync(&mut [&mut a, &mut b]);

    assert_eq!(
        koema_comp.stacking(),
        vec![koema_comp.window(&a), koema_comp.window(&b)]
    );
    assert_eq!(b.client.events.keyboard_focus.as_ref(), Some(&b.surface));
    assert_eq!(a.client.events.keyboard_focus, None, "A lost the focus to B");
    assert_eq!(b.client.events.keys, vec![KEY_B]);
    assert_eq!(a.client.events.keys, Vec::<u32>::new());
}

#[test]
fn closing_the_focused_window_focuses_the_one_right_behind_it() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(100, 100);
    let mut b = koema_comp.open_app(100, 100);
    let mut c = koema_comp.open_app(100, 100);
    koema_comp.place(&b, 300, 0);
    koema_comp.click(350.0, 50.0); // stacking, bottom to top: A, C, B
    let (window_a, window_c) = (koema_comp.window(&a), koema_comp.window(&c));

    b.toplevel.destroy();
    b.surface.destroy();
    koema_comp.sync(&mut [&mut b]);
    koema_comp.type_key(KEY_A);
    koema_comp.sync(&mut [&mut a, &mut b, &mut c]);

    assert_eq!(koema_comp.stacking(), vec![window_a, window_c]);
    assert_eq!(c.client.events.keyboard_focus.as_ref(), Some(&c.surface));
    assert_eq!(c.client.events.keys, vec![KEY_A]);
    assert_eq!(a.client.events.keys, Vec::<u32>::new());
}

#[test]
fn an_app_that_exits_passes_the_focus_to_the_window_right_behind_it() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(100, 100);
    let b = koema_comp.open_app(100, 100);
    let window_a = koema_comp.window(&a);

    drop(b);
    koema_comp.dispatch(); // the server sees the disconnection
    koema_comp.type_key(KEY_A);
    koema_comp.sync(&mut [&mut a]);

    assert_eq!(koema_comp.stacking(), vec![window_a]);
    assert_eq!(a.client.events.keyboard_focus.as_ref(), Some(&a.surface));
    assert_eq!(a.client.events.keys, vec![KEY_A]);
}

#[test]
fn pointer_clicks_and_scroll_reach_the_app_under_the_pointer() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(100, 100);
    let mut b = koema_comp.open_app(100, 100);
    koema_comp.place(&a, 300, 0);
    koema_comp.place(&b, 0, 0);

    koema_comp.click(350.0, 50.0);
    koema_comp
        .state
        .pointer_axis(AxisFrame::new(time()).value(Axis::Vertical, 10.0));
    koema_comp.sync(&mut [&mut a, &mut b]);

    assert_eq!(a.client.events.pointer_focus.as_ref(), Some(&a.surface));
    assert_eq!(b.client.events.pointer_focus, None);
    let buttons: Vec<u32> = a.client.events.button_presses.iter().map(|p| p.1).collect();
    assert_eq!(buttons, vec![BTN_LEFT]);
    assert_eq!(a.client.events.vertical_scroll, vec![10.0]);
    assert!(b.client.events.button_presses.is_empty());
    assert!(b.client.events.vertical_scroll.is_empty());

    koema_comp.motion(50.0, 50.0);
    koema_comp.sync(&mut [&mut a, &mut b]);
    assert_eq!(a.client.events.pointer_focus, None, "the pointer left A");
    assert_eq!(b.client.events.pointer_focus.as_ref(), Some(&b.surface));
}

#[test]
fn dragging_the_title_bar_drawn_by_the_app_moves_the_window() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(200, 100);
    koema_comp.place(&a, 100, 100);

    koema_comp.motion(150.0, 110.0);
    koema_comp.press(BTN_LEFT);
    koema_comp.sync(&mut [&mut a]);
    let (serial, _) = *a
        .client
        .events
        .button_presses
        .last()
        .expect("the app saw the press");
    a.toplevel._move(&a.seat, serial); // what an app does on a press on its title bar
    koema_comp.sync(&mut [&mut a]);
    koema_comp.motion(250.0, 160.0);
    koema_comp.release(BTN_LEFT);
    koema_comp.sync(&mut [&mut a]);

    assert_eq!(
        koema_comp.geometry(&a),
        Rectangle::new((200, 150).into(), (200, 100).into())
    );
}

#[test]
fn dragging_the_border_drawn_by_the_app_resizes_the_window() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(200, 100);
    koema_comp.place(&a, 100, 100);

    koema_comp.motion(298.0, 198.0);
    koema_comp.press(BTN_LEFT);
    koema_comp.sync(&mut [&mut a]);
    let (serial, _) = *a
        .client
        .events
        .button_presses
        .last()
        .expect("the app saw the press");
    a.toplevel
        .resize(&a.seat, serial, xdg_toplevel::ResizeEdge::BottomRight);
    koema_comp.sync(&mut [&mut a]);
    koema_comp.motion(348.0, 228.0);
    koema_comp.release(BTN_LEFT);
    koema_comp.sync(&mut [&mut a]);
    koema_comp.redraw_at_configured_size(&mut a);

    assert_eq!(a.client.events.toplevel_sizes.last(), Some(&(250, 130)));
    assert_eq!(
        koema_comp.geometry(&a),
        Rectangle::new((100, 100).into(), (250, 130).into())
    );
}

#[test]
fn modifier_and_left_drag_moves_any_window_without_clicking_the_app() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(200, 100);
    let mut b = koema_comp.open_app(100, 100);
    koema_comp.place(&a, 100, 100);
    koema_comp.place(&b, 400, 400);

    koema_comp.modifier_drag(BTN_LEFT, (150.0, 150.0), (180.0, 110.0));
    koema_comp.sync(&mut [&mut a, &mut b]);

    assert_eq!(
        koema_comp.geometry(&a),
        Rectangle::new((130, 60).into(), (200, 100).into())
    );
    assert_eq!(
        koema_comp.stacking().last(),
        Some(&koema_comp.window(&a)),
        "A was raised"
    );
    assert_eq!(a.client.events.keyboard_focus.as_ref(), Some(&a.surface));
    assert!(
        a.client.events.button_presses.is_empty(),
        "the drag is not a click in the app"
    );
}

#[test]
fn keys_held_when_koema_comp_loses_the_host_focus_are_released() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(200, 100);
    koema_comp.place(&a, 100, 100);

    // Alt+Tab out of the nested Koema Comp: the host never delivers the Alt release
    koema_comp.state.key(KEY_LEFTALT, KeyState::Pressed, time());
    koema_comp.state.host_focus_lost();
    koema_comp.click(150.0, 150.0);
    koema_comp.motion(180.0, 110.0);
    koema_comp.sync(&mut [&mut a]);

    assert_eq!(
        koema_comp.geometry(&a),
        Rectangle::new((100, 100).into(), (200, 100).into())
    );
    assert_eq!(
        a.client.events.button_presses.len(),
        1,
        "a plain click reaches the app"
    );
}

/// A press on the background unfocuses the window (the host's window then looks inactive); the
/// host never delivers the release of a button still held when it loses the focus, and with it
/// left, no click would reach the window nor focus it again.
#[test]
fn buttons_held_when_koema_comp_loses_the_host_focus_are_released() {
    for button in [BTN_LEFT, BTN_RIGHT, 0x112] {
        let mut koema_comp = Headless::new();
        let mut a = koema_comp.open_app(200, 100);
        koema_comp.place(&a, 100, 100);
        let window = koema_comp.window(&a);
        koema_comp.motion(900.0, 600.0);
        koema_comp.press(button);
        assert!(!window.is_activated(), "a press on the background unfocuses it");

        koema_comp.state.host_focus_lost();
        koema_comp.click(150.0, 150.0);
        koema_comp.sync(&mut [&mut a]);

        assert!(
            window.is_activated(),
            "button {button:#x}: the click focuses it again"
        );
        assert_eq!(
            a.client.events.button_presses.len(),
            1,
            "button {button:#x}: the click reaches the app"
        );
    }
}

#[test]
fn modifier_and_right_drag_resizes_any_window_from_the_nearest_corner() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(200, 100);
    koema_comp.place(&a, 100, 100);

    // near the bottom-right corner: the top-left stays put
    koema_comp.modifier_drag(BTN_RIGHT, (280.0, 180.0), (330.0, 200.0));
    koema_comp.sync(&mut [&mut a]);
    koema_comp.redraw_at_configured_size(&mut a);
    assert_eq!(
        koema_comp.geometry(&a),
        Rectangle::new((100, 100).into(), (250, 120).into())
    );

    // near the top-left corner: the bottom-right stays put
    koema_comp.modifier_drag(BTN_RIGHT, (110.0, 110.0), (150.0, 90.0));
    koema_comp.sync(&mut [&mut a]);
    koema_comp.redraw_at_configured_size(&mut a);
    assert_eq!(
        koema_comp.geometry(&a),
        Rectangle::new((140, 80).into(), (210, 140).into())
    );
    assert!(
        a.client.events.button_presses.is_empty(),
        "the drag is not a click in the app"
    );
}

#[test]
fn a_surface_is_handed_to_the_early_import_as_it_commits() {
    let mut koema_comp = Headless::new();
    let committed = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = committed.clone();
    koema_comp.state.early_import = Some(Box::new(move |_| count.set(count.get() + 1)));
    let _app = koema_comp.open_app(100, 100);
    assert!(committed.get() > 0, "the window's content came before any frame");
}

/// Where a menu of `app`, 200 wide and `height` high, asked with its top left corner `at` in the
/// window, is put on the monitor: its top and its bottom.
fn menu_from(koema_comp: &mut Headless, app: &mut App, at: i32, height: i32, may: May) -> (i32, i32) {
    let window = koema_comp.window(app);
    let content = koema_comp.geometry(app).loc.y + window.title_bar_height();
    let parent = app.xdg_surface.clone();
    let (menu, put) = menu(koema_comp, app, &parent, (50, at), (200, height), may);
    menu.destroy();
    koema_comp.roundtrip(&mut app.client);
    (content + put.1, content + put.1 + put.3)
}

/// A menu of a window is put where nothing of the Koema Shell covers it: the monitor less what
/// the bar reserves. With no bar it has the whole monitor, and so has the menu of a window in
/// tela cheia, which covers the bar.
#[test]
fn a_menu_is_not_put_behind_the_bar() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 100, 350);
    let from_the_middle = |koema_comp: &mut Headless, app: &mut App| {
        let (top, bottom) = menu_from(koema_comp, app, 200, 200, SLIDE);
        assert_eq!(bottom - top, 200, "whole");
        bottom
    };
    assert_eq!(
        from_the_middle(&mut koema_comp, &mut app),
        OUTPUT_SIZE.1,
        "no bar"
    );

    let mut shell = koema_comp.connect();
    let _bar = open_bar(&mut koema_comp, &mut shell);
    let free = OUTPUT_SIZE.1 - BAR_HEIGHT as i32;
    assert_eq!(from_the_middle(&mut koema_comp, &mut app), free, "with the bar");

    app.toplevel.set_fullscreen(None);
    koema_comp.sync(&mut [&mut app]);
    let (_, bottom) = menu_from(&mut koema_comp, &mut app, 600, 200, SLIDE);
    assert_eq!(bottom, OUTPUT_SIZE.1, "in tela cheia");
}

/// A menu higher than what the bar leaves shrinks to it if the program lets it, even one much
/// higher than the monitor; one that may not shrink is put where the bar covers the least of it.
#[test]
fn a_menu_higher_than_the_free_area_shrinks_or_is_covered_the_least() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 100, 350);
    let mut shell = koema_comp.connect();
    let _bar = open_bar(&mut koema_comp, &mut shell);
    let free = OUTPUT_SIZE.1 - BAR_HEIGHT as i32;
    let shrinks = SLIDE | May::ResizeY;

    for height in [free + 20, 3 * OUTPUT_SIZE.1] {
        let put = menu_from(&mut koema_comp, &mut app, 200, height, shrinks);
        assert_eq!(put, (0, free), "{height} high");
    }
    // from the top, so that the least of it is behind the bar
    let put = menu_from(&mut koema_comp, &mut app, 200, free + 20, SLIDE);
    assert_eq!(put, (0, free + 20), "it may only slide");
    // a program that only shrinks, as GTK's do when turning up is no help, opened near the bar
    let put = menu_from(&mut koema_comp, &mut app, 200, free, May::FlipY | May::ResizeY);
    assert_eq!(put.1, free, "opened where it was asked");
    assert!(put.0 > 350, "{put:?}");
}

/// A strip of the Koema Shell at the top of the first monitor, `height` high, which it reserves,
/// as the Ilha's.
fn strip_at_the_top(koema_comp: &mut Headless, c: &mut TestClient, height: i32) -> Bar {
    let bar = open_bar(koema_comp, c);
    bar.layer.set_anchor(Anchor::Top | Anchor::Left | Anchor::Right);
    bar.layer.set_size(0, height as u32);
    bar.layer.set_exclusive_zone(height);
    bar.surface.commit();
    koema_comp.roundtrip(c);
    let shm: wl_shm::WlShm = c.bind(1);
    let (serial, width, height) = *c.events.layer_configures.last().unwrap();
    bar.layer.ack_configure(serial);
    let buffer = c.shm_buffer(&shm, width as i32, height as i32);
    bar.surface.attach(Some(&buffer), 0, 0);
    bar.surface.commit();
    koema_comp.roundtrip(c);
    bar
}

/// A menu that sticks out of the monitor's side and may not slide sideways, as a choice list that
/// may only turn up or down, is still kept off the bar.
#[test]
fn a_menu_out_of_the_monitors_side_is_not_put_behind_the_bar_either() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, OUTPUT_SIZE.0 - 150, 350);
    let mut shell = koema_comp.connect();
    let _bar = open_bar(&mut koema_comp, &mut shell);
    let free = OUTPUT_SIZE.1 - BAR_HEIGHT as i32;
    // 200 wide from 100 points before the monitor's edge; it would end behind the bar
    let (top, bottom) = menu_from(&mut koema_comp, &mut app, 185, 150, May::FlipY);
    assert_eq!(bottom - top, 150);
    assert!(bottom <= free, "turned up, not at {top} to {bottom}");
}

/// The strip at the top is kept free as the bar is, and one too high for what is left, but not
/// for the monitor, goes behind the two of them rather than off the monitor.
#[test]
fn a_menu_is_not_put_behind_the_strip_at_the_top() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 100, 60);
    let mut shell = koema_comp.connect();
    let _ilha = strip_at_the_top(&mut koema_comp, &mut shell, 40);
    let (top, _) = menu_from(&mut koema_comp, &mut app, -100, 200, SLIDE);
    assert_eq!(top, 40);
    let whole = OUTPUT_SIZE.1;
    let put = menu_from(&mut koema_comp, &mut app, 100, whole - 10, SLIDE);
    assert!(put.0 >= 0 && put.1 <= whole, "{put:?}");
}

/// Each monitor has its own bar, or none: the menu goes by the one its window is on. A window in
/// tela cheia on the other, or behind this one, frees nothing.
#[test]
fn a_menu_goes_by_the_bar_of_its_own_monitor() {
    let mut koema_comp = Headless::new();
    koema_comp.add_output(OUTPUT_SIZE);
    let mut shell = koema_comp.connect();
    let _bar = open_bar(&mut koema_comp, &mut shell);
    let free = OUTPUT_SIZE.1 - BAR_HEIGHT as i32;
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 100, 350);
    let bottom = |k: &mut Headless, app: &mut App| menu_from(k, app, 200, 200, SLIDE).1;
    assert_eq!(bottom(&mut koema_comp, &mut app), free);
    koema_comp.place(&app, OUTPUT_SIZE.0 + 100, 350);
    assert_eq!(bottom(&mut koema_comp, &mut app), OUTPUT_SIZE.1, "no bar there");
    let on_the_second = shell.bind_output(1);
    koema_comp.roundtrip(&mut shell);
    let _second = open_bar_on(&mut koema_comp, &mut shell, Some(&on_the_second));
    assert_eq!(bottom(&mut koema_comp, &mut app), free, "its own bar");
    koema_comp.place(&app, 100, 350);

    for (x, name) in [(OUTPUT_SIZE.0 + 100, "on the other"), (100, "behind")] {
        let mut full = koema_comp.open_app(300, 200);
        koema_comp.place(&full, x, 100);
        full.toplevel.set_fullscreen(None);
        koema_comp.sync(&mut [&mut full]);
        let window = koema_comp.window(&app);
        koema_comp.state.space.raise_element(&window, true);
        assert_eq!(bottom(&mut koema_comp, &mut app), free, "{name}");
        drop(full);
        koema_comp.sync(&mut [&mut app]);
    }
}

/// A menu of a menu, and one its program asks to have moved, are kept off the bar too.
#[test]
fn a_menu_of_a_menu_and_one_moved_by_its_program_are_not_put_behind_the_bar() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 100, 350);
    let mut shell = koema_comp.connect();
    let _bar = open_bar(&mut koema_comp, &mut shell);
    let free = OUTPUT_SIZE.1 - BAR_HEIGHT as i32;
    let content = koema_comp.geometry(&app).loc.y + koema_comp.window(&app).title_bar_height();
    let parent = app.xdg_surface.clone();
    let (first, put) = menu(&mut koema_comp, &mut app, &parent, (50, 20), (150, 200), SLIDE);
    let first_top = content + put.1;
    let (sub, put) = menu(
        &mut koema_comp,
        &mut app,
        &first.xdg_surface,
        (140, 180),
        (120, 150),
        SLIDE,
    );
    assert_eq!(first_top + put.1 + put.3, free, "the submenu");
    sub.destroy();

    let positioner = positioner_at(&app.client, 200, (150, 200));
    first.popup.reposition(&positioner, 1);
    koema_comp.roundtrip(&mut app.client);
    let (_, y, _, height) = app.client.events.popup_geometry.expect("moved");
    assert_eq!(content + y + height, free, "moved by its program");
}

/// A menu `size` big at (50, `at`) of its window, which may slide.
fn positioner_at(c: &TestClient, at: i32, size: (i32, i32)) -> xdg_positioner::XdgPositioner {
    let wm_base: xdg_wm_base::XdgWmBase = c.bind(6);
    let positioner = wm_base.create_positioner(&c.qh, ());
    positioner.set_size(size.0, size.1);
    positioner.set_anchor_rect(50, at, 1, 1);
    positioner.set_anchor(xdg_positioner::Anchor::TopLeft);
    positioner.set_gravity(xdg_positioner::Gravity::BottomRight);
    positioner.set_constraint_adjustment(SLIDE);
    positioner
}

/// A menu already open is put again when the bar comes, if its program asked for that (GTK does),
/// and stays where it is if it did not; and a bar that only draws again says nothing.
#[test]
fn an_open_menu_makes_room_for_the_bar_if_its_program_asked_for_it() {
    for asked in [true, false] {
        let mut koema_comp = Headless::new();
        let mut app = koema_comp.open_app(400, 300);
        koema_comp.place(&app, 100, 350);
        let content = koema_comp.geometry(&app).loc.y + koema_comp.window(&app).title_bar_height();
        let parent = app.xdg_surface.clone();
        let (open, _) = menu(&mut koema_comp, &mut app, &parent, (50, 20), (200, 200), SLIDE);
        let positioner = positioner_at(&app.client, 200, (200, 200));
        if asked {
            positioner.set_reactive();
        }
        open.popup.reposition(&positioner, 1);
        koema_comp.roundtrip(&mut app.client);
        let (_, y, _, height) = app.client.events.popup_geometry.take().expect("moved");
        assert_eq!(content + y + height, OUTPUT_SIZE.1, "no bar yet");
        open.xdg_surface
            .ack_configure(*app.client.events.xdg_configures.last().unwrap());
        open.surface.commit();
        koema_comp.roundtrip(&mut app.client);

        let mut shell = koema_comp.connect();
        let bar = open_bar(&mut koema_comp, &mut shell);
        koema_comp.roundtrip(&mut app.client);
        let told = app.client.events.popup_geometry.take();
        let bottom = told.map(|(_, y, _, height)| content + y + height);
        assert_eq!(
            bottom,
            asked.then_some(OUTPUT_SIZE.1 - BAR_HEIGHT as i32),
            "asked: {asked}"
        );

        bar.surface.commit();
        koema_comp.roundtrip(&mut shell);
        koema_comp.roundtrip(&mut app.client);
        assert_eq!(app.client.events.popup_geometry, None, "nothing changed");

        // the bar goes, and the menu has its room again
        if asked {
            let serial = *app.client.events.xdg_configures.last().unwrap();
            open.xdg_surface.ack_configure(serial);
            open.surface.commit();
            koema_comp.roundtrip(&mut app.client);
        }
        bar.layer.destroy();
        bar.surface.destroy();
        koema_comp.roundtrip(&mut shell);
        koema_comp.roundtrip(&mut app.client);
        let told = app.client.events.popup_geometry.take();
        let bottom = told.map(|(_, y, _, height)| content + y + height);
        assert_eq!(
            bottom,
            asked.then_some(OUTPUT_SIZE.1),
            "the bar went, asked: {asked}"
        );
    }
}

/// A menu, its submenu and that one's, each with its place from its parent: (x, y, width, height).
type Menus = Vec<(Menu, (i32, i32, i32, i32))>;

/// A menu 200x200 of a window at the bottom of the monitor, which it reaches, a submenu 100x150 of an
/// item near the menu's end, and one of that one's; all put again when the bar comes, as GTK asks.
fn menus_at_the_bottom(koema_comp: &mut Headless, app: &mut App) -> Menus {
    koema_comp.place(app, 100, 350);
    let mut parent = app.xdg_surface.clone();
    let levels = [(200, (200, 200)), (180, (100, 150)), (140, (80, 150))];
    let menus = levels.map(|(at, size)| {
        let (open, _) = menu(koema_comp, app, &parent, (50, 20), size, SLIDE);
        let positioner = positioner_at(&app.client, at, size);
        positioner.set_reactive();
        open.popup.reposition(&positioner, 1);
        koema_comp.roundtrip(&mut app.client);
        let put = app.client.events.popup_geometry.take().expect("moved");
        open.xdg_surface.ack_configure(*app.client.events.xdg_configures.last().unwrap());
        open.surface.commit();
        koema_comp.roundtrip(&mut app.client);
        parent = open.xdg_surface.clone();
        (open, put)
    });
    app.client.events.popups_put.clear();
    menus.into()
}

/// Where each of `menus` ends on the monitor.
fn bottoms(koema_comp: &mut Headless, app: &App, menus: &Menus) -> Vec<i32> {
    let mut top = koema_comp.geometry(app).loc.y + koema_comp.window(app).title_bar_height();
    let ends = menus.iter().map(|(_, (_, y, _, height))| {
        top += y;
        top + height
    });
    ends.collect()
}

/// The program answers what it was told of `menus` since the last time; each one's place follows.
fn answer(koema_comp: &mut Headless, app: &mut App, menus: &mut Menus) -> usize {
    koema_comp.roundtrip(&mut app.client);
    let told = std::mem::take(&mut app.client.events.popups_put);
    let count = told.len();
    // two changes at once: only the last one is answered
    for (popup, place) in told.into_iter().collect::<HashMap<_, _>>() {
        let (menu, put) = menus.iter_mut().find(|(menu, _)| menu.popup == popup).unwrap();
        *put = place;
        let mut serials = app.client.events.xdg_configured.iter().rev();
        let (_, serial) = serials.find(|(of, _)| *of == menu.xdg_surface).unwrap();
        menu.xdg_surface.ack_configure(*serial);
        menu.surface.commit();
    }
    koema_comp.roundtrip(&mut app.client);
    count
}

/// The bar comes and goes with a menu open and the mouse left still on it: the program is told where in
/// the menu the pointer is now, for a click with no motion to choose the item seen under it, and is
/// told once.
#[test]
fn a_menu_put_again_under_the_still_pointer_is_told_where_it_is() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(400, 300);
    let mut menus = menus_at_the_bottom(&mut koema_comp, &mut app);
    menus.drain(1..).rev().for_each(|(menu, _)| menu.destroy());
    koema_comp.roundtrip(&mut app.client);
    koema_comp.motion(200.0, 600.0);
    koema_comp.roundtrip(&mut app.client);
    let menu = menus[0].0.surface.clone();
    assert_eq!(app.client.events.pointer_focus.as_ref(), Some(&menu));
    let before = app.client.events.pointer_at;
    let mut shell = koema_comp.connect();
    let mut bar = None;
    for comes in [true, false] {
        let motions = app.client.events.pointer_motions;
        if comes {
            bar = Some(open_bar(&mut koema_comp, &mut shell));
        } else if let Some(bar) = bar.take() {
            bar.layer.destroy();
            bar.surface.destroy();
            koema_comp.roundtrip(&mut shell);
        }
        assert_eq!(answer(&mut koema_comp, &mut app, &mut menus), 1, "comes: {comes}");
        let events = &app.client.events;
        let moved = if comes { f64::from(BAR_HEIGHT) } else { 0.0 };
        assert_eq!(events.pointer_focus.as_ref(), Some(&menu));
        assert_eq!(events.pointer_at, (before.0, before.1 + moved), "comes: {comes}");
        for _ in 0..3 {
            koema_comp.roundtrip(&mut app.client);
        }
        assert_eq!(app.client.events.pointer_motions, motions + 1, "told once, comes: {comes}");
    }
}

/// The bar comes with a button held on the menu: the click is with the menu as it was pressed, and the
/// program is told of the new place as the button is let go.
#[test]
fn a_menu_put_again_with_a_button_held_is_told_where_the_pointer_is_at_the_release() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(400, 300);
    let mut menus = menus_at_the_bottom(&mut koema_comp, &mut app);
    menus.drain(1..).rev().for_each(|(menu, _)| menu.destroy());
    koema_comp.roundtrip(&mut app.client);
    koema_comp.motion(200.0, 600.0);
    koema_comp.press(BTN_LEFT);
    koema_comp.roundtrip(&mut app.client);
    let before = app.client.events.pointer_at;
    let mut shell = koema_comp.connect();
    let _bar = open_bar(&mut koema_comp, &mut shell);
    assert_eq!(answer(&mut koema_comp, &mut app, &mut menus), 1);
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(app.client.events.pointer_at, before, "held");
    koema_comp.release(BTN_LEFT);
    koema_comp.roundtrip(&mut app.client);
    koema_comp.roundtrip(&mut app.client);
    let events = &app.client.events;
    assert_eq!(events.button_releases, 1);
    assert_eq!(events.pointer_at, (before.0, before.1 + f64::from(BAR_HEIGHT)), "let go");
}

/// Submenus open as the bar comes and goes stay by their items, as near the bar as the first menu.
#[test]
fn a_submenu_is_put_again_by_where_its_menu_goes() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(400, 300);
    let mut menus = menus_at_the_bottom(&mut koema_comp, &mut app);
    let whole = OUTPUT_SIZE.1;
    assert_eq!(bottoms(&mut koema_comp, &app, &menus), [whole; 3]);
    let mut shell = koema_comp.connect();
    let bar = open_bar(&mut koema_comp, &mut shell);
    answer(&mut koema_comp, &mut app, &mut menus);
    let free = whole - BAR_HEIGHT as i32;
    assert_eq!(bottoms(&mut koema_comp, &app, &menus), [free; 3], "the bar came");
    bar.layer.destroy();
    bar.surface.destroy();
    koema_comp.roundtrip(&mut shell);
    answer(&mut koema_comp, &mut app, &mut menus);
    assert_eq!(bottoms(&mut koema_comp, &app, &menus), [whole; 3], "the bar went");
}

/// The scale or the resolution changes with a menu open: it is put again, in what the monitor has now.
#[test]
fn an_open_menu_is_put_again_as_the_scale_or_the_resolution_changes() {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    let mut app = koema_comp.open_app(400, 200);
    let mut menus = menus_at_the_bottom(&mut koema_comp, &mut app);
    let mut shell = koema_comp.connect();
    let _bar = open_bar(&mut koema_comp, &mut shell);
    answer(&mut koema_comp, &mut app, &mut menus);
    for (scale, height) in [(1.5, 720), (1.0, 720), (1.0, 600), (1.0, 720)] {
        koema_comp.state.set_output_scale(&output, scale);
        koema_comp.state.resize_output(&output, (OUTPUT_SIZE.0, height).into());
        koema_comp.roundtrip(&mut shell);
        answer(&mut koema_comp, &mut app, &mut menus);
        let free = koema_comp.usable_area();
        let end = free.loc.y + free.size.h;
        let bottoms = bottoms(&mut koema_comp, &app, &menus);
        assert!(bottoms.iter().all(|&b| b <= end), "{scale}, {height}: {bottoms:?}, {end}");
    }
}

/// Out of the monitor's side whatever is done, and fitting upward only by going behind the strip
/// at the top: it goes there, whole in its height, rather than off the bottom of the monitor.
#[test]
fn a_menu_out_of_the_side_does_not_hang_off_the_bottom_to_keep_off_the_strip() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, OUTPUT_SIZE.0 - 150, 350);
    let mut shell = koema_comp.connect();
    let _ilha = strip_at_the_top(&mut koema_comp, &mut shell, 40);
    let content = koema_comp.geometry(&app).loc.y + koema_comp.window(&app).title_bar_height();
    // 370 high at 395: down it ends at 765, turned up it begins at 26
    let put = menu_from(&mut koema_comp, &mut app, 395 - content, 370, May::FlipY);
    assert!(put.0 >= 0 && put.1 <= OUTPUT_SIZE.1, "{put:?}");
}

/// The bar is kept clear at a monitor's scale too, whole or fractional.
#[test]
fn a_menu_is_not_put_behind_the_bar_at_another_scale() {
    for scale in [1.5, 2.0] {
        let mut koema_comp = Headless::new();
        let output = koema_comp.output.clone();
        koema_comp.state.set_output_scale(&output, scale);
        let mut app = koema_comp.open_app(300, 200);
        koema_comp.place(&app, 50, 100);
        let mut shell = koema_comp.connect();
        let _bar = open_bar(&mut koema_comp, &mut shell);
        let free = koema_comp.usable_area();
        let height = koema_comp.state.space.output_geometry(&output).unwrap().size.h;
        assert_eq!(free.size.h, height - BAR_HEIGHT as i32, "scale {scale}");
        let put = menu_from(&mut koema_comp, &mut app, 180, 200, SLIDE);
        assert_eq!(put, (free.size.h - 200, free.size.h), "scale {scale}");
    }
}

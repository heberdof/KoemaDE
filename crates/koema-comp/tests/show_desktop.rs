//! "Koema Comp sem tela": "mostrar a área de trabalho".

mod common;

use koema_comp::window::WindowElement;
use koema_protocol::client::koema_shell_v1::KoemaShellV1;
use serde_json::Value;

use common::*;

fn answer(koema_comp: &mut Headless, request: &str) -> Value {
    let reply = koema_comp::query::answer(&mut koema_comp.state, request.as_bytes());
    serde_json::from_slice(&reply).unwrap()
}

/// The `show-desktop` command, done.
fn show_desktop(koema_comp: &mut Headless, apps: &mut [&mut App]) {
    let reply = answer(koema_comp, r#"{"command":"show-desktop"}"#);
    assert_eq!(reply["ok"], Value::Null, "{reply}");
    assert!(reply.get("error").is_none(), "{reply}");
    koema_comp.sync(apps);
}

fn command(koema_comp: &mut Headless, apps: &mut [&mut App], name: &str) {
    let reply = answer(koema_comp, &format!(r#"{{"command":"{name}"}}"#));
    assert!(reply.get("error").is_none(), "{name}: {reply}");
    koema_comp.sync(apps);
}

/// Each app that was asked something hears it and draws the size asked, as apps do.
fn settle(koema_comp: &mut Headless, apps: &mut [&mut App]) {
    for app in apps {
        let heard = app.client.events.xdg_configures.len();
        koema_comp.roundtrip(&mut app.client);
        if app.client.events.xdg_configures.len() > heard {
            koema_comp.redraw_at_configured_size(app);
        }
    }
}

fn minimized(koema_comp: &Headless, windows: &[&WindowElement]) -> Vec<bool> {
    windows.iter().map(|w| koema_comp.state.is_minimized(w)).collect()
}

/// Three floating windows, the last one in front and with the keyboard.
fn three(koema_comp: &mut Headless) -> [App; 3] {
    let apps = [(300, 200, 50, 60), (400, 250, 200, 150), (350, 220, 400, 100)];
    apps.map(|(width, height, x, y)| {
        let app = koema_comp.open_app(width, height);
        koema_comp.place(&app, x, y);
        app
    })
}

#[test]
fn it_minimises_every_window_in_sight_and_asked_again_brings_them_back_as_they_were() {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    assert!(!koema_comp.state.desktop_is_shown(&output));
    show_desktop(&mut koema_comp, &mut []);
    assert!(
        !koema_comp.state.desktop_is_shown(&output),
        "nothing to minimise, nothing to bring back"
    );

    let [mut a, mut b, mut c] = three(&mut koema_comp);
    // the middle one gets the keyboard, and so the front
    let wb = koema_comp.window(&b);
    koema_comp.click(210.0, 390.0);
    koema_comp.sync(&mut [&mut a, &mut b, &mut c]);
    let before = koema_comp.stacking();
    let places: Vec<_> = [&a, &b, &c].map(|app| koema_comp.geometry(app)).into();
    assert_eq!(before.last(), Some(&wb));

    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c]);
    assert!(koema_comp.stacking().is_empty(), "none in sight");
    assert_eq!(
        minimized(&koema_comp, &before.iter().collect::<Vec<_>>()),
        [true; 3]
    );
    assert_eq!(koema_comp.state.focused_window(), None);
    assert!(koema_comp.state.desktop_is_shown(&output));

    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koema_comp.stacking(), before, "the same order");
    assert_eq!(
        koema_comp.state.focused_window(),
        Some(wb),
        "the keyboard where it was"
    );
    assert_eq!(
        Vec::from([&a, &b, &c].map(|app| koema_comp.geometry(app))),
        places
    );
    assert!(!koema_comp.state.desktop_is_shown(&output));

    // and once more, from the start
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c]);
    assert!(koema_comp.stacking().is_empty());
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koema_comp.stacking(), before);
}

/// Closes the window of `app`.
fn close(koema_comp: &mut Headless, app: App) {
    app.toplevel.destroy();
    app.surface.destroy();
    let mut client = app.client;
    koema_comp.roundtrip(&mut client);
}

#[test]
fn a_window_closed_meanwhile_does_not_keep_the_others_from_coming_back() {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    let [a, mut b, mut c] = three(&mut koema_comp);
    let (wb, wc) = (koema_comp.window(&b), koema_comp.window(&c));
    show_desktop(&mut koema_comp, &mut [&mut b, &mut c]);

    close(&mut koema_comp, a);
    assert!(koema_comp.state.desktop_is_shown(&output));
    show_desktop(&mut koema_comp, &mut [&mut b, &mut c]);
    assert_eq!(koema_comp.stacking(), [wb, wc.clone()]);
    assert_eq!(
        koema_comp.state.focused_window(),
        Some(wc),
        "the keyboard where it was"
    );
}

#[test]
fn with_the_one_that_had_the_keyboard_closed_the_front_one_gets_it() {
    let mut koema_comp = Headless::new();
    let [mut a, mut b, c] = three(&mut koema_comp);
    let (wa, wb) = (koema_comp.window(&a), koema_comp.window(&b));
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b]);

    close(&mut koema_comp, c);
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b]);
    assert_eq!(koema_comp.stacking(), [wa, wb.clone()]);
    assert_eq!(koema_comp.state.focused_window(), Some(wb));
}

#[test]
fn the_only_one_closed_leaves_nothing_to_bring_back() {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    let [mut a, b, c] = three(&mut koema_comp);
    let wa = koema_comp.window(&a);
    // one the user had minimised is not of the memory
    koema_comp.state.minimize_window(&wa);
    close(&mut koema_comp, b);
    show_desktop(&mut koema_comp, &mut [&mut a]);
    assert!(koema_comp.state.desktop_is_shown(&output));

    close(&mut koema_comp, c);
    assert!(!koema_comp.state.desktop_is_shown(&output));
    show_desktop(&mut koema_comp, &mut [&mut a]);
    assert_eq!(minimized(&koema_comp, &[&wa]), [true]);
}

/// In Tiling the keyboard goes where it goes when one in sight closes: to the next of the layout, and to
/// the one before from the last, not to the one in front.
#[test]
fn in_tiling_the_next_of_the_layout_gets_the_keyboard_of_the_one_closed() {
    for at in 0..3 {
        let given = [false, true].map(|desktop| {
            let mut koema_comp = Headless::new();
            koema_comp.without_tiling_room();
            let mut apps = Vec::from(three(&mut koema_comp));
            let all = |koema_comp: &mut Headless, apps: &mut Vec<App>, name: &str| {
                command(koema_comp, &mut apps.iter_mut().collect::<Vec<_>>(), name);
                settle(koema_comp, &mut apps.iter_mut().collect::<Vec<_>>());
            };
            all(&mut koema_comp, &mut apps, "toggle-tiling");
            let places = workspace(&mut koema_comp)["places"].take();
            let order: Vec<u64> = (places.as_array().unwrap().iter())
                .map(|place| place[0].as_u64().unwrap())
                .collect();
            // the farthest from the one closed in front of the others
            let farthest = if at == 0 { 2 } else { 0 };
            for number in [order[farthest], order[at]] {
                let request = format!(r#"{{"command":"focus-window","window":{number}}}"#);
                assert!(answer(&mut koema_comp, &request).get("error").is_none());
            }
            let closed = (apps.iter())
                .position(|app| koema_comp.window(app).number() == order[at])
                .unwrap();
            if desktop {
                all(&mut koema_comp, &mut apps, "show-desktop");
            }
            close(&mut koema_comp, apps.remove(closed));
            if desktop {
                all(&mut koema_comp, &mut apps, "show-desktop");
            }
            let focused = koema_comp.state.focused_window().unwrap().number();
            order.iter().position(|number| *number == focused)
        });
        assert_eq!(given[0], Some(if at == 2 { 1 } else { at + 1 }), "in sight, {at}");
        assert_eq!(given[1], given[0], "the desktop shown, {at}");
    }
}

#[test]
fn one_closed_with_its_area_not_shown_does_not_keep_the_others_from_coming_back() {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    let [mut a, mut b, c] = three(&mut koema_comp);
    let (wa, wb) = (koema_comp.window(&a), koema_comp.window(&b));
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b]);
    command(&mut koema_comp, &mut [&mut a, &mut b], "new-workspace");
    close(&mut koema_comp, c);
    command(&mut koema_comp, &mut [&mut a, &mut b], "previous-workspace");

    assert!(koema_comp.state.desktop_is_shown(&output));
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b]);
    assert_eq!(koema_comp.stacking(), [wa, wb]);
}

#[test]
fn the_one_in_monoculo_closed_brings_the_others_back_out_of_it() {
    let mut koema_comp = Headless::new();
    koema_comp.without_tiling_room();
    let [mut a, mut b, c] = three(&mut koema_comp);
    let (wa, wb, wc) = (
        koema_comp.window(&a),
        koema_comp.window(&b),
        koema_comp.window(&c),
    );
    command(&mut koema_comp, &mut [&mut a, &mut b], "toggle-tiling");
    command(&mut koema_comp, &mut [&mut a, &mut b], "toggle-monocle");
    assert_eq!(workspace(&mut koema_comp)["monocle"], wc.number());
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b]);
    close(&mut koema_comp, c);
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b]);
    settle(&mut koema_comp, &mut [&mut a, &mut b]);
    assert!(workspace(&mut koema_comp)["monocle"].is_null());
    assert_eq!(koema_comp.stacking().len(), 2);
    assert!(!wa.behind_monocle() && !wb.behind_monocle());
}

/// The one a Pilha showed, with the keyboard: the one before it there takes its place and the keyboard,
/// or the one after it when the user had minimised or maximised that one; with none left to take it, the
/// maximised one gets the keyboard, and the Pilha keeps its place even when a floating one has it. The
/// same when a floating one had the keyboard and closed after it: the keyboard does not go to the one
/// the Pilha hides. All as when they close in sight.
#[test]
fn one_of_a_pilha_closed_leaves_its_place_to_another_of_it() {
    for first in [
        "",
        "minimised",
        "maximised",
        "under a floating one",
        "none left",
        "none left, a floating one stays",
    ] {
        let none_left = first.starts_with("none left");
        let by_hand = first == "minimised" || none_left;
        let given = [false, true].map(|desktop| {
            let mut koema_comp = Headless::new();
            koema_comp.without_tiling_room();
            let mut apps = Vec::from(three(&mut koema_comp));
            if first != "none left" {
                apps.push(koema_comp.open_app(300, 300));
            }
            fn all(apps: &mut [App]) -> Vec<&mut App> {
                apps.iter_mut().collect()
            }
            // the one shown first
            let pilha = |koema_comp: &mut Headless| {
                let places = workspace(koema_comp)["places"].take();
                let mut places = places.as_array().unwrap().iter().map(|place| {
                    let ids = place.as_array().unwrap().iter();
                    ids.map(|id| id.as_u64().unwrap()).collect::<Vec<_>>()
                });
                places.find(|place| place.len() > 1).unwrap_or_default()
            };
            command(&mut koema_comp, &mut all(&mut apps), "toggle-tiling");
            settle(&mut koema_comp, &mut all(&mut apps));
            for direction in ["stack-left", "stack-up", "stack-right", "stack-down"].repeat(2) {
                if pilha(&mut koema_comp).len() < 3 {
                    command(&mut koema_comp, &mut all(&mut apps), direction);
                    settle(&mut koema_comp, &mut all(&mut apps));
                }
            }
            let ids = pilha(&mut koema_comp);
            assert_eq!(ids.len(), 3);
            let windows: Vec<_> = apps.iter().map(|app| koema_comp.window(app)).collect();
            let of_pilha = |at: usize| windows.iter().find(|w| w.number() == ids[at]).unwrap().clone();
            // in the order of the Pilha, where the one shown was the last to join
            let [before, closed, after] = [1, 2, 0].map(of_pilha);
            for window in [&before, &after, &closed] {
                let request = format!(r#"{{"command":"focus-window","window":{}}}"#, window.number());
                assert!(answer(&mut koema_comp, &request).get("error").is_none());
                settle(&mut koema_comp, &mut all(&mut apps));
                if first == "maximised" && *window == before || none_left && *window == after {
                    command(&mut koema_comp, &mut all(&mut apps), "maximize-window");
                }
            }
            if by_hand {
                koema_comp.state.minimize_window(&before);
            }
            settle(&mut koema_comp, &mut all(&mut apps));
            assert_eq!(koema_comp.state.focused_window().as_ref(), Some(&closed));
            let mut closing = vec![&closed];
            if first.contains("a floating one") {
                let mut windows = windows.iter();
                let floating = windows.find(|w| ![&before, &closed, &after].contains(w)).unwrap();
                let request = format!(r#"{{"command":"focus-window","window":{}}}"#, floating.number());
                assert!(answer(&mut koema_comp, &request).get("error").is_none());
                command(&mut koema_comp, &mut all(&mut apps), "toggle-floating");
                settle(&mut koema_comp, &mut all(&mut apps));
                if !none_left {
                    closing.push(floating);
                }
            }
            let mut of: Vec<_> = windows.clone();
            assert_eq!(before.is_maximized(), first == "maximised");
            assert_eq!(after.is_maximized(), none_left);
            if desktop {
                show_desktop(&mut koema_comp, &mut all(&mut apps));
            }
            for window in closing {
                let at = of.iter().position(|w| w == window).unwrap();
                of.remove(at);
                close(&mut koema_comp, apps.remove(at));
            }
            if desktop {
                show_desktop(&mut koema_comp, &mut all(&mut apps));
            }
            settle(&mut koema_comp, &mut all(&mut apps));
            assert_eq!(koema_comp.state.is_minimized(&before), by_hand);
            let name = |number: u64| match number {
                n if n == before.number() => "before",
                n if n == after.number() => "after",
                _ => "other",
            };
            let focused = koema_comp.state.focused_window().map(|w| name(w.number()));
            (
                pilha(&mut koema_comp).into_iter().map(name).collect::<Vec<_>>(),
                focused,
            )
        });
        let expected = match first {
            "minimised" | "maximised" | "none left" => (vec!["after", "before"], Some("after")),
            "none left, a floating one stays" => (vec!["before", "after"], Some("other")),
            _ => (vec!["before", "after"], Some("before")),
        };
        assert_eq!(given[0], expected, "in sight, {first:?}");
        assert_eq!(given[1], given[0], "the desktop shown, {first:?}");
    }
}

#[test]
fn a_window_opened_meanwhile_is_minimised_and_is_the_one_brought_back() {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    let [mut a, mut b, mut c] = three(&mut koema_comp);
    let old = [&a, &b, &c].map(|app| koema_comp.window(app));
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c]);

    let mut new = koema_comp.open_app(200, 200);
    let wn = koema_comp.window(&new);
    assert!(!koema_comp.state.desktop_is_shown(&output));
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c, &mut new]);
    assert!(koema_comp.state.is_minimized(&wn));
    assert!(koema_comp.stacking().is_empty());

    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c, &mut new]);
    assert_eq!(koema_comp.stacking(), [wn], "only the ones of the last time");
    assert_eq!(minimized(&koema_comp, &old.iter().collect::<Vec<_>>()), [true; 3]);
}

#[test]
fn a_window_minimised_or_brought_back_by_hand_undoes_the_memory() {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    let [mut a, mut b, mut c] = three(&mut koema_comp);
    let [wa, wb, wc] = [&a, &b, &c].map(|app| koema_comp.window(app));
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c]);

    // brought back by hand: in sight, so the next one minimises it
    koema_comp.state.unminimize_window(&wa);
    koema_comp.sync(&mut [&mut a, &mut b, &mut c]);
    assert!(!koema_comp.state.desktop_is_shown(&output));
    // and minimised by hand again: nothing in sight, but not as it was left
    koema_comp.state.minimize_window(&wa);
    koema_comp.sync(&mut [&mut a, &mut b, &mut c]);
    assert!(!koema_comp.state.desktop_is_shown(&output));
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(
        minimized(&koema_comp, &[&wa, &wb, &wc]),
        [true; 3],
        "nothing comes back"
    );

    // another one minimised by hand after it
    koema_comp.state.unminimize_window(&wa);
    koema_comp.state.unminimize_window(&wb);
    koema_comp.sync(&mut [&mut a, &mut b, &mut c]);
    koema_comp.state.minimize_window(&wb);
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c]);
    assert!(koema_comp.state.desktop_is_shown(&output));
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(
        minimized(&koema_comp, &[&wa, &wb, &wc]),
        [false, true, true],
        "only the one it minimised"
    );
}

#[test]
fn another_area_shown_in_between_keeps_the_memory_and_a_window_sent_away_undoes_it() {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    let [mut a, mut b, mut c] = three(&mut koema_comp);
    let [wa, wb, wc] = [&a, &b, &c].map(|app| koema_comp.window(app));
    let before = koema_comp.stacking();
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c]);

    command(&mut koema_comp, &mut [&mut a, &mut b, &mut c], "new-workspace");
    assert!(
        !koema_comp.state.desktop_is_shown(&output),
        "the new one has nothing to bring back"
    );
    command(
        &mut koema_comp,
        &mut [&mut a, &mut b, &mut c],
        "previous-workspace",
    );
    assert!(koema_comp.state.desktop_is_shown(&output));
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koema_comp.stacking(), before);

    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c]);
    let request = format!(
        r#"{{"command":"send-window-to-next-workspace","window":{}}}"#,
        wc.number()
    );
    assert!(answer(&mut koema_comp, &request).get("error").is_none());
    assert!(!koema_comp.state.desktop_is_shown(&output));
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(minimized(&koema_comp, &[&wa, &wb]), [true, true]);
}

fn workspace(koema_comp: &mut Headless) -> Value {
    answer(koema_comp, r#"{"query":"workspaces"}"#)["ok"][0].take()
}

#[test]
fn in_tiling_the_windows_come_back_to_their_places_and_each_pilha_shows_the_one_it_showed() {
    let mut koema_comp = Headless::new();
    koema_comp.without_tiling_room();
    let [mut a, mut b, mut c] = three(&mut koema_comp);
    let mut d = koema_comp.open_app(300, 300);
    macro_rules! apps {
        () => {
            &mut [&mut a, &mut b, &mut c, &mut d]
        };
    }
    command(&mut koema_comp, apps!(), "toggle-tiling");
    settle(&mut koema_comp, apps!());
    // a Pilha beside other windows, showing the one that is not its first
    for direction in ["stack-left", "stack-up", "stack-right", "stack-down"] {
        command(&mut koema_comp, apps!(), direction);
        settle(&mut koema_comp, apps!());
        if workspace(&mut koema_comp)["places"].as_array().unwrap().len() < 4 {
            break;
        }
    }
    command(&mut koema_comp, apps!(), "stack-previous");
    settle(&mut koema_comp, apps!());
    let before = workspace(&mut koema_comp);
    let places = before["places"].as_array().unwrap();
    assert!(
        places.iter().any(|place| place.as_array().unwrap().len() == 2),
        "{before}"
    );
    let rectangles = [&a, &b, &c, &d].map(|app| koema_comp.geometry(app));
    let (stacking, focus) = (koema_comp.stacking(), koema_comp.state.focused_window());

    show_desktop(&mut koema_comp, apps!());
    assert!(
        koema_comp.stacking().is_empty(),
        "no window of a Pilha shown in place of another"
    );
    show_desktop(&mut koema_comp, apps!());
    settle(&mut koema_comp, apps!());
    assert_eq!(workspace(&mut koema_comp), before);
    assert_eq!([&a, &b, &c, &d].map(|app| koema_comp.geometry(app)), rectangles);
    assert_eq!(koema_comp.state.focused_window(), focus);
    let mut now = koema_comp.stacking();
    let mut then = stacking;
    now.sort_by_key(|w| w.number());
    then.sort_by_key(|w| w.number());
    assert_eq!(now, then, "the same windows in the space");

    // and in monóculo
    command(&mut koema_comp, apps!(), "toggle-monocle");
    settle(&mut koema_comp, apps!());
    let before = workspace(&mut koema_comp);
    assert!(!before["monocle"].is_null());
    let rectangles = [&a, &b, &c, &d].map(|app| koema_comp.geometry(app));
    show_desktop(&mut koema_comp, apps!());
    assert!(koema_comp.stacking().is_empty());
    show_desktop(&mut koema_comp, apps!());
    settle(&mut koema_comp, apps!());
    assert_eq!(workspace(&mut koema_comp), before);
    assert_eq!([&a, &b, &c, &d].map(|app| koema_comp.geometry(app)), rectangles);
}

#[test]
fn each_monitor_has_its_own_and_the_koema_shell_asks_for_one_and_is_told() {
    let mut koema_comp = Headless::new();
    let first = koema_comp.output.clone();
    let second = koema_comp.add_output(OUTPUT_SIZE);
    let (mut old, _) = koema_comp.connect_shell_at(9);
    let old_outputs = [old.bind_output(0), old.bind_output(1)];
    let mut shell = koema_comp.connect_shell();
    let koema_shell: KoemaShellV1 = shell.bind(10);
    let outputs = [shell.bind_output(0), shell.bind_output(1)];
    let origin = koema_comp.state.space.output_geometry(&second).unwrap().loc;
    let mut there = koema_comp.open_app(300, 200);
    koema_comp.place(&there, origin.x + 100, origin.y + 100);
    let mut here = koema_comp.open_app(300, 200);
    koema_comp.place(&here, 100, 100);
    let (wh, wt) = (koema_comp.window(&here), koema_comp.window(&there));
    koema_comp.roundtrip(&mut shell);
    let told = |shell: &mut TestClient| std::mem::take(&mut shell.events.desktops_shown);
    let mut first_told = told(&mut shell);
    first_told.sort_by_key(|(output, _)| *output != outputs[0]);
    assert_eq!(
        first_told,
        [(outputs[0].clone(), 0), (outputs[1].clone(), 0)],
        "once each is bound"
    );

    koema_shell.show_desktop(&outputs[1]);
    koema_comp.roundtrip(&mut shell);
    koema_comp.sync(&mut [&mut here, &mut there]);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(
        minimized(&koema_comp, &[&wh, &wt]),
        [false, true],
        "only that monitor's"
    );
    assert!(koema_comp.state.desktop_is_shown(&second) && !koema_comp.state.desktop_is_shown(&first));
    assert_eq!(told(&mut shell), [(outputs[1].clone(), 1)]);

    koema_shell.show_desktop(&outputs[1]);
    koema_comp.roundtrip(&mut shell);
    koema_comp.sync(&mut [&mut here, &mut there]);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(minimized(&koema_comp, &[&wh, &wt]), [false, false]);
    assert_eq!(told(&mut shell), [(outputs[1].clone(), 0)]);

    koema_comp.roundtrip(&mut old);
    assert!(
        old.events.desktops_shown.is_empty(),
        "an older Koema Shell is not told"
    );
    drop(old_outputs);
}

#[test]
fn locked_nothing_is_minimised() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    let koema_shell: KoemaShellV1 = shell.bind(10);
    let output = shell.bind_output(0);
    let mut app = koema_comp.open_app(300, 200);
    let window = koema_comp.window(&app);
    koema_comp.roundtrip(&mut shell);
    let _lock = koema_comp.lock_session();

    koema_shell.show_desktop(&output);
    koema_comp.roundtrip(&mut shell);
    koema_comp.sync(&mut [&mut app]);
    assert!(!koema_comp.state.is_minimized(&window));
    let reply = answer(&mut koema_comp, r#"{"command":"show-desktop"}"#);
    assert_eq!(reply["error"], koema_comp::query::LOCKED);
    assert!(!koema_comp.state.is_minimized(&window));
}

#[test]
fn the_command_takes_neither_a_window_nor_an_area() {
    let mut koema_comp = Headless::new();
    let reply = answer(&mut koema_comp, r#"{"command":"show-desktop","workspace":1}"#);
    assert_eq!(reply["error"], "show-desktop does not take \"workspace\"");
}

/// With two monitors, the shortcut and the command act on the monitor of the
/// active window and, with none, as after the desktop is shown, on the pointer's: each monitor
/// shows and gives back its own, wherever the pointer went in between.
#[test]
fn asked_again_with_the_pointer_on_another_monitor_it_acts_on_that_one() {
    let mut koema_comp = Headless::new();
    let first = koema_comp.output.clone();
    let second = koema_comp.add_output(OUTPUT_SIZE);
    let origin = koema_comp.state.space.output_geometry(&second).unwrap().loc;
    let mut there = koema_comp.open_app(300, 200);
    koema_comp.place(&there, origin.x + 100, origin.y + 100);
    let mut here = koema_comp.open_app(300, 200);
    koema_comp.place(&here, 100, 100);
    let (wh, wt) = (koema_comp.window(&here), koema_comp.window(&there));
    koema_comp.motion(200.0, 150.0);
    let shown = |k: &Headless| {
        (
            k.state.desktop_is_shown(&first),
            k.state.desktop_is_shown(&second),
        )
    };

    show_desktop(&mut koema_comp, &mut [&mut here, &mut there]);
    assert_eq!(
        minimized(&koema_comp, &[&wh, &wt]),
        [true, false],
        "the active window's monitor"
    );
    assert_eq!(koema_comp.state.focused_window(), None);

    // no window is active now: the pointer says which monitor
    koema_comp.motion(f64::from(origin.x) + 50.0, 50.0);
    show_desktop(&mut koema_comp, &mut [&mut here, &mut there]);
    assert_eq!(
        minimized(&koema_comp, &[&wh, &wt]),
        [true, true],
        "the other shows its own"
    );
    assert_eq!(shown(&koema_comp), (true, true));

    show_desktop(&mut koema_comp, &mut [&mut here, &mut there]);
    assert_eq!(
        minimized(&koema_comp, &[&wh, &wt]),
        [true, false],
        "and gives its own back"
    );
    assert_eq!(shown(&koema_comp), (true, false), "the first one's is kept");

    // a window is active again, on the second monitor: the pointer no longer says
    koema_comp.motion(200.0, 150.0);
    show_desktop(&mut koema_comp, &mut [&mut here, &mut there]);
    assert_eq!(minimized(&koema_comp, &[&wh, &wt]), [true, true]);
    show_desktop(&mut koema_comp, &mut [&mut here, &mut there]);
    assert_eq!(
        minimized(&koema_comp, &[&wh, &wt]),
        [false, true],
        "the first gives back, by the pointer"
    );
}

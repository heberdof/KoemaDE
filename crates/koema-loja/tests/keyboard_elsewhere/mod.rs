//! A request that ends gives the keyboard back to the page only if the person has not taken it elsewhere.

use koema_painel::layout::MARGIN;
use smithay::backend::input::ButtonState;

use super::*;

/// The left button, as evdev names it.
const BTN_LEFT: u32 = 0x110;

pub const SEARCH: &str = "search box Buscar aplicativos";
const SIDEBAR: &str = "list item Configurações";

/// An app without «Abrir»: «Instalar» or «Remover» is the first button of its page.
fn open_the_app(name: &str) -> (KoemaComp, Loja, World) {
    let (mut koema_comp, mut loja, world) = open(name, &Setup::default());
    flatpak::open_card(&mut koema_comp, &mut loja, &world, "compilador", "Compilador Fácil");
    (koema_comp, loja, world)
}

/// What has the keyboard.
pub fn focused(screen: &seen::Screen) -> String {
    let all: Vec<_> = screen.nodes().iter().filter(|node| node.focused).map(|node| format!("{} {}", node.role, node.name)).collect();
    all.join(", ")
}

/// Presses the button `name` and waits until PackageKit works.
fn start(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, name: &str) {
    flatpak::press(koema_comp, loja, world, name);
    if name == "Remover" {
        koema_comp.until(loja, &world.seen, "the question", |s| s.find("button", "Cancelar").is_some_and(|b| b.focused));
        flatpak::press(koema_comp, loja, world, "Remover");
    }
    let packagekit = world.packagekit.as_ref().unwrap();
    koema_comp.run_until(loja, "it runs", |_| packagekit.updating());
    koema_comp.wait(loja, Duration::from_millis(400));
}

/// `after` milliseconds from now the person goes to the search, or through it to the sidebar, in one go: the keys
/// reach the Loja together, while it may still be making the page again. What has the keyboard once all is quiet.
pub fn leave_the_page(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, after: u64, to: &str) -> String {
    let from = Instant::now();
    while from.elapsed() < Duration::from_millis(after) {
        koema_comp.wait(loja, Duration::from_millis(1));
    }
    let chords: &[[u32; 2]] = if to == SEARCH { &[[CTRL, F]] } else { &[[CTRL, F], [SHIFT, TAB]] };
    for [held, key] in chords {
        for (code, state) in [(held, KeyState::Pressed), (key, KeyState::Pressed), (key, KeyState::Released), (held, KeyState::Released)] {
            let time = koema_comp.time();
            koema_comp.state.key(Keycode::new(code + 8), state, time);
        }
    }
    koema_comp.wait(loja, Duration::from_millis(700));
    focused(&koema_comp.read(loja, &world.seen))
}

/// The page changes twice, a few milliseconds apart (the buttons, then all of it), and the person may leave it
/// at any moment of that.
#[test]
fn an_install_or_a_removal_that_ends_leaves_the_keyboard_where_the_person_took_it() {
    let (mut koema_comp, mut loja, world) = open_the_app("teclado-longe");
    let mut found = Vec::new();
    let mut want = Vec::new();
    for after in [0, 8, 16, 24, 32, 40, 48] {
        for (name, to) in [("Instalar", SEARCH), ("Remover", SIDEBAR)] {
            start(&mut koema_comp, &mut loja, &world, name);
            world.packagekit.as_ref().unwrap().finish();
            found.push((name, after, leave_the_page(&mut koema_comp, &mut loja, &world, after, to)));
            want.push((name, after, to.to_owned()));
        }
    }
    assert_eq!(found, want);
}

#[test]
fn a_cancelled_install_leaves_the_keyboard_where_the_person_took_it() {
    let (mut koema_comp, mut loja, world) = open_the_app("teclado-cancelado");
    let packagekit = world.packagekit.as_ref().unwrap();
    let mut found = Vec::new();
    let mut want = Vec::new();
    for after in [0, 8, 16, 24, 32, 40, 48] {
        for to in [SEARCH, SIDEBAR] {
            start(&mut koema_comp, &mut loja, &world, "Instalar");
            flatpak::focus(&mut koema_comp, &mut loja, &world, "button", "Cancelar");
            let cancels = || packagekit.asked().iter().filter(|call| call.method == "Cancel").count();
            let before = cancels();
            for state in [KeyState::Pressed, KeyState::Released] {
                let time = koema_comp.time();
                koema_comp.state.key(Keycode::new(ENTER + 8), state, time);
            }
            koema_comp.run_until(&mut loja, "the cancelling", |_| cancels() > before);
            found.push((after, leave_the_page(&mut koema_comp, &mut loja, &world, after, to)));
            want.push((after, to.to_owned()));
        }
    }
    assert_eq!(found, want);
}

/// The line of a request that begins takes the place of the button and changes at once from waiting to running. Who
/// goes to the search between the two stays there. The mouse, which clicks when it is let go, and Ctrl+F reach the
/// Loja together: Enter would not do, since a button waits a moment before it takes it for a click.
#[test]
fn a_request_that_begins_leaves_the_keyboard_to_who_goes_to_the_search_at_that_moment() {
    let (mut koema_comp, mut loja, world) = open_the_app("teclado-comeco");
    let packagekit = world.packagekit.as_ref().unwrap();
    flatpak::focus(&mut koema_comp, &mut loja, &world, "button", "Instalar");
    let page = koema_comp.read(&mut loja, &world.seen);
    let (x, y, width, height) = world.seen.extents(page.find("button", "Instalar").unwrap());
    let window = koema_comp.state.space.elements().next().unwrap();
    let corner = koema_comp.state.space.element_location(window).unwrap();
    // the extents leave out the margin of the page
    let at = (f64::from(corner.x + MARGIN + x + width / 2), f64::from(corner.y + MARGIN + y + height / 2));
    let time = koema_comp.time();
    koema_comp.state.pointer_motion(at.into(), time);
    koema_comp.wait(&mut loja, Duration::from_millis(100));
    let time = koema_comp.time();
    koema_comp.state.pointer_button(BTN_LEFT, ButtonState::Pressed, time);
    koema_comp.wait(&mut loja, Duration::from_millis(50));
    let time = koema_comp.time();
    koema_comp.state.key(Keycode::new(CTRL + 8), KeyState::Pressed, time);
    koema_comp.wait(&mut loja, Duration::from_millis(50));
    // no wait from here on: the F is there when the click makes the request
    let time = koema_comp.time();
    koema_comp.state.pointer_button(BTN_LEFT, ButtonState::Released, time);
    for (code, state) in [(F, KeyState::Pressed), (F, KeyState::Released), (CTRL, KeyState::Released)] {
        let time = koema_comp.time();
        koema_comp.state.key(Keycode::new(code + 8), state, time);
    }
    koema_comp.run_until(&mut loja, "it runs (the click may have missed «Instalar»)", |_| packagekit.updating());
    koema_comp.wait(&mut loja, Duration::from_millis(700));
    assert_eq!(focused(&koema_comp.read(&mut loja, &world.seen)), SEARCH);
}

/// Whoever stays on the page has the keyboard on it at the end, beside the buttons and on none of them.
#[test]
fn a_request_that_ends_gives_the_keyboard_to_the_page_of_who_waited_there() {
    let (mut koema_comp, mut loja, world) = open_the_app("teclado-perto");
    for (name, then) in [("Instalar", "Remover"), ("Remover", "Instalar")] {
        start(&mut koema_comp, &mut loja, &world, name);
        world.packagekit.as_ref().unwrap().finish();
        koema_comp.until(&mut loja, &world.seen, "the end", |s| s.find("button", then).is_some());
        koema_comp.wait(&mut loja, Duration::from_millis(700));
        assert_eq!(focused(&koema_comp.read(&mut loja, &world.seen)), "group Compilador Fácil");
        // the first button is a step away, where whoever left must not be
        koema_comp.type_key(&mut loja, TAB);
        assert_eq!(focused(&koema_comp.read(&mut loja, &world.seen)), format!("button {then}"));
    }
}

/// The end is said, once, to whoever is elsewhere too.
#[test]
fn the_end_is_said_to_who_went_elsewhere() {
    let (mut koema_comp, mut loja, world) = open_the_app("teclado-longe-dito");
    let said = world.seen.announcements();
    for (name, words) in [("Instalar", "Compilador Fácil. Instalado."), ("Remover", "Compilador Fácil. Removido.")] {
        start(&mut koema_comp, &mut loja, &world, name);
        world.packagekit.as_ref().unwrap().finish();
        assert_eq!(leave_the_page(&mut koema_comp, &mut loja, &world, 0, SEARCH), SEARCH);
        koema_comp.wait(&mut loja, Duration::from_millis(1500));
        assert_eq!(said.take(), [words]);
        assert_eq!(focused(&koema_comp.read(&mut loja, &world.seen)), SEARCH);
    }
    // a request that was cancelled, too
    start(&mut koema_comp, &mut loja, &world, "Instalar");
    said.take();
    flatpak::press(&mut koema_comp, &mut loja, &world, "Cancelar");
    assert_eq!(leave_the_page(&mut koema_comp, &mut loja, &world, 0, SEARCH), SEARCH);
    koema_comp.wait(&mut loja, Duration::from_millis(1500));
    assert_eq!(said.take(), ["Compilador Fácil. Foi cancelado. Nada ficou pela metade."]);
    assert_eq!(focused(&koema_comp.read(&mut loja, &world.seen)), SEARCH);
}

/// What has the keyboard once all is quiet after `end`, for whoever waits on the page (`away` false) or in another
/// window, and comes back after it.
pub fn after_waiting(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, away: bool, end: &mut dyn FnMut(&mut KoemaComp, &mut Loja)) -> String {
    let keyboard = koema_comp.state.seat.get_keyboard().unwrap();
    let window = keyboard.current_focus();
    assert!(window.is_some());
    if away {
        keyboard.set_focus(&mut koema_comp.state, None, smithay::utils::SERIAL_COUNTER.next_serial());
        koema_comp.wait(loja, Duration::from_millis(400));
        assert!(keyboard.current_focus().is_none(), "the window has the keyboard still");
    }
    end(koema_comp, loja);
    koema_comp.wait(loja, Duration::from_millis(1000));
    if away {
        keyboard.set_focus(&mut koema_comp.state, window, smithay::utils::SERIAL_COUNTER.next_serial());
        koema_comp.wait(loja, Duration::from_millis(500));
    }
    focused(&koema_comp.read(loja, &world.seen))
}

/// The first half of `found` is of whoever stayed, the second of whoever was away: what, where and what had the keyboard.
fn compare(found: &[(&str, bool, String, String)]) {
    let (near, away) = found.split_at(found.len() / 2);
    let places = |found: &[(&str, bool, String, String)]| found.iter().map(|(what, _, _, after)| format!("{what}: {after}")).collect::<Vec<_>>();
    assert_eq!(places(away), places(near), "{found:#?}");
}

/// Whoever waits for the end in another window finds the keyboard where it is for whoever waited on the page.
#[test]
fn an_end_that_comes_while_another_window_is_in_use_leaves_the_keyboard_on_the_fila_and_on_configuracoes() {
    let mut found = Vec::new();
    for away in [false, true] {
        // the page of the Fila, the keyboard on Cancelar
        let (mut koema_comp, mut loja, world) = open_the_app(&format!("janela-fila-{away}"));
        start(&mut koema_comp, &mut loja, &world, "Instalar");
        koema_comp.chord(&mut loja, &[CTRL, F]);
        koema_comp.chord(&mut loja, &[SHIFT, TAB]);
        if !koema_comp.read(&mut loja, &world.seen).all("list item").iter().any(|row| row.focused && row.name.starts_with("Fila")) {
            koema_comp.type_key(&mut loja, UP);
        }
        koema_comp.type_key(&mut loja, ENTER);
        koema_comp.wait(&mut loja, Duration::from_millis(700));
        flatpak::focus(&mut koema_comp, &mut loja, &world, "button", "Cancelar");
        let before = focused(&koema_comp.read(&mut loja, &world.seen));
        let after = after_waiting(&mut koema_comp, &mut loja, &world, away, &mut |koema_comp, loja| {
            world.packagekit.as_ref().unwrap().finish();
            koema_comp.until(loja, &world.seen, "the end", |s| s.find("button", "Cancelar").is_none());
        });
        found.push(("Fila", away, before, after));
        drop((koema_comp, loja, world));

        // the Flatpak turned on in Configurações
        let (mut koema_comp, mut loja, world) = open(&format!("janela-flatpak-{away}"), &flatpak::turning_on(false, flatpak_world::Hub::Absent));
        flatpak::switch_on(&mut koema_comp, &mut loja, &world);
        flatpak::press(&mut koema_comp, &mut loja, &world, "Ligar o Flatpak");
        let packagekit = world.packagekit.as_ref().unwrap();
        koema_comp.run_until(&mut loja, "the package is installed", |_| packagekit.updating());
        koema_comp.wait(&mut loja, Duration::from_millis(700));
        let before = focused(&koema_comp.read(&mut loja, &world.seen));
        let flat = world.flat.join("installation");
        flatpak_world::write(&world.flat, "state.json", &flatpak_world::state_json(&flat, true, flatpak_world::Hub::Absent, &[]));
        flatpak_world::write(&world.flat, "state-after-add.json", &flatpak_world::state_json(&flat, true, flatpak_world::Hub::Real, &[]));
        let after = after_waiting(&mut koema_comp, &mut loja, &world, away, &mut |koema_comp, loja| {
            packagekit.finish();
            koema_comp.until(loja, &world.seen, "on", |s| s.find("switch", "Flatpak").is_some_and(|switch| switch.chosen));
        });
        found.push(("Flatpak", away, before, after));
    }
    compare(&found);
}

/// The same on the page of an app, with the installation and with the removal.
#[test]
fn an_end_that_comes_while_another_window_is_in_use_leaves_the_keyboard_on_the_page_of_the_app() {
    let mut found = Vec::new();
    for away in [false, true] {
        let (mut koema_comp, mut loja, world) = open_the_app(&format!("janela-{away}"));
        for (name, then) in [("Instalar", "Remover"), ("Remover", "Instalar")] {
            start(&mut koema_comp, &mut loja, &world, name);
            let before = focused(&koema_comp.read(&mut loja, &world.seen));
            let after = after_waiting(&mut koema_comp, &mut loja, &world, away, &mut |koema_comp, loja| {
                world.packagekit.as_ref().unwrap().finish();
                koema_comp.until(loja, &world.seen, "the end", |s| s.find("button", then).is_some());
            });
            found.push((name, away, before, after));
        }
    }
    compare(&found);
}

//! "Koema Comp sem tela": the list of open windows and their control through
//! `wlr-foreign-toplevel-management`, as a Barra de Tarefas uses it.

mod common;

use std::time::Duration;

use koema_comp::{
    animation::{Clock, monotonic_now},
    window::WindowElement,
};
use smithay::{backend::input::KeyState, input::keyboard::Keycode};
use wayland_client::protocol::{wl_compositor, wl_seat::WlSeat, wl_surface::WlSurface};
use wayland_protocols::xdg::{
    dialog::v1::client::xdg_wm_dialog_v1::XdgWmDialogV1,
    shell::client::{xdg_toplevel, xdg_wm_base::XdgWmBase},
};
use wayland_protocols_wlr::{
    foreign_toplevel::v1::client::zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1,
    layer_shell::v1::client::{zwlr_layer_shell_v1::Layer, zwlr_layer_surface_v1::KeyboardInteractivity},
};

use common::{foreign_toplevel::State, x11::XHeadless, *};

const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
const KEY_D: Keycode = Keycode::new(32 + 8);
const NEW_WORKSPACE: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_D];

/// Opens a 400x300 window titled `title` from the app `app_id`.
fn open_titled(koema_comp: &mut Headless, title: &str, app_id: &str) -> App {
    koema_comp.open_app_with(400, 300, |_, toplevel| {
        toplevel.set_title(title.into());
        toplevel.set_app_id(app_id.into());
    })
}

fn has_focus(app: &App) -> bool {
    app.client.events.keyboard_focus.as_ref() == Some(&app.surface)
}

const LISTS: [&str; 2] = ["zwlr_foreign_toplevel_manager_v1", "ext_workspace_manager_v1"];

#[test]
fn only_the_koema_shell_sees_the_window_and_area_lists_unless_opened_to_all_apps() {
    let mut koema_comp = Headless::new();
    let shell = koema_comp.connect_shell();
    let app = koema_comp.connect();
    for list in LISTS {
        assert!(shell.global_names().contains(&list), "{list}");
        assert!(!app.global_names().contains(&list), "{list}");
    }

    // `--lists-for-all-apps`
    let mut koema_comp = Headless::new();
    koema_comp
        .state
        .lists_for_all_apps
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let app = koema_comp.connect();
    for list in LISTS {
        assert!(app.global_names().contains(&list), "{list}");
    }
}

#[test]
fn a_window_open_before_the_list_is_bound_is_listed_with_its_title_app_and_monitor() {
    let mut koema_comp = Headless::new();
    let _app = open_titled(&mut koema_comp, "Notas", "org.koema.Notas");

    let mut list = koema_comp.connect_toplevel_list();
    // bound after the window was announced, as a client may
    let output = list.bind_output(0);
    koema_comp.roundtrip(&mut list);

    let notas = list.toplevel("Notas");
    assert_eq!(notas.app_id, "org.koema.Notas");
    assert_eq!(notas.outputs, [output]);
    assert!(notas.is(State::Activated));
}

#[test]
fn windows_are_listed_in_the_order_they_opened_and_a_closed_one_leaves_the_list() {
    let mut koema_comp = Headless::new();
    let mut list = koema_comp.connect_toplevel_list();
    let _first = open_titled(&mut koema_comp, "Primeira", "a");
    let mut second = open_titled(&mut koema_comp, "Segunda", "b");
    let _third = open_titled(&mut koema_comp, "Terceira", "c");
    koema_comp.roundtrip(&mut list);
    assert_eq!(list.listed_titles(), ["Primeira", "Segunda", "Terceira"]);

    second.toplevel.destroy();
    koema_comp.sync(&mut [&mut second]);
    koema_comp.roundtrip(&mut list);
    assert_eq!(list.listed_titles(), ["Primeira", "Terceira"]);
    assert!(list.events.toplevels[1].closed);
}

#[test]
fn a_new_title_or_app_id_reaches_the_list_in_one_batch() {
    let mut koema_comp = Headless::new();
    let mut list = koema_comp.connect_toplevel_list();
    let mut app = open_titled(&mut koema_comp, "Antes", "a");
    koema_comp.roundtrip(&mut list);
    let dones = list.toplevel("Antes").dones;

    app.toplevel.set_title("Depois".into());
    app.toplevel.set_app_id("b".into());
    app.surface.commit();
    koema_comp.sync(&mut [&mut app]);
    koema_comp.roundtrip(&mut list);

    let window = list.toplevel("Depois");
    assert_eq!(window.app_id, "b");
    assert_eq!(window.dones, dones + 1);
}

#[test]
fn the_list_follows_the_active_window() {
    let mut koema_comp = Headless::new();
    let mut list = koema_comp.connect_toplevel_list();
    let _first = open_titled(&mut koema_comp, "Primeira", "a");
    let second = open_titled(&mut koema_comp, "Segunda", "b");
    koema_comp.roundtrip(&mut list);
    assert!(!list.toplevel("Primeira").is(State::Activated));
    assert!(list.toplevel("Segunda").is(State::Activated));

    // the focus goes back to the first one
    let window = koema_comp.window(&second);
    koema_comp.state.minimize_window(&window);
    koema_comp.roundtrip(&mut list);
    assert!(list.toplevel("Primeira").is(State::Activated));
    assert!(!list.toplevel("Segunda").is(State::Activated));
}

#[test]
fn maximised_minimised_and_tela_cheia_reach_the_list_and_so_does_their_end() {
    let mut koema_comp = Headless::new();
    let mut list = koema_comp.connect_toplevel_list();
    list.bind_output(0);
    let mut app = open_titled(&mut koema_comp, "Notas", "a");
    let window = koema_comp.window(&app);
    koema_comp.roundtrip(&mut list);
    let output = list.toplevel("Notas").outputs.clone();

    app.toplevel.set_maximized();
    koema_comp.sync(&mut [&mut app]);
    koema_comp.roundtrip(&mut list);
    assert!(list.toplevel("Notas").is(State::Maximized));
    app.toplevel.unset_maximized();
    koema_comp.sync(&mut [&mut app]);
    koema_comp.roundtrip(&mut list);
    assert!(!list.toplevel("Notas").is(State::Maximized));

    app.toplevel.set_fullscreen(None);
    koema_comp.sync(&mut [&mut app]);
    koema_comp.roundtrip(&mut list);
    assert!(list.toplevel("Notas").is(State::Fullscreen));
    app.toplevel.unset_fullscreen();
    koema_comp.sync(&mut [&mut app]);
    koema_comp.roundtrip(&mut list);
    assert!(!list.toplevel("Notas").is(State::Fullscreen));

    koema_comp.state.minimize_window(&window);
    koema_comp.roundtrip(&mut list);
    let notas = list.toplevel("Notas");
    assert!(notas.is(State::Minimized));
    assert!(!notas.is(State::Activated));
    assert_eq!(notas.outputs, output, "a minimised window keeps its monitor");
    koema_comp.state.unminimize_window(&window);
    koema_comp.roundtrip(&mut list);
    assert!(!list.toplevel("Notas").is(State::Minimized));
}

#[test]
fn a_window_on_a_hidden_area_stays_listed_on_its_monitor() {
    let mut koema_comp = Headless::new();
    let mut list = koema_comp.connect_toplevel_list();
    list.bind_output(0);
    let _app = open_titled(&mut koema_comp, "Notas", "a");
    koema_comp.roundtrip(&mut list);
    let output = list.toplevel("Notas").outputs.clone();

    koema_comp.chord(&NEW_WORKSPACE);
    koema_comp.roundtrip(&mut list);
    let notas = list.toplevel("Notas");
    assert_eq!(notas.outputs, output);
    assert!(!notas.is(State::Activated));
}

#[test]
fn a_window_moved_to_another_monitor_is_listed_on_that_one() {
    let mut koema_comp = Headless::new();
    koema_comp.add_output(OUTPUT_SIZE);
    let mut list = koema_comp.connect_toplevel_list();
    let (left, right) = (list.bind_output(0), list.bind_output(1));
    let app = open_titled(&mut koema_comp, "Notas", "a");
    koema_comp.place(&app, 100, 100);
    koema_comp.roundtrip(&mut list);
    assert_eq!(list.toplevel("Notas").outputs, [left]);

    koema_comp.place(&app, OUTPUT_SIZE.0 + 100, 100);
    koema_comp.roundtrip(&mut list);
    assert_eq!(list.toplevel("Notas").outputs, [right]);
}

#[test]
fn closing_maximising_and_minimising_from_the_list_work_and_can_be_undone() {
    let mut koema_comp = Headless::new();
    let mut list = koema_comp.connect_toplevel_list();
    let mut app = open_titled(&mut koema_comp, "Notas", "a");
    let window = koema_comp.window(&app);
    koema_comp.roundtrip(&mut list);
    let handle = list.toplevel("Notas").handle.clone();

    handle.set_maximized();
    koema_comp.roundtrip(&mut list);
    koema_comp.sync(&mut [&mut app]);
    assert!(
        app.client
            .events
            .toplevel_states
            .contains(&(xdg_toplevel::State::Maximized as u32))
    );
    handle.unset_maximized();
    koema_comp.roundtrip(&mut list);
    koema_comp.sync(&mut [&mut app]);
    assert!(
        !app.client
            .events
            .toplevel_states
            .contains(&(xdg_toplevel::State::Maximized as u32))
    );

    handle.set_minimized();
    koema_comp.roundtrip(&mut list);
    assert!(koema_comp.state.is_minimized(&window));
    handle.unset_minimized();
    koema_comp.roundtrip(&mut list);
    assert!(!koema_comp.state.is_minimized(&window));
    assert!(koema_comp.stacking().contains(&window));

    handle.close();
    koema_comp.roundtrip(&mut list);
    koema_comp.sync(&mut [&mut app]);
    assert!(app.client.events.close_requested);
}

/// A window of the app of `parent`, 200x100, titled "Pergunta": its child, `modal` or not.
struct Child {
    toplevel: xdg_toplevel::XdgToplevel,
    surface: WlSurface,
    window: WindowElement,
}

fn open_child(koema_comp: &mut Headless, parent: &mut App, modal: bool) -> Child {
    open_child_after(koema_comp, parent, modal, |_| {})
}

/// As `open_child`, with what happens once the window is made and before its first picture.
fn open_child_after(
    koema_comp: &mut Headless,
    parent: &mut App,
    modal: bool,
    meanwhile: impl FnOnce(&mut Headless),
) -> Child {
    open_another(koema_comp, parent, true, modal, meanwhile)
}

/// As `open_child_after`; not `declared`, it names no parent.
fn open_another(
    koema_comp: &mut Headless,
    parent: &mut App,
    declared: bool,
    modal: bool,
    meanwhile: impl FnOnce(&mut Headless),
) -> Child {
    let c = &parent.client;
    let compositor: wl_compositor::WlCompositor = c.bind(6);
    let wm_base: XdgWmBase = c.bind(6);
    let surface = compositor.create_surface(&c.qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &c.qh, ());
    let toplevel = xdg_surface.get_toplevel(&c.qh, ());
    toplevel.set_title("Pergunta".into());
    toplevel.set_parent(declared.then_some(&parent.toplevel));
    if modal {
        let manager: XdgWmDialogV1 = c.bind(1);
        manager.get_xdg_dialog(&toplevel, &c.qh, ()).set_modal();
    }
    let before = koema_comp.stacking();
    surface.commit();
    koema_comp.roundtrip(&mut parent.client);
    let window = koema_comp
        .stacking()
        .into_iter()
        .find(|w| !before.contains(w))
        .unwrap();
    meanwhile(koema_comp);
    xdg_surface.ack_configure(*parent.client.events.xdg_configures.last().unwrap());
    let buffer = parent.client.shm_buffer(&parent.shm, 200, 100);
    surface.attach(Some(&buffer), 0, 0);
    surface.commit();
    koema_comp.roundtrip(&mut parent.client);
    Child {
        toplevel,
        surface,
        window,
    }
}

#[test]
fn a_child_is_told_with_its_parent_until_the_parent_closes() {
    let mut koema_comp = Headless::new();
    let mut early = koema_comp.connect_toplevel_list();
    let mut app = open_titled(&mut koema_comp, "Notas", "a");
    let child = open_child(&mut koema_comp, &mut app, false);
    // and to a list bound later
    let mut late = koema_comp.connect_toplevel_list();
    for list in [&mut early, &mut late] {
        koema_comp.roundtrip(list);
        assert_eq!(list.toplevel("Notas").parent, None);
        let parent = list.toplevel("Notas").handle.clone();
        assert_eq!(list.toplevel("Pergunta").parent, Some(parent));
    }
    // a list of the version before the event goes on as it was
    let mut old = koema_comp.connect_shell();
    let _: ZwlrForeignToplevelManagerV1 = old.bind(2);
    koema_comp.roundtrip(&mut old);
    assert_eq!(old.listed_titles(), ["Notas", "Pergunta"]);
    assert_eq!(old.toplevel("Pergunta").parent, None);

    child.toplevel.set_parent(None);
    koema_comp.roundtrip(&mut app.client);
    koema_comp.roundtrip(&mut early);
    assert_eq!(early.toplevel("Pergunta").parent, None);
    child.toplevel.set_parent(Some(&app.toplevel));
    koema_comp.roundtrip(&mut app.client);
    koema_comp.roundtrip(&mut early);
    assert!(early.toplevel("Pergunta").parent.is_some());
    app.toplevel.destroy();
    app.xdg_surface.destroy();
    app.surface.destroy();
    koema_comp.roundtrip(&mut app.client);
    koema_comp.roundtrip(&mut early);
    assert_eq!(early.listed_titles(), ["Pergunta"]);
    assert_eq!(early.toplevel("Pergunta").parent, None);
}

/// The user at a window of another program, over that of `app`, which has the child `modal` or not, and
/// the Barra de Tarefas with its list.
struct Closing {
    koema_comp: Headless,
    list: TestClient,
    app: App,
    child: Child,
    other: App,
}

impl Closing {
    fn new(modal: bool) -> Self {
        let mut koema_comp = Headless::new();
        let mut list = koema_comp.connect_toplevel_list();
        open_bar(&mut koema_comp, &mut list);
        let mut app = open_titled(&mut koema_comp, "Notas", "a");
        koema_comp.place(&app, 50, 50);
        let child = open_child(&mut koema_comp, &mut app, modal);
        let mut other = open_titled(&mut koema_comp, "Outro", "b");
        koema_comp.place(&other, 60, 60);
        koema_comp.sync(&mut [&mut app, &mut other]);
        assert!(has_focus(&other));
        Self {
            koema_comp,
            list,
            app,
            child,
            other,
        }
    }

    /// Clicks the bar, as to choose an item of the menu of an icon.
    fn click_the_bar(&mut self) {
        self.koema_comp.click(300.0, f64::from(OUTPUT_SIZE.1) - 10.0);
        self.koema_comp.roundtrip(&mut self.list);
    }

    fn close(&mut self) {
        self.koema_comp.roundtrip(&mut self.list);
        self.list.toplevel("Notas").handle.close();
        self.koema_comp.roundtrip(&mut self.list);
        self.koema_comp.sync(&mut [&mut self.app, &mut self.other]);
        assert!(self.app.client.events.close_requested, "asked all the same");
    }

    /// The child only asks for attention: the keyboard and the front are still the other program's.
    fn only_asks_for_attention(&mut self) {
        assert!(has_focus(&self.other));
        let other = self.koema_comp.window(&self.other);
        assert_eq!(self.koema_comp.stacking().last(), Some(&other));
        assert!(self.child.window.asks_attention());
    }
}

#[test]
fn a_window_asked_to_close_at_a_click_brings_its_modal_child_to_the_front_with_the_keyboard() {
    let mut closing = Closing::new(true);
    closing.click_the_bar();
    closing.close();
    let child = &closing.child;
    assert_eq!(closing.koema_comp.stacking().last(), Some(&child.window));
    assert_eq!(
        closing.app.client.events.keyboard_focus.as_ref(),
        Some(&child.surface)
    );
    assert!(!child.window.asks_attention());
}

/// The user has the question before them at once, so nothing comes later: not over the window they go
/// back to, and a close told again is asked for again.
#[test]
fn a_modal_child_brought_at_the_close_is_brought_once_and_the_next_close_is_asked_for() {
    let mut closing = Closing::new(true);
    closing.koema_comp.state.clock = Clock::Fixed(monotonic_now());
    closing.click_the_bar();
    closing.close();
    let child = closing.child.window.clone();
    assert_eq!(closing.koema_comp.state.focused_window().as_ref(), Some(&child));
    closing.koema_comp.click(400.0, 300.0);
    for _ in 0..10 {
        closing.koema_comp.sync(&mut [&mut closing.app, &mut closing.other]);
        assert!(has_focus(&closing.other), "the user went back");
        let now = closing.koema_comp.state.clock.now().unwrap();
        closing.koema_comp.state.clock = Clock::Fixed(now + Duration::from_millis(100));
        closing.koema_comp.dispatch();
    }
    for _ in 0..2 {
        closing.app.client.events.close_requested = false;
        closing.click_the_bar();
        closing.close();
        assert_eq!(closing.koema_comp.state.focused_window().as_ref(), Some(&child));
    }
}

#[test]
fn the_modal_child_comes_back_from_minimised_and_its_parent_stays_so() {
    let mut closing = Closing::new(true);
    let parent = closing.koema_comp.window(&closing.app);
    closing.koema_comp.state.minimize_window(&closing.child.window);
    closing.koema_comp.state.minimize_window(&parent);
    closing.click_the_bar();
    closing.close();
    let child = &closing.child;
    assert_eq!(closing.koema_comp.stacking().last(), Some(&child.window));
    assert_eq!(
        closing.app.client.events.keyboard_focus.as_ref(),
        Some(&child.surface)
    );
    assert!(closing.koema_comp.state.is_minimized(&parent));
}

#[test]
fn of_two_modal_children_the_one_in_front_comes_or_the_one_in_sight() {
    for minimised in [false, true] {
        let mut closing = Closing::new(true);
        let front = open_child(&mut closing.koema_comp, &mut closing.app, true);
        if minimised {
            closing.koema_comp.state.minimize_window(&front.window);
        }
        // back at the other program, on the corner nothing of the app covers
        closing.koema_comp.click(440.0, 340.0);
        closing
            .koema_comp
            .sync(&mut [&mut closing.app, &mut closing.other]);
        assert!(has_focus(&closing.other));
        closing.click_the_bar();
        closing.close();
        let comes = if minimised { &closing.child } else { &front };
        assert_eq!(
            closing.koema_comp.stacking().last(),
            Some(&comes.window),
            "{minimised}"
        );
        let keyboard = closing.app.client.events.keyboard_focus.as_ref();
        assert_eq!(keyboard, Some(&comes.surface), "{minimised}");
    }
}

#[test]
fn the_modal_child_on_another_monitor_than_its_minimised_parent_gets_the_keyboard_there() {
    let mut closing = Closing::new(true);
    closing.koema_comp.add_output(OUTPUT_SIZE);
    let parent = closing.koema_comp.window(&closing.app);
    let there = (OUTPUT_SIZE.0 + 100, 100);
    let child = closing.child.window.clone();
    closing
        .koema_comp
        .state
        .space
        .map_element(child.clone(), there, false);
    closing.koema_comp.state.minimize_window(&parent);
    closing.click_the_bar();
    closing.close();
    assert_eq!(closing.koema_comp.stacking().last(), Some(&child));
    let at = closing.koema_comp.state.space.element_location(&child).unwrap();
    assert!(at.x >= OUTPUT_SIZE.0, "{at:?}");
    let keyboard = closing.app.client.events.keyboard_focus.as_ref();
    assert_eq!(keyboard, Some(&closing.child.surface));
    assert!(closing.koema_comp.state.is_minimized(&parent));
}

#[test]
fn a_child_that_is_not_modal_stays_where_it_is() {
    let mut closing = Closing::new(false);
    let before = closing.koema_comp.stacking();
    closing.click_the_bar();
    closing.close();
    assert_eq!(closing.koema_comp.stacking(), before);
    assert!(has_focus(&closing.other));
    assert!(!closing.child.window.asks_attention());
}

/// Nobody clicked: a program that asks by itself takes the keyboard from nobody.
#[test]
fn asked_with_no_press_at_all_or_with_one_elsewhere_since_the_modal_child_only_asks_for_attention() {
    let mut closing = Closing::new(true);
    closing.close();
    closing.only_asks_for_attention();

    let mut closing = Closing::new(true);
    closing.click_the_bar();
    // back at what the user was typing
    closing.koema_comp.chord(&[KEY_D]);
    closing.close();
    closing.only_asks_for_attention();
}

#[test]
fn asked_for_a_window_of_a_hidden_area_the_modal_child_asks_for_attention_and_the_user_stays() {
    for minimised in [false, true] {
        let mut closing = Closing::new(true);
        if minimised {
            closing.koema_comp.state.minimize_window(&closing.child.window);
        }
        closing.koema_comp.chord(&NEW_WORKSPACE);
        closing.click_the_bar();
        closing.close();
        let koema_comp = &closing.koema_comp;
        assert_eq!(koema_comp.state.workspaces[&koema_comp.output].visible, 1);
        assert!(koema_comp.stacking().is_empty());
        assert_eq!(koema_comp.state.is_minimized(&closing.child.window), minimised);
        assert!(closing.child.window.asks_attention());
    }
}

/// The user at a window of another program, over the one of `app`, which asks in its own window before
/// it closes; and the Barra de Tarefas with its list.
struct Asking {
    koema_comp: Headless,
    list: TestClient,
    app: App,
    window: WindowElement,
    other: App,
}

impl Asking {
    fn new() -> Self {
        let mut koema_comp = Headless::new();
        let mut list = koema_comp.connect_toplevel_list();
        open_bar(&mut koema_comp, &mut list);
        let mut app = open_titled(&mut koema_comp, "Notas", "a");
        koema_comp.place(&app, 50, 50);
        let mut other = open_titled(&mut koema_comp, "Outro", "b");
        koema_comp.place(&other, 60, 60);
        koema_comp.sync(&mut [&mut app, &mut other]);
        assert!(has_focus(&other));
        let window = koema_comp.window(&app);
        koema_comp.state.clock = Clock::Fixed(monotonic_now());
        Self {
            koema_comp,
            list,
            app,
            window,
            other,
        }
    }

    fn click_the_bar(&mut self) {
        self.koema_comp.click(300.0, f64::from(OUTPUT_SIZE.1) - 10.0);
        self.koema_comp.roundtrip(&mut self.list);
    }

    fn tell_to_close(&mut self, title: &str) {
        self.koema_comp.roundtrip(&mut self.list);
        self.list.toplevel(title).handle.close();
        self.koema_comp.roundtrip(&mut self.list);
        self.koema_comp.sync(&mut [&mut self.app, &mut self.other]);
    }

    /// The program asks for its window to be brought forward, with a token of its own.
    fn asks(&mut self) {
        let token = token(&mut self.koema_comp, &mut self.app.client, None);
        activate(&mut self.koema_comp, &mut self.app, token);
        self.koema_comp.sync(&mut [&mut self.app, &mut self.other]);
    }

    fn comes_forward(&self, what: &str) {
        assert_eq!(self.koema_comp.stacking().last(), Some(&self.window), "{what}");
        assert!(has_focus(&self.app) && !has_focus(&self.other), "{what}");
        assert!(!self.window.asks_attention(), "{what}");
    }

    fn only_asks_for_attention(&self, what: &str) {
        let other = self.koema_comp.window(&self.other);
        assert_eq!(self.koema_comp.stacking().last(), Some(&other), "{what}");
        assert!(has_focus(&self.other) && !has_focus(&self.app), "{what}");
        assert!(self.window.asks_attention(), "{what}");
    }
}

/// Told to close by the user, a program that asks in its own window may bring it to the user.
#[test]
fn a_program_told_to_close_from_the_bar_brings_its_window_forward_with_the_keyboard() {
    for minimised in [false, true] {
        let mut asking = Asking::new();
        if minimised {
            asking.koema_comp.state.minimize_window(&asking.window);
        }
        asking.click_the_bar();
        asking.tell_to_close("Notas");
        asking.asks();
        asking.comes_forward(if minimised { "minimised" } else { "behind" });
        assert!(!asking.koema_comp.state.is_minimized(&asking.window));
    }
}

/// The user stays on the Área de Trabalho they are on, as with the question that was open already.
#[test]
fn a_program_told_to_close_on_a_hidden_area_only_asks_for_attention() {
    for minimised in [false, true] {
        let mut asking = Asking::new();
        if minimised {
            asking.koema_comp.state.minimize_window(&asking.window);
        }
        asking.koema_comp.chord(&NEW_WORKSPACE);
        asking.click_the_bar();
        asking.tell_to_close("Notas");
        asking.asks();
        let koema_comp = &asking.koema_comp;
        assert_eq!(koema_comp.state.workspaces[&koema_comp.output].visible, 1);
        assert!(koema_comp.stacking().is_empty());
        assert!(!has_focus(&asking.app));
        assert!(asking.window.asks_attention(), "minimised: {minimised}");
    }
}

/// The question in a window of its own, made in answer to the close, is a new window: it comes to the
/// front with the keyboard, on the Área de Trabalho the user is on, wherever the window closed is.
#[test]
fn a_question_made_in_answer_to_the_close_comes_to_the_front_where_the_user_is() {
    for parent in ["minimised", "covered", "on another area"] {
        let mut asking = Asking::new();
        let mut area = 0;
        match parent {
            "minimised" => asking.koema_comp.state.minimize_window(&asking.window),
            "on another area" => {
                asking.koema_comp.chord(&NEW_WORKSPACE);
                area = 1;
            }
            _ => {}
        }
        asking.click_the_bar();
        asking.tell_to_close("Notas");
        assert!(asking.app.client.events.close_requested, "{parent}");
        let question = open_child(&mut asking.koema_comp, &mut asking.app, false);
        asking.koema_comp.sync(&mut [&mut asking.app, &mut asking.other]);
        let koema_comp = &asking.koema_comp;
        assert_eq!(koema_comp.stacking().last(), Some(&question.window), "{parent}");
        assert_eq!(
            asking.app.client.events.keyboard_focus.as_ref(),
            Some(&question.surface),
            "{parent}"
        );
        assert!(!question.window.asks_attention(), "{parent}");
        let visible = koema_comp.state.workspaces[&koema_comp.output].visible;
        assert_eq!(visible, area, "{parent}");
        let parent_in_sight = koema_comp.stacking().contains(&asking.window);
        assert_eq!(parent_in_sight, parent == "covered", "{parent}");
    }
}

/// The user went back to their window before the question was drawn: it opens behind while they write,
/// and comes at the pause.
#[test]
fn a_question_drawn_after_the_user_went_elsewhere_comes_at_a_pause_in_typing() {
    let mut asking = Asking::new();
    asking.click_the_bar();
    asking.tell_to_close("Notas");
    let question = open_child_after(&mut asking.koema_comp, &mut asking.app, false, |koema_comp| {
        koema_comp.click(200.0, 200.0);
        koema_comp.type_key(KEY_H_EVDEV);
    });
    asking.koema_comp.sync(&mut [&mut asking.app, &mut asking.other]);
    let other = asking.koema_comp.window(&asking.other);
    assert_eq!(asking.koema_comp.stacking().last(), Some(&other));
    assert!(has_focus(&asking.other) && !has_focus(&asking.app));
    assert!(question.window.asks_attention());
    std::mem::take(&mut asking.app.client.events.close_requested);
    asking.tell_to_close("Notas");
    assert!(!asking.app.client.events.close_requested, "it asks already");
    asking.pass(6);
    assert_eq!(asking.koema_comp.stacking().last(), Some(&question.window));
    assert_eq!(
        asking.app.client.events.keyboard_focus.as_ref(),
        Some(&question.surface)
    );
    assert!(!question.window.asks_attention());
}

/// The program draws its question inside the window it was told to close: no other window opens, and it
/// asks for nothing.
fn asks_inside(asking: &mut Asking) {
    assert!(asking.app.client.events.close_requested);
    let dimmed = |_, _| [0, 0, 0, 128];
    let buffer = (asking.app.client).painted_buffer(&asking.app.shm, 400, 300, Some(dimmed));
    asking.app.surface.attach(Some(&buffer), 0, 0);
    asking.app.surface.damage_buffer(0, 0, 400, 300);
    asking.app.surface.commit();
    asking.koema_comp.sync(&mut [&mut asking.app, &mut asking.other]);
    // for longer than any wait before it is brought forward
    for _ in 0..30 {
        let now = asking.koema_comp.state.clock.now().unwrap();
        asking.koema_comp.state.clock = Clock::Fixed(now + Duration::from_millis(100));
        asking.koema_comp.dispatch();
        asking.koema_comp.sync(&mut [&mut asking.app, &mut asking.other]);
    }
}

/// As the text editor of GTK does.
#[test]
fn a_question_drawn_inside_the_window_told_to_close_comes_to_the_front_with_the_keyboard() {
    let mut asking = Asking::new();
    asking.click_the_bar();
    asking.tell_to_close("Notas");
    asks_inside(&mut asking);
    asking.comes_forward("behind another");
}

/// Even when the user went back to their window meanwhile: what it asks is to be decided at once.
#[test]
fn a_question_inside_the_window_comes_to_the_front_though_the_user_went_elsewhere() {
    let mut asking = Asking::new();
    asking.click_the_bar();
    asking.tell_to_close("Notas");
    asking.koema_comp.click(200.0, 200.0);
    asks_inside(&mut asking);
    asking.comes_forward("the user in another window");
}

/// The right is the user's word: gone after the 10 s of a token, there still if they went to another
/// window, and never there for a window they did not close, or one closed with no press of theirs.
#[test]
fn the_right_to_come_forward_is_of_the_window_closed_for_ten_seconds() {
    let at = |asking: &mut Asking, seconds: f32| {
        let now = asking.koema_comp.state.clock.now().unwrap();
        asking.koema_comp.state.clock = Clock::Fixed(now + Duration::from_secs_f32(seconds));
    };
    let mut asking = Asking::new();
    asking.click_the_bar();
    asking.tell_to_close("Notas");
    at(&mut asking, 9.9);
    asking.asks();
    asking.comes_forward("in time");

    let mut asking = Asking::new();
    asking.click_the_bar();
    asking.tell_to_close("Notas");
    at(&mut asking, 10.1);
    asking.asks();
    asking.only_asks_for_attention("too late");

    let mut asking = Asking::new();
    asking.click_the_bar();
    asking.tell_to_close("Notas");
    let mut third = open_titled(&mut asking.koema_comp, "Terceira", "c");
    asking.koema_comp.place(&third, 500, 300);
    asking.koema_comp.click(800.0, 500.0);
    asking.koema_comp.roundtrip(&mut third.client);
    assert!(has_focus(&third));
    asking.asks();
    asking.comes_forward("gone elsewhere");

    let mut asking = Asking::new();
    asking.click_the_bar();
    asking.asks();
    asking.only_asks_for_attention("not told to close");

    let mut asking = Asking::new();
    asking.click_the_bar();
    asking.tell_to_close("Outro");
    asking.asks();
    asking.only_asks_for_attention("another one told to close");

    let mut asking = Asking::new();
    asking.tell_to_close("Notas");
    asking.asks();
    asking.only_asks_for_attention("with no press of the user's");
}

/// Once: come forward and hidden by its own app, it does not come again for the same word.
#[test]
fn the_right_to_come_forward_is_used_once() {
    let mut asking = Asking::new();
    asking.click_the_bar();
    asking.tell_to_close("Notas");
    asking.asks();
    asking.comes_forward("the first time");
    asking.app.toplevel.set_minimized();
    asking.koema_comp.sync(&mut [&mut asking.app, &mut asking.other]);
    assert!(asking.koema_comp.state.is_minimized(&asking.window));
    asking.asks();
    asking.only_asks_for_attention("the second");
}

/// A password window, or the lock, came up between the close and the question: it keeps the keyboard,
/// and the program's window has it as soon as the other goes. Under the password window it asks for
/// attention meanwhile; behind the lock nobody would see that.
#[test]
fn a_program_told_to_close_that_asks_under_a_password_window_or_the_lock_has_the_keyboard_after_it() {
    for locks in [false, true] {
        for minimised in [false, true] {
            let what = format!("locks: {locks}, minimised: {minimised}");
            let mut asking = Asking::new();
            if minimised {
                asking.koema_comp.state.minimize_window(&asking.window);
            }
            asking.click_the_bar();
            asking.tell_to_close("Notas");
            let mut shell = asking.koema_comp.connect_shell();
            let exclusive = KeyboardInteractivity::Exclusive;
            let prompt = (!locks).then(|| open_panel(&mut asking.koema_comp, &mut shell, Layer::Overlay, exclusive));
            let screen = locks.then(|| asking.koema_comp.lock_session());

            asking.asks();

            assert!(!has_focus(&asking.app) && !has_focus(&asking.other), "{what}");
            assert_eq!(asking.koema_comp.state.focused_window(), None, "{what}");
            assert_eq!(asking.window.asks_attention(), !locks, "{what}");

            if let Some(prompt) = prompt {
                prompt.layer.destroy();
                prompt.surface.destroy();
                asking.koema_comp.roundtrip(&mut shell);
            }
            if let Some(mut screen) = screen {
                render(&mut asking.koema_comp, &mut Default::default(), &mut software_renderer());
                asking.koema_comp.roundtrip(&mut screen.client);
                screen.lock.unlock_and_destroy();
                asking.koema_comp.roundtrip(&mut screen.client);
            }
            asking.koema_comp.sync(&mut [&mut asking.app, &mut asking.other]);
            asking.comes_forward(&what);
        }
    }
}

/// Of several told to close at once, the last one told is in front, and the first waits for its turn.
#[test]
fn of_several_programs_told_to_close_the_last_one_told_ends_in_front() {
    for last_asks_first in [false, true] {
        let mut asking = Asking::new();
        let mut third = open_titled(&mut asking.koema_comp, "Terceira", "c");
        asking.koema_comp.place(&third, 70, 70);
        asking.click_the_bar();
        asking.tell_to_close("Notas");
        asking.tell_to_close("Outro");
        if !last_asks_first {
            asking.asks();
            assert!(!has_focus(&asking.app), "the last one told may ask still");
        }
        let token = token(&mut asking.koema_comp, &mut asking.other.client, None);
        activate(&mut asking.koema_comp, &mut asking.other, token);
        asking
            .koema_comp
            .sync(&mut [&mut asking.app, &mut asking.other, &mut third]);
        if last_asks_first {
            asking.asks();
            asking.only_asks_for_attention("the last told is in front already");
        }
        let front = asking.koema_comp.window(&asking.other);
        assert_eq!(asking.koema_comp.stacking().last(), Some(&front));
        assert!(has_focus(&asking.other));
    }
}

#[test]
fn activating_from_the_list_focuses_a_window_and_restores_a_minimised_one() {
    let mut koema_comp = Headless::new();
    let mut list = koema_comp.connect_toplevel_list();
    let seat: WlSeat = list.bind(9);
    let mut first = open_titled(&mut koema_comp, "Primeira", "a");
    let mut second = open_titled(&mut koema_comp, "Segunda", "b");
    koema_comp.roundtrip(&mut list);

    list.toplevel("Primeira").handle.activate(&seat);
    koema_comp.roundtrip(&mut list);
    koema_comp.sync(&mut [&mut first, &mut second]);
    assert!(has_focus(&first));

    let window = koema_comp.window(&second);
    koema_comp.state.minimize_window(&window);
    list.toplevel("Segunda").handle.activate(&seat);
    koema_comp.roundtrip(&mut list);
    koema_comp.sync(&mut [&mut first, &mut second]);
    assert!(!koema_comp.state.is_minimized(&window));
    assert!(has_focus(&second));
}

#[test]
fn activating_a_window_of_a_hidden_area_shows_that_area() {
    let mut koema_comp = Headless::new();
    let mut list = koema_comp.connect_toplevel_list();
    let seat: WlSeat = list.bind(9);
    let mut shown = open_titled(&mut koema_comp, "Visível", "a");
    let mut minimised = open_titled(&mut koema_comp, "Minimizada", "b");
    let minimised_window = koema_comp.window(&minimised);
    koema_comp.state.minimize_window(&minimised_window);
    koema_comp.chord(&NEW_WORKSPACE);
    koema_comp.roundtrip(&mut list);

    list.toplevel("Visível").handle.activate(&seat);
    koema_comp.roundtrip(&mut list);
    koema_comp.sync(&mut [&mut shown]);
    assert_eq!(koema_comp.state.workspaces[&koema_comp.output].visible, 0);
    assert!(has_focus(&shown));

    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_RIGHT]);
    list.toplevel("Minimizada").handle.activate(&seat);
    koema_comp.roundtrip(&mut list);
    koema_comp.sync(&mut [&mut minimised]);
    assert_eq!(koema_comp.state.workspaces[&koema_comp.output].visible, 0);
    assert!(koema_comp.stacking().contains(&minimised_window));
    assert!(has_focus(&minimised));
}

#[test]
fn two_lists_get_the_same_and_one_that_goes_away_harms_nothing() {
    let mut koema_comp = Headless::new();
    let mut first = koema_comp.connect_toplevel_list();
    let mut second = koema_comp.connect_toplevel_list();
    // one that goes away in the middle of the changes, unread
    let leaving = koema_comp.connect_toplevel_list();
    // one that binds and dies before Koema Comp even answers
    let crashed = koema_comp.connect_shell();
    let _: ZwlrForeignToplevelManagerV1 = crashed.bind(3);
    crashed.conn.flush().unwrap();
    drop(crashed);
    // one that asks to stop
    let mut stopped = koema_comp.connect_shell();
    let manager: ZwlrForeignToplevelManagerV1 = stopped.bind(3);
    koema_comp.roundtrip(&mut stopped);

    let mut app = open_titled(&mut koema_comp, "Notas", "a");
    manager.stop();
    koema_comp.roundtrip(&mut stopped);
    let _later = open_titled(&mut koema_comp, "Depois", "b");
    app.toplevel.set_title("Notas 2".into());
    app.surface.commit();
    koema_comp.sync(&mut [&mut app]);
    drop(leaving);
    koema_comp.roundtrip(&mut first);
    koema_comp.roundtrip(&mut second);
    koema_comp.roundtrip(&mut stopped);

    assert_eq!(first.listed_titles(), ["Notas 2", "Depois"]);
    let seen = |c: &TestClient| -> Vec<_> {
        let windows = c.events.toplevels.iter();
        windows
            .map(|t| (t.title.clone(), t.app_id.clone(), t.states.clone(), t.dones))
            .collect()
    };
    assert_eq!(seen(&first), seen(&second));
    assert_eq!(stopped.listed_titles(), ["Notas 2"], "nothing new after stop");
    let fresh = koema_comp.connect_toplevel_list();
    assert_eq!(fresh.listed_titles(), ["Notas 2", "Depois"]);
}

#[test]
fn an_x11_window_is_listed_with_its_class_as_app_id() {
    let mut koema_comp = XHeadless::new();
    let mut list = koema_comp.connect_toplevel_list();
    let _app = koema_comp.open_x11_app("Janela X11", false);
    koema_comp.pump_until("the list to show the X11 window", |k| {
        k.roundtrip(&mut list);
        list.listed_titles().contains(&"Janela X11")
    });
    assert_eq!(list.toplevel("Janela X11").app_id, "KoemaX11Test");
}

#[test]
fn an_x11_window_asked_to_close_brings_its_modal_child_to_the_front_with_the_keyboard() {
    use x11rb::{protocol::xproto::*, wrapper::ConnectionExt as _};
    let mut koema_comp = XHeadless::new();
    let mut list = koema_comp.connect_toplevel_list();
    open_bar(&mut koema_comp, &mut list);
    let parent = koema_comp.open_x11_app("Notas", true);
    let parent_id = parent.window;
    let child = koema_comp.open_x11_app_with("Pergunta", true, move |conn, window| {
        let (state, modal) = (
            x11::intern(conn, "_NET_WM_STATE"),
            x11::intern(conn, "_NET_WM_STATE_MODAL"),
        );
        conn.change_property32(PropMode::REPLACE, window, state, AtomEnum::ATOM, &[modal])
            .unwrap();
        let transient_for = AtomEnum::WM_TRANSIENT_FOR;
        conn.change_property32(
            PropMode::REPLACE,
            window,
            transient_for,
            AtomEnum::WINDOW,
            &[parent_id],
        )
        .unwrap();
    });
    let child = koema_comp.x11_window(&child).unwrap();
    let mut other = open_titled(&mut koema_comp, "Outro", "b");
    koema_comp.sync(&mut [&mut other]);
    assert!(has_focus(&other));
    koema_comp.pump_until("the list to show both", |k| {
        k.roundtrip(&mut list);
        let titles = list.listed_titles();
        ["Notas", "Pergunta"].iter().all(|title| titles.contains(title))
    });
    let of_child = list.toplevel("Pergunta").parent.clone();
    assert_eq!(of_child.as_ref(), Some(&list.toplevel("Notas").handle));

    koema_comp.click(300.0, f64::from(OUTPUT_SIZE.1) - 10.0);
    koema_comp.roundtrip(&mut list);
    list.toplevel("Notas").handle.close();
    koema_comp.pump_until("the child with the keyboard", |k| {
        k.roundtrip(&mut list);
        k.state.focused_window().as_ref() == Some(&child)
    });
    assert_eq!(koema_comp.stacking().last(), Some(&child));
}

const KEY_H_EVDEV: u32 = 35;
const KEY_ENTER_EVDEV: u32 = 28;

impl Asking {
    /// Time goes on, a tenth of a second at a time, and every program answers what it is asked.
    fn pass(&mut self, tenths: u32) {
        for _ in 0..tenths {
            self.tick();
            self.koema_comp.sync(&mut [&mut self.app, &mut self.other]);
        }
    }

    fn tick(&mut self) {
        let now = self.koema_comp.state.clock.now().unwrap();
        self.koema_comp.state.clock = Clock::Fixed(now + Duration::from_millis(100));
        self.koema_comp.dispatch();
    }

    /// A letter every 200 ms, `letters` of them.
    fn write(&mut self, letters: u32) {
        for _ in 0..letters {
            self.koema_comp.type_key(KEY_H_EVDEV);
            self.pass(2);
        }
    }

    fn pass_until_it_comes(&mut self) {
        for _ in 0..40 {
            if has_focus(&self.app) {
                return;
            }
            self.pass(1);
        }
        panic!("it never came");
    }

    fn told_from_the_bar() -> Self {
        let mut asking = Self::new();
        asking.click_the_bar();
        asking.tell_to_close("Notas");
        asking
    }
}

/// Told to close while the user writes in another window, it comes at the first pause, and every letter
/// went where it was written.
#[test]
fn the_window_told_to_close_waits_for_a_pause_in_typing_and_no_letter_is_lost() {
    let mut asking = Asking::told_from_the_bar();
    asking.write(10);
    assert!(has_focus(&asking.other), "amid the typing");
    assert_eq!(asking.other.client.events.keys.len(), 10);
    assert!(asking.app.client.events.keys.is_empty());
    asking.pass(6);
    asking.comes_forward("at the pause");
}

/// The user does not stop: it comes after 3 s, and hears no key before a pause, while the shortcuts work.
#[test]
fn typed_on_the_window_comes_all_the_same_and_no_key_answers_it_before_a_pause() {
    let mut asking = Asking::told_from_the_bar();
    asking.write(13);
    assert!(has_focus(&asking.other), "2.6 s");
    asking.write(5);
    asking.comes_forward("3.6 s");
    let written = asking.other.client.events.keys.len();
    asking.koema_comp.type_key(KEY_ENTER_EVDEV);
    asking.write(5);
    assert!(asking.app.client.events.key_log.is_empty(), "nor a release");
    assert_eq!(asking.other.client.events.keys.len(), written);
    asking.pass(6);
    asking.koema_comp.type_key(KEY_ENTER_EVDEV);
    asking.pass(1);
    assert_eq!(
        asking.app.client.events.keys,
        [KEY_ENTER_EVDEV],
        "after the pause"
    );

    let mut asking = Asking::told_from_the_bar();
    asking.write(18);
    asking.comes_forward("3.6 s");
    asking.koema_comp.chord(&NEW_WORKSPACE);
    let koema_comp = &asking.koema_comp;
    assert_eq!(
        koema_comp.state.workspaces[&koema_comp.output].visible, 1,
        "a shortcut"
    );

    let mut asking = Asking::told_from_the_bar();
    asking.write(18);
    asking.comes_forward("3.6 s");
    asking.pass(6);
    asking.app.client.events.close_requested = false;
    asking.click_the_bar();
    asking.tell_to_close("Notas");
    assert!(
        asking.app.client.events.close_requested,
        "in front, and no key since"
    );
}

/// It comes under the pointer: a press at once was for what was there.
#[test]
fn a_click_right_after_the_window_comes_is_not_for_it() {
    let mut asking = Asking::told_from_the_bar();
    asking.koema_comp.motion(200.0, 200.0);
    asking.pass_until_it_comes();
    asking.koema_comp.click(200.0, 200.0);
    asking.pass(1);
    assert!(asking.app.client.events.button_presses.is_empty());
    asking.pass(5);
    asking.koema_comp.click(200.0, 200.0);
    asking.pass(1);
    assert_eq!(asking.app.client.events.button_presses.len(), 1);
}

/// The password window and an open Painel keep the keyboard, every key with it; the window comes after
/// them, and not at the Enter that ended them.
#[test]
fn under_a_password_window_or_a_painel_it_waits_and_no_key_of_theirs_is_lost() {
    let kinds = [
        (Layer::Overlay, KeyboardInteractivity::Exclusive),
        (Layer::Top, KeyboardInteractivity::OnDemand),
    ];
    for (layer, interactivity) in kinds {
        let mut asking = Asking::told_from_the_bar();
        let mut shell = asking.koema_comp.connect_shell();
        let seat: WlSeat = shell.bind(9);
        let _keyboard = seat.get_keyboard(&shell.qh, ());
        let panel = open_panel(&mut asking.koema_comp, &mut shell, layer, interactivity);
        for _ in 0..25 {
            asking.koema_comp.type_key(KEY_H_EVDEV);
            asking.pass(2);
            asking.koema_comp.roundtrip(&mut shell);
        }
        assert_eq!(shell.events.keys.len(), 25, "{interactivity:?}");
        assert!(!has_focus(&asking.app), "{interactivity:?}");
        assert!(asking.window.asks_attention(), "{interactivity:?}");
        asking.koema_comp.type_key(KEY_ENTER_EVDEV);
        panel.layer.destroy();
        panel.surface.destroy();
        asking.koema_comp.roundtrip(&mut shell);
        asking.pass(1);
        assert!(has_focus(&asking.other), "{interactivity:?}");
        asking.pass(6);
        asking.comes_forward("after it");
        assert!(asking.app.client.events.keys.is_empty(), "{interactivity:?}");
    }
}

/// Once for each close: having come, its program asks in vain.
#[test]
fn the_window_that_came_by_itself_does_not_come_again_at_its_programs_request() {
    let mut asking = Asking::told_from_the_bar();
    asking.pass(10);
    asking.comes_forward("by itself");
    let other = asking.koema_comp.window(&asking.other);
    asking.koema_comp.state.minimize_window(&asking.window);
    asking.pass(1);
    assert_eq!(asking.koema_comp.stacking().last(), Some(&other));
    asking.asks();
    asking.only_asks_for_attention("the second time");
}

/// "Fechar todas as janelas": one asks at a time, and the others wait marked.
#[test]
fn of_ten_windows_told_at_once_one_comes_at_a_time() {
    let mut asking = Asking::new();
    let mut ten: Vec<_> = (0..10)
        .map(|i| {
            let app = open_titled(&mut asking.koema_comp, &format!("Janela {i}"), "dez");
            asking.koema_comp.place(&app, 20 * i, 20 * i);
            app
        })
        .collect();
    asking.click_the_bar();
    for i in 0..10 {
        asking.tell_to_close(&format!("Janela {i}"));
    }
    for left in (1..=10).rev() {
        for _ in 0..10 {
            asking.tick();
            asking.koema_comp.sync(&mut ten.iter_mut().collect::<Vec<_>>());
        }
        let front: Vec<_> = ten.iter().filter(|app| has_focus(app)).collect();
        assert_eq!(front.len(), 1, "{left} left");
        let marked = ten
            .iter()
            .filter(|app| asking.koema_comp.window(app).asks_attention());
        assert_eq!(marked.count(), left - 1, "{left} left");
        let place = ten.iter().position(has_focus).unwrap();
        assert_eq!(place, left - 1, "the last one told first");
        let mut answered = ten.remove(place);
        answered.toplevel.destroy();
        asking.koema_comp.sync(&mut [&mut answered]);
    }
}

/// A program that hangs stays behind, marked; back soon, its window comes, and later only asks for attention.
#[test]
fn the_window_of_a_program_that_hangs_comes_only_once_it_answers() {
    for (tenths, comes) in [(80, true), (120, false)] {
        let mut asking = Asking::new();
        asking.click_the_bar();
        asking.koema_comp.roundtrip(&mut asking.list);
        asking.list.toplevel("Notas").handle.close();
        asking.koema_comp.roundtrip(&mut asking.list);
        for _ in 0..tenths {
            asking.tick();
        }
        assert!(has_focus(&asking.other) && asking.window.asks_attention(), "hung");
        asking.pass(6);
        match comes {
            true => asking.comes_forward("back in time"),
            false => asking.only_asks_for_attention("back late"),
        }
    }
}

/// One that only takes a moment to close does not flash in front.
#[test]
fn a_window_that_closes_within_a_moment_never_takes_the_keyboard() {
    let mut asking = Asking::told_from_the_bar();
    asking.pass(2);
    asking.app.toplevel.destroy();
    asking.pass(10);
    assert!(has_focus(&asking.other));
    let entered = &asking.other.client.events.keyboard_entered;
    assert_eq!(entered.len(), 1, "it never lost it");
}

/// On another Área de Trabalho it only asks for attention, though its program asks for nothing.
#[test]
fn a_silent_window_of_a_hidden_area_asks_for_attention_and_the_user_stays() {
    let mut asking = Asking::new();
    asking.koema_comp.chord(&NEW_WORKSPACE);
    asking.click_the_bar();
    asking.tell_to_close("Notas");
    asking.pass(15);
    let koema_comp = &asking.koema_comp;
    assert_eq!(koema_comp.state.workspaces[&koema_comp.output].visible, 1);
    assert!(koema_comp.stacking().is_empty());
    assert!(asking.window.asks_attention());
}

/// Minimised, it comes back to ask.
#[test]
fn a_silent_minimised_window_told_to_close_comes_back() {
    let mut asking = Asking::new();
    asking.koema_comp.state.minimize_window(&asking.window);
    asking.click_the_bar();
    asking.tell_to_close("Notas");
    asking.pass(10);
    asking.comes_forward("from minimised");
}

/// Three told at once: the program of one that waits ends, and it drops out of the turn; the user
/// leaves the one in front for another window, and the next comes at the pause.
#[test]
fn a_window_that_waits_for_its_turn_is_not_left_behind_nor_waited_for_once_gone() {
    for goes_elsewhere in [false, true] {
        let mut asking = Asking::new();
        let mut three: Vec<_> = (0..3)
            .map(|i| {
                let app = open_titled(&mut asking.koema_comp, &format!("Janela {i}"), "tres");
                asking.koema_comp.place(&app, 500, 100 * i);
                app
            })
            .collect();
        asking.click_the_bar();
        for i in 0..3 {
            asking.tell_to_close(&format!("Janela {i}"));
        }
        let pass = |asking: &mut Asking, all: &mut Vec<App>, tenths: u32| {
            for _ in 0..tenths {
                asking.pass(1);
                asking.koema_comp.sync(&mut all.iter_mut().collect::<Vec<_>>());
            }
        };
        pass(&mut asking, &mut three, 10);
        assert!(has_focus(&three[2]));
        three[1].toplevel.destroy();
        pass(&mut asking, &mut three, 1);
        assert!(has_focus(&three[2]), "the one in front stays");
        if goes_elsewhere {
            asking.koema_comp.click(100.0, 300.0);
        } else {
            three[2].toplevel.destroy();
        }
        pass(&mut asking, &mut three, 10);
        assert!(has_focus(&three[0]), "elsewhere: {goes_elsewhere}");
        assert!(!asking.koema_comp.window(&three[0]).asks_attention());
    }
}

const ALT_F4: [Keycode; 2] = [KEY_LEFTALT, Keycode::new(62 + 8)];

/// Some programs take a second request to close as the answer to their question, which the user has not
/// seen: none goes until the window is in front.
#[test]
fn a_window_told_to_close_is_asked_only_once_until_the_user_has_it_in_front() {
    let mut asking = Asking::told_from_the_bar();
    assert!(std::mem::take(&mut asking.app.client.events.close_requested));
    asking.write(3);
    for clicked in [false, true] {
        if clicked {
            asking.click_the_bar();
        }
        asking.tell_to_close("Notas");
        assert!(
            !asking.app.client.events.close_requested,
            "behind, clicked: {clicked}"
        );
    }
    asking.pass_until_it_comes();
    asking.click_the_bar();
    asking.tell_to_close("Notas");
    assert!(!asking.app.client.events.close_requested, "it only just came");
    asking.pass(6);
    asking.comes_forward("still there");
    asking.click_the_bar();
    asking.tell_to_close("Notas");
    assert!(
        asking.app.client.events.close_requested,
        "the user had it in front"
    );
}

/// Nor by the shortcut or the title bar, for the window in use told to close from the list.
#[test]
fn the_shortcut_and_the_title_bar_do_not_ask_again_a_window_told_to_close() {
    let mut asking = Asking::new();
    let mut framed = asking.koema_comp.open_decorated_app(400, 300, None);
    framed.toplevel.set_title("Moldura".into());
    framed.surface.commit();
    asking.koema_comp.place(&framed, 100, 100);
    asking.koema_comp.sync(&mut [&mut framed]);
    asking.click_the_bar();
    asking.tell_to_close("Moldura");
    asking.koema_comp.sync(&mut [&mut framed]);
    assert!(std::mem::take(&mut framed.client.events.close_requested));
    let bar = asking.koema_comp.geometry(&framed);
    let x = f64::from(bar.loc.x + bar.size.w - 23);
    let mut close_both_ways = |asking: &mut Asking, asked: bool| {
        asking.koema_comp.chord(&ALT_F4);
        asking.koema_comp.sync(&mut [&mut framed]);
        let by_shortcut = std::mem::take(&mut framed.client.events.close_requested);
        asking.koema_comp.click(x, f64::from(bar.loc.y + 16));
        asking.koema_comp.sync(&mut [&mut framed]);
        let by_title_bar = std::mem::take(&mut framed.client.events.close_requested);
        assert_eq!([by_shortcut, by_title_bar], [asked; 2]);
    };
    close_both_ways(&mut asking, false);
    asking.pass(12);
    close_both_ways(&mut asking, true);
}

/// "Fechar todas as janelas" twice: the ones that wait for their turn are not asked again, and none is
/// left behind.
#[test]
fn of_three_windows_told_twice_those_that_wait_are_asked_once() {
    let mut asking = Asking::new();
    let mut three: Vec<_> = (0..3)
        .map(|i| open_titled(&mut asking.koema_comp, &format!("Janela {i}"), "tres"))
        .collect();
    let sync = |asking: &mut Asking, three: &mut Vec<App>| {
        asking.koema_comp.sync(&mut three.iter_mut().collect::<Vec<_>>());
    };
    for twice in [false, true] {
        asking.click_the_bar();
        for i in 0..3 {
            asking.tell_to_close(&format!("Janela {i}"));
        }
        sync(&mut asking, &mut three);
        let asked: Vec<_> = (three.iter_mut())
            .map(|app| std::mem::take(&mut app.client.events.close_requested))
            .collect();
        // the last is in front by the second time: the user answers what they see
        assert_eq!(asked, [!twice, !twice, true], "twice: {twice}");
        for _ in 0..15 {
            asking.tick();
            sync(&mut asking, &mut three);
        }
        assert!(has_focus(&three[2]), "twice: {twice}");
    }
    while let Some(mut app) = three.pop() {
        assert!(has_focus(&app), "{} wait", three.len());
        app.toplevel.destroy();
        asking.koema_comp.sync(&mut [&mut app]);
        for _ in 0..15 {
            asking.tick();
            sync(&mut asking, &mut three);
        }
    }
}

/// One that answers nothing may be asked again once the word of the first time is over.
#[test]
fn the_window_of_a_program_that_hangs_may_be_asked_again_after_ten_seconds() {
    let mut asking = Asking::new();
    let close = |asking: &mut Asking| {
        asking.click_the_bar();
        asking.list.toplevel("Notas").handle.close();
        asking.koema_comp.roundtrip(&mut asking.list);
    };
    asking.koema_comp.roundtrip(&mut asking.list);
    // what the program is sent waits for it
    close(&mut asking);
    for _ in 0..90 {
        asking.tick();
    }
    let sent = |asking: &mut Asking| {
        asking.pass(1);
        std::mem::take(&mut asking.app.client.events.close_requested)
    };
    assert!(sent(&mut asking));
    asking.pass(10);
    asking.comes_forward("back at 9 s");

    let mut asking = Asking::new();
    asking.koema_comp.roundtrip(&mut asking.list);
    close(&mut asking);
    for _ in 0..101 {
        asking.tick();
    }
    assert!(sent(&mut asking), "the first");
    asking.koema_comp.roundtrip(&mut asking.list);
    close(&mut asking);
    assert!(sent(&mut asking), "the second");
}

/// The mark is of one window, and ends as the user has it: neither the window that waited nor another
/// one of its program is kept from being closed.
#[test]
fn a_window_that_waited_for_its_turn_can_still_be_closed_and_so_can_the_next_of_its_program() {
    for replaced in [false, true] {
        let mut asking = Asking::told_from_the_bar();
        asking.tell_to_close("Outro");
        // for far longer than any limit
        asking.pass(300);
        assert!(has_focus(&asking.other), "the last one told, in use");
        assert!(asking.window.asks_attention(), "it waits");
        assert!(std::mem::take(&mut asking.app.client.events.close_requested));
        asking.click_the_bar();
        asking.koema_comp.roundtrip(&mut asking.list);
        if replaced {
            asking.app.toplevel.destroy();
            asking.app.xdg_surface.destroy();
            asking.app.surface.destroy();
            let c = &asking.app.client;
            let compositor: wl_compositor::WlCompositor = c.bind(6);
            let wm_base: XdgWmBase = c.bind(6);
            asking.app.surface = compositor.create_surface(&c.qh, ());
            asking.app.xdg_surface = wm_base.get_xdg_surface(&asking.app.surface, &c.qh, ());
            asking.app.toplevel = asking.app.xdg_surface.get_toplevel(&c.qh, ());
            asking.app.toplevel.set_title("Notas".into());
            asking.app.surface.commit();
            asking.koema_comp.roundtrip(&mut asking.app.client);
            let configured = *asking.app.client.events.xdg_configures.last().unwrap();
            asking.app.xdg_surface.ack_configure(configured);
            let buffer = asking.app.client.shm_buffer(&asking.app.shm, 400, 300);
            asking.app.surface.attach(Some(&buffer), 0, 0);
            asking.app.surface.commit();
        } else {
            let seat: WlSeat = asking.list.bind(9);
            asking.list.toplevel("Notas").handle.activate(&seat);
            asking.koema_comp.roundtrip(&mut asking.list);
            asking.pass(1);
            assert!(has_focus(&asking.app));
            asking.pass(5);
            asking.click_the_bar();
        }
        asking.pass(1);
        asking.tell_to_close("Notas");
        assert!(asking.app.client.events.close_requested, "replaced: {replaced}");
    }
}

/// Under the lock it waits, marked: the password goes to the lock screen whole.
#[test]
fn under_the_lock_screen_it_waits_and_comes_after_it() {
    let mut asking = Asking::told_from_the_bar();
    let mut screen = asking.koema_comp.lock_session();
    let mut effects = koema_comp::render::BackgroundEffects::default();
    render(&mut asking.koema_comp, &mut effects, &mut software_renderer());
    asking.koema_comp.roundtrip(&mut screen.client);
    for _ in 0..20 {
        asking.koema_comp.type_key(KEY_H_EVDEV);
        asking.pass(2);
        asking.koema_comp.roundtrip(&mut screen.client);
    }
    assert_eq!(screen.client.events.keys.len(), 20);
    assert!(!has_focus(&asking.app));
    screen.lock.unlock_and_destroy();
    asking.koema_comp.roundtrip(&mut screen.client);
    asking.pass(8);
    asking.comes_forward("unlocked");
    assert!(asking.app.client.events.keys.is_empty());
}

/// An X11 program that knows the ping is waited for as a Wayland one; another one comes after a moment.
#[test]
fn an_x11_window_told_to_close_that_stays_open_comes_to_the_front() {
    use common::x11::intern;
    use x11rb::{
        connection::Connection as _,
        protocol::{Event, xproto::*},
        wrapper::ConnectionExt as _,
    };
    for pings in [false, true] {
        let mut koema_comp = XHeadless::new();
        let mut list = koema_comp.connect_toplevel_list();
        open_bar(&mut koema_comp, &mut list);
        let mut app = koema_comp.open_x11_app_with("Notas", true, move |conn, window| {
            if pings {
                let [protocols, delete, ping] =
                    ["WM_PROTOCOLS", "WM_DELETE_WINDOW", "_NET_WM_PING"].map(|name| intern(conn, name));
                conn.change_property32(
                    PropMode::REPLACE,
                    window,
                    protocols,
                    AtomEnum::ATOM,
                    &[delete, ping],
                )
                .unwrap();
            }
        });
        let window = koema_comp.x11_window(&app).unwrap();
        let mut other = open_titled(&mut koema_comp, "Outro", "b");
        koema_comp.sync(&mut [&mut other]);
        assert!(has_focus(&other));
        koema_comp.pump_until("the list to show it", |k| {
            k.roundtrip(&mut list);
            list.listed_titles().contains(&"Notas")
        });
        koema_comp.click(300.0, f64::from(OUTPUT_SIZE.1) - 10.0);
        koema_comp.roundtrip(&mut list);
        list.toplevel("Notas").handle.close();
        koema_comp.roundtrip(&mut list);
        if pings {
            let conn = app.conn.clone();
            let ping = koema_comp.run(move || intern(&conn, "_NET_WM_PING"));
            let is_ping =
                move |e: &Event| matches!(e, Event::ClientMessage(m) if m.data.as_data32()[0] == ping);
            koema_comp.wait_for_event(&mut app, "the ping", is_ping);
            // longer than one without it waits
            let until = std::time::Instant::now() + Duration::from_millis(1000);
            koema_comp.pump_until("a second", |_| std::time::Instant::now() >= until);
            assert_ne!(koema_comp.state.focused_window().as_ref(), Some(&window), "hung");
            let Some(Event::ClientMessage(mut answer)) = app.events.iter().find(|e| is_ping(e)).cloned()
            else {
                unreachable!()
            };
            let root = app.conn.setup().roots[0].root;
            answer.window = root;
            let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
            app.conn.send_event(false, root, mask, answer).unwrap();
            app.conn.flush().unwrap();
        }
        koema_comp.pump_until("it to come with the keyboard", |k| {
            k.state.focused_window().as_ref() == Some(&window)
        });
        assert_eq!(koema_comp.stacking().last(), Some(&window), "pings: {pings}");
    }
}

/// The user stops to think, the window comes, and they write on: what they type is for what they were
/// writing, until they have stopped with the question before them.
#[test]
fn no_key_reaches_the_window_before_a_pause_counted_from_its_arrival() {
    let mut asking = Asking::told_from_the_bar();
    asking.write(3);
    asking.pass_until_it_comes();
    for _ in 0..4 {
        asking.koema_comp.type_key(KEY_ENTER_EVDEV);
        asking.pass(3);
    }
    assert!(asking.app.client.events.key_log.is_empty());
    asking.comes_forward("typed on");
    asking.pass(3);
    asking.koema_comp.type_key(KEY_ENTER_EVDEV);
    asking.pass(1);
    assert_eq!(
        asking.app.client.events.keys,
        [KEY_ENTER_EVDEV],
        "after the pause"
    );
}

/// The question in a window of its own, opened as the user types: the keys on their way do not answer
/// it, whether it names its parent or not.
#[test]
fn a_question_in_a_new_window_waits_for_a_pause_and_no_key_on_its_way_answers_it() {
    for (declared, modal) in [(true, true), (true, false), (false, false)] {
        for typing in [false, true] {
            let what = format!("declared: {declared}, modal: {modal}, typing: {typing}");
            let mut asking = Asking::told_from_the_bar();
            if typing {
                asking.koema_comp.type_key(KEY_H_EVDEV);
            }
            let Asking { koema_comp, app, .. } = &mut asking;
            let question = open_another(koema_comp, app, declared, modal, |_| {});
            asking.pass(1);
            let on_it = |asking: &Asking| {
                asking.app.client.events.keyboard_focus.as_ref() == Some(&question.surface)
                    && asking.koema_comp.stacking().last() == Some(&question.window)
            };
            assert_eq!(on_it(&asking), !typing, "{what}");
            assert_eq!(question.window.asks_attention(), typing, "{what}");
            if typing {
                asking.write(2);
                assert_eq!(asking.other.client.events.keys.len(), 3, "{what}");
                asking.pass(4);
            }
            assert!(on_it(&asking), "{what}");
            asking.koema_comp.type_key(KEY_ENTER_EVDEV);
            asking.pass(3);
            asking.koema_comp.type_key(KEY_ENTER_EVDEV);
            asking.pass(6);
            assert!(asking.app.client.events.key_log.is_empty(), "{what}");
            asking.koema_comp.type_key(KEY_ENTER_EVDEV);
            asking.pass(1);
            assert_eq!(asking.app.client.events.keys, [KEY_ENTER_EVDEV], "{what}");
        }
    }
}

/// A question that names no parent stays in front: its program's window does not come over it, nor hides
/// it when it opens a little after that one came.
#[test]
fn a_question_that_names_no_parent_is_not_hidden_by_its_programs_window() {
    for late in [0, 4] {
        let mut asking = Asking::told_from_the_bar();
        asking.pass(late);
        assert_eq!(has_focus(&asking.app), late > 0);
        let Asking { koema_comp, app, .. } = &mut asking;
        let question = open_another(koema_comp, app, false, false, |_| {});
        asking.koema_comp.type_key(KEY_ENTER_EVDEV);
        asking.pass(40);
        assert_eq!(
            asking.koema_comp.stacking().last(),
            Some(&question.window),
            "late: {late}"
        );
        let focus = asking.app.client.events.keyboard_focus.as_ref();
        assert_eq!(focus, Some(&question.surface), "late: {late}");
        assert!(asking.app.client.events.key_log.is_empty(), "late: {late}");
    }
}

/// Behind the lock nobody sees the Barra: the ones that wait for their turn are marked at the unlock.
#[test]
fn behind_the_lock_no_window_told_to_close_is_marked_until_the_unlock() {
    let mut asking = Asking::told_from_the_bar();
    asking.tell_to_close("Outro");
    let mut third = open_titled(&mut asking.koema_comp, "Terceira", "c");
    let mut screen = asking.koema_comp.lock_session();
    let mut effects = koema_comp::render::BackgroundEffects::default();
    render(&mut asking.koema_comp, &mut effects, &mut software_renderer());
    asking.koema_comp.roundtrip(&mut screen.client);
    let other = asking.koema_comp.window(&asking.other);
    for _ in 0..40 {
        asking.pass(1);
        asking.koema_comp.sync(&mut [&mut third]);
        assert!(
            !asking.window.asks_attention() && !other.asks_attention(),
            "locked"
        );
    }
    screen.lock.unlock_and_destroy();
    asking.koema_comp.roundtrip(&mut screen.client);
    asking.pass(2);
    assert!(has_focus(&asking.other), "the last one told");
    assert!(!other.asks_attention());
    assert!(asking.window.asks_attention(), "it waits for its turn");
}

/// The same for an X11 program, which says whose window the question is, or only what process it is of.
#[test]
fn an_x11_question_in_a_new_window_waits_for_a_pause_and_stays_in_front() {
    use common::x11::intern;
    use x11rb::{protocol::xproto::*, wrapper::ConnectionExt as _};
    let of_process = |conn: &x11rb::rust_connection::RustConnection, window: Window| {
        let pid = intern(conn, "_NET_WM_PID");
        conn.change_property32(PropMode::REPLACE, window, pid, AtomEnum::CARDINAL, &[4242])
            .unwrap();
    };
    let key = smithay::input::keyboard::Keycode::new(KEY_H_EVDEV + 8);
    for declared in [true, false] {
        let mut koema_comp = XHeadless::new();
        let mut list = koema_comp.connect_toplevel_list();
        open_bar(&mut koema_comp, &mut list);
        let app = koema_comp.open_x11_app_with("Notas", true, move |conn, window| of_process(conn, window));
        let mut other = open_titled(&mut koema_comp, "Outro", "b");
        koema_comp.sync(&mut [&mut other]);
        koema_comp.pump_until("the list to show it", |k| {
            k.roundtrip(&mut list);
            list.listed_titles().contains(&"Notas")
        });
        koema_comp.click(300.0, f64::from(OUTPUT_SIZE.1) - 10.0);
        koema_comp.roundtrip(&mut list);
        list.toplevel("Notas").handle.close();
        koema_comp.roundtrip(&mut list);
        // held, as the user types
        koema_comp.state.key(key, KeyState::Pressed, time());
        let parent = app.window;
        let question = koema_comp.open_x11_app_with("Pergunta", true, move |conn, window| {
            if declared {
                let of = AtomEnum::WM_TRANSIENT_FOR;
                conn.change_property32(PropMode::REPLACE, window, of, AtomEnum::WINDOW, &[parent])
                    .unwrap();
            }
            of_process(conn, window);
        });
        let window = koema_comp.x11_window(&question).unwrap();
        koema_comp.sync(&mut [&mut other]);
        assert!(has_focus(&other), "declared: {declared}");
        koema_comp.state.key(key, KeyState::Released, time());
        koema_comp.pump_until("it to come with the keyboard", |k| {
            k.state.focused_window().as_ref() == Some(&window)
        });
        let until = std::time::Instant::now() + Duration::from_millis(1500);
        koema_comp.pump_until("a while", |_| std::time::Instant::now() >= until);
        assert_eq!(
            koema_comp.state.focused_window().as_ref(),
            Some(&window),
            "declared: {declared}"
        );
        assert_eq!(
            koema_comp.stacking().last(),
            Some(&window),
            "declared: {declared}"
        );
    }
}

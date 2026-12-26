//! "Koema Comp sem tela": the list of open windows and their control through
//! `wlr-foreign-toplevel-management`, as a Barra de Tarefas uses it.

mod common;

use koema_comp::window::WindowElement;
use smithay::input::keyboard::Keycode;
use wayland_client::protocol::{wl_compositor, wl_seat::WlSeat, wl_surface::WlSurface};
use wayland_protocols::xdg::{
    dialog::v1::client::xdg_wm_dialog_v1::XdgWmDialogV1,
    shell::client::{xdg_toplevel, xdg_wm_base::XdgWmBase},
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1;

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
    let c = &parent.client;
    let compositor: wl_compositor::WlCompositor = c.bind(6);
    let wm_base: XdgWmBase = c.bind(6);
    let surface = compositor.create_surface(&c.qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &c.qh, ());
    let toplevel = xdg_surface.get_toplevel(&c.qh, ());
    toplevel.set_title("Pergunta".into());
    toplevel.set_parent(Some(&parent.toplevel));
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

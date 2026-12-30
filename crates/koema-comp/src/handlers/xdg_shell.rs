// Portions derived from Smithay's smallvil example (MIT, Copyright (c) 2017 Victor Berger and Victoria Brekenfeld); see LICENSES/MIT-smithay.txt

use std::time::Duration;

use smithay::{
    desktop::{
        PopupKeyboardGrab, PopupKind, PopupManager, PopupPointerGrab, PopupUngrabStrategy, Space, Window,
        find_popup_root_surface, layer_map_for_output,
    },
    input::{
        Seat,
        pointer::{Focus, GrabStartData as PointerGrabStartData},
    },
    output::Output,
    reexports::{
        wayland_protocols::xdg::shell::server::xdg_toplevel,
        wayland_server::{
            Resource,
            protocol::{wl_output::WlOutput, wl_seat, wl_surface::WlSurface},
        },
    },
    utils::{Point, Rectangle, SERIAL_COUNTER, Serial, Size},
    wayland::{
        seat::WaylandFocus,
        shell::xdg::{
            PopupSurface, PositionerState, ShellClient, ToplevelSurface, XdgShellHandler, XdgShellState,
            dialog::XdgDialogHandler,
        },
        xdg_activation::{
            XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData,
        },
        xdg_toplevel_tag::XdgToplevelTagHandler,
    },
};

use crate::{
    ClientState, State,
    focus::{By, KeyboardFocusTarget},
    grabs::{MoveSurfaceGrab, ResizeEdge, ResizeSurfaceGrab},
    window::WindowElement,
};

impl XdgShellHandler for State {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell_state
    }

    fn client_pong(&mut self, client: ShellClient) {
        self.wayland_client_is_there(&client);
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        smithay::wayland::compositor::add_pre_commit_hook::<Self, _>(
            surface.wl_surface(),
            |state, _, surface| state.hold_layout_commit(surface),
        );
        self.open_toplevel(surface);
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        self.undrawn.retain(|toplevel| *toplevel != surface);
        let window = self.window_for(surface.wl_surface());
        if let Some(window) = window.or_else(|| self.minimized_window(|w| w.toplevel() == Some(&surface))) {
            self.unmap_window(&window);
        } else if let Some(window) = self.window_in_sight(|w| w.toplevel() == Some(&surface)) {
            // one of an Área sliding away stays listed there until it shows, as when hidden
            self.window_closes(&window);
        }
    }

    fn app_id_changed(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_for(surface.wl_surface()) {
            self.rule_on_top_by_tag(&window);
        }
    }

    fn minimize_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_for(surface.wl_surface()) {
            self.last_press_may_have_taken(&window);
            self.minimize_window_by(&window, By::Itself);
        }
    }

    fn new_popup(&mut self, surface: PopupSurface, _positioner: PositionerState) {
        self.unconstrain_popup(&surface);
        let _ = self.popups.track_popup(PopupKind::Xdg(surface));
    }

    fn reposition_request(&mut self, surface: PopupSurface, positioner: PositionerState, token: u32) {
        surface.with_pending_state(|state| {
            let geometry = positioner.get_geometry();
            state.geometry = geometry;
            state.positioner = positioner;
        });
        self.unconstrain_popup(&surface);
        surface.send_repositioned(token);
    }

    fn move_request(&mut self, surface: ToplevelSurface, seat: wl_seat::WlSeat, serial: Serial) {
        let seat = Seat::from_resource(&seat).unwrap();
        if let Some(start_data) = check_grab(&seat, surface.wl_surface(), serial)
            && let Some(window) = self.window_for(surface.wl_surface())
        {
            self.start_move(window, start_data, serial);
        }
    }

    fn resize_request(
        &mut self,
        surface: ToplevelSurface,
        seat: wl_seat::WlSeat,
        serial: Serial,
        edges: xdg_toplevel::ResizeEdge,
    ) {
        let seat = Seat::from_resource(&seat).unwrap();
        if let Some(start_data) = check_grab(&seat, surface.wl_surface(), serial)
            && let Some(window) = self.window_for(surface.wl_surface())
        {
            self.start_resize(window, edges.into(), start_data, serial);
        }
    }

    /// A menu of a superfície ancorada closes on a click on another app or the background, and
    /// gets the keyboard, the bar's too though the bar does not ask for it: a menu that grabs
    /// wants the arrows, Enter and Esc (GTK grabs for every menu that closes on a click outside).
    // shortcut: grabs of windows' menus are ignored, so such a menu does not close on a click
    // outside it nor get the keyboard; implement them when apps' menus must behave
    fn grab(&mut self, surface: PopupSurface, seat: wl_seat::WlSeat, serial: Serial) {
        // locked, no menu takes the keyboard or the pointer from the lock screen
        if self.is_locked() {
            return;
        }
        let kind = PopupKind::Xdg(surface);
        let Some((_, layer)) = find_popup_root_surface(&kind)
            .ok()
            .and_then(|root| self.layer_for(&root))
        else {
            return;
        };
        // nor from another layer surface that has the keyboard to itself, or is about to again
        if self.prompt_wait.is_some() || self.exclusive_layer().is_some_and(|exclusive| exclusive != layer) {
            return;
        }
        let seat = Seat::<State>::from_resource(&seat).unwrap();
        let root = KeyboardFocusTarget::Surface(layer.wl_surface().clone());
        let Ok(mut grab) = self.popups.grab_popup(root, kind, &seat, serial) else {
            return;
        };
        // another grab under way, not the press that opened it nor its parent menu's, refuses it
        let keyboard = self.keyboard();
        let pointer = seat.get_pointer().unwrap();
        let previous = grab.previous_serial().unwrap_or(serial);
        let free = |grabbed: bool, has: &dyn Fn(Serial) -> bool| !grabbed || has(serial) || has(previous);
        if !free(keyboard.is_grabbed(), &|s| keyboard.has_grab(s))
            || !free(pointer.is_grabbed(), &|s| pointer.has_grab(s))
        {
            grab.ungrab(PopupUngrabStrategy::All);
            return;
        }
        self.let_the_keyboard_go();
        self.layer_takes_a_number(&layer);
        self.keep_window_to_give_back();
        keyboard.set_focus(self, grab.current_grab(), serial);
        // the bar's menu takes none: its grab, ended, would give the keyboard to the bar, and a
        // menu closing is when it goes back to the window (`popup_destroyed`)
        // shortcut: so the keyboard stays in the bar's first menu, not a nested one, and any
        // focus change (a new window, an Área switch, an activation) takes it from the menu,
        // which stays open; grab it too if the shell ever nests menus or that shows
        if layer.can_receive_keyboard_focus() {
            keyboard.set_grab(self, PopupKeyboardGrab::new(&grab), serial);
        }
        pointer.set_grab(self, PopupPointerGrab::new(&grab), serial, Focus::Keep);
        self.menu_opens(serial, grab);
    }

    /// A menu with the keyboard hands it to the surface it opened from, so that a Painel
    /// closing right after its menu still gives the keyboard back to the window; the bar's,
    /// which takes no keyboard, gives it back to the window itself.
    fn popup_destroyed(&mut self, surface: PopupSurface) {
        // the menu's grab ends now, not at the next loop's cleanup, so the focus may move
        self.popups.cleanup();
        let keyboard = self.keyboard();
        if keyboard.current_focus() != Some(KeyboardFocusTarget::Surface(surface.wl_surface().clone())) {
            return;
        }
        let parent = surface.get_parent_surface().filter(|parent| {
            self.popups.find_popup(parent).is_some()
                || self
                    .layer_for(parent)
                    .is_some_and(|(_, layer)| layer.can_receive_keyboard_focus())
        });
        match parent {
            Some(parent) => {
                let parent = KeyboardFocusTarget::Surface(parent);
                self.set_keyboard_focus(Some(parent), SERIAL_COUNTER.next_serial());
            }
            None => self.give_keyboard_back(),
        }
    }

    fn maximize_request(&mut self, surface: ToplevelSurface) {
        match self.window_for(surface.wl_surface()) {
            Some(window) => self.app_asks_maximized(&window),
            None if self.undrawn.contains(&surface) => {
                self.undrawn_asks(&surface, xdg_toplevel::State::Maximized, true, None);
            }
            // on a hidden Área de Trabalho: fitted when that one shows again
            None => surface.with_pending_state(|state| {
                state.states.set(xdg_toplevel::State::Maximized);
            }),
        }
    }

    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_for(surface.wl_surface()) {
            if window.is_maximized() {
                self.last_press_may_have_taken(&window);
            }
            self.set_maximized(&window, false);
        } else if self.undrawn.contains(&surface) {
            self.undrawn_asks(&surface, xdg_toplevel::State::Maximized, false, None);
        }
    }

    fn fullscreen_request(&mut self, surface: ToplevelSurface, output: Option<WlOutput>) {
        if let Some(window) = self.window_for(surface.wl_surface()) {
            let output = output.as_ref().and_then(Output::from_resource);
            self.set_fullscreen(&window, true, output);
        } else if self.undrawn.contains(&surface) {
            self.undrawn_asks(&surface, xdg_toplevel::State::Fullscreen, true, output);
        }
    }

    fn unfullscreen_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_for(surface.wl_surface()) {
            self.set_fullscreen(&window, false, None);
        } else if self.undrawn.contains(&surface) {
            self.undrawn_asks(&surface, xdg_toplevel::State::Fullscreen, false, None);
        }
    }
}

/// The mark of a token Koema Comp grants (see `XdgActivationHandler for State`): to whom, and its
/// number among the launches and the user's acts (see [`crate::turns`]).
#[derive(Clone)]
struct Granted {
    to: GrantedTo,
    turn: u64,
}

#[derive(Clone)]
enum GrantedTo {
    /// The Koema Shell, launching an app from the bar or the Menu Iniciar, on that monitor.
    Shell(Option<Output>),
    /// An app, with its last press.
    Press,
}

/// How long a token is good for after it was asked for, as in anvil.
pub(crate) const TOKEN_LIFETIME: Duration = Duration::from_secs(10);

/// How long an expired token is still known: it grants nothing, but says when a program that takes
/// long to open was launched, which may be before the user went elsewhere.
const TOKEN_KNOWN: Duration = Duration::from_secs(60);

/// An app asks for a window to be brought to the user: one run again for the window it has
/// open, one launched for its first, one whose link was clicked in another. Koema Comp grants a
/// token the Koema Shell asked for, for an app it launches, or one the asking app asked for
/// with the serial of the last click or key press it got, while that is the last press of all
/// (Firefox, at a click on its notification, first asks with the last key it got, however old). The Koema Shell's brings the window
/// to the Área de Trabalho the user is on; the app's takes the user to the window's.
/// Neither does once the user went elsewhere since it was asked for (see [`crate::turns`]).
/// A window the user told to close from the Barra may ask something first: any token says that it does
/// (see [`crate::told_to_close`]).
/// With any other token only a minimised window comes back, in its own Área de Trabalho: no
/// app pulls the user to another, and the window asks for the user's attention instead (the
/// Koema Shell shows it until the window gets the focus).
impl XdgActivationHandler for State {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.xdg_activation_state
    }

    fn token_created(&mut self, _: XdgActivationToken, data: XdgActivationTokenData) -> bool {
        // tokens no app used do not pile up
        self.xdg_activation_state
            .retain_tokens(|_, data| data.timestamp.elapsed() < TOKEN_KNOWN);
        if let Some(to) = self.grants(&data) {
            let granted = Granted {
                to,
                turn: self.turns.next(),
            };
            data.user_data.insert_if_missing(|| granted);
        }
        // kept when not granted too: a minimised window's own request brings it back
        true
    }

    fn request_activation(
        &mut self,
        token: XdgActivationToken,
        data: XdgActivationTokenData,
        surface: WlSurface,
    ) {
        self.xdg_activation_state.remove_token(&token);
        let granted = data.user_data.get::<Granted>().cloned();
        let window = self
            .listed_windows()
            .into_iter()
            .map(|(window, _)| window)
            .find(|w| w.wl_surface().as_deref() == Some(&surface));
        // the token a window was launched with does not undo the rule that sent it elsewhere
        let Some(window) = window.filter(|w| !w.sent_by_rule_since(data.timestamp)) else {
            return;
        };
        let valid = granted.is_some() && data.timestamp.elapsed() < TOKEN_LIFETIME;
        if !valid && self.told_window_asks(&window) {
            return;
        }
        let turn = granted.as_ref().map(|granted| granted.turn);
        let takes = self.uses_token(&window, turn, valid);
        let to = granted.filter(|_| valid).map(|granted| granted.to);
        if let Some(GrantedTo::Shell(_)) = to {
            self.window_launched(&window, token.as_str());
        }
        if self.waits_for_its_turn(&window) {
            return;
        }
        match to.filter(|_| takes) {
            // a single-instance app launched again comes to the user, who stays where they are
            Some(GrantedTo::Shell(output)) => self.bring_to_user(&window, output),
            Some(GrantedTo::Press) => self.activate_on_request(&window, true),
            // no focus given: the user is told to look at it instead
            None => {
                self.activate_on_request(&window, false);
                self.window_asks_attention(&window);
            }
        }
    }
}

impl State {
    /// A token asked for by the Koema Shell, or by an app with the serial of the last button or
    /// key press Koema Comp delivered to it.
    fn grants(&self, data: &XdgActivationTokenData) -> Option<GrantedTo> {
        let client = data.client_id.clone()?;
        let data_of_client = self
            .display_handle
            .backend_handle()
            .get_client_data(client)
            .ok()?;
        let data_of_client = data_of_client.downcast_ref::<ClientState>()?;
        if data_of_client.is_koema_shell {
            return Some(GrantedTo::Shell(self.launch_output(data)));
        }
        let last_press = *data_of_client.last_press.lock().unwrap();
        data.serial
            .as_ref()
            // the app's last press, and nothing pressed anywhere since
            .is_some_and(|(serial, _)| Some(*serial) == last_press && last_press == self.last_press)
            .then_some(GrantedTo::Press)
    }

    /// The monitor a launch from the Koema Shell comes from, as it asks for the token: that of
    /// the shell's surface it names, or of the Painel with the keyboard (the Menu Iniciar), or
    /// the one under the pointer (on the bar clicked).
    fn launch_output(&self, data: &XdgActivationTokenData) -> Option<Output> {
        let surface = data.surface.clone();
        let surface = surface.or_else(|| Some(self.focused_layer()?.wl_surface().clone()));
        match surface.and_then(|surface| self.layer_for(&surface)) {
            Some((output, _)) => Some(output),
            None => self.space.output_under(self.pointer_location()).next().cloned(),
        }
    }
}

fn check_grab(
    seat: &Seat<State>,
    surface: &WlSurface,
    serial: Serial,
) -> Option<PointerGrabStartData<State>> {
    let pointer = seat.get_pointer()?;

    // Check that this surface has a click grab.
    if !pointer.has_grab(serial) {
        return None;
    }

    let start_data = pointer.grab_start_data()?;

    let (focus, _) = start_data.focus.as_ref()?;
    // If the focus was for a different surface, ignore the request.
    if !focus
        .surface()
        .is_some_and(|focus| focus.id().same_client_as(&surface.id()))
    {
        return None;
    }

    Some(start_data)
}

/// Should be called on `WlSurface::commit`
pub fn handle_commit(popups: &mut PopupManager, space: &Space<WindowElement>, surface: &WlSurface) {
    // Handle toplevel commits.
    if let Some(toplevel) = window_for(space, surface).and_then(|w| w.toplevel().cloned())
        && !toplevel.is_initial_configure_sent()
    {
        toplevel.send_configure();
    }

    // Handle popup commits.
    popups.commit(surface);
    if let Some(popup) = popups.find_popup(surface) {
        match popup {
            PopupKind::Xdg(ref xdg) => {
                if !xdg.is_initial_configure_sent() {
                    // NOTE: This should never fail as the initial configure is always
                    // allowed.
                    xdg.send_configure().expect("initial configure failed");
                }
            }
            PopupKind::InputMethod(ref _input_method) => {}
        }
    }
}

/// The window whose main surface is `surface`, a Wayland or an X11 one.
pub(crate) fn window_for(space: &Space<WindowElement>, surface: &WlSurface) -> Option<WindowElement> {
    space
        .elements()
        .find(|w| w.wl_surface().as_deref() == Some(surface))
        .cloned()
}

impl State {
    /// A window opens for `toplevel`: a new one, or one whose app took its picture away before.
    fn open_toplevel(&mut self, toplevel: ToplevelSurface) -> WindowElement {
        let window = WindowElement(Window::new_wayland_window(toplevel));
        let location = self.new_window_location();
        self.space.map_element(window.clone(), location, false);
        self.window_opens(&window);
        self.takes_a_number(&window);
        self.tile_new_window(&window);
        // the login screen alone gets the keyboard now, the others at their first picture
        // (one drawn again has its picture already, and a rule may still send it elsewhere)
        if self.login_mode {
            self.focus_window(Some(window.clone()), SERIAL_COUNTER.next_serial(), By::Turn);
        }
        window
    }

    /// `surface` was committed. A toplevel that loses its picture is unmapped, as xdg-shell has
    /// it: its window goes as one that closes. Then it is configured once more when its app asks,
    /// and is a new window at its next picture: with none it would have the keyboard unseen.
    pub(crate) fn toplevel_drawn(&mut self, surface: &WlSurface, was_drawn: bool, drawn: bool) {
        if let Some(index) = self.undrawn.iter().position(|t| t.wl_surface() == surface) {
            if drawn {
                let toplevel = self.undrawn.remove(index);
                let (maximized, fullscreen, output) = toplevel.with_pending_state(|state| {
                    let has = |asked| state.states.contains(asked);
                    (
                        has(xdg_toplevel::State::Maximized),
                        has(xdg_toplevel::State::Fullscreen),
                        state.fullscreen_output.clone(),
                    )
                });
                let window = self.open_toplevel(toplevel);
                // asked again now that there is a window to put in its place
                if maximized {
                    self.app_asks_maximized(&window);
                }
                if fullscreen {
                    let output = output.as_ref().and_then(Output::from_resource);
                    self.set_fullscreen(&window, true, output);
                }
                self.rule_on_top_by_tag(&window);
                self.tile_at_first_commit(&window);
            } else if !self.undrawn[index].is_initial_configure_sent() {
                self.undrawn[index].send_configure();
            }
        } else if was_drawn && !drawn {
            let of_surface = |w: &WindowElement| w.toplevel().is_some_and(|t| t.wl_surface() == surface);
            let window = (self.window_for(surface).filter(of_surface))
                .or_else(|| self.minimized_window(of_surface))
                .or_else(|| self.take_hidden(of_surface));
            let Some((window, toplevel)) = window.and_then(|w| Some((w.clone(), w.toplevel()?.clone())))
            else {
                return;
            };
            crate::grabs::resize_grab::end_resize_of(self, &window);
            self.unmap_window(&window);
            self.decorate_again(&toplevel);
            self.undrawn.push(toplevel);
            // the pointer focus goes to what is under it now
            self.pointer_motion(self.pointer_location(), smithay::backend::input::InputTime::now());
        }
    }

    /// The app of `toplevel`, which has no picture now, asks for it to be maximised or in tela
    /// cheia (`asked`), or not to be: it is told at once, with the size, and its window opens so at
    /// its next picture. `output` is the monitor it names; else the one it would open on.
    fn undrawn_asks(
        &mut self,
        toplevel: &ToplevelSurface,
        asked: xdg_toplevel::State,
        on: bool,
        output: Option<WlOutput>,
    ) {
        toplevel.with_pending_state(|state| {
            if on {
                state.states.set(asked);
            } else {
                state.states.unset(asked);
            }
            if asked == xdg_toplevel::State::Fullscreen {
                state.fullscreen_output = output;
            }
        });
        let named = toplevel.with_pending_state(|state| state.fullscreen_output.clone());
        let named = named.as_ref().and_then(Output::from_resource);
        let opens_on = self.space.output_under(self.pointer_location()).next();
        let opens_on = opens_on.or(self.space.outputs().next()).cloned();
        let monitor = named.filter(|named| self.space.outputs().any(|o| o == named));
        let bar = crate::frame::pending_title_bar_height(toplevel);
        let whole = (monitor.or(opens_on.clone())).and_then(|output| self.space.output_geometry(&output));
        let usable = opens_on.map(|output| self.usable_area(&output).size - (0, bar).into());
        toplevel.with_pending_state(|state| {
            state.size = if state.states.contains(xdg_toplevel::State::Fullscreen) {
                whole.map(|whole| whole.size)
            } else if state.states.contains(xdg_toplevel::State::Maximized) {
                usable
            } else {
                None
            };
        });
        if toplevel.is_initial_configure_sent() {
            toplevel.send_pending_configure();
        }
    }

    fn window_for(&self, surface: &WlSurface) -> Option<WindowElement> {
        window_for(&self.space, surface)
    }

    /// Moves `window` with the pointer until the grab's button is released.
    pub(crate) fn start_move(
        &mut self,
        window: WindowElement,
        start_data: PointerGrabStartData<State>,
        serial: Serial,
    ) {
        let initial_window_location = self.space.element_location(&window).unwrap();
        self.tile_dragged(&window);
        let grab = MoveSurfaceGrab {
            start_data,
            window,
            initial_window_location,
            divide: None,
            released_at: None,
        };
        self.seat
            .get_pointer()
            .unwrap()
            .set_grab(self, grab, serial, Focus::Clear);
    }

    /// Resizes `window` from `edges` with the pointer until the grab's button is released; not
    /// one of a layout, whose size is its rectangle's (the divide beside it resizes it).
    pub(crate) fn start_resize(
        &mut self,
        window: WindowElement,
        edges: ResizeEdge,
        start_data: PointerGrabStartData<State>,
        serial: Serial,
    ) {
        if window.is_tiled() {
            return;
        }
        let initial_window_location = self.space.element_location(&window).unwrap();
        // content sizes: what is asked of the app
        let initial_window_size = window.0.geometry().size;
        if let Some(toplevel) = window.toplevel() {
            toplevel.with_pending_state(|state| {
                state.states.set(xdg_toplevel::State::Resizing);
            });
            toplevel.send_pending_configure();
        }

        let grab = ResizeSurfaceGrab::start(
            start_data,
            window,
            edges,
            Rectangle::new(initial_window_location, initial_window_size),
        );
        self.seat
            .get_pointer()
            .unwrap()
            .set_grab(self, grab, serial, Focus::Clear);
    }

    /// The open menus of the windows are put again, now that the Koema Shell reserves another part
    /// of a monitor: only those whose program asked to be told (`set_reactive`), as GTK's do.
    pub(crate) fn place_open_menus_again(&self) {
        let windows = self.space.elements().filter_map(|window| window.toplevel());
        let menus = windows.flat_map(|of| PopupManager::popups_for_surface(of.wl_surface()));
        // a menu before its submenus, which go by where it is sent
        for (popup, _) in menus.collect::<Vec<_>>().into_iter().rev() {
            let PopupKind::Xdg(popup) = popup else { continue };
            let reactive =
                popup.with_committed_state(|state| state.is_some_and(|state| state.positioner.reactive));
            if reactive {
                self.unconstrain_popup(&popup);
                let _ = popup.send_pending_configure();
            }
        }
    }

    pub(crate) fn unconstrain_popup(&self, popup: &PopupSurface) {
        let Ok(root) = find_popup_root_surface(&PopupKind::Xdg(popup.clone())) else {
            return;
        };
        // kept on the monitor of the window or superfície ancorada it belongs to; the positioner
        // is relative to the content, below a window's title bar
        let window = self.window_for(&root);
        let place = match &window {
            Some(window) => self
                .output_of(window)
                .and_then(|output| self.space.output_geometry(&output))
                .map(|output_geo| {
                    let location = self.space.element_location(window).unwrap();
                    (output_geo, location + Point::from((0, window.title_bar_height())))
                }),
            None => self.layer_for(&root).and_then(|(output, layer)| {
                let output_geo = self.space.output_geometry(&output)?;
                let layer_loc = layer_map_for_output(&output).layer_geometry(&layer)?.loc;
                Some((output_geo, output_geo.loc + layer_loc))
            }),
        };
        let Some((output_geo, content_loc)) = place else {
            return;
        };

        // The target geometry for the positioner should be relative to its parent's geometry, so
        // we will compute that here.
        // It is by where each parent was last sent, which its program may not have answered yet.
        let mut parent_loc = content_loc;
        let mut parent = popup.get_parent_surface();
        while let Some(PopupKind::Xdg(of)) = parent.and_then(|parent| self.popups.find_popup(&parent)) {
            parent_loc += of.with_pending_state(|state| state.geometry.loc);
            parent = of.get_parent_surface();
        }
        let from_parent = |mut target: Rectangle<i32, _>| {
            target.loc -= parent_loc;
            target
        };
        // a window's menu is kept off what the Koema Shell reserves, where it would be covered; a
        // window in tela cheia covers the bar itself, and its menu has the whole monitor
        let free = (window.as_ref().and_then(|window| self.output_of(window)))
            .filter(|output| self.fullscreen_on(output) != window)
            .map(|output| from_parent(self.usable_area(&output)));
        // whoever is sent a window alone is sent its rectangle: a menu is kept in it, in the part
        // the user sees too, to be whole in the picture
        let shared = window
            .filter(|window| self.ext_session_open_on_window(window))
            .and_then(|window| {
                let location = self.space.element_location(&window)?;
                Rectangle::new(location, window.geometry().size).intersection(output_geo)
            })
            .map(from_parent)
            // the menu of one that was not put in there stays by its item
            .filter(|shared| {
                let parent = (popup.get_parent_surface()).and_then(|parent| self.popups.find_popup(&parent));
                let Some(PopupKind::Xdg(parent)) = parent else {
                    return true;
                };
                let put = parent.with_committed_state(|state| state.map(|state| state.geometry.size));
                put.is_none_or(|size| shared.contains_rect(Rectangle::from_size(size)))
            });
        let monitor = from_parent(output_geo);

        popup.with_pending_state(|state| {
            let asked = state.positioner.rect_size;
            // one that does not fit there, or would be left with less than half of itself, is no
            // use to who opened it: it goes where it goes with nothing shared
            let inside = shared
                .map(|shared| (shared, state.positioner.get_unconstrained_geometry(shared)))
                .filter(|(shared, put)| {
                    shared.contains_rect(*put) && put.size.w * 2 >= asked.w && put.size.h * 2 >= asked.h
                })
                // off what the Koema Shell reserves too, as far as it can be, so that the user sees more
                // of it, unless that makes it smaller for whoever is sent the window
                .map(|(shared, put)| {
                    free.and_then(|free| free.intersection(shared))
                        .map(|seen| state.positioner.get_unconstrained_geometry(seen))
                        .filter(|higher| {
                            shared.contains_rect(*higher)
                                && higher.size.w >= put.size.w
                                && higher.size.h >= put.size.h
                        })
                        .unwrap_or(put)
                });
            state.geometry = match inside {
                Some(put) => put,
                // one that does not fit there still has the least of it covered, unless that
                // takes more of it off the monitor
                None => {
                    let whole = state.positioner.get_unconstrained_geometry(monitor);
                    let area = |size: Size<i32, _>| i64::from(size.w) * i64::from(size.h);
                    let off = |put: Rectangle<i32, _>| {
                        area(put.size) - put.intersection(monitor).map_or(0, |seen| area(seen.size))
                    };
                    free.map(|free| state.positioner.get_unconstrained_geometry(free))
                        .filter(|put| off(*put) <= off(whole))
                        .unwrap_or(whole)
                }
            };
        });
    }
}

// the hint of each toplevel is kept by Smithay and read when a window is to get the keyboard
impl XdgDialogHandler for State {}

impl XdgToplevelTagHandler for State {
    fn set_tag(&mut self, toplevel: xdg_toplevel::XdgToplevel, _tag: String) {
        let surface = (self.xdg_shell_state.toplevel_surfaces().iter())
            .find(|t| t.xdg_toplevel() == &toplevel)
            .map(|t| t.wl_surface().clone());
        if let Some(window) = surface.and_then(|s| self.window_for(&s)) {
            self.rule_on_top_by_tag(&window);
        }
    }
}

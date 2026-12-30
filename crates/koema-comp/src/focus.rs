// Portions derived from Smithay's anvil example (MIT, Copyright (c) 2017 Victor Berger and Victoria Brekenfeld); see LICENSES/MIT-smithay.txt

//! Who has the keyboard: a window, or a surface of the Koema Shell, a superfície ancorada
//! that asks for it (a Painel) or a menu of a superfície ancorada (a Painel's or the bar's).

use std::{borrow::Cow, cell::Cell, time::Duration};

use smithay::{
    backend::{
        input::{InputTime, KeyState},
        renderer::utils::with_renderer_surface_state,
    },
    desktop::{LayerSurface, PopupKind, find_popup_root_surface, layer_map_for_output},
    input::{
        Seat,
        keyboard::{KeyboardTarget, KeysymHandle, ModifiersState},
    },
    output::Output,
    reexports::wayland_server::{Resource, backend::ClientId, protocol::wl_surface::WlSurface},
    utils::{IsAlive, SERIAL_COUNTER, Serial},
    wayland::{
        compositor::with_states,
        seat::WaylandFocus,
        shell::wlr_layer::{KeyboardInteractivity, Layer},
    },
};

use crate::{State, tiling::front_in_sight, turns::Held, window::WindowElement};

#[derive(Debug, Clone, PartialEq)]
pub enum KeyboardFocusTarget {
    Window(WindowElement),
    /// A layer surface or a menu opened from one.
    Surface(WlSurface),
}

impl From<PopupKind> for KeyboardFocusTarget {
    fn from(popup: PopupKind) -> Self {
        KeyboardFocusTarget::Surface(popup.wl_surface().clone())
    }
}

/// The pointer side of a popup grab, whose root is always a layer surface.
impl From<KeyboardFocusTarget> for WlSurface {
    fn from(target: KeyboardFocusTarget) -> Self {
        match target {
            KeyboardFocusTarget::Surface(surface) => surface,
            // shortcut: an X11 window not yet associated has no surface; popup grabs are only
            // taken for layer surfaces, so this is unreachable until window menus get them
            KeyboardFocusTarget::Window(window) => {
                window.wl_surface().expect("a window's surface").into_owned()
            }
        }
    }
}

impl From<KeyboardFocusTarget> for crate::pointer_focus::PointerFocusTarget {
    fn from(target: KeyboardFocusTarget) -> Self {
        WlSurface::from(target).into()
    }
}

impl IsAlive for KeyboardFocusTarget {
    fn alive(&self) -> bool {
        match self {
            KeyboardFocusTarget::Window(window) => window.alive(),
            KeyboardFocusTarget::Surface(surface) => surface.alive(),
        }
    }
}

impl WaylandFocus for KeyboardFocusTarget {
    fn wl_surface(&self) -> Option<Cow<'_, WlSurface>> {
        match self {
            KeyboardFocusTarget::Window(window) => window.wl_surface(),
            KeyboardFocusTarget::Surface(surface) => Some(Cow::Borrowed(surface)),
        }
    }
}

impl KeyboardTarget<State> for KeyboardFocusTarget {
    fn enter(&self, seat: &Seat<State>, data: &mut State, keys: Vec<KeysymHandle<'_>>, serial: Serial) {
        match self {
            KeyboardFocusTarget::Window(w) => KeyboardTarget::enter(w, seat, data, keys, serial),
            KeyboardFocusTarget::Surface(s) => KeyboardTarget::enter(s, seat, data, keys, serial),
        }
    }

    fn leave(&self, seat: &Seat<State>, data: &mut State, serial: Serial) {
        match self {
            KeyboardFocusTarget::Window(w) => KeyboardTarget::leave(w, seat, data, serial),
            KeyboardFocusTarget::Surface(s) => KeyboardTarget::leave(s, seat, data, serial),
        }
    }

    fn key(
        &self,
        seat: &Seat<State>,
        data: &mut State,
        key: KeysymHandle<'_>,
        state: KeyState,
        serial: Serial,
        time: InputTime,
    ) {
        match self {
            KeyboardFocusTarget::Window(w) => KeyboardTarget::key(w, seat, data, key, state, serial, time),
            KeyboardFocusTarget::Surface(s) => KeyboardTarget::key(s, seat, data, key, state, serial, time),
        }
    }

    fn modifiers(&self, seat: &Seat<State>, data: &mut State, modifiers: ModifiersState, serial: Serial) {
        match self {
            KeyboardFocusTarget::Window(w) => KeyboardTarget::modifiers(w, seat, data, modifiers, serial),
            KeyboardFocusTarget::Surface(s) => KeyboardTarget::modifiers(s, seat, data, modifiers, serial),
        }
    }
}

/// Why the keyboard goes to a window, or to none: said by whoever moves it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum By {
    /// The user clicked on the window.
    Click,
    /// The user chose it in any other way: a shortcut, the switcher, a bar, a command.
    User,
    /// Its turn came: it opened, or its app brought it with a token Koema Comp granted.
    Turn,
    /// Koema Comp itself, as when the window that had it closes: nobody asked.
    Itself,
}

/// Who has the keyboard as the monitors are about to change.
pub(crate) struct InUse {
    /// The active window; with the session locked, the one from before.
    pub(crate) window: Option<WindowElement>,
    /// With the session locked, what gets the keyboard at the unlock.
    pub(crate) at_unlock: Option<KeyboardFocusTarget>,
    /// There was a monitor.
    lit: bool,
}

/// How long the keyboard is kept from everyone for a prompt its program may be making again.
const PROMPT_WAIT: Duration = Duration::from_secs(1);

/// How long at most, keys going on, after the Koema Shell died with its prompt up.
const DEATH_WAIT: Duration = Duration::from_secs(10);

/// A prompt that had the keyboard to itself went because the monitors changed (GTK's layer shell
/// library destroys such a surface and makes it again) or because the Koema Shell died: the keys
/// typed meanwhile, the rest of a password, are nobody's.
pub(crate) struct PromptWait {
    /// Whose next prompt ends it; nobody's once the program died.
    client: Option<ClientId>,
    until: Duration,
    /// The Koema Shell died, and whoever types a password goes on: each key makes it last
    /// [`PROMPT_WAIT`] more, up to this time.
    at_most: Option<Duration>,
}

impl PromptWait {
    /// It lasts its whole time again from `now` on.
    fn again(&mut self, now: Duration) {
        let until = now + PROMPT_WAIT;
        self.until = self.at_most.map_or(until, |at_most| until.min(at_most));
    }
}

struct Made {
    /// On the monotonic clock; or when it was last waited for.
    at: Cell<Duration>,
    /// Its program named the monitor it is on.
    on_a_monitor: bool,
    /// Told as it is made: a program that died is nobody's.
    of_the_shell: bool,
}

/// The window a monitor took the keyboard from as it went, until it is seen again.
pub(crate) struct Owed {
    window: WindowElement,
    /// The window that got the keyboard in its stead; with another one the user chose since.
    given: Option<WindowElement>,
    /// Every monitor went, as with a KVM switch: they come back one by one, and the window does
    /// not lose the keyboard to one whose monitor came first.
    pub(crate) all_went: bool,
    /// The user was since at the window that has the keyboard, which no monitor coming back later
    /// takes it from; it is still owed here if that one closes.
    pub(crate) used: bool,
}

impl State {
    /// Who has the keyboard, or had it as the session was locked.
    pub(crate) fn in_use(&self) -> InUse {
        let at_unlock = self.is_locked().then(|| self.focus_at_unlock()).flatten();
        let window = match &at_unlock {
            _ if !self.is_locked() => self.active_window(),
            Some(KeyboardFocusTarget::Window(window)) => Some(window.clone()),
            Some(KeyboardFocusTarget::Surface(_)) => self.focus_before_layer.clone(),
            None => None,
        };
        InUse {
            window,
            at_unlock,
            lit: self.space.outputs().next().is_some(),
        }
    }

    /// [`in_use`](Self::in_use), the window alone.
    pub(crate) fn window_in_use(&self) -> Option<WindowElement> {
        self.in_use().window
    }

    pub(crate) fn has_in_sight(&self, window: &WindowElement) -> bool {
        self.space.elements().any(|w| w == window)
    }

    /// The front window of the Área de Trabalho `output` shows, to take the keyboard.
    pub(crate) fn front_window_on(&self, output: &Output) -> Option<WindowElement> {
        let on_it = |w: &&WindowElement| {
            !w.is_override_redirect() && self.output_of(&self.root_of(w)).as_ref() == Some(output)
        };
        let front = front_in_sight(self.space.elements().filter(on_it), |w| self.hidden_in_stack(w));
        front.filter(WindowElement::has_picture)
    }

    /// The window that gets the keyboard as one of `output` leaves the screen: the front one
    /// there or, with none, the front one of the other monitors, which the user sees too.
    pub(crate) fn front_window_near(&self, output: Option<&Output>) -> Option<WindowElement> {
        output
            .and_then(|output| self.front_window_on(output))
            .or_else(|| {
                let windows = self.space.elements().filter(|w| !w.is_override_redirect());
                front_in_sight(windows, |w| self.hidden_in_stack(w)).filter(WindowElement::has_picture)
            })
    }

    /// The keyboard goes to `window` or, off screen by now, to the front window of the
    /// pointer's monitor or, with none there, of the others, until its own is back.
    pub(crate) fn focus_or_front(&mut self, window: Option<WindowElement>) {
        let gone = window.clone().filter(|w| !self.has_in_sight(w));
        let focus = match &gone {
            Some(_) => {
                let here = self.space.output_under(self.pointer_location()).next().cloned();
                self.front_window_near(here.as_ref())
            }
            None => window,
        };
        self.focus_window(focus, SERIAL_COUNTER.next_serial(), By::Itself);
        if let Some(window) = gone.filter(IsAlive::alive) {
            self.focus_owed = Some(Owed {
                window,
                given: self.focused_window(),
                all_went: self.space.outputs().next().is_none(),
                used: false,
            });
        }
    }

    /// After the monitors changed: the pointer is put back on one, and the keyboard focus
    /// stays on a Painel still shown, or else on the window that had it `before`, if it is
    /// still on screen, or else goes to the front window of the pointer's monitor. One whose
    /// monitor took the keyboard from it gets it as it comes back, unless another has it, not
    /// counting one that only came back sooner. With the session locked the same window has it
    /// at the unlock.
    pub(crate) fn settle_focus_and_pointer(&mut self, mut before: InUse) {
        // one that closed behind the lock is still what the unlock would give it to
        before.window = before.window.filter(IsAlive::alive);
        self.pointer_motion(self.pointer_location(), InputTime::now());
        let mut owed = self.focus_owed.take().filter(|owed| owed.window.alive());
        if let Some(owed) = &mut owed {
            // closed since, it keeps the keyboard from nobody
            owed.given = owed.given.take().filter(IsAlive::alive);
        }
        let owed = owed.filter(|owed| owed.given == before.window);
        let back = (owed.as_ref())
            .filter(|owed| (owed.all_went || owed.given.is_none()) && self.has_in_sight(&owed.window))
            .map(|owed| owed.window.clone());
        // with no monitor no window had it: the one its Área de Trabalho gave it to keeps it
        let shown = match before.window {
            None if !before.lit => self.window_in_use().filter(IsAlive::alive),
            _ => None,
        };
        let changed = shown.or(back);
        if self.is_locked() {
            let away = (before.window.as_ref()).is_some_and(|window| !self.has_in_sight(window));
            self.lock.all_went = away && (self.lock.all_went || self.space.outputs().next().is_none());
            let window = changed.map(KeyboardFocusTarget::Window);
            self.set_keyboard_focus(window.or(before.at_unlock), SERIAL_COUNTER.next_serial());
        } else if self.focused_layer().is_none() || self.focused_layer() == self.exclusive_layer() {
            // only a Painel on a monitor still plugged in is found; one with the keyboard to itself
            // keeps it, and the window is the one it goes to after
            self.focus_before_layer = None;
            let under = self.layer_before_layer.take();
            self.focus_or_front(changed.or(before.window));
            // a Painel waiting under it still comes first
            self.layer_before_layer = under;
        }
        // the one used last, if its own monitor went too, comes before the one from before it
        let newer = self.focus_owed.is_some();
        let owed = owed.filter(|owed| !self.has_in_sight(&owed.window) && !(owed.used && newer));
        if let Some(mut owed) = owed {
            owed.given = self.window_in_use();
            owed.all_went |= !owed.used && self.space.outputs().next().is_none();
            self.focus_owed = Some(owed);
        }
    }

    /// The window with the keyboard focus; none while a Painel or one of its menus has it.
    pub fn focused_window(&self) -> Option<WindowElement> {
        match self.keyboard_focus() {
            Some(KeyboardFocusTarget::Window(window)) => Some(window),
            _ => None,
        }
    }

    /// The window shown as active: the one with the keyboard or, while a Painel has it, the
    /// one it gives it back to, which stays activated meanwhile.
    pub(crate) fn active_window(&self) -> Option<WindowElement> {
        match self.focused_layer() {
            Some(_) => self
                .focus_before_layer
                .clone()
                .filter(|window| self.space.elements().any(|w| w == window)),
            // nor while a prompt that had it is waited for
            None if self.prompt_wait.is_some() => {
                self.focus_before_layer.clone().filter(|w| self.has_in_sight(w))
            }
            None => self.focused_window(),
        }
    }

    /// The layer surface with the keyboard focus, itself or through one of its menus.
    pub(crate) fn focused_layer(&self) -> Option<LayerSurface> {
        match &self.turns.held {
            Some(Held { to: Some((target, _)), .. }) => self.layer_of(target.as_ref()),
            _ => self.layer_of(self.keyboard().current_focus().as_ref()),
        }
    }

    /// Whether `layer` has the keyboard itself, not a menu of it.
    fn keyboard_on(&self, layer: &LayerSurface) -> bool {
        self.keyboard().current_focus() == Some(KeyboardFocusTarget::Surface(layer.wl_surface().clone()))
    }

    /// The layer surface `target` is, or is a menu of.
    pub(crate) fn layer_of(&self, target: Option<&KeyboardFocusTarget>) -> Option<LayerSurface> {
        let Some(KeyboardFocusTarget::Surface(surface)) = target else {
            return None;
        };
        let root = self
            .popups
            .find_popup(surface)
            .and_then(|popup| find_popup_root_surface(&popup).ok())
            .unwrap_or_else(|| surface.clone());
        self.layer_for(&root).map(|(_, layer)| layer)
    }

    /// The layer surface that has the keyboard to itself while it is shown, as the window that
    /// asks an administrator's password does: on the Top or Overlay layer, with exclusive keyboard
    /// interactivity. Of several, the Koema Shell's, so that none takes a password from it, then
    /// one on the Overlay layer, then the newest.
    // shortcut: on different monitors "the newest" is the one of the last monitor; keep when each
    // was shown if two such surfaces are ever used at once
    pub(crate) fn exclusive_layer(&self) -> Option<LayerSurface> {
        let on = |output: &Output| {
            let map = layer_map_for_output(output);
            let layers = map.layers().filter(|layer| {
                // its program may destroy the surface and keep the layer object
                layer.alive()
                    && matches!(layer.layer(), Layer::Top | Layer::Overlay)
                    && layer.cached_state().keyboard_interactivity == KeyboardInteractivity::Exclusive
                    && Self::layer_showing(layer)
            });
            layers.cloned().collect::<Vec<_>>()
        };
        self.space
            .outputs()
            .flat_map(on)
            .max_by_key(|layer| (Self::of_the_shell(layer), layer.layer() == Layer::Overlay))
    }

    fn of_the_shell(layer: &LayerSurface) -> bool {
        (layer.wl_surface().client()).is_some_and(|client| crate::koema_shell::is_koema_shell(&client))
    }

    /// Whether the Koema Shell's window that asks a password, an administrator's or a key's, is up:
    /// the only surface of its that has the keyboard to itself.
    pub(crate) fn password_window_up(&self) -> bool {
        self.exclusive_layer().is_some_and(|layer| Self::of_the_shell(&layer))
    }

    /// Who gets the keyboard when `target` is to: with a layer surface that has it to itself, that
    /// one, and `target` is who it goes to when that one leaves.
    pub(crate) fn unless_exclusive(
        &mut self,
        target: Option<KeyboardFocusTarget>,
    ) -> Option<KeyboardFocusTarget> {
        let exclusive = self.exclusive_layer();
        if let Some(wait) = &self.prompt_wait {
            let client = |layer: &LayerSurface| layer.wl_surface().client().map(|client| client.id());
            if exclusive.is_none() || exclusive.as_ref().and_then(client) != wait.client {
                match target {
                    Some(KeyboardFocusTarget::Surface(surface)) => self.layer_before_layer = Some(surface),
                    Some(KeyboardFocusTarget::Window(window)) => self.focus_before_layer = Some(window),
                    None => {}
                }
                return None;
            }
            self.prompt_wait = None;
        }
        let Some(exclusive) = exclusive else {
            return target;
        };
        if self.focused_layer().as_ref() != Some(&exclusive) {
            // a Painel's open menu would refuse it the keyboard
            self.keyboard().unset_grab(self);
        }
        if self.layer_of(target.as_ref()).as_ref() == Some(&exclusive) {
            return target;
        }
        self.layer_before_layer = None;
        match target {
            Some(KeyboardFocusTarget::Surface(surface)) => self.layer_before_layer = Some(surface),
            Some(KeyboardFocusTarget::Window(window)) => self.focus_before_layer = Some(window),
            None => self.focus_before_layer = None,
        }
        // one of its menus may have it
        (self.keyboard().current_focus())
            .filter(|focus| self.layer_of(Some(focus)).as_ref() == Some(&exclusive))
            .or_else(|| Some(KeyboardFocusTarget::Surface(exclusive.wl_surface().clone())))
    }

    /// `layer` was committed. When it starts showing on the Top or Overlay layer and asks for
    /// the keyboard, it gets it; when it stops showing, it gives the keyboard back.
    pub(crate) fn layer_committed(&mut self, layer: &LayerSurface) {
        let showing =
            with_renderer_surface_state(layer.wl_surface(), |s| s.buffer().is_some()).unwrap_or(false);
        let was_showing = with_states(layer.wl_surface(), |states| {
            states
                .data_map
                .get_or_insert(|| Showing(Cell::new(false)))
                .0
                .replace(showing)
        });
        if showing && !was_showing {
            self.panel_shows(layer);
        }
        let interactive = layer.can_receive_keyboard_focus();
        // whether it asked for the keyboard at its last commit: a bar that starts asking is told
        // from one that asked already
        let was_asking = with_states(layer.wl_surface(), |states| {
            states
                .data_map
                .get_or_insert(|| Asking(Cell::new(false)))
                .0
                .replace(interactive)
        });
        let focused = self.focused_layer().as_ref() == Some(layer);
        if showing && was_showing && interactive && !focused && self.taskbar_may_take(layer) {
            // the taskbar gesture: a shown taskbar asks for the keyboard
            self.layer_takes_a_number(layer);
            self.keep_window_to_give_back();
            let target = KeyboardFocusTarget::Surface(layer.wl_surface().clone());
            self.set_keyboard_focus(Some(target), SERIAL_COUNTER.next_serial());
            self.redraw_queued = true;
        } else if showing
            && interactive
            && !focused
            && self.island_may_take(layer, interactive && !was_asking)
        {
            // the Ilha gesture, or the next bar of the Ilha taking the keyboard from the one before
            self.layer_takes_a_number(layer);
            self.keep_window_to_give_back();
            let target = KeyboardFocusTarget::Surface(layer.wl_surface().clone());
            self.set_keyboard_focus(Some(target), SERIAL_COUNTER.next_serial());
            self.redraw_queued = true;
        } else if showing && !interactive && self.keyboard_on(layer) {
            // it lets the keyboard go; in a menu of it, it goes back to the window as that closes
            self.leave_layer(layer);
        }
        // it asked for the keyboard to itself once shown
        let exclusive = !self.is_locked()
            && self.focused_layer().as_ref() != Some(layer)
            && self.exclusive_layer().as_ref() == Some(layer);
        if exclusive
            || showing
                && !was_showing
                && layer.can_receive_keyboard_focus()
                && matches!(layer.layer(), Layer::Top | Layer::Overlay)
        {
            self.layer_takes_a_number(layer);
            // a Painel that takes the keyboard from a bar of the Ilha remembers the bar
            self.layer_before_layer = self
                .focused_layer()
                .filter(|held| held.namespace() == "koema-island" && layer.namespace() != "koema-island")
                .map(|held| held.wl_surface().clone());
            self.keep_window_to_give_back();
            let target = KeyboardFocusTarget::Surface(layer.wl_surface().clone());
            self.set_keyboard_focus(Some(target), SERIAL_COUNTER.next_serial());
            self.redraw_queued = true;
        } else if !showing && was_showing {
            self.panel_hides(layer);
            self.layer_gone(layer);
        }
    }

    /// Whether `layer` is a taskbar of the Koema Shell told, within the last second, to give its
    /// taskbar the keyboard; once.
    fn taskbar_may_take(&mut self, layer: &LayerSurface) -> bool {
        let Some((client, at)) = self.taskbar_keyboard_asked.clone() else {
            return false;
        };
        let mine = smithay::reexports::wayland_server::Resource::client(layer.wl_surface())
            .is_some_and(|c| c.id() == client);
        let recent = crate::animation::monotonic_now().saturating_sub(at) < std::time::Duration::from_secs(1);
        if mine && recent && layer.namespace() == "koema-taskbar" {
            self.taskbar_keyboard_asked = None;
            return true;
        }
        false
    }

    /// Whether the bar of the Ilha `layer`, which asks for the keyboard and has not got it, may
    /// have it: within the last second of the Koema Shell's being told the Ilha gesture, once; or
    /// when it `started` asking while another bar of the same client's Ilha has the keyboard.
    fn island_may_take(&mut self, layer: &LayerSurface, started: bool) -> bool {
        if layer.namespace() != "koema-island" {
            return false;
        }
        let client_of = |layer: &LayerSurface| {
            smithay::reexports::wayland_server::Resource::client(layer.wl_surface()).map(|c| c.id())
        };
        let mine = client_of(layer);
        if let Some((client, at)) = self.island_keyboard_asked.clone() {
            let recent =
                crate::animation::monotonic_now().saturating_sub(at) < std::time::Duration::from_secs(1);
            if recent && Some(client) == mine {
                self.island_keyboard_asked = None;
                return true;
            }
        }
        started
            && self
                .focused_layer()
                .is_some_and(|held| held.namespace() == "koema-island" && client_of(&held) == mine)
    }

    /// `layer`, which has the keyboard, lets it go or goes. A Painel opened from a bar of the
    /// Ilha gives it back to the bar, and one that had it to itself gives it to the Painel opened
    /// meanwhile, if that is still shown and still asks for it; anything else gives it to the
    /// window that had it.
    pub(crate) fn leave_layer(&mut self, layer: &LayerSurface) {
        if layer.namespace() == "koema-island" {
            self.layer_before_layer = None;
        }
        self.keyboard_to_who_had_it();
    }

    /// The Painel or bar that had the keyboard before a layer surface gets it back or, with none,
    /// the window.
    fn keyboard_to_who_had_it(&mut self) {
        let bar = self
            .layer_before_layer
            .take()
            .filter(IsAlive::alive)
            .and_then(|surface| self.layer_for(&surface).map(|(_, bar)| bar))
            .filter(|bar| bar.can_receive_keyboard_focus() && Self::layer_showing(bar));
        match bar {
            Some(bar) => {
                let target = KeyboardFocusTarget::Surface(bar.wl_surface().clone());
                self.set_keyboard_focus(Some(target), SERIAL_COUNTER.next_serial());
                self.redraw_queued = true;
            }
            None => self.give_keyboard_back(),
        }
    }

    /// `layer` is being destroyed: it shows no more, whatever its last commit was.
    pub(crate) fn layer_closes(&mut self, layer: &LayerSurface) {
        with_states(layer.wl_surface(), |states| {
            if let Some(showing) = states.data_map.get::<Showing>() {
                showing.0.set(false);
            }
        });
        self.layer_gone(layer);
    }

    /// Whether `layer` had a buffer at its last commit.
    pub(crate) fn layer_showing(layer: &LayerSurface) -> bool {
        with_states(layer.wl_surface(), |states| {
            states.data_map.get::<Showing>().is_some_and(|s| s.0.get())
        })
    }

    /// `layer` hides or goes away: if it or its menu has the keyboard, it is given back.
    pub(crate) fn layer_gone(&mut self, layer: &LayerSurface) {
        if self.focused_layer().as_ref() != Some(layer) {
            return;
        }
        if !self.wait_for_prompt(layer) {
            self.leave_layer(layer);
        }
    }

    /// The monitors changed: the programs with a prompt may make it again.
    pub(crate) fn monitors_changed(&mut self) {
        let now = self.origins_now();
        self.monitors_changed_at = Some(now);
        if let Some(wait) = &mut self.prompt_wait {
            wait.again(now);
        }
    }

    /// A key went down: after the Koema Shell died with its prompt up, whoever was typing still is.
    pub(crate) fn typed_while_waiting(&mut self) {
        let now = self.origins_now();
        if let Some(wait) = self.prompt_wait.as_mut().filter(|wait| wait.at_most.is_some()) {
            wait.again(now);
        }
    }

    /// The layer surface `surface` was just made, `on_a_monitor` its program named or on any.
    pub(crate) fn layer_made(&self, surface: &WlSurface, on_a_monitor: bool) {
        let at = Cell::new(self.origins_now());
        let of_the_shell = (surface.client()).is_some_and(|client| crate::koema_shell::is_koema_shell(&client));
        with_states(surface, |states| {
            states
                .data_map
                .insert_if_missing(|| Made { at, on_a_monitor, of_the_shell })
        });
    }

    /// Whether the program of `layer` named the monitor it is on: it goes with it.
    pub(crate) fn named_its_monitor(layer: &LayerSurface) -> bool {
        with_states(layer.wl_surface(), |states| {
            states
                .data_map
                .get::<Made>()
                .is_some_and(|made| made.on_a_monitor)
        })
    }

    /// If `layer`, going with the keyboard, had it to itself and goes because the monitors changed
    /// (just now or, of the Koema Shell, since it was made, however late that is) or because the
    /// Koema Shell died, nobody has the keyboard until its program shows the next one or a while
    /// passes. Whether it is so.
    pub(crate) fn wait_for_prompt(&mut self, layer: &LayerSurface) -> bool {
        let to_itself = matches!(layer.layer(), Layer::Top | Layer::Overlay)
            && layer.cached_state().keyboard_interactivity == KeyboardInteractivity::Exclusive;
        if !to_itself {
            return false;
        }
        let now = self.origins_now();
        let client = layer.wl_surface().client().map(|client| client.id());
        // once: it may be only hidden, and shown again later
        let made = with_states(layer.wl_surface(), |states| {
            (states.data_map.get::<Made>()).map(|made| (made.at.replace(now), made.of_the_shell))
        });
        let (made, of_the_shell) = made.unwrap_or((now, false));
        // a window the Koema Shell closes itself goes while it is still there
        let died = of_the_shell && client.is_none();
        let for_the_monitors = self
            .monitors_changed_at
            .is_some_and(|changed| now < changed + PROMPT_WAIT || of_the_shell && made < changed);
        if !died && !for_the_monitors {
            return false;
        }
        self.prompt_wait = Some(PromptWait {
            client,
            until: now + PROMPT_WAIT,
            at_most: died.then_some(now + DEATH_WAIT),
        });
        self.let_the_keyboard_go();
        let keyboard = self.keyboard();
        // one of its menus
        keyboard.unset_grab(self);
        keyboard.set_focus(self, None, SERIAL_COUNTER.next_serial());
        self.sync_pointer_constraint();
        self.redraw_queued = true;
        true
    }

    /// The prompt waited for did not come in time: the keyboard goes where it would have gone.
    pub(crate) fn end_prompt_wait_when_due(&mut self) {
        let now = self.origins_now();
        if self.prompt_wait.take_if(|wait| now >= wait.until).is_some() {
            self.keyboard_to_who_had_it();
        }
    }

    /// The keyboard goes to a surface of the Koema Shell: the window that has it is the one to
    /// give it back to. From one of its surfaces to another, that window stays. With the session
    /// locked, both have it only from the unlock on.
    pub(crate) fn keep_window_to_give_back(&mut self) {
        // it is kept already
        if self.prompt_wait.is_some() {
            return;
        }
        let focus = match self.is_locked() {
            true => self.focus_at_unlock(),
            false => self.keyboard_focus(),
        };
        self.focus_before_layer = match focus {
            Some(KeyboardFocusTarget::Surface(_)) => return,
            Some(KeyboardFocusTarget::Window(window)) => Some(window),
            None => None,
        };
    }

    /// The user is at the window that has the keyboard, if one has it.
    pub(crate) fn window_used(&mut self) {
        if self.focused_window().is_some()
            && let Some(owed) = &mut self.focus_owed
        {
            owed.used = true;
            owed.all_went = false;
        }
    }

    /// The window that had the keyboard before a surface of the Koema Shell took it gets it
    /// back; if that one left the screen meanwhile, the front window of its monitor does, as
    /// when it closes.
    pub(crate) fn give_keyboard_back(&mut self) {
        self.layer_before_layer = None;
        let window = self.focus_before_layer.take().and_then(|window| {
            if self.has_in_sight(&window) {
                return Some(window);
            }
            // minimised, or on an Área de Trabalho not shown
            let area = self.workspace_of(&window);
            let mut monitors = self.workspaces.iter();
            let its = monitors.find(|(_, w)| w.list.iter().any(|w| Some(w.id) == area));
            self.front_window_near(its.map(|(output, _)| output))
        });
        self.focus_window(window, SERIAL_COUNTER.next_serial(), By::Itself);
        self.redraw_queued = true;
    }
}

/// Whether a layer surface had a buffer at its last commit.
struct Showing(Cell<bool>);

/// Whether a layer surface asked for the keyboard at its last commit.
struct Asking(Cell<bool>);

//! Whose turn it is to take the keyboard: a new window takes it at its first picture, never before,
//! and only if the user did not go elsewhere since it was launched.
//!
//! Every window gets a number as it is made, and every launch token as it is asked for; the window
//! that uses the token has the token's. Every act of the user takes a number too, and raises the
//! floor to it: a window whose number is below the floor came too late, and opens behind the one
//! in use asking for attention. A window that takes the keyboard raises the floor to its own
//! number, so that of several the last one asked for has it, whichever draws first.
//!
//! The floor only rises. The one exception is undoing how a first picture was judged, when the
//! token that says when the program was launched comes right after it (see [`TOKEN_AFTER_PICTURE`]).

use std::{cell::Cell, time::Duration};

use smithay::{
    backend::renderer::utils::with_renderer_surface_state,
    desktop::{LayerSurface, PopupGrab},
    output::Output,
    reexports::wayland_server::{Resource, backend::ClientId, protocol::wl_surface::WlSurface},
    utils::{IsAlive, SERIAL_COUNTER, Serial},
    wayland::{compositor::with_states, seat::WaylandFocus},
};

use crate::{
    State,
    focus::{By, KeyboardFocusTarget},
    pointer_focus::PointerFocusTarget,
    tiling::Area,
    window::WindowElement,
};

/// How long after its first picture a window's token may still say it was launched before the user
/// went elsewhere. Kate, Konsole and Electron used the one they were launched with before the
/// picture, by a few milliseconds or by microseconds (those they use after it are their own, never
/// granted); with every core busy a program took up to 92 ms from its window to its picture, so
/// one held up between the two has this long. Later, the user may be reading it.
const TOKEN_AFTER_PICTURE: Duration = Duration::from_millis(100);

#[derive(Default)]
pub(crate) struct Turns {
    /// The last number given; each is given once.
    last: u64,
    /// A window whose number is below it does not take the keyboard from another.
    floor: u64,
    /// The floor was raised by a click on a window of this client: it does not count against the
    /// client's other windows, as the main one of the splash clicked.
    clicked: Option<ClientId>,
    /// The windows whose first picture came since the last time round the event loop.
    drawn: Vec<WindowElement>,
    /// The window that gets the keyboard once what holds it ends: a drag, a menu, the choice of a
    /// screenshot's area, the window switcher. With the floor as it was noted: another by then, and
    /// the user went elsewhere.
    noted: Option<(WindowElement, u64)>,
    /// The one noted ended a monóculo: it is seen once the layout stops waiting for the others.
    ends_monocle: bool,
    /// The last menu opened, and the serial of its grabs, which outlive it until the next event.
    menu: Option<(Serial, PopupGrab<State>)>,
    opened: Option<Opened>,
    /// The keyboard is about to move more than once: it goes at the end, once (see
    /// [`State::hold_the_keyboard`]).
    pub(crate) held: Option<Held>,
}

/// Where the keyboard goes once it is let go: nowhere else, if nobody asked.
#[derive(Default)]
pub(crate) struct Held {
    pub(crate) to: Option<(Option<KeyboardFocusTarget>, Serial)>,
    /// The windows are to be told which one looks active.
    pub(crate) look: bool,
}

/// The last window that took the keyboard at its first picture, and what was so before it.
struct Opened {
    window: WindowElement,
    at: Duration,
    /// The floor it left; another by now, and the user or another window came after it.
    floor: u64,
    before: Before,
}

struct Before {
    floor: u64,
    clicked: Option<ClientId>,
    noted: Option<(WindowElement, u64)>,
    /// The window in use, and what had the keyboard: it, or a Painel over it.
    window: Option<WindowElement>,
    focus: Option<KeyboardFocusTarget>,
    /// The monóculo it ended.
    monocle: Option<(Area, WindowElement)>,
}

/// The number of a window, or of a layer surface since it last opened with the keyboard.
struct Turn(Cell<u64>);

impl Turns {
    pub(crate) fn next(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    fn of(window: &WindowElement) -> u64 {
        window.user_data().get::<Turn>().map_or(0, |turn| turn.0.get())
    }

    fn set(window: &WindowElement, turn: u64) {
        window
            .user_data()
            .get_or_insert(|| Turn(Cell::new(0)))
            .0
            .set(turn);
    }

    fn raise_floor(&mut self, to: u64) {
        if to > self.floor {
            self.floor = to;
            self.clicked = None;
        }
    }

    /// The user is at the keyboard or the mouse: how the last first picture was judged stands.
    pub(crate) fn used(&mut self) {
        self.opened = None;
    }
}

fn client_of(window: &WindowElement) -> Option<ClientId> {
    Some(window.toplevel()?.wl_surface().client()?.id())
}

impl WindowElement {
    /// There is something to see of it. An X11 window counts as drawn: XWayland shows it by itself,
    /// black where its app drew nothing yet.
    // shortcut: one with no title bar and a see-through background is unseen till its app draws; look
    // at its pixels or wait for its first damage if one that takes the keyboard unseen shows
    pub(crate) fn has_picture(&self) -> bool {
        self.toplevel().is_none_or(|toplevel| {
            with_renderer_surface_state(toplevel.wl_surface(), |s| s.buffer().is_some()).unwrap_or(false)
        })
    }
}

impl State {
    /// `window` is new, or an X11 app brings it, which has no token to say since when: it has the
    /// newest number.
    pub(crate) fn takes_a_number(&mut self, window: &WindowElement) {
        Turns::set(window, self.turns.next());
    }

    /// `window` was minimised: if it has not drawn yet, it does not wait for the keyboard any more.
    pub(crate) fn loses_its_turn(&self, window: &WindowElement) {
        if !window.has_picture() {
            Turns::set(window, 0);
        }
    }

    /// `layer` is about to take the keyboard, not from a menu of its own.
    pub(crate) fn layer_takes_a_number(&mut self, layer: &LayerSurface) {
        if self.focused_layer().as_ref() != Some(layer) {
            // the keyboard goes elsewhere: how the last first picture was judged stands
            self.turns.used();
            let turn = self.turns.next();
            with_states(layer.wl_surface(), |states| {
                states.data_map.get_or_insert(|| Turn(Cell::new(0))).0.set(turn);
            });
        }
    }

    /// The login screen has the keyboard as it is made: there is no other window to keep it for.
    pub(crate) fn cannot_be_seen(&self, window: &WindowElement) -> bool {
        !self.login_mode && !window.has_picture()
    }

    /// The newest window on `output`, but for `except`, still to draw and take the keyboard.
    pub(crate) fn waiting_on(
        &self,
        output: &Output,
        except: Option<&WindowElement>,
    ) -> Option<WindowElement> {
        self.space
            .elements()
            .filter(|w| Some(*w) != except && self.cannot_be_seen(w) && Turns::of(w) >= self.turns.floor)
            .filter(|w| self.output_of(w).as_ref() == Some(output))
            .max_by_key(|w| Turns::of(w))
            .cloned()
    }

    /// The keyboard is about to be given to `window`, or to none. False when it stays where it is:
    /// `window` cannot be seen yet, or something holds the keyboard.
    pub(crate) fn may_give_focus(&mut self, window: Option<&WindowElement>, by: By) -> bool {
        let unseen = window.is_some_and(|w| self.cannot_be_seen(w));
        match by {
            By::Click | By::User => {
                let turn = self.turns.next();
                self.turns.raise_floor(turn);
                if by == By::Click {
                    self.turns.clicked = window.and_then(client_of);
                }
                if let Some(window) = window.filter(|_| unseen) {
                    Turns::set(window, turn);
                }
            }
            By::Turn if !unseen => {
                self.turns.raise_floor(window.map_or(0, Turns::of));
                if self.keyboard_held() {
                    self.turns.noted = window.map(|w| (w.clone(), self.turns.floor));
                    return false;
                }
            }
            By::Turn | By::Itself => {}
        }
        !unseen
    }

    /// A menu opened, and has the pointer and maybe the keyboard by the grabs of `serial`.
    pub(crate) fn menu_opens(&mut self, serial: Serial, grab: PopupGrab<State>) {
        self.turns.menu = Some((serial, grab));
    }

    /// The menu whose grab has the pointer, ended or not: one closed by Esc has it still, until
    /// the pointer is said to be somewhere again.
    pub(crate) fn menu_with_the_pointer(&self) -> Option<&PopupGrab<State>> {
        let (serial, menu) = self.turns.menu.as_ref()?;
        (self.seat.get_pointer()?.has_grab(*serial)).then_some(menu)
    }

    /// Whether `target` is of the program of the menu that last had the pointer.
    pub(crate) fn of_the_menus_program(&self, target: &PointerFocusTarget) -> bool {
        (self.turns.menu.as_ref())
            .and_then(|(_, menu)| menu.current_grab())
            .and_then(|of| of.wl_surface().map(|surface| surface.id()))
            .is_some_and(|of| target.same_client_as(&of))
    }

    /// The keyboard is not to move now: a drag or a button held, a menu, the choice of a
    /// screenshot's area, the window switcher; or a new window that has ended a monóculo and is not
    /// seen yet.
    pub(crate) fn keyboard_held(&self) -> bool {
        let closed = self
            .turns
            .menu
            .as_ref()
            .filter(|(_, menu)| menu.has_ended())
            .map(|(serial, _)| *serial);
        let (keyboard, pointer) = (self.keyboard(), self.seat.get_pointer().unwrap());
        !self.is_locked()
            && (self.turns.ends_monocle && self.layout_wait.is_some()
                || self.switcher.is_some()
                || self.choosing_area()
                || keyboard.is_grabbed() && !closed.is_some_and(|serial| keyboard.has_grab(serial))
                || pointer.is_grabbed() && !closed.is_some_and(|serial| pointer.has_grab(serial)))
    }

    /// A Painel opened after `window` was launched has the keyboard, and keeps it. The window that
    /// asks an administrator's password has its own rule (see
    /// [`unless_exclusive`](Self::unless_exclusive)).
    pub(crate) fn painel_holds_against(&self, window: &WindowElement) -> bool {
        self.opened_after(self.focused_layer().as_ref(), Turns::of(window))
    }

    fn opened_after(&self, layer: Option<&LayerSurface>, turn: u64) -> bool {
        let opened = |layer: &LayerSurface| {
            with_states(layer.wl_surface(), |states| {
                states.data_map.get::<Turn>().map_or(0, |turn| turn.0.get())
            })
        };
        layer
            .filter(|layer| Some(*layer) != self.exclusive_layer().as_ref())
            .is_some_and(|layer| opened(layer) > turn)
    }

    /// The first picture of the toplevel of `surface` came. It is judged when Koema Comp has read
    /// all that came with it (see [`settle_turns`](Self::settle_turns)).
    pub(crate) fn first_picture(&mut self, surface: &WlSurface) {
        let of_surface = |w: &&WindowElement| w.toplevel().is_some_and(|t| t.wl_surface() == surface);
        if !self.login_mode
            && let Some(window) = self.space.elements().find(of_surface)
        {
            self.turns.drawn.push(window.clone());
        }
    }

    /// After each dispatch: the windows that drew first since the last one take the keyboard or
    /// not, and one that waited for the end of what held it gets it.
    pub(crate) fn settle_turns(&mut self) {
        self.hold_the_keyboard();
        self.judge_turns();
        self.let_the_keyboard_go();
    }

    fn judge_turns(&mut self) {
        for window in std::mem::take(&mut self.turns.drawn) {
            // sent to another Área by a rule, or gone
            if self.has_in_sight(&window) {
                self.opens(&window);
            }
        }
        if !self.keyboard_held() {
            let noted = self.noted();
            let passed_over = self.turns.noted.take().map(|(window, _)| window);
            self.turns.ends_monocle = false;
            if let Some(window) = noted {
                self.takes_keyboard(&window);
            } else if let Some(window) = passed_over {
                let used = self.window_in_use();
                if !self.has_in_sight(&window) {
                    // it closed: a modal dialog it kept from the keyboard is in front of its parent
                    if let Some(front) = used.as_ref().map(|used| self.modal_front(used))
                        && used.as_ref() != Some(&front)
                    {
                        if self.focused_layer().is_some() {
                            self.focus_before_layer = Some(front); // the Painel keeps it
                        } else {
                            self.focus_window(Some(front), SERIAL_COUNTER.next_serial(), By::Itself);
                        }
                    }
                } else if used.as_ref() != Some(&window) {
                    self.window_asks_attention(&window);
                }
            }
        }
    }

    /// From here to [`let_the_keyboard_go`](Self::let_the_keyboard_go) the keyboard only looks given:
    /// no app hears of one that passes by.
    pub(crate) fn hold_the_keyboard(&mut self) {
        self.turns.held.get_or_insert_default();
    }

    /// The keyboard goes to the last one it was given to since it was held, if it was.
    pub(crate) fn let_the_keyboard_go(&mut self) {
        let Some(held) = self.turns.held.take() else {
            return;
        };
        if held.look {
            self.tell_who_looks_active();
        }
        if let Some((target, serial)) = held.to {
            self.keyboard().set_focus(self, target, serial);
            self.sync_pointer_constraint();
        }
    }

    /// The window that gets the keyboard once what holds it ends, unless the user went elsewhere.
    pub(crate) fn noted(&self) -> Option<WindowElement> {
        let (window, floor) = self.turns.noted.clone()?;
        (floor == self.turns.floor && self.has_in_sight(&window)).then_some(window)
    }

    /// Whether `window` may take the keyboard from `in_use`, the window in use.
    fn may_take(&self, window: &WindowElement, in_use: Option<&WindowElement>) -> bool {
        self.may_take_at(self.turns.floor, self.turns.clicked.as_ref(), window, in_use)
    }

    /// The same with the floor at `floor`, raised by a click on a window of `clicked`, if any.
    fn may_take_at(
        &self,
        floor: u64,
        clicked: Option<&ClientId>,
        window: &WindowElement,
        in_use: Option<&WindowElement>,
    ) -> bool {
        Turns::of(window) >= floor
            || clicked.is_some() && clicked == client_of(window).as_ref()
            // nobody types anywhere; or it is there already, or its modal dialog is to be
            || in_use.is_none_or(|used| used == window || self.modal_front(used) == *window)
    }

    /// The window that is to be in use once what holds the keyboard ends, or the one in use.
    fn noted_or_in_use(&self) -> Option<WindowElement> {
        self.noted().or_else(|| self.window_in_use())
    }

    /// `window`, on screen, has its first picture.
    fn opens(&mut self, window: &WindowElement) {
        let behind = !self.may_take(window, self.noted_or_in_use().as_ref());
        if self.question_opens(window, behind) {
            return self.left_behind(window);
        }
        let in_use = self.in_use();
        let mut before = Before {
            floor: self.turns.floor,
            clicked: self.turns.clicked.clone(),
            noted: self.turns.noted.clone(),
            focus: in_use
                .at_unlock
                .or_else(|| self.keyboard_focus().filter(|_| !self.is_locked())),
            window: in_use.window,
            monocle: None,
        };
        before.monocle = self.takes_keyboard(window);
        self.turns.opened = Some(Opened {
            window: window.clone(),
            at: self.origins_now(),
            floor: self.turns.floor,
            before,
        });
    }

    /// `window` gets the keyboard, its turn come, or is noted to get it. A new one of a layout
    /// ends the monóculo, which is returned: it is shown with the others.
    fn takes_keyboard(&mut self, window: &WindowElement) -> Option<(Area, WindowElement)> {
        let new = !self.focus_history.contains(window);
        let ended = (new && !self.keyboard_held())
            .then(|| self.end_monocle_over(window))
            .flatten();
        self.turns.ends_monocle |= ended.is_some();
        self.focus_window(Some(window.clone()), SERIAL_COUNTER.next_serial(), By::Turn);
        if new && self.turns.noted.as_ref().is_none_or(|(noted, _)| noted != window) {
            self.nudge_screen_reader_for_window(window);
        }
        ended
    }

    /// `window` came too late: it opens right behind the window in use, or to be, whichever is in
    /// front, and asks for attention. The modal dialog of that one opens in front of it, and so does
    /// a window kept on top.
    pub(crate) fn left_behind(&mut self, window: &WindowElement) {
        let used = self.window_in_use();
        let front = [self.noted(), used.clone()]
            .into_iter()
            .flatten()
            .map(|w| self.root_of(&w))
            .max_by_key(|w| self.space.elements().position(|other| other == w));
        if let Some(active) = front.filter(|active| active != window) {
            // from the front to right in front of the other, and that one in front of it
            self.space.raise_element_above(window, &active, false);
            let its_dialog =
                |used: WindowElement| self.root_of(&used) == active && self.modal_front(&used) == *window;
            if !used.clone().is_some_and(its_dialog) {
                self.space.raise_element_above(&active, window, false);
            }
            self.raise_kept_on_top(used.as_ref());
            self.redraw_queued = true;
        }
        self.window_asks_attention(window);
    }

    /// `window` waits for its first picture, or for it to be judged: until then its number may
    /// change and nothing else happens.
    pub(crate) fn waits_for_its_turn(&self, window: &WindowElement) -> bool {
        self.has_in_sight(window) && (self.cannot_be_seen(window) || self.turns.drawn.contains(window))
    }

    /// The app of `window` uses a token, asked for at the number `turn` if Koema Comp granted it
    /// then, and still `valid` or not. Whether the window may have the keyboard for it.
    pub(crate) fn uses_token(&mut self, window: &WindowElement, turn: Option<u64>, valid: bool) -> bool {
        let opened = self.turns.opened.take_if(|opened| opened.window == *window);
        let Some(turn) = turn else {
            return false;
        };
        let now = self.origins_now();
        let floor = self.turns.floor;
        let has = [self.window_in_use(), self.noted()].contains(&Some(window.clone()));
        let undone = opened.filter(|opened| {
            has && now.saturating_sub(opened.at) <= TOKEN_AFTER_PICTURE && opened.floor == floor
        });
        // an expired one gives no right, but says since when the program was coming; one that has
        // the keyboard, or waits for it, is not sent back for an older launch
        let own = Turns::of(window);
        if valid && turn > own || turn < own && (undone.is_some() || !has) {
            Turns::set(window, turn);
        }
        if let Some(opened) = undone {
            self.judge_again(window, opened.before);
        }
        valid && self.may_take(window, self.noted_or_in_use().as_ref())
    }

    /// `window` took the keyboard at its first picture, and its token, used right after, gives it
    /// another number: it ends as if the token had come first. Nothing moves, and no app is told
    /// anything, when the window would have taken it all the same.
    fn judge_again(&mut self, window: &WindowElement, mut before: Before) {
        let turn = Turns::of(window);
        // what closed or hid since the picture has nothing to get back
        before.window = before.window.filter(|w| self.has_in_sight(w));
        before.noted = before
            .noted
            .filter(|(w, floor)| *floor == before.floor && self.has_in_sight(w));
        before.focus = before.focus.filter(|focus| {
            self.layer_of(Some(focus)).is_some_and(|layer| {
                // its program may destroy the surface and keep the layer object
                layer.alive() && Self::layer_showing(&layer) && layer.can_receive_keyboard_focus()
            })
        });
        let noted = before.noted.as_ref().map(|(window, _)| window);
        let in_use = noted.or(before.window.as_ref());
        let takes = self.may_take_at(before.floor, before.clicked.as_ref(), window, in_use);
        let painel = self.layer_of(before.focus.as_ref());
        let painel_keeps = self.focused_layer() != painel && self.opened_after(painel.as_ref(), turn);
        self.turns.floor = before.floor;
        self.turns.clicked = before.clicked;
        if takes && !painel_keeps {
            self.turns.raise_floor(turn);
            if let Some((_, floor)) = self.turns.noted.as_mut().filter(|(noted, _)| noted == window) {
                *floor = self.turns.floor;
            }
            return;
        }
        self.turns.noted = before.noted;
        if !takes {
            self.turns.ends_monocle = false;
            if let Some((area, monocle)) = before.monocle {
                self.monocle_again(&area, monocle);
            }
        }
        if self.window_in_use().as_ref() == Some(window) {
            let serial = SERIAL_COUNTER.next_serial();
            if let Some(painel @ KeyboardFocusTarget::Surface(_)) = before.focus {
                // straight to it: no window hears of a keyboard that only passes by
                if !takes && self.may_give_focus(before.window.as_ref(), By::Itself) {
                    self.show_focus(before.window.as_ref(), true, By::Itself);
                }
                self.focus_before_layer = before.window;
                self.set_keyboard_focus(Some(painel), serial);
            } else {
                self.focus_window(before.window, serial, By::Itself);
            }
        }
        self.opens(window);
        self.turns.used(); // once
    }
}

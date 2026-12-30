//! The windows the user told to close from the Barra de Tarefas. One that stays open may be asking
//! something, which is to be decided at once: it comes to the front with the keyboard, even if the user
//! went to another window since, once they stop typing.
//!
//! A program says nowhere that it asks. It is taken to when its window is still open after it answered
//! a ping sent right after the close: it heard of the close by then. A program that hangs answers none,
//! and its window stays where it is.
//!
//! Until the window comes it is asked to close once only: some programs take a second request as the
//! answer to a question the user has not seen yet.

use std::time::Duration;

use smithay::{
    utils::{SERIAL_COUNTER, Serial},
    wayland::shell::xdg::ShellClient,
    xwayland::X11Surface,
};

use crate::{
    State,
    focus::{By, KeyboardFocusTarget},
    handlers::xdg_shell::TOKEN_LIFETIME,
    window::WindowElement,
};

/// No key for this long is a pause in typing.
const PAUSE: Duration = Duration::from_millis(500);
/// The most a window waits for a pause; after it, it comes all the same.
const AT_MOST: Duration = Duration::from_secs(3);
/// From the answer to the ping: the program answers it as it reads it, and may close the window a
/// little later in the same go.
const SETTLE: Duration = Duration::from_millis(250);
/// From the close, for an X11 program that knows no ping.
const WITHOUT_PING: Duration = Duration::from_millis(500);
/// A press this soon after the window came was aimed at what was there before.
const UNSEEN: Duration = Duration::from_millis(500);
/// Of several told by one press, the last one told comes first: the others wait this long to know
/// whether it asks.
const UNDECIDED: Duration = Duration::from_millis(750);

#[derive(Default)]
pub(crate) struct ToldToClose {
    windows: Vec<Told>,
    came: Option<Came>,
    last_key: Option<Duration>,
}

struct Told {
    /// The one told to close, or the one its program opened to ask.
    window: WindowElement,
    closed: WindowElement,
    at: Duration,
    /// The press that told it: the same for all those of one "Fechar todas as janelas".
    by: Option<Serial>,
    pinged: bool,
    /// Since when it is taken to ask.
    asks: Option<Duration>,
    /// Since when nothing but typing holds it.
    free: Option<Duration>,
}

/// The last window that came: until it closes or the user leaves it, those told before it, or by the
/// same press, wait for their turn.
struct Came {
    window: WindowElement,
    closed: WindowElement,
    /// Until when a press on it was aimed at what was there before.
    unseen: Duration,
    told: Duration,
    by: Option<Serial>,
    /// No key reaches it until a pause, counted from its arrival too.
    deaf: bool,
}

impl State {
    /// Asks `window` to close; `told`, the user told it to from the list. One told before is not asked
    /// again until the user has it in front, but told again it comes before the others.
    pub(crate) fn ask_to_close(&mut self, window: &WindowElement, told: bool) {
        let now = self.origins_now();
        let typing = self.typing(now);
        let is = |one: &WindowElement, closed: &WindowElement| one == window || closed == window;
        let just_came =
            |came: &Came| is(&came.window, &came.closed) && (came.deaf && typing || now < came.unseen);
        if self.told.came.as_ref().is_some_and(just_came) {
            return;
        }
        let before = self
            .told
            .windows
            .iter()
            .position(|told| is(&told.window, &told.closed));
        if let Some(place) = before {
            if told {
                let again = self.told.windows.remove(place);
                self.told.windows.push(Told {
                    at: now,
                    by: self.last_press,
                    // the others of the same press are told in a moment
                    asks: again.asks.map(|_| now + SETTLE),
                    ..again
                });
            }
            return;
        }
        if told {
            self.told.last_key = None; // the user has left what they were typing for the list
            self.told.windows.push(Told {
                window: window.clone(),
                closed: window.clone(),
                at: now,
                by: self.last_press,
                pinged: false,
                asks: None,
                free: None,
            });
        }
        window.close();
        if told {
            self.ping_told_to_close(window);
        }
    }

    /// Asks the program of `window`, which was just asked to close it, whether it is there.
    fn ping_told_to_close(&mut self, window: &WindowElement) {
        let serial = SERIAL_COUNTER.next_serial();
        // one still to be answered does for this window too: the answer is given a while to settle
        let pinged = match (window.toplevel(), window.x11_surface()) {
            (Some(toplevel), _) => toplevel.client().send_ping(serial).is_ok() || toplevel.alive(),
            (_, Some(surface)) => !matches!(
                surface.send_ping(u32::from(serial).max(1)),
                Err(smithay::xwayland::xwm::PingError::NotSupported)
            ),
            _ => false,
        };
        let now = self.origins_now();
        if let Some(told) = self.told.windows.iter_mut().find(|told| told.window == *window) {
            told.pinged = pinged;
            told.asks = (!pinged).then_some(now + WITHOUT_PING);
        }
    }

    pub(crate) fn wayland_client_is_there(&mut self, client: &ShellClient) {
        self.is_there(|window| window.toplevel().is_some_and(|t| t.client() == *client));
    }

    pub(crate) fn x11_window_is_there(&mut self, surface: &X11Surface) {
        self.is_there(|window| window.x11_surface() == Some(surface));
    }

    fn is_there(&mut self, of_it: impl Fn(&WindowElement) -> bool) {
        let now = self.origins_now();
        for told in &mut self.told.windows {
            if told.pinged && told.asks.is_none() && of_it(&told.window) {
                told.asks = Some(now + SETTLE);
            }
        }
    }

    /// The program of `window` asks for it to be brought to the user. Whether it may for having been
    /// told to close it: once, and for as long as a token lasts.
    pub(crate) fn told_window_asks(&mut self, window: &WindowElement) -> bool {
        let now = self.origins_now();
        let Some(told) = self.told.windows.iter_mut().find(|told| told.window == *window) else {
            return false;
        };
        if told.asks.is_none_or(|asks| now < asks) {
            if now.saturating_sub(told.at) >= TOKEN_LIFETIME {
                self.told.windows.retain(|told| told.window != *window);
                return false;
            }
            told.asks = Some(now);
        }
        self.settle_told_to_close();
        true
    }

    /// `question`, which was open already, is brought to the user as they tell `window` to close: that is
    /// what the window comes for, and nothing of it comes later.
    pub(crate) fn question_is_brought(&mut self, window: &WindowElement, question: &WindowElement) {
        let of_it = |told: &Told| told.closed == *window || told.window == *window;
        let Some(place) = self.told.windows.iter().position(of_it) else {
            return;
        };
        let told = self.told.windows.remove(place);
        self.told.came = Some(Came {
            window: question.clone(),
            closed: told.closed,
            unseen: self.origins_now(),
            told: told.at,
            by: told.by,
            deaf: false,
        });
    }

    /// `question` has its first picture, or is mapped. Whether it opens behind: as what a window told
    /// to close asks, it does while the user types, and comes as the window would; else no key reaches
    /// it before a pause. `behind`, it would open there anyway.
    pub(crate) fn question_opens(&mut self, question: &WindowElement, behind: bool) -> bool {
        let now = self.origins_now();
        let of_came =
            |came: &Came| question.is_child_of(&came.window) || question.may_be_asked_by(&came.window);
        let of_came = self.told.came.as_ref().is_some_and(of_came);
        // one that names no parent is of the last window told of its program, but once that one is
        // taken to ask and waits, it may be of the one that came
        let may_be_of = |told: &Told| {
            question.may_be_asked_by(&told.window) && !(of_came && told.asks.is_some_and(|asks| now >= asks))
        };
        let windows = &self.told.windows;
        let place = windows
            .iter()
            .position(|told| question.is_child_of(&told.window))
            .or_else(|| windows.iter().rposition(may_be_of));
        if let Some(place) = place {
            if behind || self.typing(now) {
                let told = &mut self.told.windows[place];
                told.window = question.clone();
                told.asks = Some(now);
                return true;
            }
            let told = self.told.windows.remove(place);
            self.told.came = Some(Came {
                window: question.clone(),
                closed: told.closed,
                unseen: now + UNSEEN,
                told: told.at,
                by: told.by,
                deaf: true,
            });
        } else if let Some(came) = self.told.came.as_mut().filter(|_| of_came && !behind)
            // the window came before its question, and heard no key yet
            && came.deaf
            && now.saturating_sub(came.told) < TOKEN_LIFETIME
        {
            came.window = question.clone();
            came.unseen = now + UNSEEN;
        }
        behind
    }

    /// A key goes down or up.
    pub(crate) fn note_typing(&mut self) {
        let now = self.origins_now();
        let typing = self.typing(now);
        if let Some(came) = &mut self.told.came {
            came.deaf &= typing || now < came.unseen;
        }
        self.told.last_key = Some(now);
    }

    fn typing(&self, now: Duration) -> bool {
        let last = self.told.last_key;
        last.is_some_and(|last| now.saturating_sub(last) < PAUSE)
            || !self.keyboard().pressed_keys().is_empty()
    }

    /// The keyboard is on a window that just came, or came amid typing: what is typed was not for it.
    pub(crate) fn typed_for_another(&self) -> bool {
        let deaf = self.told.came.as_ref().filter(|came| came.deaf);
        deaf.is_some_and(|came| {
            self.keyboard().current_focus()
                == Some(KeyboardFocusTarget::Window(self.modal_front(&came.window)))
        })
    }

    /// The pointer is on a window that just came: a press now was aimed at what was there.
    pub(crate) fn pressed_for_another(&self) -> bool {
        let now = self.origins_now();
        let at = self.pointer_location();
        let came = self.told.came.as_ref();
        came.filter(|came| now < came.unseen)
            .filter(|_| !self.is_locked() && self.front_layer_surface_under(at).is_none())
            .is_some_and(|came| {
                let under = self.space.element_under(at).map(|(window, _)| window);
                under.is_some_and(|under| *under == came.window || *under == self.modal_front(&came.window))
            })
    }

    /// After each dispatch: the window told to close that is to come, comes. No timer is set for it: the
    /// loop wakes five times a second at least (`SHELL_POLL` in `main.rs`).
    pub(crate) fn settle_told_to_close(&mut self) {
        if self.told.windows.is_empty() {
            return;
        }
        let now = self.origins_now();
        let open: Vec<_> = self
            .listed_windows()
            .into_iter()
            .map(|(window, _)| window)
            .collect();
        // one that answered nothing for as long as a token lasts may be asked again
        let expired = |told: &Told| told.asks.is_none() && now.saturating_sub(told.at) >= TOKEN_LIFETIME;
        self.told
            .windows
            .retain(|told| open.contains(&told.window) && !expired(told));
        // a Painel, a menu, the lock or the window that asks a password keeps the keyboard, and the
        // window comes after it
        let held = self.is_locked()
            || self.keyboard_held()
            || self.focused_layer().is_some()
            || self.exclusive_layer().is_some()
            || self.prompt_wait.is_some();
        let used = self.window_in_use();
        let left = |came: &Came| {
            let with_it = |used: &WindowElement| self.root_of(used) == self.root_of(&came.window);
            !open.contains(&came.window) || !held && !used.as_ref().is_some_and(with_it)
        };
        if self.told.came.as_ref().is_some_and(left) {
            self.told.came = None;
        }
        let typing = self.typing(now);
        let turn = self.told.came.as_ref().map(|came| (came.told, came.by));
        let mut comes = None;
        let mut marked = Vec::new();
        // the last one told of those whose turn it is
        let mut undecided = None;
        for told in self.told.windows.iter_mut().rev() {
            let Some(asks) = told.asks.filter(|asks| now >= *asks) else {
                if now.saturating_sub(told.at) < UNDECIDED {
                    undecided.get_or_insert(told.by);
                } else if told.pinged && told.asks.is_none() && now.saturating_sub(told.at) >= AT_MOST {
                    marked.push(told.window.clone()); // it hangs
                }
                continue;
            };
            if held || turn.is_some_and(|(at, by)| told.by == by || told.at <= at) {
                told.free = None;
                marked.push(told.window.clone());
                continue;
            }
            // the user went to it by themselves
            if used.as_ref() == Some(&told.window) {
                comes = Some(told.window.clone());
                break;
            }
            let free = *told.free.get_or_insert(asks.max(now));
            if undecided != Some(told.by) && (!typing || now.saturating_sub(free) >= AT_MOST) {
                comes.get_or_insert_with(|| told.window.clone());
            }
        }
        // behind the lock nobody sees the Barra: those that still wait are marked at the unlock
        let locked = self.is_locked();
        for window in marked
            .into_iter()
            .filter(|window| !locked && !window.asks_attention())
        {
            self.window_asks_attention(&window);
        }
        let Some(place) = comes.and_then(|window| self.told.windows.iter().position(|t| t.window == window))
        else {
            return;
        };
        let told = self.told.windows.remove(place);
        // on an Área de Trabalho not shown: the user is taken from nothing
        if !self.is_of_area_shown(&told.window) {
            return self.window_asks_attention(&told.window);
        }
        let there = self.window_in_use() == Some(self.modal_front(&told.window));
        self.told.came = Some(Came {
            window: told.window.clone(),
            closed: told.closed,
            unseen: if there { now } else { now + UNSEEN },
            told: told.at,
            by: told.by,
            deaf: !there,
        });
        if !there {
            self.takes_a_number(&told.window);
            self.activate_window(&told.window, By::Turn);
        }
    }
}

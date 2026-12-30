//! The leitor de tela in Koema Comp's state: the setting, the shortcut, and the nudge that makes a
//! surface that was already active when the reader came up tell the reader about itself.

use std::time::{Duration, Instant};

use gettextrs::gettext;
use koema_config::appearance::Accessibility;
use smithay::{
    backend::input::{InputTime, KeyState},
    input::keyboard::Keycode,
    reexports::wayland_server::Resource,
    utils::{IsAlive, SERIAL_COUNTER},
};

use crate::{State, focus::KeyboardFocusTarget, turns::Held};

/// A surface that was already active when the reader came up gets no "activated" event from its
/// toolkit, and the reader reads nothing of it (seen with the lock and login screens, GTK 4 and
/// Orca 51). Taking the keyboard from it and giving it back makes it announce itself.
pub(crate) enum Nudge {
    /// Take the keyboard away at this time. With a target, a window that opened: only if it still
    /// has the keyboard then, whether keys reached it or not.
    Wait(Instant, Option<KeyboardFocusTarget>),
    /// Give it back at this time. The keys pressed meanwhile are held, and go to that same
    /// surface once it has the keyboard again, in their order. With no target it is to be with nobody.
    Away(
        Instant,
        Option<KeyboardFocusTarget>,
        Vec<(Keycode, KeyState, InputTime)>,
    ),
}

/// How long after the lock screen or the login screen is up the nudge comes: its toolkit has
/// connected to the accessibility bus by then.
const NUDGE_AFTER: Duration = Duration::from_millis(2500);
/// At the least: the reader's timer looks at it every 200 ms, so the gap may last some 600 ms.
const NUDGE_AWAY: Duration = Duration::from_millis(400);
/// How long after a window opens its nudge comes: a window's toolkit is activated before it has
/// told the accessibility bus of itself (seen in Orca's log as an activation of an object that
/// is gone), so the reader never hears of the window until it is activated again. Such a signal,
/// if Koema Comp hears it, still spares the window its nudge, and its title goes unsaid.
const NEW_WINDOW_NUDGE_AFTER: Duration = Duration::from_millis(1500);
/// Most key events held in the gap.
const MAX_HELD_KEYS: usize = 256;

impl State {
    /// Follows `[accessibility] screen_reader`: turns the reader on or off. `farewell` says aloud
    /// that it was turned off.
    pub(crate) fn sync_screen_reader(&mut self, farewell: bool) {
        let wanted = self.appearance.accessibility.screen_reader;
        if let Some(reader) = &mut self.screen_reader {
            reader.set_wanted(wanted, Instant::now(), farewell);
        }
        if !wanted {
            self.reader_keys.release();
        }
        self.tell_keys_the_reader();
    }

    /// Which process may ask for the keys now: the reader's, while it runs.
    fn tell_keys_the_reader(&mut self) {
        let reader = self.screen_reader.as_ref().and_then(|reader| reader.pid());
        self.reader_keys.set_reader(reader);
    }

    /// The shortcut: flips the setting where the screen reads it (the user's `appearance.toml`,
    /// or the login screen's own file), puts it in force, and, in a session, tells the next login
    /// screen.
    pub(crate) fn toggle_screen_reader(&mut self) {
        let mut accessibility = self.appearance.accessibility;
        accessibility.screen_reader = !accessibility.screen_reader;
        let saved = if let (true, Some(dir)) = (self.login_mode, &self.login_state_dir) {
            accessibility.save_for_login(dir).map_err(|e| e.to_string())
        } else {
            Accessibility::save_screen_reader(&self.config_dir, accessibility.screen_reader)
                .map_err(|e| e.to_string())
        };
        if let Err(reason) = saved {
            eprintln!(
                "{} {reason}",
                gettext("Koema Comp: não foi possível gravar a escolha do leitor de tela:")
            );
        }
        self.appearance.accessibility = accessibility;
        self.mirror_accessibility_to_login();
        self.sync_screen_reader(true);
    }

    /// The user's `[accessibility]`, for the next login screen (see
    /// [`koema_config::appearance::Accessibility::save_for_login`]); only from a session, only
    /// where the folder is set, and only when the user changes it while the session runs: one
    /// who never touches it leaves the login screen as the last who did left it.
    pub(crate) fn mirror_accessibility_to_login(&self) {
        if let (false, Some(dir)) = (self.login_mode, &self.login_state_dir) {
            // without the package's file (a test, a machine without the login screen) there is
            // nothing to tell
            let _ = self.appearance.accessibility.save_for_login(dir);
        }
    }

    /// Asks for the keyboard to be taken from the surface that has it and given back soon: only
    /// when the reader runs, and not once a key has reached the surface (the user found the
    /// field; the announcement no longer matters, and a key must never go to waste) or while the
    /// computer goes to sleep (it would come when the user wakes it and types).
    pub fn nudge_screen_reader(&mut self) {
        // a gap still open: the keyboard goes back first, or a new gap would never end it
        self.end_nudge();
        if self.screen_reader_runs() && !self.screen_reader_keys && !self.logind.asleep {
            self.screen_reader_nudge = Some(Nudge::Wait(Instant::now() + NUDGE_AFTER, None));
        }
    }

    /// A window opened and has the keyboard: asks for the keyboard to be taken from it and given
    /// back soon, so that the reader hears its title (see [`NEW_WINDOW_NUDGE_AFTER`]), unless it
    /// is heard to have by then. Not on the lock screen or the login screen, which have a nudge of
    /// their own.
    pub fn nudge_screen_reader_for_window(&mut self, window: &crate::window::WindowElement) {
        if self.screen_reader_runs() && !self.logind.asleep && !self.login_mode && !self.is_locked() {
            self.end_nudge();
            self.screen_reader_nudge = Some(Nudge::Wait(
                Instant::now() + NEW_WINDOW_NUDGE_AFTER,
                Some(KeyboardFocusTarget::Window(window.clone())),
            ));
        }
    }

    /// Whether the program of `window` told the accessibility bus of a window activated at `since`
    /// or later. Not known, so no, of an X11 window, whose process is only what it says, and of one
    /// that reaches that bus through another process (a Flatpak).
    fn heard_by_the_reader(&self, window: &crate::window::WindowElement, since: Instant) -> bool {
        window
            .toplevel()
            .and_then(|toplevel| toplevel.wl_surface().client())
            .and_then(|client| client.get_credentials(&self.display_handle).ok())
            .and_then(|credentials| u32::try_from(credentials.pid).ok())
            .is_some_and(|pid| self.activations.heard(pid, since))
    }

    /// Whether the reader is wanted and running.
    fn screen_reader_runs(&self) -> bool {
        self.screen_reader
            .as_ref()
            .is_some_and(|reader| reader.wanted() && reader.pid().is_some())
    }

    /// Drops a nudge not yet made, and ends one under way: the keyboard goes back at once.
    pub(crate) fn end_nudge(&mut self) {
        if let Some(Nudge::Away(_, target, held)) = self.screen_reader_nudge.take() {
            self.return_keyboard_to(target, held);
        }
    }

    /// What has the keyboard, or is to have it as it is let go (see
    /// [`hold_the_keyboard`](Self::hold_the_keyboard)); while the nudge has it away and nobody took it, what it was taken
    /// from. Whoever decides where the keyboard goes next asks this, so that the gap changes nothing.
    pub(crate) fn keyboard_focus(&self) -> Option<KeyboardFocusTarget> {
        let away = || match &self.screen_reader_nudge {
            Some(Nudge::Away(_, target, _)) => target.clone(),
            _ => None,
        };
        match &self.turns.held {
            Some(Held { to: Some((target, _)), .. }) => target.clone(),
            _ => self.keyboard().current_focus().or_else(away),
        }
    }

    /// The keyboard was taken from everybody in the session: one the nudge has away goes back to
    /// nobody.
    pub(crate) fn keyboard_taken_during_nudge(&mut self) {
        if let Some(Nudge::Away(_, target, _)) = &mut self.screen_reader_nudge {
            *target = None;
        }
    }

    /// `target` has the keyboard again, and gets the keys held for it; nobody else does. Where
    /// someone else has the keyboard meanwhile (a window that came up on the login screen), it
    /// stays with them and the held presses are dropped. The releases never are: a key down since
    /// before the gap would stay down for good, and the reader's own would keep every key.
    fn return_keyboard_to(
        &mut self,
        target: Option<KeyboardFocusTarget>,
        mut held: Vec<(Keycode, KeyState, InputTime)>,
    ) {
        self.let_the_keyboard_go();
        let keyboard = self.keyboard();
        // decided from the focus as it is now, before giving it back
        match (keyboard.current_focus(), target) {
            // it is to be with nobody by now
            (None, None) => {}
            (None, Some(target)) if target.alive() => {
                keyboard.set_focus(self, Some(target), SERIAL_COUNTER.next_serial());
            }
            (Some(focus), Some(target)) if focus == target && target.alive() => {}
            _ => held.retain(|(_, state, _)| *state == KeyState::Released),
        }
        // the release of a press dropped here goes nowhere: the seat never knew that key as held
        for (keycode, state, time) in held {
            self.key(keycode, state, time);
        }
    }

    /// The keyboard was given to a surface while the nudge had it away (the lock screen's refresh
    /// does at once): there is no gap to wait out, the nudge is over and nothing is held.
    pub(crate) fn keyboard_given_during_nudge(&mut self) {
        if matches!(self.screen_reader_nudge, Some(Nudge::Away(..))) {
            self.end_nudge();
        }
    }

    /// After each dispatch, before the apps are told: somebody took the keyboard in the gap, so it
    /// is over now, and the modifiers let go in it are up at once for who has it.
    pub(crate) fn end_nudge_if_given(&mut self) {
        if self.keyboard().current_focus().is_some() {
            self.keyboard_given_during_nudge();
        }
    }

    /// A key arrives while the nudge has the keyboard away: held, to go to the surface it was
    /// taken from. Where the keyboard is somewhere already, the nudge is over and the key is not
    /// held.
    pub(crate) fn hold_key_of_the_nudge(
        &mut self,
        keycode: Keycode,
        state: KeyState,
        time: InputTime,
    ) -> bool {
        if !matches!(self.screen_reader_nudge, Some(Nudge::Away(..))) {
            return false;
        }
        if self.keyboard().current_focus().is_some() {
            self.end_nudge();
            return false;
        }
        let Some(Nudge::Away(_, _, held)) = &mut self.screen_reader_nudge else {
            return false;
        };
        held.push((keycode, state, time));
        // a stuck key must not grow this for ever: past the cap the gap ends and the keys go
        if held.len() > MAX_HELD_KEYS {
            self.end_nudge();
        }
        true
    }

    /// Runs the reader's timer: starts, ends and restarts it, and does the nudge when due.
    pub fn poll_screen_reader(&mut self, now: Instant) {
        let held = self.reader_keys.hold_start(now);
        let started = !held && self.screen_reader.as_mut().is_some_and(|reader| reader.poll(now));
        self.tell_keys_the_reader();
        if started {
            self.activations.reader_started(now);
        }
        self.activations.follow(self.screen_reader_runs() && !self.login_mode);
        if started && (self.login_mode || self.is_locked() && self.lock.confirmed) {
            // the reader was just turned on (or came back): the screen is to be announced, even
            // if the user typed before. Keys pressed in the gap are held, so this costs none.
            self.screen_reader_keys = false;
            self.nudge_screen_reader();
        }
        match self.screen_reader_nudge.take() {
            // it was heard already, and a nudge would only have its title said again
            Some(Nudge::Wait(at, Some(KeyboardFocusTarget::Window(window))))
                if now >= at && self.heard_by_the_reader(&window, at - NEW_WINDOW_NUDGE_AFTER) => {}
            Some(Nudge::Wait(at, only)) if now >= at => {
                // asked a while ago: the reader may be off since, or the user at the keys (a
                // window that opened is announced whatever was typed before)
                let typed = self.screen_reader_keys && only.is_none();
                if self.screen_reader_runs() && !typed && !self.logind.asleep {
                    let keyboard = self.keyboard();
                    if let Some(target) = keyboard.current_focus().filter(|focus| only.as_ref().is_none_or(|w| w == focus)) {
                        keyboard.set_focus(self, None, SERIAL_COUNTER.next_serial());
                        self.screen_reader_nudge =
                            Some(Nudge::Away(now + NUDGE_AWAY, Some(target), Vec::new()));
                    }
                }
            }
            Some(Nudge::Away(at, target, held)) if now >= at => self.return_keyboard_to(target, held),
            other => self.screen_reader_nudge = other,
        }
    }
}

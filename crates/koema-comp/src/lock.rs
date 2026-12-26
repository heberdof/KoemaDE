//! The session lock: a lock screen asks for it (`ext-session-lock-v1`), or the computer is about to
//! sleep, with no lock screen there yet; from then until a lock screen unlocks, only its surfaces
//! are shown and get the keyboard and the pointer, one a
//! monitor, over black. Koema Comp keeps whether the session is locked itself: Smithay does not say,
//! nor tell when a lock screen dies. A dead lock screen leaves the session locked and black, and
//! only then may another take over: [`crate::locker`] starts it.
//!
//! Only the lock screen Koema Comp started itself (see [`crate::locker`]) is offered the protocol: it
//! is known by the connection Koema Comp handed it, not by a path or a name.

use std::time::Duration;

use smithay::{
    backend::{
        input::{ButtonState, InputTime},
        renderer::{
            element::{
                Id, Kind,
                solid::SolidColorRenderElement,
                surface::{WaylandSurfaceRenderElement, render_elements_from_surface_tree},
            },
            gles::GlesRenderer,
            utils::CommitCounter,
        },
    },
    desktop::{LayerSurface, WindowSurfaceType, utils::under_from_surface_tree},
    input::pointer::{ButtonEvent, CursorImageStatus, PointerTarget},
    output::Output,
    reexports::{
        calloop::timer::{TimeoutAction, Timer},
        wayland_protocols::ext::session_lock::v1::server::ext_session_lock_v1::ExtSessionLockV1,
        wayland_server::{
            DisplayHandle,
            protocol::{wl_output::WlOutput, wl_surface::WlSurface},
        },
    },
    utils::{IsAlive, Logical, Point, Rectangle, SERIAL_COUNTER, Serial},
    wayland::session_lock::{LockSurface, SessionLockHandler, SessionLockManagerState, SessionLocker},
};

use crate::{State, focus::{By, KeyboardFocusTarget}, pointer_focus::PointerFocusTarget, render::OutputElement};

/// How long a lock screen waits for `locked` at most, when a monitor draws no locked frame: the
/// system gives 5 s before it suspends.
const LOCKED_WITHIN: Duration = Duration::from_secs(1);

pub(crate) struct Lock {
    manager: SessionLockManagerState,
    /// From a lock screen's request, or a sleep, until the unlock, whether that lock screen lives or
    /// not.
    locked: bool,
    /// From the start of the lock screen until it locks, or ends without locking.
    pub(crate) asked: bool,
    /// A lock screen was told `locked` since the session was last unlocked.
    pub(crate) confirmed: bool,
    /// The lock of the lock screen that asked last; another may take over only once it is dead.
    pub(crate) object: Option<ExtSessionLockV1>,
    /// Between a request and its `locked`: the monitors that drew a locked frame since.
    pending: Option<(SessionLocker, Vec<Output>)>,
    surfaces: Vec<(Output, LockSurface)>,
    /// The monitors that show a locked frame, since the session was locked.
    black: Vec<Output>,
    /// A locked frame was drawn again after an error of the card, since the session was locked.
    drawn_again: bool,
    /// Who gets the keyboard at the unlock: who had it, or who was last given it meanwhile.
    focus_after: Option<KeyboardFocusTarget>,
    /// Every monitor went since the lock, and that window's is not back.
    pub(crate) all_went: bool,
    /// The black behind the lock surfaces, the same element on every frame.
    backdrop: Id,
    /// Counts the requests, for a deadline to know it is still its own.
    requests: u64,
    /// What a test hands Koema Comp to do instead of starting the lock screen (see
    /// [`State::set_lock_request`]).
    pub(crate) ask: Option<Box<dyn FnMut()>>,
    pub(crate) locker: crate::locker::Locker,
    /// Says that a lock asked for did not happen; none out of the real session.
    pub(crate) notice: Option<crate::lock_notice::LockNotice>,
}

impl Lock {
    pub(crate) fn new(dh: &DisplayHandle) -> Self {
        Self {
            manager: SessionLockManagerState::new::<State, _>(dh, |client| {
                client
                    .get_data::<crate::ClientState>()
                    .is_some_and(|data| data.is_locker)
            }),
            locked: false,
            asked: false,
            confirmed: false,
            object: None,
            pending: None,
            surfaces: Vec::new(),
            black: Vec::new(),
            drawn_again: false,
            focus_after: None,
            all_went: false,
            backdrop: Id::new(),
            requests: 0,
            ask: None,
            locker: Default::default(),
            notice: None,
        }
    }
}

impl State {
    /// The session is locked: only a lock screen's surfaces are shown and hear the user.
    pub fn is_locked(&self) -> bool {
        self.lock.locked
    }

    /// Gives the keyboard to `target`; with the session locked it stays with the lock screen,
    /// and `target` gets it at the unlock. While a layer surface has it to itself (see
    /// [`exclusive_layer`](Self::exclusive_layer)) it stays there, and `target` gets it after.
    pub(crate) fn set_keyboard_focus(&mut self, target: Option<KeyboardFocusTarget>, serial: Serial) {
        if self.lock.locked {
            self.lock.focus_after = target;
        } else {
            let target = self.unless_exclusive(target);
            if target.is_none() {
                self.keyboard_taken_during_nudge();
            }
            self.keyboard().set_focus(self, target, serial);
        }
        self.sync_pointer_constraint();
    }

    /// What gets the keyboard at the unlock.
    pub(crate) fn focus_at_unlock(&self) -> Option<KeyboardFocusTarget> {
        self.lock.focus_after.clone()
    }

    /// Hands Koema Comp something to do, in place of starting the lock screen, when the lock is
    /// asked for, or takes it back. For tests: the shipped Koema Comp starts the lock screen itself
    /// (see [`State::set_locker`]).
    pub fn set_lock_request(&mut self, ask: Option<Box<dyn FnMut()>>) {
        self.lock.ask = ask;
    }

    /// The computer is about to sleep: the session is locked and black now, and its lock screen comes
    /// when it can.
    pub(crate) fn lock_for_the_sleep(&mut self) {
        if !self.lock.locked {
            self.hide_the_session();
        }
        self.redraw_queued = true;
    }

    /// Whether every monitor, those that mirror another too, shows a locked frame; one that is off shows
    /// nothing.
    pub(crate) fn every_monitor_is_black(&self) -> bool {
        let mut lit = self.space.outputs().chain(&self.mirrors);
        self.monitors_off || lit.all(|output| self.lock.black.contains(output))
    }

    /// At a lock screen's request, or at a sleep: nothing of the session is shown or hears the user
    /// from here on.
    fn hide_the_session(&mut self) {
        // while the reader has the keyboard away from a window: it is given back now, with the keys
        // from before the lock, and not later over it
        self.end_nudge();
        // a picture not yet taken would be of the session
        self.fail_captures(None);
        self.fail_thumbnails();
        self.cancel_screenshots();
        // nothing is recorded behind a lock: the file is finished and the Koema Shell told
        self.stop_recording(crate::recording::End::Saved);
        self.cancel_switcher();
        let keyboard = self.keyboard();
        self.lock.focus_after = keyboard.current_focus();
        self.lock.all_went = false;
        self.release_to_x11_focus();
        // a drag, a resize, a menu
        self.end_grab();
        keyboard.unset_grab(self);
        self.super_tap = None;
        // from here on the reader hears no key, and none is kept for it
        self.reader_keys.release();
        self.lock.locked = true;
        self.lock.black.clear();
        self.lock.drawn_again = false;
        self.lock.asked = false;
        if let Some(notice) = &self.lock.notice {
            notice.forget();
        }
        keyboard.set_focus(self, None, SERIAL_COUNTER.next_serial());
        // not an app's pointer image
        self.cursor.set_status(CursorImageStatus::default_named());
        self.pointer_motion(self.pointer_location(), InputTime::now());
    }

    /// An X11 app that had the press of a held button is told the release now: the real one
    /// goes to the lock screen, and the app, XWayland taking the pointer away without one, would
    /// keep its pointer grab, and a drag of its own with the icon it draws, over the unlocked
    /// session.
    fn release_to_x11_focus(&mut self) {
        let pointer = self.seat.get_pointer().unwrap();
        let Some(focus @ PointerFocusTarget::X11(_)) = pointer.current_focus() else {
            return;
        };
        let seat = self.seat.clone();
        for button in self.buttons_down.clone() {
            let event = ButtonEvent {
                button,
                state: ButtonState::Released,
                serial: SERIAL_COUNTER.next_serial(),
                time: InputTime::now(),
            };
            focus.button(&seat, self, &event);
        }
        focus.frame(&seat, self);
    }

    /// Tells the lock screen waiting for it that the session is locked.
    fn confirm_lock(&mut self) {
        // one that died since it asked would let the computer sleep with nobody to unlock it
        if !self.lock_screen_lives() {
            return;
        }
        let Some((locker, _)) = self.lock.pending.take() else {
            return;
        };
        locker.lock();
        self.lock.confirmed = true;
        // a sleep waits for this, to go to sleep locked
        self.release_sleep_when_locked();
        self.set_locked_hint(true);
        // the lock screen has the keyboard and no key reached it yet
        self.screen_reader_keys = false;
        self.nudge_screen_reader();
    }

    /// `output` shows the last frame drawn for it: with the session locked, nothing of it. Once every
    /// monitor does, the lock screen is told `locked`.
    pub(crate) fn locked_frame_shown(&mut self, output: &Output) {
        if self.lock.locked && !self.lock.black.contains(output) {
            self.lock.black.push(output.clone());
            self.release_sleep_when_locked();
        }
        let Some((_, shown)) = &mut self.lock.pending else {
            return;
        };
        if !shown.contains(output) {
            shown.push(output.clone());
        }
        if self.space.outputs().all(|o| shown.contains(o)) {
            self.confirm_lock();
        }
    }

    /// The card gave an error and the locked frame on its way may not have come: a new one is drawn, once
    /// in each lock, or errors in a row would draw without end.
    pub fn locked_frame_lost(&mut self) {
        if self.lock.locked && !std::mem::replace(&mut self.lock.drawn_again, true) {
            self.redraw_queued = true;
        }
    }

    /// After each dispatch, locked: the lock surfaces that died are forgotten, and the keyboard
    /// is with the lock surface of the monitor the pointer is on, or of another, or with nobody.
    pub(crate) fn refresh_lock(&mut self) {
        if !self.lock.locked {
            return;
        }
        let had = self.lock.surfaces.len();
        self.lock.surfaces.retain(|(_, surface)| surface.alive());
        if self.lock.surfaces.len() != had {
            self.redraw_queued = true;
        }
        let pointer = self.pointer_location();
        let under = self.space.output_under(pointer).next();
        let surfaces = &self.lock.surfaces;
        let wanted = surfaces
            .iter()
            .find(|(output, _)| Some(output) == under)
            .or(surfaces.first())
            .map(|(_, surface)| KeyboardFocusTarget::Surface(surface.wl_surface().clone()));
        let keyboard = self.keyboard();
        if keyboard.current_focus() != wanted {
            keyboard.set_focus(self, wanted, SERIAL_COUNTER.next_serial());
            // leaving and entering in one go is enough for the lock screen to announce itself
            // to the reader (seen on a real session): the gap is over, nothing waits
            self.keyboard_given_during_nudge();
            self.pointer_motion(pointer, InputTime::now());
        }
    }

    /// The lock surface of `output`, if the lock screen gave it one and it lives.
    pub(crate) fn lock_surface_on(&self, output: &Output) -> Option<&WlSurface> {
        let mut surfaces = self.lock.surfaces.iter();
        surfaces
            .find(|(o, surface)| o == output && surface.alive())
            .map(|(_, surface)| surface.wl_surface())
    }

    /// The lock surface under `pos`, as [`surface_under`](Self::surface_under) gives a surface.
    pub(crate) fn lock_surface_under(
        &self,
        pos: Point<f64, Logical>,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        let output = self.space.output_under(pos).next()?;
        let origin = self.space.output_geometry(output)?.loc;
        let surface = self.lock_surface_on(output)?;
        under_from_surface_tree(surface, pos, origin, WindowSurfaceType::ALL)
            .map(|(surface, location)| (surface, location.to_f64()))
    }

    /// What a locked session draws on `output`: the pointer, the lock surface and black.
    pub(crate) fn lock_elements(
        &mut self,
        output: &Output,
        renderer: &mut GlesRenderer,
    ) -> Vec<OutputElement> {
        let Some(geometry) = self.space.output_geometry(output) else {
            return Vec::new();
        };
        let scale = output.current_scale().fractional_scale();
        let pointer = self.pointer_location() - geometry.loc.to_f64();
        let mut elements = self.cursor.render_elements(renderer, pointer, scale);
        if let Some(surface) = self.lock_surface_on(output) {
            let surfaces = render_elements_from_surface_tree::<_, WaylandSurfaceRenderElement<GlesRenderer>>(
                renderer,
                surface,
                (0, 0),
                scale,
                1.0,
                Kind::Unspecified,
            );
            elements.extend(surfaces.into_iter().map(OutputElement::Surface));
        }
        let size = crate::render::upright_size(output);
        elements.push(OutputElement::Solid(SolidColorRenderElement::new(
            self.lock.backdrop.clone(),
            Rectangle::from_size(size),
            CommitCounter::default(),
            [0.0, 0.0, 0.0, 1.0],
            Kind::Unspecified,
        )));
        elements
    }
}

impl SessionLockHandler for State {
    fn lock_state(&mut self) -> &mut SessionLockManagerState {
        &mut self.lock.manager
    }

    fn lock(&mut self, locker: SessionLocker) {
        // dropped, the request is told `finished`: a live lock screen is not taken over, or any
        // app could lock over it and then unlock
        if self.lock_screen_lives() {
            return;
        }
        if !self.lock.locked {
            self.hide_the_session();
        }
        self.lock.object = Some(locker.ext_session_lock().clone());
        self.lock.locker.had_the_lock = true;
        // what a dead lock screen before this one drew does not count for it
        self.lock.confirmed = false;
        self.lock.surfaces.clear();
        self.lock.pending = Some((locker, Vec::new()));
        self.lock.requests += 1;
        self.redraw_queued = true;
        // monitors turned off draw no frame, and show nothing
        if self.monitors_off || self.space.outputs().next().is_none() {
            return self.confirm_lock();
        }
        if let Some(handle) = &self.loop_handle {
            let request = self.lock.requests;
            let deadline = Timer::from_duration(LOCKED_WITHIN);
            let _ = handle.insert_source(deadline, move |_, _, state| {
                if state.lock.requests == request {
                    state.confirm_lock();
                }
                TimeoutAction::Drop
            });
        }
    }

    fn unlock(&mut self) {
        // a nudge of the lock screen that has not run yet has nothing to do with the session
        self.screen_reader_nudge = None;
        let lock = &mut self.lock;
        lock.locked = false;
        lock.object = None;
        lock.pending = None;
        lock.surfaces.clear();
        let was_confirmed = std::mem::take(&mut lock.confirmed);
        let serial = SERIAL_COUNTER.next_serial();
        match lock.focus_after.take() {
            Some(KeyboardFocusTarget::Window(window)) => self.focus_or_front(Some(window)),
            None => self.focus_window(None, serial, By::Itself),
            Some(KeyboardFocusTarget::Surface(surface)) => {
                let layer = self.layer_for(&surface).map(|(_, layer)| layer);
                let shown = |l: &LayerSurface| Self::layer_showing(l) && l.can_receive_keyboard_focus();
                let menu = surface.alive() && self.popups.find_popup(&surface).is_some();
                match layer.filter(|_| surface.alive()) {
                    // it hid, or let the keyboard go, behind the lock screen
                    Some(layer) if !shown(&layer) => self.leave_layer(&layer),
                    // it closed there
                    None if !menu => {
                        let window = self.focus_before_layer.take();
                        self.focus_or_front(window);
                    }
                    // a menu has it even from a bar that asks for none
                    _ => self.set_keyboard_focus(Some(KeyboardFocusTarget::Surface(surface)), serial),
                }
            }
        }
        if self.lock.all_went
            && let Some(owed) = self.focus_owed.as_mut().filter(|owed| !owed.used)
        {
            owed.all_went = true;
        }
        if was_confirmed {
            self.set_locked_hint(false);
        }
        self.note_activity();
        self.redraw_queued = true;
        self.pointer_motion(self.pointer_location(), InputTime::now());
    }

    // shortcut: a lock surface is told its monitor's size once; send it again if a monitor
    // changes mode or scale with the session locked and the lock screen shows it wrong
    fn new_surface(&mut self, surface: LockSurface, output: WlOutput) {
        let Some(output) = Output::from_resource(&output) else {
            return;
        };
        // of a lock screen that was refused
        if self.lock.object.as_ref() != Some(surface.ext_session_lock()) {
            return;
        }
        let Some(geometry) = self.space.output_geometry(&output) else {
            return;
        };
        let size = (geometry.size.w as u32, geometry.size.h as u32);
        surface.with_pending_state(|state| state.size = Some(size.into()));
        output.enter(surface.wl_surface());
        self.lock.surfaces.retain(|(o, s)| s.alive() && *o != output);
        self.lock.surfaces.push((output, surface));
    }
}

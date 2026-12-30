//! A question that comes up by itself with the keyboard on something that acts: an Enter or a Space that was
//! on its way as it came is no answer to it, since nobody has read it yet.
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use gtk4::{
    self as gtk,
    gdk::{Key, ModifierType},
    glib,
    prelude::*,
};

/// How long a question is deaf to Enter and Space. Longer than a double press and the time to see something
/// new, shorter than reading a question.
const UNREAD: Duration = Duration::from_millis(700);

/// Keeps a question deaf to Enter and Space while it is too new to have been read, and to a key held down
/// since before it.
pub struct Unread {
    /// `None` while what is asked is for typing: Enter on nothing typed answers nothing there.
    since: Rc<Cell<Option<Instant>>>,
    /// Whether a key that writes makes the question deaf again.
    writing: Rc<Cell<bool>>,
}

impl Unread {
    /// For the question in `root`, which may be a window or a part of one. The keys of the whole window are
    /// listened to, since the one held down was pressed elsewhere in it.
    pub fn new(root: &impl IsA<gtk::Widget>) -> Self {
        let since = Rc::new(Cell::new(Some(Instant::now())));
        let writing = Rc::new(Cell::new(false));
        let (asked, listening) = ((since.clone(), writing.clone()), Cell::new(false));
        root.connect_realize(move |root| {
            if let Some(window) = root.root().and_downcast::<gtk::Window>()
                && !listening.replace(true)
            {
                let (since, writing) = asked.clone();
                listen(&window, root.upcast_ref(), since, writing);
            }
        });
        Self { since, writing }
    }

    /// The question came up now, or is another one.
    pub fn asked(&self) {
        self.since.set(Some(Instant::now()));
    }

    /// What is asked is for typing, with the keyboard on its field and not on a button: no key is lost.
    pub fn typed(&self) {
        self.since.set(None);
    }

    /// The question may come up under the hands of someone who is writing elsewhere: each key that writes
    /// makes it deaf again, and so does each Enter or Space not heard, so that the Enter that ends what they
    /// write is no answer. Arrows and Tab do not.
    pub fn deaf_to_writing(&self) {
        self.writing.set(true);
    }
}

fn listen(
    window: &gtk::Window,
    question: &gtk::Widget,
    since: Rc<Cell<Option<Instant>>>,
    writing: Rc<Cell<bool>>,
) {
    // by its code, the key that is down
    let down: Rc<Cell<Option<u32>>> = Rc::default();
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let up = down.clone();
    keys.connect_key_released(move |_, _, code, _| {
        if up.get() == Some(code) {
            up.set(None);
        }
    });
    // let go of over another window, the key is not heard here
    let up = down.clone();
    window.connect_is_active_notify(move |_| up.set(None));
    let question = question.downgrade();
    keys.connect_key_pressed(move |_, key, code, held_with| {
        let presses = [
            Key::space,
            Key::KP_Space,
            Key::Return,
            Key::KP_Enter,
            Key::ISO_Enter,
        ];
        if !presses.contains(&key) {
            // with Ctrl, Alt or Super it is a shortcut
            let shortcut = ModifierType::CONTROL_MASK | ModifierType::ALT_MASK | ModifierType::SUPER_MASK;
            let writes = key.to_unicode().is_some_and(|c| !c.is_control());
            if writing.get() && writes && !held_with.intersects(shortcut) && since.get().is_some() {
                since.set(Some(Instant::now()));
            }
            return glib::Propagation::Proceed;
        }
        let held = down.replace(Some(code)) == Some(code);
        let in_it = (question.upgrade())
            .is_some_and(|question| question.state_flags().contains(gtk::StateFlags::FOCUS_WITHIN));
        let deaf = (since.get()).is_some_and(|since| held || since.elapsed() < UNREAD);
        if !(in_it && deaf) {
            return glib::Propagation::Proceed;
        }
        if writing.get() {
            since.set(Some(Instant::now()));
        }
        glib::Propagation::Stop
    });
    window.add_controller(keys);
}

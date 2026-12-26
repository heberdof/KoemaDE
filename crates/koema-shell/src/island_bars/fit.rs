//! What a bar of the Ilha does when its Widgets do not fit its monitor: what is missed least is
//! hidden first ([`level`]), wherever it stands on the bar, and comes back by itself when there is
//! room, the most missed first. The bar scrolling is what is left for a monitor too narrow even for
//! the Widget missed most.
//!
//! A Widget is hidden by the box it sits in, never by its own visibility: a Widget that comes and
//! goes (the media, with no player) keeps its say on it, and what the room hid is not forgotten.
//! A hidden Widget is unmapped, so the keyboard and a screen reader do not reach it, and the keyboard
//! on it goes to the neighbour that is left ([`crate::bar::island_keys`]).

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gtk4::{self as gtk, glib, prelude::*};
use koema_config::island::Widget;

/// How often a bar with a hidden Widget looks for room to bring it back.
const POLL: std::time::Duration = std::time::Duration::from_millis(250);

/// The level of the title of the song, which is hidden by itself, the media's buttons left: the
/// only thing on the bar that shortens before it goes.
const TITLE: u8 = 2;

/// The order the Widgets leave a bar that has no room for them, the lowest first; of two on the same
/// level, the one further right.
fn level(widget: &Widget) -> u8 {
    match widget {
        Widget::Weather => 1,
        // TITLE is 2
        Widget::NetworkSpeed | Widget::CpuMemory => 3,
        Widget::WindowTitle { .. } => 4,
        Widget::Calendar => 5,
        Widget::Tiling | Widget::TilingLayout | Widget::TilingControl { .. } | Widget::Stack => 6,
        Widget::Brightness | Widget::Bluetooth | Widget::Volume => 7,
        Widget::Media => 8,
        Widget::DoNotDisturb | Widget::Timer => 9,
        Widget::KeyboardLayout | Widget::Network | Widget::Battery | Widget::Clock => 10,
        Widget::QuickSettings | Widget::Workspaces => 11,
        Widget::Notifications | Widget::Privacy => 12,
    }
}

/// What the room may hide: a Widget, by the box it sits in, or the title of the song.
struct Slot {
    /// What is hidden.
    slot: gtk::Widget,
    /// What says whether it is wanted on the bar.
    view: gtk::Widget,
    level: u8,
    /// Hidden by the room.
    squeezed: Cell<bool>,
    /// The width it took when it was hidden, which it needs again to come back.
    width: Cell<i32>,
}

impl Slot {
    /// The box shows what the Widget wants shown, unless the room hid it.
    fn follow(&self) {
        if self.squeezed.get() && !self.view.get_visible() {
            self.squeezed.set(false);
        }
        self.slot
            .set_visible(self.view.get_visible() && !self.squeezed.get());
    }

    /// Hidden, remembering the `width` that left with it.
    fn squeeze(&self, width: impl Fn() -> i32) {
        let before = width();
        self.squeezed.set(true);
        self.slot.set_visible(false);
        self.width.set(before - width());
    }

    fn release(&self) {
        self.squeezed.set(false);
        self.slot.set_visible(self.view.get_visible());
    }
}

#[derive(Clone)]
pub struct Fit(Rc<Inner>);

struct Inner {
    content: gtk::Box,
    held: gtk::ScrolledWindow,
    slots: RefCell<Vec<Rc<Slot>>>,
    /// A check on its way, before the next frame.
    waking: Cell<bool>,
    /// The look every [`POLL`] is running.
    polling: Cell<bool>,
}

impl Fit {
    /// For the Widgets of `content`, which `held` shows up to its `max_content_width`.
    pub fn new(content: &gtk::Box, held: &gtk::ScrolledWindow) -> Self {
        let fit = Self(Rc::new(Inner {
            content: content.clone(),
            held: held.clone(),
            slots: RefCell::default(),
            waking: Cell::new(false),
            polling: Cell::new(false),
        }));
        // the bar grew past its monitor, or the monitor changed
        let weak = Rc::downgrade(&fit.0);
        let wake = move || {
            if let Some(inner) = weak.upgrade() {
                Fit(inner).wake();
            }
        };
        let on_change = wake.clone();
        held.hadjustment().connect_changed(move |_| on_change());
        held.connect_max_content_width_notify(move |_| wake());
        fit
    }

    /// The bar's content.
    pub fn content(&self) -> gtk::Box {
        self.0.content.clone()
    }

    /// Forgets the Widgets it knew, for the ones the bar is filled with next.
    pub fn clear(&self) {
        self.0.slots.borrow_mut().clear();
    }

    /// The box `view`, the view of `widget`, sits in on the bar, to be put in a Zona in its place.
    pub fn place(&self, widget: &Widget, view: gtk::Widget) -> gtk::Widget {
        let slot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        slot.append(&view);
        let slot: gtk::Widget = slot.upcast();
        if *widget == Widget::Media
            && let Some(title) = view.first_child()
        {
            // a longer song shortens a title of a bar already at its monitor's width, which
            // changes no width of the bar to wake the check
            let weak = Rc::downgrade(&self.0);
            title.connect_notify_local(Some("label"), move |title, _| {
                let Some(inner) = weak.upgrade() else { return };
                // hidden by the room, it is tried again: what it took is that of the old words
                for slot in inner.slots.borrow().iter().filter(|slot| slot.slot == *title) {
                    slot.width.set(0);
                }
                Fit(inner).wake();
            });
            self.keep(TITLE, title, view.clone());
        }
        self.keep(level(widget), slot.clone(), view);
        slot
    }

    /// Follows `view`, hiding `slot` with it and when the room asks, `level` in turn.
    fn keep(&self, level: u8, slot: gtk::Widget, view: gtk::Widget) {
        let slot = Rc::new(Slot {
            level,
            slot,
            view: view.clone(),
            squeezed: Cell::new(false),
            width: Cell::new(0),
        });
        slot.follow();
        let weak = Rc::downgrade(&slot);
        let fit = Rc::downgrade(&self.0);
        view.connect_visible_notify(move |_| {
            if let (Some(slot), Some(inner)) = (weak.upgrade(), fit.upgrade()) {
                slot.follow();
                Fit(inner).wake();
            }
        });
        self.0.slots.borrow_mut().push(slot);
    }

    /// Checks the bar before the next frame, once however many times it is asked.
    pub fn wake(&self) {
        if self.0.waking.replace(true) {
            return;
        }
        let fit = self.clone();
        glib::idle_add_local_full(glib::Priority::HIGH, move || {
            fit.0.waking.set(false);
            fit.settle();
            glib::ControlFlow::Break
        });
    }

    /// While a Widget is hidden, looks again every so often: what freed room for it (a title that
    /// got shorter) tells nothing to wake the check, and a frame clock that ticks for it would
    /// never let a small machine idle.
    fn poll(&self) {
        let slots = self.0.slots.borrow();
        if !slots.iter().any(|slot| slot.squeezed.get()) || self.0.polling.replace(true) {
            return;
        }
        // weak: a bar taken off the screen with a Widget hidden would be kept, and looked at, for ever
        let fit = Rc::downgrade(&self.0);
        glib::timeout_add_local(POLL, move || {
            let Some(fit) = fit.upgrade().map(Fit) else {
                return glib::ControlFlow::Break;
            };
            fit.settle();
            let squeezed = fit.0.slots.borrow().iter().any(|slot| slot.squeezed.get());
            if !squeezed {
                fit.0.polling.set(false);
            }
            if squeezed {
                glib::ControlFlow::Continue
            } else {
                glib::ControlFlow::Break
            }
        });
    }

    /// Hides by [`level`] until the bar fits its room, and brings the last hidden one back if it
    /// fits with all it has now. The same rule both ways: what hides a Widget is what keeps the next
    /// check from showing it again.
    pub fn settle(&self) {
        let Inner {
            content, held, slots, ..
        } = &*self.0;
        let room = held.max_content_width();
        let slots = slots.borrow();
        for slot in slots.iter() {
            slot.follow();
        }
        // the order they leave in: by level, the further right first
        let mut order: Vec<&Rc<Slot>> = slots.iter().rev().collect();
        order.sort_by_key(|slot| slot.level);
        let least = || content.measure(gtk::Orientation::Horizontal, -1).0;
        // what the bar needs for something of `level` to stay: what leaves before the title of the
        // song does so for the title to be whole, the rest once it is as short as it gets
        let needed = |level: u8| {
            let title = slots
                .iter()
                .find(|slot| slot.level == TITLE && slot.view.get_visible() && slot.slot.get_visible());
            let whole = title.filter(|_| level < TITLE).map_or(0, |title| {
                let (min, natural, ..) = title.slot.measure(gtk::Orientation::Horizontal, -1);
                (natural - min).max(verses_room(&title.slot))
            });
            least() + whole
        };
        let widgets = || {
            slots
                .iter()
                .filter(|slot| slot.level != TITLE && slot.slot.get_visible())
                .count()
        };
        for slot in &order {
            if !slot.slot.get_visible() || !slot.view.get_visible() {
                continue;
            }
            if needed(slot.level) <= room {
                break;
            }
            // the Widget missed most stays, for the bar to scroll when not even it fits
            if slot.level != TITLE && widgets() <= 1 {
                break;
            }
            slot.squeeze(least);
        }
        if let Some(back) = order.iter().rev().find(|slot| slot.squeezed.get())
            && needed(back.level) + back.width.get() <= room
        {
            back.release();
            if needed(back.level) > room {
                back.squeeze(least);
            }
        }
        drop(slots);
        self.poll();
    }
}

/// With the lyrics in the title's place, what the letters chosen for them take over the narrowest
/// the title gets: the same for every verse, so no Widget comes and goes with them. Zero otherwise.
fn verses_room(title: &gtk::Widget) -> i32 {
    let Some(label) = title.first_child().and_downcast::<gtk::Label>() else {
        return 0;
    };
    let letters = label.css_classes().iter().find_map(|class| {
        class
            .strip_prefix(koema_shell::zones::VERSES)?
            .parse::<i32>()
            .ok()
    });
    letters.map_or(0, |letters| {
        let metrics = label.pango_context().metrics(None, None);
        let letter = metrics
            .approximate_char_width()
            .max(metrics.approximate_digit_width());
        letter * letters / gtk::pango::SCALE - label.measure(gtk::Orientation::Horizontal, -1).0
    })
}

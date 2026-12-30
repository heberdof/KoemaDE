//! The memory a page leaves behind. The pictures of an app's page are big once decoded; glibc keeps
//! what was freed in its heaps (its limit for what is mapped alone grows with each free of a big
//! block), so the window stayed 200 MB fatter after ten pages. A moment after a page is left the
//! allocator is asked to give back what is free.

use std::{
    cell::RefCell,
    collections::HashMap,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

use gtk4::{gio, glib, prelude::*};

unsafe extern "C" {
    fn malloc_trim(pad: usize) -> i32;
}

/// How long after the last page change the memory is given back: a person clicking through pages
/// asks for it once, when they stop.
const AFTER: Duration = if cfg!(test) { Duration::from_millis(60) } else { Duration::from_secs(2) };

/// How many times the memory was asked back.
pub static GIVEN_BACK: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static PENDING: RefCell<Option<glib::SourceId>> = const { RefCell::new(None) };
}

/// Gives back what is free, on a thread of its own so the window never waits for it.
fn give_back() {
    GIVEN_BACK.fetch_add(1, Ordering::Relaxed);
    drop(gio::spawn_blocking(|| {
        // SAFETY: `malloc_trim` only returns free memory to the system; it takes no pointer
        unsafe { malloc_trim(0) };
    }));
}

/// A page was left: asks for the memory it freed back, once `AFTER` has passed without another.
pub fn after_leaving_a_page() {
    PENDING.with(|pending| {
        if let Some(old) = pending.borrow_mut().take() {
            old.remove();
        }
        *pending.borrow_mut() = Some(glib::timeout_add_local_once(AFTER, || {
            PENDING.with(|pending| pending.borrow_mut().take());
            give_back();
        }));
    });
}

thread_local! {
    /// For the tests only: each widget seen in the window, and whether the page or the card it was in was left.
    static NOTED: RefCell<HashMap<*mut gtk4::ffi::GtkWidget, (glib::WeakRef<gtk4::Widget>, bool)>> = RefCell::default();
}

/// Notes `widget` and what is in it.
fn note(widget: &gtk4::Widget, left: bool) {
    NOTED.with_borrow_mut(|noted| {
        let (seen, was_left) = noted.entry(widget.as_ptr()).or_default();
        // a new widget may be where one already freed was
        if seen.upgrade().is_none() {
            (*seen, *was_left) = (widget.downgrade(), false);
        }
        *was_left |= left;
    });
    let mut child = widget.first_child();
    while let Some(widget) = child {
        note(&widget, left);
        child = widget.next_sibling();
    }
}

/// For the tests only: notes what `window` shows at each frame it paints, for what is taken off a page before it
/// is left. It wakes nothing by itself: there is a test that counts the times the Loja wakes.
pub fn note_what_is_shown(window: &impl IsA<gtk4::Widget>) {
    if koema_shell::test_var!("KOEMA_LOJA_SOBRAS").is_none() {
        return;
    }
    window.connect_realize(|window| {
        let (clock, window) = (window.frame_clock().expect("a window on the screen has one"), window.as_ref().downgrade());
        clock.connect_after_paint(move |_| {
            if let Some(window) = window.upgrade() {
                note(&window, false);
            }
        });
    });
}

/// For the tests only: notes every widget of the `page` being left, or of the card being closed, and a moment
/// later writes in the file `KOEMA_LOJA_SOBRAS` names how many widgets are still alive of all those left so far,
/// and of those seen that are no longer in the window. It does not see what is in a folded file (out of the
/// tree) nor what is not a widget.
pub fn note_what_is_left(page: &gtk4::Widget) {
    let Some(file) = koema_shell::test_var!("KOEMA_LOJA_SOBRAS") else { return };
    note(page, true);
    glib::timeout_add_local_once(Duration::from_millis(500), move || {
        let alive = NOTED.with_borrow_mut(|noted| {
            noted.retain(|_, (widget, _)| widget.upgrade().is_some());
            let still = noted.values().filter_map(|(widget, left)| widget.upgrade().filter(|widget| *left || widget.root().is_none()));
            still.map(|widget| widget.downcast_ref::<gtk4::Label>().map_or(widget.type_().name().to_owned(), |label| format!("{:?}", label.text()))).collect::<Vec<_>>()
        });
        let _ = std::fs::write(file, format!("{} {}\n", alive.len(), alive.join(" ")));
    });
}

/// The tests of the bin that run the main context (this one's and `opening`'s) take turns: they
/// share the thread-default context, and a closure made on one thread is not run on another.
#[cfg(test)]
pub static CONTEXT: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    fn run_for(time: Duration) {
        let end = std::time::Instant::now() + time;
        let context = glib::MainContext::default();
        while std::time::Instant::now() < end {
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_memory_is_asked_back_once_after_a_run_of_pages_and_again_after_the_next() {
        let _turn = CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let before = GIVEN_BACK.load(Ordering::Relaxed);
        // ten pages one after the other: nothing yet, then once
        for _ in 0..10 {
            after_leaving_a_page();
            run_for(Duration::from_millis(10));
        }
        assert_eq!(GIVEN_BACK.load(Ordering::Relaxed), before);
        run_for(Duration::from_millis(300));
        assert_eq!(GIVEN_BACK.load(Ordering::Relaxed), before + 1);
        // nothing is asked while nothing happens
        run_for(Duration::from_millis(300));
        assert_eq!(GIVEN_BACK.load(Ordering::Relaxed), before + 1);
        after_leaving_a_page();
        run_for(Duration::from_millis(300));
        assert_eq!(GIVEN_BACK.load(Ordering::Relaxed), before + 2);
    }
}

//! What the pages ask to be saved. A save waits for the disk, seconds on a busy one, and the window
//! must not wait with it: the changes go to `koema-config`'s queue, written in a thread of its own,
//! and whoever asked is told later how it went.

use std::{
    cell::{Cell, RefCell},
    os::fd::AsRawFd,
    rc::Rc,
    sync::{
        atomic::{AtomicI32, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use gettextrs::gettext;
use gtk4::{
    gdk, gio,
    glib::{self, ffi},
    prelude::*,
};
use koema_config::{FileError, Written};

type Answer = Rc<dyn Fn(Result<(), &FileError>)>;

struct Asked {
    /// Those of its changes that still wait.
    changes: Vec<u64>,
    answer: Answer,
}

thread_local! {
    static ASKED: RefCell<Vec<Asked>> = RefCell::default();
}

/// Runs `make`, and has `answer` called once the changes it made are all saved, or when one is
/// refused. With what `make` gave, whether anything waits: if not, `answer` is never called.
pub fn asking<T>(make: impl FnOnce() -> T, answer: impl Fn(Result<(), &FileError>) + 'static) -> (T, bool) {
    let before = koema_config::changes();
    let made = make();
    let changes: Vec<u64> = (before + 1..=koema_config::changes()).collect();
    let waits = !changes.is_empty();
    if waits {
        let answer = Rc::new(answer);
        ASKED.with_borrow_mut(|asked| asked.push(Asked { changes, answer }));
    }
    (made, waits)
}

fn tell(written: &Written) {
    let mut told: Vec<Answer> = Vec::new();
    ASKED.with_borrow_mut(|asked| {
        asked.retain_mut(|one| {
            let waiting = one.changes.len();
            one.changes.retain(|change| !written.changes.contains(change));
            let over = one.changes.len() < waiting && (one.changes.is_empty() || written.result.is_err());
            if over {
                told.push(one.answer.clone());
            }
            !over
        });
    });
    for answer in told {
        answer(written.result.as_ref().copied());
    }
}

pub fn not_written(error: &FileError) {
    eprintln!(
        "{} {error}",
        gettext("Painel de Configurações: a opção não foi gravada:")
    );
}

/// A write that is not asked for yet: `source` asks for it later.
struct Later {
    id: u64,
    source: glib::SourceId,
    write: Box<dyn FnOnce()>,
}

thread_local! {
    static LATER: RefCell<Vec<Later>> = RefCell::default();
}

/// Has `write` run once the control it is of settles, in place of the one it had waiting, `before`.
/// Gives what the next step is to pass as `before`.
pub fn once_settled(before: Option<u64>, write: impl FnOnce() + 'static) -> u64 {
    if let Some(later) = before.and_then(taken) {
        later.source.remove();
    }
    wait(write, |ask| {
        glib::timeout_add_local_once(koema_config::SAVE_SETTLE, ask)
    })
}

/// Has `write` run once GTK is done with what it is doing now.
pub fn next_turn(write: impl FnOnce() + 'static) {
    wait(write, glib::idle_add_local_once);
}

fn wait(write: impl FnOnce() + 'static, start: impl FnOnce(Box<dyn FnOnce()>) -> glib::SourceId) -> u64 {
    thread_local!(static LAST: Cell<u64> = const { Cell::new(0) });
    let id = LAST.get() + 1;
    LAST.set(id);
    let source = start(Box::new(move || {
        if let Some(later) = taken(id) {
            (later.write)();
        }
    }));
    let write = Box::new(write);
    LATER.with_borrow_mut(|all| all.push(Later { id, source, write }));
    id
}

fn taken(id: u64) -> Option<Later> {
    LATER.with_borrow_mut(|all| {
        let at = all.iter().position(|later| later.id == id)?;
        Some(all.remove(at))
    })
}

/// Whether the write [`once_settled`] gave `id` for still waits.
pub fn is_later(id: u64) -> bool {
    LATER.with_borrow(|all| all.iter().any(|later| later.id == id))
}

/// Runs what [`once_settled`] and [`next_turn`] have waiting, now: the window is closing, and with
/// nothing asked for yet the Painel would end without it.
pub fn no_later() {
    for later in LATER.take() {
        later.source.remove();
        (later.write)();
    }
}

/// How long the end of the session waits for the disk: what a silent one does not take is lost.
const ENDING: Duration = Duration::from_secs(2);

/// GTK's connection to Koema Comp, once there is one.
static CONNECTION: AtomicI32 = AtomicI32::new(-1);

/// Has the Painel end as closing its window does when something else ends it: a signal, or Koema Comp
/// gone, which asks no window to close as the session ends. Before GTK opens its display: GTK ends the
/// program as soon as it finds the connection broken, in a source of the first priority there is, and
/// among those the first attached looks first.
pub fn watch_the_end() {
    // the end of a session brings both, in any order: either would end the Painel before it has written
    const SIGHUP: i32 = 1;
    const SIGTERM: i32 = 15;
    for signal in [SIGHUP, SIGTERM] {
        glib_unix::unix_signal_add_local_once(signal, || end());
    }
    unsafe extern "C" fn prepare(_: *mut ffi::GSource, _: *mut i32) -> ffi::gboolean {
        end_if_gone();
        ffi::GFALSE
    }
    unsafe extern "C" fn check(_: *mut ffi::GSource) -> ffi::gboolean {
        end_if_gone();
        ffi::GFALSE
    }
    let looks = Box::leak(Box::new(ffi::GSourceFuncs {
        prepare: Some(prepare),
        check: Some(check),
        // never ready
        dispatch: None,
        finalize: None,
        closure_callback: None,
        closure_marshal: None,
    }));
    // SAFETY: the functions live as long as the program, and the source holds nothing of its own; the
    // main context, which runs them in this thread, keeps it. A panic in them ends the program there: it
    // does not go through GLib's own code.
    unsafe {
        let source = ffi::g_source_new(looks, size_of::<ffi::GSource>() as u32);
        ffi::g_source_set_priority(source, i32::MIN);
        ffi::g_source_attach(source, std::ptr::null_mut());
        ffi::g_source_unref(source);
    }
}

/// The display GTK opened, for [`watch_the_end`].
pub fn opened(display: &gdk::Display) {
    let connection = (display.downcast_ref::<gdk4_wayland::WaylandDisplay>())
        .and_then(|display| wayland_client::Proxy::backend(&display.wl_display()?).upgrade());
    if let Some(connection) = connection {
        CONNECTION.store(connection.poll_fd().as_raw_fd(), Ordering::Relaxed);
    }
}

fn end_if_gone() {
    let mut connection = ffi::GPollFD {
        fd: CONNECTION.load(Ordering::Relaxed),
        events: 0,
        revents: 0,
    };
    // SAFETY: one descriptor, given for the call alone; none yet, -1, is passed over. It is GTK's, which
    // keeps it open as long as the main context runs: here it is only looked at.
    let broken = unsafe { ffi::g_poll(&mut connection, 1, 0) } > 0;
    if broken && u32::from(connection.revents) & (ffi::G_IO_HUP | ffi::G_IO_ERR) != 0 {
        // Koema Comp's reason, if it gave one, is still unread, and GTK may be about to read it
        eprintln!("Painel de Configurações: a conexão com o Koema Comp acabou.");
        end();
    }
}

fn end() -> ! {
    let by = Instant::now() + ENDING;
    no_later();
    // before the monitors go back: a save the disk refuses takes with it those after it in its file
    let in_time = written(by) && {
        crate::monitors_view::undo();
        written(by)
    };
    let late = koema_config::files_to_write().join(", ");
    // the disk may have answered since
    if !in_time && !late.is_empty() {
        eprintln!(
            "Painel de Configurações: o disco não respondeu a tempo; a última mudança em {late} pode não ter sido gravada."
        );
    }
    std::process::exit(0)
}

/// Whether the disk answered for all that waited until `by`.
fn written(by: Instant) -> bool {
    let (done, written) = mpsc::channel();
    // GTK is not gone back to: without its display it would end the program before the disk answers
    std::thread::spawn(move || {
        while koema_config::anything_to_write() {
            if let Err(error) = koema_config::write_next().result {
                not_written(&error);
            }
        }
        let _ = done.send(());
    });
    written.recv_timeout(by.saturating_duration_since(Instant::now())).is_ok()
}

/// Writes what waits, one change at a time. The Painel stays running until the last is written, even
/// with its window closed.
pub fn save() {
    thread_local!(static SAVING: Cell<bool> = const { Cell::new(false) });
    glib::MainContext::default().invoke(|| {
        if SAVING.replace(true) {
            return;
        }
        let running = gio::Application::default().map(|app| app.hold());
        glib::spawn_future_local(async move {
            while koema_config::anything_to_write() {
                let Ok(written) = gio::spawn_blocking(koema_config::write_next).await else {
                    continue;
                };
                tell(&written);
                if let Err(error) = &written.result {
                    not_written(error);
                    // at once: what is on the screen is chosen by its place in the file
                    crate::view::read_again();
                }
            }
            SAVING.set(false);
            drop(running);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_waits_is_written_once_and_in_order_as_the_window_closes() {
        let done: Rc<RefCell<Vec<&str>>> = Rc::default();
        let write = |what| {
            let done = done.clone();
            move || done.borrow_mut().push(what)
        };
        let step = once_settled(None, write("a step the next one takes the place of"));
        next_turn(write("a choice"));
        let step = once_settled(Some(step), write("the last step"));
        assert!(is_later(step));
        no_later();
        assert_eq!(*done.borrow(), ["a choice", "the last step"]);
        assert!(!is_later(step));
        // nor when their time comes, or at a second request to close
        std::thread::sleep(2 * koema_config::SAVE_SETTLE);
        while glib::MainContext::default().iteration(false) {}
        no_later();
        assert_eq!(done.borrow().len(), 2);
        // and with no window closing, when their time comes
        once_settled(None, write("a step"));
        next_turn(write("another choice"));
        while done.borrow().len() < 4 {
            glib::MainContext::default().iteration(true);
        }
        // each once, in no given order: on a busy machine the time of both may have come together
        let mut later = done.borrow()[2..].to_vec();
        later.sort_unstable();
        assert_eq!(later, ["a step", "another choice"]);
    }
}

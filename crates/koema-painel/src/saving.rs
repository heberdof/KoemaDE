//! What the pages ask to be saved. A save waits for the disk, seconds on a busy one, and the window
//! must not wait with it: the changes go to `koema-config`'s queue, written in a thread of its own,
//! and whoever asked is told later how it went.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gettextrs::gettext;
use gtk4::{gio, glib, prelude::*};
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

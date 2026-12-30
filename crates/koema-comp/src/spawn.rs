//! Starting other programs from Koema Comp.

use std::{
    os::unix::process::CommandExt,
    process::Command,
    sync::{
        Mutex, Once, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

/// The soft limit of open files Koema Comp was started with, once it has raised its own.
static STARTED_WITH: OnceLock<libc::rlim_t> = OnceLock::new();

/// Lets Koema Comp open as many files as the system allows it. Every client costs it some, an
/// installed system starts a program with 1024, and past the limit the session ends with it. What
/// it starts does not get this one: see [`own_open_files`].
pub fn raise_open_files() {
    // once: a second caller at the same time would keep the raised limit as the one it started with
    static RAISED: Once = Once::new();
    // SAFETY: plain libc calls on a value on this stack
    RAISED.call_once(|| unsafe {
        let mut limit: libc::rlimit = std::mem::zeroed();
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) != 0 {
            return;
        }
        let started_with = std::mem::replace(&mut limit.rlim_cur, limit.rlim_max);
        if libc::setrlimit(libc::RLIMIT_NOFILE, &limit) == 0 {
            let _ = STARTED_WITH.set(started_with);
        }
    });
}

/// Makes `command` start with the limit of open files Koema Comp was started with, not the one it
/// raised for itself: a program that goes over every number up to the limit takes for ever with a
/// huge one, and one that uses `select` breaks past 1024. Every program started here goes through
/// this or [`unblock_signals`], but for XWayland, which Smithay starts: it raises its own limit to the
/// hard one as it starts, whatever it was given.
pub fn own_open_files(command: &mut Command) -> &mut Command {
    let Some(&started_with) = STARTED_WITH.get() else {
        return command;
    };
    // SAFETY: runs between fork and exec; both calls are async-signal-safe and allocate nothing
    unsafe {
        command.pre_exec(move || {
            let mut limit: libc::rlimit = std::mem::zeroed();
            if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            limit.rlim_cur = started_with;
            if libc::setrlimit(libc::RLIMIT_NOFILE, &limit) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        })
    }
}

/// Makes `command` start with no signal blocked, and with [its own limit of open
/// files](own_open_files). Koema Comp blocks SIGTERM, SIGINT and SIGHUP to
/// read them from its event loop, and a child inherits the block: without this the Koema Shell
/// and every app started by Koema Comp could not be ended by `kill`, nor by Ctrl + C.
pub fn unblock_signals(command: &mut Command) -> &mut Command {
    // SAFETY: runs between fork and exec; both calls are async-signal-safe and allocate nothing
    unsafe {
        own_open_files(command).pre_exec(|| {
            let mut none = std::mem::zeroed();
            libc::sigemptyset(&mut none);
            if libc::sigprocmask(libc::SIG_SETMASK, &none, std::ptr::null_mut()) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        })
    }
}

/// The signals Koema Comp blocks to read them from its event loop.
const SIGNALS: [libc::c_int; 3] = [libc::SIGTERM, libc::SIGINT, libc::SIGHUP];

/// Runs `start` with Koema Comp's signals unblocked on this thread, so a program it starts does
/// not inherit the block: for one started by a library, out of reach of [`unblock_signals`], as
/// XWayland by Smithay. One that arrives meanwhile is held by a handler and raised again once
/// blocked, so the event loop still reads it.
pub fn with_signals_unblocked<T>(start: impl FnOnce() -> T) -> T {
    static ARRIVED: AtomicU64 = AtomicU64::new(0);
    // one at a time: a second one would take the first one's handler for the previous one
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    extern "C" fn hold(signal: libc::c_int) {
        ARRIVED.fetch_or(1 << signal, Ordering::SeqCst);
    }
    let _one = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    // SAFETY: plain libc calls on values on this stack; the handler only touches an atomic, and
    // exec puts the default action back in the child
    unsafe {
        let mut signals = std::mem::zeroed();
        libc::sigemptyset(&mut signals);
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = hold as extern "C" fn(libc::c_int) as libc::sighandler_t;
        libc::sigemptyset(&mut action.sa_mask);
        let mut previous: [libc::sigaction; 3] = std::mem::zeroed();
        for (&signal, previous) in SIGNALS.iter().zip(&mut previous) {
            libc::sigaddset(&mut signals, signal);
            libc::sigaction(signal, &action, previous);
        }
        let mut mask = std::mem::zeroed();
        libc::pthread_sigmask(libc::SIG_UNBLOCK, &signals, &mut mask);
        let started = start();
        libc::pthread_sigmask(libc::SIG_SETMASK, &mask, std::ptr::null_mut());
        for (&signal, previous) in SIGNALS.iter().zip(&previous) {
            libc::sigaction(signal, previous, std::ptr::null_mut());
        }
        let arrived = ARRIVED.swap(0, Ordering::SeqCst);
        for signal in SIGNALS.into_iter().filter(|signal| arrived & 1 << signal != 0) {
            // to this thread, which blocks it again: pending for the event loop
            libc::raise(signal);
        }
        started
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::ExitStatusExt;

    use super::*;

    #[test]
    fn a_signal_that_arrives_while_unblocked_is_pending_again_once_blocked() {
        unsafe {
            let mut hup = std::mem::zeroed();
            libc::sigemptyset(&mut hup);
            libc::sigaddset(&mut hup, libc::SIGHUP);
            libc::pthread_sigmask(libc::SIG_BLOCK, &hup, std::ptr::null_mut());
            with_signals_unblocked(|| libc::raise(libc::SIGHUP));
            let none = libc::timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            assert_eq!(
                libc::sigtimedwait(&hup, std::ptr::null_mut(), &none),
                libc::SIGHUP,
                "pending, for the event loop to read"
            );
        }
    }

    #[test]
    fn a_program_started_while_sigterm_is_blocked_can_still_be_ended_by_it() {
        // as Koema Comp's main thread does; a test runs on its own thread, so nothing else is hit
        unsafe {
            let mut term = std::mem::zeroed();
            libc::sigemptyset(&mut term);
            libc::sigaddset(&mut term, libc::SIGTERM);
            libc::pthread_sigmask(libc::SIG_BLOCK, &term, std::ptr::null_mut());
        }
        let ended = |command: &mut Command| command.args(["-c", "kill -TERM $$; exit 7"]).status().unwrap();
        assert_eq!(
            ended(&mut Command::new("sh")).code(),
            Some(7),
            "the block is inherited"
        );
        assert_eq!(
            ended(unblock_signals(&mut Command::new("sh"))).signal(),
            Some(libc::SIGTERM)
        );
    }
}

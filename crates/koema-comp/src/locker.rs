//! Starts the lock screen (`koema-lock`) when the session is to be locked: by the shortcut, the
//! Koema Shell's button, logind's `Lock`, the idle time and the sleep. Nobody else can lock the
//! session: Koema Comp hands the lock screen a connection it made itself (`WAYLAND_SOCKET`) and
//! marks it [`ClientState::is_locker`], and only that connection is offered `ext-session-lock`.
//! A lock screen that died leaves the session locked, and another is started at once, [`TRIES`] times
//! in [`TRIES_WITHIN`]; if they die too the session stays locked and black, and the next request
//! starts another. One that hangs before it asks for the lock is ended after [`ASKS_WITHIN`], and
//! counts as dead, with the session unlocked too: it was asked to lock, and nobody may be there.

use std::{
    os::{
        fd::{AsRawFd, BorrowedFd},
        unix::{net::UnixStream, process::CommandExt},
    },
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::Arc,
    time::Duration,
};

use gettextrs::gettext;
use smithay::reexports::{
    rustix::{
        io::{Errno, FdFlags, fcntl_setfd},
        process::{Signal, getpid, getppid, set_parent_process_death_signal},
    },
    wayland_server::{Client, DisplayHandle, Resource, backend::DisconnectReason},
};

use crate::{ClientState, State};

#[derive(Default)]
pub(crate) struct Locker {
    program: Option<PathBuf>,
    /// Looks for it again: it may be installed or removed with the session running.
    find: Option<Box<dyn Fn() -> Option<PathBuf>>>,
    child: Option<Child>,
    /// The connection it was handed.
    client: Option<Client>,
    /// When `child` was started.
    started: Duration,
    /// Ended by Koema Comp, and not reaped yet.
    ended: Vec<Child>,
    /// The last one was ended because it hung, and none was started since.
    hung: bool,
    /// `child` asked for the lock: with that lock dead, so is it, whether it ended yet or not.
    pub(crate) had_the_lock: bool,
    /// When each one was started in the place of a dead one, in the last [`TRIES_WITHIN`]; or when
    /// the last that hung was ended, so that three in a row that hang are three.
    tries: Vec<Duration>,
    /// They all died: none is started until the lock is asked for.
    gave_up: bool,
}

/// The lock screens started in the place of dead ones, at most, in [`TRIES_WITHIN`]: one that dies
/// as it starts is not started for ever.
const TRIES: usize = 3;
const TRIES_WITHIN: Duration = Duration::from_secs(10);
/// A lock screen that did not ask for the lock in this time hangs; a disk that is busy may delay a good
/// one, and asking again starts another.
const ASKS_WITHIN: Duration = Duration::from_secs(10);

impl Locker {
    /// Ends the lock screen, which is reaped later: nothing waits for it. Its connection goes now, or a
    /// lock it asked for just before would be taken for one of the next.
    fn end(&mut self, dh: &DisplayHandle) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            self.ended.push(child);
        }
        if let Some(client) = self.client.take() {
            let gone = DisconnectReason::ConnectionClosed;
            dh.backend_handle().kill_client(client.id(), gone);
        }
    }
}

impl Drop for Locker {
    /// Koema Comp is ending: so is the lock screen.
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Where the PAM service of `koema-lock` is configured (as `koema-lock` itself looks).
pub const PAM_FILES: [&str; 2] = ["/etc/pam.d/koema-lock", "/usr/lib/pam.d/koema-lock"];

/// The lock screen at `program`, where [`koema_config::own_program`] says it is: never one of the
/// `PATH`, which would be given the lock and the password. None is found unless one of
/// `pam_files` exists: a lock screen that cannot check a password (PAM falls back to denying
/// everything) would lock the session for good.
pub fn find_locker(program: PathBuf, pam_files: &[&Path]) -> Option<PathBuf> {
    if !pam_files.iter().any(|file| file.is_file()) {
        return None;
    }
    Some(program).filter(|program| program.is_file())
}

/// The lock screen of the session: the `koema-lock` beside the running program, else the installed one.
pub fn locker_of_the_session(pam_files: &[&Path]) -> Option<PathBuf> {
    find_locker(koema_config::own_program::own_program("koema-lock"), pam_files)
}

impl State {
    /// Names the program that is the lock screen, or takes it back. With none, the shortcut and
    /// the Koema Shell's button lock nothing (see [`can_lock`](Self::can_lock)). A test names
    /// `fake_lock` here, and a window of another session names nothing.
    pub fn set_locker(&mut self, program: Option<PathBuf>) {
        self.lock.locker.program = program;
    }

    /// The program that is the lock screen is the one `find` gives, now, at each sleep and each
    /// time the lock is asked for; whether there is one now.
    pub fn set_locker_finder(&mut self, find: impl Fn() -> Option<PathBuf> + 'static) -> bool {
        self.lock.locker.program = find();
        self.lock.locker.find = Some(Box::new(find));
        self.lock.locker.program.is_some()
    }

    /// Looks again for the lock screen. Not with the session locked: only a lock screen gets the user out.
    pub(crate) fn find_locker_again(&mut self) {
        if !self.is_locked()
            && let Some(find) = &self.lock.locker.find
        {
            self.lock.locker.program = find();
        }
    }

    /// Whether a lock asked for will be answered.
    pub fn can_lock(&self) -> bool {
        self.lock.ask.is_some() || self.lock.locker.program.is_some()
    }

    /// The process of the lock screen Koema Comp started, until it is reaped (see
    /// [`tick_session`](Self::tick_session)).
    pub fn locker_pid(&self) -> Option<u32> {
        self.lock.locker.child.as_ref().map(Child::id)
    }

    /// Notices that the lock screen ended, and reaps it; one that hangs is ended.
    pub(crate) fn reap_locker(&mut self) {
        let now = self.origins_now();
        let locker = &mut self.lock.locker;
        locker
            .ended
            .retain_mut(|child| child.try_wait().is_ok_and(|status| status.is_none()));
        let ended = locker
            .child
            .as_mut()
            .is_some_and(|child| child.try_wait().is_ok_and(|status| status.is_some()));
        if ended {
            locker.child = None;
            if std::mem::take(&mut self.lock.asked) {
                self.tell_not_locked();
            }
        } else if locker.child.is_some() && !locker.had_the_lock && now >= locker.started + ASKS_WITHIN {
            locker.end(&self.display_handle);
            locker.hung = true;
            locker.tries.fill(now);
            self.lock.asked = false;
        }
    }

    /// Whether a lock screen that locked the session is alive to unlock it.
    pub(crate) fn lock_screen_lives(&self) -> bool {
        self.lock.object.as_ref().is_some_and(|held| held.is_alive())
    }

    /// Ends a lock screen that did not ask for the lock yet.
    pub(crate) fn end_starting_locker(&mut self) {
        if !self.lock.locker.had_the_lock {
            self.lock.locker.end(&self.display_handle);
        }
    }

    /// Of a lock screen whose lock is dead the process goes too: it may take a while to end.
    fn bury_locker(&mut self) {
        self.reap_locker();
        let locker = &mut self.lock.locker;
        if self.lock.object.as_ref().is_some_and(|held| held.is_alive()) || !locker.had_the_lock {
            return;
        }
        locker.end(&self.display_handle);
    }

    /// After each dispatch: with the session locked and its lock screen dead, or unlocked and the
    /// one that was to lock it ended because it hung, starts another.
    pub(crate) fn replace_dead_locker(&mut self) {
        let locked = self.is_locked();
        let wanted = if locked {
            !self.lock_screen_lives()
        } else {
            self.lock.locker.hung
        };
        if !wanted || self.lock.locker.gave_up {
            return;
        }
        let Some(program) = self.lock.locker.program.clone() else {
            return;
        };
        self.bury_locker();
        // it is starting
        if self.lock.locker.child.is_some() {
            return;
        }
        let now = self.origins_now();
        let locker = &mut self.lock.locker;
        locker.tries.retain(|at| now < *at + TRIES_WITHIN);
        if locker.tries.len() == TRIES {
            locker.gave_up = true;
            if !locked {
                self.tell_not_locked();
            }
            let said = if locked {
                gettext(
                    "Koema Comp: a tela de bloqueio terminou várias vezes seguidas; a sessão continua trancada, e pedir o bloqueio de novo inicia outra",
                )
            } else {
                gettext(
                    "Koema Comp: a tela de bloqueio não respondeu várias vezes seguidas; a sessão não foi trancada",
                )
            };
            return eprintln!("{said}");
        }
        locker.tries.push(now);
        let said = if locked {
            gettext("Koema Comp: a tela de bloqueio terminou com a sessão trancada; iniciando outra")
        } else {
            gettext(
                "Koema Comp: a tela de bloqueio não respondeu, e a sessão não foi trancada; iniciando outra",
            )
        };
        eprintln!("{said}");
        self.start_locker(&program);
    }

    /// The lock is asked for: the lock screen is started, unless one lives or is starting.
    pub(crate) fn ask_for_lock(&mut self) {
        if let Some(ask) = &mut self.lock.ask {
            return ask();
        }
        self.find_locker_again();
        let Some(program) = self.lock.locker.program.clone() else {
            return self.tell_not_locked();
        };
        self.bury_locker();
        if self.lock.locker.child.is_some() || self.lock_screen_lives() {
            return;
        }
        self.lock.locker.gave_up = false;
        self.lock.locker.tries.clear();
        self.start_locker(&program);
    }

    fn start_locker(&mut self, program: &Path) {
        self.lock.locker.had_the_lock = false;
        self.lock.locker.hung = false;
        match spawn(program, &mut self.display_handle) {
            Ok((child, client)) => {
                self.lock.locker.child = Some(child);
                self.lock.locker.client = Some(client);
                self.lock.locker.started = self.origins_now();
                // a lock screen that takes over from a dead one finds the session locked already
                self.lock.asked = !self.is_locked();
                self.reader_keys.release();
            }
            Err(error) => {
                eprintln!(
                    "{}",
                    gettext("Koema Comp: não foi possível iniciar a tela de bloqueio {program}: {error}")
                        .replace("{program}", &program.to_string_lossy())
                        .replace("{error}", &error.to_string())
                );
                if !self.is_locked() {
                    self.tell_not_locked();
                }
            }
        }
    }
}

/// Must run on Koema Comp's main thread: the kernel's parent-death signal fires when the thread
/// that started the child ends.
fn spawn(program: &Path, dh: &mut DisplayHandle) -> std::io::Result<(Child, Client)> {
    let (server_end, client_end) = UnixStream::pair()?;
    // if the start fails, `client_end` is dropped and this client disconnects by itself
    let client = dh
        .insert_client(
            server_end,
            Arc::new(ClientState {
                is_locker: true,
                ..ClientState::default()
            }),
        )
        .map_err(std::io::Error::other)?;
    let fd = client_end.as_raw_fd();
    let koema_comp = getpid();
    let mut command = Command::new(program);
    command
        .env("WAYLAND_SOCKET", fd.to_string())
        .env_remove("WAYLAND_DISPLAY");
    // Between fork and exec: only async-signal-safe calls. The fd stays close-on-exec in
    // Koema Comp, so no other child can inherit it.
    unsafe {
        command.pre_exec(move || {
            fcntl_setfd(BorrowedFd::borrow_raw(fd), FdFlags::empty())?;
            set_parent_process_death_signal(Some(Signal::TERM))?;
            if getppid() != Some(koema_comp) {
                return Err(Errno::SRCH.into());
            }
            Ok(())
        });
    }
    let child = crate::spawn::unblock_signals(&mut command).spawn()?;
    Ok((child, client))
}

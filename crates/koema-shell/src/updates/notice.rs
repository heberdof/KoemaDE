//! The aviso de atualizações: the Koema Shell looks for updates some minutes after it starts and
//! then once a day (`RefreshCache` without force, then the list: PackageKit's own database, the
//! same list as the Atualizações page), and when the list has updates it has not told of, it
//! posts one Notificação of its own. It posts it as any app does, with `Notify` on the session
//! bus, so the server's rules hold for it as for the others (the Não perturbe sends it to the
//! Histórico) and it is the server that is asked, whoever it is; the click on it comes back as
//! `ActionInvoked`.
//!
//! The check is in the background (no password is asked for it); without PackageKit, or when it
//! refuses or fails, nothing is said but a line in the log.
//!
//! During a Suspensão das atualizações, and for a day after its end by time, that Notificação is not
//! posted. In its place the Koema Shell
//! tells what the state of the package `koema-suspensao` says ([`News`]): that a transaction was
//! stopped, the Liberação, and the end of a suspension by its time, each once.

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use gettextrs::gettext;
use glib::{Variant, variant::ToVariant};

use super::{
    dbus::Source,
    notice_texts,
    suspension::{self, Memory, News, State},
};
use crate::notifications::{
    SUSPENSION,
    dbus::{InTurn, NAME, PATH},
};

/// The icon of the Notificação (Adwaita's; the Aviso falls back to Breeze's name).
pub const ICON: &str = "software-update-available-symbolic";
/// The page of the Painel de Configurações the click opens.
pub const PAGE: &str = "atualizacoes";
/// How long `Notify` is waited for.
const TIMEOUT_MS: i32 = 2000;

/// When the Koema Shell looks.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// After the shell starts.
    pub first: Duration,
    /// Then, again and again.
    pub every: Duration,
}

impl Timing {
    /// About 5 minutes after the login, then once a day, as GNOME does.
    pub const DEFAULT: Self = Self {
        first: Duration::from_secs(5 * 60),
        every: Duration::from_secs(24 * 60 * 60),
    };
}

/// The watch on PackageKit. Dropping it stops the checks.
pub struct Notice(Rc<Inner>);

/// The file the Koema Shell keeps what it told of in: `$XDG_STATE_HOME/koema/`, else
/// `~/.local/state/koema/`. None without a home.
pub fn memory_path() -> Option<PathBuf> {
    let state = std::env::var_os("XDG_STATE_HOME")
        .filter(|state| !state.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))?;
    Some(state.join("koema/atualizacoes-avisadas"))
}

struct Inner {
    source: Source,
    session: gio::DBusConnection,
    /// Runs when the Notificação is clicked: opens the Painel on the page.
    opener: Box<dyn Fn()>,
    /// A check was asked and its end is not seen yet.
    waiting: Cell<bool>,
    /// The ids of the updates the user was told of, kept in `memory` across logins: an update left
    /// alone is not told of again (decided by the owner, 2026-12-06), only new ones.
    announced: RefCell<BTreeSet<String>>,
    memory: Option<PathBuf>,
    /// The id the server gave the Notificação on screen or in the Histórico, 0 for none: the
    /// invitation, or the Liberação, which is one too.
    shown: Cell<u32>,
    /// The same of what the suspension says while it is not over well: the update it stopped, or its
    /// end by time. No invitation takes its place; the Liberação does, and stays here when there is an
    /// invitation beside it.
    warned: Cell<u32>,
    posting: InTurn,
    /// The file with the state of the suspension.
    state: PathBuf,
    /// What was told of the suspension, kept beside `memory`.
    told: RefCell<Memory>,
    follow: RefCell<Option<suspension::Follow>>,
    timer: RefCell<Option<glib::JoinHandle<()>>>,
    heard: RefCell<Option<gio::SignalSubscription>>,
}

impl Notice {
    /// [`Notice::start`], unless the `shell.toml` of the configuration folder `config` says
    /// `updates_notice = false`: then nothing is watched and PackageKit is never asked (a system
    /// that runs from an installation image has nothing to update).
    // shortcut: the key is read once, here: a change holds from the next login; follow the file as the clock's key is followed if anyone needs it at once
    pub fn start_if_wanted(
        config: &Path,
        session: &gio::DBusConnection,
        system: Option<&gio::DBusConnection>,
        timing: Timing,
        memory: Option<PathBuf>,
        state: &Path,
        opener: impl Fn() + 'static,
    ) -> Option<Self> {
        let shell = koema_config::load(config, &koema_config::shell::Shell::default()).config;
        (shell.updates_notice).then(|| Self::start(session, system, timing, memory, state, opener))
    }

    /// Starts watching PackageKit on `system` (none: nothing is ever looked for) and posting on
    /// `session`; `opener` is what the click on the Notificação does. What was told of is read
    /// from and kept in the file `memory` (none: only for this run). `state` is the file with the
    /// state of the Suspensão das atualizações.
    pub fn start(
        session: &gio::DBusConnection,
        system: Option<&gio::DBusConnection>,
        timing: Timing,
        memory: Option<PathBuf>,
        state: &Path,
        opener: impl Fn() + 'static,
    ) -> Self {
        let announced = (memory.as_ref())
            .and_then(|memory| std::fs::read_to_string(memory).ok())
            .map(|told| told.lines().map(str::to_owned).collect())
            .unwrap_or_default();
        let told = (memory.as_deref())
            .and_then(|memory| std::fs::read_to_string(suspension_memory(memory)).ok())
            .map(|told| Memory::parse(&told))
            .unwrap_or_default();
        let inner = Rc::new_cyclic(|weak: &std::rc::Weak<Inner>| {
            let source = Source::start(system, {
                let weak = weak.clone();
                move |source| {
                    if let Some(inner) = weak.upgrade() {
                        inner.listed(source);
                    }
                }
            });
            source.set_background(true);
            Inner {
                source,
                session: session.clone(),
                opener: Box::new(opener),
                waiting: Cell::default(),
                announced: RefCell::new(announced),
                memory,
                shown: Cell::default(),
                warned: Cell::default(),
                posting: InTurn::default(),
                state: state.to_owned(),
                told: RefCell::new(told),
                follow: RefCell::default(),
                timer: RefCell::default(),
                heard: RefCell::default(),
            }
        });
        let weak = Rc::downgrade(&inner);
        let heard = session.subscribe_to_signal(
            None,
            Some(NAME),
            Some("ActionInvoked"),
            Some(PATH),
            None,
            gio::DBusSignalFlags::NONE,
            {
                let weak = weak.clone();
                move |signal| {
                    let Some(inner) = weak.upgrade() else { return };
                    if let Some((id, key)) = signal.parameters.get::<(u32, String)>()
                        && (id == inner.shown.get() || id == inner.warned.get())
                        && key == "default"
                    {
                        (inner.opener)();
                    }
                }
            },
        );
        *inner.heard.borrow_mut() = Some(heard);
        let follow = suspension::follow(state, {
            let weak = weak.clone();
            move || {
                if let Some(inner) = weak.upgrade() {
                    inner.look(false);
                }
            }
        });
        *inner.follow.borrow_mut() = Some(follow);
        // what the session knows of starts now: a Liberação may come before the first check
        inner.look(false);
        let timer = glib::spawn_future_local(async move {
            let mut wait = timing.first;
            loop {
                glib::timeout_future(wait).await;
                let Some(inner) = weak.upgrade() else { return };
                inner.look(false);
                inner.check();
                wait = timing.every;
            }
        });
        *inner.timer.borrow_mut() = Some(timer);
        Self(inner)
    }
}

impl Notice {
    /// The id the server gave the Notificação last posted, once it answered; 0 before.
    pub fn shown(&self) -> u32 {
        self.0.shown.get().max(self.0.warned.get())
    }
}

impl Drop for Notice {
    fn drop(&mut self) {
        if let Some(timer) = self.0.timer.take() {
            timer.abort();
        }
    }
}

/// The file with what was told of the suspension, beside `memory`.
fn suspension_memory(memory: &Path) -> PathBuf {
    memory.with_file_name("suspensao-avisada")
}

/// Writes `text` in the file `memory`, whole and then put in place.
fn keep(memory: &Path, text: &str) {
    let partial = memory.with_extension("novo");
    let kept = memory
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&partial, text))
        .and_then(|()| std::fs::rename(&partial, memory));
    if let Err(error) = kept {
        eprintln!(
            "{} {}: {error}",
            gettext("Koema Shell: atualizações:"),
            memory.display()
        );
    }
}

impl Inner {
    fn check(&self) {
        self.waiting.set(true);
        self.source.check(false);
    }

    /// Reads the state of the suspension and tells what is new; whether it told of a Liberação. That
    /// one says if there is something to install, so it waits for the end of a check (`checked`).
    fn look(self: &Rc<Self>, checked: bool) -> bool {
        let barred = std::fs::metadata(suspension::barred_path(&self.state))
            .and_then(|file| file.modified())
            .ok()
            .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|at| at.as_nanos());
        let before = self.told.borrow().clone();
        let mut after = before.clone();
        let news = after.news(State::read(&self.state), barred);
        let released = news == Some(News::Released);
        if released && !checked && self.source.on_a_bus() {
            if !self.waiting.get() {
                self.check();
            }
            return false;
        }
        if after != before {
            self.told.replace(after.clone());
            self.remember_told();
        }
        let Some(news) = news else { return false };
        let updates = self.source.updates().unwrap_or_default();
        if released && !updates.is_empty() {
            // told of here: the next check has nothing to add
            self.announced.replace(updates.iter().map(|update| update.id.clone()).collect());
            self.remember();
        }
        let (summary, body) = news.texts(!updates.is_empty());
        let actions = if released { see_updates() } else { Vec::new() };
        let this = self.clone();
        // the Motivo is text, and a body is markup
        let kind = if released { Kind::Released } else { Kind::Warning };
        self.post((summary, glib::markup_escape_text(&body).into()), actions, kind, move || {
            // to be told at the next look, unless something else was meanwhile
            if *this.told.borrow() == after {
                this.told.replace(before);
                this.remember_told();
            }
        });
        released
    }

    fn remember_told(&self) {
        if let Some(memory) = &self.memory {
            keep(&suspension_memory(memory), &self.told.borrow().text());
        }
    }

    /// The source said something changed: when it is the end of a check, tell of what is new.
    fn listed(self: &Rc<Self>, source: &Source) {
        if !self.waiting.get() || source.running().is_some() {
            return;
        }
        self.waiting.set(false);
        // the Liberação says itself that there are updates; a suspension, and the day after its end
        // by time, keep them quiet and untold, for a later check to tell
        if self.look(true) || State::read(&self.state).quiet_at(glib::real_time() / 1_000_000) {
            return;
        }
        // absent, or the check failed (the source logged why): nothing to say
        let (Some(updates), None) = (source.updates(), source.error()) else {
            return;
        };
        let ids: BTreeSet<String> = updates.into_iter().map(|update| update.id).collect();
        let mut announced = self.announced.borrow_mut();
        if ids.is_empty() {
            if !announced.is_empty() {
                announced.clear();
                drop(announced);
                self.remember();
            }
            return;
        }
        if ids.is_subset(&announced) {
            return;
        }
        let before = announced.clone();
        // what is no longer listed was installed: forgotten, so the file does not grow
        *announced = ids.clone();
        drop(announced);
        self.remember();
        let this = self.clone();
        self.post(notice_texts(ids.len()), see_updates(), Kind::Invitation, move || {
            *this.announced.borrow_mut() = before;
            this.remember();
        });
    }

    /// Keeps what was told of in `memory`.
    fn remember(&self) {
        let Some(memory) = &self.memory else { return };
        let told: String = self
            .announced
            .borrow()
            .iter()
            .map(|id| format!("{id}\n"))
            .collect();
        keep(memory, &told);
    }

    /// Posts a Notificação, in the place of the one before if it is there and `kind` may. If the server cannot take
    /// it, `untold` takes back that it was told, so the next check tries again.
    fn post(
        self: &Rc<Self>,
        (summary, body): (String, String),
        actions: Vec<String>,
        kind: Kind,
        untold: impl FnOnce() + 'static,
    ) {
        let hints: HashMap<String, Variant> = (kind != Kind::Invitation)
            .then(|| ("category".to_owned(), SUSPENSION.to_variant()))
            .into_iter()
            .collect();
        // a warning is long, and is there until it is closed
        let timeout = if kind == Kind::Warning { 0 } else { -1i32 };
        let this = self.clone();
        self.posting.then(async move {
            let warned = if kind == Kind::Invitation {
                0
            } else {
                this.warned.take()
            };
            let before = if warned == 0 { this.shown.take() } else { warned };
            let args = (
                "Koema Shell",
                before,
                ICON,
                summary,
                body,
                actions,
                hints,
                timeout,
            )
                .to_variant();
            let told = this
                .session
                .call_future(
                    Some(NAME),
                    PATH,
                    NAME,
                    "Notify",
                    Some(&args),
                    None,
                    gio::DBusCallFlags::NO_AUTO_START,
                    TIMEOUT_MS,
                )
                .await
                .map(|reply| reply.get::<(u32,)>());
            match told {
                Ok(Some((id,))) => match kind {
                    Kind::Warning => this.warned.set(id),
                    Kind::Released if this.shown.get() != 0 => this.warned.set(id),
                    Kind::Released | Kind::Invitation => this.shown.set(id),
                },
                Ok(None) => {}
                Err(error) => {
                    eprintln!("{} {error}", gettext("Koema Shell: atualizações:"));
                    // what was to be replaced may still be there
                    if before != 0 {
                        if warned != 0 { &this.warned } else { &this.shown }.set(before);
                    }
                    untold();
                }
            }
        });
    }
}

/// What a Notificação of the updates is about.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// There are updates.
    Invitation,
    /// The suspension stopped an update, or ended by its time.
    Warning,
    Released,
}

/// The action of a Notificação that opens the page, with its button.
fn see_updates() -> Vec<String> {
    vec!["default".to_owned(), gettext("Ver atualizações")]
}

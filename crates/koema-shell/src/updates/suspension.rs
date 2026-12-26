//! The Suspensão das atualizações, as the programs of the session see it: the state the package
//! `koema-suspensao` keeps in [`STATE`], already checked by it. The Painel, the Koema Shell and the
//! Loja read it here; none of them verifies a signature or goes to the network for it.
//!
//! In doubt there is no suspension ([`State::Unknown`]). What is a doubt is what the package's own
//! `formato` says, rule by rule: a screen that said "suspended" where the hook lets the update pass
//! would tell something false.

use std::{
    cell::Cell,
    collections::BTreeMap,
    ffi::OsStr,
    io::Read,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use gettextrs::gettext;
use gio::prelude::*;

/// The state, readable by everyone.
pub const STATE: &str = "/var/lib/koema-suspensao/estado";
/// The most letters of a Motivo.
pub const MAX_REASON: usize = 300;
/// How long a suspension holds after it was signed, in seconds: seven days.
pub const LONGEST: i64 = 7 * 24 * 60 * 60;
/// How far ahead of now a state may be signed, in seconds: a day.
const AHEAD: i64 = 24 * 60 * 60;
/// For how long after the end by time of a suspension the invitation to update stays quiet.
const QUIET: i64 = 24 * 60 * 60;
/// The keys of a state, in order: these and no other.
const RELEASED_KEYS: [&str; 3] = ["assinado", "estado", "formato"];
const SUSPENDED_KEYS: [&str; 7] =
    ["assinado", "estado", "formato", "motivo.en", "motivo.es", "motivo.pt-br", "vale-ate"];
/// No state is bigger, and one that is counts as doubt; the package fetches 8 KiB at most.
const MAX_FILE: u64 = 64 * 1024;
/// How often [`follow`] looks when nothing in the folder changed: the timers of the main loop do not
/// count the time the computer slept, nor a clock that was set.
const EVERY: Duration = Duration::from_secs(10 * 60);

/// The helper of `koema-suspensao` that starts the fetch. It takes no argument.
pub const HELPER: &str = "/usr/lib/koema-suspensao/pedir";
/// How long an update waits for it.
const FETCH_LIMIT: Duration = Duration::from_secs(6);

/// The file the programs read: [`STATE`], or the one `KOEMA_SUSPENSAO_ESTADO` names in the tests'
/// build.
pub fn state_path() -> PathBuf {
    crate::test_var!("KOEMA_SUSPENSAO_ESTADO").unwrap_or_else(|| STATE.into()).into()
}

/// What the file says at a given moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Nothing that can be relied on: as if there were no suspension.
    Unknown,
    /// The project declared the Liberação.
    Released,
    Suspended(Suspension),
    /// A suspension whose time ran out, with no Liberação, and when it did, in seconds since 1970.
    Expired(i64),
}

/// A suspension in force.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suspension {
    /// The Motivo in Portuguese, English and Spanish, plain text on one line.
    reasons: [String; 3],
    /// When it ends by its time, in seconds since 1970.
    until: i64,
}

impl State {
    /// What `text` says at `now` (seconds since 1970).
    pub fn parse(text: &str, now: i64) -> Self {
        Self::known(text, now).unwrap_or(Self::Unknown)
    }

    /// Whether at `now` there is to be no invitation to update: in a suspension, and for a day after
    /// its end by time, which the warning of that end has to itself.
    pub fn quiet_at(&self, now: i64) -> bool {
        match self {
            Self::Suspended(_) => true,
            Self::Expired(at) => now < at + QUIET,
            Self::Unknown | Self::Released => false,
        }
    }

    /// What the file `path` says now.
    pub fn read(path: &Path) -> Self {
        let mut text = String::new();
        let read = std::fs::File::open(path).and_then(|file| file.take(MAX_FILE).read_to_string(&mut text));
        match read {
            // the package reads the file in the shell, which drops the zero bytes
            Ok(size) if (size as u64) < MAX_FILE => {
                Self::parse(&text.replace('\0', ""), glib::real_time() / 1_000_000)
            }
            _ => Self::Unknown,
        }
    }

    fn known(text: &str, now: i64) -> Option<Self> {
        if text.contains(|c: char| c.is_ascii_control() && c != '\n') {
            return None;
        }
        let mut values = BTreeMap::new();
        for line in text.trim_end_matches('\n').split('\n') {
            let (key, value) = line.split_once('=')?;
            if values.insert(key, value).is_some() {
                return None;
            }
        }
        let keys: Vec<&str> = values.keys().copied().collect();
        if values.get("formato") != Some(&"1") {
            return None;
        }
        let signed = moment(values.get("assinado")?)?;
        match *values.get("estado")? {
            "liberado" => (keys == RELEASED_KEYS).then_some(Self::Released),
            "suspenso" if keys == SUSPENDED_KEYS => {
                let until = moment(values["vale-ate"])?;
                let reasons = ["motivo.pt-br", "motivo.en", "motivo.es"].map(|key| values[key]);
                if until <= signed || until > signed + LONGEST || !reasons.iter().all(|reason| good_reason(reason)) {
                    return None;
                }
                // signed ahead of now, one of the two clocks is wrong
                if signed > now + AHEAD {
                    return None;
                }
                let reasons = reasons.map(str::to_owned);
                Some(if now < until { Self::Suspended(Suspension { reasons, until }) } else { Self::Expired(until) })
            }
            _ => None,
        }
    }
}

/// `2026-12-24T20:30:00Z`, and only that way, in seconds since 1970.
fn moment(text: &str) -> Option<i64> {
    let digits = |c: char| if c.is_ascii_digit() { '0' } else { c };
    let whole = text.chars().map(digits).eq("0000-00-00T00:00:00Z".chars());
    let time = glib::DateTime::from_iso8601(text, None).ok().filter(|_| whole)?;
    Some(time.to_unix())
}

/// 1 to [`MAX_REASON`] letters, none of them one that can play with a window or a terminal: the
/// controls, the separators of lines and paragraphs and the ones that turn the direction.
fn good_reason(reason: &str) -> bool {
    let bad = |c: char| {
        c.is_control()
            || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    !reason.trim().is_empty() && reason.chars().count() <= MAX_REASON && !reason.contains(bad)
}

/// The suspension the programs' file says is in force now, if any.
pub fn in_force() -> Option<Suspension> {
    match State::read(&state_path()) {
        State::Suspended(suspension) => Some(suspension),
        _ => None,
    }
}

impl Suspension {
    /// The Motivo in the language the frame around it is shown in.
    pub fn reason(&self) -> &str {
        self.reason_in(glib::language_names().iter().map(|name| name.as_str()))
    }

    /// The Motivo in the first of `languages` the programs have texts in. The texts of the code are
    /// the Portuguese ones, which is what no language at all (`C`) shows.
    pub fn reason_in<'a>(&self, languages: impl IntoIterator<Item = &'a str>) -> &str {
        let at = languages.into_iter().find_map(|name| match name.split(['_', '.', '@']).next() {
            Some("pt" | "C") => Some(0),
            Some("en") => Some(1),
            Some("es") => Some(2),
            _ => None,
        });
        &self.reasons[at.unwrap_or(0)]
    }

    /// What is said of it under [`title`], a paragraph each. It is text, not markup.
    pub fn paragraphs(&self) -> [String; 3] {
        [
            gettext("Para proteger o seu computador, o KoemaOS suspendeu as atualizações do sistema."),
            format!("{} {}", gettext("Motivo:"), self.reason()),
            gettext(
                "Já estamos resolvendo. Assim que estiver resolvido, as atualizações serão liberadas e você \
                 receberá um aviso. Enquanto isso, pode continuar usando o computador normalmente.",
            ),
        ]
    }
}

pub fn title() -> String {
    gettext("Atualizações do sistema suspensas por enquanto")
}

/// What is said in the place of an update of an AUR package: the hook would stop it too.
pub fn aur_text() -> String {
    gettext("As atualizações do AUR também estão suspensas por enquanto. Elas voltam quando as do sistema forem liberadas.")
}

/// The file the hook touches when it stops a transaction, beside the state `state`.
pub fn barred_path(state: &Path) -> PathBuf {
    state.with_file_name("barrado")
}

/// What there is to tell of a suspension in a Notificação.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum News {
    /// The hook stopped a transaction.
    Barred(Suspension),
    /// The Liberação of a suspension this session knew of.
    Released,
    /// A suspension this session knew of ended by its time, with no Liberação.
    Expired,
}

/// What was told already, and the suspension the session knows of; kept across logins as the text
/// of [`Memory::text`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Memory {
    known: Known,
    /// When the hook had last stopped a transaction, as the file's time in nanoseconds.
    barred: Option<u128>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Known {
    /// No suspension, or one whose Liberação was told.
    #[default]
    Nothing,
    Suspended,
    /// Its end by time was told; its Liberação is still to come.
    Expired,
}

impl Memory {
    /// What [`text`](Self::text) wrote; what cannot be read was never told.
    pub fn parse(text: &str) -> Self {
        let value = |key: &str| text.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix('='));
        let known = match value("suspensao") {
            Some("vista") => Known::Suspended,
            Some("vencida") => Known::Expired,
            _ => Known::Nothing,
        };
        Self { known, barred: value("barrado").and_then(|at| at.parse().ok()) }
    }

    pub fn text(&self) -> String {
        let known = match self.known {
            Known::Nothing => "nenhuma",
            Known::Suspended => "vista",
            Known::Expired => "vencida",
        };
        let barred = self.barred.map(|at| format!("barrado={at}\n")).unwrap_or_default();
        format!("suspensao={known}\n{barred}")
    }

    /// What to tell now that the state is `state` and the hook last stopped a transaction at
    /// `barred`; it is told from here on. In doubt about the state there is nothing to tell, and
    /// what is known stays.
    pub fn news(&mut self, state: State, barred: Option<u128>) -> Option<News> {
        let stopped = barred.is_some() && barred != self.barred;
        self.barred = barred.or(self.barred);
        match state {
            State::Suspended(suspension) => {
                self.known = Known::Suspended;
                stopped.then_some(News::Barred(suspension))
            }
            State::Released => {
                let known = std::mem::take(&mut self.known);
                (known != Known::Nothing).then_some(News::Released)
            }
            State::Expired(_) if self.known == Known::Suspended => {
                self.known = Known::Expired;
                Some(News::Expired)
            }
            State::Expired(_) | State::Unknown => None,
        }
    }
}

impl News {
    /// The title and the body of the Notificação, in plain text; `updates` is whether there is
    /// something to install.
    pub fn texts(&self, updates: bool) -> (String, String) {
        match self {
            Self::Barred(suspension) => (title(), suspension.paragraphs().join("\n\n")),
            Self::Released if updates => (
                gettext("Atualizações liberadas"),
                gettext("O problema foi resolvido. Há atualizações para instalar, e já é seguro atualizar."),
            ),
            Self::Released => (
                gettext("Atualizações liberadas"),
                gettext("O problema foi resolvido e já é seguro atualizar."),
            ),
            Self::Expired => (
                gettext("A suspensão das atualizações terminou"),
                gettext(
                    "O prazo da suspensão acabou e as atualizações voltaram a funcionar, mas ainda não \
                     confirmamos que o problema foi resolvido. Antes de atualizar, veja os avisos em \
                     koemaos.com.br.",
                ),
            ),
        }
    }
}

/// Follows files of the state's folder. Dropping it stops.
pub struct Follow {
    _monitors: Vec<gio::FileMonitor>,
    timer: glib::JoinHandle<()>,
    end: Rc<Cell<Option<glib::JoinHandle<()>>>>,
}

impl Drop for Follow {
    fn drop(&mut self) {
        self.timer.abort();
        if let Some(end) = self.end.take() {
            end.abort();
        }
    }
}

/// Calls `changed` when the package changes the state `state` or the hook stops a transaction,
/// when a suspension ends by its time, and now and then.
pub fn follow(state: &Path, changed: impl Fn() + 'static) -> Follow {
    let changed = Rc::new(changed);
    let end: Rc<Cell<Option<glib::JoinHandle<()>>>> = Rc::default();
    // the end by time changes no file: one timer for that moment, made again with each state
    let wait_for_the_end = {
        let (changed, end, state) = (changed.clone(), end.clone(), state.to_owned());
        move || {
            let next = match State::read(&state) {
                State::Suspended(suspension) => Some(suspension.until),
                _ => None,
            };
            let next = next.map(|until| {
                let wait = Duration::from_micros((until * 1_000_000 - glib::real_time()).max(0) as u64);
                let changed = changed.clone();
                glib::spawn_future_local(async move {
                    // a millisecond more: the main loop counts whole ones
                    glib::timeout_future(wait + Duration::from_millis(1)).await;
                    changed();
                })
            });
            if let Some(before) = end.replace(next) {
                before.abort();
            }
        }
    };
    wait_for_the_end();
    let changed = Rc::new(move || {
        wait_for_the_end();
        changed();
    });
    // `estado` is a link the package never writes on: what it changes is the link `atual` on the way,
    // and gio does not look past the first link
    let files = [state.to_owned(), state.with_file_name("atual"), barred_path(state)];
    let monitors = (files.iter())
        // gio looks for a folder that is not there every few seconds: without the package, only the timer
        .filter(|file| file.parent().is_some_and(Path::is_dir))
        .filter_map(|file| {
            let monitor = gio::File::for_path(file)
                .monitor_file(gio::FileMonitorFlags::NONE, None::<&gio::Cancellable>)
                .ok()?;
            let changed = changed.clone();
            monitor.connect_changed(move |_, _, _, _| changed());
            Some(monitor)
        })
        .collect();
    let timer = glib::spawn_future_local(async move {
        loop {
            glib::timeout_future(EVERY).await;
            changed();
        }
    });
    Follow { _monitors: monitors, timer, end }
}

/// Asks for the fetch of the state and waits for its end, or for [`FETCH_LIMIT`]. How it ended says
/// nothing: refused, missing, late or done, what counts is the state that is stored then. The
/// helper's policy lets who sits at the computer run it, so no password is asked for.
pub async fn fetch() {
    // the tests' build takes the one of the first folder of the `PATH`, there or not: never the machine's
    let of_the_test = crate::test_var!("PATH").and_then(|path| Some(std::env::split_paths(&path).next()?.join("pkexec")));
    let pkexec = of_the_test.unwrap_or_else(|| PathBuf::from(crate::polkit::PKEXEC));
    let flags = gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_SILENCE;
    let Ok(process) = gio::Subprocess::newv(&[pkexec.as_os_str(), OsStr::new("--disable-internal-agent"), OsStr::new(HELPER)], flags) else { return };
    if glib::future_with_timeout(FETCH_LIMIT, process.wait_future()).await.is_err() {
        // root's by now, it may not hear; it has a limit of its own
        process.force_exit();
    }
}

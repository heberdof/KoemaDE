//! The Koema as the session's password prompter (`org.gnome.keyring.SystemPrompter`): where the
//! keyring, and gpg by its `pinentry`, ask for a password without a window of their own. It keeps
//! what is asked now for the window to show, one request at a time, and answers through libgcr's
//! secret exchange, so that no password crosses the bus in the clear.
//!
//! Any program of the session may ask, in any words: nothing here says who it is, and the window
//! must not look like the administrator's. The password is passed on and erased, and is in no
//! log, error or `Debug`.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    ffi::{c_char, c_int},
    rc::Rc,
    time::Duration,
};

use glib::{gobject_ffi::GObject, prelude::*, translate::*};

use crate::polkit::{dbus::wipe, plain};
use koema_config::{
    language::text_of,
    // not `runs`: on KoemaOS the ssh agent's unit gives it a mount namespace of its own
    own_program::runs_in_any_namespace,
};

const NAMES: [&str; 2] = [
    "org.gnome.keyring.SystemPrompter",
    "org.gnome.keyring.PrivatePrompter",
];
const PATH: &str = "/org/gnome/keyring/Prompter";
const INTERFACE: &str = "org.gnome.keyring.internal.Prompter";
const CALLBACK: &str = "org.gnome.keyring.internal.Prompter.Callback";
const XML: &str = r#"<node><interface name="org.gnome.keyring.internal.Prompter">
  <method name="BeginPrompting"><arg type="o" direction="in"/></method>
  <method name="PerformPrompt">
    <arg type="o" direction="in"/>
    <arg type="s" direction="in"/>
    <arg type="a{sv}" direction="in"/>
    <arg type="s" direction="in"/>
  </method>
  <method name="StopPrompting"><arg type="o" direction="in"/></method>
</interface></node>"#;
const INVALID: &str = "org.freedesktop.DBus.Error.InvalidArgs";

const TOO_MANY: &str = "org.freedesktop.DBus.Error.LimitsExceeded";

/// The requests one connection may have in line. The keyring asks for every program over one.
const MAX_WAITING: usize = 16;

/// The longest name of an object that hears the answers.
const MAX_PATH: usize = 255;

/// The most letters of each text: they are any program's, and must not push the rest of the window
/// out of the monitor. The message and the description scroll; the others are always whole.
const MAX_BUTTON: usize = 30;
const MAX_TITLE: usize = 80;
const MAX_LINE: usize = 160;
const MAX_TEXT: usize = 400;

/// How many questions in a row left without a password bring the way out, if the next comes within
/// `IN_A_ROW` of the last.
const INSISTENT: u32 = 3;
const IN_A_ROW: Duration = Duration::from_secs(60);

/// How long, with the requests stopped, whoever had a no waits for its next turn: a program that asks
/// in a loop would keep the processor busy.
const BETWEEN: Duration = Duration::from_millis(250);

/// How long the user stops the requests for.
pub const PAUSE: Duration = Duration::from_secs(5 * 60);

/// Whether someone insists, and whether the user stopped the requests. `now` is [`since_boot`]'s.
/// Of this run of the Shell only: one that starts again shows every request.
#[derive(Default)]
struct Patience {
    /// Questions in a row left without a password, and when the last one was: `MAX` while the window
    /// of one withdrawn is still up.
    left: u32,
    last: Duration,
    stopped_until: Option<Duration>,
}

impl Patience {
    fn left_without(&mut self, now: Duration) {
        self.left += 1;
        self.last = now;
    }

    /// As [`left_without`](Self::left_without), of a question its asker withdrew: the window stays
    /// up to say so.
    fn withdrawn(&mut self) {
        self.left_without(Duration::MAX);
    }

    /// The user left the window of a question withdrawn.
    fn gone(&mut self, now: Duration) {
        self.last = self.last.min(now);
    }

    /// Whether a window that opens `now` offers the way out. However long each stays up counts for
    /// nothing: a screen reader takes its time.
    fn opens(&mut self, now: Duration) -> bool {
        if now.saturating_sub(self.last) >= IN_A_ROW {
            self.left = 0;
        }
        self.left >= INSISTENT
    }

    fn stop(&mut self, now: Duration) {
        *self = Self {
            stopped_until: Some(now + PAUSE),
            ..Self::default()
        };
    }

    fn is_stopped(&self, now: Duration) -> bool {
        self.stopped_until.is_some_and(|until| now < until)
    }

    /// How long whoever had a no at `last` still waits for its next turn, if it does.
    fn waits(&self, last: Duration, now: Duration) -> Option<Duration> {
        let until = self.stopped_until?.min(last + BETWEEN);
        until.checked_sub(now).filter(|left| !left.is_zero())
    }
}

/// The time since the machine started, suspended or not: it is what the user waits, and setting the
/// clock does not change it.
fn since_boot() -> Duration {
    let now = rustix::time::clock_gettime(rustix::time::ClockId::Boottime);
    Duration::new(now.tv_sec as u64, now.tv_nsec as u32)
}

/// The keyring's ssh agent, whose program never says its language to gettext: its texts come in
/// English, though the catalogue it has them in is there.
const SSH_AGENT: &str = "/usr/lib/gcr-ssh-agent";
const SSH_AGENT_TEXTS: &str = "gcr-4";

/// Its one sentence with a name inside, the key's: around it, and as the catalogue has it.
const LOCKED_KEY: [&str; 2] = ["An application wants access to the private key “", "”, but it is locked"];
const LOCKED_KEY_IN_THE_CATALOGUE: &str = "An application wants access to the private key “%s”, but it is locked";
/// What it says after a wrong passphrase, if it knows.
const WRONG_PASSPHRASE: &str = "The unlock password was incorrect";
/// It does not know: `ssh-add` asks again, and that whole question, in English, is put where the
/// key's name goes. The two there are, with whether the passphrase was wrong; the path is between
/// them and [`SSH_ADD_ASKS_END`]. What `ssh-add -c` puts after the path stays: a path may end so.
const SSH_ADD_ASKS: [(&str, bool); 2] =
    [(" Enter passphrase for /", false), (" Bad passphrase, try again for /", true)];
const SSH_ADD_ASKS_END: &str = ": ";
/// Two sentences the catalogue has wrong in Spanish, "calve" for the key and the keyring for the key,
/// and what is shown for them. Put right there, they are shown as they are there.
const PUT_RIGHT: [(&str, &str); 2] = [
    (
        "Una aplicación quiere acceder a la calve privada «%s», pero está bloqueada",
        "Una aplicación quiere acceder a la clave privada «%s», pero está bloqueada",
    ),
    (
        "Desbloquear este depósito de claves automáticamente cuando haya iniciado sesión",
        "Desbloquear esta clave automáticamente cuando haya iniciado sesión",
    ),
];

/// The key that `said`, by [`SSH_AGENT`], names, and whether its passphrase was wrong. Only how the
/// question starts tells: the path is the user's and may read like anything.
fn locked_key(said: &str) -> Option<(&str, bool)> {
    let [before, after] = LOCKED_KEY;
    let name = said.strip_prefix(before)?.strip_suffix(after)?;
    let asks = |(starts, wrong): (&str, bool)| {
        let path = name.strip_suffix(SSH_ADD_ASKS_END)?;
        path.starts_with(starts).then(|| (&path[starts.len() - 1..], wrong))
    };
    Some(SSH_ADD_ASKS.into_iter().find_map(asks).unwrap_or((name, false)))
}

/// `text` of the catalogue, or what is shown for it if it is one of [`PUT_RIGHT`].
fn put_right(text: String) -> String {
    (PUT_RIGHT.iter().find(|(wrong, _)| *wrong == text)).map_or(text, |(_, right)| right.to_string())
}

/// `said` by [`SSH_AGENT`], in the session's language; as it came if its catalogue does not have it.
fn ssh_agent_text(said: &str) -> String {
    let translated = |text: &str| put_right(text_of(SSH_AGENT_TEXTS, text));
    match locked_key(said) {
        Some((key, _)) => translated(LOCKED_KEY_IN_THE_CATALOGUE).replacen("%s", key, 1),
        None => translated(said),
    }
}

/// Whether the program of the process `pid` is [`SSH_AGENT`].
fn is_ssh_agent(pid: u32) -> bool {
    let agent = SSH_AGENT.to_owned();
    #[cfg(feature = "test-server")]
    let agent = std::env::var("KOEMA_TEST_SSH_AGENT").unwrap_or(agent);
    runs_in_any_namespace(pid, agent.as_str())
}

/// Whether `title` is what `pinentry` calls a request of gpg's that has none, the process that
/// asked: `[123]@machine (command)`, `[123]@machine` or `[123] <unknown host>`.
fn is_a_process(title: &str) -> bool {
    let Some((pid, of)) = title.strip_prefix('[').and_then(|title| title.split_once(']')) else {
        return false;
    };
    let on_a_host = |host: &str| host.starts_with(|first: char| !first.is_whitespace());
    !pid.is_empty()
        && pid.bytes().all(|digit| digit.is_ascii_digit())
        && (of == " <unknown host>" || of.strip_prefix('@').is_some_and(on_a_host))
}

#[link(name = "gcr-4")]
unsafe extern "C" {
    fn gcr_secret_exchange_new(protocol: *const c_char) -> *mut GObject;
    fn gcr_secret_exchange_begin(exchange: *mut GObject) -> *mut c_char;
    fn gcr_secret_exchange_receive(exchange: *mut GObject, theirs: *const c_char) -> c_int;
    fn gcr_secret_exchange_send(exchange: *mut GObject, secret: *const c_char, length: isize) -> *mut c_char;
}

/// libgcr's `GcrSecretExchange`: the two sides agree on a key, and the secret goes under it.
struct Exchange(glib::Object);

impl Exchange {
    fn new() -> Self {
        // SAFETY: no protocol means libgcr's own; the reference returned is ours
        Self(unsafe { from_glib_full(gcr_secret_exchange_new(std::ptr::null())) })
    }

    /// `None` if libgcr could make no half.
    fn begin(&self) -> Option<String> {
        // SAFETY: a live exchange; the text returned is ours to free, or null
        unsafe { from_glib_full(gcr_secret_exchange_begin(self.0.to_glib_none().0)) }
    }

    /// Takes the other side's half; whether it was one.
    fn receive(&self, theirs: &str) -> bool {
        // SAFETY: a live exchange and a NUL-ended text, both only read during the call
        unsafe { gcr_secret_exchange_receive(self.0.to_glib_none().0, theirs.to_glib_none().0) != 0 }
    }

    /// Our half, with `secret` under the key, if any; only after [`Self::receive`]. `None` if
    /// libgcr could not put it under the key.
    fn send(&self, secret: Option<&str>) -> Option<String> {
        let (start, length) = secret.map_or((std::ptr::null(), 0), |secret| {
            (secret.as_ptr().cast(), secret.len() as isize)
        });
        // SAFETY: a live exchange, and `length` bytes at `start`, read during the call only; the
        // text returned is ours to free, or null
        unsafe { from_glib_full(gcr_secret_exchange_send(self.0.to_glib_none().0, start, length)) }
    }
}

/// What is being asked now, as the window shows it: the asker's words, as plain text, cut. Never
/// holds what the user typed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Asking {
    /// Tells this request from the others.
    pub id: u64,
    /// Whether an answer is waited for; if not, the last one is being looked at.
    pub pending: bool,
    /// Whether a password is asked, and not only a yes.
    pub password: bool,
    /// The password is a new one, to be typed twice.
    pub new: bool,
    pub title: String,
    pub message: String,
    pub description: String,
    /// What went wrong the last time.
    pub warning: String,
    /// A box to tick, and whether it is ticked.
    pub choice: Option<(String, bool)>,
    /// The buttons' texts, with a `_` before the letter of their shortcut; or none.
    pub yes: String,
    pub no: String,
    /// The user left several without a password just now: the window offers to stop them.
    pub can_stop: bool,
}

/// Who asks: a connection, and the object of its that hears the answers.
type Caller = (String, String);

/// The request that has the turn.
struct Current {
    caller: Caller,
    exchange: Exchange,
    /// All it has said of itself: each question brings only what changed.
    said: HashMap<String, glib::Variant>,
    is_ssh_agent: bool,
    asking: Asking,
    /// Whether the window is wanted: not before the first question, nor after a Cancelar.
    shown: bool,
}

struct Inner {
    connection: gio::DBusConnection,
    changed: Box<dyn Fn()>,
    waiting: RefCell<VecDeque<Caller>>,
    current: RefCell<Option<Current>>,
    /// The last request asked that its asker ended by itself with the question open.
    withdrawn: Cell<Option<u64>>,
    last_id: Cell<u64>,
    patience: RefCell<Patience>,
    /// When each connection last had a no with the requests stopped.
    refused: RefCell<HashMap<String, Duration>>,
    /// Whether [`advance`](Self::advance) is to come by itself for one of those.
    again: Cell<bool>,
}

/// The prompter on one bus. Cloning gives the same one.
#[derive(Clone, Default)]
pub struct Source(Option<Rc<Inner>>);

impl Source {
    /// Starts it on the session bus `connection`, `changed` called each time what is asked
    /// changes; only for the Koema's own session. The names are asked for in line and are not
    /// given up: another prompter that has them now keeps them until it ends.
    pub fn start(connection: &gio::DBusConnection, changed: impl Fn() + 'static) -> Self {
        let inner = Rc::new(Inner::new(connection, changed));
        let info = gio::DBusNodeInfo::for_xml(XML)
            .expect("the interface is valid")
            .lookup_interface(INTERFACE)
            .expect("the interface is there");
        let weak = Rc::downgrade(&inner);
        let exported = connection
            .register_object(PATH, &info)
            .method_call(
                move |_, sender, _, _, method, args, invocation| match (weak.upgrade(), sender) {
                    (Some(inner), Some(sender)) => inner.called(sender, method, &args, invocation),
                    _ => invocation.return_dbus_error(INVALID, ""),
                },
            )
            .build();
        if let Err(error) = exported {
            // the names stay free: the prompter of the image answers, as without the Shell
            eprintln!("Koema Shell: {PATH}: {error}");
            return Self(None);
        }
        // whoever asks and is gone waits for nothing
        let weak = Rc::downgrade(&inner);
        let bus = "org.freedesktop.DBus";
        let gone = connection.subscribe_to_signal(
            Some(bus),
            Some(bus),
            Some("NameOwnerChanged"),
            Some("/org/freedesktop/DBus"),
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| {
                let changed = signal.parameters.get::<(String, String, String)>();
                if let (Some(inner), Some((name, _, now))) = (weak.upgrade(), changed)
                    && now.is_empty()
                {
                    inner.end(|caller| caller.0 == name);
                }
            },
        );
        std::mem::forget(gone); // for as long as the Shell runs, as the names
        for name in NAMES {
            // no flags: in line for it, and given up to nobody. Not by gio's `bus_own_name`, whose
            // binding panics as the bus closes
            connection.call(
                Some(bus),
                "/org/freedesktop/DBus",
                bus,
                "RequestName",
                Some(&(name, 0u32).to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                -1,
                gio::Cancellable::NONE,
                |_| (),
            );
        }
        Self(Some(inner))
    }

    /// What is being asked now, if anything.
    pub fn asking(&self) -> Option<Asking> {
        let current = self.0.as_ref()?.current.borrow();
        current
            .as_ref()
            .filter(|current| current.shown)
            .map(|current| current.asking.clone())
    }

    /// Answers yes to the question open, with `password` if one is asked and `ticked` for its
    /// box, and erases `password` in any case.
    pub fn answer(&self, password: &mut String, ticked: bool) {
        if let Some(inner) = &self.0 {
            inner.answer(password, ticked);
        }
        wipe(password);
    }

    /// The user gives up. With no question open the asker is told that the window is gone.
    pub fn cancel(&self) {
        let Some(inner) = &self.0 else { return };
        if self.asking().is_some() {
            inner.patience.borrow_mut().left_without(since_boot());
            inner.refuse();
            (inner.changed)();
        }
    }

    /// The user wants no request for [`PAUSE`]: the one shown is given up, and each of the others
    /// has the same answer at its turn, with no window.
    pub fn stop(&self) {
        let Some(inner) = &self.0 else { return };
        inner.patience.borrow_mut().stop(since_boot());
        if self.asking().is_some() {
            inner.refuse();
            (inner.changed)();
        }
    }

    /// The user wants the requests again.
    pub fn resume(&self) {
        if let Some(inner) = &self.0 {
            inner.patience.take();
            inner.advance();
        }
    }

    /// Whether the request `id`, shown until now, was ended by its asker with the question open;
    /// said once.
    pub fn take_withdrawn(&self, id: u64) -> bool {
        let Some(inner) = &self.0 else { return false };
        let withdrawn = inner.withdrawn.get() == Some(id);
        if withdrawn {
            inner.withdrawn.set(None);
            inner.patience.borrow_mut().withdrawn();
        }
        withdrawn
    }

    /// The user left the window that said that a request was withdrawn.
    pub fn left_withdrawn(&self) {
        if let Some(inner) = &self.0 {
            inner.patience.borrow_mut().gone(since_boot());
        }
    }
}

impl Inner {
    fn new(connection: &gio::DBusConnection, changed: impl Fn() + 'static) -> Self {
        Self {
            connection: connection.clone(),
            changed: Box::new(changed),
            waiting: RefCell::default(),
            current: RefCell::default(),
            withdrawn: Cell::default(),
            last_id: Cell::default(),
            patience: RefCell::default(),
            refused: RefCell::default(),
            again: Cell::default(),
        }
    }

    fn called(
        self: &Rc<Self>,
        sender: &str,
        method: &str,
        args: &glib::Variant,
        invocation: gio::DBusMethodInvocation,
    ) {
        let path = args.child_value(0).str().unwrap_or_default().to_owned();
        if path.len() > MAX_PATH {
            return invocation.return_dbus_error(INVALID, "");
        }
        let caller = (sender.to_owned(), path);
        let is_current = (self.current.borrow().as_ref()).is_some_and(|current| current.caller == caller);
        let taken = match method {
            "BeginPrompting" => {
                let mut waiting = self.waiting.borrow_mut();
                if is_current || waiting.contains(&caller) {
                    Err(INVALID)
                } else if waiting.iter().filter(|other| other.0 == sender).count() >= MAX_WAITING {
                    Err(TOO_MANY)
                } else {
                    waiting.push_back(caller);
                    Ok(())
                }
            }
            "PerformPrompt" if is_current && self.perform(args) => Ok(()),
            "PerformPrompt" => Err(INVALID),
            _ => {
                invocation.return_value(None);
                return self.end(|other| *other == caller);
            }
        };
        let refused = taken.is_ok() && self.patience.borrow().is_stopped(since_boot());
        match taken {
            Ok(()) => invocation.return_value(None),
            Err(error) => invocation.return_dbus_error(error, ""),
        }
        // after the answer to the call, as the asker expects
        match method {
            "BeginPrompting" => self.advance(),
            // shortcut: one that asks again in the same request has its no at once, since it has
            // the turn that others wait for; make it wait too if one ever does it in a loop
            _ if refused => {
                (self.refused.borrow_mut()).insert(sender.to_owned(), since_boot());
                self.refuse();
            }
            _ => (self.changed)(),
        }
    }

    /// Gives the turn to the next in line, when nobody has it.
    fn advance(self: &Rc<Self>) {
        if self.current.borrow().is_some() {
            return;
        }
        let (now, patience) = (since_boot(), self.patience.borrow());
        let mut refused = self.refused.borrow_mut();
        refused.retain(|_, last| patience.waits(*last, now).is_some());
        let mut waiting = self.waiting.borrow_mut();
        let next = waiting.iter().position(|caller| !refused.contains_key(&caller.0));
        let Some(caller) = next.and_then(|next| waiting.remove(next)) else {
            let waits = waiting.iter().filter_map(|caller| patience.waits(refused[&caller.0], now));
            // one timer for all: it may serve who came after it was set a little late, never by more
            // than `BETWEEN`
            if let Some(soonest) = waits.min().filter(|_| !self.again.replace(true)) {
                let weak = Rc::downgrade(self);
                glib::timeout_add_local_once(soonest, move || {
                    if let Some(inner) = weak.upgrade() {
                        inner.again.set(false);
                        inner.advance();
                    }
                });
            }
            return;
        };
        drop((waiting, refused, patience));
        let exchange = Exchange::new();
        let Some(ours) = exchange.begin() else {
            self.over(&caller);
            return self.advance();
        };
        self.last_id.set(self.last_id.get() + 1);
        *self.current.borrow_mut() = Some(Current {
            caller: caller.clone(),
            exchange,
            said: HashMap::new(),
            is_ssh_agent: false,
            asking: Asking {
                id: self.last_id.get(),
                ..Asking::default()
            },
            shown: false,
        });
        self.find_out_who(&caller);
        self.ready(&caller, "", glib::VariantDict::new(None), &ours);
    }

    /// Answers no to the question open, or, with none open, ends the request that has the turn.
    fn refuse(self: &Rc<Self>) {
        let (caller, no) = {
            let mut current = self.current.borrow_mut();
            let Some(current) = current.as_mut() else { return };
            // shortcut: an asker that neither asks again nor stops keeps the others waiting, as
            // with libgcr's own prompter; end it after a time if one ever does
            current.shown = false;
            let pending = std::mem::take(&mut current.asking.pending);
            (
                current.caller.clone(),
                pending.then(|| current.exchange.send(None)).flatten(),
            )
        };
        match no {
            Some(ours) => self.ready(&caller, "no", glib::VariantDict::new(None), &ours),
            // told that it is over is as good as a no
            None => self.end(|other| *other == caller),
        }
    }

    /// Notes whether `caller` is the keyring's ssh agent. The bus answers this before it passes on
    /// that the turn has come, so it is known by the first question; if ever it is not, the texts
    /// stay as they came.
    fn find_out_who(self: &Rc<Self>, caller: &Caller) {
        let (weak, of) = (Rc::downgrade(self), caller.clone());
        let bus = "org.freedesktop.DBus";
        self.connection.call(
            Some(bus),
            "/org/freedesktop/DBus",
            bus,
            "GetConnectionUnixProcessID",
            Some(&(&caller.0,).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            -1,
            gio::Cancellable::NONE,
            move |reply| {
                let pid = reply.ok().and_then(|reply| reply.get::<(u32,)>());
                if let (Some((pid,)), Some(inner)) = (pid, weak.upgrade())
                    && let Some(current) = (inner.current.borrow_mut().as_mut()).filter(|current| current.caller == of)
                {
                    // it may be fooled (a program in a mount namespace of its own): good for choosing
                    // a catalogue, never for trusting who asks
                    current.is_ssh_agent = is_ssh_agent(pid);
                }
            },
        );
    }

    /// A question of the request that has the turn; whether it is one.
    fn perform(&self, args: &glib::Variant) -> bool {
        let mut current = self.current.borrow_mut();
        let Some(current) = current.as_mut().filter(|current| !current.asking.pending) else {
            return false;
        };
        let kind = args.child_value(1);
        let theirs = args.child_value(3);
        let password = kind.str() == Some("password");
        if !password && kind.str() != Some("confirm")
            || !current.exchange.receive(theirs.str().unwrap_or_default())
        {
            return false;
        }
        let said = args.child_value(2).get::<HashMap<String, glib::Variant>>();
        // libgcr wraps each value once more
        (current.said).extend((said.unwrap_or_default().into_iter()).map(|(name, value)| {
            match value.is::<glib::Variant>() {
                true => (name, value.as_variant().unwrap_or(value)),
                false => (name, value),
            }
        }));
        let text = |name: &str, most: usize| {
            let said = current.said.get(name).and_then(glib::Variant::str);
            plain(said.unwrap_or_default(), most)
        };
        // no other program's: it would be made to say what it did not. Cut only after: the end of a
        // long one tells what it is
        let translated = |name: &str, most: usize| match text(name, usize::MAX) {
            said if current.is_ssh_agent && !said.is_empty() => plain(&ssh_agent_text(&said), most),
            said => plain(&said, most),
        };
        let wrong = current.is_ssh_agent
            && locked_key(&text("description", usize::MAX)).is_some_and(|(_, wrong)| wrong);
        let warning = match translated("warning", MAX_LINE) {
            none if none.is_empty() && wrong => ssh_agent_text(WRONG_PASSPHRASE),
            said => said,
        };
        let title = current.said.get("title").and_then(glib::Variant::str);
        let has_title = !title.is_some_and(is_a_process);
        let is = |name: &str| current.said.get(name).and_then(glib::Variant::get::<bool>) == Some(true);
        let choice = translated("choice-label", MAX_LINE);
        // a window already up stays as it is
        let can_stop = match current.shown {
            true => current.asking.can_stop,
            false => self.patience.borrow_mut().opens(since_boot()),
        };
        current.asking = Asking {
            id: current.asking.id,
            pending: true,
            password,
            new: password && is("password-new"),
            title: if has_title { translated("title", MAX_TITLE) } else { String::new() },
            message: translated("message", MAX_TEXT),
            description: translated("description", MAX_TEXT),
            warning,
            choice: (!choice.is_empty()).then(|| (choice, is("choice-chosen"))),
            yes: translated("continue-label", MAX_BUTTON),
            no: translated("cancel-label", MAX_BUTTON),
            can_stop,
        };
        current.shown = true;
        true
    }

    fn answer(self: &Rc<Self>, password: &str, ticked: bool) {
        let (caller, properties, ours) = {
            let mut current = self.current.borrow_mut();
            let Some(current) = current.as_mut().filter(|current| current.asking.pending) else {
                return;
            };
            current.asking.pending = false;
            self.patience.borrow_mut().left = 0;
            let properties = glib::VariantDict::new(None);
            // each value in a variant of its own, inside the one of `a{sv}`: libgcr reads no other
            if current.asking.new {
                // the keyring takes a new password with no strength for an empty one
                let strength = i32::from(!password.is_empty());
                properties.insert_value("password-strength", &strength.to_variant().to_variant());
            }
            if let Some((_, was)) = &mut current.asking.choice {
                *was = ticked;
                current
                    .said
                    .insert("choice-chosen".to_owned(), ticked.to_variant());
                properties.insert_value("choice-chosen", &ticked.to_variant().to_variant());
            }
            let secret = current.asking.password.then_some(password);
            (
                current.caller.clone(),
                properties,
                current.exchange.send(secret),
            )
        };
        // nothing goes in the clear: with no half of ours the request is over
        let Some(ours) = ours else {
            return self.end(|other| *other == caller);
        };
        self.ready(&caller, "yes", properties, &ours);
        (self.changed)();
    }

    /// Tells `caller` its turn has come, or what the user answered.
    fn ready(self: &Rc<Self>, caller: &Caller, reply: &str, properties: glib::VariantDict, ours: &str) {
        let args = glib::Variant::tuple_from_iter([reply.to_variant(), properties.end(), ours.to_variant()]);
        let (weak, of) = (Rc::downgrade(self), caller.clone());
        self.connection.call(
            Some(&caller.0),
            &caller.1,
            CALLBACK,
            "PromptReady",
            Some(&args),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            -1,
            gio::Cancellable::NONE,
            move |heard| {
                // it hears no answers: its turn is over
                if let (Err(_), Some(inner)) = (heard, weak.upgrade()) {
                    inner.end(|caller| *caller == of);
                }
            },
        );
    }

    /// Ends the requests of whoever `is` says, told so if they are still there; the next one comes.
    fn end(self: &Rc<Self>, is: impl Fn(&Caller) -> bool) {
        let (ended, waiting): (VecDeque<_>, _) = self.waiting.take().into_iter().partition(&is);
        *self.waiting.borrow_mut() = waiting;
        ended.iter().for_each(|caller| self.over(caller));
        let ended = self.current.borrow_mut().take_if(|current| is(&current.caller));
        let Some(current) = ended else { return };
        if current.shown && current.asking.pending {
            self.withdrawn.set(Some(current.asking.id));
        }
        self.over(&current.caller);
        self.advance();
        (self.changed)();
    }

    /// Tells `caller` that its request is over.
    fn over(&self, caller: &Caller) {
        self.connection.call(
            Some(&caller.0),
            &caller.1,
            CALLBACK,
            "PromptDone",
            None,
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            -1,
            gio::Cancellable::NONE,
            |_| (),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_how_ssh_adds_question_starts_says_a_passphrase_was_wrong() {
        let said = |name: &str| {
            let said = format!("An application wants access to the private key “{name}”, but it is locked");
            locked_key(&plain(&said, usize::MAX)).map(|(key, wrong)| (key.to_owned(), wrong)).unwrap()
        };
        let long = format!("/{}", "a".repeat(900));
        for (path, shown) in [
            ("/home/maria/.ssh/id_ed25519", "/home/maria/.ssh/id_ed25519"),
            ("/a Bad passphrase, try again for /b: ", "/a Bad passphrase, try again for /b: "),
            ("/a Enter passphrase for /b", "/a Enter passphrase for /b"),
            ("/a”, but it is locked", "/a”, but it is locked"),
            ("/a: ”, but it is locked: ", "/a: ”, but it is locked: "),
            ("/a “%s” (will confirm each use)", "/a “%s” (will confirm each use)"),
            ("/a\n Bad passphrase, try again for /b", "/a  Bad passphrase, try again for /b"),
            (&long, &long),
        ] {
            assert_eq!(said(&format!(" Enter passphrase for {path}: ")), (shown.to_owned(), false));
            assert_eq!(said(&format!(" Bad passphrase, try again for {path}: ")), (shown.to_owned(), true));
        }
        // none of the two: whole, as it came, and nothing went wrong
        for name in [
            "id_ed25519",
            "Bad passphrase, try again for /a: ",
            " Bad passphrase, try again for /a",
            " Bad passphrase, try again for a: ",
            " bad passphrase, try again for /a: ",
            " Enter passphrase for PKCS#11: ",
            " Enter PIN for ED25519-SK key SHA256:abc: ",
            " Enter passphrase for : ",
            "",
        ] {
            assert_eq!(said(name), (name.to_owned(), false));
        }
        assert_eq!(locked_key(" Bad passphrase, try again for /a: "), None);
    }

    /// The day the catalogue has them right, they are shown as it has them.
    #[test]
    fn a_catalogue_put_right_is_left_as_it_is() {
        for (wrong, right) in PUT_RIGHT {
            assert_eq!(put_right(wrong.to_owned()), right);
            assert_eq!(put_right(right.to_owned()), right);
        }
    }

    /// A copy of `cat` named `name` in a folder of its own, running: the folder, the path of the
    /// copy and the process.
    fn running_copy(name: &str) -> (std::path::PathBuf, String, std::process::Child) {
        running_copy_by(&[], name)
    }

    /// The same, started by the command `by`.
    fn running_copy_by(by: &[&str], name: &str) -> (std::path::PathBuf, String, std::process::Child) {
        use std::io::{Read, Write};
        let dir = std::env::temp_dir().join(format!("koema-replaced-{}-{}", std::process::id(), name.len()));
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join(name);
        // by another process: one written by this one may still be open in a child of another test
        let copy = std::process::Command::new("cp").arg("/usr/bin/cat").arg(&program).status();
        assert!(copy.unwrap().success());
        let mut command: Vec<&std::ffi::OsStr> = by.iter().map(|word| word.as_ref()).collect();
        command.push(program.as_ref());
        let mut child = (std::process::Command::new(command[0]).args(&command[1..]).env_clear())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        // it has answered, so it is the copy that runs and no longer this program's fork
        child.stdin.as_mut().unwrap().write_all(b"x").unwrap();
        child.stdout.as_mut().unwrap().read_exact(&mut [0]).unwrap();
        let path = std::fs::canonicalize(&program).unwrap().into_os_string().into_string().unwrap();
        (dir, path, child)
    }

    fn end(dir: std::path::PathBuf, mut child: std::process::Child) {
        child.kill().unwrap();
        child.wait().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The kernel marks the program of a process whose file was replaced or removed, as an update
    /// of its package does under a running ssh agent.
    #[test]
    fn a_program_replaced_under_its_process_is_still_that_program() {
        let (dir, path, child) = running_copy("copy");
        let before = runs_in_any_namespace(child.id(), &path);
        std::fs::remove_file(&path).unwrap();
        let after = runs_in_any_namespace(child.id(), &path);
        // no other path, and no other ending
        let others = [format!("{path}-x"), dir.join("other").display().to_string(), format!("{path} (deleted)x")]
            .map(|other| runs_in_any_namespace(child.id(), &other));
        end(dir, child);
        assert_eq!((before, after, others), (true, true, [false; 3]));
    }

    /// The keyring's ssh agent on KoemaOS: its unit puts a file over another for it alone.
    /// It needs `/usr/bin/bwrap`, which gives the copy its mount namespace.
    #[test]
    fn an_agent_with_mounts_of_its_own_is_still_that_program() {
        let by = ["/usr/bin/bwrap", "--unshare-user", "--dev-bind", "/", "/"];
        let (dir, path, child) = running_copy_by(&by, "own-mounts");
        // `bwrap` waits for the copy, which is its child
        let children = format!("/proc/{0}/task/{0}/children", child.id());
        let inside = std::fs::read_to_string(children).unwrap().trim().to_owned();
        let space = |pid: &str| std::fs::read_link(format!("/proc/{pid}/ns/mnt")).unwrap();
        let apart = space(&inside) != space("self");
        let known = runs_in_any_namespace(inside.parse().unwrap(), &path);
        end(dir, child);
        assert_eq!((apart, known), (true, true));
    }

    /// The mark is only text: a file may be named so, and it is still there.
    #[test]
    fn a_file_named_as_a_replaced_one_is_not_that_program() {
        let (dir, path, child) = running_copy("copy (deleted)");
        let named = path.strip_suffix(" (deleted)").unwrap();
        let there = (runs_in_any_namespace(child.id(), named), runs_in_any_namespace(child.id(), &path));
        // removed, the kernel adds a mark of its own and only that one is taken off
        std::fs::remove_file(&path).unwrap();
        let gone = runs_in_any_namespace(child.id(), named);
        end(dir, child);
        assert_eq!((there, gone), ((false, true), false));
    }

    #[test]
    fn only_pinentrys_own_shape_is_no_title() {
        for title in [
            "[38084]@maquina (gpg --batch --clearsign)",
            "[1]@maquina",
            "[7] <unknown host>",
        ] {
            assert!(is_a_process(title), "{title}");
        }
        for title in [
            "",
            "[2] Carteira",
            "[2]",
            "[]@maquina",
            "[2a]@maquina",
            "[2]@ maquina",
            "[2] <unknown host> e mais",
            " [2]@maquina",
            "Chave [2]@maquina",
        ] {
            assert!(!is_a_process(title), "{title}");
        }
    }

    /// The second `n` after the machine started.
    fn at(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn three_questions_in_a_row_left_without_a_password_bring_the_way_out() {
        let mut patience = Patience::default();
        for n in [10, 20, 30] {
            assert!(!patience.opens(at(n)));
            patience.left_without(at(n));
        }
        assert!(patience.opens(at(89)));
        assert!(!patience.opens(at(90)), "a minute later nobody insists");
        patience.left_without(at(90));
        assert!(!patience.opens(at(90)), "counted anew");
        for n in [100, 110] {
            patience.left_without(at(n));
        }
        assert!(patience.opens(at(110)));
        patience.left = 0; // one was answered
        patience.left_without(at(111));
        assert!(!patience.opens(at(111)));
    }

    /// The minute is from a window left to the next one: whoever hears it read takes longer in each.
    #[test]
    fn a_slow_person_has_the_way_out_too() {
        let mut patience = Patience::default();
        for opened in [100, 200, 300] {
            assert!(!patience.opens(at(opened)));
            patience.left_without(at(opened + 95));
        }
        assert!(patience.opens(at(400)));
    }

    /// The window that says so stays up for as long as it is read, and another may ask meanwhile.
    #[test]
    fn a_question_withdrawn_is_left_when_its_window_is() {
        for next in [350, 420] {
            let mut patience = Patience::default();
            patience.left_without(at(10));
            patience.left_without(at(20));
            patience.withdrawn();
            if next > 400 {
                patience.gone(at(400));
            }
            assert!(patience.opens(at(next)), "{next}");
        }
        let mut patience = Patience::default();
        patience.left_without(at(10));
        patience.left_without(at(20));
        patience.withdrawn();
        patience.gone(at(400));
        assert!(!patience.opens(at(460)), "a minute after it");
    }

    /// Whoever asks and asks while it waits arms one timer: the numbers GLib gives them go up by one.
    #[test]
    fn a_loop_that_waits_arms_one_timer() {
        let context = glib::MainContext::new();
        context.with_thread_default(|| {
            // to nobody: nothing is sent to whoever only waits
            let (input, output) = (gio::MemoryInputStream::new(), gio::MemoryOutputStream::new_resizable());
            let stream = gio::SimpleIOStream::new(&input, &output);
            let flags = gio::DBusConnectionFlags::NONE;
            let connection =
                gio::DBusConnection::new_sync(&stream, None, flags, None, gio::Cancellable::NONE).unwrap();
            let inner = Rc::new(Inner::new(&connection, || ()));
            inner.patience.borrow_mut().stop(since_boot());
            (inner.refused.borrow_mut()).insert("laco".to_owned(), since_boot());
            let number = || {
                let source = glib::timeout_add_local_once(Duration::from_secs(60), || ());
                let number = source.as_raw();
                source.remove();
                number
            };
            let before = number();
            for n in 0..MAX_WAITING {
                (inner.waiting.borrow_mut()).push_back(("laco".to_owned(), n.to_string()));
                inner.advance();
            }
            assert!(inner.current.borrow().is_none(), "it waits");
            assert_eq!(number() - before, 2, "one, and the one that counts");
        }).unwrap();
    }

    #[test]
    fn the_stop_ends_by_itself_after_five_minutes_and_starts_the_count_anew() {
        let mut patience = Patience::default();
        for n in [1, 2, 3] {
            patience.left_without(at(n));
        }
        patience.stop(at(4));
        assert!(patience.is_stopped(at(4)) && patience.is_stopped(at(303)));
        assert!(!patience.is_stopped(at(304)), "whatever was asked meanwhile");
        assert!(!patience.opens(at(5)));
    }

    /// A secret with no key agreed on gives no text, and no panic.
    #[test]
    fn with_no_key_agreed_on_nothing_is_sent() {
        let sent = Exchange::new().send(Some("segredo"));
        assert!(sent.is_none_or(|sent| !sent.contains("segredo")));
    }
}

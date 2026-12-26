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
};

use glib::{gobject_ffi::GObject, prelude::*, translate::*};

use crate::polkit::{dbus::wipe, plain};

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
}

/// Who asks: a connection, and the object of its that hears the answers.
type Caller = (String, String);

/// The request that has the turn.
struct Current {
    caller: Caller,
    exchange: Exchange,
    /// All it has said of itself: each question brings only what changed.
    said: HashMap<String, glib::Variant>,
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
}

/// The prompter on one bus. Cloning gives the same one.
#[derive(Clone, Default)]
pub struct Source(Option<Rc<Inner>>);

impl Source {
    /// Starts it on the session bus `connection`, `changed` called each time what is asked
    /// changes; only for the Koema's own session. The names are asked for in line and are not
    /// given up: another prompter that has them now keeps them until it ends.
    pub fn start(connection: &gio::DBusConnection, changed: impl Fn() + 'static) -> Self {
        let inner = Rc::new(Inner {
            connection: connection.clone(),
            changed: Box::new(changed),
            waiting: RefCell::default(),
            current: RefCell::default(),
            withdrawn: Cell::default(),
            last_id: Cell::default(),
        });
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
        let (caller, no) = {
            let mut current = inner.current.borrow_mut();
            let Some(current) = current.as_mut().filter(|current| current.shown) else {
                return;
            };
            // shortcut: an asker that neither asks again nor stops keeps the others waiting, as
            // with libgcr's own prompter; end it after a time if one ever does
            current.shown = false;
            let pending = std::mem::take(&mut current.asking.pending);
            (
                current.caller.clone(),
                pending.then(|| current.exchange.send(None)),
            )
        };
        let Some(ours) = no else {
            return inner.end(|other| *other == caller);
        };
        match ours {
            Some(ours) => inner.ready(&caller, "no", glib::VariantDict::new(None), &ours),
            // told that it is over is as good as a no
            None => inner.end(|other| *other == caller),
        }
        (inner.changed)();
    }

    /// Whether the request `id`, shown until now, was ended by its asker with the question open;
    /// said once.
    pub fn take_withdrawn(&self, id: u64) -> bool {
        let Some(inner) = &self.0 else { return false };
        let withdrawn = inner.withdrawn.get() == Some(id);
        if withdrawn {
            inner.withdrawn.set(None);
        }
        withdrawn
    }
}

impl Inner {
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
        match taken {
            Ok(()) => invocation.return_value(None),
            Err(error) => invocation.return_dbus_error(error, ""),
        }
        // after the answer to the call, as the asker expects
        match method {
            "BeginPrompting" => self.advance(),
            _ => (self.changed)(),
        }
    }

    /// Gives the turn to the next in line, when nobody has it.
    fn advance(self: &Rc<Self>) {
        if self.current.borrow().is_some() {
            return;
        }
        let Some(caller) = self.waiting.borrow_mut().pop_front() else {
            return;
        };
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
            asking: Asking {
                id: self.last_id.get(),
                ..Asking::default()
            },
            shown: false,
        });
        self.ready(&caller, "", glib::VariantDict::new(None), &ours);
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
        let is = |name: &str| current.said.get(name).and_then(glib::Variant::get::<bool>) == Some(true);
        let choice = text("choice-label", MAX_LINE);
        current.asking = Asking {
            id: current.asking.id,
            pending: true,
            password,
            new: password && is("password-new"),
            title: text("title", MAX_TITLE),
            message: text("message", MAX_TEXT),
            description: text("description", MAX_TEXT),
            warning: text("warning", MAX_LINE),
            choice: (!choice.is_empty()).then(|| (choice, is("choice-chosen"))),
            yes: text("continue-label", MAX_BUTTON),
            no: text("cancel-label", MAX_BUTTON),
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

    /// A secret with no key agreed on gives no text, and no panic.
    #[test]
    fn with_no_key_agreed_on_nothing_is_sent() {
        let sent = Exchange::new().send(Some("segredo"));
        assert!(sent.is_none_or(|sent| !sent.contains("segredo")));
    }
}

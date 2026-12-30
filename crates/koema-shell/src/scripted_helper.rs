//! A stand-in for polkit's helper, compiled only in the tests' build (`test-server`) and chosen only
//! by `KOEMA_POLKIT_HELPER=<file>`, which the tests
//! of the password window set so that none of them reaches this machine's PAM (a wrong password
//! typed there would count toward `pam_faillock` on a real account).
//!
//! It is not a hole: the helper's answer only ends the agent's own `BeginAuthentication`.
//! polkitd authorizes only what the real helper (setuid, or its socket, run as root) confirmed
//! to it with `AuthenticationAgentResponse2`, which this never sends, so a Shell started with
//! this variable cannot authorize anything.
//!
//! The file's first line is the password. An answer equal to it completes the try with `true`,
//! any other with `false`; with a second line, a code, the right password is followed by a question for it. Each try's uid is added to `<file>.tries`. The line `travar` answers each try with the two texts `pam_faillock`
//! says and `false`, with no question. The file is read at each try. While `<file>.slow` exists, an answer
//! is judged only after a second and a half, as PAM does with a wrong one.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gtk4::glib;
use koema_shell::polkit::{Conversation, Event, Helper};

pub struct Scripted {
    file: std::path::PathBuf,
}

impl Scripted {
    /// The helper `KOEMA_POLKIT_HELPER` names, if it is set.
    pub fn from_env() -> Option<Self> {
        let file = std::env::var_os("KOEMA_POLKIT_HELPER").filter(|file| !file.is_empty())?;
        Some(Self { file: file.into() })
    }
}

struct Try {
    secret: RefCell<String>,
    /// Asked for after the password, if there is one.
    code: Cell<Option<String>>,
    event: Rc<dyn Fn(Event)>,
    ended: Cell<bool>,
    slow: std::path::PathBuf,
}

/// Tells `events` one after the other from the main loop, as the real helper does, never from
/// inside the call that started or answered the try.
fn later(event: &Rc<dyn Fn(Event)>, events: Vec<Event>) {
    let event = event.clone();
    // a timeout, not an idle: the real helper's words come from a file descriptor, at the default priority
    glib::timeout_add_local_once(std::time::Duration::ZERO, move || {
        events.into_iter().for_each(|one| event(one))
    });
}

impl Helper for Scripted {
    fn start(&self, uid: u32, _cookie: &str, event: Box<dyn Fn(Event)>) -> Option<Box<dyn Conversation>> {
        // each try's uid, for a test to see who was asked
        let mut tries = self.file.clone().into_os_string();
        tries.push(".tries");
        if let Ok(mut tries) = std::fs::OpenOptions::new().create(true).append(true).open(tries) {
            let _ = std::io::Write::write_all(&mut tries, format!("{uid}\n").as_bytes());
        }
        let text = std::fs::read_to_string(&self.file).unwrap_or_default();
        let secret = text.lines().next().unwrap_or_default().to_owned();
        let event: Rc<dyn Fn(Event)> = Rc::from(event);
        let events = if secret == "travar" {
            vec![
                Event::Info("The account is locked due to 3 failed logins.".to_owned()),
                Event::Info("(10 minutes left to unlock)".to_owned()),
                Event::Completed(false),
            ]
        } else {
            vec![Event::Request {
                prompt: "Password: ".to_owned(),
                echo: false,
            }]
        };
        later(&event, events);
        Some(Box::new(Try {
            secret: RefCell::new(secret),
            code: Cell::new(text.lines().nth(1).map(str::to_owned)),
            event,
            ended: Cell::new(false),
            slow: self.file.with_extension("slow"),
        }))
    }
}

impl Conversation for Try {
    fn respond(&self, answer: &mut String) {
        let secret = self.secret.borrow().clone();
        let right = std::mem::take(answer) == secret && !secret.is_empty();
        if let Some(code) = self.code.take().filter(|_| right) {
            self.secret.replace(code);
            let prompt = "Code: ".to_owned();
            return later(&self.event, vec![Event::Request { prompt, echo: false }]);
        }
        if !self.ended.replace(true) {
            let event = self.event.clone();
            let takes = if self.slow.exists() { 1500 } else { 0 };
            glib::timeout_add_local_once(std::time::Duration::from_millis(takes), move || {
                event(Event::Completed(right))
            });
        }
    }

    fn cancel(&self) {
        self.ended.set(true);
    }
}

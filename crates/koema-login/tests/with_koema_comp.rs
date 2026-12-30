//! The real login screen against a headless Koema Comp in its login mode (running in the test thread)
//! and a fake greetd on a Unix socket of the test's own folder, driven by the keyboard alone and
//! seen through its accessibility tree (AT-SPI), as the Painel's and the Shell's tests see their
//! apps. Nothing here reaches this machine's greetd, PAM or logind: the greetd is the fake below,
//! which keeps greetd's rules (one session being configured at a time, until it is cancelled), and
//! logind is a fake on the test's own system bus. The Painel's `seen` and the shell's private
//! buses are the ones those tests use.

#[path = "../../koema-shell/tests/short_dir/mod.rs"]
mod short_dir;

use std::{
    collections::{HashMap, VecDeque},
    io::Write as _,
    os::{
        fd::OwnedFd,
        unix::net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use koema_comp::{ClientState, State};
use smithay::{
    backend::input::{InputTime, KeyState},
    input::keyboard::Keycode,
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::wayland_server::Display,
    utils::Transform,
};

#[allow(dead_code)]
#[path = "../../koema-painel/tests/seen/mod.rs"]
mod seen;
use seen::{Node, Screen, Seen, private_bus::Bus};
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_logind/mod.rs"]
mod private_logind;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_objects/mod.rs"]
mod private_objects;
use private_logind::Logind;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/camera/mod.rs"]
mod camera;

/// Generous: a cold GTK start on a loaded machine can take seconds.
const TIMEOUT: Duration = Duration::from_secs(60);
const TITLE: &str = "Entrar";

// evdev codes
const ESC: u32 = 1;
const ENTER: u32 = 28;
const SPACE: u32 = 57;
const SHIFT: u32 = 42;

// ---- Koema Comp, in its login mode ----

struct KoemaComp {
    display: Display<State>,
    state: State,
    outputs: Vec<Output>,
    millis: u32,
}

impl KoemaComp {
    fn new() -> Self {
        let display = Display::<State>::new().unwrap();
        let mut state = State::new(&display.handle());
        state.login_mode = true;
        let properties = PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "Koema".into(),
            model: "Headless".into(),
            serial_number: "1".into(),
        };
        let mode = Mode {
            size: (1280, 800).into(),
            refresh: 60_000,
        };
        let output = state.add_output("headless-1".into(), properties, mode, Transform::Normal);
        Self {
            display,
            state,
            outputs: vec![output],
            millis: 0,
        }
    }

    /// One turn of Koema Comp's loop, each a drawn frame, so the screen keeps committing.
    fn turn(&mut self, login: &mut Login) {
        login.poll();
        self.state.dispatch_clients(&mut self.display).unwrap();
        self.state.after_dispatch();
        for output in &self.outputs {
            self.state.send_frame_callbacks(output, true, Instant::now());
        }
        self.display.flush_clients().unwrap();
    }

    /// Runs Koema Comp until `done` has something, failing after [`TIMEOUT`] with `what` and the log.
    fn run_until<T>(&mut self, login: &mut Login, what: &str, mut done: impl FnMut(&Self) -> Option<T>) -> T {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if let Some(found) = done(self) {
                return found;
            }
            self.turn(login);
            assert!(
                Instant::now() < deadline && login.ended.is_none(),
                "{what}: not within {TIMEOUT:?}; the screen {:?}, its log:\n{}",
                login.ended,
                login.log()
            );
            thread::sleep(Duration::from_millis(5)); // pacing only
        }
    }

    fn time(&mut self) -> InputTime {
        self.millis += 100;
        InputTime::from_millis(self.millis)
    }

    /// Presses and lets go of a key, then runs Koema Comp a moment.
    fn type_key(&mut self, login: &mut Login, evdev_code: u32) {
        self.chord(login, &[evdev_code]);
    }

    fn chord(&mut self, login: &mut Login, evdev_codes: &[u32]) {
        // xkb keycodes are evdev codes + 8
        let keys = evdev_codes
            .iter()
            .map(|code| (Keycode::new(code + 8), KeyState::Pressed));
        let up = evdev_codes
            .iter()
            .rev()
            .map(|code| (Keycode::new(code + 8), KeyState::Released));
        for (keycode, state) in keys.chain(up).collect::<Vec<_>>() {
            let time = self.time();
            self.state.key(keycode, state, time);
            let until = Instant::now() + Duration::from_millis(20);
            while Instant::now() < until {
                self.turn(login);
                thread::sleep(Duration::from_millis(5));
            }
        }
    }

    /// Holds a key down for `time` and lets go of it: the screen repeats it, as it does a real
    /// keyboard's.
    fn hold_key(&mut self, login: &mut Login, evdev_code: u32, time: Duration) {
        for state in [KeyState::Pressed, KeyState::Released] {
            let at = self.time();
            self.state.key(Keycode::new(evdev_code + 8), state, at);
            let until = Instant::now() + time;
            while state == KeyState::Pressed && Instant::now() < until {
                self.turn(login);
                thread::sleep(Duration::from_millis(5));
            }
        }
    }

    /// Types `text`: lower-case letters, digits, spaces, dots, slashes, hyphens and colons.
    fn type_text(&mut self, login: &mut Login, text: &str) {
        for letter in text.chars() {
            let code = match letter {
                ' ' => SPACE,
                '.' => 52,
                '/' => 53,
                '-' => 12,
                ':' => {
                    self.chord(login, &[SHIFT, 39]);
                    continue;
                }
                digit if digit.is_ascii_digit() => {
                    let digit = digit.to_digit(10).unwrap();
                    if digit == 0 { 11 } else { 1 + digit }
                }
                letter => {
                    let (row, first) = [("qwertyuiop", 16), ("asdfghjkl", 30), ("zxcvbnm", 44)]
                        .into_iter()
                        .find(|(row, _)| row.contains(letter))
                        .expect("a lower-case letter");
                    first + row.find(letter).unwrap() as u32
                }
            };
            self.type_key(login, code);
        }
    }
}

// ---- the fake greetd ----

/// What an account does when greetd's PAM is asked to log it in.
#[derive(Clone, Copy)]
enum Kind {
    /// "Password:", then the right one.
    Normal,
    /// No password at all: PAM lets it in without a question.
    Open,
    /// Two messages about the lock, "Password:", and the password never serves.
    Locked,
    /// The banner, "New password:", "Retype new password:", and the two must be the same.
    Expired,
    /// A message and a question that no PAM of ours is known to send.
    Strange,
}

enum Step {
    Info(&'static str),
    Secret(&'static str),
    Visible(&'static str),
}

/// A session being configured.
struct Conversation {
    kind: Kind,
    password: &'static str,
    steps: VecDeque<Step>,
    answers: Vec<String>,
    /// How it ended: `None` while it asks, `Some(true)` for success, `Some(false)` for an error.
    ended: Option<bool>,
}

#[derive(Default)]
struct GreetdState {
    /// What was asked of it, in order, without the answers (`create_session ana`, `cancel_session`).
    asked: Vec<String>,
    /// Every answer to a question, whatever the session (`None` is an answer of nothing).
    answers: Vec<Option<String>>,
    /// The command and the environment of `start_session`.
    started: Option<(Vec<String>, Vec<String>)>,
    /// How long it takes to answer, as PAM does with a wrong password.
    takes: Duration,
}

struct Greetd {
    socket: PathBuf,
    state: Arc<Mutex<GreetdState>>,
}

impl Greetd {
    fn start(dir: &Path, accounts: HashMap<&'static str, (Kind, &'static str)>) -> Self {
        let socket = dir.join("greetd.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let state: Arc<Mutex<GreetdState>> = Arc::default();
        let shared = state.clone();
        thread::spawn(move || {
            while let Ok((stream, _)) = listener.accept() {
                serve(stream, &accounts, &shared);
            }
        });
        Self { socket, state }
    }

    fn asked(&self) -> Vec<String> {
        self.state.lock().unwrap().asked.clone()
    }

    fn answers(&self) -> Vec<Option<String>> {
        self.state.lock().unwrap().answers.clone()
    }

    fn started(&self) -> Option<(Vec<String>, Vec<String>)> {
        self.state.lock().unwrap().started.clone()
    }
}

fn read_frame(stream: &mut UnixStream) -> Option<serde_json::Value> {
    use std::io::Read;
    let mut length = [0; 4];
    stream.read_exact(&mut length).ok()?;
    let mut json = vec![0; u32::from_ne_bytes(length) as usize];
    stream.read_exact(&mut json).ok()?;
    serde_json::from_slice(&json).ok()
}

fn reply(stream: &mut UnixStream, json: serde_json::Value) {
    let json = json.to_string();
    let mut message = (json.len() as u32).to_ne_bytes().to_vec();
    message.extend_from_slice(json.as_bytes());
    let _ = stream.write_all(&message);
}

fn error(kind: &str, description: &str) -> serde_json::Value {
    serde_json::json!({"type": "error", "error_type": kind, "description": description})
}

/// greetd's side of one connection, with greetd's rules.
fn serve(
    mut stream: UnixStream,
    accounts: &HashMap<&'static str, (Kind, &'static str)>,
    shared: &Mutex<GreetdState>,
) {
    let mut session: Option<Conversation> = None;
    while let Some(request) = read_frame(&mut stream) {
        let kind = request["type"].as_str().unwrap_or_default().to_owned();
        let mut state = shared.lock().unwrap();
        let line = match kind.as_str() {
            "create_session" => format!(
                "create_session {}",
                request["username"].as_str().unwrap_or_default()
            ),
            other => other.to_owned(),
        };
        state.asked.push(line);
        let answer = match kind.as_str() {
            "create_session" => {
                if session.is_some() {
                    error("error", "a session is already being configured")
                } else {
                    let user = request["username"].as_str().unwrap_or_default();
                    let (kind, password) = accounts.get(user).copied().unwrap_or((Kind::Strange, ""));
                    let steps = match kind {
                        Kind::Normal => vec![Step::Secret("Password: ")],
                        Kind::Open => vec![],
                        Kind::Locked => vec![
                            Step::Info("The account is locked due to 3 failed logins."),
                            Step::Info("(15 minutes left to unlock)"),
                            Step::Secret("Password: "),
                        ],
                        Kind::Expired => vec![
                            Step::Info(
                                "You are required to change your password immediately (administrator enforced).",
                            ),
                            Step::Secret("New password: "),
                            Step::Secret("Retype new password: "),
                        ],
                        Kind::Strange => vec![Step::Info("Something new."), Step::Visible("Token: ")],
                    };
                    let mut conversation = Conversation {
                        kind,
                        password,
                        steps: steps.into(),
                        answers: Vec::new(),
                        ended: None,
                    };
                    let first = next(&mut conversation);
                    session = Some(conversation);
                    first
                }
            }
            "post_auth_message_response" => {
                let given = request["response"].as_str().map(str::to_owned);
                match session.as_mut() {
                    Some(conversation) if conversation.ended.is_none() => {
                        state.answers.push(given.clone());
                        if let Some(given) = given {
                            conversation.answers.push(given);
                        }
                        next(conversation)
                    }
                    _ => error("error", "there is no question to answer"),
                }
            }
            "start_session" => match session.as_ref().map(|c| c.ended) {
                Some(Some(true)) => {
                    let words = |key: &str| {
                        request[key]
                            .as_array()
                            .map(|words| {
                                words
                                    .iter()
                                    .filter_map(|w| w.as_str().map(str::to_owned))
                                    .collect()
                            })
                            .unwrap_or_default()
                    };
                    state.started = Some((words("cmd"), words("env")));
                    serde_json::json!({"type": "success"})
                }
                _ => error("error", "the session is not ready to start"),
            },
            "cancel_session" => match session.take() {
                Some(_) => serde_json::json!({"type": "success"}),
                None => error("error", "no session is being configured"),
            },
            _ => error("error", "unknown request"),
        };
        let takes = state.takes;
        drop(state);
        thread::sleep(takes);
        reply(&mut stream, answer);
    }
}

/// The next message of a conversation, or how it ends once every step was answered.
fn next(conversation: &mut Conversation) -> serde_json::Value {
    let message = |kind: &str, text: &str| serde_json::json!({"type": "auth_message", "auth_message_type": kind, "auth_message": text});
    match conversation.steps.pop_front() {
        Some(Step::Info(text)) => message("info", text),
        Some(Step::Secret(text)) => message("secret", text),
        Some(Step::Visible(text)) => message("visible", text),
        None => {
            let answers = &conversation.answers;
            let (success, answer) = match conversation.kind {
                Kind::Normal if answers.first().map(String::as_str) == Some(conversation.password) => {
                    (true, serde_json::json!({"type": "success"}))
                }
                Kind::Open => (true, serde_json::json!({"type": "success"})),
                Kind::Expired if answers.len() == 2 && answers[0] == answers[1] => {
                    (true, serde_json::json!({"type": "success"}))
                }
                Kind::Expired => (false, error("error", "pam_chauthtok: AUTHTOK_ERR")),
                Kind::Strange => (false, error("error", "expected Cancel, got: abc")),
                _ => (false, error("auth_error", "pam_authenticate: AUTH_ERR")),
            };
            conversation.ended = Some(success);
            answer
        }
    }
}

// ---- the screen under test ----

/// The real login screen, started by the test and ended with it.
struct Login {
    child: Child,
    /// How it ended: a screen that ends is the failure, unless the login was done.
    ended: Option<ExitStatus>,
    log: PathBuf,
}

impl Login {
    fn poll(&mut self) {
        if self.ended.is_none() {
            self.ended = self.child.try_wait().unwrap();
        }
    }

    fn log(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }
}

impl Drop for Login {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The test's folders and fakes: nothing of this machine, its greetd or its logind is touched.
struct Session {
    #[allow(dead_code)]
    runtime_dir: PathBuf,
    koema_comp: KoemaComp,
    login: Login,
    seen: Seen,
    greetd: Greetd,
    logind: Logind,
    _system: Bus,
}

/// `name` that no other test uses: each run empties the folder of its name first.
fn runtime_dir(name: &str) -> PathBuf {
    short_dir::folder(&format!("runtime-login-{name}"))
}

fn accounts() -> HashMap<&'static str, (Kind, &'static str)> {
    HashMap::from([
        ("ana", (Kind::Normal, "certa123")),
        ("maria", (Kind::Open, "")),
        ("trancado", (Kind::Locked, "")),
        ("pedro", (Kind::Expired, "")),
        ("estranho", (Kind::Strange, "")),
    ])
}

impl Session {
    /// The screen on greetd's socket, and logind saying `can_power_off` of the power off.
    fn start(name: &str, can_power_off: &'static str, login_file: Option<&str>, greetd_exists: bool) -> Self {
        let runtime_dir = runtime_dir(name);
        let etc = runtime_dir.join("etc-koema");
        std::fs::create_dir_all(&etc).unwrap();
        if let Some(text) = login_file {
            std::fs::write(etc.join("login.toml"), text).unwrap();
        }
        let system = Bus::system(&runtime_dir);
        let logind = Logind::start(&system.address);
        logind.script.lock().unwrap().can_power_off = can_power_off;
        let greetd = Greetd::start(&runtime_dir, accounts());
        let seen = Seen::start(&format!("login-{name}"));
        let mut koema_comp = KoemaComp::new();
        let socket = if greetd_exists {
            greetd.socket.clone()
        } else {
            runtime_dir.join("no-greetd.sock")
        };
        let login = start_login(&mut koema_comp, &runtime_dir, &socket, &seen);
        let mut session = Self {
            runtime_dir,
            koema_comp,
            login,
            seen,
            greetd,
            logind,
            _system: system,
        };
        session.wait("the screen", |screen| {
            screen.find("button", TITLE).is_some().then_some(())
        });
        session
    }

    /// What the screen shows.
    fn window(&self) -> Screen {
        self.seen.screen().window(TITLE)
    }

    /// Runs Koema Comp until `done` holds of what the screen shows, read in a thread of its own: the
    /// login screen may be waiting for Koema Comp, which runs on this one.
    fn wait<T>(&mut self, what: &str, mut done: impl FnMut(&Screen) -> Option<T>) -> T {
        let Self {
            koema_comp,
            login,
            seen,
            ..
        } = self;
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let screen = thread::scope(|scope| {
                let reading = scope.spawn(|| seen.screen().window(TITLE));
                koema_comp.run_until(login, what, |_| reading.is_finished().then_some(()));
                reading.join().unwrap()
            });
            if let Some(found) = done(&screen) {
                return found;
            }
            assert!(
                Instant::now() < deadline,
                "{what}: not within {TIMEOUT:?}; the screen shows:\n{}\nits log:\n{}",
                screen.dump(),
                login.log()
            );
        }
    }

    /// An entry of the screen by its name (the label of what is asked), once it is sensitive and
    /// has the keyboard, as a person waits for before typing.
    fn entry(&mut self, name: &str) -> Node {
        self.wait(&format!("the entry {name:?} with the keyboard"), |screen| {
            (screen.nodes().iter())
                .find(|node| node.name == name && node.role != "label" && node.role != "button")
                .filter(|node| node.focused && node.sensitive)
                .cloned()
        })
    }

    fn says(&mut self, text: &str) {
        self.wait(&format!("the screen to say {text:?}"), |screen| {
            said(screen, text).then_some(())
        });
    }

    fn type_text(&mut self, text: &str) {
        let Self {
            koema_comp, login, ..
        } = self;
        koema_comp.type_text(login, text);
    }

    fn key(&mut self, code: u32) {
        let Self {
            koema_comp, login, ..
        } = self;
        koema_comp.type_key(login, code);
    }

    fn hold(&mut self, code: u32, time: Duration) {
        let Self {
            koema_comp, login, ..
        } = self;
        koema_comp.hold_key(login, code, time);
    }

    fn back_tab(&mut self) {
        let Self {
            koema_comp, login, ..
        } = self;
        // Shift+Tab, in evdev codes
        koema_comp.chord(login, &[42, 15]);
    }

    /// Types `text` and waits for the entry to hold that many characters.
    fn type_into(&mut self, entry: &Node, text: &str) {
        self.type_text(text);
        let count = text.chars().count();
        let Self {
            koema_comp,
            login,
            seen,
            ..
        } = self;
        koema_comp.run_until(login, "the text typed", |_| {
            (seen.text(entry).chars().count() == count).then_some(())
        });
    }

    /// Nothing a screen reader is told, and nothing of the log, says `word`.
    fn never_said(&self, word: &str) {
        let screen = self.seen.screen();
        assert!(!screen.dump().contains(word), "{}", screen.dump());
        for node in screen.nodes() {
            assert!(!self.seen.description(node).contains(word), "{node:?}");
        }
        let log = self.login.log();
        assert!(!log.contains(word), "{log}");
    }

    /// Waits for `what` of the fake greetd.
    fn greetd<T>(&mut self, what: &str, mut done: impl FnMut(&Greetd) -> Option<T>) -> T {
        let Self {
            koema_comp,
            login,
            greetd,
            ..
        } = self;
        koema_comp.run_until(login, what, |_| done(greetd))
    }

    /// The user typed and Enter: the question that follows is in the entry named `question`.
    fn log_in_as(&mut self, user: &str, question: &str) -> Node {
        let entry = self.entry("Usuário");
        self.type_into(&entry, user);
        self.key(ENTER);
        self.entry(question)
    }

    /// Waits until the screen ended, the login done.
    fn ends_well(&mut self) {
        let Self {
            koema_comp, login, ..
        } = self;
        let deadline = Instant::now() + TIMEOUT;
        while login.ended.is_none() {
            koema_comp.turn(login);
            assert!(
                Instant::now() < deadline,
                "the screen did not end:\n{}",
                login.log()
            );
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(login.ended.unwrap().code(), Some(0), "{}", login.log());
    }
}

/// Whether a label of the screen says `text`: the messages are lines of one label.
fn said(screen: &Screen, text: &str) -> bool {
    (screen.nodes().iter()).any(|node| node.role == "label" && node.name.contains(text))
}

fn start_login(koema_comp: &mut KoemaComp, runtime_dir: &Path, greetd: &Path, seen: &Seen) -> Login {
    let (server_end, client_end) = UnixStream::pair().unwrap();
    koema_comp
        .state
        .display_handle
        .insert_client(server_end, Arc::new(ClientState::default()))
        .unwrap();
    let log = runtime_dir.join("login.log");
    let mut args: Vec<String> = ["WAYLAND_DISPLAY", "DISPLAY", "GDK_BACKEND", "GSK_RENDERER"]
        .iter()
        .flat_map(|var| ["-u".to_owned(), var.to_string()])
        .collect();
    // the connection is the screen's standard input: the one descriptor a Command hands down
    // without unsafe code
    args.push("WAYLAND_SOCKET=0".to_owned());
    args.push("GSK_RENDERER=cairo".to_owned());
    args.push(format!("XDG_RUNTIME_DIR={}", runtime_dir.display()));
    // a picture loader killed midway leaves its file there
    args.push(format!("TMPDIR={}", short_dir::base().display()));
    args.push(format!("GREETD_SOCK={}", greetd.display()));
    // never the user's session bus, nor the machine's system bus: the test's own, which has the
    // fake logind
    args.push(format!(
        "DBUS_SESSION_BUS_ADDRESS=unix:path={}",
        runtime_dir.join("no-bus").display()
    ));
    args.push(format!(
        "DBUS_SYSTEM_BUS_ADDRESS={}",
        seen::private_bus::system_address(runtime_dir)
    ));
    // nor the user's home, caches or state
    let home = runtime_dir.join("home");
    args.push(format!("HOME={}", home.display()));
    args.push(format!(
        "XDG_CONFIG_HOME={}",
        runtime_dir.join("config").display()
    ));
    // nor the settings of the session the tests run in (GTK takes its icon theme from the folders of `XDG_CONFIG_DIRS`)
    args.push(format!(
        "XDG_CONFIG_DIRS={}",
        runtime_dir.join("config-dirs").display()
    ));
    args.push(format!("XDG_DATA_HOME={}", runtime_dir.join("data").display()));
    let cache = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache");
    args.push(format!("XDG_CACHE_HOME={}", cache.display()));
    // the screen's own texts are Portuguese in the source
    args.push("LC_ALL=C.UTF-8".to_owned());
    args.push("GTK_A11Y=atspi".to_owned());
    args.push(format!("AT_SPI_BUS_ADDRESS={}", seen.address()));
    args.push("GSETTINGS_BACKEND=memory".to_owned());
    args.push("sh".to_owned());
    args.push("-c".to_owned());
    args.push(r#"exec "$0" --config-dir "$1" 2>"$2""#.to_owned());
    args.push(env!("CARGO_BIN_EXE_koema-login").to_owned());
    args.push(runtime_dir.join("etc-koema").display().to_string());
    args.push(log.display().to_string());
    let child = Command::new("env")
        .args(args)
        .stdin(Stdio::from(OwnedFd::from(client_end)))
        .spawn()
        .unwrap();
    Login {
        child,
        ended: None,
        log,
    }
}

// ---- the tests ----

#[test]
fn the_right_password_starts_the_koema_session_and_the_screen_ends_at_once() {
    let mut s = Session::start("certa", "yes", None, true);
    // Koema Comp's login mode made it whole, with no help of its own
    assert!(s.koema_comp.state.space.elements().next().is_some());
    assert!(s.koema_comp.state.space.elements().all(|w| w.is_fullscreen()));

    let entry = s.log_in_as("ana", "Senha:");
    assert_eq!(s.greetd.asked(), ["create_session ana"]);
    assert_eq!(s.seen.text(&entry), "");
    s.type_into(&entry, "certa123");
    // a screen reader is told nothing of it, nor is the log
    assert_ne!(s.seen.text(&entry), "certa123");
    s.never_said("certa123");
    s.key(ENTER);
    s.greetd("start_session", |greetd| greetd.started());
    // the one beside the login screen, else the installed one: never the first `koema-comp` of the `PATH`
    let login = std::path::Path::new(env!("CARGO_BIN_EXE_koema-login"));
    let session = Some(login.with_file_name("koema-comp"))
        .filter(|beside| beside.is_file())
        .unwrap_or_else(|| "/usr/bin/koema-comp".into());
    assert_eq!(
        s.greetd.started(),
        Some((
            vec![format!("'{}'", session.display()), "--real-session".to_owned()],
            vec![]
        ))
    );
    assert_eq!(s.greetd.answers(), [Some("certa123".to_owned())]);
    s.ends_well();
    s.never_said("certa123");
}

#[test]
fn a_wrong_password_is_said_the_field_is_empty_and_the_same_user_is_asked_again() {
    let mut s = Session::start("errada", "yes", None, true);
    let entry = s.log_in_as("ana", "Senha:");
    s.type_into(&entry, "errada1");
    s.key(ENTER);
    s.says("Senha incorreta.");
    // greetd's own rule: it was told to cancel before the next session
    let entry = s.entry("Senha:");
    assert_eq!(s.seen.text(&entry), "", "what was typed is gone");
    assert_eq!(
        s.greetd.asked(),
        [
            "create_session ana",
            "post_auth_message_response",
            "cancel_session",
            "create_session ana"
        ]
    );
    s.never_said("errada1");
    // as PAM gave it, for the journal
    assert!(s.login.log().contains("koema-login: pam_authenticate: AUTH_ERR\n"), "{}", s.login.log());
    s.type_into(&entry, "certa123");
    s.key(ENTER);
    s.greetd("start_session", |greetd| greetd.started());
    s.ends_well();
}

#[test]
fn a_locked_account_says_why_and_for_how_long_and_a_refusal_does_not_hide_it() {
    let mut s = Session::start("trancada", "yes", None, true);
    let entry = s.log_in_as("trancado", "Senha:");
    // read before PAM went on, and still there with the question
    assert!(said(
        &s.window(),
        "A conta está travada por 3 tentativas de senha erradas."
    ));
    assert!(said(&s.window(), "Faltam 15 minutos para destravar."));
    s.type_into(&entry, "qualquer1");
    s.key(ENTER);
    s.says("Senha incorreta.");
    s.entry("Senha:");
    let screen = s.window();
    assert!(
        said(&screen, "A conta está travada por 3 tentativas de senha erradas."),
        "{}",
        screen.dump()
    );
    assert!(
        said(&screen, "Faltam 15 minutos para destravar."),
        "{}",
        screen.dump()
    );
    s.never_said("qualquer1");
}

#[test]
fn an_expired_password_is_changed_on_the_screen_with_each_field_empty() {
    let mut s = Session::start("vencida", "yes", None, true);
    // no "Password:" first: the first question is the new password
    let entry = s.log_in_as("pedro", "Nova senha:");
    assert!(
        said(&s.window(), "A senha venceu: é preciso trocá-la agora."),
        "{}",
        s.window().dump()
    );
    s.type_into(&entry, "nova-senha-1");
    s.never_said("nova-senha-1");
    s.key(ENTER);
    // the field was emptied for the next question: regreet kept the text, and "Retype" failed
    let entry = s.entry("Repita a nova senha:");
    assert_eq!(s.seen.text(&entry), "");
    s.type_into(&entry, "outra-senha-2");
    s.key(ENTER);
    // refused: said, and asked again from the start, the banner too
    s.says("A senha nova foi recusada: é fraca demais, ou as duas digitações não são iguais. Tente de novo.");
    let entry = s.entry("Nova senha:");
    assert_eq!(s.seen.text(&entry), "");
    assert!(
        said(&s.window(), "A senha venceu: é preciso trocá-la agora."),
        "{}",
        s.window().dump()
    );
    s.type_into(&entry, "boa-senha-3");
    s.key(ENTER);
    let entry = s.entry("Repita a nova senha:");
    s.type_into(&entry, "boa-senha-3");
    s.never_said("boa-senha-3");
    s.never_said("outra-senha-2");
    s.key(ENTER);
    s.greetd("start_session", |greetd| greetd.started());
    let answers: Vec<_> = ["nova-senha-1", "outra-senha-2", "boa-senha-3", "boa-senha-3"]
        .into_iter()
        .map(|answer| Some(answer.to_owned()))
        .collect();
    // the banner and the two questions were answered with nothing, then the passwords
    let given: Vec<_> = s.greetd.answers().into_iter().filter(|a| a.is_some()).collect();
    assert_eq!(given, answers);
    s.ends_well();
}

#[test]
fn escape_gives_up_the_session_and_gives_the_user_back() {
    let mut s = Session::start("cancelar", "yes", None, true);
    s.log_in_as("ana", "Senha:");
    s.key(ESC);
    s.entry("Usuário");
    assert_eq!(s.greetd.asked(), ["create_session ana", "cancel_session"]);
    assert!(
        !s.window()
            .nodes()
            .iter()
            .any(|node| node.name == "Senha:" && node.role != "label")
    );
    // the same user, again: greetd has no session being configured any more
    let entry = s.entry("Usuário");
    assert_eq!(s.seen.text(&entry), "ana");
    s.key(ENTER);
    s.entry("Senha:");
    assert_eq!(
        s.greetd.asked().last().map(String::as_str),
        Some("create_session ana")
    );
}

#[test]
fn what_is_not_known_is_shown_as_it_came_and_a_visible_question_shows_what_is_typed() {
    let mut s = Session::start("estranha", "yes", None, true);
    let entry = s.log_in_as("estranho", "Token:");
    assert!(said(&s.window(), "Something new."), "{}", s.window().dump());
    s.type_into(&entry, "abc");
    assert_eq!(s.seen.text(&entry), "abc");
    s.key(ENTER);
    s.says("expected Cancel, got: abc");
    // not one of PAM's: it could have what was typed
    assert!(!s.login.log().contains("got:"), "{}", s.login.log());
}

#[test]
fn reboot_and_power_off_ask_logind_without_interaction() {
    let mut s = Session::start("energia", "yes", None, true);
    let (restart, off) = s.wait("both buttons free", |screen| {
        let restart = screen
            .find("button", "Reiniciar")
            .filter(|b| b.sensitive)?
            .clone();
        let off = screen.find("button", "Desligar").filter(|b| b.sensitive)?.clone();
        Some((restart, off))
    });
    s.seen.click(&restart);
    // the second waits for the first, which may be waiting for Koema Comp
    s.wait("the first click landed", |_| Some(()));
    s.seen.click(&off);
    let Session {
        koema_comp,
        login,
        logind,
        ..
    } = &mut s;
    koema_comp.run_until(login, "logind asked", |_| {
        (logind.acted().len() == 2).then_some(())
    });
    assert_eq!(
        s.logind.acted(),
        [("Reboot".to_owned(), false), ("PowerOff".to_owned(), false)]
    );
}

/// The screen refreshed while a name is typed, as when logind answers something: what is typed
/// stays, and the next letter goes after it.
#[test]
fn a_name_being_typed_survives_the_screen_being_refreshed() {
    let mut s = Session::start("digitando", "yes", None, true);
    let entry = s.entry("Usuário");
    s.type_into(&entry, "an");
    s.logind.script.lock().unwrap().refused = Some("recusado pelo teste");
    let restart = s.wait("Reiniciar free", |screen| {
        screen
            .find("button", "Reiniciar")
            .filter(|b| b.sensitive)
            .cloned()
    });
    s.seen.click(&restart);
    s.says("recusado pelo teste");
    s.type_text("a");
    let Session {
        koema_comp,
        login,
        seen,
        ..
    } = &mut s;
    let mut turns = 0;
    koema_comp.run_until(login, "the letter in", |_| {
        turns += 1;
        (turns > 200).then_some(())
    });
    assert_eq!(seen.text(&entry), "ana");
}

/// Tab and Shift+Tab go through every control of the screen, in order, and round.
#[test]
fn tab_goes_through_every_control_and_round() {
    let mut s = Session::start("tab", "yes", None, true);
    s.entry("Usuário");
    s.wait("both power buttons free", |screen| {
        screen.find("button", "Reiniciar").filter(|b| b.sensitive)?;
        screen
            .find("button", "Desligar")
            .filter(|b| b.sensitive)
            .map(|_| ())
    });
    walk(
        &mut s,
        "Usuário",
        &[
            (false, "Entrar"),
            (false, "Reiniciar"),
            (false, "Desligar"),
            (false, "Usuário"),
            (true, "Desligar"),
            (true, "Reiniciar"),
            (true, "Entrar"),
            (true, "Usuário"),
        ],
    );
}

/// The same while the password is asked: the field of the answer and Cancelar in the round.
#[test]
fn tab_goes_round_while_the_password_is_asked() {
    let mut s = Session::start("tab-senha", "yes", None, true);
    s.log_in_as("ana", "Senha:");
    s.wait("both power buttons free", |screen| {
        screen.find("button", "Reiniciar").filter(|b| b.sensitive)?;
        screen
            .find("button", "Desligar")
            .filter(|b| b.sensitive)
            .map(|_| ())
    });
    walk(
        &mut s,
        "Senha:",
        &[
            (false, "Cancelar"),
            (false, "Entrar"),
            (false, "Reiniciar"),
            (false, "Desligar"),
            (false, "Senha:"),
            (true, "Desligar"),
        ],
    );
}

/// Tab, or Shift+Tab when `back`, from the control named `from`: each time to the one named.
fn walk(s: &mut Session, from: &str, steps: &[(bool, &str)]) {
    let has = |screen: &Screen| {
        (screen.nodes().iter())
            .find(|n| n.focused)
            .map(|n| n.name.clone())
    };
    let mut was = from.to_owned();
    for &(back, next) in steps {
        if back {
            s.back_tab();
        } else {
            s.key(15);
        }
        was = s.wait(&format!("the keyboard from {was} to {next}"), |screen| {
            has(screen).filter(|now| now == next)
        });
    }
}

/// Waits for both power buttons to be free, as they are on a machine that may be turned off.
fn power_is_free(s: &mut Session) {
    s.wait("both power buttons free", |screen| {
        screen.find("button", "Reiniciar").filter(|b| b.sensitive)?;
        screen
            .find("button", "Desligar")
            .filter(|b| b.sensitive)
            .map(|_| ())
    });
}

/// Keys pressed while greetd takes its time go to no button: Enter twice with a wrong password
/// restarts nothing, and the field of the password has the keyboard again after the refusal.
#[test]
fn keys_pressed_while_the_password_is_checked_press_no_button() {
    let mut s = Session::start("dois-enter", "yes", None, true);
    power_is_free(&mut s);
    // the name too: greetd is asked after it, and the Enter may be pressed twice there
    let user = s.entry("Usuário");
    s.type_into(&user, "ana");
    s.greetd.state.lock().unwrap().takes = Duration::from_millis(1500);
    s.key(ENTER);
    s.key(ENTER);
    s.key(SPACE);
    let entry = s.entry("Senha:");
    s.type_into(&entry, "errada1");
    s.key(ENTER);
    s.key(ENTER);
    s.key(SPACE);
    s.key(ENTER);
    assert_eq!(s.logind.acted(), [], "nobody asked for it");
    let focused = |screen: &Screen| {
        (screen.nodes().iter())
            .find(|n| n.focused)
            .map(|n| n.name.clone())
    };
    assert_eq!(
        focused(&s.window()),
        None,
        "nothing has the keyboard while it is checked"
    );
    s.says("Senha incorreta.");
    let entry = s.entry("Senha:");
    assert_eq!(s.logind.acted(), [], "nor after the refusal");
    assert_eq!(s.greetd.answers(), [Some("errada1".to_owned())], "one attempt");
    // and the field works
    s.greetd.state.lock().unwrap().takes = Duration::ZERO;
    s.type_into(&entry, "certa123");
    s.key(ENTER);
    s.greetd("start_session", |greetd| greetd.started());
}

/// A refusal is said to the screen reader, once for each wrong password, and the password never is.
#[test]
fn a_refusal_is_said_to_the_screen_reader_once() {
    let mut s = Session::start("recusa-falada", "yes", None, true);
    let heard = s.seen.announcements();
    let mut entry = s.log_in_as("ana", "Senha:");
    // the same sentence stays on the screen: the second refusal is said all the same
    for wrong in ["errada1", "errada2"] {
        s.type_into(&entry, wrong);
        s.key(ENTER);
        let mut said = Vec::new();
        s.wait("the refusal said", |_| {
            said.extend(heard.take());
            (!said.is_empty()).then_some(())
        });
        // and nothing more after it
        let until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < until {
            s.koema_comp.turn(&mut s.login);
            thread::sleep(Duration::from_millis(5));
        }
        said.extend(heard.take());
        assert_eq!(said, ["Senha incorreta."]);
        entry = s.entry("Senha:");
    }
}

/// What PAM says of a locked account is why the password was refused: it is said with the refusal.
#[test]
fn a_locked_account_is_said_to_the_screen_reader_with_the_refusal() {
    let mut s = Session::start("trancada-falada", "yes", None, true);
    let heard = s.seen.announcements();
    let entry = s.log_in_as("trancado", "Senha:");
    s.type_into(&entry, "qualquer1");
    s.key(ENTER);
    let said = s.wait("the refusal said", |_| heard.take().pop());
    assert_eq!(
        said,
        "A conta está travada por 3 tentativas de senha erradas.\nFaltam 15 minutos para destravar.\nSenha incorreta."
    );
}

/// Enter held down is one attempt, however many times it repeats: an empty password is no answer,
/// and three of them would lock the account.
#[test]
fn an_enter_held_down_sends_no_empty_password() {
    let mut s = Session::start("enter-segurado", "yes", None, true);
    let user = s.entry("Usuário");
    s.type_into(&user, "ana");
    s.greetd.state.lock().unwrap().takes = Duration::from_millis(200);
    let long = Duration::from_secs(4);
    s.hold(ENTER, long);
    let entry = s.entry("Senha:");
    assert_eq!(s.greetd.answers(), [], "held on the name");
    s.type_into(&entry, "errada1");
    s.hold(ENTER, long);
    s.says("Senha incorreta.");
    let entry = s.entry("Senha:");
    // and pressed once more, late
    s.key(ENTER);
    assert_eq!(s.greetd.answers(), [Some("errada1".to_owned())], "one attempt");
    assert_eq!(
        s.greetd.asked(),
        [
            "create_session ana",
            "post_auth_message_response",
            "cancel_session",
            "create_session ana"
        ]
    );
    // the keys of this test do repeat: a letter held is many
    s.hold(30, Duration::from_secs(2));
    assert_eq!(s.greetd.answers().len(), 1, "nor two seconds after the late one");
    let Session {
        koema_comp,
        login,
        seen,
        ..
    } = &mut s;
    koema_comp.run_until(login, "the letter repeated", |_| {
        (seen.text(&entry).chars().count() > 1).then_some(())
    });
}

/// «Entrar» with nothing typed sends nothing and gives the keyboard back to the field.
#[test]
fn entrar_with_the_field_empty_goes_back_to_the_field() {
    let mut s = Session::start("entrar-vazio", "yes", None, true);
    s.log_in_as("ana", "Senha:");
    walk(&mut s, "Senha:", &[(false, "Cancelar"), (false, "Entrar")]);
    s.key(ENTER);
    let entry = s.entry("Senha:");
    s.type_into(&entry, "certa123");
    s.key(ENTER);
    s.greetd("start_session", |greetd| greetd.started());
    assert_eq!(s.greetd.answers(), [Some("certa123".to_owned())]);
}

/// Nor with no name.
#[test]
fn entrar_with_no_name_goes_back_to_the_field() {
    let mut s = Session::start("entrar-sem-nome", "yes", None, true);
    s.entry("Usuário");
    walk(&mut s, "Usuário", &[(false, "Entrar")]);
    s.key(ENTER);
    let user = s.entry("Usuário");
    s.type_into(&user, "maria");
    s.key(ENTER);
    s.greetd("start_session", |greetd| greetd.started());
}

/// An account without a password needs no empty answer: PAM asks it nothing.
#[test]
fn an_account_without_a_password_goes_in_with_its_name() {
    let mut s = Session::start("sem-senha", "yes", None, true);
    let user = s.entry("Usuário");
    s.type_into(&user, "maria");
    s.key(ENTER);
    s.greetd("start_session", |greetd| greetd.started());
    assert_eq!(s.greetd.answers(), []);
    s.ends_well();
}

/// The computer is restarted and turned off with the keyboard alone: Tab to the button and Enter,
/// before the name, with the password asked and while it is checked.
#[test]
fn the_power_buttons_are_pressed_with_tab_and_enter() {
    let mut s = Session::start("energia-teclado", "yes", None, true);
    power_is_free(&mut s);
    s.entry("Usuário");
    walk(&mut s, "Usuário", &[(false, "Entrar"), (false, "Reiniciar")]);
    s.key(ENTER);
    walk(&mut s, "Reiniciar", &[(false, "Desligar"), (false, "Usuário")]);
    s.log_in_as("ana", "Senha:");
    walk(
        &mut s,
        "Senha:",
        &[
            (false, "Cancelar"),
            (false, "Entrar"),
            (false, "Reiniciar"),
            (false, "Desligar"),
        ],
    );
    s.key(ENTER);
    walk(&mut s, "Desligar", &[(false, "Senha:")]);
    s.greetd.state.lock().unwrap().takes = Duration::from_secs(5);
    s.type_text("errada1");
    s.key(ENTER);
    walk(&mut s, "nothing", &[(false, "Reiniciar")]);
    s.key(ENTER);
    let Session {
        koema_comp,
        login,
        logind,
        ..
    } = &mut s;
    koema_comp.run_until(login, "logind asked", |_| {
        (logind.acted().len() == 3).then_some(())
    });
    let asked: Vec<_> = s.logind.acted().into_iter().map(|(what, _)| what).collect();
    assert_eq!(asked, ["Reboot", "PowerOff", "Reboot"]);
}

/// The keyboard on a power button stays there through a refresh of the screen.
#[test]
fn the_keyboard_on_a_power_button_survives_the_screen_being_refreshed() {
    let mut s = Session::start("desligar", "yes", None, true);
    s.entry("Usuário");
    let restart = s.wait("Reiniciar free", |screen| {
        screen
            .find("button", "Reiniciar")
            .filter(|b| b.sensitive)
            .cloned()
    });
    // the chain goes round: back from the field is the last of the screen
    s.back_tab();
    let on_off = |screen: &Screen| {
        screen
            .find("button", "Desligar")
            .filter(|b| b.focused)
            .map(|_| ())
    };
    s.wait("the keyboard on Desligar", on_off);
    s.logind.script.lock().unwrap().refused = Some("recusado pelo teste");
    s.seen.click(&restart);
    s.says("recusado pelo teste");
    s.wait("the keyboard still on Desligar", on_off);
}

#[test]
fn what_logind_says_is_not_free_is_dimmed() {
    let mut s = Session::start("energia-negada", "challenge", None, true);
    s.wait("Reiniciar free and Desligar dimmed", |screen| {
        let restart = screen.find("button", "Reiniciar")?.sensitive;
        let off = screen.find("button", "Desligar")?.sensitive;
        (restart && !off).then_some(())
    });
}

#[test]
fn a_broken_system_tema_leaves_koema_escuro_and_the_screen_works() {
    let mut s = Session::start("tema", "yes", Some("theme = \"nao-existe.css\"\n"), true);
    s.log_in_as("ana", "Senha:");
    let log = s.login.log();
    assert!(log.contains("seguindo com o Koema Escuro"), "{log}");
    assert!(log.contains("nao-existe.css"), "{log}");
}

#[test]
fn without_a_greetd_the_screen_says_so_and_asks_nothing() {
    let mut s = Session::start("sem-greetd", "yes", None, false);
    s.wait("the failure said", |screen| {
        screen
            .nodes()
            .iter()
            .any(|node| node.name.starts_with("Não foi possível falar com o greetd"))
            .then_some(())
    });
    assert!(
        s.window()
            .find("button", "Entrar")
            .is_some_and(|button| !button.sensitive)
    );
}

/// The Plumagem is behind the card, at the corner no card covers, and not in high contrast.
#[test]
fn the_plumagem_is_behind_the_card_but_not_in_high_contrast() {
    for (name, look, plain) in [
        ("fundo", "theme = \"Koema Escuro\"\n", false),
        (
            "fundo-contraste",
            "theme = \"Koema Escuro\"\nhigh_contrast = true\n",
            true,
        ),
    ] {
        let mut s = Session::start(name, "yes", Some(look), true);
        s.entry("Usuário");
        let output = s.koema_comp.outputs[0].clone();
        let mut screen = camera::Screen::new(&output);
        let width = output.current_mode().unwrap().size.w as usize;
        let deadline = Instant::now() + if plain { Duration::from_secs(2) } else { TIMEOUT };
        // one line of the monitor, high above the card: one colour without the picture
        let colours = loop {
            s.koema_comp.turn(&mut s.login);
            let pixels = screen.frame(&mut s.koema_comp.state, true);
            let line: std::collections::HashSet<_> =
                pixels[20 * width * 4..21 * width * 4].chunks(4).collect();
            if line.len() > 8 || Instant::now() > deadline {
                break line.len();
            }
        };
        assert_eq!(
            colours <= 1,
            plain,
            "{name}: {colours} colours\n{}",
            s.login.log()
        );
    }
}

/// The screen in both Temas, with a question. Run with the folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_login_screen() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    for (name, look) in [
        ("escuro", "theme = \"Koema Escuro\"\n"),
        ("claro", "theme = \"Koema Claro\"\n"),
        ("contraste", "theme = \"Koema Escuro\"\nhigh_contrast = true\n"),
    ] {
        let mut s = Session::start(&format!("fotos-{name}"), "yes", Some(look), true);
        s.log_in_as("ana", "Senha:");
        let until = Instant::now() + Duration::from_secs(3);
        while Instant::now() < until {
            s.koema_comp.turn(&mut s.login);
            thread::sleep(Duration::from_millis(5));
        }
        let output = s.koema_comp.outputs[0].clone();
        camera.take(&mut s.koema_comp.state, &output, &format!("entrar-{name}"));
    }
}

//! The password window for the keyring and gpg: a program of the test asks through libgcr's own
//! client (`GcrSystemPrompt`, what the keyring and `pinentry` use), on the test's own session bus.

use std::{
    ffi::{c_char, c_int},
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

use glib::{gobject_ffi::GObject, prelude::*, translate::*};

use super::*;
#[path = "../die_with_parent/mod.rs"]
mod die_with_parent;
use die_with_parent::SpawnTied as _;
#[path = "insist.rs"]
mod insist;

const PROMPTER: &str = "org.gnome.keyring.SystemPrompter";
const UNLOCK: &str = "Desbloquear chaveiro";
const WHY: &str = "Um programa quer acesso ao chaveiro «Login», mas ele está bloqueado";
// the buttons of an asker that names none are libgcr's own, in the asker's language
const NOT_ADMIN: &str = "Pedido feito por um programa. Não é o pedido de administrador do KoemaOS.";
const DIFFERENT: &str = "As duas digitações da senha nova não são iguais.";

#[link(name = "gcr-4")]
unsafe extern "C" {
    fn gcr_system_prompt_open(
        seconds: c_int,
        cancel: *mut GObject,
        error: *mut *mut glib::ffi::GError,
    ) -> *mut GObject;
    fn gcr_prompt_password(
        prompt: *mut GObject,
        cancel: *mut GObject,
        error: *mut *mut glib::ffi::GError,
    ) -> *const c_char;
    fn gcr_prompt_confirm(
        prompt: *mut GObject,
        cancel: *mut GObject,
        error: *mut *mut glib::ffi::GError,
    ) -> c_int;
    fn gcr_secret_exchange_new(protocol: *const c_char) -> *mut GObject;
    fn gcr_secret_exchange_receive(exchange: *mut GObject, theirs: *const c_char) -> c_int;
    fn gcr_secret_exchange_send(exchange: *mut GObject, secret: *const c_char, length: isize) -> *mut c_char;
    fn gcr_system_prompt_close(
        prompt: *mut GObject,
        cancel: *mut GObject,
        error: *mut *mut glib::ffi::GError,
    ) -> c_int;
}

/// Not a test: the program that asks, which [`Asker`] runs in a process of its own. It does what
/// each line of its input says and tells what came of it.
#[test]
#[ignore]
fn as_a_program_that_asks() {
    if std::env::var_os("KOEMA_TEST_ASKS").is_none() {
        return;
    }
    // held, as the keyring holds its own: with the prompt closed libgcr lets it go, and the next prompt
    // could come from a new connection
    let _bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).unwrap();
    let none = std::ptr::null_mut;
    let open = || -> Option<glib::Object> {
        let mut error = std::ptr::null_mut();
        // SAFETY: libgcr's documented call; the prompt or the error is ours
        let (prompt, error): (Option<glib::Object>, Option<glib::Error>) = unsafe {
            let prompt = gcr_system_prompt_open(-1, none(), &mut error);
            (from_glib_full(prompt), from_glib_full(error))
        };
        match error {
            Some(error) => println!("said: refused: {error}"),
            None => println!("said: open"),
        }
        prompt
    };
    let mut prompt = open().unwrap();
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let (word, rest) = line.split_once(' ').unwrap_or((&line, ""));
        let raw: *mut GObject = prompt.to_glib_none().0;
        match word {
            "password" => {
                // SAFETY: as above; the text is the prompt's, read at once
                let answer: Option<String> =
                    unsafe { from_glib_none(gcr_prompt_password(raw, none(), none().cast())) };
                let strength = prompt.property::<i32>("password-strength");
                let ticked = prompt.property::<bool>("choice-chosen");
                println!("said: {answer:?} {strength} {ticked}");
            }
            // SAFETY: as above
            "confirm" => println!("said: {}", unsafe {
                gcr_prompt_confirm(raw, none(), none().cast())
            }),
            "close" => {
                // SAFETY: as above
                unsafe { gcr_system_prompt_close(raw, none(), none().cast()) };
                println!("said: closed");
            }
            "open" => prompt = open().unwrap_or(prompt),
            "password-new" | "choice-chosen" => prompt.set_property(word, rest == "true"),
            _ => prompt.set_property(word, rest),
        }
    }
}

/// A program that asks for a password.
struct Asker {
    program: Child,
    input: ChildStdin,
    said: mpsc::Receiver<String>,
}

impl Asker {
    fn new(bus: &Bus) -> Self {
        let mut program = Command::new(std::env::current_exe().unwrap())
            .args([
                "password_window::keyring::as_a_program_that_asks",
                "--exact",
                "--ignored",
                "--nocapture",
            ])
            .env("DBUS_SESSION_BUS_ADDRESS", &bus.address)
            .env("KOEMA_TEST_ASKS", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn_tied()
            .unwrap();
        let output = BufReader::new(program.stdout.take().unwrap());
        let (tell, said) = mpsc::channel();
        std::thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                // the harness of tests writes the test's name with no end of line
                if let Some((_, said)) = line.split_once("said: ") {
                    let _ = tell.send(said.to_owned());
                }
            }
        });
        Self {
            input: program.stdin.take().unwrap(),
            program,
            said,
        }
    }

    fn does(&mut self, lines: &[&str]) {
        for line in lines {
            writeln!(self.input, "{line}").unwrap();
        }
    }

    /// Ends the program at once, as if it had crashed.
    fn kill(&mut self) {
        let _ = self.program.kill();
        let _ = self.program.wait();
    }
}

impl Drop for Asker {
    fn drop(&mut self) {
        self.kill();
    }
}

/// A program that speaks the prompter's protocol by itself, with the requests `/p0`, `/p1`... over
/// one connection.
struct Prompts {
    connection: gio::DBusConnection,
    /// Each thing it was told and not looked at yet: the request, the method, and the half of a key.
    told: Arc<Mutex<Vec<(String, String, String)>>>,
    exchange: glib::Object,
    quit: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Prompts {
    fn new(bus: &Bus) -> Self {
        const XML: &str = r#"<node><interface name="org.gnome.keyring.internal.Prompter.Callback">
          <method name="PromptReady">
            <arg type="s" direction="in"/><arg type="a{sv}" direction="in"/><arg type="s" direction="in"/>
          </method>
          <method name="PromptDone"/>
        </interface></node>"#;
        let connection = bus.connect();
        let (told, quit) = (Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicBool::new(false)));
        let (hears, stop, on) = (told.clone(), quit.clone(), connection.clone());
        let (ready, is_ready) = mpsc::channel();
        // the callbacks run on the thread that made them
        let thread = std::thread::spawn(move || {
            let context = glib::MainContext::new();
            context
                .with_thread_default(|| {
                    let info = gio::DBusNodeInfo::for_xml(XML).unwrap();
                    for number in 0..4 {
                        let hears = hears.clone();
                        on.register_object(&format!("/p{number}"), &info.interfaces()[0])
                            .method_call(move |_, _, path, _, method, args, invocation| {
                                let half = match args.n_children() {
                                    3 => args.child_value(2).get::<String>().unwrap(),
                                    _ => String::new(),
                                };
                                let told = (path.to_owned(), method.to_owned(), half);
                                hears.lock().unwrap().push(told);
                                invocation.return_value(None);
                            })
                            .build()
                            .unwrap();
                    }
                    ready.send(()).unwrap();
                    while !stop.load(Ordering::SeqCst) {
                        while context.iteration(false) {}
                        std::thread::sleep(Duration::from_millis(5));
                    }
                })
                .unwrap();
        });
        is_ready.recv().unwrap();
        Self {
            connection,
            told,
            // SAFETY: no protocol means libgcr's own; the reference returned is ours
            exchange: unsafe { from_glib_full(gcr_secret_exchange_new(std::ptr::null())) },
            quit,
            thread: Some(thread),
        }
    }

    fn call_with(&self, method: &str, args: glib::Variant) -> Result<(), glib::Error> {
        self.connection
            .call_sync(
                Some(PROMPTER),
                "/org/gnome/keyring/Prompter",
                "org.gnome.keyring.internal.Prompter",
                method,
                Some(&args),
                None,
                gio::DBusCallFlags::NONE,
                5000,
                gio::Cancellable::NONE,
            )
            .map(drop)
    }

    fn call(&self, method: &str, path: &str) -> Result<(), glib::Error> {
        let path = glib::variant::ObjectPath::try_from(path).unwrap();
        self.call_with(method, (path,).to_variant())
    }

    /// Once told that `path` has its turn or its answer, asks `kind` for it with the usual title.
    fn asks(&self, s: &mut Session, path: &str, kind: &str) {
        let theirs = s
            .koema_comp
            .run_until(&mut s.shell, "the prompter's half of the key", |_, _| {
                let mut told = self.told.lock().unwrap();
                let at = told
                    .iter()
                    .position(|(of, method, _)| of == path && method == "PromptReady")?;
                Some(told.remove(at).2)
            });
        let raw: *mut GObject = self.exchange.to_glib_none().0;
        // SAFETY: a live exchange and NUL-ended texts; the text returned is ours
        let ours: String = unsafe {
            assert_ne!(gcr_secret_exchange_receive(raw, theirs.to_glib_none().0), 0);
            from_glib_full(gcr_secret_exchange_send(raw, std::ptr::null(), 0))
        };
        let said = std::collections::HashMap::from([("title".to_owned(), UNLOCK.to_variant())]);
        let path = glib::variant::ObjectPath::try_from(path).unwrap();
        self.call_with("PerformPrompt", (path, kind, said, ours).to_variant())
            .unwrap();
    }
}

impl Drop for Prompts {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::SeqCst);
        let _ = self.thread.take().unwrap().join();
    }
}

impl Session {
    /// The shell with a session bus, where it is the prompter already.
    fn with_a_keyring(name: &str) -> (Self, Bus) {
        Self::with_a_keyring_in(runtime_dir(name), name, "segredo")
    }

    fn with_a_keyring_in(runtime_dir: std::path::PathBuf, name: &str, password: &str) -> (Self, Bus) {
        let bus = Bus::session(&runtime_dir);
        let mut s = Self::start_in(runtime_dir, name, password, false);
        let connection = bus.connect();
        s.koema_comp
            .run_until(&mut s.shell, "the prompter's name taken", |_, _| {
                owned(&connection, PROMPTER).then_some(())
            });
        (s, bus)
    }

    fn asker(&mut self, bus: &Bus) -> Asker {
        let mut asker = Asker::new(bus);
        // open only at its turn
        asker.does(&[&format!("title {UNLOCK}"), &format!("message {WHY}")]);
        asker
    }

    fn told(&mut self, what: &str, asker: &Asker) -> String {
        let Self {
            koema_comp, shell, ..
        } = self;
        koema_comp.run_until(shell, what, |_, _| asker.said.try_recv().ok())
    }

    /// Where `node` of the card is on the monitor: [`Seen::extents`] leaves the card's padding out.
    fn on_the_monitor(&self, node: &Node) -> (i32, i32, i32, i32) {
        let (x, y, width, height) = self.seen.extents(node);
        (x + 24, y + 28, width, height)
    }

    /// Runs Koema Comp until `done` holds of the window `title`.
    fn wait_in<T>(
        &mut self,
        title: &str,
        what: &str,
        mut done: impl FnMut(&Screen, &Seen) -> Option<T>,
    ) -> T {
        let Self {
            koema_comp,
            shell,
            seen,
            ..
        } = self;
        koema_comp.run_until(shell, what, |_, _| done(&seen.screen().window(title), seen))
    }

    /// Waits for the entry named `name` of the window `title` to have the keyboard.
    fn typing_in(&mut self, title: &str, name: &str) -> Node {
        self.wait_in(title, &format!("{name}, with the keyboard"), |window, _| {
            (window.nodes().iter())
                .find(|node| node.name == name && node.role != "label" && node.focused && node.sensitive)
                .cloned()
        })
    }
}

fn owned(connection: &gio::DBusConnection, name: &str) -> bool {
    let reply = connection.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "NameHasOwner",
        Some(&(name,).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        1000,
        gio::Cancellable::NONE,
    );
    reply.is_ok_and(|reply| reply.child_value(0).get() == Some(true))
}

#[test]
fn the_keyring_asks_in_a_window_that_is_not_the_administrators() {
    let (mut s, bus) = Session::with_a_keyring("chaveiro");
    let mut under = TestWindow::open(&mut s.koema_comp, &mut s.shell, "sob", "Sob a senha");
    let mut asker = s.asker(&bus);
    assert_eq!(s.told("its turn", &asker), "open");
    s.koema_comp.idle(&mut s.shell);
    assert!(!s.open(), "nothing asked yet");
    asker.does(&[
        "continue-label _Desbloquear",
        "choice-label _Desbloquear ao entrar",
        "password",
    ]);
    let entry = s.typing_in(UNLOCK, "Senha");
    let screen = s.seen.screen();
    let window = screen.window(UNLOCK);
    assert!(window.says(WHY) && !window.says(TITLE), "{}", window.dump());
    assert!(
        window
            .find("button", "Desbloquear")
            .is_some_and(|button| button.sensitive),
        "{}",
        window.dump()
    );
    assert!(window.find("button", "Autenticar").is_none());
    s.koema_comp.type_text("errada");
    s.wait_in(UNLOCK, "six letters, hidden", |_, seen| {
        (seen.text(&entry).chars().count() == 6).then_some(())
    });
    s.never_said("errada");
    // the box, by the keyboard; then past Cancelar to the button
    s.koema_comp.type_key(KEY_TAB);
    s.koema_comp.type_key(KEY_SPACE);
    s.wait_in(UNLOCK, "the box ticked", |window, _| {
        (window.find("checkbox", "Desbloquear ao entrar"))
            .filter(|tick| tick.chosen)
            .map(|_| ())
    });
    for key in [KEY_TAB, KEY_TAB, KEY_ENTER] {
        s.koema_comp.type_key(key);
    }
    assert_eq!(s.told("the answer", &asker), "Some(\"errada\") 0 true");
    // asked again in the same window, which has kept the keyboard
    assert!(s.open());
    asker.does(&["warning A senha não serve", "password"]);
    s.wait_in(UNLOCK, "the warning", |window, _| {
        window.says("A senha não serve").then_some(())
    });
    let entry = s.typing_in(UNLOCK, "Senha");
    assert_eq!(s.seen.text(&entry), "");
    s.koema_comp.type_text("certa");
    s.koema_comp.type_key(KEY_ENTER);
    assert_eq!(s.told("the second answer", &asker), "Some(\"certa\") 0 true");
    // it is content and ends: the window goes, and says of no cancelling
    asker.does(&["close"]);
    s.wait_open("the window gone", false);
    s.never_said("certa");
    assert!(under.sync(&mut s.koema_comp, &mut s.shell).keys.is_empty());
}

/// A second Enter after the password, while the program that asked looks at it, does not say no to its
/// next question.
#[test]
fn enter_twice_after_the_password_leaves_the_keyrings_window_open() {
    let (mut s, bus) = Session::with_a_keyring("chaveiro-dois-enter");
    let mut asker = s.asker(&bus);
    assert_eq!(s.told("its turn", &asker), "open");
    asker.does(&["choice-label _Desbloquear ao entrar", "password"]);
    s.typing_in(UNLOCK, "Senha");
    s.koema_comp.type_text("errada");
    s.hurried(&[KEY_ENTER, KEY_ENTER, KEY_SPACE]);
    let window = s.seen.screen().window(UNLOCK);
    let on_a_button = window.nodes().iter().any(|n| n.focused && n.role == "button");
    assert!(!on_a_button, "{}", window.dump());
    assert_eq!(s.told("the answer", &asker), "Some(\"errada\") 0 false");
    asker.does(&["warning A senha não serve", "password"]);
    s.wait_in(UNLOCK, "the warning", |window, _| {
        window.says("A senha não serve").then_some(())
    });
    s.typing_in(UNLOCK, "Senha");
    s.koema_comp.type_text("certa");
    s.koema_comp.type_key(KEY_ENTER);
    assert_eq!(s.told("the second answer", &asker), "Some(\"certa\") 0 false");
}

/// Tab from the last button and Shift+Tab from the field go round: the keyboard is never nowhere.
#[test]
fn tab_and_shift_tab_go_round_the_password_window() {
    let (mut s, bus) = Session::with_a_keyring("chaveiro-volta");
    let mut asker = s.asker(&bus);
    assert_eq!(s.told("its turn", &asker), "open");
    asker.does(&[
        "continue-label _Desbloquear",
        "cancel-label _Cancelar",
        "choice-label _Desbloquear ao entrar",
        "password",
    ]);
    s.typing_in(UNLOCK, "Senha");
    let on = |s: &mut Session, name: &str| {
        s.wait_in(UNLOCK, &format!("the keyboard on {name}"), |window, _| {
            (window.nodes().iter())
                .any(|node| node.focused && node.role != "label" && node.name == name)
                .then_some(())
        });
    };
    let back_tab = |s: &mut Session| {
        // Shift held, in evdev codes: 42
        for (code, state) in [
            (42, KeyState::Pressed),
            (KEY_TAB, KeyState::Pressed),
            (KEY_TAB, KeyState::Released),
            (42, KeyState::Released),
        ] {
            let time = s.koema_comp.time();
            s.koema_comp.state.key(Keycode::new(code + 8), state, time);
        }
    };
    for name in ["Desbloquear ao entrar", "Cancelar", "Desbloquear", "Senha"] {
        s.koema_comp.type_key(KEY_TAB);
        on(&mut s, name);
    }
    back_tab(&mut s);
    on(&mut s, "Desbloquear");
    s.koema_comp.type_key(KEY_TAB);
    let entry = s.typing_in(UNLOCK, "Senha");
    s.koema_comp.type_text("c");
    s.wait_in(UNLOCK, "the letter in the field", |_, seen| {
        (seen.text(&entry).chars().count() == 1).then_some(())
    });
}

/// The administrator's window says each wrong password once, though the line stays from one try to the
/// next.
#[test]
fn a_wrong_administrators_password_is_said_to_the_screen_reader_once_a_try() {
    let (mut s, bus) = Session::with_a_keyring("administrador-dito");
    let (heard, stop, orca) = fake_orca(bus.address.clone());
    let probe = bus.connect();
    s.koema_comp.run_until(&mut s.shell, "Orca answering", |_, _| {
        owned(&probe, ORCA_SERVICE).then_some(())
    });
    let reply = s.polkitd.begin_action("org.example.um", "um", "Um pedido", "", &[own_uid()]);
    for wrong in ["errada", "outra"] {
        s.until_the_entry_has_the_keyboard();
        assert_eq!(heard.lock().unwrap().drain(..).count(), 0, "nothing went wrong yet");
        s.koema_comp.type_text(wrong);
        s.koema_comp.type_key(KEY_ENTER);
        s.koema_comp.run_until(&mut s.shell, "the wrong password said", |_, _| {
            let mut heard = heard.lock().unwrap();
            (!heard.is_empty()).then(|| assert_eq!(heard.drain(..).collect::<Vec<_>>(), [WRONG]))
        });
    }
    s.until_the_entry_has_the_keyboard();
    s.koema_comp.type_text("segredo");
    s.koema_comp.type_key(KEY_ENTER);
    assert_eq!(s.answer_of("polkitd's answer", &reply), Ok(()));
    s.wait_open("the window gone", false);
    assert!(heard.lock().unwrap().is_empty(), "the right one is no error: {:?}", heard.lock().unwrap());
    stop.store(true, Ordering::Relaxed);
    orca.join().unwrap();
}

/// A try may ask twice: the second question says nothing of the try before, whose line is still there.
#[test]
fn a_second_question_in_a_try_does_not_say_the_old_error_again() {
    let (mut s, bus) = Session::with_a_keyring_in(runtime_dir("duas-perguntas"), "duas-perguntas", "segredo\ncodigo");
    let (heard, stop, orca) = fake_orca(bus.address.clone());
    let probe = bus.connect();
    s.koema_comp.run_until(&mut s.shell, "Orca answering", |_, _| {
        owned(&probe, ORCA_SERVICE).then_some(())
    });
    let reply = s.polkitd.begin_action("org.example.um", "um", "Um pedido", "", &[own_uid()]);
    for answer in ["errada", "segredo"] {
        s.until_the_entry_has_the_keyboard();
        s.koema_comp.type_text(answer);
        s.koema_comp.type_key(KEY_ENTER);
    }
    s.wait("the second question", |window, _| {
        let asks = |node: &&Node| node.name.starts_with("Code") && node.role != "label" && node.focused;
        window.nodes().iter().find(asks).map(|_| ())
    });
    s.koema_comp.type_text("codigo");
    s.koema_comp.type_key(KEY_ENTER);
    assert_eq!(s.answer_of("polkitd's answer", &reply), Ok(()));
    s.wait_open("the window gone", false);
    assert_eq!(*heard.lock().unwrap(), [WRONG]);
    stop.store(true, Ordering::Relaxed);
    orca.join().unwrap();
}

/// gpg sends no title, and its `pinentry` puts the process there: the window is called by what is asked.
#[test]
fn the_process_that_pinentry_puts_as_the_title_is_not_shown() {
    let (mut s, bus) = Session::with_a_keyring("gpg-sem-titulo");
    let mut asker = s.asker(&bus);
    s.told("its turn", &asker);
    for process in [
        "[38084]@maquina (gpg --batch --clearsign)",
        "[38084]@maquina",
        "[38084] <unknown host>",
    ] {
        asker.does(&[&format!("title {process}"), "password"]);
        // the window's name: what a screen reader says first
        s.typing_in(WHY, "Senha");
        assert!(!s.seen.screen().dump().contains("38084"), "{}", s.seen.screen().dump());
        s.koema_comp.type_key(1);
        s.told("a no", &asker);
        s.wait_open("the window gone", false);
    }
    asker.does(&["title [2] Carteira", "password"]);
    s.typing_in("[2] Carteira", "Senha");
}

/// The sentence of the keyring's ssh agent about a key, in English, with `inside` where the name goes.
fn locked_key(inside: &str) -> String {
    format!("An application wants access to the private key “{inside}”, but it is locked")
}

/// What the real agent puts where the key's name goes: `ssh-add`'s whole question, a space before it.
fn enter(path: &str) -> String {
    locked_key(&format!(" Enter passphrase for {path}: "))
}

fn bad(path: &str) -> String {
    locked_key(&format!(" Bad passphrase, try again for {path}: "))
}

/// What the keyring's ssh agent asks, always in English, is looked up in its own catalogue, with only
/// the path out of `ssh-add`'s question; in Spanish, two of the catalogue's sentences are wrong and have ours in their
/// place. The same texts of any other program stay.
///
/// The Portuguese and Spanish sentences here and in the next test are the system's catalogue of
/// `gcr-4`: an update of that package that rewords one turns them red with no change of ours.
#[test]
fn the_ssh_agents_texts_are_in_the_sessions_language_and_no_other_programs() {
    let english = ["Unlock private key", "Enter password to unlock the private key", "Unlock", "Cancel"];
    let portuguese = [
        "Desbloquear chave privada",
        "Digite a senha para desbloquear a chave privada",
        "Desbloquear",
        "Cancelar",
    ];
    let spanish = [
        "Desbloquear clave privada",
        "Introduzca la contraseña para desbloquear la clave privada",
        "Desbloquear",
        "Cancelar",
    ];
    // a path the user gives, with what stands for it in the sentence and the sentence's own end
    let key = "/home/maria/.ssh/a “%s: ”, but it is locked";
    let long = |before: &str, after: &str| format!("{before}{key}{after}");
    let more_english = [
        locked_key(key),
        "Automatically unlock this key whenever I’m logged in".to_owned(),
        "The unlock password was incorrect".to_owned(),
    ];
    let more_portuguese = [
        long("Um aplicativo deseja acessar a chave privada “", "”, mas ela está bloqueada"),
        "Desbloquear automaticamente esta chave quando eu iniciar a sessão".to_owned(),
        "A senha de desbloqueio estava incorreta".to_owned(),
    ];
    let more_spanish = [
        long("Una aplicación quiere acceder a la clave privada «", "», pero está bloqueada"),
        "Desbloquear esta clave automáticamente cuando haya iniciado sesión".to_owned(),
        "La contraseña de desbloqueo era incorrecta".to_owned(),
    ];
    let mut wrong = Vec::new();
    // Swahili: a language gcr has no catalogue in
    for (language, is_the_agent, shown, more) in [
        ("pt_BR", true, portuguese, &more_portuguese),
        ("es", true, spanish, &more_spanish),
        ("en", true, english, &more_english),
        ("sw", true, english, &more_english),
        ("es", false, english, &more_english),
    ] {
        let name = format!("ssh-{language}-{is_the_agent}");
        let dir = runtime_dir(&name);
        std::fs::write(dir.join("language"), format!("{language}\n\n")).unwrap();
        if is_the_agent {
            std::fs::write(dir.join("asker-is-ssh-agent"), "").unwrap();
        }
        let (mut s, bus) = Session::with_a_keyring_in(dir, &name, "segredo");
        let mut asker = Asker::new(&bus);
        let [title, message, yes, no] = english;
        let [_, choice, warning] = &more_english;
        let long = enter(key);
        asker.does(&[
            &format!("title {title}"),
            &format!("message {message}"),
            &format!("description {long}"),
            &format!("choice-label {choice}"),
            &format!("warning {warning}"),
            &format!("continue-label {yes}"),
            &format!("cancel-label {no}"),
            "password",
        ]);
        let [title, message, yes, no] = shown;
        s.wait_in(title, &format!("{name}: the window"), |window, _| window.says(message).then_some(()));
        let window = s.seen.screen().window(title);
        for button in [yes, no] {
            assert!(window.find("button", button).is_some(), "{name}: {button}: {}", window.dump());
        }
        let [long, choice, warning] = more;
        let long = if is_the_agent { long } else { &enter(key) };
        for text in [long, warning] {
            if !window.says(text) {
                wrong.push(format!("{name}: {text}"));
            }
        }
        if window.find("checkbox", choice).is_none() {
            wrong.push(format!("{name}: {choice}"));
        }
        if !wrong.is_empty() {
            println!("{}", window.dump());
        }
    }
    assert!(wrong.is_empty(), "not shown: {wrong:#?}");
}

/// The real agent sends no line of its own after a wrong passphrase: only `ssh-add`'s question
/// changes. The window has the line all the same, and it is said once a try; a path that reads like
/// that question, or another program's text, has none.
#[test]
fn a_wrong_passphrase_of_an_ssh_key_has_its_line_and_is_said_once_a_try() {
    const TITLE: &str = "Unlock private key";
    let key = "/home/maria/.ssh/id_ed25519";
    let tricky = "/home/maria/ Bad passphrase, try again for /x: ”, but it is locked";
    for (language, title, [before, after], wrong) in [
        (
            "pt_BR",
            "Desbloquear chave privada",
            ["Um aplicativo deseja acessar a chave privada “", "”, mas ela está bloqueada"],
            "A senha de desbloqueio estava incorreta",
        ),
        (
            "es",
            "Desbloquear clave privada",
            ["Una aplicación quiere acceder a la clave privada «", "», pero está bloqueada"],
            "La contraseña de desbloqueo era incorrecta",
        ),
        (
            "en",
            TITLE,
            ["An application wants access to the private key “", "”, but it is locked"],
            "The unlock password was incorrect",
        ),
    ] {
        let name = format!("ssh-errada-{language}");
        let dir = runtime_dir(&name);
        std::fs::write(dir.join("language"), format!("{language}\n\n")).unwrap();
        std::fs::write(dir.join("asker-is-ssh-agent"), "").unwrap();
        let (mut s, bus) = Session::with_a_keyring_in(dir, &name, "segredo");
        let (heard, stop, orca) = fake_orca(bus.address.clone());
        let probe = bus.connect();
        s.koema_comp.run_until(&mut s.shell, "Orca answering", |_, _| {
            owned(&probe, ORCA_SERVICE).then_some(())
        });
        let mut asker = Asker::new(&bus);
        s.told("its turn", &asker);
        asker.does(&[&format!("title {TITLE}"), &format!("description {}", enter(tricky)), "password"]);
        s.typing_in(title, "Senha");
        let window = s.seen.screen().window(title);
        assert!(window.says(&format!("{before}{tricky}{after}")), "{}", window.dump());
        assert!(!window.says(wrong), "{}", window.dump());
        for (typed, path) in [("errada", key), ("outra", key), ("terceira", tricky)] {
            s.koema_comp.type_text(typed);
            s.koema_comp.type_key(KEY_ENTER);
            s.told("the answer", &asker);
            assert!(heard.lock().unwrap().is_empty(), "nothing went wrong yet");
            asker.does(&[&format!("description {}", bad(path)), "password"]);
            s.koema_comp.run_until(&mut s.shell, "the wrong passphrase said", |_, _| {
                let mut heard = heard.lock().unwrap();
                (!heard.is_empty()).then(|| assert_eq!(heard.drain(..).collect::<Vec<_>>(), [wrong]))
            });
            s.typing_in(title, "Senha");
            let window = s.seen.screen().window(title);
            assert!(window.says(wrong), "{}", window.dump());
            assert!(window.says(&format!("{before}{path}{after}")), "{}", window.dump());
        }
        // a path longer than what is shown: cut, the line is there all the same
        let long = format!("/home/maria/{}", "a".repeat(900));
        s.koema_comp.type_text("longa");
        s.koema_comp.type_key(KEY_ENTER);
        s.told("the answer", &asker);
        asker.does(&[&format!("description {}", bad(&long)), "password"]);
        let shown: String = format!("{before}{long}{after}").chars().take(400).collect();
        s.wait_in(title, "the long path", |window, _| window.says(&format!("{shown}…")).then_some(()));
        s.typing_in(title, "Senha");
        assert!(s.seen.screen().window(title).says(wrong), "{}", s.seen.screen().dump());
        s.koema_comp.run_until(&mut s.shell, "the wrong passphrase said", |_, _| {
            let said = std::mem::take(&mut *heard.lock().unwrap());
            (!said.is_empty()).then(|| assert_eq!(said, [wrong]))
        });
        // another key's question: the line goes
        s.koema_comp.type_text("certa");
        s.koema_comp.type_key(KEY_ENTER);
        s.told("the answer", &asker);
        asker.does(&[&format!("description {}", enter(key)), "password"]);
        s.wait_in(title, "no line", |window, _| (!window.says(wrong)).then_some(()));
        assert!(heard.lock().unwrap().is_empty(), "nothing else was said");
        // a warning of the agent's own: shown and said in the session's language
        s.koema_comp.type_text("aviso");
        s.koema_comp.type_key(KEY_ENTER);
        s.told("the answer", &asker);
        asker.does(&["warning The unlock password was incorrect", "password"]);
        s.koema_comp.run_until(&mut s.shell, "the agent's warning said", |_, _| {
            let mut heard = heard.lock().unwrap();
            (!heard.is_empty()).then(|| assert_eq!(heard.drain(..).collect::<Vec<_>>(), [wrong]))
        });
        s.typing_in(title, "Senha");
        assert!(s.seen.screen().window(title).says(wrong), "{}", s.seen.screen().dump());
        stop.store(true, Ordering::Relaxed);
        orca.join().unwrap();
    }

    let (mut s, bus) = Session::with_a_keyring("ssh-errada-de-outro");
    let mut asker = s.asker(&bus);
    s.told("its turn", &asker);
    asker.does(&[&format!("title {TITLE}"), &format!("description {}", bad(key)), "password"]);
    s.typing_in(TITLE, "Senha");
    let window = s.seen.screen().window(TITLE);
    assert!(window.says(&bad(key)), "{}", window.dump());
    assert!(!window.says("A senha de desbloqueio estava incorreta"), "{}", window.dump());
}

/// PAM tells it line by line: no line is said again with the next one.
#[test]
fn a_locked_account_is_said_to_the_screen_reader_each_line_once() {
    let (mut s, bus) = Session::with_a_keyring_in(runtime_dir("travada-dita"), "travada-dita", "travar");
    let (heard, stop, orca) = fake_orca(bus.address.clone());
    let probe = bus.connect();
    s.koema_comp.run_until(&mut s.shell, "Orca answering", |_, _| {
        owned(&probe, ORCA_SERVICE).then_some(())
    });
    let _reply = s.polkitd.begin_action("org.example.um", "um", "Um pedido", "", &[own_uid()]);
    s.koema_comp.run_until(&mut s.shell, "both lines said", |_, _| {
        heard.lock().unwrap().iter().any(|said| said.contains("destravar")).then_some(())
    });
    assert_eq!(
        heard.lock().unwrap().join("\n"),
        "A conta foi travada depois de 3 tentativas de entrada erradas.\n(10 minutos para destravar)"
    );
    stop.store(true, Ordering::Relaxed);
    orca.join().unwrap();
}

/// The keyboard is on the entry, and a screen reader does not hear of a line that shows below it.
#[test]
fn a_wrong_password_is_said_to_the_screen_reader() {
    let (mut s, bus) = Session::with_a_keyring("chaveiro-dito");
    let (heard, stop, orca) = fake_orca(bus.address.clone());
    let probe = bus.connect();
    s.koema_comp.run_until(&mut s.shell, "Orca answering", |_, _| {
        owned(&probe, ORCA_SERVICE).then_some(())
    });
    let mut asker = s.asker(&bus);
    assert_eq!(s.told("its turn", &asker), "open");
    asker.does(&["password"]);
    s.typing_in(UNLOCK, "Senha");
    for wrong in ["errada", "outra"] {
        s.koema_comp.type_text(wrong);
        s.koema_comp.type_key(KEY_ENTER);
        s.told("the answer", &asker);
        assert!(heard.lock().unwrap().is_empty(), "nothing went wrong yet");
        asker.does(&["warning A senha não serve", "password"]);
        s.koema_comp.run_until(&mut s.shell, "the warning said", |_, _| {
            let mut heard = heard.lock().unwrap();
            (!heard.is_empty()).then(|| assert_eq!(heard.drain(..).collect::<Vec<_>>(), ["A senha não serve"]))
        });
        s.typing_in(UNLOCK, "Senha");
    }
    stop.store(true, Ordering::Relaxed);
    orca.join().unwrap();
}

/// Requests that come and go behind the window whose own is over: that another waits is said once.
#[test]
fn that_another_request_waits_is_said_once_in_each_window() {
    let (mut s, bus) = Session::with_a_keyring("chaveiro-uma-vez");
    let (heard, stop, orca) = fake_orca(bus.address.clone());
    let probe = bus.connect();
    s.koema_comp.run_until(&mut s.shell, "Orca answering", |_, _| {
        owned(&probe, ORCA_SERVICE).then_some(())
    });
    let prompts = Prompts::new(&bus);
    prompts.call("BeginPrompting", "/p0").unwrap();
    prompts.asks(&mut s, "/p0", "password");
    s.typing_in(UNLOCK, "Senha");
    prompts.call("StopPrompting", "/p0").unwrap();
    for _ in 0..3 {
        prompts.call("BeginPrompting", "/p1").unwrap();
        prompts.asks(&mut s, "/p1", "password");
        s.wait_in(UNLOCK, "another waits", |window, _| window.says(ANOTHER).then_some(()));
        prompts.call("StopPrompting", "/p1").unwrap();
        s.wait_in(UNLOCK, "none waits", |window, _| (!window.says(ANOTHER)).then_some(()));
    }
    let said = heard.lock().unwrap().clone();
    assert_eq!(said, ["Foi cancelado.", ANOTHER]);
    stop.store(true, Ordering::Relaxed);
    orca.join().unwrap();
}

#[test]
fn a_new_password_is_typed_twice() {
    let (mut s, bus) = Session::with_a_keyring("chaveiro-nova");
    let mut asker = s.asker(&bus);
    s.told("its turn", &asker);
    asker.does(&["password-new true", "password"]);
    for (second, equal) in [("outra", false), ("nova", true)] {
        s.typing_in(UNLOCK, "Senha");
        s.koema_comp.type_text("nova");
        s.koema_comp.type_key(KEY_ENTER);
        s.typing_in(UNLOCK, "Repita a nova senha");
        s.koema_comp.type_text(second);
        s.koema_comp.type_key(KEY_ENTER);
        if !equal {
            s.wait_in(UNLOCK, "that they differ", |window, _| {
                window.says(DIFFERENT).then_some(())
            });
            assert!(asker.said.try_recv().is_err(), "nothing was sent");
        }
    }
    assert_eq!(s.told("the answer", &asker), "Some(\"nova\") 1 false");
}

/// Enter in an empty field answers nothing, pressed twice or held: a keyring with no password is made
/// only by who presses the button with both fields empty.
#[test]
fn enter_with_the_fields_empty_makes_no_keyring_without_a_password() {
    let (mut s, bus) = Session::with_a_keyring("chaveiro-vazio");
    let mut asker = s.asker(&bus);
    s.told("its turn", &asker);
    asker.does(&["password-new true", "password"]);
    s.typing_in(UNLOCK, "Senha");
    s.hurried(&[KEY_ENTER, KEY_ENTER]);
    s.koema_comp.pause(&mut s.shell, 1000);
    assert_eq!(asker.said.try_recv().ok(), None, "nothing was sent");
    // held after the first one: it stops at the second, and does not say that they differ
    s.typing_in(UNLOCK, "Senha");
    s.koema_comp.type_text("nova");
    s.hold(KEY_ENTER, 2000);
    s.typing_in(UNLOCK, "Repita a nova senha");
    assert!(!s.seen.screen().window(UNLOCK).says(DIFFERENT));
    assert_eq!(asker.said.try_recv().ok(), None, "nor with one typed");
    s.koema_comp.type_text("nova");
    s.koema_comp.type_key(KEY_ENTER);
    assert_eq!(s.told("the answer", &asker), "Some(\"nova\") 1 false");
    // on purpose, by the button
    asker.does(&["password"]);
    s.typing_in(UNLOCK, "Senha");
    let yes = s.seen.screen().window(UNLOCK).find("button", "Continue").cloned().expect("Continue");
    s.seen.click(&yes);
    assert_eq!(s.told("none, on purpose", &asker), "Some(\"\") 0 false");
}

/// Unlocking, an empty password is no answer: not by Enter, held or not, nor by the button.
#[test]
fn an_empty_password_unlocks_no_keyring() {
    let (mut s, bus) = Session::with_a_keyring("chaveiro-abre-vazio");
    let mut asker = s.asker(&bus);
    s.told("its turn", &asker);
    asker.does(&["password"]);
    s.typing_in(UNLOCK, "Senha");
    s.hold(KEY_ENTER, 2000);
    let yes = s.seen.screen().window(UNLOCK).find("button", "Continue").cloned().expect("Continue");
    s.seen.click(&yes);
    s.koema_comp.pause(&mut s.shell, 1000);
    assert_eq!(asker.said.try_recv().ok(), None, "nothing was sent");
    s.typing_in(UNLOCK, "Senha");
    s.koema_comp.type_text("certa");
    s.koema_comp.type_key(KEY_ENTER);
    assert_eq!(s.told("the answer", &asker), "Some(\"certa\") 0 false");
}

#[test]
fn escape_and_cancelar_give_the_keyring_up_and_a_question_with_no_password_starts_on_cancelar() {
    let (mut s, bus) = Session::with_a_keyring("chaveiro-desiste");
    let mut asker = s.asker(&bus);
    s.told("its turn", &asker);
    asker.does(&["password"]);
    s.typing_in(UNLOCK, "Senha");
    s.koema_comp.type_key(1);
    assert_eq!(s.told("given up", &asker), "None 0 false");
    s.wait_open("the window gone", false);
    asker.does(&["confirm"]);
    s.wait_in(UNLOCK, "Cancel, with the keyboard", |window, _| {
        window
            .find("button", "Cancel")
            .filter(|button| button.focused)
            .map(|_| ())
    });
    assert!(
        s.seen
            .screen()
            .window(UNLOCK)
            .find("button", "Continue")
            .is_some()
    );
    s.koema_comp.type_key(KEY_SPACE);
    assert_eq!(s.told("given up again", &asker), "0");
    asker.does(&["confirm"]);
    let yes = s.wait_in(UNLOCK, "the question again", |window, _| {
        window
            .find("button", "Continue")
            .filter(|button| button.sensitive)
            .cloned()
    });
    s.seen.click(&yes);
    assert_eq!(s.told("accepted", &asker), "1");
}

#[test]
fn an_asker_that_ends_while_the_person_types_leaves_the_window_up_and_the_next_waits() {
    let (mut s, bus) = Session::with_a_keyring("chaveiro-some");
    let mut under = TestWindow::open(&mut s.koema_comp, &mut s.shell, "sob", "Sob a senha");
    let mut first = s.asker(&bus);
    s.told("its turn", &first);
    first.does(&["password"]);
    s.typing_in(UNLOCK, "Senha");
    let mut second = s.asker(&bus);
    second.does(&["title Segundo pedido", "password"]);
    s.koema_comp.type_text("meta");
    assert!(second.said.try_recv().is_err(), "not its turn");
    first.kill();
    s.wait_in(UNLOCK, "the end said", |window, _| {
        (window.says("Foi cancelado.") && window.says(ANOTHER)).then_some(())
    });
    s.koema_comp.type_text("de");
    s.koema_comp.type_key(KEY_ENTER);
    s.koema_comp.idle(&mut s.shell);
    s.koema_comp.type_key(1);
    let entry = s.typing_in("Segundo pedido", "Senha");
    assert_eq!(s.seen.text(&entry), "");
    s.told("its turn", &second);
    assert!(second.said.try_recv().is_err(), "nothing was sent to it");
    assert!(under.sync(&mut s.koema_comp, &mut s.shell).keys.is_empty());
}

/// Esc while an answer is being looked at ends that request alone.
#[test]
fn an_answered_window_that_does_not_go_is_left_and_the_next_has_its_turn() {
    let (mut s, bus) = Session::with_a_keyring("chaveiro-demora");
    let mut first = s.asker(&bus);
    s.told("its turn", &first);
    first.does(&["password"]);
    s.typing_in(UNLOCK, "Senha");
    let mut second = s.asker(&bus);
    s.koema_comp.type_text("dele");
    s.koema_comp.type_key(KEY_ENTER);
    s.told("the answer", &first);
    // the second is in line by now
    s.koema_comp.pause(&mut s.shell, 1000);
    assert!(
        s.open() && second.said.try_recv().is_err(),
        "the first has not ended"
    );
    s.koema_comp.type_key(1);
    assert_eq!(s.told("its turn", &second), "open");
    second.does(&["title Segundo pedido", "password"]);
    s.typing_in("Segundo pedido", "Senha");
}

/// Every question has its window, however many times the person gave up: in the prompt the program
/// has, and in one it opens.
#[test]
fn a_program_refused_over_and_over_has_its_window_every_time() {
    let (mut s, bus) = Session::with_a_keyring("chaveiro-insiste");
    let mut asker = s.asker(&bus);
    s.told("its turn", &asker);
    for _ in 0..4 {
        asker.does(&["password"]);
        s.typing_in(UNLOCK, "Senha");
        s.koema_comp.type_key(1);
        assert_eq!(s.told("a no", &asker), "None 0 false");
        s.wait_open("the window gone", false);
    }
    asker.does(&["close", "open", &format!("title {UNLOCK}"), "password"]);
    assert_eq!(s.told("closed", &asker), "closed");
    assert_eq!(s.told("its turn", &asker), "open");
    s.typing_in(UNLOCK, "Senha");
    s.koema_comp.type_text("certa");
    s.koema_comp.type_key(KEY_ENTER);
    assert_eq!(s.told("the answer", &asker), "Some(\"certa\") 0 false");
}

/// A program that opens questions and withdraws them has one window at a time, which the person
/// leaves; what it does behind that one opens no other, and the last question has its own.
#[test]
fn a_program_that_withdraws_its_questions_over_and_over_has_one_window_at_a_time() {
    let (mut s, bus) = Session::with_a_keyring("chaveiro-retira");
    let prompts = Prompts::new(&bus);
    let withdrawn = |s: &mut Session| {
        prompts.call("BeginPrompting", "/p0").unwrap();
        prompts.asks(s, "/p0", "password");
    };
    for _ in 0..4 {
        withdrawn(&mut s);
        s.typing_in(UNLOCK, "Senha");
        for _ in 0..50 {
            prompts.call("StopPrompting", "/p0").unwrap();
            withdrawn(&mut s);
            let layers = s.koema_comp.layers();
            let windows = layers.iter().flatten().filter(|layer| *layer == "koema-password");
            assert_eq!(windows.count(), 1);
        }
        prompts.call("StopPrompting", "/p0").unwrap();
        s.wait_in(UNLOCK, "the end said", |window, _| {
            window.says("Foi cancelado.").then_some(())
        });
        s.koema_comp.type_key(1);
        s.wait_open("the window gone", false);
    }
    withdrawn(&mut s);
    s.typing_in(UNLOCK, "Senha");
}

/// A name of an object longer than any program needs is refused.
#[test]
fn a_request_with_an_endless_name_is_refused() {
    let (_s, bus) = Session::with_a_keyring("chaveiro-nome");
    let prompts = Prompts::new(&bus);
    let error = prompts
        .call("BeginPrompting", &format!("/{}", "p".repeat(255)))
        .unwrap_err();
    assert!(error.message().contains("InvalidArgs"), "{error}");
}

/// A program sends the window's fixed sentence backwards, with the marks that turn a text round:
/// it would read as the window's own. It is shown as it was sent, without the marks.
#[test]
fn no_text_of_the_asker_is_turned_round_into_the_windows_own() {
    let (mut s, bus) = Session::with_a_keyring("chaveiro-ao-contrario");
    let mut asker = s.asker(&bus);
    s.told("its turn", &asker);
    let backwards: String = NOT_ADMIN.chars().rev().collect();
    let texts = [
        ("message", "\u{202E}", "\u{202C}"),
        ("description", "\u{2067}\u{202E}", "\u{202C}\u{2069}"),
    ]
    .map(|(name, turn, end)| format!("{name} {turn}{backwards}{end}"));
    asker.does(&texts.iter().map(String::as_str).collect::<Vec<_>>());
    asker.does(&["password"]);
    s.wait_open("the window", true);
    let screen = s.seen.screen();
    let window = screen.window(UNLOCK);
    let shown = (window.nodes().iter())
        .filter(|node| node.role == "label" && node.name == backwards)
        .count();
    assert_eq!(shown, 2, "{}", window.dump());
}

/// Every window of the keyring says whose request it is not, in a line of its own and in the
/// window's description, whatever the program that asks says, and however long.
#[test]
fn the_window_says_it_is_not_the_administrators_whatever_its_program_says() {
    let (mut s, bus) = Session::with_a_keyring("chaveiro-de-quem");
    let mut asker = s.asker(&bus);
    s.told("its turn", &asker);
    let output = s.koema_comp.outputs[0].clone();
    // 1024x576 points: a small screen
    s.koema_comp.state.set_output_scale(&output, 1.25);
    let long = "Autenticação do administrador ".repeat(20);
    let lines = "a\u{2028}".repeat(200);
    for (kind, more) in [
        ("password", vec![]),
        ("confirm", vec![]),
        (
            "password",
            vec![
                format!("message {long}"),
                format!("description {lines}"),
                format!("warning {long}"),
                format!("choice-label {long}"),
                format!("continue-label {long}"),
                format!("cancel-label {long}"),
                "password-new true".to_owned(),
            ],
        ),
    ] {
        asker.does(&more.iter().map(String::as_str).collect::<Vec<_>>());
        asker.does(&[kind]);
        s.wait_open("the window", true);
        s.koema_comp.pause(&mut s.shell, 500);
        let screen = s.seen.screen();
        let window = screen.window(UNLOCK);
        let line = window
            .find("label", NOT_ADMIN)
            .unwrap_or_else(|| panic!("{}", window.dump()));
        let described = (window.nodes().iter())
            .any(|node| node.name == UNLOCK && node.role != "label" && s.seen.description(node) == NOT_ADMIN);
        assert!(described, "{}", window.dump());
        let (width, height) = {
            let size = s
                .koema_comp
                .state
                .space
                .output_geometry(&s.koema_comp.outputs[0])
                .unwrap()
                .size;
            (size.w, size.h)
        };
        let buttons = window.all("button");
        assert_eq!(buttons.len(), 2);
        for node in buttons.into_iter().chain([line]) {
            let (x, y, w, h) = s.on_the_monitor(node);
            assert!(
                x >= 0 && y >= 0 && x + w <= width && y + h <= height,
                "{node:?}: {:?}",
                (x, y, w, h)
            );
        }
        s.koema_comp.type_key(1);
        s.told("given up", &asker);
        if kind == "confirm" {
            // a new count for the last
            asker.kill();
            asker = s.asker(&bus);
            s.told("its turn", &asker);
        }
    }
}

/// With the widest letters in every text of the asker's, on a small screen and with the text at one
/// and a half too: the sentence is whole on it, after all of them and right above the buttons, and
/// the entry being typed in can be seen.
#[test]
fn no_text_of_the_asker_pushes_the_sentence_or_the_buttons_off_a_small_screen() {
    for scale in ["1", "1.5"] {
        let name = format!("chaveiro-largo-{scale}");
        let (mut s, bus) = Session::with_a_keyring(&name);
        let config = s.runtime_dir.join("config/koema");
        let text = format!("[accessibility]\ntext_scale = {scale}\n");
        std::fs::write(config.join("appearance.toml"), text).unwrap();
        s.koema_comp.state.load_config(&config);
        s.koema_comp.pause(&mut s.shell, 1000);
        let output = s.koema_comp.outputs[0].clone();
        s.koema_comp.state.set_output_scale(&output, 1.25);
        let size = s.koema_comp.state.space.output_geometry(&output).unwrap().size;
        assert_eq!((size.w, size.h), (1024, 576));
        for (wide, new) in [("\u{FDFD}", false), ("\u{FDFD}", true), ("Administrador ", true)] {
            let mut asker = s.asker(&bus);
            s.told("its turn", &asker);
            let long = wide.repeat(400);
            asker.does(&[
                &format!("message {long}"),
                &format!("description {long}"),
                &format!("warning {long}"),
                &format!("choice-label {long}"),
                &format!("continue-label {long}"),
                &format!("cancel-label {long}"),
                &format!("password-new {new}"),
                "password",
            ]);
            let entry = s.typing_in(UNLOCK, "Senha");
            s.koema_comp.pause(&mut s.shell, 500);
            let screen = s.seen.screen();
            let window = screen.window(UNLOCK);
            let what = format!("{wide:?}, new: {new}, text at {scale}");
            let inside = |node: &Node| {
                let (x, y, w, h) = s.on_the_monitor(node);
                assert!(
                    x >= 0 && y >= 0 && x + w <= size.w && y + h <= size.h && h > 0,
                    "{what}: {} {:?}",
                    node.role,
                    (x, y, w, h)
                );
                (y, y + h)
            };
            let (top, bottom) = inside(window.find("label", NOT_ADMIN).unwrap());
            let buttons = window.all("button");
            assert_eq!(buttons.len(), 2);
            for button in &buttons {
                assert!(inside(button).0 >= bottom, "{what}: a button above the sentence");
            }
            let order: Vec<_> = window.nodes().iter().map(|node| node.name.as_str()).collect();
            let at = order.iter().position(|name| *name == NOT_ADMIN).unwrap();
            let after = order[at + 1..]
                .iter()
                .filter(|name| name.starts_with(wide.trim()));
            assert!(
                after.count() <= 4,
                "{what}: only the buttons are read after: {order:?}"
            );
            assert!(inside(&entry).1 <= top, "{what}: the entry is hidden");
            s.koema_comp.type_key(1);
            s.told("given up", &asker);
            asker.kill();
            s.wait_open("the window gone", false);
        }
    }
}

/// Accents piled up on a letter of the asker's are not drawn over the sentence: it is the same
/// picture with them and without.
#[test]
fn no_accent_of_the_asker_is_drawn_over_the_sentence() {
    let (mut s, bus) = Session::with_a_keyring("chaveiro-acentos");
    let mut asker = s.asker(&bus);
    s.told("its turn", &asker);
    let output = s.koema_comp.outputs[0].clone();
    let mut frames = camera::Screen::new(&output);
    let mut pictures = Vec::new();
    for marks in [0, 40] {
        let piled = format!("a{} ", "\u{0301}\u{0302}\u{0323}".repeat(marks)).repeat(8);
        let fields = [
            "message",
            "description",
            "warning",
            "choice-label",
            "continue-label",
            "cancel-label",
        ];
        for field in fields {
            asker.does(&[&format!("{field} {piled}")]);
        }
        asker.does(&["password"]);
        s.typing_in(UNLOCK, "Senha");
        s.koema_comp.pause(&mut s.shell, 500);
        let screen = s.seen.screen();
        let sentence = s.on_the_monitor(screen.window(UNLOCK).find("label", NOT_ADMIN).unwrap());
        let (x, y, width, height) = sentence;
        let frame = frames.frame(&mut s.koema_comp.state, true);
        let part = Rectangle::new((x, y).into(), (width, height).into());
        pictures.push(((width, height), crop(&frame, 1280, part)));
        s.koema_comp.type_key(1);
        s.told("given up", &asker);
    }
    assert_eq!(pictures[0].0, pictures[1].0);
    assert!(pictures[0].1 == pictures[1].1, "something is drawn over it");
}

/// How many times `text` is in the memory of the program `pid`, one this test started.
fn in_memory(pid: u32, text: &str) -> usize {
    use std::os::unix::fs::FileExt;
    let memory = std::fs::File::open(format!("/proc/{pid}/mem")).unwrap();
    let maps = std::fs::read_to_string(format!("/proc/{pid}/maps")).unwrap();
    let mut found = 0;
    for line in maps.lines().filter(|line| line.contains(" rw")) {
        let (from, to) = line.split_once(' ').unwrap().0.split_once('-').unwrap();
        let (from, to) = (
            u64::from_str_radix(from, 16).unwrap(),
            u64::from_str_radix(to, 16).unwrap(),
        );
        let mut bytes = vec![0; (to - from) as usize];
        // what cannot be read (a device's) holds no text
        if memory.read_exact_at(&mut bytes, from).is_ok() {
            found += bytes
                .windows(text.len())
                .filter(|at| *at == text.as_bytes())
                .count();
        }
    }
    found
}

/// A password half typed is in the memory of the shell while its window is up, and not after Esc.
#[test]
fn a_password_given_up_is_not_left_in_memory() {
    const TYPED: &str = "zqxjkvbwpy";
    let (mut s, bus) = Session::with_a_keyring("chaveiro-memoria");
    let mut asker = s.asker(&bus);
    s.told("its turn", &asker);
    asker.does(&["password"]);
    s.typing_in(UNLOCK, "Senha");
    s.koema_comp.type_text(TYPED);
    s.koema_comp.idle(&mut s.shell);
    let pid = s.shell.pid().unwrap();
    assert!(in_memory(pid, TYPED) > 0, "it is there while it is typed");
    s.koema_comp.type_key(1);
    s.wait_open("the window gone", false);
    s.koema_comp.pause(&mut s.shell, 1500);
    assert_eq!(in_memory(pid, TYPED), 0);
}

/// Questions withdrawn behind the administrator's window were never seen, and the next has its own
/// window. The administrator's does not have the sentence of the keyring's.
#[test]
fn questions_withdrawn_behind_the_administrators_window_do_not_stop_the_next() {
    let (mut s, bus) = Session::with_a_keyring("chaveiro-atras");
    let admin = s.polkitd.begin("um", MESSAGE, "", &[own_uid()]);
    s.until_the_entry_has_the_keyboard();
    let screen = s.seen.screen();
    let window = screen.window(TITLE);
    assert!(!window.says(NOT_ADMIN), "{}", window.dump());
    for node in window.nodes().iter().filter(|node| node.name == TITLE) {
        assert_ne!(s.seen.description(node), NOT_ADMIN);
    }
    let prompts = Prompts::new(&bus);
    for path in ["/p0", "/p1", "/p2"] {
        prompts.call("BeginPrompting", path).unwrap();
        prompts.asks(&mut s, path, "password");
        s.koema_comp.idle(&mut s.shell);
        prompts.call("StopPrompting", path).unwrap();
    }
    prompts.call("BeginPrompting", "/p3").unwrap();
    s.koema_comp.type_key(1);
    s.answer_of("cancelled", &admin).unwrap_err();
    prompts.asks(&mut s, "/p3", "password");
    s.typing_in(UNLOCK, "Senha");
}

/// One program may have sixteen requests in line, and takes no other's place in it.
#[test]
fn the_requests_of_one_program_in_line_have_a_limit() {
    let (mut s, bus) = Session::with_a_keyring("chaveiro-fila");
    let first = s.asker(&bus);
    s.told("its turn", &first);
    let ask = |connection: &gio::DBusConnection, number: usize| {
        let path = glib::variant::ObjectPath::try_from(format!("/p{number}")).unwrap();
        connection
            .call_sync(
                Some(PROMPTER),
                "/org/gnome/keyring/Prompter",
                "org.gnome.keyring.internal.Prompter",
                "BeginPrompting",
                Some(&(path,).to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                5000,
                gio::Cancellable::NONE,
            )
            .map(drop)
    };
    let many = bus.connect();
    for number in 0..16 {
        ask(&many, number).unwrap();
    }
    let error = ask(&many, 16).unwrap_err();
    assert!(error.message().contains("LimitsExceeded"), "{error}");
    ask(&bus.connect(), 0).expect("another program has a place of its own");
}

/// The entry of the keyring's cancelled window activated all the same answers nobody.
#[test]
fn the_keyrings_cancelled_entry_activated_answers_nothing() {
    let runtime_dir = runtime_dir("chaveiro-ativada");
    std::fs::write(runtime_dir.join("cancelled-answers"), "").unwrap();
    let (mut s, bus) = Session::with_a_keyring_in(runtime_dir, "chaveiro-ativada", "segredo");
    let mut first = s.asker(&bus);
    s.told("its turn", &first);
    first.does(&["password"]);
    s.typing_in(UNLOCK, "Senha");
    let mut second = s.asker(&bus);
    second.does(&["title Segundo pedido", "password"]);
    s.koema_comp.type_text("meta");
    first.kill();
    s.wait_in(UNLOCK, "the end said", |window, _| {
        (window.says("Foi cancelado.") && window.says(ANOTHER)).then_some(())
    });
    assert_eq!(s.told("its turn", &second), "open");
    // some twenty times more
    s.koema_comp.pause(&mut s.shell, 1000);
    assert!(second.said.try_recv().is_err(), "nothing was sent to it");
}

/// The session locked with the keyring's window up: what is typed there is the lock's, and the
/// window is there at the unlock, with what was typed before.
#[test]
fn locked_with_the_keyrings_window_up_it_is_there_at_the_unlock() {
    let (mut s, bus) = Session::with_a_keyring("chaveiro-trancado");
    let mut locker = TestWindow::open(&mut s.koema_comp, &mut s.shell, "sob", "Sob a senha");
    let mut asker = s.asker(&bus);
    s.told("its turn", &asker);
    asker.does(&["password"]);
    s.typing_in(UNLOCK, "Senha");
    s.koema_comp.type_text("me");
    let lock = s.lock(&mut locker);
    s.koema_comp.type_text("outra");
    s.koema_comp.type_key(KEY_ENTER);
    s.koema_comp.type_key(1);
    s.koema_comp.pause(&mut s.shell, 1000);
    assert!(asker.said.try_recv().is_err(), "the keys were the lock's");
    locker.unlock_session(lock, &mut s.koema_comp, &mut s.shell);
    s.typing_in(UNLOCK, "Senha");
    s.koema_comp.type_text("ta");
    s.koema_comp.type_key(KEY_ENTER);
    assert_eq!(s.told("the answer", &asker), "Some(\"meta\") 0 false");
}

/// The administrator's request that comes with the keyring's window up waits for it, and the other
/// way round.
#[test]
fn the_keyring_and_the_administrator_take_turns() {
    let (mut s, bus) = Session::with_a_keyring("chaveiro-e-administrador");
    let mut asker = s.asker(&bus);
    s.told("its turn", &asker);
    asker.does(&["password"]);
    s.typing_in(UNLOCK, "Senha");
    let admin = s.polkitd.begin("cookie-1", MESSAGE, "", &[own_uid()]);
    s.koema_comp.idle(&mut s.shell);
    assert!(s.seen.screen().window(UNLOCK).says(WHY) && !s.says(MESSAGE));
    s.koema_comp.type_text("dele");
    s.koema_comp.type_key(KEY_ENTER);
    assert_eq!(s.told("the answer", &asker), "Some(\"dele\") 0 false");
    assert_eq!(answered(&admin), None);
    asker.does(&["close"]);
    s.until_the_entry_has_the_keyboard();
    assert!(s.says(MESSAGE));
    let mut other = s.asker(&bus);
    s.told("its turn", &other);
    other.does(&["password"]);
    s.koema_comp.idle(&mut s.shell);
    assert!(s.says(MESSAGE), "still the administrator's");
    s.koema_comp.type_text("segredo");
    s.koema_comp.type_key(KEY_ENTER);
    assert_eq!(s.answer_of("polkitd's answer", &admin), Ok(()));
    s.typing_in(UNLOCK, "Senha");
}

/// Another desktop's session, where the Koema runs in a window, has its own prompter.
#[test]
fn in_window_mode_the_shell_is_no_prompter() {
    let runtime_dir = runtime_dir("chaveiro-modo-janela");
    let bus = Bus::session(&runtime_dir);
    let mut s = Session::start_in(runtime_dir, "chaveiro-modo-janela", "segredo", true);
    s.koema_comp.idle(&mut s.shell);
    s.koema_comp.pause(&mut s.shell, 1000);
    assert!(!owned(&bus.connect(), PROMPTER));
}

/// Pictures of the keyring's window with a password in English and Spanish, in both Temas: the
/// asker's texts are like the keyring's in each language.
#[test]
#[ignore]
fn pictures_of_the_keyrings_window_in_the_other_languages() {
    let Some(mut camera) = Camera::new() else { return };
    let mo = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("password-window-mo");
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/po.sh");
    assert!(
        std::process::Command::new(script)
            .arg("mo")
            .arg(&mo)
            .status()
            .unwrap()
            .success()
    );
    for (language, title, message, yes, no, entry) in [
        (
            "en",
            "Unlock Keyring",
            "An application wants access to the keyring “Login”, but it is locked",
            "_Unlock",
            "_Cancel",
            "Password",
        ),
        (
            "es",
            "Desbloquear depósito de claves",
            "Una aplicación quiere acceder al depósito de claves «Inicio de sesión», pero está bloqueado",
            "_Desbloquear",
            "_Cancelar",
            "Contraseña",
        ),
    ] {
        let name = format!("fotos-chaveiro-{language}");
        let dir = runtime_dir(&name);
        std::fs::write(dir.join("language"), format!("{language}\n{}\n", mo.display())).unwrap();
        let (mut s, bus) = Session::with_a_keyring_in(dir, &name, "segredo");
        let config = s.runtime_dir.join("config/koema");
        for (tema, name) in [("escuro", "Koema Escuro"), ("claro", "Koema Claro")] {
            std::fs::write(config.join("shell.toml"), format!("theme = \"{name}\"\n")).unwrap();
            s.koema_comp.state.load_config(&config);
            s.koema_comp.idle(&mut s.shell);
            let mut asker = Asker::new(&bus);
            asker.does(&[
                &format!("title {title}"),
                &format!("message {message}"),
                &format!("continue-label {yes}"),
                &format!("cancel-label {no}"),
                "password",
            ]);
            s.typing_in(title, entry);
            s.shoot(&mut camera, &format!("chaveiro-{language}-{tema}"));
            s.koema_comp.type_key(1);
            s.wait_open("the window gone", false);
        }
    }
}

/// Pictures of the window of an ssh key with a passphrase, with the texts of the real agent: as it
/// asks, after a wrong one, and with another typed and the box ticked.
#[test]
#[ignore]
fn pictures_of_the_window_of_an_ssh_key() {
    let Some(mut camera) = Camera::new() else { return };
    let mo = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("password-window-mo");
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/po.sh");
    assert!(Command::new(script).arg("mo").arg(&mo).status().unwrap().success());
    let path = "/home/maria/.ssh/id_ed25519";
    for (language, title, entry) in [
        ("pt_BR", "Desbloquear chave privada", "Senha"),
        ("es", "Desbloquear clave privada", "Contraseña"),
        ("en", "Unlock private key", "Password"),
    ] {
        for (tema, theme) in [("escuro", "Koema Escuro"), ("claro", "Koema Claro")] {
            let name = format!("fotos-ssh-{language}-{tema}");
            let dir = runtime_dir(&name);
            std::fs::write(dir.join("language"), format!("{language}\n{}\n", mo.display())).unwrap();
            std::fs::write(dir.join("asker-is-ssh-agent"), "").unwrap();
            let (mut s, bus) = Session::with_a_keyring_in(dir, &name, "segredo");
            let config = s.runtime_dir.join("config/koema");
            std::fs::write(config.join("shell.toml"), format!("theme = \"{theme}\"\n")).unwrap();
            s.koema_comp.state.load_config(&config);
            s.koema_comp.idle(&mut s.shell);
            let mut asker = Asker::new(&bus);
            s.told("its turn", &asker);
            asker.does(&[
                "title Unlock private key",
                "message Enter password to unlock the private key",
                &format!("description {}", enter(path)),
                "choice-label Automatically unlock this key whenever I’m logged in",
                "continue-label Unlock",
                "password",
            ]);
            s.typing_in(title, entry);
            s.shoot(&mut camera, &format!("ssh-{language}-{tema}-1-pede"));
            s.koema_comp.type_text("errada");
            s.koema_comp.type_key(KEY_ENTER);
            s.told("the answer", &asker);
            asker.does(&[&format!("description {}", bad(path)), "choice-chosen true", "password"]);
            s.typing_in(title, entry);
            s.shoot(&mut camera, &format!("ssh-{language}-{tema}-2-errada"));
            s.koema_comp.type_text("segredo");
            s.shoot(&mut camera, &format!("ssh-{language}-{tema}-3-certa"));
        }
    }
}

/// Pictures of the keyring's window beside the administrator's, in both Temas.
#[test]
#[ignore]
fn pictures_of_the_keyrings_window() {
    let Some(mut camera) = Camera::new() else { return };
    let (mut s, bus) = Session::with_a_keyring("fotos-chaveiro");
    let config = s.runtime_dir.join("config/koema");
    for (tema, name) in [("escuro", "Koema Escuro"), ("claro", "Koema Claro")] {
        std::fs::write(config.join("shell.toml"), format!("theme = \"{name}\"\n")).unwrap();
        s.koema_comp.state.load_config(&config);
        s.koema_comp.idle(&mut s.shell);
        let admin = s.polkitd.begin("um", MESSAGE, "", &[own_uid()]);
        s.until_the_entry_has_the_keyboard();
        s.shoot(&mut camera, &format!("administrador-{tema}"));
        s.koema_comp.type_key(1);
        s.answer_of("cancelled", &admin).unwrap_err();
        s.wait_open("the window gone", false);
        let mut asker = s.asker(&bus);
        s.told("its turn", &asker);
        asker.does(&[
            "continue-label _Desbloquear",
            "cancel-label _Cancelar",
            "password",
        ]);
        s.typing_in(UNLOCK, "Senha");
        s.shoot(&mut camera, &format!("chaveiro-{tema}"));
        s.koema_comp.type_text("errada");
        s.koema_comp.type_key(KEY_ENTER);
        s.told("the answer", &asker);
        asker.does(&["warning A senha não está certa", "password"]);
        s.typing_in(UNLOCK, "Senha");
        s.shoot(&mut camera, &format!("chaveiro-erro-{tema}"));
        s.koema_comp.type_key(1);
        s.told("given up", &asker);
        asker.does(&[
            "title Guardar as senhas sem proteção?",
            "message Sem senha, quem usar este computador pode ler o que está no chaveiro.",
            "warning ",
            "continue-label _Continuar",
            "confirm",
        ]);
        s.wait_in(
            "Guardar as senhas sem proteção?",
            "the question",
            |window, _| {
                (window.find("button", "Cancelar"))
                    .filter(|button| button.focused)
                    .map(|_| ())
            },
        );
        s.shoot(&mut camera, &format!("chaveiro-pergunta-{tema}"));
        s.koema_comp.type_key(1);
        s.told("given up", &asker);
        asker.does(&[
            "title Novo chaveiro",
            "message Escolha a senha do novo chaveiro",
            "description Um programa quer criar o chaveiro «Login». Escolha a senha que você quer usar nele.",
            "password-new true",
            "choice-label _Desbloquear este chaveiro ao entrar na sessão",
            "continue-label _Continuar",
            "cancel-label _Cancelar",
            "password",
        ]);
        s.typing_in("Novo chaveiro", "Senha");
        s.shoot(&mut camera, &format!("chaveiro-senha-nova-{tema}"));
        for _ in 0..2 {
            s.koema_comp.type_text("a");
            s.koema_comp.type_key(KEY_ENTER);
        }
        s.told("the answer", &asker);
        let long = "Este é o pedido de administrador do KoemaOS. ".repeat(12);
        asker.does(&[
            &format!("message {long}"),
            &format!("description {long}"),
            &format!("warning {long}"),
            &format!("choice-label {long}"),
            &format!("continue-label {long}"),
            &format!("cancel-label {long}"),
            "password",
        ]);
        s.typing_in("Novo chaveiro", "Senha");
        s.shoot(&mut camera, &format!("chaveiro-textos-longos-{tema}"));
        asker.kill();
        s.wait_in("Novo chaveiro", "the end said", |window, _| {
            window.says("Foi cancelado.").then_some(())
        });
        s.koema_comp.type_key(1);
        s.wait_open("the window gone", false);
    }
}

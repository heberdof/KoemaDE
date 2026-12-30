//! The real Painel de Configurações against a headless Koema Comp running in the test thread,
//! driven by the keyboard alone and seen by the files it writes and by Koema Comp's own state:
//! every page walked and one option changed on each, and what of
//! the Teclado, layout and Atalhos scenes reaches a file. As in the Koema Shell's
//! own tests (`crates/koema-shell/tests/with_koema_comp.rs`), no monitor, GPU or user session is
//! involved: the Painel gets no `WAYLAND_DISPLAY`, `DISPLAY` or session bus, and `--config-dir`
//! points it at a folder of the test, never the user's `~/.config/koema/`. What the Painel
//! shows is not seen here.

/// [`KoemaComp::saved`], which says the condition when it never comes.
macro_rules! saved {
    ($koema_comp:expr, $painel:expr, $file:expr, $is:expr) => {
        $koema_comp.saved($painel, $file, stringify!($is), $is)
    };
}

#[path = "../../koema-shell/tests/short_dir/mod.rs"]
mod short_dir;

use std::{
    os::{
        fd::OwnedFd,
        unix::net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use koema_comp::{
    BTN_LEFT, ClientState, State,
    focus::KeyboardFocusTarget,
    query::Connection,
    shell::{RestartPolicy, ShellSupervisor},
};

#[path = "../../koema-shell/tests/die_with_parent/mod.rs"]
mod die_with_parent;
use die_with_parent::SpawnTied as _;
mod seen;
use seen::Seen;
// the tooltips of the Painel, in the Tema's look
mod tooltips;
// the pictures of the Animações page, in each state, and of its preview
mod motion_pictures;
// the pictures of the icons beside the text at its three sizes
mod icones;
// the pictures of the finishing of the Galeria, the search, the Animações page, the bar's preview and Monitores
mod polish_pictures;
// the pictures of the Galeria's Tiling line, the bars' group of the Ilha page and the search's blink and results
mod refine_pictures;
// the switch of the Tiling and its layouts, at the top of the Tiling page
mod tiling_switch;
// pictures of the pages of options, in each look and size
mod pictures_options;
// where what a line has at its end stops, on every kind of control
mod option_lines;
// the descriptions of the Animações page are short
mod animacoes_lines;
// the title bar's buttons, the Moldura's
mod title_buttons;
// pictures and dumps of the eleven pages of a service, not compared
mod service_pictures;

// a question that comes under a second Enter
mod second_enter;
mod focus_rings;
mod ring;
mod focus_within;

mod enter_twice;

mod fontes_page;
// the fade at the cut edge of the Ilha's preview
mod preview_fade;
// the one line a page says when every line of it is out of reach for the same reason
mod notice_pictures;
// the thumbnail of the wallpaper on the Aparência page
mod wallpaper_thumb;
// a fake AccountsService on the test's own system bus, and a fake `passwd` the Painel always runs
// instead of the real one (`KOEMA_PASSWD`)
#[allow(dead_code)]
#[path = "../../koema-shell/tests/executable_file/mod.rs"]
mod executable_file;
#[path = "../../koema-shell/tests/fake_passwd/mod.rs"]
mod fake_passwd;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_accounts/mod.rs"]
mod private_accounts;
// a fake of the automatic login's root helper, and the greetd file of the test's own folder
#[allow(dead_code)]
#[path = "../../koema-shell/tests/fake_autologin/mod.rs"]
mod fake_autologin;
// a fake NetworkManager on the test's own system bus, as the shell's tests have one
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_bluez/mod.rs"]
mod private_bluez;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_cups/mod.rs"]
mod private_cups;

#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_cupshelper/mod.rs"]
mod private_cupshelper;
#[allow(dead_code)]
mod private_locale1;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_logind/mod.rs"]
mod private_logind;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_nm/mod.rs"]
mod private_nm;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_objects/mod.rs"]
mod private_objects;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_packagekit/mod.rs"]
mod private_packagekit;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_power/mod.rs"]
mod private_power;

mod announcements;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_polkit/mod.rs"]
mod private_polkit;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_sound/mod.rs"]
mod private_sound;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_pkexec/mod.rs"]
mod private_pkexec;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_timedate/mod.rs"]
mod private_timedate;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/suspension_state/mod.rs"]
mod suspension_state;
// the shell's pictures of a headless Koema Comp, for the #[ignore]d picture test
#[allow(dead_code)] // the frame after frame Screen is for the shell's tests
#[path = "../../koema-shell/tests/camera/mod.rs"]
mod camera;
use smithay::{
    backend::{
        input::{ButtonState, InputTime, KeyState},
        renderer::utils::{CommitCounter, with_renderer_surface_state},
    },
    input::keyboard::Keycode,
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::wayland_server::Display,
    utils::Transform,
};

/// Generous: a cold GTK start on a loaded machine can take seconds.
const TIMEOUT: Duration = Duration::from_secs(60);

/// The name of the Painel's search of every option.
const SEARCH: &str = "Buscar uma opção";

// evdev codes
const ESC: u32 = 1;
const BACKSPACE: u32 = 14;
const Q: u32 = 16;
const T: u32 = 20;
const KEY_1: u32 = 2;
const TAB: u32 = 15;
const CTRL: u32 = 29;
const F: u32 = 33;
const A: u32 = 30;
const SHIFT: u32 = 42;
const ALT: u32 = 56;
const SUPER: u32 = 125;
const ENTER: u32 = 28;
const SPACE: u32 = 57;
const HOME: u32 = 102;
const UP: u32 = 103;
const LEFT: u32 = 105;
const RIGHT: u32 = 106;
const END: u32 = 107;
const DELETE: u32 = 111;
const DOWN: u32 = 108;

struct KoemaComp {
    display: Display<State>,
    state: State,
    outputs: Vec<Output>,
    millis: u32,
}

impl KoemaComp {
    fn new() -> Self {
        // the tests share one process: together they go past the 1024 files a program starts with
        koema_comp::spawn::raise_open_files();
        let display = Display::<State>::new().unwrap();
        let mut state = State::new(&display.handle());
        let properties = PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "Koema".into(),
            model: "Headless".into(),
            serial_number: "1".into(),
        };
        let mode = Mode {
            size: (1920, 1080).into(),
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

    /// One turn of Koema Comp's loop, each a drawn frame, so the Painel keeps committing.
    fn turn(&mut self, painel: &mut Painel) {
        painel.poll(&mut self.state);
        self.state.dispatch_clients(&mut self.display).unwrap();
        self.state.after_dispatch();
        for output in &self.outputs {
            self.state.send_frame_callbacks(output, true, Instant::now());
        }
        self.display.flush_clients().unwrap();
    }

    /// Runs Koema Comp until `done`, failing after [`TIMEOUT`] with `what` and the Painel's log.
    fn run_until(
        &mut self,
        painel: &mut Painel,
        log: &Path,
        what: &str,
        mut done: impl FnMut(&mut Self) -> bool,
    ) {
        let deadline = Instant::now() + TIMEOUT;
        while !done(self) {
            self.turn(painel);
            assert!(
                Instant::now() < deadline && painel.ended.is_none(),
                "{what}: not within {TIMEOUT:?}; Painel {:?}, its log:\n{}",
                painel.ended,
                std::fs::read_to_string(log).unwrap_or_default()
            );
            thread::sleep(Duration::from_millis(5)); // pacing only
        }
    }

    fn time(&mut self) -> InputTime {
        self.millis += 100;
        InputTime::from_millis(self.millis)
    }

    /// Presses and lets go of a key, each sent to the Painel before the next.
    fn type_key(&mut self, painel: &mut Painel, evdev_code: u32) {
        self.chord(painel, &[evdev_code]);
    }

    /// Holds `evdev_codes` down in order, then lets them go.
    fn chord(&mut self, painel: &mut Painel, evdev_codes: &[u32]) {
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
            self.wait(painel, Duration::from_millis(20));
        }
    }

    /// Runs Koema Comp for `long`.
    fn wait(&mut self, painel: &mut Painel, long: Duration) {
        let until = Instant::now() + long;
        while Instant::now() < until {
            self.turn(painel);
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// How many pictures the Painel's window has committed so far: what a key did to it shows as one
    /// more (the keyboard's ring moving, a switch turning), and what it does not draw it has not
    /// done yet.
    fn painel_pictures(&self) -> Option<CommitCounter> {
        let window = self.state.space.elements().next()?;
        let surface = window.toplevel()?.wl_surface().clone();
        with_renderer_surface_state(&surface, |state| state.current_commit())
    }

    /// Runs Koema Comp until the Painel has drawn a picture other than `before`, which it does when it
    /// has taken the key sent since, or for `long`: a key that changes nothing it shows costs `long`.
    fn until_drawn(&mut self, painel: &mut Painel, before: Option<CommitCounter>, long: Duration) {
        let until = Instant::now() + long;
        while self.painel_pictures() == before && Instant::now() < until {
            self.wait(painel, Duration::from_millis(10));
        }
    }

    /// Runs Koema Comp until the Painel has drawn nothing for `still`, or for `long`: it has done with
    /// what came before (a ring that fades in 83 ms, the page read again after a write).
    fn until_still(&mut self, painel: &mut Painel, still: Duration, long: Duration) {
        let until = Instant::now() + long;
        let (mut last, mut since) = (self.painel_pictures(), Instant::now());
        while Instant::now() < until && since.elapsed() < still {
            self.wait(painel, Duration::from_millis(10));
            let now = self.painel_pictures();
            if now != last {
                (last, since) = (now, Instant::now());
            }
        }
    }

    /// Types `text`, lower-case letters, digits, spaces, dots, slashes, hyphens and colons of a US
    /// keyboard only.
    fn type_text(&mut self, painel: &mut Painel, text: &str) {
        for letter in text.chars() {
            if letter == ' ' {
                self.type_key(painel, SPACE);
                continue;
            }
            if letter == '.' || letter == '/' {
                self.type_key(painel, if letter == '.' { 52 } else { 53 });
                continue;
            }
            if let Some(digit) = letter.to_digit(10) {
                self.type_key(painel, if digit == 0 { 11 } else { 1 + digit });
                continue;
            }
            if letter == '-' {
                self.type_key(painel, 12);
                continue;
            }
            if letter == ':' {
                self.chord(painel, &[SHIFT, 39]);
                continue;
            }
            let (row, first) = [("qwertyuiop", 16), ("asdfghjkl", 30), ("zxcvbnm", 44)]
                .into_iter()
                .find(|(row, _)| row.contains(letter))
                .expect("a lower-case letter");
            self.type_key(painel, first + row.find(letter).unwrap() as u32);
        }
    }

    fn a_window_has_the_keyboard(&self) -> bool {
        let focus = self.state.seat.get_keyboard().unwrap().current_focus();
        matches!(focus, Some(KeyboardFocusTarget::Window(_)))
    }

    /// The Painel maximised, in the window mode, then on a monitor 700 px wide, which a
    /// maximised window follows: narrow enough for the Painel's sidebar of icons only.
    fn narrow(&mut self, painel: &mut Painel) {
        self.chord(painel, &[ALT, UP]);
        self.settle(painel, "Alt+Up maximises", |k| {
            k.state
                .focused_window()
                .is_some_and(|window| window.is_maximized())
        });
        let output = self.outputs[0].clone();
        self.state.resize_output(&output, (700, 1080).into());
        // the Painel's window as wide as the monitor once it drew itself so
        self.settle(painel, "the window as narrow as the monitor", |k| {
            (k.state.space.elements().next()).is_some_and(|window| window.geometry().size.w <= 700)
        });
    }

    /// Runs Koema Comp until `done`, failing after [`TIMEOUT`] with `what`.
    fn settle(&mut self, painel: &mut Painel, what: &str, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + TIMEOUT;
        while !done(self) {
            let window = self.state.space.elements().next().map(|window| window.geometry());
            assert!(
                Instant::now() < deadline,
                "{what}: not within {TIMEOUT:?}; the window at {window:?}"
            );
            self.wait(painel, Duration::from_millis(50));
        }
    }
}

/// The real Painel, started by the test and ended with it, and the canal de consultas it asks
/// Koema Comp on when it runs inside Koema Comp.
struct Painel {
    child: Child,
    /// How it ended: a Painel that ends is the failure.
    ended: Option<ExitStatus>,
    socket: Option<UnixListener>,
    asking: Vec<Connection>,
    /// The real Koema Shell beside it, for the pictures of the Ilha it changes (see
    /// [`shell_beside`]); none in every other test.
    shell: Option<ShellSupervisor>,
}

impl Painel {
    /// Notices that the Painel ended, and answers what it asked Koema Comp.
    fn poll(&mut self, state: &mut State) {
        if let Some(shell) = &mut self.shell {
            shell.poll(Instant::now(), &mut state.display_handle);
        }
        if self.ended.is_none() {
            self.ended = self.child.try_wait().unwrap();
        }
        while let Some(Ok((stream, _))) = self.socket.as_ref().map(UnixListener::accept) {
            self.asking.push(Connection::new(stream).unwrap());
        }
        self.asking.retain_mut(|asking| asking.readable(state));
    }

    /// How many of its questions to Koema Comp the Painel gave up waiting for: the connections it
    /// closed with no answer, taken here; one still waiting is closed too, unanswered. Seen
    /// without asking the Painel what it shows, which it would answer only after giving up.
    fn given_up(&mut self) -> usize {
        let mut given_up = 0;
        while let Some(Ok((mut stream, _))) = self.socket.as_ref().map(UnixListener::accept) {
            stream.set_nonblocking(true).unwrap();
            // the questions, then the end of a closed connection; no end yet on a waiting one
            if std::io::Read::read_to_end(&mut stream, &mut Vec::new()).is_ok() {
                given_up += 1;
            }
        }
        given_up
    }
}

impl Drop for Painel {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The real Painel on `config`, through `env` so that it gets only the environment set here,
/// as the Shell's tests start the real shell; its stderr goes to `log`. Its connection is one
/// Koema Comp took for the Painel's executable, as `koema-comp/tests/common/shortcuts_inhibit.rs`
/// makes one: it may have the keys of the shortcuts while it records. `inside` Koema Comp it has
/// the canal de consultas, which says the window mode; without it the Painel runs as outside
/// Koema Comp, where no option is dimmed for the window mode.
fn painel(
    koema_comp: &mut KoemaComp,
    runtime_dir: &Path,
    config: &Path,
    log: &Path,
    inside: bool,
    seen: Option<&Seen>,
) -> Painel {
    let (server_end, client_end) = UnixStream::pair().unwrap();
    let data = ClientState {
        may_inhibit_shortcuts: true,
        ..ClientState::default()
    };
    let dh = &mut koema_comp.state.display_handle;
    dh.insert_client(server_end, Arc::new(data)).unwrap();
    let mut args: Vec<String> = [
        "WAYLAND_DISPLAY",
        "DISPLAY",
        "GDK_BACKEND",
        "GSK_RENDERER",
        "GTK_A11Y",
        "AT_SPI_BUS_ADDRESS",
    ]
    .iter()
    .flat_map(|var| ["-u".to_owned(), var.to_string()])
    .collect();
    if !inside {
        args.extend(["-u".to_owned(), "KOEMA_COMP_SOCKET".to_owned()]);
    }
    // the connection is the Painel's standard input: the one descriptor a Command hands down
    // without unsafe code
    args.push("WAYLAND_SOCKET=0".to_owned());
    let socket = inside.then(|| {
        let path = runtime_dir.join("koema-comp.sock");
        let socket = UnixListener::bind(&path).unwrap();
        socket.set_nonblocking(true).unwrap();
        args.push(format!("KOEMA_COMP_SOCKET={}", path.display()));
        socket
    });
    args.push(format!("XDG_RUNTIME_DIR={}", runtime_dir.display()));
    // a picture loader killed midway leaves its file there
    args.push(format!("TMPDIR={}", short_dir::base().display()));
    // an address that leads nowhere: never the user's session bus
    args.push(format!(
        "DBUS_SESSION_BUS_ADDRESS=unix:path={}",
        runtime_dir.join("no-bus").display()
    ));
    // nor the machine's system bus (its NetworkManager): the bus of this runtime folder, which
    // the test starts (`Bus::system`) or nowhere
    args.push(format!(
        "DBUS_SYSTEM_BUS_ADDRESS={}",
        seen::private_bus::system_address(runtime_dir)
    ));
    // nor the machine's Bluetooth radio: a file of this runtime folder stands for /dev/rfkill
    args.push(format!("KOEMA_RFKILL={}", runtime_dir.join("rfkill").display()));
    // the fake `passwd` of this runtime folder, always: no test may run the machine's own
    args.push(format!(
        "KOEMA_PASSWD={}",
        fake_passwd::install(runtime_dir).display()
    ));
    // the automatic login: the fake helper of this runtime folder, never `pkexec`, and a greetd
    // file of this folder (none, unless the test writes it): never the machine's
    args.push(format!(
        "KOEMA_AUTOLOGIN_HELPER={}",
        fake_autologin::install(runtime_dir).display()
    ));
    args.push(format!(
        "KOEMA_GREETD_CONFIG={}",
        fake_autologin::config(runtime_dir).display()
    ));
    // a `pkexec` that refuses, unless the test puts its own: never the machine's
    let bin = runtime_dir.join("bin");
    private_pkexec::install(&bin);
    args.push(format!("PATH={}", private_pkexec::path(&bin)));
    // the pacman.conf of this runtime folder (none, unless the test writes it): never the machine's
    args.push(format!(
        "KOEMA_PACMAN_CONF={}",
        runtime_dir.join("pacman.conf").display()
    ));
    // the state of the Suspensão das atualizações of this runtime folder (none, unless the test
    // writes it): never the machine's
    args.push(format!(
        "KOEMA_SUSPENSAO_ESTADO={}",
        runtime_dir.join("suspensao/estado").display()
    ));
    // what the Atualizações page asks of Flatpak and of the processes: files of this runtime folder
    // (none, unless the test writes them), never the machine's flatpak or /proc; the forges are
    // this machine's loopback, a port nobody listens on, unless the test starts a server
    args.push(format!(
        "KOEMA_PAINEL_FLATPAK={}",
        runtime_dir.join("flatpak-ajudante").display()
    ));
    args.push(format!("KOEMA_PAINEL_PROC={}", runtime_dir.join("proc").display()));
    // the running kernel's modules: there, until the test takes them away
    std::fs::create_dir_all(runtime_dir.join("kernel")).unwrap();
    std::fs::write(runtime_dir.join("kernel/modules.order"), "").unwrap();
    args.push(format!("KOEMA_PAINEL_KERNEL={}", runtime_dir.join("kernel").display()));
    if let Ok(port) = std::fs::read_to_string(runtime_dir.join("rede-local")) {
        args.push(format!("KOEMA_PAINEL_REDE_LOCAL={}", port.trim()));
    }
    // the AUR of the Atualizações page: the server of the test (its host in `aur-local`), else a
    // port nobody listens on; pacman's database and the Loja are of this runtime folder too
    if let Ok(host) = std::fs::read_to_string(runtime_dir.join("aur-local")) {
        args.push(format!("KOEMA_PAINEL_AUR={}", host.trim()));
    }
    args.push(format!("KOEMA_PAINEL_PACMAN={}", runtime_dir.join("pacman-local").display()));
    args.push(format!("KOEMA_PAINEL_LOJA={}", runtime_dir.join("loja").display()));
    // the folder that says it is the live session (none, unless the test makes it)
    args.push(format!(
        "KOEMA_LIVE_SESSION={}",
        runtime_dir.join("archiso").display()
    ));
    // CUPS' socket of this runtime folder (nothing on it, unless the test starts the fake): never
    // the machine's CUPS
    args.push(format!(
        "KOEMA_CUPS_SOCKET={}",
        runtime_dir.join("cups.sock").display()
    ));
    // the Sobre page reads this folder for `/` (none, unless the test writes it): never the machine's
    args.push(format!(
        "KOEMA_SOBRE_ROOT={}",
        runtime_dir.join("sobre").display()
    ));
    // and a disk that exists nowhere (500 GB, 120 GB free), never the size of this machine's
    args.push("KOEMA_SOBRE_DISK=500000000000,120000000000".to_owned());
    // the private sound server of this runtime folder, started by the test or nowhere: never
    // the user's sound
    let runtime = runtime_dir.file_name().unwrap().to_str().unwrap();
    args.push(format!("PULSE_SERVER={}", private_sound::address(runtime)));
    args.push(format!(
        "XDG_CONFIG_HOME={}",
        runtime_dir.join("config").display()
    ));
    args.push(format!("XDG_DATA_HOME={}", runtime_dir.join("data").display()));
    // the Aplicativos padrão page reads the apps of the data folders and the system's defaults:
    // none of this machine's, a private `share` (only where a test makes one) and no `/etc/xdg`
    // (the icon themes of the system are linked into it: the apps are invented, the icons are not)
    let share = runtime_dir.join("share");
    if share.is_dir() {
        let _ = std::os::unix::fs::symlink("/usr/share/icons", share.join("icons"));
        args.push(format!("XDG_DATA_DIRS={}", share.display()));
    }
    args.push(format!(
        "XDG_CONFIG_DIRS={}",
        runtime_dir.join("config-dirs").display()
    ));
    // nor the user's home, caches or state
    let home = runtime_dir.join("home");
    args.push(format!("HOME={}", home.display()));
    // one cache for every test, kept warm: a cold shader cache slows each start
    let cache = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache");
    args.push(format!("XDG_CACHE_HOME={}", cache.display()));
    args.push(format!("XDG_STATE_HOME={}", home.join(".local/state").display()));
    // the registry of XKB by its own names, whatever the language of the machine: the Painel's
    // own texts are Portuguese in the source
    args.push("LC_ALL=C.UTF-8".to_owned());
    // how long it waits for an answer to "Manter esta configuração?", where a test writes it: the
    // 15 s of the real session can run out under load before the test looks at the question
    if let Ok(secs) = std::fs::read_to_string(runtime_dir.join("confirmation-secs")) {
        args.push(format!("KOEMA_CONFIRMATION_SECS={}", secs.trim()));
    }
    // where the preview of the Animações page is held still, for a picture, where a test writes it
    if let Ok(ms) = std::fs::read_to_string(runtime_dir.join("motion-preview-at")) {
        args.push(format!("KOEMA_MOTION_PREVIEW_AT={}", ms.trim()));
    }
    // the time the calendar takes for now, where a test writes it
    if let Ok(at) = std::fs::read_to_string(runtime_dir.join("calendar-now")) {
        args.push(format!("KOEMA_CALENDAR_NOW={}", at.trim()));
    }
    // what it shows is read only by a test that has a bus for it
    match seen {
        Some(seen) => {
            args.push("GTK_A11Y=atspi".to_owned());
            args.push(format!("AT_SPI_BUS_ADDRESS={}", seen.address()));
        }
        None => args.push("GTK_A11Y=none".to_owned()),
    }
    // the accessibility of a session of another kind, where a test writes it: these variables alone
    if let Ok(own) = std::fs::read_to_string(runtime_dir.join("accessibility")) {
        args.truncate(args.iter().position(|arg| arg.starts_with("GTK_A11Y=")).unwrap());
        args.extend(own.lines().map(str::to_owned));
    }
    args.push("GSETTINGS_BACKEND=memory".to_owned());
    // a test that runs outside the Koema's session (the window mode) writes its desktop here
    let desktop = std::fs::read_to_string(runtime_dir.join("desktop")).unwrap_or("Koema".to_owned());
    args.push(format!("XDG_CURRENT_DESKTOP={}", desktop.trim()));
    // the English catalogues a test built (see `english_locale`): the Painel in English
    if let Ok(dir) = std::fs::read_to_string(runtime_dir.join("english-locale")) {
        args.push(format!("KOEMA_LOCALE_DIR={}", dir.trim()));
        // the language of the process: English unless the test says another
        let lc_all = std::fs::read_to_string(runtime_dir.join("locale-lc-all"));
        args.push(format!(
            "LC_ALL={}",
            lc_all.as_deref().unwrap_or("en_US.UTF-8").trim()
        ));
    }
    // the language of the catalogues under a locale the machine has (glibc reads `LANGUAGE` under
    // any locale but C): a Spanish test that needs no Spanish locale
    if let Ok(language) = std::fs::read_to_string(runtime_dir.join("locale-language")) {
        args.push(format!("LANGUAGE={}", language.trim()));
    }
    // the disk that a test holds, where it writes its variables
    if let Ok(disk) = std::fs::read_to_string(runtime_dir.join("slow-disk")) {
        args.extend(disk.lines().map(str::to_owned));
    }
    // what a test wants the Painel started with besides the folder (word by word, unquoted)
    let extra = std::fs::read_to_string(runtime_dir.join("painel-args")).unwrap_or_default();
    args.push(format!("KOEMA_PAINEL_ARGS={}", extra.trim()));
    args.push("sh".to_owned());
    args.push("-c".to_owned());
    args.push(r#"exec "$0" --config-dir "$1" $KOEMA_PAINEL_ARGS 2>"$2""#.to_owned());
    // by another name, if the test links it so: GTK tells it as the app's, and to the Barra it is another
    let renamed = runtime_dir.join("outro-programa");
    let program = if renamed.exists() { renamed } else { env!("CARGO_BIN_EXE_koema-painel").into() };
    args.push(program.display().to_string());
    args.push(config.display().to_string());
    args.push(log.display().to_string());
    let mut command = Command::new("env");
    command.args(args).stdin(Stdio::from(OwnedFd::from(client_end)));
    let child = koema_comp::spawn::own_open_files(&mut command).spawn_tied().unwrap();
    Painel {
        child,
        ended: None,
        socket,
        asking: Vec::new(),
        shell: None,
    }
}

/// [`painel`], for a test whose own Painel has that name.
fn painel_process(
    koema_comp: &mut KoemaComp,
    runtime_dir: &Path,
    config: &Path,
    log: &Path,
    inside: bool,
    seen: Option<&Seen>,
) -> Painel {
    painel(koema_comp, runtime_dir, config, log, inside, seen)
}

/// `name` none of the shell's tests uses: they share Cargo's test directory, and each run
/// empties the folder of its name first.
fn runtime_dir(name: &str) -> PathBuf {
    short_dir::folder(&format!("runtime-{name}"))
}

/// The text of `config`'s three files.
fn files(config: &Path) -> [String; 3] {
    ["appearance.toml", "shell.toml", "koema-comp.toml"]
        .map(|file| std::fs::read_to_string(config.join(file)).unwrap_or_default())
}

#[test]
fn every_page_is_walked_and_changed_from_the_keyboard_without_an_error() {
    let runtime_dir = runtime_dir("painel-todas");
    let config = runtime_dir.join("config/koema");
    std::fs::create_dir_all(&config).unwrap();
    let log = runtime_dir.join("painel.log");
    let mut koema_comp = KoemaComp::new();
    let mut painel = painel(&mut koema_comp, &runtime_dir, &config, &log, false, None);
    koema_comp.run_until(&mut painel, &log, "the Painel's window with the keyboard", |k| {
        k.a_window_has_the_keyboard()
    });
    // its pages built and drawn
    koema_comp.wait(&mut painel, Duration::from_secs(2));

    // each page by the search, which selects it in the sidebar too, then a key on the control
    // the search led to; never a button that opens something (a file, the Temas' folder, the
    // image or colour dialog)
    // (the arrows move between the cards, Shift+Tab inside one)
    let steps: [(&str, &[&[u32]]); 11] = [
        ("como a imagem ocupa", &[&[SPACE], &[DOWN], &[ENTER]]),
        ("estilo calendario", &[&[TAB], &[SPACE]]),
        ("relogio", &[&[SPACE], &[DOWN], &[ENTER]]),
        ("forca do desfoque", &[&[HOME]]),
        ("atraso da repeticao", &[&[END]]),
        ("rolagem natural do mouse", &[&[SPACE]]),
        ("apertar e soltar super", &[&[SPACE]]),
        ("sombra das janelas", &[&[SPACE]]),
        ("largura da borda", &[&[END]]),
        ("qualidade dos efeitos", &[&[RIGHT], &[SPACE]]),
        ("nivel das animacoes", &[&[RIGHT], &[SPACE]]),
    ];
    for (search, keys) in steps {
        let before = files(&config);
        koema_comp.chord(&mut painel, &[CTRL, F]);
        koema_comp.type_text(&mut painel, search);
        koema_comp.type_key(&mut painel, ENTER);
        for &chord in keys {
            // the control a moment to take the keyboard, or its popup to open
            koema_comp.wait(&mut painel, Duration::from_millis(300));
            koema_comp.chord(&mut painel, chord);
        }
        koema_comp.run_until(
            &mut painel,
            &log,
            &format!("a file changed by {search:?}"),
            |_| files(&config) != before,
        );
    }
    // Monitores: its page needs Koema Comp's answers, which this Painel has no channel to ask
    let before = files(&config);
    koema_comp.chord(&mut painel, &[CTRL, F]);
    koema_comp.type_text(&mut painel, "monitores");
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    koema_comp.type_key(&mut painel, ESC);
    koema_comp.wait(&mut painel, Duration::from_millis(300));
    assert_eq!(files(&config), before, "only walked");

    assert_eq!(painel.ended, None, "the same Painel throughout");
    let [appearance, shell, koema_comp_toml] = files(&config);
    assert!(appearance.contains("mode = \"fit\""), "{appearance}");
    assert!(appearance.contains("level = \"reduced\""), "{appearance}");
    for key in ["theme", "clock", "blur_strength"] {
        assert!(shell.contains(key), "{key} in:\n{shell}");
    }
    for key in [
        "shadow",
        "border_width",
        "repeat_delay",
        "natural_scroll",
        "super_tap",
        "quality",
    ] {
        assert!(koema_comp_toml.contains(key), "{key} in:\n{koema_comp_toml}");
    }
    let log = std::fs::read_to_string(&log).unwrap();
    let errors: Vec<_> = log
        .lines()
        .filter(|line| line.contains("panicked") || line.contains("CRITICAL"))
        .collect();
    assert!(errors.is_empty(), "the Painel's log:\n{log}");
}

/// A Painel open on a folder of its own with the keyboard on its window, after `prepare` put
/// what it needs in the runtime folder; its configuration folder and its log.
fn open(name: &str, prepare: impl FnOnce(&Path)) -> (KoemaComp, Painel, PathBuf, PathBuf) {
    open_where(name, false, None, prepare)
}

/// [`open`] inside Koema Comp, with what the Painel shows read through a bus of the test's.
fn open_seen(name: &str, prepare: impl FnOnce(&Path)) -> (KoemaComp, Painel, PathBuf, Seen) {
    let seen = Seen::start(name);
    let (koema_comp, painel, config, _) = open_where(name, true, Some(&seen), prepare);
    (koema_comp, painel, config, seen)
}

/// [`open`], `inside` Koema Comp or as outside it (see [`painel`]).
fn open_where(
    name: &str,
    inside: bool,
    seen: Option<&Seen>,
    prepare: impl FnOnce(&Path),
) -> (KoemaComp, Painel, PathBuf, PathBuf) {
    let runtime_dir = runtime_dir(name);
    let config = runtime_dir.join("config/koema");
    std::fs::create_dir_all(&config).unwrap();
    prepare(&runtime_dir);
    let log = runtime_dir.join("painel.log");
    let mut koema_comp = KoemaComp::new();
    // as `koema-comp` started without `--session`: the window mode, with Alt for the shortcuts
    koema_comp.state.window_mode = inside;
    let mut painel = painel(&mut koema_comp, &runtime_dir, &config, &log, inside, seen);
    koema_comp.run_until(&mut painel, &log, "the Painel's window with the keyboard", |k| {
        k.a_window_has_the_keyboard()
    });
    koema_comp.wait(&mut painel, Duration::from_secs(2));
    (koema_comp, painel, config, log)
}

/// The Painel the tests start has a home of its own, and its caches and state there: nothing of
/// the user's home reaches it or is written to.
#[test]
fn the_painel_started_by_the_tests_has_a_home_of_its_own() {
    let (_koema_comp, painel, config, _) = open("painel-home", |_| {});
    let environ = std::fs::read(format!("/proc/{}/environ", painel.child.id())).unwrap();
    let var = |name: &str| {
        let prefix = format!("{name}=");
        (environ.split(|&b| b == 0))
            .find_map(|var| var.strip_prefix(prefix.as_bytes()))
            .map(|value| PathBuf::from(String::from_utf8_lossy(value).into_owned()))
    };
    let home = config.parent().unwrap().parent().unwrap().join("home");
    assert_eq!(var("HOME"), Some(home.clone()));
    let cache = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache");
    assert_eq!(var("XDG_CACHE_HOME"), Some(cache));
    assert_eq!(var("XDG_STATE_HOME"), Some(home.join(".local/state")));
    // the password is changed by a fake of this runtime folder, never by the machine's `passwd`
    let runtime_dir = config.parent().unwrap().parent().unwrap();
    assert_eq!(var("KOEMA_PASSWD"), Some(runtime_dir.join("passwd")));
    assert_eq!(var("KOEMA_PACMAN_CONF"), Some(runtime_dir.join("pacman.conf")));
    // the Atualizações page's Flatpak helper and processes are of this folder, and the forges are
    // not the real ones (no `KOEMA_PAINEL_REDE_LOCAL` unless a test starts its own server)
    assert_eq!(var("KOEMA_PAINEL_FLATPAK"), Some(runtime_dir.join("flatpak-ajudante")));
    assert_eq!(var("KOEMA_PAINEL_PROC"), Some(runtime_dir.join("proc")));
    assert_eq!(var("KOEMA_PAINEL_KERNEL"), Some(runtime_dir.join("kernel")));
    assert_eq!(var("KOEMA_PAINEL_REDE_LOCAL"), None);
    assert_eq!(var("KOEMA_PAINEL_AUR"), None);
    assert_eq!(var("KOEMA_PAINEL_PACMAN"), Some(runtime_dir.join("pacman-local")));
    assert_eq!(var("KOEMA_PAINEL_LOJA"), Some(runtime_dir.join("loja")));
    assert_eq!(var("XDG_DATA_HOME"), Some(runtime_dir.join("data")));
    assert_eq!(
        var("KOEMA_AUTOLOGIN_HELPER"),
        Some(runtime_dir.join("autologin-helper"))
    );
    assert_eq!(
        var("KOEMA_GREETD_CONFIG"),
        Some(runtime_dir.join("greetd/koemaos.toml"))
    );
}

impl KoemaComp {
    /// Presses `chord` once the Painel has drawn all that came before, then runs Koema Comp until
    /// `file` is no longer `before`, or for [`TIMEOUT`]; gives the file then. (A write that a loaded
    /// machine does after a few seconds is waited for, not given up on: the Painel saves after its
    /// own debounce, on the same cores as everything else.)
    fn change(&mut self, painel: &mut Painel, chord: &[u32], file: &Path, before: &str) -> String {
        self.until_still(painel, Duration::from_millis(150), Duration::from_secs(2));
        self.chord(painel, chord);
        let until = Instant::now() + TIMEOUT;
        while std::fs::read_to_string(file).unwrap_or_default() == before && Instant::now() < until {
            self.wait(painel, Duration::from_millis(50));
        }
        // and the Painel's own reload of the file it watches, after the save settles
        self.wait(painel, Duration::from_millis(500));
        std::fs::read_to_string(file).unwrap_or_default()
    }
}

impl KoemaComp {
    /// `file` once it is there and `is` holds of it, which must come: called by [`saved!`], which says
    /// `expected`. What was just chosen is on the screen before it is on the disk: the pages show the
    /// file with the changes that wait, and a thread writes them.
    #[track_caller]
    fn saved(&mut self, painel: &mut Painel, file: &Path, expected: &str, is: impl Fn(&str) -> bool) -> String {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let now = std::fs::read_to_string(file);
            if let Ok(text) = &now
                && is(text)
            {
                return text.clone();
            }
            assert!(
                Instant::now() < deadline && painel.ended.is_none(),
                "{} is not as chosen within {TIMEOUT:?}; Painel {:?}\nexpected: {expected}\nit has: {now:?}",
                file.display(),
                painel.ended,
            );
            self.turn(painel);
            thread::sleep(Duration::from_millis(5)); // pacing only
        }
    }
}

/// Review, item 8: moving a pinned app keeps the keyboard on the list, so the next key moves it
/// again, after the Painel read the file it wrote.
#[test]
fn the_keyboard_stays_on_the_pinned_apps_after_a_move() {
    let apps = ["koema-test-alfa", "koema-test-beta", "koema-test-gama"];
    let (mut koema_comp, mut painel, config, _) = open("painel-fixados", |runtime_dir| {
        let applications = runtime_dir.join("data/applications");
        std::fs::create_dir_all(&applications).unwrap();
        for app in apps {
            let entry = format!("[Desktop Entry]\nType=Application\nName={app}\nExec=true\n");
            std::fs::write(applications.join(format!("{app}.desktop")), entry).unwrap();
        }
        let ids: Vec<String> = apps.iter().map(|app| format!("{app}.desktop")).collect();
        koema_shell::pinned::write(&runtime_dir.join("config/koema"), &ids).unwrap();
    });
    let file = config.join(koema_shell::pinned::FILE);
    let order = |text: &str| -> Vec<usize> {
        let mut found: Vec<_> = (0..apps.len())
            .filter_map(|i| text.find(apps[i]).map(|at| (at, i)))
            .collect();
        found.sort();
        found.into_iter().map(|(_, i)| i).collect()
    };
    let before = std::fs::read_to_string(&file).unwrap();
    koema_comp.chord(&mut painel, &[CTRL, F]);
    koema_comp.type_text(&mut painel, "aplicativos fixados");
    koema_comp.type_key(&mut painel, ENTER);
    // the first app's Mover para baixo
    let once = koema_comp.change(&mut painel, &[SPACE], &file, &before);
    assert_eq!(order(&once), [1, 0, 2], "{once}");
    let twice = koema_comp.change(&mut painel, &[SPACE], &file, &once);
    assert_eq!(
        order(&twice),
        [1, 2, 0],
        "the moved app's button still has the keyboard:\n{twice}"
    );
}

/// Review, item 7: a page chosen in the sidebar ends the search typed before, so what is typed
/// next is a search of its own.
#[test]
fn a_page_chosen_in_the_sidebar_ends_the_search() {
    let (mut koema_comp, mut painel, config, _) = open("sidebar", |_| {});
    koema_comp.chord(&mut painel, &[CTRL, F]);
    koema_comp.type_text(&mut painel, "zzzz");
    // nothing found: the list the arrow moves in is the sidebar's
    for chord in [&[TAB][..], &[DOWN]] {
        koema_comp.wait(&mut painel, Duration::from_millis(300));
        koema_comp.chord(&mut painel, chord);
    }
    // typed with the sidebar's row focused, through the search's key capture, which adds to
    // the text there
    koema_comp.wait(&mut painel, Duration::from_millis(300));
    koema_comp.type_text(&mut painel, "sombra das janelas");
    // Enter at once, before the search's own delay: the search took the keyboard with the
    // first key, or Enter would go to the sidebar's row (seen on a loaded machine)
    koema_comp.type_key(&mut painel, ENTER);
    let file = config.join("koema-comp.toml");
    let shadow = koema_comp.change(&mut painel, &[SPACE], &file, "");
    assert!(shadow.contains("shadow = false"), "{shadow}");
}

/// Tab leaves the sidebar in one step, to the chosen page, in a wide and in a narrow window, and
/// Shift+Tab comes back to the chosen row. GTK's list walked Tab row by row and chose each, so the
/// page changed under the keyboard and only the last page's controls were ever reached.
#[test]
fn tab_goes_from_the_sidebar_to_the_chosen_page_without_changing_it() {
    let (mut koema_comp, mut painel, _, seen) = open_seen("sidebar-tab", |_| {});
    let chosen = |page: &seen::Screen| {
        (page.nodes().iter())
            .find(|node| node.role == "list item" && node.chosen)
            .map(|node| node.name.clone())
    };
    let focused = |page: &seen::Screen| {
        (page.nodes().iter())
            .find(|node| node.focused)
            .map(|node| (node.role.clone(), node.name.clone()))
    };
    for narrow in [false, true] {
        if narrow {
            koema_comp.narrow(&mut painel);
        }
        let page = koema_comp.read(&mut painel, &seen);
        let first = chosen(&page).expect("a page chosen");
        koema_comp.tab_until(&mut painel, &seen, &[TAB], "list item", &first);
        koema_comp.chord(&mut painel, &[TAB]);
        let page = koema_comp.until(&mut painel, &seen, "the keyboard out of the sidebar", |page| {
            focused(page).is_some_and(|(role, _)| role != "list item")
        });
        assert_eq!(
            chosen(&page),
            Some(first.clone()),
            "narrow: {narrow}\n{}",
            page.dump()
        );
        koema_comp.chord(&mut painel, &[SHIFT, TAB]);
        let page = koema_comp.until(&mut painel, &seen, "back in the sidebar", |page| {
            focused(page).is_some_and(|(role, _)| role == "list item")
        });
        assert_eq!(
            focused(&page),
            Some(("list item".to_owned(), first.clone())),
            "narrow: {narrow}\n{}",
            page.dump()
        );
        assert_eq!(chosen(&page), Some(first), "narrow: {narrow}");
    }
}

/// Trocar o layout do teclado nos aplicativos: with the French layout in force
/// the recorder writes the key as that layout has it, and Koema Comp then acts by that key.
#[test]
fn a_combination_recorded_in_another_layout_is_written_as_that_layout_types_it_and_acts() {
    let layouts = "[keyboard]\nlayouts = [{ layout = \"us\" }, { layout = \"fr\" }]\n";
    let (mut koema_comp, mut painel, config, _) = open_where("recorder-fr", true, None, |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/koema-comp.toml"), layouts).unwrap();
    });
    let file = config.join("koema-comp.toml");
    koema_comp.state.load_config(&config);
    // the search typed in the first layout, the one `type_text` knows
    koema_comp.chord(&mut painel, &[CTRL, F]);
    koema_comp.type_text(&mut painel, "nova area de trabalho");
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.wait(&mut painel, Duration::from_millis(300));
    koema_comp.state.switch_layout();
    // the recorder's button, then Alt and the key of the digit 1, which is & in French
    koema_comp.type_key(&mut painel, SPACE);
    let written = koema_comp.change(&mut painel, &[ALT, KEY_1], &file, layouts);
    // the window mode's own key, Alt, is written as Mod
    assert!(written.contains("new_workspace = \"Mod+ampersand\""), "{written}");

    koema_comp.state.load_config(&config);
    let areas = |k: &KoemaComp| k.state.workspaces[&k.outputs[0]].list.len();
    let before = areas(&koema_comp);
    koema_comp.chord(&mut painel, &[ALT, KEY_1]);
    assert_eq!(
        areas(&koema_comp),
        before + 1,
        "Alt and that key make an Área de Trabalho"
    );
}

/// The keyboard of `config`'s koema-comp.toml: its layouts by name, its options, its repeat rate.
fn keyboard(config: &Path) -> (Vec<String>, Vec<String>, u32) {
    let read = koema_config::load(config, &koema_config::koema_comp::KoemaComp::default());
    assert_eq!(read.errors, vec![], "the file the Painel wrote");
    let keyboard = read.config.keyboard;
    let layouts = keyboard
        .layouts
        .into_iter()
        .map(|l| format!("{}{}", l.layout, l.variant))
        .collect();
    (layouts, keyboard.options, keyboard.repeat_rate)
}

/// Teclado no Painel, what of it reaches the file: layouts found by the card's
/// search, chosen, moved and taken out, an XKB option chosen, and the repeat rate at its lowest.
#[test]
fn layouts_and_an_option_are_chosen_moved_and_taken_out_from_the_keyboard() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("teclado", |_| {});
    let file = config.join("koema-comp.toml");
    let read = || std::fs::read_to_string(&file).unwrap_or_default();
    // found by `search` in the search of the card `card`, then Tab to the first result, `found`,
    // and Enter, each key once the Painel shows what the one before did
    let add = |koema_comp: &mut KoemaComp, painel: &mut Painel, card: &str, search: &str, found: &str| {
        koema_comp.focus_on(painel, &seen, &format!("Buscar para acrescentar: {card}"));
        koema_comp.type_text(painel, search);
        // after the search's own delay
        koema_comp.until(painel, &seen, &format!("{found:?} found"), |page| {
            page.says(found)
        });
        koema_comp.type_key(painel, TAB);
        // a result's row has no name of its own: its label, right after it, has
        koema_comp.until(painel, &seen, &format!("the keyboard on {found:?}"), |page| {
            let nodes = page.nodes();
            (nodes.iter().enumerate()).any(|(i, row)| {
                row.focused && row.role == "list item" && nodes.get(i + 1).is_some_and(|l| l.name == found)
            })
        });
        koema_comp.change(painel, &[ENTER], &file, &read());
    };
    let layouts = "Layouts do teclado";
    koema_comp.go(&mut painel, &seen, "layouts do teclado");
    add(
        &mut koema_comp,
        &mut painel,
        layouts,
        "portuguese brazil",
        "Portuguese (Brazil)",
    );
    assert_eq!(keyboard(&config).0, ["br"]);
    // the keyboard is back on the search
    // a name no other layout or variant has
    add(&mut koema_comp, &mut painel, layouts, "dhivehi", "Dhivehi");
    assert_eq!(keyboard(&config).0, ["br", "mv"]);

    // back from the search: the last layout's Tirar da lista, then its Mover para cima
    koema_comp.back_to(&mut painel, &seen, "button", "Mover para cima: Dhivehi");
    koema_comp.change(&mut painel, &[SPACE], &file, &read());
    assert_eq!(keyboard(&config).0, ["mv", "br"]);
    // the keyboard stayed on the moved layout, now the first: on to its Tirar da lista
    koema_comp.focus_on(&mut painel, &seen, "Mover para baixo: Dhivehi");
    koema_comp.tab_to(&mut painel, &seen, "button", "Tirar da lista: Dhivehi");
    koema_comp.change(&mut painel, &[SPACE], &file, &read());
    assert_eq!(keyboard(&config).0, ["br"]);

    koema_comp.go(&mut painel, &seen, "opcoes do teclado");
    let caps = "Caps Lock behavior: Make Caps Lock an additional Esc";
    add(
        &mut koema_comp,
        &mut painel,
        "Opções do teclado",
        "make caps lock an additional esc",
        caps,
    );
    assert_eq!(keyboard(&config).1, ["caps:escape"]);

    koema_comp.go(&mut painel, &seen, "velocidade da repeticao");
    let before = read();
    koema_comp.change(&mut painel, &[HOME], &file, &before);
    assert_eq!(
        keyboard(&config),
        (vec!["br".into()], vec!["caps:escape".into()], 1)
    );
}

/// Teclado no Painel, its last items, as far as the keyboard alone gets: an
/// option dimmed for a reason other than its file still goes back to its default by its card's
/// button, which takes its key out. Outside Koema Comp, where only the touchpad's options are
/// dimmed: in the window mode, with the mouse's dimmed too, no key tried here reached the button.
#[test]
fn a_dimmed_option_written_in_the_file_goes_back_to_its_default_by_its_button() {
    let written = "[touchpad]\nspeed = 0.5\n";
    let (mut koema_comp, mut painel, config, _) = open("touchpad", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/koema-comp.toml"), written).unwrap();
    });
    let file = config.join("koema-comp.toml");
    koema_comp.chord(&mut painel, &[CTRL, F]);
    // the search to the dimmed option itself left the keyboard off its card, so by the card
    // before: the mouse's last option, then on to the next button that takes the keyboard, the
    // touchpad speed's Voltar ao padrão
    koema_comp.type_text(&mut painel, "mouse para canhotos");
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.wait(&mut painel, Duration::from_millis(300));
    koema_comp.type_key(&mut painel, TAB);
    let after = koema_comp.change(&mut painel, &[SPACE], &file, written);
    assert!(!after.contains("speed"), "{after}");
}

impl KoemaComp {
    /// The option `search` finds first, with the keyboard on its control: each key once the
    /// Painel shows the one before took effect, never after a pause that a loaded machine
    /// outlasts.
    fn go(&mut self, painel: &mut Painel, seen: &Seen, search: &str) {
        self.search(painel, seen, search);
        // where it lands may be no node of the tree's, as a page's own place
        let what = format!("the keyboard off the search for {search:?}");
        self.until(painel, seen, &what, |page| {
            !page
                .find("search box", SEARCH)
                .is_some_and(|search| search.focused)
        });
    }

    /// Presses the button named `name` once the Painel shows one, and gives it the time a person
    /// takes before the next.
    fn press_button(&mut self, painel: &mut Painel, seen: &Seen, name: &str) {
        self.press_button_where(painel, seen, |button| button == name);
    }

    fn press_button_where(&mut self, painel: &mut Painel, seen: &Seen, named: impl Fn(&str) -> bool) {
        let found = |page: &seen::Screen| page.all("button").iter().find(|b| named(&b.name)).map(|b| (*b).clone());
        let page = self.until(painel, seen, "the button", |page| found(page).is_some());
        seen.click(&found(&page).unwrap());
        self.wait(painel, Duration::from_millis(300));
    }

    /// `search` typed in the Painel's search once it has the keyboard, then Enter: for a page
    /// whose options are all dimmed, where the keyboard stays on the search.
    fn search(&mut self, painel: &mut Painel, seen: &Seen, search: &str) {
        self.chord(painel, &[CTRL, F]);
        self.focus_on(painel, seen, SEARCH);
        self.type_text(painel, search);
        self.type_key(painel, ENTER);
    }

    /// Presses each of `to` in turn, each once the Painel has drawn what the one before did, then
    /// `last`, and gives `file` as it is once it changed, or after a while.
    fn press(&mut self, painel: &mut Painel, to: &[&[u32]], last: &[u32], file: &Path) -> String {
        for chord in to {
            let before = self.painel_pictures();
            self.chord(painel, chord);
            self.until_drawn(painel, before, Duration::from_secs(2));
            // quiet for longer than the Painel keeps a change before it writes it (100 ms) and
            // reads it again: the write of a slider's step is in the file by then, and what the
            // next key does is to that file, not to the one before
            self.until_still(painel, Duration::from_millis(250), Duration::from_secs(3));
        }
        let before = std::fs::read_to_string(file).unwrap_or_default();
        self.change(painel, last, file, &before)
    }
}

/// What the recorder's button of the action `title` says, and whether its Voltar ao padrão is lit;
/// `None` unless its card has its three buttons.
fn shown(page: &seen::Screen, title: &str) -> Option<(String, bool)> {
    let card = page.holding("group", title);
    // Voltar ao padrão (beside the name, first in the line), the recorder, Deixar sem atalho
    let [reset, recorder, _] = card.names("button")[..] else {
        return None;
    };
    Some((recorder.to_owned(), card.find("button", reset)?.sensitive))
}

impl KoemaComp {
    /// Runs Koema Comp until the recorder of the action `title` says `keys` and, when `lit` is
    /// given, its Voltar ao padrão is lit or not as it says.
    fn shows(&mut self, painel: &mut Painel, seen: &Seen, title: &str, keys: &str, lit: Option<bool>) {
        let what = format!("{title}: {keys}, Voltar ao padrão lit {lit:?}");
        self.until(painel, seen, &what, |page| {
            shown(page, title)
                .is_some_and(|(shown, reset)| shown == keys && lit.is_none_or(|lit| lit == reset))
        });
    }
}

const WAITING: &str = "Aperte a combinação… (Esc cancela)";

/// Atalhos e o gravador de atalho, the actions: inside Koema Comp in the window
/// mode, an action is given another combination, takes one from another action, is left
/// without one, and goes back to its default alone and with all the others; at each step, what
/// the file has and what the Painel shows.
#[test]
fn an_action_is_recorded_takes_anothers_keys_is_left_without_and_goes_back() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("atalhos", |_| {});
    let file = config.join("koema-comp.toml");
    let pause = Duration::from_millis(400);

    // the page: the groups, each action with its combination in Alt, and why Alt
    koema_comp.go(&mut painel, &seen, "fechar a janela");
    let why = "No modo janela os atalhos usam Alt onde a sessão real usa Super";
    koema_comp.until(&mut painel, &seen, "the groups and why Alt", |page| {
        ["Aplicativos", "Janelas", "Áreas de Trabalho", "Teclado e sessão"]
            .iter()
            .all(|group| page.says(group))
            && page.names("label").iter().any(|label| label.starts_with(why))
    });
    koema_comp.shows(&mut painel, &seen, "Maximizar a janela", "Alt+Up", Some(false));
    koema_comp.shows(&mut painel, &seen, "Fechar a janela", "Alt+F4", Some(false));

    // the recorder waits, then shows what it recorded
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.wait(&mut painel, pause);
    koema_comp.shows(&mut painel, &seen, "Fechar a janela", WAITING, None);
    let text = koema_comp.press(&mut painel, &[], &[ALT, SHIFT, Q], &file);
    assert_eq!(text, "[shortcuts]\nclose_window = \"Mod+Shift+Q\"\n");
    koema_comp.shows(&mut painel, &seen, "Fechar a janela", "Alt+Shift+Q", Some(true));

    // Esc cancels; a letter alone is no combination, and the recorder goes on waiting
    koema_comp.go(&mut painel, &seen, "restaurar a janela");
    for (key, then) in [
        (SPACE, WAITING),
        (ESC, "Alt+Down"),
        (SPACE, WAITING),
        (A, WAITING),
        (ESC, "Alt+Down"),
    ] {
        koema_comp.type_key(&mut painel, key);
        koema_comp.wait(&mut painel, pause);
        koema_comp.shows(&mut painel, &seen, "Restaurar a janela", then, None);
    }
    koema_comp.restarts(&mut painel, &config, &seen);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text, "nothing recorded");
    koema_comp.go(&mut painel, &seen, "restaurar a janela");

    // a combination of Koema Comp's own: the recorder gets it, the Painel's window is not
    // maximized, and the Painel asks before taking it from the other action
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.wait(&mut painel, pause);
    koema_comp.chord(&mut painel, &[ALT, UP]);
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let window = koema_comp.state.focused_window();
    assert!(
        window.is_none_or(|window| !window.is_maximized()),
        "the recorder had Alt+Up"
    );
    let question = "A combinação Alt+Up já é de: Maximizar a janela.";
    koema_comp.until(
        &mut painel,
        &seen,
        "the question, Cancelar with the keyboard",
        |page| {
            page.says(question)
                && page
                    .find("button", "Cancelar")
                    .is_some_and(|cancel| cancel.focused)
                && page.find("button", "Trocar").is_some()
        },
    );
    // on to Trocar
    let text = koema_comp.press(&mut painel, &[&[TAB]], &[SPACE], &file);
    let taken =
        "[shortcuts]\nclose_window = \"Mod+Shift+Q\"\nmaximize_window = \"\"\nrestore_window = \"Mod+Up\"\n";
    assert_eq!(text, taken);
    koema_comp.shows(&mut painel, &seen, "Restaurar a janela", "Alt+Up", Some(true));
    koema_comp.shows(&mut painel, &seen, "Maximizar a janela", "Nenhum", Some(true));

    // Voltar ao padrão, before the recorder, beside the name: Maximizar's default is Restaurar's
    // now, so the Painel asks again; Cancelar, which has the keyboard, changes nothing
    koema_comp.go(&mut painel, &seen, "maximizar a janela");
    koema_comp.back_to(
        &mut painel,
        &seen,
        "button",
        "Voltar ao padrão: Maximizar a janela",
    );
    koema_comp.chord(&mut painel, &[SPACE]);
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let question = "A combinação Alt+Up já é de: Restaurar a janela.";
    koema_comp.until(&mut painel, &seen, question, |page| page.says(question));
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    koema_comp.until(&mut painel, &seen, "the question gone", |page| {
        !page.says(question)
    });
    koema_comp.shows(&mut painel, &seen, "Maximizar a janela", "Nenhum", None);
    koema_comp.restarts(&mut painel, &config, &seen);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), taken);

    // Deixar sem atalho, beside the recorder
    koema_comp.go(&mut painel, &seen, "abrir o terminal");
    let text = koema_comp.press(&mut painel, &[&[TAB]], &[SPACE], &file);
    assert_eq!(text, format!("{taken}open_terminal = \"\"\n"));
    koema_comp.shows(&mut painel, &seen, "Abrir o terminal", "Nenhum", Some(true));
    // its Voltar ao padrão: the default is nobody's, so no question
    koema_comp.go(&mut painel, &seen, "abrir o terminal");
    let text = koema_comp.press(&mut painel, &[&[SHIFT, TAB]], &[SPACE], &file);
    assert_eq!(text, taken);
    koema_comp.shows(&mut painel, &seen, "Abrir o terminal", "Alt+Return", Some(false));

    koema_comp.go(&mut painel, &seen, "brigarem");
    let text = koema_comp.press(&mut painel, &[], &[SPACE], &file);
    assert_eq!(text, "[shortcuts]\n", "every action back to its default");
    for (action, keys) in [
        ("Fechar a janela", "Alt+F4"),
        ("Maximizar a janela", "Alt+Up"),
        ("Restaurar a janela", "Alt+Down"),
    ] {
        koema_comp.shows(&mut painel, &seen, action, keys, Some(false));
    }

    // the terminal of the shortcuts: the system's own until one is chosen (the browser is the
    // Aplicativos padrão page's)
    let lists = [("Terminal dos atalhos", "Padrão: $TERMINAL, foot ou outro")];
    // dimmed in the window mode, with why and the way to the shortcut that opens the Menu
    let why = "Vale só na sessão real";
    let page = koema_comp.until(
        &mut painel,
        &seen,
        "the lists' defaults, Toque de Super dimmed",
        |page| {
            let tap = page.holding("group", "Toque de Super");
            (lists.iter()).all(|(list, default)| page.holding("group", list).names("combo box") == [*default])
                && tap
                    .find("switch", "Toque de Super")
                    .is_some_and(|tap| !tap.sensitive)
                && tap.names("label").iter().any(|label| label.starts_with(why))
        },
    );
    let tap = page.holding("group", "Toque de Super");
    seen.click(tap.find("button", "Ir até lá").expect("Ir até lá"));
    koema_comp.wait(&mut painel, pause);
    koema_comp.until(&mut painel, &seen, "the keyboard on Alt+S", |page| {
        let menu = page.holding("group", "Abrir o Menu Iniciar");
        menu.find("button", "Alt+S").is_some_and(|keys| keys.focused)
    });

    // a letter typed in the search shows the results in the page's place; taken out, the page
    // (a title of the page's groups tells them apart: the results name its options too)
    koema_comp.chord(&mut painel, &[CTRL, F]);
    koema_comp.type_text(&mut painel, "a");
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    koema_comp.until(&mut painel, &seen, "the results", |page| {
        page.says("Resultados da busca") && !page.says("Teclado e sessão")
    });
    koema_comp.type_key(&mut painel, BACKSPACE);
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    koema_comp.until(&mut painel, &seen, "the page back", |page| {
        !page.says("Resultados da busca") && page.says("Teclado e sessão")
    });
    assert_eq!(painel.ended, None);
}

/// Atalhos e o gravador de atalho, the user's own shortcuts: one is made in
/// its window, with its combination recorded and its command typed, then edited, then deleted;
/// and all of them go at once by the card's Voltar ao padrão, which asks first.
#[test]
fn a_shortcut_of_the_users_is_made_edited_and_deleted_and_all_go_at_once() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("seus-atalhos", |_| {});
    // runs Koema Comp until labels of the Painel's say each of `yes` and none of `no`, as the rows of
    // the card do
    let says = |koema_comp: &mut KoemaComp, painel: &mut Painel, yes: &[&str], no: &[&str]| {
        let what = format!("{yes:?} and none of {no:?}");
        koema_comp.until(painel, &seen, &what, |page| {
            yes.iter().all(|text| page.says(text)) && !no.iter().any(|text| page.says(text))
        })
    };
    let file = config.join("koema-comp.toml");
    // in the shortcut's window: the recorder, which says `shown` once it has `keys`, the command,
    // Cancelar, Gravar; each key once the Painel shows what the one before did
    let fill =
        |koema_comp: &mut KoemaComp, painel: &mut Painel, keys: Option<&[u32]>, shown: &str, command: &str| {
            if let Some(keys) = keys {
                koema_comp.focus_on(painel, &seen, "Gravar a combinação");
                koema_comp.type_key(painel, SPACE);
                koema_comp.focus_on(painel, &seen, "Aperte a combinação… (Esc cancela)");
                koema_comp.chord(painel, keys);
            }
            koema_comp.focus_on(painel, &seen, shown);
            koema_comp.type_key(painel, TAB);
            let page = koema_comp.focus_on(painel, &seen, "Comando");
            let field = (page.nodes().iter())
                .find(|node| node.focused && node.name == "Comando")
                .cloned()
                .unwrap();
            koema_comp.type_text(painel, command);
            // the whole command is in the field before the next key, not only on its way there
            let what = format!("{command:?} typed in the field");
            koema_comp.until(painel, &seen, &what, |_| seen.text(&field) == command);
            koema_comp.type_key(painel, TAB);
            koema_comp.focus_on(painel, &seen, "Cancelar");
            koema_comp.type_key(painel, TAB);
            koema_comp.focus_on(painel, &seen, "Gravar");
            let before = std::fs::read_to_string(&file).unwrap_or_default();
            koema_comp.change(painel, &[SPACE], &file, &before)
        };

    // with none yet, the card's first button is Novo atalho
    koema_comp.go(&mut painel, &seen, "seus atalhos");
    koema_comp.type_key(&mut painel, SPACE);
    let text = fill(
        &mut koema_comp,
        &mut painel,
        Some(&[CTRL, ALT, T]),
        "Alt+Ctrl+T",
        "konsole",
    );
    let made = |keys: &str, command: &str| {
        format!("\n[[shortcuts.custom]]\nkeys = \"{keys}\"\ncommand = [{command}]\n")
    };
    assert_eq!(
        text,
        format!("[shortcuts]\n{}", made("Mod+Ctrl+T", "\"konsole\""))
    );
    // and the shortcut's window closed
    let row = says(
        &mut koema_comp,
        &mut painel,
        &["Alt+Ctrl+T", "konsole"],
        &["Combinação"],
    );
    assert!(row.find("button", "Editar: konsole").is_some(), "{}", row.dump());

    // now the card's first button is the shortcut's Editar; the command typed takes the place
    // of the one there, selected
    koema_comp.go(&mut painel, &seen, "seus atalhos");
    koema_comp.type_key(&mut painel, SPACE);
    let text = fill(&mut koema_comp, &mut painel, None, "Alt+Ctrl+T", "konsole relogio");
    assert_eq!(
        text,
        format!("[shortcuts]\n{}", made("Mod+Ctrl+T", "\"konsole\", \"relogio\""))
    );
    says(&mut koema_comp, &mut painel, &["konsole relogio"], &["konsole"]);

    // Apagar, after Editar
    koema_comp.go(&mut painel, &seen, "seus atalhos");
    let text = koema_comp.press(&mut painel, &[&[TAB]], &[SPACE], &file);
    assert_eq!(text, "[shortcuts]\n", "deleted");
    says(&mut koema_comp, &mut painel, &[], &["Alt+Ctrl+T", "konsole relogio"]);

    // Abrir o terminal without its combination, which a shortcut of the user's then takes
    koema_comp.go(&mut painel, &seen, "abrir o terminal");
    koema_comp.press(&mut painel, &[&[TAB]], &[SPACE], &file);
    koema_comp.go(&mut painel, &seen, "seus atalhos");
    koema_comp.type_key(&mut painel, SPACE);
    let text = fill(
        &mut koema_comp,
        &mut painel,
        Some(&[ALT, ENTER]),
        "Alt+Return",
        "konsole",
    );
    let both = format!(
        "[shortcuts]\nopen_terminal = \"\"\n{}",
        made("Mod+Return", "\"konsole\"")
    );
    assert_eq!(text, both);
    says(&mut koema_comp, &mut painel, &["Alt+Return", "konsole"], &[]);

    // every action back is refused while that shortcut has a default: a message, closed by
    // its one button
    koema_comp.go(&mut painel, &seen, "brigarem");
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let why =
        "Alt+Return, de Abrir o terminal, é do atalho que roda konsole: mude ou apague antes aquele atalho.";
    let refused = "Os atalhos não voltaram ao padrão.";
    says(&mut koema_comp, &mut painel, &[refused, why], &[]);
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    says(&mut koema_comp, &mut painel, &[], &[refused]);
    koema_comp.restarts(&mut painel, &config, &seen);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), both, "refused");

    // the card's Voltar ao padrão, before the shortcut's Editar, asks; Cancelar has the keyboard
    koema_comp.go(&mut painel, &seen, "seus atalhos");
    for chord in [&[SHIFT, TAB][..], &[SPACE]] {
        koema_comp.chord(&mut painel, chord);
        koema_comp.wait(&mut painel, Duration::from_secs(1));
    }
    let question = "Apagar todos os seus atalhos?";
    koema_comp.until(
        &mut painel,
        &seen,
        "the question, Cancelar with the keyboard",
        |page| {
            page.says(question)
                && page
                    .find("button", "Cancelar")
                    .is_some_and(|cancel| cancel.focused)
                && page.find("button", "Apagar todos").is_some()
        },
    );
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    says(&mut koema_comp, &mut painel, &["Alt+Return"], &[question]);
    koema_comp.restarts(&mut painel, &config, &seen);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), both, "cancelled");
    koema_comp.go(&mut painel, &seen, "seus atalhos");
    koema_comp.chord(&mut painel, &[SHIFT, TAB]);
    koema_comp.wait(&mut painel, Duration::from_millis(300));
    koema_comp.type_key(&mut painel, SPACE);
    // Apagar todos, after Cancelar, once the question has the keyboard
    koema_comp.focus_on(&mut painel, &seen, "Cancelar");
    let text = koema_comp.press(&mut painel, &[&[TAB]], &[SPACE], &file);
    assert_eq!(text, "[shortcuts]\nopen_terminal = \"\"\n", "all deleted");
    says(&mut koema_comp, &mut painel, &[], &["Alt+Return"]);

    koema_comp.go(&mut painel, &seen, "brigarem");
    let text = koema_comp.press(&mut painel, &[], &[SPACE], &file);
    assert_eq!(text, "[shortcuts]\n", "and now every action goes back");
    assert_eq!(painel.ended, None);
}

/// Saved as an editor does, and as a command run by the user does: a new file renamed over the old.
fn save(file: &Path, text: &str) {
    let new = file.with_extension("novo");
    std::fs::write(&new, text).unwrap();
    std::fs::rename(new, file).unwrap();
}

/// `dump` without the lines of a clock to the second (`dd/mm/aaaa HH:MM:SS`, as the Data e hora page
/// shows, moving each second) and without the countdown of "Manter esta configuração?", in the three
/// languages (its seconds move each second too): two readings a second or more apart are never the same with them.
fn without_the_clock(dump: &str) -> String {
    const COUNTDOWN: [&str; 3] = [
        "a anterior volta em",
        "the previous one returns in",
        "se restaura la anterior en",
    ];
    let is_clock = |line: &str| {
        let Some(text) = line.strip_suffix('"') else {
            return false;
        };
        let tail = text.get(text.len().saturating_sub(19)..).unwrap_or("");
        tail.len() == 19
            && tail
                .chars()
                .map(|c| if c.is_ascii_digit() { '0' } else { c })
                .collect::<String>()
                == "00/00/0000 00:00:00"
    };
    dump.lines()
        .filter(|line| !is_clock(line) && !COUNTDOWN.iter().any(|text| line.contains(text)))
        .collect::<Vec<_>>()
        .join("\n")
}

impl KoemaComp {
    /// Runs Koema Comp until the Painel shows what `done` wants, and gives what it shows then.
    fn until(
        &mut self,
        painel: &mut Painel,
        seen: &Seen,
        what: &str,
        done: impl Fn(&seen::Screen) -> bool,
    ) -> seen::Screen {
        self.until_within(painel, seen, TIMEOUT, what, done)
    }

    /// What the Painel shows, read while Koema Comp runs: a Painel that asks Koema Comp meanwhile
    /// answers the reading only once answered.
    fn read(&mut self, painel: &mut Painel, seen: &Seen) -> seen::Screen {
        thread::scope(|scope| {
            let reading = scope.spawn(|| seen.screen());
            while !reading.is_finished() {
                self.turn(painel);
                thread::sleep(Duration::from_millis(5));
            }
            reading.join().unwrap()
        })
    }

    /// Runs Koema Comp until the keyboard is on what is named `name` in the Painel.
    fn focus_on(&mut self, painel: &mut Painel, seen: &Seen, name: &str) -> seen::Screen {
        self.until(painel, seen, &format!("the keyboard on {name:?}"), |page| {
            page.nodes().iter().any(|node| node.focused && node.name == name)
        })
    }

    /// [`until`](Self::until) on one reading, for what keeps changing by itself, as a countdown
    /// each second: two readings in a row, each up to a second or more on a loaded machine, would
    /// never be the same. Only for what no torn reading can show.
    fn until_once(
        &mut self,
        painel: &mut Painel,
        seen: &Seen,
        what: &str,
        done: impl Fn(&seen::Screen) -> bool,
    ) -> seen::Screen {
        // only bounds a hang: on a loaded machine one reading takes seconds
        let deadline = Instant::now() + TIMEOUT;
        loop {
            self.wait(painel, Duration::from_millis(200));
            let screen = self.read(painel, seen);
            if done(&screen) {
                return screen;
            }
            assert!(
                Instant::now() < deadline,
                "{what}: never shown, in\n{}",
                screen.dump()
            );
        }
    }

    /// [`until`](Self::until), for up to `long`.
    fn until_within(
        &mut self,
        painel: &mut Painel,
        seen: &Seen,
        long: Duration,
        what: &str,
        done: impl Fn(&seen::Screen) -> bool,
    ) -> seen::Screen {
        let deadline = Instant::now() + long;
        for tries in 1.. {
            self.wait(painel, Duration::from_millis(200));
            let screen = self.read(painel, seen);
            // a reading takes a round trip per node, 100 ms to 5 s in all (the Atalhos page, some
            // 440 nodes, on a loaded machine), and a change made meanwhile (as a click's, 250 ms
            // after it) tears it: old above, new below. So what is shown is taken only when a
            // second reading right after is the same; and a few tries are had whatever `long`
            // is, since one torn pair of long readings can use all of it.
            if done(&screen) {
                let again = self.read(painel, seen);
                if without_the_clock(&again.dump()) == without_the_clock(&screen.dump()) && done(&again) {
                    return again;
                }
            }
            assert!(
                Instant::now() < deadline || tries < 3,
                "{what}: never shown, the same on two readings in a row, in\n{}",
                screen.dump()
            );
        }
        unreachable!()
    }
}

/// Teclado no Painel, what the pages show: inside Koema Comp in the window mode,
/// the Teclado page follows the file as it is saved under it (layouts, a layout XKB lacks, a
/// value and a list that are not valid), and the Mouse e touchpad page is dimmed whole, with an
/// option written in the file still going back to its default by its button.
#[test]
fn the_teclado_and_mouse_pages_show_the_file_as_it_is_saved_under_them() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("teclado-visto", |_| {});
    let file = config.join("koema-comp.toml");

    koema_comp.go(&mut painel, &seen, "layouts do teclado");
    // with the name of the layout Koema Comp has in force
    let none = "Nenhum escolhido: vale o do sistema, agora ";
    let search = "Buscar para acrescentar: Layouts do teclado";
    koema_comp.until(&mut painel, &seen, "the layout in force, the search on", |page| {
        page.says("Dispositivos")
            && (page.names("label").iter())
                .any(|label| label.starts_with(none) && label.len() > none.len() + 1)
            && page
                .find("search box", search)
                .is_some_and(|search| search.sensitive)
    });

    // four layouts fill the list: the search is off
    let layouts = |variant: &str| {
        format!(
            "[keyboard]\nlayouts = [{{ layout = \"us\"{variant} }}, {{ layout = \"br\" }}, \
             {{ layout = \"fr\" }}, {{ layout = \"mv\" }}]\n"
        )
    };
    save(&file, &layouts(""));
    let page = koema_comp.until(&mut painel, &seen, "the four layouts", |page| {
        page.says("Dhivehi")
    });
    for name in ["English (US)", "Portuguese (Brazil)", "French"] {
        assert!(page.says(name), "{name} in\n{}", page.dump());
    }
    assert!(!page.find("search box", search).unwrap().sensitive, "full");
    // one taken out: the search is back
    seen.click(page.find("button", "Tirar da lista: Dhivehi").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "three layouts", |page| !page.says("Dhivehi"));
    assert!(page.find("search box", search).unwrap().sensitive);
    saved!(koema_comp, &mut painel, &file, |text| !text.contains("mv"));

    // a layout XKB lacks is marked, with what Koema Comp does with the list
    save(&file, &layouts(", variant = \"nao-existe\""));
    let unknown = "O XKB deste sistema não tem este layout: o Koema Comp recusa a lista e fica com a anterior.";
    koema_comp.until(&mut painel, &seen, "the layout marked", |page| page.says(unknown));

    // a value out of range says why on its card, which stays changeable
    save(&file, "[keyboard]\nrepeat_delay = 5\n");
    let invalid = "O valor no arquivo não vale:";
    let page = koema_comp.until(&mut painel, &seen, "the value that is not valid", |page| {
        page.names("label").iter().any(|label| label.starts_with(invalid))
    });
    let delay = page.holding("group", "Atraso da repetição");
    assert!(
        delay.find("slider", "Atraso da repetição").unwrap().sensitive,
        "{}",
        delay.dump()
    );
    assert!(
        delay
            .names("label")
            .contains(&"O valor no arquivo não vale: precisa ser um número inteiro de 100 a 2000"),
        "{}",
        delay.dump()
    );

    // a list that is not valid dims its card, which says why and leads to the file
    save(
        &file,
        "[keyboard]\nrepeat_delay = 5\noptions = [\"caps:escape\", 3]\n",
    );
    // (the tree does not say a list's card is dimmed: its button to the file tells)
    let leads = |page: &seen::Screen| page.find("button", "Abrir o arquivo").is_some();
    let page = koema_comp.until(&mut painel, &seen, "the list in error", leads);
    let why = "A lista no arquivo tem um erro e não é mudada aqui até ser corrigida:";
    let labels = page.names("label");
    assert!(
        labels.iter().any(|label| label.starts_with(why)),
        "{}",
        page.dump()
    );

    // the file gone: both cards as before
    std::fs::remove_file(&file).unwrap();
    let page = koema_comp.until(&mut painel, &seen, "the cards back", |page| !leads(page));
    assert!(!page.names("label").iter().any(|label| label.starts_with(invalid)));

    // the repeat delay at its end: its Voltar ao padrão lights
    koema_comp.go(&mut painel, &seen, "atraso da repeticao");
    let reset = "Voltar ao padrão: Atraso da repetição";
    koema_comp.until(&mut painel, &seen, "its Voltar ao padrão off", |page| {
        page.find("button", reset).is_some_and(|reset| !reset.sensitive)
    });
    koema_comp.press(&mut painel, &[], &[END], &file);
    koema_comp.until(&mut painel, &seen, "its Voltar ao padrão lit", |page| {
        page.find("button", reset).is_some_and(|reset| reset.sensitive)
    });

    // Mouse e touchpad, by the page's name: in the window mode every option is dimmed
    koema_comp.chord(&mut painel, &[CTRL, F]);
    koema_comp.type_text(&mut painel, "mouse e touchpad");
    koema_comp.type_key(&mut painel, ENTER);
    let speed = "Velocidade do touchpad";
    let page = koema_comp.until(&mut painel, &seen, "the page", |page| page.says(speed));
    let controls: Vec<_> = ["switch", "slider"]
        .into_iter()
        .flat_map(|role| page.all(role))
        .collect();
    assert!(
        controls.len() >= 8 && controls.iter().all(|control| !control.sensitive),
        "{}",
        page.dump()
    );
    // the page says why once, and each card keeps it for the screen reader and in its tip
    let why =
        "No modo janela o mouse e o touchpad são os da outra sessão: estas opções valem na sessão real.";
    let whys = page
        .names("label")
        .into_iter()
        .filter(|label| *label == why)
        .count();
    assert_eq!(whys, 1, "{}", page.dump());
    let cards = page.all("group");
    let told = cards
        .iter()
        .filter(|card| seen.description(card) == why)
        .count();
    assert_eq!(told, controls.len(), "{}", page.dump());

    // written in the file, it can still go back to its default, and stays dimmed
    save(&file, "[touchpad]\nspeed = 0.5\n");
    let reset = "Voltar ao padrão: Velocidade do touchpad";
    let lit = |page: &seen::Screen| page.find("button", reset).is_some_and(|reset| reset.sensitive);
    let page = koema_comp.until(&mut painel, &seen, "its Voltar ao padrão lit", lit);
    seen.click(page.find("button", reset).unwrap());
    let page = koema_comp.until(&mut painel, &seen, "its Voltar ao padrão off", |page| !lit(page));
    saved!(koema_comp, &mut painel, &file, |text| !text.contains("speed"));
    assert!(!page.find("slider", speed).unwrap().sensitive);
    assert_eq!(painel.ended, None);
}

/// Temas e Barra de Tarefas no Painel, what the pages show and write: inside
/// Koema Comp in the window mode, the Temas page lists the built-in Temas and the user's as they are
/// saved, each with its sample or its error, and writes the one chosen, by a click and by the
/// keyboard; the Barra de Tarefas page moves, takes out and brings back the pinned apps and
/// changes the clock, its drawn bar following. (That the bar on the screen follows these files is
/// Koema Shell's, in its own tests.)
#[test]
fn the_temas_and_barra_de_tarefas_pages_show_and_write_what_is_chosen() {
    let apps = ["koema-test-alfa", "koema-test-beta", "koema-test-gama"];
    let (mut koema_comp, mut painel, config, seen) = open_seen("temas", |runtime_dir| {
        let applications = runtime_dir.join("data/applications");
        std::fs::create_dir_all(&applications).unwrap();
        for app in apps {
            let entry = format!("[Desktop Entry]\nType=Application\nName={app}\nExec=true\n");
            std::fs::write(applications.join(format!("{app}.desktop")), entry).unwrap();
        }
        let ids: Vec<String> = apps.iter().map(|app| format!("{app}.desktop")).collect();
        koema_shell::pinned::write(&runtime_dir.join("config/koema"), &ids).unwrap();
        std::fs::create_dir_all(runtime_dir.join("config/koema/themes")).unwrap();
    });
    let shell = config.join("shell.toml");
    let tema = "toggle button";
    // a Tema's row has a sample of the bar when it has the sample's clock (the hour and the date,
    // two labels) and its two Áreas de Trabalho, which are toggle buttons too, and its own name
    let sample = |page: &seen::Screen, name: &str| page.inside(tema, name).names("label").len() == 6;
    let area = |name: &str| name.starts_with("Área de Trabalho ");
    let temas = |page: &seen::Screen| -> Vec<String> {
        let names = page.names(tema).into_iter();
        names.filter(|name| !area(name)).map(str::to_owned).collect()
    };
    let chosen = |page: &seen::Screen| -> Vec<String> {
        (page.all(tema).into_iter())
            .filter(|tema| tema.chosen && !area(&tema.name))
            .map(|tema| tema.name.clone())
            .collect()
    };

    koema_comp.go(&mut painel, &seen, "temas");
    let builtins = ["Koema Escuro", "Koema Claro"];
    koema_comp.until(
        &mut painel,
        &seen,
        "the built-in Temas, Koema Escuro chosen: the default",
        |page| {
            temas(page) == builtins
                && builtins.iter().all(|name| sample(page, name))
                && chosen(page) == ["Koema Escuro"]
        },
    );

    // from the keyboard: the next Tema, chosen with the keyboard still on it
    koema_comp.press(&mut painel, &[&[TAB]], &[SPACE], &shell);
    let page = koema_comp.until(
        &mut painel,
        &seen,
        "Koema Claro chosen, with the keyboard",
        |page| chosen(page) == ["Koema Claro"] && page.find(tema, "Koema Claro").is_some_and(|b| b.focused),
    );
    saved!(koema_comp, &mut painel, &shell, |text| text == "theme = \"Koema Claro\"\n");
    seen.click(page.find(tema, "Koema Escuro").unwrap());
    koema_comp.until(&mut painel, &seen, "Koema Escuro again", |page| {
        chosen(page) == ["Koema Escuro"]
    });

    // two Temas of the user's saved under it, one with an error: its line and its reason
    let builtin = include_str!("../../koema-shell/themes/koema-escuro.css");
    let green = "\n.taskbar { background: rgba(20, 110, 50, 0.85); }\n";
    let broken = "\n.taskbar-clock { color: naoecor; }\n";
    std::fs::write(config.join("themes/meu.css"), format!("{builtin}{green}")).unwrap();
    std::fs::write(config.join("themes/quebrado.css"), format!("{builtin}{broken}")).unwrap();
    let page = koema_comp.until(&mut painel, &seen, "the user's Temas", |page| {
        page.find(tema, "quebrado.css").is_some()
    });
    assert_eq!(temas(&page)[2..], ["meu.css", "quebrado.css"]);
    assert!(sample(&page, "meu.css"), "{}", page.dump());
    let mine = page.inside(tema, "meu.css");
    assert!(
        !mine
            .names("label")
            .iter()
            .any(|label| label.starts_with("Este Tema"))
    );
    let error = page.inside(tema, "quebrado.css");
    let line = builtin.lines().count() + 2;
    assert_eq!(
        error.names("label")[1..],
        [format!(
            "Este Tema tem um erro e a barra não o usa:\nlinha {line}: \"naoecor\" is not a valid color name."
        )],
        "its error, and no sample:\n{}",
        error.dump()
    );

    // a click chooses and writes it
    let reset = "Voltar ao padrão: Tema";
    seen.click(page.find(tema, "Koema Claro").unwrap());
    // the choice and the button change together, 250 ms after the click, as GTK clicks
    koema_comp.until(&mut painel, &seen, "Koema Claro chosen", |page| {
        chosen(page) == ["Koema Claro"] && page.find("button", reset).is_some_and(|b| b.sensitive)
    });
    saved!(koema_comp, &mut painel, &shell, |text| text == "theme = \"Koema Claro\"\n");
    // the one with the error is written too, and the page says the bar stays as it was
    let stays = "O Tema escolhido tem um erro: a barra continua com o que estava em vigor.";
    seen.click(page.find(tema, "quebrado.css").unwrap());
    koema_comp.until(&mut painel, &seen, "the chosen Tema's error", |page| {
        chosen(page) == ["quebrado.css"] && page.names("label").iter().any(|label| label.starts_with(stays))
    });
    saved!(koema_comp, &mut painel, &shell, |text| text == "theme = \"quebrado.css\"\n");
    // the reset: no Tema chosen is Koema Escuro, the note gone too
    seen.click(page.find("button", reset).unwrap());
    koema_comp.until(&mut painel, &seen, "Koema Escuro, the default", |page| {
        chosen(page) == ["Koema Escuro"]
            && !page.names("label").iter().any(|label| label.starts_with(stays))
            && page.find("button", reset).is_some_and(|b| !b.sensitive)
    });
    saved!(koema_comp, &mut painel, &shell, |text| !text.contains("theme"));

    // Barra de Tarefas: the drawn bar and the list have the pinned apps, in the file's order
    let pinned = config.join(koema_shell::pinned::FILE);
    koema_comp.go(&mut painel, &seen, "aplicativos fixados");
    let order = |page: &seen::Screen| -> (Vec<String>, Vec<String>) {
        let own = |names: Vec<&str>| -> Vec<String> {
            (names.into_iter())
                .filter(|name| name.starts_with("koema-test-"))
                .map(str::to_owned)
                .collect()
        };
        (own(page.names("button")), own(page.names("label")))
    };
    let both = |apps: &[&str]| {
        let apps: Vec<String> = apps.iter().map(|app| app.to_string()).collect();
        (apps.clone(), apps)
    };
    let [alfa, beta, gama] = apps;
    let page = koema_comp.until(&mut painel, &seen, "the pinned apps", |page| {
        order(page) == both(&apps)
    });
    let click = |page: &seen::Screen, name: &str| seen.click(page.find("button", name).unwrap());
    click(&page, "Mover para baixo: koema-test-alfa");
    let page = koema_comp.until(&mut painel, &seen, "alfa after beta", |page| {
        order(page) == both(&[beta, alfa, gama])
    });
    saved!(koema_comp, &mut painel, &pinned, |text| {
        text.contains(beta) && text.find(beta) < text.find(alfa)
    });
    click(&page, "Tirar da barra: koema-test-beta");
    let page = koema_comp.until(&mut painel, &seen, "beta out", |page| {
        order(page) == both(&[alfa, gama])
    });
    saved!(koema_comp, &mut painel, &pinned, |text| !text.contains(beta));
    // back to the default apps: none of the test's is one
    click(&page, "Voltar ao padrão: Aplicativos fixados");
    let page = koema_comp.until(&mut painel, &seen, "the default apps", |page| {
        order(page) == both(&[])
    });
    assert!(
        !page
            .find("button", "Voltar ao padrão: Aplicativos fixados")
            .unwrap()
            .sensitive
    );
    // which default apps show depends on what the machine has installed; the key is gone
    saved!(koema_comp, &mut painel, &pinned, |text| text.trim().is_empty());

    // the clock: 12 hours without the date, and back, on the drawn bar too
    let clock = |page: &seen::Screen| -> String {
        // the bar's clock, a button the bar's own way, named by its text: the hour, and the date
        // under it after a line break
        let buttons = page.names("button");
        let clock = buttons
            .into_iter()
            .find(|name| name.starts_with(|c: char| c.is_ascii_digit()) && name.contains(':'));
        clock.unwrap_or_default().to_owned()
    };
    assert!(clock(&page).contains('\n'), "with the date: {:?}", clock(&page));
    koema_comp.go(&mut painel, &seen, "relogio");
    let text = koema_comp.press(
        &mut painel,
        &[&[SPACE], &[DOWN], &[DOWN], &[DOWN]],
        &[ENTER],
        &shell,
    );
    assert!(text.contains("clock = \"12h\""), "{text}");
    let page = koema_comp.until(&mut painel, &seen, "the clock in 12 hours", |page| {
        clock(page).ends_with('M')
    });
    assert!(
        !clock(&page).contains('\n'),
        "without the date: {:?}",
        clock(&page)
    );
    let text = koema_comp.press(&mut painel, &[&[SPACE], &[UP], &[UP], &[UP]], &[ENTER], &shell);
    assert!(!text.contains("12h"), "{text}");
    koema_comp.until(&mut painel, &seen, "the clock with the date", |page| {
        clock(page).contains('\n') && !clock(page).contains('M')
    });
    // Faixa de erros: a pinned file with an error dims the apps' card, which
    // says the file, the line and why and leads to the file, until it is fixed
    // with no default app installed, as in the test container, nothing on the card takes the
    // keyboard: it stays on the search
    koema_comp.search(&mut painel, &seen, "aplicativos fixados");
    save(&pinned, "apps = [\"a\" \"b\"]\n");
    let leads = |page: &seen::Screen| page.find("button", "Abrir o arquivo").is_some();
    let page = koema_comp.until(&mut painel, &seen, "the pinned apps in error", leads);
    let labels = page.names("label");
    assert!(
        labels.iter().any(|label| label.contains("pinned.toml:1: ")),
        "{}",
        page.dump()
    );
    std::fs::remove_file(&pinned).unwrap();
    koema_comp.until(&mut painel, &seen, "the pinned apps back", |page| !leads(page));
    assert_eq!(painel.ended, None);
}

/// A page found by its name gets the keyboard on its first control each time, also when it was
/// there before: the page remembers where the keyboard was, and going forward from there led
/// nowhere, leaving it on the search.
#[test]
fn a_page_searched_by_its_name_again_gets_the_keyboard_again() {
    let (mut koema_comp, mut painel, _, seen) = open_seen("de-novo", |_| {});
    for search in ["temas", "luz noturna", "temas"] {
        koema_comp.go(&mut painel, &seen, search);
        koema_comp.until(&mut painel, &seen, search, |page| {
            page.all("toggle button").iter().any(|control| control.focused)
        });
    }
    koema_comp.go(&mut painel, &seen, "temas");
    koema_comp.until(&mut painel, &seen, "Temas once more", |page| {
        page.find("toggle button", "Koema Escuro")
            .is_some_and(|tema| tema.focused)
    });
    assert_eq!(painel.ended, None);
}

/// The file a save writes first, before it takes the place of `file`.
fn made_first(file: &Path) -> PathBuf {
    file.with_file_name(format!("{}.new", file.file_name().unwrap().display()))
}

unsafe extern "C" {
    fn fcntl(fd: std::ffi::c_int, command: std::ffi::c_int, ...) -> std::ffi::c_int;
    fn signal(signal: std::ffi::c_int, handler: usize) -> usize;
}

/// A save held by [`hold_saves`].
struct Held {
    new: PathBuf,
    leased: std::fs::File,
}

impl Held {
    fn exists(&self) -> bool {
        self.new.exists()
    }
}

/// `F_SETLEASE` of fcntl(2) on a file of the test: `F_WRLCK` (1) or `F_UNLCK` (2).
fn lease(file: &std::fs::File, kind: std::ffi::c_int) {
    use std::os::fd::AsRawFd;
    // SAFETY: the descriptor is open, and F_SETLEASE takes an int
    let done = unsafe { fcntl(file.as_raw_fd(), 1024, kind) };
    assert_eq!(done, 0, "{}", std::io::Error::last_os_error());
}

/// Holds the next save of `file` until [`let_saves_go`], as a disk that is busy: the test has the
/// lease of the file the save writes first, and whoever opens it waits for the lease to be given up. The
/// kernel ends the wait after 45 s (`/proc/sys/fs/lease-break-time`), and the save goes on by itself:
/// what a loaded machine takes longer to do meanwhile is for [`stall_the_disk`].
fn hold_saves(file: &Path) -> Held {
    // SAFETY: SIG_IGN (1); the kernel tells the lease is wanted with SIGIO, which would end the test
    unsafe { signal(29, 1) };
    let new = made_first(file);
    let leased = std::fs::File::create(&new).unwrap();
    lease(&leased, 1);
    Held { new, leased }
}

/// Lets the held save go on, and those after it.
fn let_saves_go(held: &Held) {
    lease(&held.leased, 2);
    let deadline = Instant::now() + TIMEOUT;
    while held.exists() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
}

/// The next save of `file` finds the disk full.
fn fill_the_disk(file: &Path) {
    std::os::unix::fs::symlink("/dev/full", made_first(file)).unwrap();
}

/// The next save of `file` waits, however long, for [`let_it_fail`], and then fails: the file it writes
/// first is a FIFO, whose opening waits for a reader.
fn stall_the_disk(file: &Path) {
    let made = Command::new("mkfifo").arg(made_first(file)).status().unwrap();
    assert!(made.success());
}

/// The stalled save of `file` fails, now or when it comes, and with it those of the file that wait.
fn let_it_fail(file: &Path) {
    let fifo = made_first(file);
    // the opening waits for the save; what it writes is refused if the reader is gone by then, and
    // if not its sync is, for a FIFO has none
    thread::spawn(move || std::fs::File::open(fifo).map(drop));
}

/// Why no save goes in.
#[derive(Clone, Copy)]
enum Disk {
    Full,
    /// The settings folder is write-protected: told at once, and not after the save was tried.
    Protected,
}

impl Disk {
    fn refuse(self, file: &Path) {
        match self {
            Self::Full => fill_the_disk(file),
            Self::Protected => protect(file.parent().unwrap(), true),
        }
    }

    fn refused(self, file: &Path) -> bool {
        matches!(self, Self::Protected) || !made_first(file).is_symlink()
    }

    fn says(self) -> &'static str {
        match self {
            Self::Full => NOT_SAVED,
            Self::Protected => PROTECTED,
        }
    }
}

fn protect(folder: &Path, on: bool) {
    use std::os::unix::fs::PermissionsExt;
    let mode = if on { 0o555 } else { 0o755 };
    std::fs::set_permissions(folder, PermissionsExt::from_mode(mode)).unwrap();
}

/// The notice of a save the disk refused.
fn says_not_saved(page: &seen::Screen) -> bool {
    page.says(NOT_SAVED)
}

/// The rules of the list, by their buttons that edit them.
fn rules_listed(page: &seen::Screen) -> Vec<String> {
    (page.names("button").into_iter())
        .filter(|name| name.starts_with("Editar: "))
        .map(str::to_owned)
        .collect()
}

const RULE_WINDOW: &str = "Regra por aplicativo";

/// Opens the only rule there is and writes "outro" as its app.
fn edit_the_rule(koema_comp: &mut KoemaComp, painel: &mut Painel, seen: &Seen) -> Vec<String> {
    edit_the_rule_as(koema_comp, painel, seen, "outro")
}

fn edit_the_rule_as(koema_comp: &mut KoemaComp, painel: &mut Painel, seen: &Seen, app: &str) -> Vec<String> {
    let before = koema_comp.open_the_rule(painel, seen, app);
    let page = koema_comp.read(painel, seen);
    seen.click(page.find("button", "Gravar").unwrap());
    before
}

const ONE_RULE: &str = "[[tiling.rules]]\napp_id = \"koema\"\naction = \"ignore\"\n";

/// A rule the disk refuses goes back to its window, as it was typed and with the reason under it, to
/// be saved again.
#[test]
fn a_rule_the_full_disk_refuses_is_back_in_its_window_as_it_was_typed() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("disco-cheio-regra", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/koema-comp.toml"), ONE_RULE).unwrap();
    });
    let file = config.join("koema-comp.toml");
    fill_the_disk(&file);
    let before = edit_the_rule(&mut koema_comp, &mut painel, &seen);
    let long = Duration::from_secs(15);
    let page = koema_comp.until_within(&mut painel, &seen, long, "told in its window", |page| {
        says_not_saved(&page.window(RULE_WINDOW)) && rules_listed(page) == before
    });
    assert_eq!(std::fs::read_to_string(&file).unwrap(), ONE_RULE);
    // room again
    seen.click(page.window(RULE_WINDOW).find("button", "Gravar").unwrap());
    koema_comp.run_until(&mut painel, &file, "what was typed saved", |_| {
        std::fs::read_to_string(&file).is_ok_and(|text| text.contains("outro"))
    });
    koema_comp.until(&mut painel, &seen, "its window gone", |page| {
        page.window(RULE_WINDOW).nodes().is_empty()
    });
    assert_eq!(painel.ended, None);
}

/// While other files wait for the disk: the rule's window goes at once and another can be opened; the
/// refused one comes back beside it, and the list is the file's again without waiting for the rest.
#[test]
fn a_rule_the_full_disk_refuses_comes_back_beside_another_and_the_list_waits_for_nobody() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("disco-cheio-duas", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/koema-comp.toml"), ONE_RULE).unwrap();
    });
    let first = hold_saves(&config.join("appearance.toml"));
    let last = hold_saves(&config.join("media.toml"));
    fill_the_disk(&config.join("koema-comp.toml"));
    koema_comp.go(&mut painel, &seen, "texto grande");
    koema_comp.chord(&mut painel, &[RIGHT]);
    koema_comp.wait(&mut painel, Duration::from_millis(300));
    let before = edit_the_rule(&mut koema_comp, &mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "its window gone and the rule listed", |page| {
        page.window(RULE_WINDOW).nodes().is_empty() && rules_listed(page).iter().any(|rule| rule.contains("outro"))
    });
    koema_comp.go(&mut painel, &seen, "capas");
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.wait(&mut painel, Duration::from_millis(300));
    koema_comp.go(&mut painel, &seen, "regras por aplicativo");
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", "Nova regra").unwrap());
    let windows = |page: &seen::Screen| page.all("button").iter().filter(|b| b.name == "Gravar").count();
    koema_comp.until(&mut painel, &seen, "another rule's window", |page| windows(page) == 1);
    let_saves_go(&first);
    let long = Duration::from_secs(15);
    koema_comp.until_within(&mut painel, &seen, long, "the list back and both windows", |page| {
        rules_listed(page) == before && windows(page) == 2 && says_not_saved(page)
    });
    assert!(last.exists(), "the last save still waits");
    let_saves_go(&last);
}

/// A rule edited and not saved yet, with the disk busy, and the Painel asked to close. With `full`, the disk
/// refuses it in the end.
fn close_with_a_rule_unsaved(name: &str, full: bool) -> (KoemaComp, Painel, PathBuf, Seen, Held) {
    close_with_a_rule_unsaved_in(name, full, |_| {})
}

fn close_with_a_rule_unsaved_in(
    name: &str,
    full: bool,
    prepare: impl FnOnce(&Path),
) -> (KoemaComp, Painel, PathBuf, Seen, Held) {
    let (mut koema_comp, mut painel, config, seen) = open_seen(name, |runtime_dir| {
        prepare(runtime_dir);
        std::fs::write(runtime_dir.join("config/koema/koema-comp.toml"), ONE_RULE).unwrap();
    });
    let first = hold_saves(&config.join("appearance.toml"));
    if full {
        fill_the_disk(&config.join("koema-comp.toml"));
    }
    koema_comp.go(&mut painel, &seen, "texto grande");
    koema_comp.chord(&mut painel, &[RIGHT]);
    koema_comp.wait(&mut painel, Duration::from_millis(300));
    edit_the_rule(&mut koema_comp, &mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "its window gone", |page| {
        page.window(RULE_WINDOW).nodes().is_empty()
    });
    koema_comp.state.space.elements().next().unwrap().close();
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    (koema_comp, painel, config.join("koema-comp.toml"), seen, first)
}

/// The Painel closed before the disk took a rule: it waits for it, and closes by itself.
#[test]
fn the_painel_closes_once_the_disk_takes_the_rule() {
    let (mut koema_comp, mut painel, file, _seen, first) = close_with_a_rule_unsaved("fecha-aceita", false);
    assert_eq!(koema_comp.state.space.elements().count(), 1, "it waits");
    let_saves_go(&first);
    koema_comp.ends(&mut painel);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), ONE_RULE.replace("koema", "outro"));
}

/// The same with the rule refused: its window is back, with the reason, and the Painel stays.
#[test]
fn a_rule_the_full_disk_refuses_keeps_the_painel_from_closing() {
    let (mut koema_comp, mut painel, file, seen, first) = close_with_a_rule_unsaved("fecha-recusa", true);
    let_saves_go(&first);
    let long = Duration::from_secs(15);
    let page = koema_comp.until_within(&mut painel, &seen, long, "told in its window", |page| {
        page.window(RULE_WINDOW).says(NOT_SAVED)
    });
    // the time it would have waited goes by: it was told, and does not close by itself
    koema_comp.wait(&mut painel, Duration::from_secs(11));
    assert_eq!(koema_comp.state.space.elements().count(), 2);
    seen.click(page.window(RULE_WINDOW).find("button", "Gravar").unwrap());
    koema_comp.run_until(&mut painel, &file, "saved as typed", |_| {
        std::fs::read_to_string(&file).unwrap() == ONE_RULE.replace("koema", "outro")
    });
}

/// A disk that does not answer holds the window only so long. Refused after that, nothing comes back, and
/// the Painel ends.
#[test]
fn a_rule_the_full_disk_refuses_too_late_brings_nothing_back() {
    let (mut koema_comp, mut painel, file, _seen, first) = close_with_a_rule_unsaved("fecha-tarde", true);
    assert_eq!(koema_comp.state.space.elements().count(), 1, "it waits");
    koema_comp.wait(&mut painel, Duration::from_secs(11));
    assert_eq!(koema_comp.state.space.elements().count(), 0, "no longer");
    assert_eq!(painel.ended, None, "the saves still wait");
    let_saves_go(&first);
    let deadline = Instant::now() + TIMEOUT;
    while painel.ended.is_none() && Instant::now() < deadline {
        koema_comp.wait(&mut painel, Duration::from_millis(50));
        assert!(koema_comp.state.space.elements().next().is_none(), "no window");
    }
    assert!(painel.ended.is_some_and(|status| status.success()), "{:?}", painel.ended);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), ONE_RULE);
}

/// Another rule being typed when the disk takes the first: the Painel no longer closes by itself.
#[test]
fn the_painel_that_waits_to_close_does_not_close_over_a_rule_being_typed() {
    let (mut koema_comp, mut painel, file, seen, first) = close_with_a_rule_unsaved("fecha-digitando", false);
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", "Nova regra").unwrap());
    koema_comp.until(&mut painel, &seen, "a new rule's window", |page| gravar(page).len() == 1);
    let_saves_go(&first);
    koema_comp.run_until(&mut painel, &file, "saved", |_| {
        std::fs::read_to_string(&file).unwrap() != ONE_RULE
    });
    koema_comp.wait(&mut painel, Duration::from_secs(11));
    assert_eq!(koema_comp.state.space.elements().count(), 2);
    assert_eq!(painel.ended, None);
}

/// The user back at the Painel that waits to close, by the keyboard or the mouse: it does not close by
/// itself any more, and closes when asked again.
#[test]
fn a_painel_used_again_does_not_close_by_itself() {
    used_again("fecha-tecla", |koema_comp, painel, _| koema_comp.type_key(painel, TAB));
}

#[test]
fn a_painel_clicked_does_not_close_by_itself() {
    used_again("fecha-clique", |koema_comp, painel, _| {
        let window = koema_comp.in_use().unwrap();
        let place = koema_comp.state.space.element_geometry(&window).unwrap();
        let at = (place.loc.x + place.size.w / 2, place.loc.y + place.size.h / 2);
        koema_comp.click_at(painel, (at.0.into(), at.1.into()));
    });
}

/// Nor with a screen reader, which presses no key: a button, a switch, another page, a text.
#[test]
fn a_button_pressed_by_a_screen_reader_keeps_the_painel_open() {
    used_again("fecha-leitor-botao", |koema_comp, painel, seen| {
        let page = koema_comp.read(painel, seen);
        let delete = rules_listed(&page)[0].replacen("Editar", "Apagar", 1);
        seen.click(page.find("button", &delete).unwrap());
    });
}

#[test]
fn a_switch_turned_by_a_screen_reader_keeps_the_painel_open() {
    used_again("fecha-leitor-chave", |koema_comp, painel, seen| {
        let page = koema_comp.read(painel, seen);
        seen.click(page.usable().into_iter().find(|node| node.role == "switch").unwrap());
    });
}

#[test]
fn a_page_chosen_by_a_screen_reader_keeps_the_painel_open() {
    used_again("fecha-leitor-pagina", |koema_comp, painel, seen| {
        let page = koema_comp.read(painel, seen);
        let list = page.all("list")[0];
        let index = page.names("list item").iter().position(|name| *name == "Temas").unwrap();
        seen.choose(list, index);
        koema_comp.until(painel, seen, "that page", |page| page.find("list item", "Temas").unwrap().chosen);
    });
}

#[test]
fn a_text_put_with_no_key_keeps_the_painel_open() {
    let (mut koema_comp, mut painel, _, seen, _first) = close_with_a_rule_unsaved("fecha-texto", false);
    acted_on(
        (&mut koema_comp, &mut painel, &seen),
        "the text",
        |koema_comp, painel| {
            // only a text put where the keyboard is counts as the user's
            koema_comp.chord(painel, &[CTRL, F]);
            let page = koema_comp.focus_on(painel, &seen, SEARCH);
            page.find("search box", SEARCH).unwrap().clone()
        },
        |search| seen.put(search, "wi"),
    );
}

fn used_again(name: &str, using: impl FnOnce(&mut KoemaComp, &mut Painel, &Seen)) {
    let (mut koema_comp, mut painel, file, seen, first) = close_with_a_rule_unsaved(name, false);
    let window = koema_comp.in_use().unwrap();
    using(&mut koema_comp, &mut painel, &seen);
    koema_comp.wait(&mut painel, Duration::from_secs(11));
    assert_eq!(koema_comp.state.space.elements().count(), 1, "past the time");
    let_saves_go(&first);
    koema_comp.run_until(&mut painel, &file, "saved", |_| {
        std::fs::read_to_string(&file).unwrap() != ONE_RULE
    });
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    assert_eq!(koema_comp.state.space.elements().count(), 1, "saved");
    koema_comp.closes(&mut painel, &window);
}

/// The Painel, already waiting to close, is used to reach a control and asked to close again; `act` on
/// it, by a screen reader, keeps it open.
fn acted_on(
    (koema_comp, painel, seen): (&mut KoemaComp, &mut Painel, &Seen),
    what: &str,
    reach: impl FnOnce(&mut KoemaComp, &mut Painel) -> seen::Node,
    act: impl FnOnce(&seen::Node),
) {
    let node = reach(koema_comp, painel);
    // where the page went to is settled, and read
    koema_comp.read(painel, seen);
    koema_comp.state.space.elements().next().unwrap().close();
    koema_comp.wait(painel, Duration::from_secs(1));
    act(&node);
    koema_comp.wait(painel, Duration::from_secs(11));
    assert_eq!(koema_comp.state.space.elements().count(), 1, "{what}");
}

#[test]
fn a_slider_moved_by_a_screen_reader_keeps_the_painel_open() {
    let (mut koema_comp, mut painel, _, seen, _first) = close_with_a_rule_unsaved("fecha-leitor-desliza", false);
    acted_on(
        (&mut koema_comp, &mut painel, &seen),
        "the slider",
        |koema_comp, painel| {
            koema_comp.go(painel, &seen, "texto grande");
            let page = koema_comp.until(painel, &seen, "the slider", |page| {
                page.find("slider", "Texto grande").is_some()
            });
            page.find("slider", "Texto grande").unwrap().clone()
        },
        |slider| seen.set_value(slider, 1.5),
    );
}

#[test]
fn the_letters_of_a_title_set_by_a_screen_reader_keep_the_painel_open() {
    let (mut koema_comp, mut painel, _, seen, _first) =
        close_with_a_rule_unsaved_in("fecha-leitor-letras", false, |runtime_dir| {
            std::fs::write(
                runtime_dir.join("config/koema/island.toml"),
                "[[bar]]\nname = \"desk\"\ncenter = [\"window_title\"]\n",
            )
            .unwrap();
        });
    acted_on(
        (&mut koema_comp, &mut painel, &seen),
        "the letters",
        |koema_comp, painel| {
            koema_comp.go(painel, &seen, "ilha");
            let options = "Opções: Título da janela ativa";
            let page = koema_comp.until(painel, &seen, options, |page| {
                page.find("toggle button", options).is_some()
            });
            seen.click(page.find("toggle button", options).unwrap());
            let page = koema_comp.until(painel, &seen, "the letters", |page| {
                page.find("spin button", "Letras do título").is_some()
            });
            page.find("spin button", "Letras do título").unwrap().clone()
        },
        |letters| seen.set_value(letters, 33.0),
    );
}

/// The volume moved by the user, by a screen reader; moved by another program, it keeps nothing open.
#[test]
fn the_volume_set_by_a_screen_reader_keeps_the_painel_open_and_by_the_system_does_not() {
    let mut sound = None;
    let (mut koema_comp, mut painel, _, seen, _first) =
        close_with_a_rule_unsaved_in("fecha-leitor-som", false, |_| {
            sound = private_sound::Sound::start("runtime-fecha-leitor-som", &["a"]);
        });
    let Some(sound) = sound else {
        return;
    };
    acted_on(
        (&mut koema_comp, &mut painel, &seen),
        "the volume",
        |koema_comp, painel| {
            koema_comp.som(painel, &seen);
            let page = koema_comp.until(painel, &seen, "the volume", |page| {
                page.find("slider", "Volume de a").is_some()
            });
            page.find("slider", "Volume de a").unwrap().clone()
        },
        |volume| seen.set_value(volume, 40.0),
    );
    assert!(sound.pactl(&["get-sink-volume", "a"]).contains("40%"));

    koema_comp.state.space.elements().next().unwrap().close();
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    sound.pactl(&["set-sink-volume", "a", "70%"]);
    koema_comp.wait(&mut painel, Duration::from_secs(11));
    assert_eq!(koema_comp.state.space.elements().count(), 0, "the system's");
}

/// Its own X is a button too, and pressing it is asking again, not using it.
#[test]
fn the_x_of_a_painel_that_waits_to_close_does_not_keep_it_open() {
    let (mut koema_comp, mut painel, _, seen, _first) = close_with_a_rule_unsaved("fecha-xis", false);
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", "Close").unwrap());
    koema_comp.wait(&mut painel, Duration::from_secs(11));
    assert_eq!(koema_comp.state.space.elements().count(), 0);
}

/// Alt or Super alone, on the way to another program or to the menu, is not using it: it closes.
#[test]
fn a_modifier_alone_does_not_keep_the_painel_open() {
    let (mut koema_comp, mut painel, _, _seen, _first) = close_with_a_rule_unsaved("fecha-modificador", false);
    for key in [ALT, SUPER] {
        koema_comp.type_key(&mut painel, key);
    }
    koema_comp.wait(&mut painel, Duration::from_secs(11));
    assert_eq!(koema_comp.state.space.elements().count(), 0);
}

/// The same for one opened again from the menu. The rule refused after that is back in its window.
#[test]
fn a_painel_opened_again_does_not_close_by_itself() {
    let mut session = None;
    let (mut koema_comp, mut painel, file, seen, first) =
        close_with_a_rule_unsaved_in("fecha-reabre", true, |runtime_dir| {
            session = Some((seen::private_bus::Bus::session(runtime_dir), runtime_dir.to_owned()));
        });
    let (bus, runtime) = session.unwrap();
    let mut second = start_again(&bus, &runtime, file.parent().unwrap(), &[]);
    koema_comp.wait(&mut painel, Duration::from_secs(11));
    assert_eq!(koema_comp.state.space.elements().count(), 1, "past the time");
    second.wait().unwrap();
    let_saves_go(&first);
    let long = Duration::from_secs(15);
    koema_comp.until_within(&mut painel, &seen, long, "told in its window", |page| {
        page.window(RULE_WINDOW).says(NOT_SAVED)
    });
}

/// The disk silent past the time: the Painel, hidden until it answers, opens again, and what is chosen
/// then is saved too.
#[test]
fn a_painel_closed_with_the_disk_silent_opens_again() {
    let mut session = None;
    let (mut koema_comp, mut painel, file, seen, first) =
        close_with_a_rule_unsaved_in("fecha-mudo", false, |runtime_dir| {
            session = Some((seen::private_bus::Bus::session(runtime_dir), runtime_dir.to_owned()));
        });
    let (bus, runtime) = session.unwrap();
    koema_comp.wait(&mut painel, Duration::from_secs(11));
    assert_eq!(koema_comp.state.space.elements().count(), 0, "closed");
    let mut second = start_again(&bus, &runtime, file.parent().unwrap(), &[]);
    koema_comp.run_until(&mut painel, &file, "the window again", |k| k.a_window_has_the_keyboard());
    second.wait().unwrap();
    koema_comp.go(&mut painel, &seen, "cantos das janelas");
    koema_comp.chord(&mut painel, &[RIGHT]);
    koema_comp.wait(&mut painel, Duration::from_millis(300));
    assert!(first.exists(), "still silent");
    let_saves_go(&first);
    koema_comp.run_until(&mut painel, &file, "both saved", |_| {
        let text = std::fs::read_to_string(&file).unwrap();
        text.contains("outro") && text.contains("corner_radius")
    });
}

/// Hidden with the disk silent, it ends with the session.
#[test]
fn a_painel_closed_with_the_disk_silent_ends_with_the_session() {
    let (mut koema_comp, mut painel, _, _seen, first) = close_with_a_rule_unsaved("fecha-mudo-sessao", false);
    koema_comp.wait(&mut painel, Duration::from_secs(11));
    assert_eq!(koema_comp.state.space.elements().count(), 0, "closed");
    assert_eq!(painel.ended, None);
    ends_with_the_session(koema_comp, painel);
    assert!(first.exists(), "the disk never answered");
}

/// A rule taken out and not saved yet holds the close as well: refused, the Painel stays, and says why.
#[test]
fn closing_the_painel_waits_for_a_rule_taken_out() {
    for full in [false, true] {
        let (mut koema_comp, mut painel, config, seen) = open_seen(&format!("fecha-apaga-{full}"), |runtime_dir| {
            let two = format!("{ONE_RULE}{}", ONE_RULE.replace("koema", "outro"));
            std::fs::write(runtime_dir.join("config/koema/koema-comp.toml"), two).unwrap();
        });
        let (window, file) = (koema_comp.in_use().unwrap(), config.join("koema-comp.toml"));
        let first = hold_saves(&config.join("appearance.toml"));
        if full {
            fill_the_disk(&file);
        }
        koema_comp.go(&mut painel, &seen, "texto grande");
        koema_comp.chord(&mut painel, &[RIGHT]);
        koema_comp.wait(&mut painel, Duration::from_millis(300));
        koema_comp.go(&mut painel, &seen, "regras por aplicativo");
        let page = koema_comp.until(&mut painel, &seen, "both rules", |page| rules_listed(page).len() == 2);
        let gone = rules_listed(&page)[0].replacen("Editar", "Apagar", 1);
        seen.click(page.find("button", &gone).unwrap());
        koema_comp.until(&mut painel, &seen, "it gone", |page| rules_listed(page).len() == 1);
        window.close();
        koema_comp.wait(&mut painel, Duration::from_secs(1));
        assert_eq!(koema_comp.state.space.elements().count(), 1, "it waits");
        let_saves_go(&first);
        if full {
            let long = Duration::from_secs(15);
            koema_comp.until_within(&mut painel, &seen, long, "it back, and why", |page| {
                rules_listed(page).len() == 2 && page.says(NOT_SAVED)
            });
            koema_comp.wait(&mut painel, Duration::from_secs(1));
            koema_comp.closes(&mut painel, &window);
        } else {
            koema_comp.ends(&mut painel);
            assert!(!std::fs::read_to_string(&file).unwrap().contains("koema"));
        }
    }
}

/// What the journal says of a disk that did not answer before the end.
const LATE: &str = "o disco não respondeu a tempo";

/// The session ended meanwhile: the Painel goes with Koema Comp, waits for no disk, and leaves in the
/// journal which files may lack their last change.
#[test]
fn a_painel_that_waits_to_close_does_not_hold_the_end_of_the_session() {
    let (koema_comp, painel, file, _seen, first) = close_with_a_rule_unsaved("fecha-sessao", false);
    assert_eq!(koema_comp.state.space.elements().count(), 1, "it waits");
    ends_with_the_session(koema_comp, painel);
    assert!(first.exists(), "the disk never answered");
    let log = std::fs::read_to_string(file.with_file_name("../../painel.log")).unwrap();
    let said: Vec<&str> = log.lines().filter(|line| line.contains(LATE)).collect();
    let line = "Painel de Configurações: o disco não respondeu a tempo; a última mudança em \
                appearance.toml, koema-comp.toml pode não ter sido gravada.";
    assert_eq!(said, [line], "{log}");
}

fn ends_with_the_session(koema_comp: KoemaComp, mut painel: Painel) {
    drop(koema_comp);
    let deadline = Instant::now() + Duration::from_secs(5);
    while painel.child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "still there");
        thread::sleep(Duration::from_millis(20));
    }
}

/// An option of a page: the reason is under it, in its line, until it is changed again.
#[test]
fn an_option_the_full_disk_refuses_says_why_in_its_line() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("disco-cheio-opcao", |_| {});
    let file = config.join("koema-comp.toml");
    koema_comp.go(&mut painel, &seen, "foco segue o mouse");
    let name = "Foco segue o mouse";
    let on = |page: &seen::Screen| page.find("switch", name).is_some_and(|switch| switch.chosen);
    let line = |page: &seen::Screen| page.holding("group", name);
    fill_the_disk(&file);
    koema_comp.type_key(&mut painel, SPACE);
    let long = Duration::from_secs(15);
    koema_comp.until_within(&mut painel, &seen, long, "told in its line", |page| {
        says_not_saved(&line(page)) && !on(page)
    });
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.until_within(&mut painel, &seen, long, "on, and nothing told", |page| {
        !says_not_saved(page) && on(page)
    });
    koema_comp.run_until(&mut painel, &file, "in the file", |_| {
        std::fs::read_to_string(&file).is_ok_and(|text| text.contains("= true"))
    });
}

/// The media Widget's options go back to the file too, and what was refused is not written with the
/// next one.
#[test]
fn a_media_option_the_full_disk_refuses_goes_back_and_is_not_saved_with_the_next() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("disco-cheio-midia", |_| {});
    let file = config.join("media.toml");
    koema_comp.go(&mut painel, &seen, "capas");
    let on = |page: &seen::Screen, name: &str| page.find("switch", name).is_some_and(|switch| switch.chosen);
    let cover = "Capas pela internet";
    let before = on(&koema_comp.read(&mut painel, &seen), cover);
    fill_the_disk(&file);
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.run_until(&mut painel, &file, "the save refused", |_| !made_first(&file).is_symlink());
    let long = Duration::from_secs(15);
    koema_comp.until_within(&mut painel, &seen, long, "told and back", |page| {
        says_not_saved(&page.holding("group", cover)) && on(page, cover) == before
    });
    koema_comp.go(&mut painel, &seen, "lugar do nome da musica");
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.run_until(&mut painel, &file, "the next one saved", |_| file.exists());
    let saved = koema_config::load(&config, &koema_config::media::Options::default()).config;
    assert_eq!(saved.cover, before);
}

/// The reason stays while the file is as the refusal left it, and goes once the page is shown with
/// another value there, whoever wrote it.
#[test]
fn why_a_media_option_was_not_saved_goes_when_the_file_changes() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("disco-cheio-midia-velho", |_| {});
    let file = config.join("media.toml");
    let cover = "Capas pela internet";
    koema_comp.go(&mut painel, &seen, "capas");
    fill_the_disk(&file);
    koema_comp.type_key(&mut painel, SPACE);
    let told = |page: &seen::Screen| says_not_saved(&page.holding("group", cover));
    let long = Duration::from_secs(15);
    let page = koema_comp.until_within(&mut painel, &seen, long, "told", told);
    let on = page.find("switch", cover).unwrap().chosen;
    for (written, stays) in [(None, true), (Some(!on), false)] {
        if let Some(on) = written {
            std::fs::write(&file, format!("cover = {on}\n")).unwrap();
        }
        koema_comp.go(&mut painel, &seen, "monitores");
        koema_comp.wait(&mut painel, Duration::from_millis(500));
        koema_comp.go(&mut painel, &seen, "capas");
        koema_comp.until(&mut painel, &seen, "the page again", |page| {
            page.find("switch", cover).is_some() && told(page) == stays
        });
    }
}

/// Two changes dropped together are said once; another one refused right after is said again.
#[test]
fn what_is_refused_together_is_said_once_and_the_next_again() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("disco-cheio-juntas", |_| {});
    let said = seen.announcements();
    let first = hold_saves(&config.join("appearance.toml"));
    fill_the_disk(&config.join("media.toml"));
    koema_comp.go(&mut painel, &seen, "texto grande");
    koema_comp.chord(&mut painel, &[RIGHT]);
    koema_comp.wait(&mut painel, Duration::from_millis(300));
    for option in ["capas", "lugar do nome da musica"] {
        koema_comp.go(&mut painel, &seen, option);
        koema_comp.type_key(&mut painel, SPACE);
        koema_comp.wait(&mut painel, Duration::from_millis(300));
    }
    let_saves_go(&first);
    let long = Duration::from_secs(15);
    koema_comp.until_within(&mut painel, &seen, long, "told", says_not_saved);
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    assert_eq!(said.take(), [NOT_SAVED]);

    // refused at once, twice in the same line
    koema_comp.go(&mut painel, &seen, "foco segue o mouse");
    let open = |mode| {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&config, PermissionsExt::from_mode(mode)).unwrap();
    };
    open(0o555);
    for _ in 0..2 {
        koema_comp.type_key(&mut painel, SPACE);
        koema_comp.wait(&mut painel, Duration::from_secs(1));
    }
    open(0o755);
    assert_eq!(said.take(), [PROTECTED, PROTECTED]);
}

/// An arrangement the disk refused never was: the page does not ask to keep it, and shows the one
/// there is.
#[test]
fn an_arrangement_the_full_disk_refuses_is_not_asked_about() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("disco-cheio-monitores", write_confirmation);
    let file = config.join("koema-comp.toml");
    refuse_the_rotation(&mut koema_comp, &mut painel, &seen, &file, Disk::Full);
    assert!(
        !std::fs::read_to_string(&file)
            .unwrap_or_default()
            .contains("rotation")
    );
}

/// How the only monitor's list says it is turned.
fn turn(page: &seen::Screen) -> Option<String> {
    let card = page.inside("grid cell", "headless-1");
    card.all("combo box").get(3).map(|list| list.name.clone())
}

/// The keyboard on that list.
fn go_to_the_rotation(koema_comp: &mut KoemaComp, painel: &mut Painel, seen: &Seen) {
    // the real session: the page offers rotation there, not in the window mode
    koema_comp.state.window_mode = false;
    koema_comp.go(painel, seen, "monitores");
    koema_comp.until(painel, seen, "the monitor's lists", |page| {
        turn(page).as_deref() == Some("Normal")
    });
    koema_comp.tab_to_where(painel, seen, "the rotation list", |page| {
        has_the_keyboard(&page.inside("grid cell", "headless-1"), 3)
    });
}

/// The next turn chosen in it.
fn turn_the_monitor(koema_comp: &mut KoemaComp, painel: &mut Painel, seen: &Seen) {
    koema_comp.type_key(painel, SPACE);
    koema_comp.until(painel, seen, "the turns of the list", |page| {
        page.inside("grid cell", "headless-1").says("90°")
    });
    koema_comp.chord(painel, &[DOWN]);
    koema_comp.wait(painel, Duration::from_millis(200));
    koema_comp.chord(painel, &[ENTER]);
}

/// Turns the monitor with the disk full, until its page says it was not saved.
fn refuse_the_rotation(
    koema_comp: &mut KoemaComp,
    painel: &mut Painel,
    seen: &Seen,
    file: &Path,
    disk: Disk,
) {
    go_to_the_rotation(koema_comp, painel, seen);
    disk.refuse(file);
    turn_the_monitor(koema_comp, painel, seen);
    // well before the 60 s of the confirmation, which would put it back by itself
    koema_comp.run_until(painel, file, "the save refused", |_| disk.refused(file));
    koema_comp.until_within(painel, seen, Duration::from_secs(15), "as it was", |page| {
        page.find("button", "Manter").is_none() && turn(page).as_deref() == Some("Normal")
    });
    koema_comp.until(painel, seen, "told", |page| page.says(disk.says()));
}

#[test]
fn a_terminal_the_full_disk_refuses_is_not_left_chosen() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("disco-cheio-terminal", with_a_terminal);
    let file = config.join("koema-comp.toml");
    refuse_the_terminal(&mut koema_comp, &mut painel, &seen, &file, Disk::Full);
}

fn with_a_terminal(runtime_dir: &Path) {
    let applications = runtime_dir.join("data/applications");
    std::fs::create_dir_all(&applications).unwrap();
    let entry = "[Desktop Entry]\nType=Application\nName=koema-test-terminal\nExec=true\nCategories=System;TerminalEmulator;\n";
    std::fs::write(applications.join("koema-test-terminal.desktop"), entry).unwrap();
}

/// Chooses that terminal with the disk full, until its line says it was not saved.
fn refuse_the_terminal(
    koema_comp: &mut KoemaComp,
    painel: &mut Painel,
    seen: &Seen,
    file: &Path,
    disk: Disk,
) {
    koema_comp.go(painel, seen, "aplicativos padrao");
    // the last list of the page
    let chosen = |page: &seen::Screen| (page.all("combo box").last()).map(|list| list.name.clone());
    let before = "Padrão: $TERMINAL, foot ou outro".to_owned();
    let page = koema_comp.until(painel, seen, "the terminal's list", |page| {
        chosen(page).as_ref() == Some(&before)
    });
    let last = page.all("combo box").len() - 1;
    disk.refuse(file);
    // the second, whatever its name: the machine's own terminals are in the list too
    let choices = [before.as_str(), "koema-test-terminal"];
    assert!(koema_comp.pick(painel, seen, last, &choices, "koema-test-terminal"));
    koema_comp.run_until(painel, file, "the save refused", |_| disk.refused(file));
    koema_comp.until_within(painel, seen, Duration::from_secs(15), "as it was", |page| {
        chosen(page).as_ref() == Some(&before)
    });
    koema_comp.until(painel, seen, "told", |page| page.says(disk.says()));
}

const NOT_SAVED: &str = "Não foi possível gravar: o disco está cheio.";
/// The reason of any other failure, as a stalled save's.
const NOT_SAVED_AT_ALL: &str = "Não foi possível gravar a mudança.";
const PROTECTED: &str =
    "Não foi possível gravar: a pasta das configurações está protegida contra gravação.";

/// A folder that is write-protected is told at once: each place says so, and shows what it was.
#[test]
fn a_protected_folder_is_told_in_each_place_and_nothing_is_left_changed() {
    // a folder of this process: one still protected, of a run beside this or killed, cannot be made anew
    let name = format!("pasta-protegida-{}", std::process::id());
    // before the programs, to go after them
    let (mut koema_comp, mut painel, config, seen) = open_seen(&name, |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/koema-comp.toml"), ONE_RULE).unwrap();
        with_a_terminal(runtime_dir);
    });
    let file = config.join("koema-comp.toml");
    refuse_the_terminal(&mut koema_comp, &mut painel, &seen, &file, Disk::Protected);
    refuse_the_rotation(&mut koema_comp, &mut painel, &seen, &file, Disk::Protected);
    koema_comp.state.window_mode = true;
    let cover = "Capas pela internet";
    koema_comp.go(&mut painel, &seen, "capas");
    let on = |page: &seen::Screen| page.find("switch", cover).is_some_and(|switch| switch.chosen);
    let before = on(&koema_comp.read(&mut painel, &seen));
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.until(&mut painel, &seen, "the Widget's option as it was", |page| {
        page.holding("group", cover).says(PROTECTED) && on(page) == before
    });
    let media = "Mídia";
    let on = |page: &seen::Screen| page.find("switch", media).is_some_and(|switch| switch.chosen);
    koema_comp.go(&mut painel, &seen, "barras da ilha");
    koema_comp.tab_to(&mut painel, &seen, "switch", media);
    let before = on(&koema_comp.read(&mut painel, &seen));
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.until(&mut painel, &seen, "the Ilha as it was", |page| {
        page.says(PROTECTED) && on(page) == before
    });
    let name = "Foco segue o mouse";
    koema_comp.go(&mut painel, &seen, "foco segue o mouse");
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.until(&mut painel, &seen, "the option as it was", |page| {
        page.holding("group", name).says(PROTECTED) && !page.find("switch", name).unwrap().chosen
    });
    let before = edit_the_rule(&mut koema_comp, &mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "told in the window, still open", |page| {
        page.window(RULE_WINDOW).says(PROTECTED) && rules_listed(page) == before
    });
    assert_eq!(std::fs::read_to_string(&file).unwrap(), ONE_RULE);
}

/// Two rules, the first taken out and the second edited while the disk is busy: refused, both are back,
/// and the window saves again the rule that was opened in it, not the one now at its place. The Painel
/// may be out of sight meanwhile, with no other window in use: the rule's window waits all the same.
#[test]
fn a_rule_the_full_disk_refuses_is_saved_again_over_itself_and_no_other() {
    refused_out_of_sight("minimised", |k, painel| {
        k.state.minimize_window(painel);
    });
    refused_out_of_sight("away", |k, _| {
        command(k, r#"{"command":"new-workspace"}"#);
    });
}

fn command(koema_comp: &mut KoemaComp, request: &str) {
    let reply = koema_comp::query::answer(&mut koema_comp.state, request.as_bytes());
    let reply: serde_json::Value = serde_json::from_slice(&reply).unwrap();
    assert!(reply["error"].is_null(), "{request}: {reply}");
}

fn refused_out_of_sight(name: &str, hide: impl FnOnce(&mut KoemaComp, &koema_comp::window::WindowElement)) {
    let two = "[[tiling.rules]]\napp_id = \"um\"\naction = \"float\"\n\
               [[tiling.rules]]\napp_id = \"dois\"\naction = \"ignore\"\n";
    let (mut koema_comp, mut painel, config, seen) = open_seen(&format!("disco-cheio-{name}"), |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/koema-comp.toml"), two).unwrap();
    });
    let file = config.join("koema-comp.toml");
    let first = hold_saves(&config.join("appearance.toml"));
    fill_the_disk(&file);
    koema_comp.go(&mut painel, &seen, "texto grande");
    koema_comp.chord(&mut painel, &[RIGHT]);
    koema_comp.wait(&mut painel, Duration::from_millis(300));
    koema_comp.go(&mut painel, &seen, "regras por aplicativo");
    let page = koema_comp.until(&mut painel, &seen, "both rules", |page| rules_listed(page).len() == 2);
    let listed = rules_listed(&page);
    let gone = listed[0].replacen("Editar", "Apagar", 1);
    seen.click(page.find("button", &gone).unwrap());
    // the keyboard goes to the next rule, on no button of it
    let next = listed[1].strip_prefix("Editar: ").unwrap();
    koema_comp.until(&mut painel, &seen, "the first gone", |page| {
        (page.nodes().iter()).any(|node| node.focused && node.role == "group" && node.name == next)
    });
    edit_the_rule(&mut koema_comp, &mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "its window gone", |page| {
        page.window(RULE_WINDOW).nodes().is_empty()
    });
    let window = koema_comp.state.space.elements().next().unwrap().clone();
    hide(&mut koema_comp, &window);
    // the Painel is told that it is not in use
    koema_comp.wait(&mut painel, Duration::from_millis(500));
    let_saves_go(&first);
    koema_comp.run_until(&mut painel, &file, "the save refused", |_| !made_first(&file).is_symlink());
    koema_comp.run_until(&mut painel, &file, "attention asked", |_| window.asks_attention());
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let page = koema_comp.read(&mut painel, &seen);
    assert!(page.window(RULE_WINDOW).nodes().is_empty(), "{name}: it waits");
    if name == "away" {
        command(&mut koema_comp, r#"{"command":"previous-workspace"}"#);
    } else {
        // on the screen again, without the keyboard
        let at = koema_comp.state.space.element_location(&window).unwrap();
        koema_comp.click_at(&mut painel, (f64::from(at.x + 6), f64::from(at.y + 6)));
    }
    let long = Duration::from_secs(15);
    let page = koema_comp.until_within(&mut painel, &seen, long, "both back, and the window", |page| {
        rules_listed(page) == listed && page.window(RULE_WINDOW).says(NOT_SAVED)
    });
    seen.click(page.find("button", "Gravar").unwrap());
    koema_comp.run_until(&mut painel, &file, "saved", |_| {
        std::fs::read_to_string(&file).is_ok_and(|text| text.contains("outro"))
    });
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with("[[tiling.rules]]\napp_id = \"um\"\naction = \"float\"\n"), "{text}");
    assert!(!text.contains("dois\""), "{text}");
    koema_comp.until_within(&mut painel, &seen, long, "nothing told", |page| !page.says(NOT_SAVED));
}

/// Rules changed in the Painel and not saved yet, with another program then in use.
struct Away {
    koema_comp: KoemaComp,
    painel: Painel,
    seen: Seen,
    file: PathBuf,
    window: koema_comp::window::WindowElement,
    /// The window of the other program: another Painel, on settings of its own.
    its: koema_comp::window::WindowElement,
    _other: Painel,
}

impl Away {
    /// The rule is changed to each of `apps`, saved by the mouse or as a screen reader does; then `hide`,
    /// and the other program opens.
    fn new(name: &str, apps: &[&str], mouse: bool, hide: impl FnOnce(&mut KoemaComp, &mut Painel, &Seen)) -> Self {
        let (mut koema_comp, mut painel, config, seen) = open_seen(name, |runtime_dir| {
            std::fs::write(runtime_dir.join("config/koema/koema-comp.toml"), ONE_RULE).unwrap();
        });
        let window = koema_comp.in_use().unwrap();
        let file = config.join("koema-comp.toml");
        stall_the_disk(&file);
        for app in apps {
            if mouse {
                koema_comp.open_the_rule(&mut painel, &seen, app);
                koema_comp.wait(&mut painel, Duration::from_millis(500));
                koema_comp.click_gravar(&mut painel);
            } else {
                edit_the_rule_as(&mut koema_comp, &mut painel, &seen, app);
            }
            koema_comp.until(&mut painel, &seen, "its window gone and the rule listed", |page| {
                page.window(RULE_WINDOW).nodes().is_empty() && rules_listed(page)[0].contains(app)
            });
        }
        hide(&mut koema_comp, &mut painel, &seen);
        koema_comp.wait(&mut painel, Duration::from_millis(500));
        let mut before: Vec<_> = koema_comp.state.space.elements().cloned().collect();
        before.push(window.clone());
        let dir = runtime_dir(&format!("{name}-outro"));
        let its_config = dir.join("config/koema");
        std::fs::create_dir_all(&its_config).unwrap();
        let log = dir.join("painel.log");
        let other = self::painel(&mut koema_comp, &dir, &its_config, &log, false, None);
        koema_comp.run_until(&mut painel, &log, "the other program in use", |k| {
            k.in_use().is_some_and(|its| !before.contains(&its))
        });
        koema_comp.wait(&mut painel, Duration::from_secs(1));
        let its = koema_comp.in_use().unwrap();
        Self { koema_comp, painel, seen, file, window, its, _other: other }
    }

    fn refuse(&mut self) {
        let file = self.file.clone();
        let_it_fail(&file);
        (self.koema_comp).run_until(&mut self.painel, &file, "refused", |_| !made_first(&file).exists());
    }

    /// Refused: the other program stays in use, where it is, the Painel asks for attention, and no more
    /// windows of rules show.
    fn waits(&mut self) {
        let before = self.windows();
        self.refuse();
        let (window, file) = (self.window.clone(), self.file.clone());
        (self.koema_comp).run_until(&mut self.painel, &file, "attention asked", |_| window.asks_attention());
        self.koema_comp.wait(&mut self.painel, Duration::from_secs(2));
        assert_eq!(self.windows(), before, "it waits");
        assert!(self.koema_comp.in_use().as_ref() == Some(&self.its), "the keyboard stays");
        let here = self.koema_comp.state.space.elements().any(|shown| *shown == self.its);
        assert!(here, "the user is not moved");
        assert!(window.asks_attention());
    }

    /// How many windows of rules show.
    fn windows(&mut self) -> usize {
        gravar(&self.koema_comp.read(&mut self.painel, &self.seen)).len()
    }

    fn back(&mut self) {
        let (window, its) = (self.window.clone(), self.its.clone());
        self.koema_comp.click_beside(&mut self.painel, &window, &its);
    }

    /// Every window that waited is back with its reason; the first of them saves what was typed.
    fn saves(&mut self, windows: usize, typed: &str) {
        let long = Duration::from_secs(15);
        let page = self.koema_comp.until_within(&mut self.painel, &self.seen, long, "back, with why", |page| {
            gravar(page).len() == windows && page.window(RULE_WINDOW).says(NOT_SAVED_AT_ALL)
        });
        self.seen.click(&gravar(&page)[0]);
        let (file, saved) = (self.file.clone(), ONE_RULE.replace("koema", typed));
        (self.koema_comp).run_until(&mut self.painel, &file, "saved as typed", |_| {
            std::fs::read_to_string(&file).unwrap() == saved
        });
        self.koema_comp.until(&mut self.painel, &self.seen, "its window gone", |page| {
            gravar(page).len() == windows - 1
        });
    }
}

fn gravar(page: &seen::Screen) -> Vec<seen::Node> {
    (page.all("button").into_iter()).filter(|button| button.name == "Gravar").cloned().collect()
}

impl KoemaComp {
    /// The window with the keyboard.
    fn in_use(&self) -> Option<koema_comp::window::WindowElement> {
        match self.state.seat.get_keyboard().unwrap().current_focus() {
            Some(KeyboardFocusTarget::Window(window)) => Some(window),
            _ => None,
        }
    }

    /// `window`, the Painel's, asked to close: it ends.
    fn closes(&mut self, painel: &mut Painel, window: &koema_comp::window::WindowElement) {
        window.close();
        self.ends(painel);
    }

    fn ends(&mut self, painel: &mut Painel) {
        let deadline = Instant::now() + TIMEOUT;
        while painel.ended.is_none() && Instant::now() < deadline {
            self.wait(painel, Duration::from_millis(50));
        }
        assert!(painel.ended.is_some_and(|status| status.success()), "{:?}", painel.ended);
    }

    /// The Painel asked to close, and ended: it ends only once all it was asked to write is on the
    /// disk, so that a file read now and found as it was had nothing on the way to it. A slider's
    /// change takes `koema_config::SAVE_SETTLE` to get on the way: wait that out first.
    fn quits(&mut self, painel: &mut Painel) {
        let window = self.state.space.elements().next().expect("the Painel's window").clone();
        self.closes(painel, &window);
    }

    /// [`quits`](Self::quits), and another Painel on the same folder, to go on with.
    fn restarts(&mut self, painel: &mut Painel, config: &Path, seen: &Seen) {
        self.quits(painel);
        // the next one empties the log
        log_clean(config);
        let runtime_dir = config.parent().unwrap().parent().unwrap();
        let log = runtime_dir.join("painel.log");
        let _ = std::fs::remove_file(runtime_dir.join("koema-comp.sock"));
        *painel = painel_process(self, runtime_dir, config, &log, true, Some(seen));
        self.run_until(painel, &log, "the Painel's window with the keyboard", |k| {
            k.a_window_has_the_keyboard()
        });
        self.wait(painel, Duration::from_secs(2));
    }

    /// Clicks on `window` where `other`, in front of it, does not cover it.
    fn click_beside(
        &mut self,
        painel: &mut Painel,
        window: &koema_comp::window::WindowElement,
        other: &koema_comp::window::WindowElement,
    ) {
        let place = self.state.space.element_geometry(window).expect("on the screen");
        let over = self.state.space.element_geometry(other).expect("on the screen");
        let (right, bottom) = (place.loc.x + place.size.w, place.loc.y + place.size.h);
        let at = (place.loc.y + 6..bottom - 6)
            .step_by(10)
            .flat_map(|y| (place.loc.x + 6..right - 6).step_by(10).map(move |x| (x, y)))
            .find(|at| !over.contains(*at))
            .expect("a point of it that shows");
        self.click_at(painel, (at.0.into(), at.1.into()));
    }

    /// The only rule's window, with `app` typed.
    fn open_the_rule(&mut self, painel: &mut Painel, seen: &Seen, app: &str) -> Vec<String> {
        self.go(painel, seen, "regras por aplicativo");
        let page = self.until(painel, seen, "the rule", |page| rules_listed(page).len() == 1);
        let before = rules_listed(&page);
        seen.click(page.find("button", &before[0]).unwrap());
        self.until(painel, seen, "the rule's window", |page| {
            page.find("button", "Gravar").is_some()
        });
        self.type_text(painel, app);
        before
    }

    /// Gravar of the rule's window in use, by the mouse: at its bottom right, looked for upwards.
    fn click_gravar(&mut self, painel: &mut Painel) {
        let window = self.in_use().unwrap();
        let place = self.state.space.element_geometry(&window).unwrap();
        let (x, bottom) = (place.loc.x + place.size.w - 60, place.loc.y + place.size.h);
        for y in (bottom - 90..bottom - 16).rev().step_by(8) {
            self.click_at(painel, (x.into(), y.into()));
            if self.state.space.elements().all(|shown| *shown != window) {
                return;
            }
        }
        // on a loaded machine the window goes after the last of the clicks
        self.run_until(painel, Path::new("no log"), "its window gone after Gravar", |k| {
            k.state.space.elements().all(|shown| *shown != window)
        });
    }
}

/// A rule refused while another program covers the Painel: its window waits, with what was typed, and the
/// Painel asks for attention. Back at the Painel, the window shows, with the reason, and saves.
#[test]
fn a_refused_rule_waits_for_the_user_while_another_program_covers_the_painel() {
    let mut away = Away::new("recusa-coberto", &["outro"], false, |_, _, _| {});
    away.waits();
    away.back();
    assert!(!away.window.asks_attention(), "seen");
    away.saves(1, "outro");
}

#[test]
fn a_refused_rule_waits_for_the_user_while_the_painel_is_minimised() {
    let mut away = Away::new("recusa-minimizado", &["outro"], false, |k, _, _| {
        let window = k.in_use().unwrap();
        k.state.minimize_window(&window);
    });
    away.waits();
    // the Painel is behind the other, which covers it whole
    away.koema_comp.state.minimize_window(&away.its);
    away.saves(1, "outro");
}

#[test]
fn a_refused_rule_waits_for_the_user_in_another_area() {
    let mut away = Away::new("recusa-area", &["outro"], false, |k, _, _| {
        command(k, r#"{"command":"new-workspace"}"#);
    });
    away.waits();
    command(&mut away.koema_comp, r#"{"command":"previous-workspace"}"#);
    away.saves(1, "outro");
}

/// A rule refused while a Painel of the Koema Shell, opened since Gravar, is over the Painel, or its
/// password window, which opens by itself: the keyboard stays there, and the rule's window has it after.
/// The real Koema Shell: needs `cargo build -p koema-shell --features test-server`.
#[test]
#[ignore]
fn a_refused_rule_takes_the_keyboard_from_no_painel_of_the_shell() {
    // the Widget that opens it, and its name; the last two with nothing pressed since Gravar, and with
    // a letter of the password typed
    for (case, widget, its_name) in [
        ("menu", "", "Menu Iniciar"),
        ("calendario", "calendar", "Calendário"),
        ("ajustes", "quick_settings", "Ajustes rápidos"),
        ("avisos", "notifications", "Notificações"),
        ("senha", "", "Autenticação necessária"),
        ("senha-digitada", "", "Autenticação necessária"),
    ] {
        eprintln!("{case}");
        let name = format!("recusa-sobre-{case}");
        let shell_seen = Seen::start(&format!("{name}-shell"));
        let mut buses = None;
        let (mut koema_comp, mut painel, config, seen) = open_seen(&name, |runtime_dir| {
            let system = seen::private_bus::Bus::system(runtime_dir);
            let polkitd = private_polkit::Polkitd::start(&system.address);
            buses = Some((seen::private_bus::Bus::session(runtime_dir), system, polkitd));
            std::fs::write(runtime_dir.join("polkit-helper"), "segredo\n").unwrap();
            std::fs::write(runtime_dir.join("shell-seen"), shell_seen.address()).unwrap();
            let config = runtime_dir.join("config/koema");
            std::fs::write(config.join("koema-comp.toml"), ONE_RULE).unwrap();
            let shown = if widget.is_empty() { "calendar" } else { widget };
            let ilha = format!("[[bar]]\nname = \"main\"\ncenter = [\"{shown}\"]\n");
            std::fs::write(config.join("island.toml"), ilha).unwrap();
        });
        let (session, _system, polkitd) = buses.unwrap();
        let (file, log) = (config.join("koema-comp.toml"), config.join("../../painel.log"));
        with_the_real_ilha(&mut koema_comp, &mut painel, &config, &log);
        if widget == "notifications" {
            // the count is on the Ilha only with something in the Histórico
            let app = session.connect();
            let hints = std::collections::HashMap::<String, glib::Variant>::new();
            let actions: Vec<String> = Vec::new();
            let args = ("Teste", 0u32, "", "sonda", "o corpo", actions, hints, 1i32);
            let service = "org.freedesktop.Notifications";
            app.call(
                Some(service),
                "/org/freedesktop/Notifications",
                service,
                "Notify",
                Some(&glib::variant::ToVariant::to_variant(&args)),
                None,
                gio::DBusCallFlags::NONE,
                -1,
                gio::Cancellable::NONE,
                |_| {},
            );
            app.flush_sync(gio::Cancellable::NONE).unwrap();
            koema_comp.until(&mut painel, &shell_seen, "the count", |page| {
                page.find("button", its_name).is_some()
            });
            koema_comp.wait(&mut painel, Duration::from_secs(2));
        }
        let window = koema_comp.in_use().unwrap();
        stall_the_disk(&file);
        koema_comp.open_the_rule(&mut painel, &seen, "outro");
        koema_comp.wait(&mut painel, Duration::from_millis(500));
        koema_comp.click_gravar(&mut painel);
        koema_comp.until(&mut painel, &seen, "its window gone", |page| gravar(page).is_empty());

        let focus = |k: &KoemaComp| k.state.seat.get_keyboard().unwrap().current_focus();
        if case.starts_with("senha") {
            koema_comp.run_until(&mut painel, &log, "the agent registered", |_| polkitd.registered());
            polkitd.begin("um", "É preciso a senha", "", &[koema_shell::polkit::own_uid()]);
        } else if widget.is_empty() {
            koema_comp.chord(&mut painel, &[ALT, 31]); // Alt + S
        } else {
            let map = smithay::desktop::layer_map_for_output(&koema_comp.outputs[0]);
            let ilha = map.layers().find(|layer| layer.namespace() == "koema-island").unwrap();
            let at = map.layer_geometry(ilha).unwrap();
            drop(map);
            let middle = (at.loc.x + at.size.w / 2, at.loc.y + at.size.h / 2);
            koema_comp.click_at(&mut painel, (middle.0.into(), middle.1.into()));
        }
        koema_comp.run_until(&mut painel, &log, "a Painel of the Shell with the keyboard", |k| {
            matches!(focus(k), Some(KeyboardFocusTarget::Surface(_)))
        });
        koema_comp.wait(&mut painel, Duration::from_secs(1));
        let open = focus(&koema_comp);
        // the window of the Shell with the keyboard: its Painels share a namespace, so only one is open
        let holder = |k: &KoemaComp| {
            let map = smithay::desktop::layer_map_for_output(&k.outputs[0]);
            let surface = match focus(k) {
                Some(KeyboardFocusTarget::Surface(surface)) => surface,
                _ => return None,
            };
            let panels = map.layers().filter(|layer| layer.namespace() == "koema-panel").count();
            let its = map.layers().find(|layer| *layer.wl_surface() == surface)?;
            Some((its.namespace().to_owned(), panels))
        };
        // what is typed: a letter in the Menu's search and in the password, else Tab, which moves the
        // keyboard to the next control
        let types = widget.is_empty();
        let at = |koema_comp: &mut KoemaComp, painel: &mut Painel| {
            let page = koema_comp.read(painel, &shell_seen);
            // the Shell's names end by the monitor's
            let its = page.names("window").into_iter().find(|name| name.starts_with(its_name));
            let page = page.window(its.unwrap_or_else(|| panic!("{case}: not open:\n{}", page.dump())));
            page.nodes().iter().find(|node| node.focused).cloned()
        };
        let reaches = |koema_comp: &mut KoemaComp, painel: &mut Painel| {
            let typed = |node: &Option<seen::Node>| {
                let node = node.as_ref().unwrap_or_else(|| panic!("{case}: no keyboard in {its_name}"));
                shell_seen.text(node).chars().count()
            };
            let before = at(koema_comp, painel);
            if types {
                let letters = typed(&before);
                koema_comp.type_text(painel, "a");
                koema_comp.wait(painel, Duration::from_millis(500));
                assert_eq!(typed(&at(koema_comp, painel)), letters + 1, "{case}: the letter is there");
            } else if widget == "quick_settings" {
                // every control is off, with no service here: only the Esc below is heard
                assert!(before.is_none(), "{case}: {}", before.unwrap().name);
                // `at` found «Ajustes rápidos» open; the only Painel of the Shell there is has the keyboard
                assert_eq!(holder(koema_comp), Some(("koema-panel".to_owned(), 1)), "{case}");
            } else {
                koema_comp.type_key(painel, TAB);
                koema_comp.wait(painel, Duration::from_millis(500));
                let name = |node: Option<seen::Node>| node.map(|node| (node.role, node.name));
                let after = name(at(koema_comp, painel));
                assert!(after.is_some(), "{case}: no keyboard in {its_name}");
                assert_ne!(after, name(before), "{case}: Tab is heard there");
            }
        };
        if case != "senha" {
            reaches(&mut koema_comp, &mut painel);
        }
        let_it_fail(&file);
        koema_comp.run_until(&mut painel, &file, "refused", |_| !made_first(&file).exists());
        koema_comp.wait(&mut painel, Duration::from_secs(2));
        assert!(gravar(&koema_comp.read(&mut painel, &seen)).is_empty(), "{case}: it waits");
        assert!(window.asks_attention(), "{case}");
        reaches(&mut koema_comp, &mut painel);
        assert_eq!(focus(&koema_comp), open, "{case}: the keyboard stays");

        // out of what was typed, then out of the Painel of the Shell
        for _ in 0..3 {
            if koema_comp.in_use().is_none() {
                koema_comp.type_key(&mut painel, ESC);
                koema_comp.wait(&mut painel, Duration::from_secs(1));
            }
        }
        if widget == "quick_settings" {
            let page = koema_comp.read(&mut painel, &shell_seen);
            let open = page.names("window").into_iter().any(|name| name.starts_with(its_name));
            assert!(!open, "{case}: Esc closed it:\n{}", page.dump());
        }
        koema_comp.until(&mut painel, &seen, "the rule's window, with why", |page| {
            page.window(RULE_WINDOW).says(NOT_SAVED_AT_ALL)
        });
        let its = koema_comp.in_use().expect("a window has the keyboard");
        assert_eq!(its.title(), RULE_WINDOW, "{case}");
        assert!(!window.asks_attention(), "{case}: seen");
    }
}

/// With nothing pressed anywhere since Gravar, the Painel is still what the user is at: another program
/// that opened by itself does not make the window wait.
#[test]
fn a_refused_rule_is_back_at_once_when_nothing_was_pressed_since_gravar() {
    let mut away = Away::new("recusa-na-hora", &["outro"], true, |_, _, _| {});
    away.refuse();
    away.saves(1, "outro");
}

/// Two rules' windows refused while the user is away are both back.
#[test]
fn a_second_refused_rule_waits_beside_the_first() {
    let mut away = Away::new("recusa-duas", &["outro", "terceiro"], false, |_, _, _| {});
    away.waits();
    away.back();
    away.saves(2, "outro");
    away.saves(1, "terceiro");
}

/// The user left with another rule's window open, which has the keyboard when they are back: the refused
/// one is back too.
#[test]
fn a_refused_rule_is_back_beside_the_window_the_user_left_open() {
    let mut away = Away::new("recusa-nova", &["outro"], false, |k, painel, seen| {
        let page = k.read(painel, seen);
        seen.click(page.find("button", "Nova regra").unwrap());
        k.until(painel, seen, "a new rule's window", |page| gravar(page).len() == 1);
    });
    away.waits();
    away.back();
    away.saves(2, "outro");
}

/// The Painel closed, from the Barra de Tarefas, while a rule waits: the first time the rule's window
/// shows instead, and nothing typed is lost unseen. With that window gone, it closes.
#[test]
fn closing_the_painel_shows_the_refused_rule_that_waits() {
    let mut away = Away::new("recusa-fecha", &["outro"], false, |_, _, _| {});
    away.waits();
    away.window.close();
    (away.koema_comp).until(&mut away.painel, &away.seen, "the rule's window", |page| gravar(page).len() == 1);
    // nor does it close with that window open
    away.window.close();
    away.koema_comp.wait(&mut away.painel, Duration::from_secs(1));
    away.saves(1, "outro");
    assert_eq!(away.painel.ended, None);
    away.koema_comp.closes(&mut away.painel, &away.window);
}

/// The Painel closed with a rule's window open: it does not close, and what was typed there is still to be
/// saved. With the window gone, it closes.
#[test]
fn closing_the_painel_keeps_the_rule_being_typed() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("fecha-regra", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/koema-comp.toml"), ONE_RULE).unwrap();
    });
    let (window, file) = (koema_comp.in_use().unwrap(), config.join("koema-comp.toml"));
    koema_comp.open_the_rule(&mut painel, &seen, "outro");
    window.close();
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(&gravar(&page)[0]);
    koema_comp.run_until(&mut painel, &file, "saved as typed", |_| {
        std::fs::read_to_string(&file).unwrap() == ONE_RULE.replace("koema", "outro")
    });
    koema_comp.until(&mut painel, &seen, "its window gone", |page| gravar(page).is_empty());
    koema_comp.closes(&mut painel, &window);
}

/// The same for the window of a shortcut's command; cancelled, it holds nothing back.
#[test]
fn closing_the_painel_keeps_the_command_being_typed() {
    let (mut koema_comp, mut painel, _, seen) = open_seen("fecha-comando", |_| {});
    let window = koema_comp.in_use().unwrap();
    koema_comp.go(&mut painel, &seen, "seus atalhos");
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", "Novo atalho").unwrap());
    koema_comp.until(&mut painel, &seen, "its window", |page| gravar(page).len() == 1);
    koema_comp.focus_on(&mut painel, &seen, "Gravar a combinação");
    koema_comp.type_key(&mut painel, TAB);
    let page = koema_comp.focus_on(&mut painel, &seen, "Comando");
    let field = page.nodes().iter().find(|node| node.focused && node.name == "Comando").unwrap().clone();
    koema_comp.type_text(&mut painel, "firefox");
    window.close();
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let page = koema_comp.read(&mut painel, &seen);
    assert_eq!(seen.text(&field), "firefox");
    // Gravar still answers: the combination is missing
    seen.click(&gravar(&page)[0]);
    let page = koema_comp.until(&mut painel, &seen, "why it is not saved", |page| {
        page.says("Grave a combinação.")
    });
    seen.click(page.find("button", "Cancelar").unwrap());
    koema_comp.until(&mut painel, &seen, "its window gone", |page| gravar(page).is_empty());
    koema_comp.closes(&mut painel, &window);
}

/// A new arrangement of the monitors still asks to be kept when the Painel, asked to close, shows the rule
/// that waits instead: it did not close, so nothing goes back.
#[test]
fn a_painel_that_does_not_close_leaves_the_arrangement_waiting() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("fecha-monitores", |runtime_dir| {
        write_confirmation(runtime_dir);
        std::fs::write(runtime_dir.join("config/koema/koema-comp.toml"), ONE_RULE).unwrap();
    });
    let (window, file) = (koema_comp.in_use().unwrap(), config.join("koema-comp.toml"));
    let turned = || std::fs::read_to_string(&file).unwrap().contains("rotation");
    go_to_the_rotation(&mut koema_comp, &mut painel, &seen);
    turn_the_monitor(&mut koema_comp, &mut painel, &seen);
    koema_comp.run_until(&mut painel, &file, "turned", |_| turned());
    let first = hold_saves(&config.join("appearance.toml"));
    fill_the_disk(&file);
    koema_comp.go(&mut painel, &seen, "texto grande");
    koema_comp.chord(&mut painel, &[RIGHT]);
    koema_comp.wait(&mut painel, Duration::from_millis(300));
    edit_the_rule(&mut koema_comp, &mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "its window gone", |page| gravar(page).is_empty());
    command(&mut koema_comp, r#"{"command":"new-workspace"}"#);
    koema_comp.wait(&mut painel, Duration::from_millis(500));
    let_saves_go(&first);
    koema_comp.run_until(&mut painel, &file, "refused", |_| window.asks_attention());
    window.close();
    let page = koema_comp.until(&mut painel, &seen, "the rule's window", |page| gravar(page).len() == 1);
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    assert!(turned(), "still to be kept or not");
    // closed at last, it goes back
    seen.click(page.window(RULE_WINDOW).find("button", "Cancelar").unwrap());
    koema_comp.until(&mut painel, &seen, "its window gone", |page| gravar(page).is_empty());
    koema_comp.closes(&mut painel, &window);
    assert!(!turned());
}

/// "Fechar todas as janelas" of the Painel's icon, in the real Barra de Tarefas, with a rule's window
/// open: that window stays, in front and with the keyboard, and saves what was typed in it. Needs
/// `cargo build -p koema-shell --features test-server`.
#[test]
#[ignore]
fn closing_all_from_the_real_bar_loses_nothing_typed_in_a_rule() {
    closes_all_from_the_real_bar("regra-fechar-todas", false, false);
    closes_all_from_the_real_bar("regra-fechar-monitor", true, false);
    closes_all_from_the_real_bar("regra-fechar-outro", false, true);
}

/// With the rule's window `apart`, on another monitor and the Painel minimised, it is alone in the icon
/// of that monitor's Barra, where the item is chosen. With `another` program in use, over both windows,
/// the rule's comes in front of it, and that program stays open.
fn closes_all_from_the_real_bar(name: &str, apart: bool, another: bool) {
    let (mut koema_comp, mut painel, config, seen) = open_seen(name, |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/koema-comp.toml"), ONE_RULE).unwrap();
    });
    let file = config.join("koema-comp.toml");
    if apart {
        let beside = &koema_comp.outputs[0];
        let (properties, mode) = (beside.physical_properties(), beside.current_mode().unwrap());
        let output = (koema_comp.state).add_output("headless-2".into(), properties, mode, Transform::Normal);
        koema_comp.outputs.push(output);
    }
    koema_shell::pinned::write(&config, &[]).unwrap();
    painel.shell = Some(shell_beside(config.parent().unwrap().parent().unwrap()));
    koema_comp.wait(&mut painel, Duration::from_secs(5));
    let painels = koema_comp.in_use().expect("the Painel in use");
    koema_comp.open_the_rule(&mut painel, &seen, "outro");
    let rule = koema_comp.in_use().unwrap();
    assert!(rule != painels);
    let screen = (koema_comp.state.space).output_geometry(koema_comp.outputs.last().unwrap()).unwrap();
    if apart {
        (koema_comp.state.space).map_element(rule.clone(), (screen.loc.x + 300, 200), false);
        koema_comp.state.minimize_window(&painels);
        koema_comp.wait(&mut painel, Duration::from_secs(1));
    }
    // a Painel by another name, on settings of its own: another program to the Barra, with its own icon
    let other = another.then(|| {
        let dir = runtime_dir(&format!("{name}-programa"));
        let its_config = dir.join("config/koema");
        std::fs::create_dir_all(&its_config).unwrap();
        std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_koema-painel"), dir.join("outro-programa")).unwrap();
        let log = dir.join("painel.log");
        let program = self::painel(&mut koema_comp, &dir, &its_config, &log, false, None);
        koema_comp.run_until(&mut painel, &log, "the other program in use", |k| {
            k.in_use().is_some_and(|its| its != rule && its != painels)
        });
        koema_comp.wait(&mut painel, Duration::from_secs(2));
        let its = koema_comp.in_use().unwrap();
        let space = &koema_comp.state.space;
        assert!(space.elements().last() == Some(&its), "{name}: the other program in front");
        let place = |window| space.element_geometry(window).unwrap();
        for under in [&rule, &painels] {
            assert!(place(&its).overlaps(place(under)), "{name}: over both windows");
        }
        (its, program)
    });
    // the Painel's icon, the last of the buttons, which are centred together, or the one before the other
    // program's
    let from_centre = if another { 24.0 } else { 48.0 };
    let middle = f64::from(screen.loc.x) + f64::from(screen.size.w) / 2.0;
    let icon = (middle + from_centre, f64::from(screen.size.h - 24));
    let time = koema_comp.time();
    koema_comp.state.pointer_motion(icon.into(), time);
    koema_comp.wait(&mut painel, Duration::from_millis(100));
    for state in [ButtonState::Pressed, ButtonState::Released] {
        let time = koema_comp.time();
        koema_comp.state.pointer_button(koema_comp::BTN_RIGHT, state, time);
        koema_comp.wait(&mut painel, Duration::from_millis(80));
    }
    koema_comp.run_until(&mut painel, &file, "the icon's menu with the keyboard", |k| {
        let keyboard = k.state.seat.get_keyboard().unwrap().current_focus();
        matches!(keyboard, Some(KeyboardFocusTarget::Surface(_)))
    });
    koema_comp.wait(&mut painel, Duration::from_millis(500));
    // its only item: the tests have no app file of the Painel's, to pin or to open
    koema_comp.chord(&mut painel, &[ENTER]);
    koema_comp.wait(&mut painel, Duration::from_secs(2));
    assert_eq!(painel.ended, None);
    assert!(koema_comp.in_use().as_ref() == Some(&rule), "{name}: the rule's window with the keyboard");
    assert!(koema_comp.state.space.elements().last() == Some(&rule), "{name}: in front");
    if let Some((its, _)) = &other {
        assert!(koema_comp.state.space.elements().any(|shown| shown == its), "the other program stays open");
    }
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", "Gravar").unwrap());
    koema_comp.run_until(&mut painel, &file, "saved as typed", |_| {
        std::fs::read_to_string(&file).unwrap() == ONE_RULE.replace("koema", "outro")
    });
}

/// The rule opened again while its first window waits: refused, both windows are back, each with its
/// reason. Either can be saved, over the rule the list shows by then.
#[test]
fn the_second_window_of_a_rule_the_full_disk_refuses_is_saved_after_the_first() {
    save_two_windows_of_a_rule("disco-cheio-mesma", 0);
}

/// The second saved first: the first, opened on the rule of before, does not save over it.
#[test]
fn the_first_window_of_a_rule_the_full_disk_refuses_does_not_save_over_the_second() {
    save_two_windows_of_a_rule("disco-cheio-mesma-2", 1);
}

/// A rule edited into the same as another, and edited again before the disk refuses both: its window
/// saves over it, and not over the other.
#[test]
fn a_rule_made_the_same_as_another_is_not_saved_over_it() {
    let two = |app: &str| format!("{}\n{}", ONE_RULE.replace("koema", app), ONE_RULE.replace("koema", "outro"));
    let (mut koema_comp, mut painel, config, seen) = open_seen("disco-cheio-iguais", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/koema-comp.toml"), two("koema")).unwrap();
    });
    let file = config.join("koema-comp.toml");
    let first = hold_saves(&config.join("appearance.toml"));
    fill_the_disk(&file);
    koema_comp.go(&mut painel, &seen, "texto grande");
    koema_comp.chord(&mut painel, &[RIGHT]);
    koema_comp.wait(&mut painel, Duration::from_millis(300));
    koema_comp.go(&mut painel, &seen, "regras por aplicativo");
    let page = koema_comp.until(&mut painel, &seen, "both rules", |page| rules_listed(page).len() == 2);
    let mut listed = rules_listed(&page);
    let before = listed.clone();
    for app in ["outro", "terceiro"] {
        let page = koema_comp.read(&mut painel, &seen);
        seen.click(page.find("button", &listed[0]).unwrap());
        koema_comp.until(&mut painel, &seen, "the rule's window", |page| page.find("button", "Gravar").is_some());
        koema_comp.type_text(&mut painel, app);
        let page = koema_comp.read(&mut painel, &seen);
        seen.click(page.find("button", "Gravar").unwrap());
        let page = koema_comp.until(&mut painel, &seen, "its window gone and the rule listed", |page| {
            page.window(RULE_WINDOW).nodes().is_empty() && rules_listed(page)[0].contains(app)
        });
        listed = rules_listed(&page);
    }
    let_saves_go(&first);
    let save = |page: &seen::Screen, window: usize| {
        let all: Vec<_> = (page.all("button").into_iter()).filter(|b| b.name == "Gravar").cloned().collect();
        all.get(window).cloned()
    };
    let long = Duration::from_secs(15);
    let page = koema_comp.until_within(&mut painel, &seen, long, "both windows back", |page| {
        rules_listed(page) == before && save(page, 1).is_some()
    });
    seen.click(&save(&page, 1).unwrap());
    koema_comp.run_until(&mut painel, &file, "saved", |_| std::fs::read_to_string(&file).unwrap() != two("koema"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), two("terceiro"));
}

fn save_two_windows_of_a_rule(name: &str, first_saved: usize) {
    let (mut koema_comp, mut painel, config, seen) = open_seen(name, |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/koema-comp.toml"), ONE_RULE).unwrap();
    });
    let file = config.join("koema-comp.toml");
    let first = hold_saves(&config.join("appearance.toml"));
    fill_the_disk(&file);
    koema_comp.go(&mut painel, &seen, "texto grande");
    koema_comp.chord(&mut painel, &[RIGHT]);
    koema_comp.wait(&mut painel, Duration::from_millis(300));
    let before = edit_the_rule(&mut koema_comp, &mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "its window gone and the rule listed", |page| {
        page.window(RULE_WINDOW).nodes().is_empty() && rules_listed(page) != before
    });
    edit_the_rule_as(&mut koema_comp, &mut painel, &seen, "terceiro");
    koema_comp.until(&mut painel, &seen, "the second gone too", |page| {
        page.window(RULE_WINDOW).nodes().is_empty()
    });
    let_saves_go(&first);
    let long = Duration::from_secs(15);
    let gravar = |page: &seen::Screen, window: usize| {
        let all: Vec<_> = (page.all("button").into_iter()).filter(|b| b.name == "Gravar").cloned().collect();
        all.get(window).cloned()
    };
    let page = koema_comp.until_within(&mut painel, &seen, long, "both windows back", |page| {
        rules_listed(page) == before && gravar(page, 1).is_some()
    });
    seen.click(&gravar(&page, first_saved).unwrap());
    let holds = |app: &str| std::fs::read_to_string(&file).unwrap() == ONE_RULE.replace("koema", app);
    let saved = ["outro", "terceiro"][first_saved];
    koema_comp.run_until(&mut painel, &file, "saved", |_| holds(saved));
    let page = koema_comp.until(&mut painel, &seen, "its window gone and the rule listed", |page| {
        gravar(page, 1).is_none() && rules_listed(page).iter().any(|rule| rule.contains(saved))
    });
    seen.click(&gravar(&page, 0).unwrap());
    if first_saved == 0 {
        koema_comp.run_until(&mut painel, &file, "saved", |_| holds("terceiro"));
        koema_comp.until(&mut painel, &seen, "that window gone", |page| gravar(page, 0).is_none());
    } else {
        koema_comp.until(&mut painel, &seen, "the rule of before is not there", |page| {
            page.says("a regra não está mais no arquivo") && gravar(page, 0).is_some()
        });
        assert!(holds("terceiro"));
    }
}

/// The reason goes when the file has another value there, whoever wrote it, and does not hide what is
/// wrong with that one.
#[test]
fn why_an_option_was_not_saved_goes_when_the_file_changes() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("disco-cheio-velho", |_| {});
    let file = config.join("koema-comp.toml");
    let name = "Foco segue o mouse";
    let line = |page: &seen::Screen| page.holding("group", name);
    let long = Duration::from_secs(15);
    for (now, wrong) in [("true", false), ("3", true)] {
        koema_comp.go(&mut painel, &seen, "foco segue o mouse");
        fill_the_disk(&file);
        koema_comp.type_key(&mut painel, SPACE);
        koema_comp.until_within(&mut painel, &seen, long, "told in its line", |page| line(page).says(NOT_SAVED));
        // another option of the file does not answer for this one
        std::fs::write(&file, "[keyboard]\nrepeat_rate = 30\n").unwrap();
        koema_comp.wait(&mut painel, Duration::from_secs(1));
        assert!(line(&koema_comp.read(&mut painel, &seen)).says(NOT_SAVED));
        std::fs::write(&file, format!("[tiling]\nfocus_follows_mouse = {now}\n")).unwrap();
        koema_comp.until_within(&mut painel, &seen, long, "nothing told", |page| {
            let line = line(page);
            let told = |text: &str| line.names("label").iter().any(|label| label.contains(text));
            !told(NOT_SAVED) && told("O valor no arquivo não vale") == wrong
        });
        std::fs::remove_file(&file).unwrap();
        koema_comp.wait(&mut painel, Duration::from_secs(1));
    }
}

/// The reason left by Apagar in the rules' line goes with a rule saved in its window.
#[test]
fn why_a_rule_was_not_taken_out_goes_when_another_is_saved() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("disco-cheio-apagar", |runtime_dir| {
        // an empty file would take no room of the disk
        let text = format!("[keyboard]\nrepeat_rate = 30\n{ONE_RULE}");
        std::fs::write(runtime_dir.join("config/koema/koema-comp.toml"), text).unwrap();
    });
    koema_comp.go(&mut painel, &seen, "regras por aplicativo");
    let page = koema_comp.until(&mut painel, &seen, "the rule", |page| rules_listed(page).len() == 1);
    fill_the_disk(&config.join("koema-comp.toml"));
    let gone = rules_listed(&page)[0].replacen("Editar", "Apagar", 1);
    seen.click(page.find("button", &gone).unwrap());
    let long = Duration::from_secs(15);
    koema_comp.until_within(&mut painel, &seen, long, "told", |page| page.says(NOT_SAVED));
    edit_the_rule(&mut koema_comp, &mut painel, &seen);
    koema_comp.until_within(&mut painel, &seen, long, "saved, and nothing told", |page| {
        rules_listed(page).iter().any(|rule| rule.contains("outro")) && !page.says(NOT_SAVED)
    });
}

/// A shortcut the disk refuses says so in its line, which says nothing more once all of them go back to
/// their defaults.
#[test]
fn a_shortcut_the_full_disk_refuses_says_why_until_all_go_back() {
    let taken = "[shortcuts]\nclose_window = \"Mod+Q\"\n";
    let (mut koema_comp, mut painel, config, seen) = open_seen("disco-cheio-atalho", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/koema-comp.toml"), taken).unwrap();
    });
    let file = config.join("koema-comp.toml");
    let name = "Abrir o terminal";
    koema_comp.go(&mut painel, &seen, "abrir o terminal");
    fill_the_disk(&file);
    // Deixar sem atalho, beside the recorder
    koema_comp.chord(&mut painel, &[TAB]);
    koema_comp.type_key(&mut painel, SPACE);
    let long = Duration::from_secs(15);
    koema_comp.until_within(&mut painel, &seen, long, "told in its line", |page| {
        page.holding("group", name).says(NOT_SAVED)
    });
    assert_eq!(std::fs::read_to_string(&file).unwrap(), taken);
    koema_comp.go(&mut painel, &seen, "brigarem");
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.run_until(&mut painel, &file, "all back", |_| {
        std::fs::read_to_string(&file).is_ok_and(|text| !text.contains("Mod+Q"))
    });
    koema_comp.until_within(&mut painel, &seen, long, "nothing told", |page| !page.says(NOT_SAVED));
}

/// Taking the keys of another action is no «all go back»: refused, its own line says why, and saved, the
/// reasons of the others stay.
#[test]
fn a_combination_taken_from_another_leaves_the_reasons_of_the_rest() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("disco-cheio-troca", |runtime_dir| {
        let mine = "[shortcuts]\nnew_workspace = \"Mod+Ctrl+W\"\nremove_workspace = \"\"\n";
        std::fs::write(runtime_dir.join("config/koema/koema-comp.toml"), mine).unwrap();
    });
    let file = config.join("koema-comp.toml");
    let told = |page: &seen::Screen, name: &str| page.holding("group", name).says(NOT_SAVED);
    let (terminal, remove) = ("Abrir o terminal", "Remover a Área de Trabalho");
    let long = Duration::from_secs(15);
    koema_comp.go(&mut painel, &seen, "abrir o terminal");
    fill_the_disk(&file);
    koema_comp.chord(&mut painel, &[TAB]);
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.until_within(&mut painel, &seen, long, "told in its line", |page| told(page, terminal));
    for full in [true, false] {
        if full {
            fill_the_disk(&file);
        }
        koema_comp.go(&mut painel, &seen, "remover a area de trabalho");
        let back = format!("Voltar ao padrão: {remove}");
        koema_comp.back_to(&mut painel, &seen, "button", &back);
        koema_comp.chord(&mut painel, &[SPACE]);
        koema_comp.tab_to(&mut painel, &seen, "button", "Trocar");
        koema_comp.type_key(&mut painel, SPACE);
        koema_comp.until_within(&mut painel, &seen, long, "its own line, and the other's", |page| {
            told(page, remove) == full && told(page, terminal)
        });
    }
    koema_comp.run_until(&mut painel, &file, "taken", |_| {
        std::fs::read_to_string(&file).is_ok_and(|text| text.contains("new_workspace = \"\""))
    });
    assert!(told(&koema_comp.read(&mut painel, &seen), terminal));
}

/// The Ilha's line says it too.
#[test]
fn a_bar_the_full_disk_refuses_says_why_in_its_line() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("disco-cheio-ilha", |_| {});
    let file = config.join("island.toml");
    koema_comp.go(&mut painel, &seen, "barras da ilha");
    koema_comp.tab_to(&mut painel, &seen, "toggle button", "Inteira");
    let whole = |page: &seen::Screen| page.find("toggle button", "Inteira").is_some_and(|width| width.chosen);
    let before = whole(&koema_comp.read(&mut painel, &seen));
    fill_the_disk(&file);
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.until_within(&mut painel, &seen, Duration::from_secs(15), "told and back", |page| {
        page.says(NOT_SAVED) && whole(page) == before
    });
}

/// In Monitores the reason goes when the file has another arrangement.
#[test]
fn why_an_arrangement_was_not_saved_goes_when_the_file_changes() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("disco-cheio-arranjo-velho", write_confirmation);
    let file = config.join("koema-comp.toml");
    refuse_the_rotation(&mut koema_comp, &mut painel, &seen, &file, Disk::Full);
    let other = "[keyboard]\nrepeat_rate = 30\n";
    std::fs::write(&file, other).unwrap();
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    assert!(koema_comp.read(&mut painel, &seen).says(NOT_SAVED), "that is of another option");
    let turned = "[[arrangement]]\n[[arrangement.monitor]]\nmake = \"Koema\"\nmodel = \"Headless\"\nserial = \"1\"\n";
    std::fs::write(&file, format!("{other}{turned}")).unwrap();
    koema_comp.until_within(&mut painel, &seen, Duration::from_secs(15), "nothing told", |page| {
        !page.says(NOT_SAVED)
    });
}

/// The screen reader says each reason once, as it comes.
#[test]
fn the_screen_reader_says_why_a_save_was_refused() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("disco-cheio-falado", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/koema-comp.toml"), ONE_RULE).unwrap();
        with_a_terminal(runtime_dir);
    });
    let file = config.join("koema-comp.toml");
    let said = seen.announcements();
    let once = |koema_comp: &mut KoemaComp, painel: &mut Painel, what: &str| {
        let mut told = Vec::new();
        koema_comp.run_until(painel, &file, what, |_| {
            told.extend(said.take());
            !told.is_empty()
        });
        // and not again as the files are read again
        std::fs::write(config.join("shell.toml"), format!("# {what}\n")).unwrap();
        koema_comp.wait(painel, Duration::from_secs(1));
        told.extend(said.take());
        assert_eq!(told, [NOT_SAVED], "{what}");
    };
    koema_comp.go(&mut painel, &seen, "foco segue o mouse");
    for time in ["an option", "the same option again"] {
        fill_the_disk(&file);
        koema_comp.type_key(&mut painel, SPACE);
        koema_comp.run_until(&mut painel, &file, "the save refused", |_| !made_first(&file).is_symlink());
        once(&mut koema_comp, &mut painel, time);
    }
    fill_the_disk(&config.join("media.toml"));
    koema_comp.go(&mut painel, &seen, "capas");
    koema_comp.type_key(&mut painel, SPACE);
    once(&mut koema_comp, &mut painel, "a media option");
    refuse_the_terminal(&mut koema_comp, &mut painel, &seen, &file, Disk::Full);
    once(&mut koema_comp, &mut painel, "the terminal");
    refuse_the_rotation(&mut koema_comp, &mut painel, &seen, &file, Disk::Full);
    once(&mut koema_comp, &mut painel, "the monitors");
    koema_comp.state.window_mode = true;
    fill_the_disk(&file);
    edit_the_rule(&mut koema_comp, &mut painel, &seen);
    koema_comp.run_until(&mut painel, &file, "the save refused", |_| !made_first(&file).is_symlink());
    once(&mut koema_comp, &mut painel, "a rule");
}

/// Not compared: a rule and an option the disk refuses.
#[test]
#[ignore = "takes pictures"]
fn pictures_of_what_the_disk_refuses() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    for (scheme, look) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
        let (mut koema_comp, mut painel, config, seen) =
            open_seen(&format!("fotos-disco-cheio-{scheme}"), |runtime_dir| {
                let dir = runtime_dir.join("config/koema");
                std::fs::write(dir.join("koema-comp.toml"), ONE_RULE).unwrap();
                std::fs::write(dir.join("shell.toml"), look).unwrap();
                with_a_terminal(runtime_dir);
            });
        let output = koema_comp.outputs[0].clone();
        let file = config.join("koema-comp.toml");
        refuse_the_terminal(&mut koema_comp, &mut painel, &seen, &file, Disk::Full);
        camera.take(
            &mut koema_comp.state,
            &output,
            &format!("disco-cheio-terminal-{scheme}"),
        );
        refuse_the_rotation(&mut koema_comp, &mut painel, &seen, &file, Disk::Full);
        camera.take(
            &mut koema_comp.state,
            &output,
            &format!("disco-cheio-monitores-{scheme}"),
        );
        koema_comp.state.window_mode = true;
        koema_comp.go(&mut painel, &seen, "foco segue o mouse");
        fill_the_disk(&config.join("koema-comp.toml"));
        koema_comp.type_key(&mut painel, SPACE);
        koema_comp.wait(&mut painel, Duration::from_secs(3));
        camera.take(&mut koema_comp.state, &output, &format!("disco-cheio-opcao-{scheme}"));
        koema_comp.type_key(&mut painel, SPACE);
        koema_comp.wait(&mut painel, Duration::from_secs(1));
        fill_the_disk(&config.join("koema-comp.toml"));
        edit_the_rule(&mut koema_comp, &mut painel, &seen);
        koema_comp.wait(&mut painel, Duration::from_secs(3));
        camera.take(&mut koema_comp.state, &output, &format!("disco-cheio-regra-{scheme}"));
    }
}

/// Not compared: the longest reason in the narrowest place, the terminal's line, and the full disk's in an
/// option's, in the three languages and both Temas, with the text at 1 and at 1.5.
#[test]
#[ignore = "takes pictures"]
fn pictures_of_each_reason_in_the_three_languages() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let languages = [
        ("pt", "Foco segue o mouse", "Padrão: $TERMINAL, foot ou outro"),
        ("en", "Focus follows mouse", "Default: $TERMINAL, foot, or another"),
        ("es", "El foco sigue al mouse", "Predeterminado: $TERMINAL, foot u otro"),
    ];
    let looks = [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")];
    for (language, option, terminal) in languages {
        for (scheme, look) in looks {
            for (size, scale) in [("1", ""), ("1,5", "[accessibility]\ntext_scale = 1.5\n")] {
                let name = format!("{language}-{scheme}-{size}");
                let on = |page: &str| {
                    open_seen(&format!("fotos-motivo-{page}-{name}"), |runtime_dir| {
                        let dir = runtime_dir.join("config/koema");
                        std::fs::write(dir.join("shell.toml"), look).unwrap();
                        std::fs::write(dir.join("appearance.toml"), scale).unwrap();
                        std::fs::write(runtime_dir.join("painel-args"), format!("--pagina {page}")).unwrap();
                        fontes_page::suspension::speak(runtime_dir, language);
                        with_a_terminal(runtime_dir);
                    })
                };
                let (mut koema_comp, mut painel, config, seen) = on("aplicativos");
                let output = koema_comp.outputs[0].clone();
                let page = koema_comp.until(&mut painel, &seen, "the terminal's list", |page| {
                    (page.all("combo box").last()).is_some_and(|list| list.name == terminal)
                });
                let last = page.all("combo box").len() - 1;
                protect(&config, true);
                let choices = [terminal, "koema-test-terminal"];
                koema_comp.pick(&mut painel, &seen, last, &choices, "koema-test-terminal");
                koema_comp.wait(&mut painel, Duration::from_secs(2));
                koema_comp.scroll_the_page(&mut painel, 30);
                koema_comp.wait(&mut painel, Duration::from_secs(1));
                protect(&config, false);
                camera.take(&mut koema_comp.state, &output, &format!("motivo-terminal-{name}"));

                let (mut koema_comp, mut painel, config, seen) = on("tiling");
                let output = koema_comp.outputs[0].clone();
                let page = koema_comp.until(&mut painel, &seen, "the option", |page| {
                    page.find("switch", option).is_some()
                });
                fill_the_disk(&config.join("koema-comp.toml"));
                // the keyboard brings its line in sight
                koema_comp.chord(&mut painel, &[CTRL, F]);
                koema_comp.wait(&mut painel, Duration::from_millis(500));
                koema_comp.type_text(&mut painel, &option.to_lowercase());
                koema_comp.type_key(&mut painel, ENTER);
                koema_comp.wait(&mut painel, Duration::from_secs(1));
                seen.click(page.find("switch", option).unwrap());
                koema_comp.wait(&mut painel, Duration::from_secs(3));
                camera.take(&mut koema_comp.state, &output, &format!("motivo-opcao-{name}"));
            }
        }
    }
}

/// While a save waits for a busy disk the window goes on hearing the keys and showing what they
/// do, and the file ends with the last one.
#[test]
fn a_save_that_waits_for_the_disk_does_not_hold_the_window() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("disco-ocupado", |_| {});
    let file = config.join("koema-comp.toml");
    koema_comp.go(&mut painel, &seen, "cantos das janelas");
    let held = hold_saves(&file);
    for _ in 0..5 {
        koema_comp.chord(&mut painel, &[RIGHT]);
        koema_comp.wait(&mut painel, Duration::from_millis(160));
    }
    let long = Duration::from_secs(10);
    koema_comp.until_within(&mut painel, &seen, long, "each key counted", |page| {
        page.says("13")
    });
    // the file changed by hand meanwhile: read again, it does not have what was chosen here yet
    std::fs::write(&file, "# by hand\n").unwrap();
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    koema_comp.until_within(&mut painel, &seen, long, "what was chosen kept", |page| {
        page.says("13")
    });
    assert!(held.exists(), "still held");
    let_saves_go(&held);
    // on a failure it prints the file
    koema_comp.run_until(&mut painel, &file, "the last key in the file", |_| {
        std::fs::read_to_string(&file).is_ok_and(|text| text.contains("corner_radius = 13"))
    });
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    koema_comp.until(&mut painel, &seen, "and shown", |page| page.says("13"));
}

/// The window closed while a save waits: the Painel ends only once what was asked for is written.
#[test]
fn the_window_closed_with_a_save_waiting_loses_none() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("disco-ocupado-fecha", |_| {});
    let file = config.join("koema-comp.toml");
    koema_comp.go(&mut painel, &seen, "cantos das janelas");
    let held = hold_saves(&file);
    for _ in 0..2 {
        koema_comp.chord(&mut painel, &[RIGHT]);
        koema_comp.wait(&mut painel, Duration::from_millis(300));
    }
    let window = koema_comp.state.space.elements().next().unwrap().clone();
    window.toplevel().unwrap().send_close();
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    assert_eq!(painel.ended, None, "it waits for the save");
    let_saves_go(&held);
    let deadline = Instant::now() + TIMEOUT;
    while painel.ended.is_none() && Instant::now() < deadline {
        koema_comp.wait(&mut painel, Duration::from_millis(50));
    }
    assert!(painel.ended.is_some_and(|status| status.success()), "{:?}", painel.ended);
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    assert!(text.contains("corner_radius = 10"), "{text}");
}

/// A list changed twice while the disk is busy: the second change is made on what the first left, on
/// the screen and in the file.
#[test]
fn a_list_changed_twice_while_a_save_waits_keeps_both_changes() {
    let apps = ["koema-test-alfa", "koema-test-beta", "koema-test-gama"];
    let ids = apps.map(|app| format!("{app}.desktop"));
    let (mut koema_comp, mut painel, config, seen) = open_seen("disco-ocupado-lista", |runtime_dir| {
        let applications = runtime_dir.join("data/applications");
        std::fs::create_dir_all(&applications).unwrap();
        for app in apps {
            let entry = format!("[Desktop Entry]\nType=Application\nName={app}\nExec=true\n");
            std::fs::write(applications.join(format!("{app}.desktop")), entry).unwrap();
        }
        koema_shell::pinned::write(&runtime_dir.join("config/koema"), &ids).unwrap();
    });
    koema_comp.go(&mut painel, &seen, "cantos das janelas");
    let held = hold_saves(&config.join("koema-comp.toml"));
    koema_comp.chord(&mut painel, &[RIGHT]);
    koema_comp.wait(&mut painel, Duration::from_millis(300));
    koema_comp.go(&mut painel, &seen, "aplicativos fixados");
    // the first app's Mover para baixo, twice, as fast as a person
    for _ in 0..2 {
        koema_comp.type_key(&mut painel, SPACE);
        koema_comp.wait(&mut painel, Duration::from_millis(200));
    }
    assert!(held.exists(), "still held");
    let_saves_go(&held);
    let file = config.join(koema_shell::pinned::FILE);
    let order = || {
        let text = std::fs::read_to_string(&file).unwrap();
        let mut found: Vec<_> = (0..apps.len()).filter_map(|i| Some((text.find(apps[i])?, i))).collect();
        found.sort();
        found.into_iter().map(|(_, i)| i).collect::<Vec<_>>()
    };
    koema_comp.run_until(&mut painel, &file, "the first app down twice", |_| order() == [1, 2, 0]);
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    assert_eq!(order(), [1, 2, 0], "and nothing after");
}

/// The keyboard's layouts changed twice while the disk is busy: the second change is made on what the
/// first left, on the screen and in the file.
#[test]
fn layouts_changed_twice_while_a_save_waits_keep_both_changes() {
    let written = "[keyboard]\nlayouts = [{ layout = \"br\" }, { layout = \"us\" }, { layout = \"mv\" }]\n";
    let (mut koema_comp, mut painel, config, seen) = open_seen("disco-ocupado-layouts", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/koema-comp.toml"), written).unwrap();
    });
    let file = config.join("koema-comp.toml");
    koema_comp.go(&mut painel, &seen, "layouts do teclado");
    let held = hold_saves(&file);
    // the first layout down, twice
    for _ in 0..2 {
        koema_comp.press_button(&mut painel, &seen, "Mover para baixo: Portuguese (Brazil)");
    }
    assert!(held.exists(), "still held");
    let_saves_go(&held);
    koema_comp.run_until(&mut painel, &file, "the layout down twice", |_| {
        keyboard(&config).0 == ["us", "mv", "br"]
    });
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    assert_eq!(keyboard(&config).0, ["us", "mv", "br"], "and nothing after");
}

/// Two XKB options taken out while the disk is busy: the second is taken from what the first left.
#[test]
fn options_taken_out_one_after_the_other_while_a_save_waits_are_both_out() {
    let written = "[keyboard]\noptions = [\"caps:escape\", \"compose:ralt\"]\n";
    let (mut koema_comp, mut painel, config, seen) = open_seen("disco-ocupado-opcoes", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/koema-comp.toml"), written).unwrap();
    });
    let file = config.join("koema-comp.toml");
    koema_comp.go(&mut painel, &seen, "opcoes do teclado");
    let held = hold_saves(&file);
    for name in ["Caps Lock", "Compose"] {
        koema_comp.press_button_where(&mut painel, &seen, |button| {
            button.starts_with("Tirar da lista: ") && button.contains(name)
        });
    }
    assert!(held.exists(), "still held");
    let_saves_go(&held);
    koema_comp.run_until(&mut painel, &file, "both options out", |_| {
        keyboard(&config).1.is_empty()
    });
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    assert_eq!(keyboard(&config).1, Vec::<String>::new(), "and nothing after");
}

/// Two of the user's shortcuts deleted while another file's save waits for the disk: each Apagar
/// takes the one its row shows.
#[test]
fn shortcuts_deleted_one_after_the_other_while_a_save_waits_are_the_ones_chosen() {
    let custom = |key: &str, command: &str| {
        format!("\n[[shortcuts.custom]]\nkeys = \"Mod+Ctrl+{key}\"\ncommand = [\"{command}\"]\n")
    };
    let written = [("J", "alfa"), ("K", "beta"), ("L", "gama")].map(|(key, command)| custom(key, command)).concat();
    let (mut koema_comp, mut painel, config, seen) = open_seen("disco-ocupado-atalhos", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/koema-comp.toml"), &written).unwrap();
    });
    let file = config.join("koema-comp.toml");
    let held = hold_saves(&config.join("appearance.toml"));
    koema_comp.go(&mut painel, &seen, "texto grande");
    koema_comp.chord(&mut painel, &[RIGHT]);
    koema_comp.wait(&mut painel, Duration::from_millis(300));
    koema_comp.go(&mut painel, &seen, "seus atalhos");
    for command in ["alfa", "beta"] {
        koema_comp.press_button(&mut painel, &seen, &format!("Apagar: {command}"));
    }
    assert!(held.exists(), "still held");
    let_saves_go(&held);
    saved!(koema_comp, &mut painel, &file, |text| {
        text != written && !text.contains("alfa") && !text.contains("beta")
    });
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let left = koema_config::load(&config, &koema_config::koema_comp::KoemaComp::default()).config;
    let commands: Vec<_> = left.shortcuts.custom.iter().map(|custom| custom.command.join(" ")).collect();
    assert_eq!(commands, ["gama"]);
}

/// The window closed with a save waiting and opened again: it shows what was chosen, and what is
/// chosen in it is the last thing written.
#[test]
fn opened_again_with_a_save_waiting_it_goes_on_from_what_was_chosen() {
    let (mut koema_comp, mut painel, config, seen, bus, runtime) = open_on_session("disco-ocupado-reabre", "");
    let file = config.join("koema-comp.toml");
    koema_comp.go(&mut painel, &seen, "cantos das janelas");
    let held = hold_saves(&file);
    for _ in 0..2 {
        koema_comp.chord(&mut painel, &[RIGHT]);
        koema_comp.wait(&mut painel, Duration::from_millis(300));
    }
    let window = koema_comp.state.space.elements().next().unwrap().clone();
    window.toplevel().unwrap().send_close();
    koema_comp.run_until(&mut painel, &file, "the window closed", |k| {
        k.state.space.elements().next().is_none()
    });
    let mut second = start_again(&bus, &runtime, &config, &[]);
    koema_comp.run_until(&mut painel, &file, "the window again", |k| {
        k.a_window_has_the_keyboard()
    });
    second.wait().unwrap();
    koema_comp.go(&mut painel, &seen, "cantos das janelas");
    koema_comp.until(&mut painel, &seen, "what was chosen", |page| page.says("10"));
    koema_comp.chord(&mut painel, &[RIGHT]);
    koema_comp.wait(&mut painel, Duration::from_millis(300));
    assert!(held.exists(), "still held");
    let_saves_go(&held);
    koema_comp.run_until(&mut painel, &file, "the last one in the file", |_| {
        std::fs::read_to_string(&file).is_ok_and(|text| text.contains("corner_radius = 11"))
    });
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("corner_radius = 11"), "{text}");
}

/// A slider's change is written some time after its last step: a window closed before that time is
/// over loses nothing.
#[test]
fn a_slider_moved_just_before_the_window_closes_is_written() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("fecha-no-deslizante", |_| {});
    let file = config.join("koema-comp.toml");
    koema_comp.go(&mut painel, &seen, "cantos das janelas");
    let window = koema_comp.state.space.elements().next().unwrap().clone();
    // the key and the request to close go to the Painel together, with no wait between them
    for state in [KeyState::Pressed, KeyState::Released] {
        let time = koema_comp.time();
        koema_comp.state.key(Keycode::new(RIGHT + 8), state, time);
    }
    koema_comp.closes(&mut painel, &window);
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    assert!(text.contains("corner_radius"), "the last step is lost: {text:?}");
}

impl KoemaComp {
    /// `keys` held down together and let go, with no wait between them.
    fn at_once(&mut self, keys: &[u32]) {
        let down = keys.iter().map(|key| (*key, KeyState::Pressed));
        let up = keys.iter().rev().map(|key| (*key, KeyState::Released));
        for (key, state) in down.chain(up).collect::<Vec<_>>() {
            let time = self.time();
            self.state.key(Keycode::new(key + 8), state, time);
        }
    }

    /// `keys` and the request to close, sent to the Painel with no wait between them; until it has ended.
    fn closes_with(&mut self, painel: &mut Painel, keys: &[u32]) {
        let window = self.state.space.elements().next().unwrap().clone();
        self.at_once(keys);
        self.closes(painel, &window);
    }
}

/// The letters of the title are written some time after the last step too.
#[test]
fn the_letters_of_the_title_changed_just_before_the_window_closes_are_written() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("fecha-nas-letras", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), ILHA_PADRAO).unwrap();
    });
    koema_comp.search(&mut painel, &seen, "letras do titulo");
    koema_comp.until(&mut painel, &seen, "the letters, with the keyboard", |page| {
        (page.find("spin button", "Letras do título")).is_some_and(|letters| letters.focused)
    });
    koema_comp.closes_with(&mut painel, &[UP]);
    let text = std::fs::read_to_string(config.join("island.toml")).unwrap();
    assert!(text.contains("max_length"), "the last step is lost: {text:?}");
}

/// A name chosen in a list is written once the list is done with it.
#[test]
fn a_name_chosen_just_before_the_window_closes_is_written() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("fecha-na-lista", |_| {});
    koema_comp.go(&mut painel, &seen, "layout padrao");
    for key in [SPACE, DOWN, DOWN, DOWN] {
        koema_comp.type_key(&mut painel, key);
        koema_comp.wait(&mut painel, Duration::from_millis(400));
    }
    koema_comp.closes_with(&mut painel, &[ENTER]);
    let text = std::fs::read_to_string(config.join("koema-comp.toml")).unwrap_or_default();
    assert!(text.contains("default_layout"), "the choice is lost: {text:?}");
}

/// A combination recorded is written once its recorder is taken away.
#[test]
fn a_shortcut_recorded_just_before_the_window_closes_is_written() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("fecha-no-atalho", |_| {});
    koema_comp.go(&mut painel, &seen, "fechar a janela");
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.wait(&mut painel, Duration::from_millis(400));
    koema_comp.shows(&mut painel, &seen, "Fechar a janela", WAITING, None);
    koema_comp.closes_with(&mut painel, &[ALT, SHIFT, Q]);
    let text = std::fs::read_to_string(config.join("koema-comp.toml")).unwrap_or_default();
    assert!(text.contains("Mod+Shift+Q"), "the combination is lost: {text:?}");
}

/// A Widget dropped in the preview is written once the drop is over.
#[test]
fn a_widget_dropped_just_before_the_window_closes_is_written() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("fecha-no-arrasto", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), ILHA).unwrap();
    });
    koema_comp.go(&mut painel, &seen, "ilha");
    let page = koema_comp.until(&mut painel, &seen, "the preview", |page| {
        preview(page) == ["workspaces", "clock", "volume"]
    });
    let clock = "Relógio: Esquerda, posição 2 de 2";
    let from = koema_comp.spot(&seen, &page, "list item", clock, (0.5, 0.5));
    let to = koema_comp.spot(&seen, &page, "list", "Centro", (0.5, 0.5));
    koema_comp.drag_to(&mut painel, from, to);
    let window = koema_comp.state.space.elements().next().unwrap().clone();
    let time = koema_comp.time();
    koema_comp.state.pointer_button(BTN_LEFT, ButtonState::Released, time);
    koema_comp.closes(&mut painel, &window);
    let written = [[strings(&["workspaces"]), strings(&["clock"]), strings(&["volume"])]];
    assert_eq!(zonas(&config), written, "the drop is lost");
}

/// What closing writes is not the arrangement of the monitors that nobody confirmed: it goes back, and
/// the last step of a slider moved after it stays.
#[test]
fn closing_writes_a_slider_s_last_step_and_still_undoes_the_monitors() {
    ends_with_monitors_unconfirmed("fecha-nos-monitores", |mut koema_comp, mut painel| {
        let window = koema_comp.state.space.elements().next().unwrap().clone();
        koema_comp.closes(&mut painel, &window);
    });
}

/// So does the end of the session, which asks no window to close: Koema Comp goes away.
#[test]
fn the_end_of_the_session_writes_a_slider_s_last_step_and_undoes_the_monitors() {
    ends_with_monitors_unconfirmed("sessao-nos-monitores", ends_with_the_session);
}

/// And the signals that end the programs of a session, one right after the other, whichever comes first.
#[test]
fn a_signal_to_end_writes_a_slider_s_last_step_and_undoes_the_monitors() {
    ends_with_signals("sinal-nos-monitores", &["-HUP", "-TERM", "-HUP"]);
}

#[test]
fn a_hangup_alone_writes_a_slider_s_last_step_and_undoes_the_monitors() {
    ends_with_signals("desligado-nos-monitores", &["-HUP"]);
}

fn ends_with_signals(name: &str, signals: &[&str]) {
    ends_with_monitors_unconfirmed(name, |mut koema_comp, mut painel| {
        for signal in signals {
            let sent = Command::new("kill").args([*signal, &painel.child.id().to_string()]).status();
            assert!(sent.unwrap().success());
        }
        let deadline = Instant::now() + TIMEOUT;
        while painel.ended.is_none() && Instant::now() < deadline {
            koema_comp.wait(&mut painel, Duration::from_millis(20));
        }
        assert!(painel.ended.is_some(), "still there");
    });
}

/// A save of the same file that still waited, and that the disk refuses as the session ends, does not take
/// the way back of the monitors with it.
#[test]
fn a_save_refused_as_the_session_ends_still_undoes_the_monitors() {
    let name = "sessao-recusa-na-fila";
    let (mut koema_comp, mut painel, config, seen) = open_on_twins(name, (1280, 800), false, |_| {});
    let file = config.join("koema-comp.toml");
    let before = arrangement(&config);
    koema_comp.moves_a_monitor(&mut painel, &seen, &config);
    let first = hold_saves(&config.join("appearance.toml"));
    koema_comp.go(&mut painel, &seen, "texto grande");
    koema_comp.chord(&mut painel, &[RIGHT]);
    koema_comp.wait(&mut painel, Duration::from_millis(300));
    koema_comp.go(&mut painel, &seen, "cantos das janelas");
    koema_comp.chord(&mut painel, &[RIGHT]);
    koema_comp.wait(&mut painel, Duration::from_millis(300));
    fill_the_disk(&file);
    let released = thread::spawn(move || {
        thread::sleep(Duration::from_millis(500));
        let_saves_go(&first);
    });
    ends_with_the_session(koema_comp, painel);
    released.join().unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.contains("corner_radius"), "not refused: {text}");
    assert_eq!(arrangement(&config), before, "{text}");
    let log = std::fs::read_to_string(config.join("../../painel.log")).unwrap();
    assert!(log.contains("a conexão com o Koema Comp acabou"), "{log}");
}

/// A Painel that did not close when asked, a rule being refused, still has its monitors unconfirmed: the end
/// of the session undoes them then too.
#[test]
fn the_end_of_the_session_undoes_the_monitors_of_a_painel_that_did_not_close() {
    let name = "sessao-sem-fechar";
    let (mut koema_comp, mut painel, config, seen) = open_on_twins(name, (1280, 800), false, |_| {});
    let file = config.join("koema-comp.toml");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("{ONE_RULE}{text}")).unwrap();
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let before = arrangement(&config);
    koema_comp.moves_a_monitor(&mut painel, &seen, &config);
    let first = hold_saves(&config.join("appearance.toml"));
    fill_the_disk(&file);
    koema_comp.go(&mut painel, &seen, "texto grande");
    koema_comp.chord(&mut painel, &[RIGHT]);
    koema_comp.wait(&mut painel, Duration::from_millis(300));
    edit_the_rule(&mut koema_comp, &mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "its window gone", |page| {
        page.window(RULE_WINDOW).nodes().is_empty()
    });
    koema_comp.state.space.elements().next().unwrap().close();
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let_saves_go(&first);
    koema_comp.until_within(&mut painel, &seen, Duration::from_secs(15), "told in its window", |page| {
        page.window(RULE_WINDOW).says(NOT_SAVED)
    });
    assert_eq!(painel.ended, None);
    assert_ne!(arrangement(&config), before, "not undone yet");
    ends_with_the_session(koema_comp, painel);
    assert_eq!(arrangement(&config), before);
}

fn arrangement(config: &Path) -> Vec<koema_config::koema_comp::Arrangement> {
    koema_config::load(config, &koema_config::koema_comp::KoemaComp::default()).config.arrangement
}

impl KoemaComp {
    /// Moves a monitor on the Monitores page, until the file has it, unconfirmed.
    fn moves_a_monitor(&mut self, painel: &mut Painel, seen: &Seen, config: &Path) {
        let before = arrangement(config);
        self.go(painel, seen, "monitores");
        self.type_key(painel, DOWN);
        let deadline = Instant::now() + TIMEOUT;
        while arrangement(config) == before {
            assert!(Instant::now() < deadline, "the move was never written");
            self.wait(painel, Duration::from_millis(100));
        }
    }
}

/// A monitor moved and not confirmed, a slider moved just after it, and the Painel ended by `end`: the
/// file, once it has ended, has the slider's step and the arrangement of before.
fn ends_with_monitors_unconfirmed(name: &str, end: impl FnOnce(KoemaComp, Painel)) {
    let (mut koema_comp, mut painel, config, seen) = open_on_twins(name, (1280, 800), false, |_| {});
    let before = arrangement(&config);
    koema_comp.moves_a_monitor(&mut painel, &seen, &config);
    koema_comp.go(&mut painel, &seen, "cantos das janelas");
    let drawn = koema_comp.painel_pictures();
    koema_comp.at_once(&[RIGHT]);
    koema_comp.until_drawn(&mut painel, drawn, Duration::from_secs(2));
    end(koema_comp, painel);
    let text = std::fs::read_to_string(config.join("koema-comp.toml")).unwrap();
    let undone = arrangement(&config) == before;
    assert_eq!((text.contains("corner_radius"), undone), (true, true), "the step, the monitors: {text}");
    let log = std::fs::read_to_string(config.join("../../painel.log")).unwrap();
    assert!(!log.contains(LATE), "{log}");
}

/// Janelas e Efeitos de Fundo, what the Painel writes from the keyboard: quick
/// separate taps on a slider each count and none is taken back, a switch turns with Espaço and
/// with Enter without the search taking them, and the Desfoque's strength stops at its four
/// points and goes back to its default. (That Koema Comp and the bar follow these files is in
/// their own tests.)
#[test]
fn the_janelas_and_efeitos_pages_write_each_key_and_none_goes_back() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("janelas", |_| {});
    let file = config.join("koema-comp.toml");
    let read = |file: &Path| std::fs::read_to_string(file).unwrap_or_default();
    let number = |text: &str, key: &str| -> Option<f64> {
        let line = text.lines().find(|line| line.starts_with(key))?;
        line.split('=').nth(1)?.trim().parse().ok()
    };

    koema_comp.go(&mut painel, &seen, "cantos das janelas");
    let cards = [
        "Cantos das janelas",
        "Sombra das janelas",
        "Áreas de Trabalho ao começar",
    ];
    koema_comp.until(&mut painel, &seen, "the sidebar's title and the cards", |page| {
        page.says("Janelas") && cards.iter().all(|card| page.says(card))
    });
    // six taps a second from the default, 8: each one counts, also those before the save
    let mut radii = vec![];
    for _ in 0..5 {
        koema_comp.chord(&mut painel, &[RIGHT]);
        koema_comp.wait(&mut painel, Duration::from_millis(160));
        radii.extend(number(&read(&file), "corner_radius"));
    }
    // a busy disk takes as long as it takes to save the last one
    let deadline = Instant::now() + TIMEOUT;
    while radii.last() != Some(&13.0) && Instant::now() < deadline {
        koema_comp.wait(&mut painel, Duration::from_millis(50));
        radii.extend(number(&read(&file), "corner_radius"));
    }
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    radii.extend(number(&read(&file), "corner_radius"));
    if radii.last() != Some(&13.0) {
        // where the keyboard is then tells a key that went elsewhere from one the Painel undid
        let screen = koema_comp.read(&mut painel, &seen);
        panic!("each key counts: {radii:?}, in\n{}", screen.dump());
    }
    assert!(radii.is_sorted(), "never back: {radii:?}");
    let text = koema_comp.press(&mut painel, &[], &[HOME], &file);
    assert_eq!(number(&text, "corner_radius"), Some(0.0), "{text}");
    let text = koema_comp.press(&mut painel, &[], &[END], &file);
    assert_eq!(number(&text, "corner_radius"), Some(16.0), "{text}");

    // the switch: Espaço and Enter each turn it, and the page stays, with no search begun
    koema_comp.go(&mut painel, &seen, "sombra das janelas");
    // whether the switch is on, with the keyboard on it: the page, not a search
    let shadow = |koema_comp: &mut KoemaComp, painel: &mut Painel, on: bool| {
        let what = format!("the shadow's switch on {on}, with the keyboard");
        koema_comp.until(painel, &seen, &what, |page| {
            (page.find("switch", "Sombra das janelas"))
                .is_some_and(|switch| switch.chosen == on && switch.focused)
        });
    };
    shadow(&mut koema_comp, &mut painel, true);
    let text = koema_comp.press(&mut painel, &[], &[SPACE], &file);
    assert!(text.contains("shadow = false"), "{text}");
    shadow(&mut koema_comp, &mut painel, false);
    let text = koema_comp.press(&mut painel, &[], &[ENTER], &file);
    assert!(!text.contains("shadow = false"), "{text}");
    shadow(&mut koema_comp, &mut painel, true);

    // Áreas de Trabalho ao começar in 3: its Voltar ao padrão lights
    koema_comp.go(&mut painel, &seen, "areas de trabalho ao comecar");
    let reset = "Voltar ao padrão: Áreas de Trabalho ao começar";
    let lit = |koema_comp: &mut KoemaComp, painel: &mut Painel, lit: bool| {
        let what = format!("its Voltar ao padrão lit {lit}");
        koema_comp.until(painel, &seen, &what, |page| {
            page.find("button", reset)
                .is_some_and(|reset| reset.sensitive == lit)
        });
    };
    lit(&mut koema_comp, &mut painel, false);
    // each key waits for its own save: on a busy disk the first one's comes after the second key, and
    // any change of the file would pass for the second's
    let mut counts = vec![];
    for count in [2.0, 3.0] {
        koema_comp.until_still(&mut painel, Duration::from_millis(150), Duration::from_secs(2));
        koema_comp.chord(&mut painel, &[RIGHT]);
        let deadline = Instant::now() + TIMEOUT;
        while counts.last() != Some(&count) && Instant::now() < deadline {
            koema_comp.wait(&mut painel, Duration::from_millis(50));
            counts.extend(number(&read(&file), "initial"));
        }
        counts.dedup();
        if counts.last() != Some(&count) {
            let screen = koema_comp.read(&mut painel, &seen);
            panic!("key lost, {count} never saved: {counts:?}, in\n{}", screen.dump());
        }
    }
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    counts.extend(number(&read(&file), "initial"));
    assert!(counts.last() == Some(&3.0) && counts.is_sorted(), "never back: {counts:?}");
    lit(&mut koema_comp, &mut painel, true);

    // Efeitos de Fundo: the strength has four points, from 0 to its default, 1
    let shell = config.join("shell.toml");
    koema_comp.go(&mut painel, &seen, "forca do desfoque");
    let mut stops = vec![];
    let text = koema_comp.press(&mut painel, &[], &[HOME], &shell);
    stops.extend(number(&text, "blur_strength"));
    for _ in 0..2 {
        let text = koema_comp.press(&mut painel, &[], &[RIGHT], &shell);
        stops.extend(number(&text, "blur_strength"));
    }
    assert_eq!(stops, [0.0, 0.33, 0.67]);
    let text = koema_comp.press(&mut painel, &[], &[RIGHT], &shell);
    assert!(
        number(&text, "blur_strength").is_none_or(|strength| strength == 1.0),
        "{text}"
    );
    // a point more there is not
    koema_comp.chord(&mut painel, &[RIGHT]);
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    koema_comp.restarts(&mut painel, &config, &seen);
    assert_eq!(read(&shell), text);
    koema_comp.go(&mut painel, &seen, "forca do desfoque");
    koema_comp.press(&mut painel, &[], &[HOME], &shell);
    let reset = "Voltar ao padrão: Força do Desfoque";
    let lit = |page: &seen::Screen| page.find("button", reset).is_some_and(|reset| reset.sensitive);
    let page = koema_comp.until(&mut painel, &seen, "its Voltar ao padrão lit", lit);
    seen.click(page.find("button", reset).unwrap());
    koema_comp.until(&mut painel, &seen, "its Voltar ao padrão off", |page| !lit(page));
    saved!(koema_comp, &mut painel, &shell, |text| !text.contains("blur_strength"));
    assert_eq!(painel.ended, None);
}

/// The Tiling page in a narrow window, from the keyboard. A `default_layout`
/// that is no layout is shown as the file has it, with Koema Comp's reason, and the file is not
/// touched by opening the page nor by the folder `layouts/` being made, filled and emptied
/// under it; a choice then writes its key alone, and Koema Comp reads each as it is written.
#[test]
fn the_tiling_page_keeps_a_name_it_does_not_know_follows_the_folder_and_writes_each_key() {
    let start = "# o meu arquivo\n[tiling]\ndefault_layout = \"sumiu\" # some dia\n";
    let (mut koema_comp, mut painel, config, seen) = open_seen("tiling", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/koema-comp.toml"), start).unwrap();
    });
    let file = config.join("koema-comp.toml");
    let read = |file: &Path| std::fs::read_to_string(file).unwrap_or_default();
    koema_comp.narrow(&mut painel);

    koema_comp.go(&mut painel, &seen, "layout padrao");
    let why = "O valor no arquivo não vale: não há layout com este nome na pasta layouts/";
    let shows = |page: &seen::Screen, name: &str| page.holding("group", "Layout padrão").says(name);
    koema_comp.until(&mut painel, &seen, "the page, the name and the reason", |page| {
        page.says("Tiling") && shows(page, "sumiu") && page.says(why)
    });
    let again = |koema_comp: &mut KoemaComp, painel: &mut Painel| {
        koema_comp.restarts(painel, &config, &seen);
        koema_comp.narrow(painel);
        koema_comp.go(painel, &seen, "layout padrao");
        koema_comp.until(painel, &seen, "the page again", |page| {
            shows(page, "sumiu") && page.says(why)
        });
    };
    again(&mut koema_comp, &mut painel);
    assert_eq!(read(&file), start, "opening the page writes nothing");
    // Koema Comp's reason, the one of the Faixa de erros, is the card's
    koema_comp.state.load_config(&config);
    let errors: Vec<_> = (koema_comp.state.config_errors.iter())
        .map(|e| e.reason.clone())
        .collect();
    assert_eq!(
        errors,
        ["default_layout: não há layout com este nome na pasta layouts/"]
    );
    // the windows drawn on top, one for each border
    let page = koema_comp.read(&mut painel, &seen);
    for window in ["Em foco", "Sem foco", "Monóculo", "Flutuante"] {
        assert!(page.says(window), "{window} in:\n{}", page.dump());
    }

    // the folder made under the open Painel, then a layout with the name: the reason goes
    let layouts = config.join("layouts");
    std::fs::create_dir_all(&layouts).unwrap();
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let layout = "[[column]]\nkind = \"primary\"\n[[column]]\nkind = \"rest\"\n";
    save(&layouts.join("sumiu.toml"), layout);
    koema_comp.until(&mut painel, &seen, "the reason gone", |page| {
        shows(page, "sumiu") && !page.says(why)
    });
    std::fs::remove_file(layouts.join("sumiu.toml")).unwrap();
    koema_comp.until(&mut painel, &seen, "the reason back", |page| {
        shows(page, "sumiu") && page.says(why)
    });
    again(&mut koema_comp, &mut painel);
    assert_eq!(read(&file), start, "the folder's files write nothing");

    // the list opens with the keyboard on no row, and the first arrow puts it on the first:
    // seven down is the last of the seven
    let down: &[u32] = &[DOWN];
    let to = [&[SPACE], down, down, down, down, down, down, down];
    let text = koema_comp.press(&mut painel, &to, &[ENTER], &file);
    assert_eq!(
        text,
        "# o meu arquivo\n[tiling]\ndefault_layout = \"grid\" # some dia\n"
    );
    koema_comp.until(&mut painel, &seen, "the Grade, and no reason", |page| {
        shows(page, "Grade") && !page.says(why)
    });
    koema_comp.state.load_config(&config);
    assert!(
        koema_comp.state.config_errors.is_empty(),
        "{:?}",
        koema_comp.state.config_errors
    );

    // the room and the border at their widest, in the narrow window
    for (search, key, most) in [
        ("espaco entre as janelas", "gap", 100),
        ("margem", "margin", 100),
        ("largura da borda", "border_width", 16),
    ] {
        koema_comp.go(&mut painel, &seen, search);
        let text = koema_comp.press(&mut painel, &[], &[END], &file);
        assert!(text.contains(&format!("{key} = {most}\n")), "{text}");
    }
    let window = koema_comp.state.space.elements().next().unwrap().geometry();
    assert!(
        window.size.w <= 700,
        "the widest room does not widen the window: {window:?}"
    );

    // the margin's Voltar ao padrão takes its key out
    let reset = "Voltar ao padrão: Margem";
    let page = koema_comp.until(&mut painel, &seen, "its Voltar ao padrão lit", |page| {
        page.find("button", reset).is_some_and(|reset| reset.sensitive)
    });
    seen.click(page.find("button", reset).unwrap());
    koema_comp.until(&mut painel, &seen, "its Voltar ao padrão off", |page| {
        page.find("button", reset).is_some_and(|reset| !reset.sensitive)
    });
    saved!(koema_comp, &mut painel, &file, |text| !text.contains("margin"));

    // Koema Comp with the file as the Painel left it: the Tiling turned on for the first time in
    // the Área de Trabalho has the layout, the border and the margin written
    koema_comp.state.load_config(&config);
    assert!(
        koema_comp.state.config_errors.is_empty(),
        "{:?}",
        koema_comp.state.config_errors
    );
    let ask = |koema_comp: &mut KoemaComp, request: &str| -> serde_json::Value {
        let reply = koema_comp::query::answer(&mut koema_comp.state, request.as_bytes());
        serde_json::from_slice(&reply).unwrap()
    };
    let reply = ask(&mut koema_comp, r#"{"command":"toggle-tiling"}"#);
    assert!(reply["error"].is_null(), "{reply}");
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let areas = ask(&mut koema_comp, r#"{"query":"workspaces"}"#);
    assert_eq!(areas["ok"][0]["layout"], "grid", "{areas}");
    let window = koema_comp.state.space.elements().next().unwrap().clone();
    assert_eq!(window.tile_border(), 16);
    // the default margin, 8, and the border outside the window's rectangle
    assert_eq!(window.tile().map(|tile| tile.loc.x), Some(8 + 16));
    // and a change reaches the Área already in Tiling: no border, and the window at the margin
    koema_comp.go(&mut painel, &seen, "largura da borda");
    let text = koema_comp.press(&mut painel, &[], &[HOME], &file);
    assert!(text.contains("border_width = 0\n"), "{text}");
    koema_comp.state.load_config(&config);
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    assert_eq!(window.tile_border(), 0);
    assert_eq!(window.tile().map(|tile| tile.loc.x), Some(8));
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// The rules by app on the Tiling page. A rule is made from the keyboard in
/// its window and written after what the file has; Koema Comp, with the file read, opens the next
/// window that matches in the Área de Trabalho the rule names. A rule of the file Koema Comp leaves
/// out shows its reason on its row, is refused again in its window while it is still wrong, with
/// nothing written, and is put right there; the rules change places and go out one by one, by
/// their buttons, and the rest of the file stays.
#[test]
fn a_rule_is_made_decides_the_next_window_is_put_right_moved_and_taken_out() {
    let start = "# o meu arquivo\n[workspaces]\ninitial = 2 # duas\n";
    let (mut koema_comp, mut painel, config, seen) = open_seen("regras", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/koema-comp.toml"), start).unwrap();
    });
    koema_comp.state.load_config(&config);
    let file = config.join("koema-comp.toml");
    let read = |file: &Path| std::fs::read_to_string(file).unwrap_or_default();

    // with none yet, the card's first button is Nova regra; its window opens with the keyboard
    // on the app's text
    koema_comp.go(&mut painel, &seen, "regras por aplicativo");
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.until(&mut painel, &seen, "the rule's window", |page| {
        page.says("Aplicativo (app_id)") && page.find("button", "Gravar").is_some()
    });
    koema_comp.type_text(&mut painel, "koema");
    // a list of the rule's window, the `at`-th, opened and walked with the arrows until it says
    // `wanted`: where the keyboard starts in an open list is GTK's business
    let choose = |koema_comp: &mut KoemaComp, painel: &mut Painel, at: usize, wanted: &str| {
        for downs in 1..=12 {
            let page = koema_comp.read(painel, &seen).window("Regra por aplicativo");
            if page.all("combo box")[at].name == wanted {
                return;
            }
            seen.click(page.all("toggle button")[at]);
            koema_comp.wait(painel, Duration::from_millis(500));
            for _ in 0..downs {
                koema_comp.chord(painel, &[DOWN]);
                koema_comp.wait(painel, Duration::from_millis(100));
            }
            koema_comp.chord(painel, &[ENTER]);
            koema_comp.wait(painel, Duration::from_millis(500));
        }
        panic!("{wanted} never chosen in the list {at}");
    };
    choose(&mut koema_comp, &mut painel, 0, "contém");
    choose(&mut koema_comp, &mut painel, 2, "Ignorar");
    choose(&mut koema_comp, &mut painel, 3, "2");
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", "Gravar").unwrap());
    let made = "\n[[tiling.rules]]\napp_id = { contains = \"koema\" }\naction = \"ignore\"\nworkspace = 2\n";
    let rule = "Aplicativo contém \"koema\" → Ignorar · Abrir na Área 2";
    let page = koema_comp.until(&mut painel, &seen, "the rule's row, its window closed", |page| {
        page.says(rule) && !page.says("Aplicativo (app_id)")
    });
    saved!(koema_comp, &mut painel, &file, |text| text == format!("{start}{made}"));
    for button in ["Mover para cima", "Mover para baixo", "Editar", "Apagar"] {
        let button = page.find("button", &format!("{button}: {rule}")).expect(button);
        assert_eq!(
            button.sensitive,
            button.name.starts_with("Editar") || button.name.starts_with("Apagar")
        );
    }
    assert!(
        page.find("button", "Voltar ao padrão: Regras por aplicativo")
            .is_none()
    );

    // Koema Comp with the file, and a second Área de Trabalho made: another Painel, whose app_id
    // the rule matches, opens ignored by the Tiling and in that Área; the first, open before
    // the rule, is neither
    koema_comp.state.load_config(&config);
    assert!(
        koema_comp.state.config_errors.is_empty(),
        "{:?}",
        koema_comp.state.config_errors
    );
    let ask = |koema_comp: &mut KoemaComp, request: &str| -> serde_json::Value {
        let reply = koema_comp::query::answer(&mut koema_comp.state, request.as_bytes());
        let reply: serde_json::Value = serde_json::from_slice(&reply).unwrap();
        assert!(reply["error"].is_null(), "{request}: {reply}");
        reply["ok"].clone()
    };
    // each window's Área de Trabalho and whether the Tiling ignores it
    let windows = |koema_comp: &mut KoemaComp| -> Vec<(serde_json::Value, bool)> {
        let windows = ask(koema_comp, r#"{"query":"windows"}"#);
        let windows = windows.as_array().unwrap().iter();
        windows
            .map(|window| (window["workspace"].clone(), window["ignored"] == true))
            .collect()
    };
    ask(&mut koema_comp, r#"{"command":"new-workspace"}"#);
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    ask(&mut koema_comp, r#"{"command":"previous-workspace"}"#);
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let first = windows(&mut koema_comp);
    assert_eq!(first.len(), 1, "{first:?}");
    assert!(!first[0].1, "open before the rule");
    let other_dir = runtime_dir("regras-outra");
    let other_config = other_dir.join("config/koema");
    std::fs::create_dir_all(&other_config).unwrap();
    let other_log = other_dir.join("painel.log");
    let mut other = painel_process(&mut koema_comp, &other_dir, &other_config, &other_log, false, None);
    let deadline = Instant::now() + Duration::from_secs(20);
    while windows(&mut koema_comp).len() < 2 {
        assert!(
            Instant::now() < deadline,
            "the other Painel's window never opened"
        );
        koema_comp.wait(&mut other, Duration::from_millis(100));
        koema_comp.wait(&mut painel, Duration::from_millis(100));
    }
    let both = windows(&mut koema_comp);
    assert!(both.contains(&first[0]), "the first as it was: {both:?}");
    let sent = both.iter().find(|window| **window != first[0]).expect("another");
    assert!(
        sent.1 && sent.0 != first[0].0,
        "ignored, in the other Área: {both:?}"
    );
    drop(other);
    koema_comp.wait(&mut painel, Duration::from_secs(1));

    // a rule of the file that Koema Comp leaves out, first in it
    let wrong = "[[tiling.rules]]\ntitle = { regex = \"(\" }\naction = \"ignore\"\n";
    let with_wrong = format!("{start}\n# a errada\n{wrong}{made}");
    save(&file, &with_wrong);
    let why = "O Koema Comp deixa esta regra de fora: title: a regex não é válida";
    let broken = "Título casa com a regex \"(\" → Ignorar";
    // refused as it is, in its window, and nothing written
    let refuse = |koema_comp: &mut KoemaComp, painel: &mut Painel| {
        let page = koema_comp.until(painel, &seen, "the reason on its row", |page| {
            page.says(broken) && page.says(why) && page.says(rule)
        });
        seen.click(page.find("button", &format!("Editar: {broken}")).unwrap());
        let page = koema_comp.until(painel, &seen, "its window", |page| {
            page.find("button", "Gravar").is_some()
        });
        seen.click(page.find("button", "Gravar").unwrap());
        koema_comp.until(painel, &seen, "the reason in the window", |page| {
            page.says("title: a regex não é válida") && page.find("button", "Gravar").is_some()
        });
    };
    refuse(&mut koema_comp, &mut painel);
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", "Cancelar").expect("Cancelar"));
    koema_comp.until(&mut painel, &seen, "its window closed", |page| {
        page.find("button", "Gravar").is_none()
    });
    // the rule made above would send the next Painel to the other Área: Koema Comp without it meanwhile
    koema_comp.state.load_config(&runtime_dir("regras-nenhuma"));
    koema_comp.restarts(&mut painel, &config, &seen);
    assert_eq!(read(&file), with_wrong);
    koema_comp.state.load_config(&config);
    koema_comp.go(&mut painel, &seen, "regras por aplicativo");
    refuse(&mut koema_comp, &mut painel);
    // put right: the keyboard is on the title's text, the one in use, written over as a whole
    koema_comp.type_text(&mut painel, "fim");
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", "Gravar").unwrap());
    let right = "Título casa com a regex \"fim\" → Ignorar";
    koema_comp.until(
        &mut painel,
        &seen,
        "the rule put right, its window closed",
        |page| page.says(right) && !page.says(why) && page.find("button", "Gravar").is_none(),
    );
    let fixed = with_wrong.replace("regex = \"(\"", "regex = \"fim\"");
    saved!(koema_comp, &mut painel, &file, |text| text == fixed);

    // the second goes up, with the keyboard still on its button, which cannot go further
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", &format!("Mover para cima: {rule}")).unwrap());
    koema_comp.until(&mut painel, &seen, "the rule first", |page| {
        let rows = page.names("label");
        let at = |text: &str| rows.iter().position(|label| *label == text);
        at(rule) < at(right) && at(rule).is_some()
    });
    let moved = saved!(koema_comp, &mut painel, &file, |text| text != fixed);
    assert!(
        moved.find("contains").unwrap() < moved.find("# a errada\n[[tiling.rules]]\ntitle").unwrap(),
        "{moved}"
    );
    assert!(moved.starts_with(start), "{moved}");

    // each goes out by its button, and the file is the user's again
    for row in [rule, right] {
        let page = koema_comp.read(&mut painel, &seen);
        seen.click(page.find("button", &format!("Apagar: {row}")).unwrap());
        koema_comp.until(&mut painel, &seen, "the rule gone", |page| !page.says(row));
    }
    saved!(koema_comp, &mut painel, &file, |text| text.trim_end() == start.trim_end());
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// Whether a label of `page` ends with `line`: a card's description, with what it says last.
fn ends_with(page: &seen::Screen, line: &str) -> bool {
    page.names("label").iter().any(|label| label.ends_with(line))
}

/// The Efeitos de Fundo page inside Koema Comp, from the keyboard: a quality chosen is
/// written and Koema Comp draws at it; under Automático the card says the level Koema Comp chose for
/// its renderer once it has read the file; the light chosen from its list, and back by its
/// button; a quality written by hand that is not valid shows Automático with why, and is among
/// Koema Comp's errors, which the faixa de erros shows.
#[test]
fn the_efeitos_page_writes_the_quality_and_the_light_and_says_the_level_koema_comp_chose() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("efeitos", |_| {});
    let file = config.join("koema-comp.toml");
    let chosen = |page: &seen::Screen, name: &str| {
        page.find("toggle button", name)
            .is_some_and(|choice| choice.chosen)
    };

    koema_comp.go(&mut painel, &seen, "qualidade dos efeitos");
    // a headless Koema Comp has no renderer: alto, without a reason
    koema_comp.until(&mut painel, &seen, "Automático, at alto", |page| {
        chosen(page, "Automático") && ends_with(page, "Agora o automático está no nível alto.")
    });
    // as Koema Comp decides for a machine without a video card
    let renderer = "llvmpipe (LLVM 21.1.8, 256 bits)";
    koema_comp.state.renderer = Some(renderer.to_owned());
    koema_comp.state.quality = koema_config::koema_comp::Level::Low;

    let text = koema_comp.press(&mut painel, &[&[RIGHT], &[RIGHT], &[RIGHT]], &[SPACE], &file);
    assert_eq!(text, "[effects]\nquality = \"low\"\n");
    koema_comp.state.load_config(&config);
    let page = koema_comp.until(&mut painel, &seen, "Baixo", |page| chosen(page, "Baixo"));
    assert!(
        !ends_with(&page, "escolheu.")
            && !page
                .names("label")
                .iter()
                .any(|l| l.contains("Agora o automático"))
    );

    // back to Automático: the key out, and the level once Koema Comp read the file
    let text = koema_comp.press(&mut painel, &[&[LEFT], &[LEFT], &[LEFT]], &[SPACE], &file);
    assert_eq!(text, "[effects]\n");
    koema_comp.state.load_config(&config);
    let line = format!(
        "Agora o automático está no nível baixo: a tela é desenhada sem placa de vídeo, pelo programa {renderer}."
    );
    koema_comp.until(&mut painel, &seen, &line, |page| {
        chosen(page, "Automático") && ends_with(page, &line)
    });

    // the light, from its list: the one before the default, the last
    koema_comp.go(&mut painel, &seen, "direcao da luz");
    let text = koema_comp.press(&mut painel, &[&[SPACE], &[END], &[UP]], &[ENTER], &file);
    assert_eq!(text, "[effects]\nlight = \"left\"\n");
    let light = |page: &seen::Screen| {
        page.holding("group", "Direção da luz")
            .names("combo box")
            .first()
            .map(|name| name.to_string())
    };
    koema_comp.until(&mut painel, &seen, "Da esquerda", |page| {
        light(page).as_deref() == Some("Da esquerda")
    });
    let reset = "Voltar ao padrão: Direção da luz";
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", reset).unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the light back", |page| {
        light(page).as_deref() == Some("De cima, à esquerda")
    });
    saved!(koema_comp, &mut painel, &file, |text| text == "[effects]\n");
    assert!(!page.find("button", reset).unwrap().sensitive);

    // by hand, a quality that is not one: Automático shown, with why, and Koema Comp's error
    save(&file, "# à mão\n[effects]\nquality = \"ultra\"\n");
    let page = koema_comp.until(&mut painel, &seen, "the value that is not valid", |page| {
        chosen(page, "Automático")
            && page.names("label").iter().any(|label| {
                label.starts_with("O valor no arquivo não vale:") && label.contains("\"medium\"")
            })
    });
    assert!(
        page.find("button", "Voltar ao padrão: Qualidade dos efeitos")
            .unwrap()
            .sensitive
    );
    koema_comp.state.load_config(&config);
    let errors: Vec<String> = koema_comp
        .state
        .config_errors
        .iter()
        .map(ToString::to_string)
        .collect();
    assert!(errors.iter().any(|error| error.contains("quality")), "{errors:?}");
    assert_eq!(painel.ended, None);
}

/// The text-size slider of the Acessibilidade page is told to a screen reader as the
/// number shown ("1.00", "1.25"), not as a percentage of its range ("1 0 porcento" was heard).
#[test]
fn the_text_size_slider_is_told_to_a_screen_reader_as_its_number() {
    let (mut koema_comp, mut painel, _config, seen) = open_seen("acessibilidade-valor", |_| {});
    koema_comp.go(&mut painel, &seen, "texto grande");
    let page = koema_comp.until(&mut painel, &seen, "the slider", |page| {
        page.find("slider", "Texto grande").is_some()
    });
    let slider = page.find("slider", "Texto grande").unwrap();
    assert_eq!(
        seen.value_text(slider).as_deref(),
        Some("1.00"),
        "{}",
        page.dump()
    );
}

/// The Animações page from the keyboard alone, in a window narrow enough for the
/// sidebar of icons only: the level "nenhuma" dims the speed and the minimising, which lead back
/// to the level; the Gênio chosen; the speed a quarter faster, the slowest, and back by its button.
#[test]
fn the_animacoes_page_works_from_the_keyboard_in_a_narrow_window() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("animacoes", |_| {});
    let (appearance, file) = (config.join("appearance.toml"), config.join("koema-comp.toml"));
    koema_comp.narrow(&mut painel);
    let window = koema_comp.state.space.elements().next().unwrap().geometry();
    assert!(window.size.w <= 700, "{window:?}");

    koema_comp.go(&mut painel, &seen, "nivel das animacoes");
    let chosen = |page: &seen::Screen, name: &str| {
        page.find("toggle button", name)
            .is_some_and(|button| button.focused && button.chosen)
    };
    koema_comp.until(&mut painel, &seen, "the level all, with the keyboard", |page| {
        chosen(page, "Todas")
    });
    let text = koema_comp.press(&mut painel, &[&[RIGHT]], &[SPACE], &appearance);
    assert_eq!(text, "[motion]\nlevel = \"reduced\"\n");
    koema_comp.until(&mut painel, &seen, "reduced chosen", |page| {
        chosen(page, "Reduzidas")
    });
    let text = koema_comp.press(&mut painel, &[&[RIGHT]], &[SPACE], &appearance);
    assert_eq!(text, "[motion]\nlevel = \"none\"\n");
    let why = "Vale só com as animações ligadas.";
    let page = koema_comp.until(&mut painel, &seen, "the two cards dimmed", |page| {
        page.all("label").iter().filter(|label| label.name == why).count() == 2
            && page
                .find("slider", "Velocidade das animações")
                .is_some_and(|slider| !slider.sensitive)
    });
    // the way back to the level, which turns them on again
    seen.click(page.find("button", "Ir até lá").unwrap());
    koema_comp.until(&mut painel, &seen, "the keyboard on the level", |page| {
        page.find("toggle button", "Nenhuma")
            .is_some_and(|none| none.focused && none.chosen)
    });
    let text = koema_comp.press(&mut painel, &[&[LEFT], &[LEFT]], &[SPACE], &appearance);
    assert_eq!(text, "[motion]\n");
    koema_comp.until(&mut painel, &seen, "the cards back", |page| !page.says(why));

    koema_comp.go(&mut painel, &seen, "animacao de minimizar");
    let text = koema_comp.press(&mut painel, &[&[RIGHT]], &[SPACE], &file);
    assert_eq!(text, "[animations]\nminimize = \"genie\"\n");
    koema_comp.until(&mut painel, &seen, "the Gênio chosen", |page| {
        page.find("toggle button", "Gênio")
            .is_some_and(|genie| genie.chosen && genie.focused)
    });

    koema_comp.go(&mut painel, &seen, "velocidade das animacoes");
    let text = koema_comp.press(&mut painel, &[], &[RIGHT], &appearance);
    assert!(text.contains("speed = 1.25"), "{text}");
    let text = koema_comp.press(&mut painel, &[], &[HOME], &appearance);
    assert!(text.contains("speed = 0.25"), "{text}");
    let reset = "Voltar ao padrão: Velocidade das animações";
    let page = koema_comp.until(&mut painel, &seen, "its Voltar ao padrão lit", |page| {
        page.find("button", reset).is_some_and(|reset| reset.sensitive)
    });
    seen.click(page.find("button", reset).unwrap());
    koema_comp.until(&mut painel, &seen, "its Voltar ao padrão off", |page| {
        page.find("button", reset).is_some_and(|reset| !reset.sensitive)
    });
    saved!(koema_comp, &mut painel, &appearance, |text| text == "[motion]\n");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "[animations]\nminimize = \"genie\"\n"
    );
    assert_eq!(painel.ended, None);
}

/// The two keys of `[animations]` from before the level: with none in the file there is no line
/// for them, with them there, the switch is a line that turns the animations of Koema Comp on again
/// and goes away with its key, and the duration dims and goes back by its button.
#[test]
fn the_old_animation_keys_are_lines_of_the_page_only_while_the_file_has_them() {
    let old = "[animations]\nenabled = false\nduration_factor = 2.5\n";
    let (mut koema_comp, mut painel, config, seen) = open_seen("animacoes-chaves-antigas", |_| {});
    let file = config.join("koema-comp.toml");
    koema_comp.go(&mut painel, &seen, "nivel das animacoes");
    let page = koema_comp.until(&mut painel, &seen, "the page", |page| {
        page.find("toggle button", "Todas").is_some()
    });
    assert!(
        page.find("switch", "Animações do Koema Comp ligadas").is_none()
            && page.find("slider", "Duração das animações do Koema Comp").is_none(),
        "no line for a key the file does not have:\n{}",
        page.dump()
    );
    // written by hand while the Painel is open: the two lines come, with the old switch off
    save(&file, old);
    let page = koema_comp.until(&mut painel, &seen, "the two old lines", |page| {
        page.find("switch", "Animações do Koema Comp ligadas")
            .is_some_and(|switch| !switch.chosen)
            && page.find("slider", "Duração das animações do Koema Comp").is_some()
    });
    assert!(
        (page.names("label").iter()).any(|label| label.contains("Desligada, o Koema Comp não anima as janelas")),
        "{}",
        page.dump()
    );
    // the animation of minimising and the old duration are dimmed by the switch, which they lead to
    let why = "Vale só com as animações ligadas.";
    assert_eq!(
        page.all("label").iter().filter(|label| label.name == why).count(),
        2,
        "{}",
        page.dump()
    );
    koema_comp.go(&mut painel, &seen, "animacoes do koema-comp ligadas");
    koema_comp.until(&mut painel, &seen, "the keyboard on the old switch", |page| {
        page.find("switch", "Animações do Koema Comp ligadas")
            .is_some_and(|switch| switch.focused)
    });
    // on again is its default: the key leaves the file, and the line goes with it
    let text = koema_comp.press(&mut painel, &[], &[SPACE], &file);
    assert_eq!(text, "[animations]\nduration_factor = 2.5\n");
    koema_comp.until(&mut painel, &seen, "the old switch gone", |page| {
        page.find("switch", "Animações do Koema Comp ligadas").is_none()
            && page.find("slider", "Duração das animações do Koema Comp").is_some()
    });
    assert_eq!(painel.ended, None);
}

/// The preview on top of the Animações page says what the level does, and follows the file as it
/// is saved, with "Menos movimento" over it.
#[test]
fn the_animacoes_preview_says_what_the_level_does_and_follows_the_files_live() {
    let all = "Um Painel nasce de um Widget da Ilha, passa um pouco do tamanho, assenta e volta para dentro.";
    let reduced = "Um Painel nasce de um Widget da Ilha, sem passar do tamanho, e volta para dentro.";
    let none = "Um Painel aparece de uma vez, no lugar, e some de uma vez.";
    let (mut koema_comp, mut painel, config, seen) = open_seen("animacoes-previa", |_| {});
    let file = config.join("appearance.toml");
    koema_comp.go(&mut painel, &seen, "nivel das animacoes");
    let page = koema_comp.until(&mut painel, &seen, "the preview of all", |page| page.says(all));
    // a picture for a screen reader, with the same words
    assert!(
        page.nodes()
            .iter()
            .any(|node| node.name == format!("Prévia das animações. {all}")),
        "{}",
        page.dump()
    );
    assert!(page.find("button", "Ver de novo").is_some());
    for (text, says) in [
        ("[motion]\nlevel = \"reduced\"\n", reduced),
        ("[motion]\nlevel = \"none\"\nspeed = 2\n", none),
        ("[motion]\nspeed = 0.5\n", all),
        // "Menos movimento" is the stricter whatever the level says
        (
            "[accessibility]\nreduce_motion = true\n[motion]\nlevel = \"all\"\n",
            none,
        ),
    ] {
        save(&file, text);
        koema_comp.until(&mut painel, &seen, &format!("the preview: {says}"), |page| {
            page.says(says) && !page.says(if says == all { none } else { all })
        });
    }
    assert_eq!(painel.ended, None);
}

/// The search keeps the keyboard as the window narrows under it and it moves above the page: a
/// search, which gives the keyboard to the text inside it, never has it itself.
#[test]
fn the_search_keeps_the_keyboard_as_the_window_narrows() {
    let (mut koema_comp, mut painel, _, seen) = open_seen("busca-estreita", |_| {});
    koema_comp.chord(&mut painel, &[CTRL, F]);
    koema_comp.focus_on(&mut painel, &seen, SEARCH);
    koema_comp.narrow(&mut painel);
    // moved: in the narrow window the search comes after the sidebar
    koema_comp.until(
        &mut painel,
        &seen,
        "the search moved, with the keyboard",
        |page| {
            let nodes = page.nodes();
            let search = nodes
                .iter()
                .position(|node| node.role == "search box" && node.name == SEARCH);
            let sidebar = nodes.iter().position(|node| node.name == "Barra de Tarefas");
            search > sidebar && search.is_some_and(|at| nodes[at].focused)
        },
    );
    assert_eq!(painel.ended, None);
}

/// Claro ou escuro is the Tema's, and the Temas page, with the file edited by hand, what the
/// Painel writes and shows: choosing Koema Claro writes it and the reset takes the line out, a
/// comment of the user's staying; Koema Claro written by hand shows chosen; and a file that is not
/// TOML dims the card, which says where and why and leads to the file, until it is fixed. The
/// Aparência page no longer has the old "Claro ou escuro". (The colours themselves only eyes see,
/// and the test of the open Painel turning light is below.)
#[test]
fn the_temas_page_follows_the_file_edited_by_hand_and_keeps_its_comment() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("claro", |_| {});
    let file = config.join("shell.toml");
    let reset = "Voltar ao padrão: Tema";
    // which of the two is chosen, and whether Voltar ao padrão is lit
    let scheme = |page: &seen::Screen| -> Option<(String, bool)> {
        let chosen: Vec<_> = ["Koema Claro", "Koema Escuro"]
            .into_iter()
            .filter(|name| page.find("toggle button", name).is_some_and(|b| b.chosen))
            .collect();
        let [chosen] = chosen[..] else { return None };
        Some((chosen.to_owned(), page.find("button", reset)?.sensitive))
    };
    let shows = |koema_comp: &mut KoemaComp, painel: &mut Painel, name: &str, lit: bool| {
        koema_comp.until(painel, &seen, name, |page| {
            scheme(page) == Some((name.to_owned(), lit))
        })
    };

    // the Aparência page has no "Claro ou escuro": the search for it leads to the Temas
    koema_comp.go(&mut painel, &seen, "aparencia");
    let page = koema_comp.until(&mut painel, &seen, "the Aparência page", |page| {
        page.says("Como a imagem ocupa a tela")
    });
    assert!(!page.says("Claro ou escuro"), "{}", page.dump());
    assert!(page.find("toggle button", "Claro").is_none(), "{}", page.dump());

    koema_comp.go(&mut painel, &seen, "claro ou escuro");
    let page = shows(&mut koema_comp, &mut painel, "Koema Escuro", false);
    seen.click(page.find("toggle button", "Koema Claro").unwrap());
    let page = shows(&mut koema_comp, &mut painel, "Koema Claro", true);
    saved!(koema_comp, &mut painel, &file, |text| text == "theme = \"Koema Claro\"\n");
    seen.click(page.find("button", reset).unwrap());
    shows(&mut koema_comp, &mut painel, "Koema Escuro", false);
    saved!(koema_comp, &mut painel, &file, |text| text.trim().is_empty());

    // a comment of the user's stays through what the Painel writes
    let comment = "# meu comentário\n";
    save(&file, &format!("{comment}theme = \"Koema Claro\"\n"));
    let page = shows(&mut koema_comp, &mut painel, "Koema Claro", true);
    // the reset takes the line out: no Tema chosen is Koema Escuro
    seen.click(page.find("button", reset).unwrap());
    shows(&mut koema_comp, &mut painel, "Koema Escuro", false);
    saved!(koema_comp, &mut painel, &file, |text| text == comment);
    // Koema Claro written by hand above the comment, as an editor would
    save(&file, &format!("theme = \"Koema Claro\"\n{comment}"));
    let page = shows(&mut koema_comp, &mut painel, "Koema Claro", true);
    seen.click(page.find("button", reset).unwrap());
    shows(&mut koema_comp, &mut painel, "Koema Escuro", false);
    saved!(koema_comp, &mut painel, &file, |text| text == comment);

    // a file that is not TOML: the card says where and why, and leads to the file
    save(&file, &format!("{comment}theme = \"Koema Claro\"\n[clock\n"));
    let leads = |page: &seen::Screen| {
        page.all("button")
            .iter()
            .filter(|b| b.name == "Abrir o arquivo")
            .count()
    };
    let page = koema_comp.until(&mut painel, &seen, "the card dimmed", |page| leads(page) == 1);
    let whys = (page.names("label").into_iter())
        .filter(|label| label.contains("shell.toml:3: o arquivo não é TOML válido:"))
        .count();
    assert_eq!(whys, 1, "{}", page.dump());
    // fixed, the card is back, with what the file says
    save(&file, &format!("{comment}theme = \"Koema Claro\"\n"));
    let page = koema_comp.until(&mut painel, &seen, "the card back", |page| leads(page) == 0);
    assert_eq!(
        scheme(&page),
        Some(("Koema Claro".to_owned(), true)),
        "{}",
        page.dump()
    );
    assert_eq!(painel.ended, None);
}

/// The one control: the open Painel itself turns light with Koema Claro and dark with Koema
/// Escuro, the same moment the choice is written, with nothing restarted; a Tema of the user's
/// that declares light turns it light, and one that says nothing leaves it dark. (The mean
/// brightness of the Painel's window on the headless compositor's screen.)
#[test]
fn choosing_the_tema_turns_the_open_painel_light_or_dark_at_once() {
    let (mut koema_comp, mut painel, _, seen) = open_seen("tema-claro-escuro", |runtime_dir| {
        let themes = runtime_dir.join("config/koema/themes");
        std::fs::create_dir_all(&themes).unwrap();
        std::fs::write(themes.join("leve.css"), "* { -koema-color-scheme: light; }\n").unwrap();
        std::fs::write(themes.join("calado.css"), ".taskbar { min-height: 40px; }\n").unwrap();
    });
    let output = koema_comp.outputs[0].clone();
    let mut screen = camera::Screen::new(&output);
    // the mean of the red, green and blue of what the Painel's window covers
    let brightness = |koema_comp: &mut KoemaComp, screen: &mut camera::Screen| -> f64 {
        // where the window is on the monitor: it opens in the middle of it
        let window = koema_comp.state.space.elements().next().unwrap();
        let window = koema_comp.state.space.element_geometry(window).unwrap();
        let width = output.current_mode().unwrap().size.w as usize;
        let rgba = screen.frame(&mut koema_comp.state, true);
        let (mut sum, mut count) = (0.0, 0.0);
        for y in window.loc.y.max(0)..(window.loc.y + window.size.h) {
            for x in window.loc.x.max(0)..(window.loc.x + window.size.w).min(width as i32) {
                let at = (y as usize * width + x as usize) * 4;
                sum += rgba[at..at + 3].iter().map(|&c| f64::from(c)).sum::<f64>();
                count += 3.0;
            }
        }
        sum / count
    };
    let tema = "toggle button";
    let chosen = |page: &seen::Screen, name: &str| page.find(tema, name).is_some_and(|b| b.chosen);
    koema_comp.go(&mut painel, &seen, "temas");
    let page = koema_comp.until(&mut painel, &seen, "the Temas", |page| {
        page.find(tema, "leve.css").is_some()
    });
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let dark = brightness(&mut koema_comp, &mut screen);
    assert!(dark < 90.0, "Koema Escuro: a dark Painel, not {dark}");

    seen.click(page.find(tema, "Koema Claro").unwrap());
    koema_comp.until(&mut painel, &seen, "Koema Claro chosen", |page| {
        chosen(page, "Koema Claro")
    });
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let light = brightness(&mut koema_comp, &mut screen);
    assert!(light > 170.0, "Koema Claro: a light Painel, not {light}");

    seen.click(page.find(tema, "calado.css").unwrap());
    koema_comp.until(&mut painel, &seen, "calado.css chosen", |page| {
        chosen(page, "calado.css")
    });
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let silent = brightness(&mut koema_comp, &mut screen);
    assert!(silent < 90.0, "a Tema that says nothing is dark, not {silent}");

    seen.click(page.find(tema, "leve.css").unwrap());
    koema_comp.until(&mut painel, &seen, "leve.css chosen", |page| {
        chosen(page, "leve.css")
    });
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let declared = brightness(&mut koema_comp, &mut screen);
    assert!(
        declared > 170.0,
        "a Tema that declares light: a light Painel, not {declared}"
    );

    seen.click(page.find(tema, "Koema Escuro").unwrap());
    koema_comp.until(&mut painel, &seen, "Koema Escuro chosen", |page| {
        chosen(page, "Koema Escuro")
    });
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let back = brightness(&mut koema_comp, &mut screen);
    assert!(back < 90.0, "Koema Escuro again: dark, not {back}");
    assert_eq!(painel.ended, None);
}

/// Papel de parede, pelo arquivo e pelo Painel, the Painel's half without its
/// windows of choosing a file and a colour: the image's button says what the file has (the
/// Plumagem, the colour alone, a file's name), the colour alone dims how the image fills and
/// leads back to the image, and the image goes back to the Plumagem keeping the rest. (The
/// fundo on the screen only eyes see.)
#[test]
fn the_papel_de_parede_cards_say_what_the_file_has_and_the_colour_alone_dims_the_mode() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("papel", |_| {});
    let file = config.join("appearance.toml");
    let (alone, only, plumagem) = ("Usar só a cor", "Só a cor", "Plumagem do Koema");
    let has = |page: &seen::Screen, button: &str| page.find("button", button).is_some();
    let mode = |page: &seen::Screen| page.all("combo box")[0].sensitive;

    koema_comp.go(&mut painel, &seen, "imagem do papel de parede");
    let page = koema_comp.until(&mut painel, &seen, "the Plumagem", |page| has(page, plumagem));
    assert!(has(&page, alone) && mode(&page), "{}", page.dump());

    seen.click(page.find("button", alone).unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the colour alone", |page| has(page, only));
    saved!(koema_comp, &mut painel, &file, |text| text == "[wallpaper]\nimage = \"\"\n");
    assert!(!has(&page, alone) && !mode(&page), "{}", page.dump());
    assert!(page.says("Vale só com uma imagem."), "{}", page.dump());
    // and the way back to the image's card puts the keyboard on its button
    seen.click(page.find("button", "Ir até lá").unwrap());
    koema_comp.until(&mut painel, &seen, "the keyboard on the image", |page| {
        page.find("button", only).is_some_and(|button| button.focused)
    });

    // an image of the user's: its name on the button, and the mode changeable again
    let image = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../koema-shell/tests/images/wallpaper.png"
    );
    save(&file, &format!("[wallpaper]\nimage = \"{image}\"\n"));
    let page = koema_comp.until(&mut painel, &seen, "the image's name", |page| {
        has(page, "wallpaper.png")
    });
    assert!(mode(&page) && has(&page, alone), "{}", page.dump());
    koema_comp.go(&mut painel, &seen, "como a imagem ocupa a tela");
    let text = koema_comp.press(&mut painel, &[&[SPACE], &[DOWN]], &[ENTER], &file);
    assert!(text.contains("mode = \"fit\""), "{text}");
    let page = koema_comp.until(&mut painel, &seen, "Ajustar", |page| {
        page.all("combo box")
            .first()
            .is_some_and(|mode| mode.name == "Ajustar")
    });

    // back to the Plumagem, the mode kept
    let reset = "Voltar ao padrão: Imagem do papel de parede";
    seen.click(page.find("button", reset).unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the Plumagem again", |page| {
        has(page, plumagem)
    });
    saved!(koema_comp, &mut painel, &file, |text| text == "[wallpaper]\nmode = \"fit\"\n");
    assert!(
        mode(&page) && !page.find("button", reset).unwrap().sensitive,
        "{}",
        page.dump()
    );
    assert_eq!(painel.ended, None);
}

/// What a search shows: each result's name and, under it, its place, in order; the one sentence
/// of "nothing found" with no place; `None` unless the results are what the window shows.
fn results_of(page: &seen::Screen) -> Option<Vec<(String, String)>> {
    results_under(page, "Resultados da busca")
}

/// [`results_of`] for a window in another language, where the page of the results is `title`.
fn results_under(page: &seen::Screen, title: &str) -> Option<Vec<(String, String)>> {
    let shown = results_with_parts_under(page, title)?;
    Some(
        (shown.into_iter())
            .map(|(name, place, _)| (name, place))
            .collect(),
    )
}

/// [`results_of`] with, for each result, the part of its description that a third line says when
/// the description found it.
fn results_with_parts(page: &seen::Screen) -> Option<Vec<(String, String, Option<String>)>> {
    results_with_parts_under(page, "Resultados da busca")
}

fn results_with_parts_under(
    page: &seen::Screen,
    title: &str,
) -> Option<Vec<(String, String, Option<String>)>> {
    let shown = results_and_headers_under(page, title)?;
    Some(
        (shown.into_iter())
            .filter_map(|item| match item {
                Shown::Result(name, place, part) => Some((name, place, part)),
                Shown::Header(_) => None,
            })
            .collect(),
    )
}

/// What the list of results has, in order: the results, and the name of a page over each group of
/// the results of its lines.
#[derive(Debug, PartialEq)]
enum Shown {
    Header(String),
    Result(String, String, Option<String>),
}

fn results_and_headers(page: &seen::Screen) -> Option<Vec<Shown>> {
    results_and_headers_under(page, "Resultados da busca")
}

fn results_and_headers_under(page: &seen::Screen, title: &str) -> Option<Vec<Shown>> {
    let labels = page.names("label");
    let from = labels.iter().position(|label| *label == title)?;
    // the window's title comes last
    let shown = &labels[from + 1..labels.len() - 1];
    if let [nothing] = shown {
        return Some(vec![Shown::Result(nothing.to_string(), String::new(), None)]);
    }
    // a result is read by what it says: "name, place", and "name, place, part" with a third line,
    // which the row's own name says too; a label that no row says is the name of a page over a group
    let is_row = |name: &str, place: &str| {
        let said = format!("{name}, {place}");
        (page.all("list item").into_iter())
            .any(|row| row.name == said || row.name.starts_with(&format!("{said}, ")))
    };
    let mut items = Vec::new();
    let mut at = 0;
    while at < shown.len() {
        if at + 1 >= shown.len() || !is_row(shown[at], shown[at + 1]) {
            items.push(Shown::Header(shown[at].to_owned()));
            at += 1;
            continue;
        }
        let (name, place) = (shown[at], shown[at + 1]);
        let part = shown.get(at + 2).filter(|part| {
            page.find("list item", &format!("{name}, {place}, {part}"))
                .is_some()
        });
        items.push(Shown::Result(
            name.to_owned(),
            place.to_owned(),
            part.map(|part| part.to_string()),
        ));
        at += if part.is_some() { 3 } else { 2 };
    }
    Some(items)
}

/// The pages of the sidebar that are chosen: the one shown.
fn chosen_pages(page: &seen::Screen) -> Vec<String> {
    let sidebar = page.names("list item");
    (page.all("list item").into_iter())
        .filter(|row| row.chosen && sidebar.contains(&row.name.as_str()))
        .map(|row| row.name.clone())
        .collect()
}

/// A result says where its line is: the page and the section, with the name above. A line of the
/// Galeria is found, and so is an option inside the gear of a Widget, which is there for a Widget
/// that is not in the bar too.
#[test]
fn a_result_says_the_page_and_the_section_of_its_line() {
    let (mut koema_comp, mut painel, _, seen) = open_seen("busca-lugar", |_| {});
    let mut search = |text: &str, found: &[(&str, &str)]| {
        koema_comp.type_key(&mut painel, ESC);
        koema_comp.chord(&mut painel, &[CTRL, F]);
        koema_comp.type_text(&mut painel, text);
        let page = koema_comp.until(&mut painel, &seen, text, |page| {
            results_of(page).is_some_and(|shown| {
                found
                    .iter()
                    .all(|(name, place)| shown.contains(&(name.to_string(), place.to_string())))
            })
        });
        // a screen reader reads the name and then the place, as the line says them (and the part
        // of the description, last, for a line that only the description found)
        let shown = results_with_parts(&page).unwrap();
        for (name, place) in found {
            let part = (shown.iter())
                .find(|(n, p, _)| (n.as_str(), p.as_str()) == (*name, *place))
                .and_then(|(.., part)| part.as_ref());
            let read = match part {
                Some(part) => format!("{name}, {place}, {part}"),
                None => format!("{name}, {place}"),
            };
            assert!(
                page.find("list item", &read).is_some(),
                "{read:?} in:\n{}",
                page.dump()
            );
        }
    };
    // an option of a file's key, and a page, by what the sidebar says of it
    search(
        "alternador",
        &[("Alternador de Áreas de Trabalho", "Barra de Tarefas › A barra")],
    );
    search("monitores", &[("Monitores", "Dispositivos")]);
    // the same name in two places: the bar's clock, and the Galeria's Widget
    search(
        "relogio",
        &[
            ("Relógio", "Barra de Tarefas › A barra"),
            ("Relógio", "Ilha › Hora e agenda"),
        ],
    );
    // the Galeria's own rows, by the sentence that says what each does
    search(
        "barras da ilha",
        &[("Barras da Ilha", "Ilha › Barras, largura e monitores")],
    );
    search(
        "troca de area",
        &[("Áreas de Trabalho", "Ilha › Áreas de Trabalho e janelas")],
    );
    // the weather, which is off in the Ilha it comes with: by its name and by what its row says
    search("clima", &[("Clima", "Ilha › Hora e agenda")]);
    search("24 horas", &[("Clima", "Ilha › Hora e agenda")]);
    // the options of a gear, by their names
    search(
        "letras do titulo",
        &[("Letras do título", "Ilha › Título da janela ativa")],
    );
    search(
        "monoculo",
        &[
            ("Botão do monóculo", "Ilha › Controle do Tiling"),
            ("Borda da janela em monóculo", "Tiling › Borda"),
        ],
    );
    // the options of the media Widget, in the section of their own on the Ilha page
    search(
        "letra",
        &[
            ("Mostrar a letra da música", "Ilha › Widget de mídia"),
            ("Buscar na internet as que faltam (lrclib.net)", "Ilha › Widget de mídia"),
            ("A letra no lugar do nome da música", "Ilha › Widget de mídia"),
        ],
    );
    search("capas", &[("Capas pela internet", "Ilha › Widget de mídia")]);
    search("linha cantada", &[("Tamanho da linha cantada", "Ilha › Widget de mídia")]);
}

/// A result that only the description found says the part of it that matched, in a third line, which
/// a screen reader reads after the place; one the name found has the two lines it always had.
#[test]
fn a_result_found_only_by_its_description_says_the_part_of_it_that_matched() {
    let (mut koema_comp, mut painel, _, seen) = open_seen("busca-descricao", |_| {});
    let mut search = |text: &str| {
        let page = typed_search(&mut koema_comp, &mut painel, &seen, text);
        let shown = results_with_parts(&page).unwrap();
        // the screen reader reads what the eye does, the third line last
        for (name, place, part) in &shown {
            let read = match part {
                Some(part) => format!("{name}, {place}, {part}"),
                None => format!("{name}, {place}"),
            };
            assert!(
                page.find("list item", &read).is_some(),
                "{read:?} in:\n{}",
                page.dump()
            );
        }
        shown
    };
    // a word only the description of the Galeria's row has
    let about = "A velocidade de download e de upload da rede em uso, com gráfico.";
    let place = "Ilha › Teclado, rede e máquina".to_owned();
    let shown = search("download");
    assert!(
        shown.contains(&(
            "Velocidade da rede".to_owned(),
            place.clone(),
            Some(about.to_owned())
        )),
        "{shown:?}"
    );
    // a word the name has: two lines
    let shown = search("velocidade da rede");
    assert!(
        shown.contains(&("Velocidade da rede".to_owned(), place, None)),
        "{shown:?}"
    );
    // a word that is in some names and in other descriptions: each result by what found it
    let shown = search("cor");
    let (by_name, by_description): (Vec<_>, Vec<_>) =
        (shown.iter()).partition(|(name, ..)| koema_config::fold(name).contains("cor"));
    assert!(!by_name.is_empty() && !by_description.is_empty(), "{shown:?}");
    assert!(by_name.iter().all(|(.., part)| part.is_none()), "{by_name:?}");
    for (name, _, part) in by_description {
        let part = (part.as_deref()).unwrap_or_else(|| panic!("{name}: no third line in {shown:?}"));
        assert!(koema_config::fold(part).contains("cor"), "{name}: {part:?}");
    }
    // a page found by its name has no third line either
    let shown = search("monitores");
    assert!(
        shown
            .iter()
            .any(|(name, _, part)| name == "Monitores" && part.is_none()),
        "{shown:?}"
    );
}

/// What to type to find `name`: lower case, no accents, only what the test's keyboard types, in
/// words, at most as long as `LONGEST`.
fn typed(name: &str) -> String {
    const LONGEST: usize = 32;
    let text: String = koema_config::fold(name)
        .chars()
        .map(
            |c| match c.is_ascii_lowercase() || c.is_ascii_digit() || " ./-:".contains(c) {
                true => c,
                false => ' ',
            },
        )
        .collect();
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    words
        .chars()
        .take(LONGEST)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

/// The pages drawn with cards of their own and no line of the Painel's rule (a page of a service,
/// or Monitores): the search finds them by their name only. A page that is not here must have
/// lines, so that a new page built without them fails; one that is here and gets lines fails
/// too, so that this list is shortened as they are redone.
const PAGES_WITHOUT_LINES: [&str; 1] = ["Som"];

/// Every line of every page of this `shard` (the pages whose place in the sidebar is `shard` of
/// `of`) is found by its name with its page and its section, and the result leads to it: its
/// page chosen, the line in view with room above and under it, the keyboard on its control. The
/// lines are read off each page's accessibility tree, and not asked of the search, so that a line
/// the search never indexed is looked for all the same; and every option of the models is one of
/// them.
fn every_line_is_found_and_led_to(name: &str, shard: usize, of: usize) {
    // a terminal of its own, which the default pins, so the Aplicativos fixados line has an app to
    // take the keyboard on a machine with none installed, as the Arch container
    let (mut koema_comp, mut painel, config, seen) = open_seen(name, |runtime_dir| {
        let applications = runtime_dir.join("data/applications");
        std::fs::create_dir_all(&applications).unwrap();
        let entry = "[Desktop Entry]\nType=Application\nName=koema-test-terminal\nExec=true\nCategories=System;TerminalEmulator;\n";
        std::fs::write(applications.join("koema-test-terminal.desktop"), entry).unwrap();
    });
    let pages: Vec<String> = (seen.screen().names("list item").into_iter())
        .map(str::to_owned)
        .collect();
    assert!(pages.len() >= 25, "the pages of the sidebar: {pages:?}");
    let models = koema_painel::pages(&config);
    assert_eq!(models.len(), pages.len());
    let mut walked = 0;
    for (p, page_name) in pages.iter().enumerate().filter(|(p, _)| p % of == shard) {
        // the page, by its own name: the first of the results
        koema_comp.chord(&mut painel, &[CTRL, F]);
        koema_comp.type_text(&mut painel, &typed(page_name));
        koema_comp.type_key(&mut painel, ENTER);
        let page = koema_comp.until(&mut painel, &seen, page_name, |page| {
            chosen_pages(page) == [page_name.as_str()] && results_of(page).is_none()
        });
        let lines = page.page_lines();
        assert_eq!(
            lines.is_empty(),
            PAGES_WITHOUT_LINES.contains(&page_name.as_str()),
            "{page_name}: lines {lines:?}; a page has lines unless PAGES_WITHOUT_LINES says it has none"
        );
        // every option of the models is a line of the page; but the one a page hides on purpose
        // (a machine with no battery has no time to suspend on it, and the Animações page keeps
        // the two old keys only for a file that has them)
        for setting in &models[p].settings {
            if setting.name == "Suspender na bateria depois de" || setting.hidden {
                continue;
            }
            assert!(
                lines.iter().any(|(_, _, line)| *line == setting.name),
                "{page_name}: the option {:?} is no line:\n{}",
                setting.name,
                page.dump()
            );
        }
        for (_, section, line) in &lines {
            walked += 1;
            let place = koema_painel::place(page_name, Some(section));
            let read = format!("{line}, {place}");
            // typed by its name, found with its place
            koema_comp.type_key(&mut painel, ESC);
            koema_comp.chord(&mut painel, &[CTRL, F]);
            koema_comp.type_text(&mut painel, &typed(line));
            let what = format!("{line:?} found in {place:?}");
            let shown = koema_comp.until_once(&mut painel, &seen, &what, |page| {
                results_of(page).is_some_and(|shown| shown.contains(&(line.clone(), place.clone())))
            });
            // led to: the keyboard to the results, down to its row, and Enter
            let on = |page: &seen::Screen| {
                (page.all("list item").into_iter())
                    .find(|row| row.focused)
                    .map(|row| row.name.clone())
            };
            let mut shown = shown;
            for _ in 0..=results_of(&shown).unwrap().len() {
                if on(&shown).as_deref() == Some(read.as_str()) {
                    break;
                }
                let before = on(&shown);
                koema_comp.type_key(&mut painel, DOWN);
                shown = koema_comp.until_once(&mut painel, &seen, "the keyboard on the next result", |page| {
                    on(page) != before
                });
            }
            assert_eq!(on(&shown).as_deref(), Some(read.as_str()), "{}", shown.dump());
            koema_comp.type_key(&mut painel, ENTER);
            let what = format!("{line:?} of {page_name:?} in view, with the keyboard on it");
            koema_comp.until(&mut painel, &seen, &what, |page| {
                if chosen_pages(page) != [page_name.as_str()] || results_of(page).is_some() {
                    return false;
                }
                let Some(holder) = page.holder("group", line) else {
                    return false;
                };
                let (top, bottom) = seen.top_and_bottom(holder);
                let (_, end) = seen.top_and_bottom(page.all("window")[0]);
                // under the title bar and above the window's end, with room to spare
                if top < 48 || bottom > end - 16 {
                    return false;
                }
                // the keyboard is in the line: on its control, or, when the line is off, on the way
                // to what turns it on, or on the line itself
                page.holding("group", line)
                    .nodes()
                    .iter()
                    .any(|node| node.focused)
            });
        }
    }
    assert!(walked > 0, "no line walked");
    assert_eq!(painel.ended, None);
}

/// The switches of the Galeria's rows: the Ilha's page has the media Widget's own options below it,
/// which are `media.toml`'s and not the Galeria's.
fn widget_switches(page: &seen::Screen) -> Vec<&seen::Node> {
    const OPTIONS: [&str; 4] = [
        "Capas pela internet",
        "Mostrar a letra da música",
        "Buscar na internet as que faltam (lrclib.net)",
        "A letra no lugar do nome da música",
    ];
    (page.all("switch").into_iter())
        .filter(|switch| !OPTIONS.contains(&switch.name.as_str()) && !switch.name.starts_with("Letras para "))
        .collect()
}

#[test]
fn every_line_of_the_pages_is_found_by_its_name_and_led_to_a() {
    every_line_is_found_and_led_to("busca-todas-0", 0, 4);
}

#[test]
fn every_line_of_the_pages_is_found_by_its_name_and_led_to_b() {
    every_line_is_found_and_led_to("busca-todas-1", 1, 4);
}

#[test]
fn every_line_of_the_pages_is_found_by_its_name_and_led_to_c() {
    every_line_is_found_and_led_to("busca-todas-2", 2, 4);
}

#[test]
fn every_line_of_the_pages_is_found_by_its_name_and_led_to_d() {
    every_line_is_found_and_led_to("busca-todas-3", 3, 4);
}

/// The pages over a service, or over what Koema Comp says: their lines depend on a reading.
const SERVICE_PAGES: [&str; 11] = [
    "Rede",
    "Bluetooth",
    "Impressoras",
    "Monitores",
    "Usuários",
    "Energia",
    "Data e hora",
    "Idioma",
    "Atualizações",
    "Aplicativos padrão",
    "Sobre",
];

/// What the machine shows as a line when a service has data, and not when it has none: a status
/// that gives way to the list it stands for.
const LINES_THAT_GIVE_WAY: [(&str, &str); 1] = [("Impressoras", "Impressoras")];

/// The lines of the pages of a service are there from the moment the Painel opens, with the
/// services answering on the bus and no page looked at yet: the search finds each by its name and
/// says where it is. The lines are those the pages show with no service at all, read first off a
/// Painel of its own, since each is an option the page has whatever the service says.
#[test]
fn the_lines_of_the_service_pages_are_found_before_any_page_is_looked_at() {
    let mut expected: Vec<(String, String, String)> = Vec::new();
    {
        let (mut koema_comp, mut painel, _, seen) = open_seen("busca-fria-sem-servico", |_| {});
        for page_name in SERVICE_PAGES {
            koema_comp.chord(&mut painel, &[CTRL, F]);
            koema_comp.type_text(&mut painel, &typed(page_name));
            koema_comp.type_key(&mut painel, ENTER);
            let page = koema_comp.until(&mut painel, &seen, page_name, |page| {
                chosen_pages(page) == [page_name] && results_of(page).is_none() && {
                    let lines = page.page_lines();
                    // the page of monitors is made when Koema Comp answers
                    !lines.is_empty()
                        && (page_name != "Monitores" || lines.iter().any(|(_, _, line)| line == "Espelhar"))
                }
            });
            for (_, section, line) in page.page_lines() {
                if !LINES_THAT_GIVE_WAY.contains(&(page_name, line.as_str())) {
                    expected.push((page_name.to_owned(), section, line));
                }
            }
        }
        assert_eq!(painel.ended, None);
    }
    assert!(
        expected.len() >= 40,
        "the lines of the pages of a service: {expected:?}"
    );
    let mut fakes = None;
    let (mut koema_comp, mut painel, _, seen) = open_seen("busca-fria-com-servicos", |runtime_dir| {
        fakes = Some(service_pictures::backing_all(runtime_dir));
    });
    for (page_name, section, line) in &expected {
        let place = koema_painel::place(page_name, Some(section));
        koema_comp.type_key(&mut painel, ESC);
        koema_comp.chord(&mut painel, &[CTRL, F]);
        koema_comp.type_text(&mut painel, &typed(line));
        let what = format!("{line:?} found in {place:?}");
        koema_comp.until_once(&mut painel, &seen, &what, |page| {
            results_of(page).is_some_and(|shown| shown.contains(&(line.clone(), place.clone())))
        });
    }
    assert_eq!(painel.ended, None);
    drop(fakes);
}

/// The arrows walk the results from the search, and Esc on a result ends the search as it does
/// in the search itself: the page that was shown is back, the search empty.
#[test]
fn the_arrows_walk_the_results_and_escape_on_one_ends_the_search() {
    let (mut koema_comp, mut painel, _, seen) = open_seen("busca-setas", |_| {});
    koema_comp.chord(&mut painel, &[CTRL, F]);
    koema_comp.type_text(&mut painel, "borda");
    let page = koema_comp.until(&mut painel, &seen, "the results", |page| {
        results_of(page).is_some_and(|shown| shown.len() > 3)
    });
    let results = results_with_parts(&page).unwrap();
    let on = |page: &seen::Screen| {
        (page.all("list item").into_iter())
            .find(|row| row.focused)
            .map(|row| row.name.clone())
    };
    let read = |(name, place, part): &(String, String, Option<String>)| match part {
        Some(part) => format!("{name}, {place}, {part}"),
        None => format!("{name}, {place}"),
    };
    // Down: the first result, then the next, and Up the one before
    koema_comp.type_key(&mut painel, DOWN);
    let page = koema_comp.until(&mut painel, &seen, "the first result", |page| {
        on(page).as_deref() == Some(read(&results[0]).as_str())
    });
    assert_eq!(on(&page), Some(read(&results[0])));
    koema_comp.type_key(&mut painel, DOWN);
    koema_comp.until(&mut painel, &seen, "the second result", |page| {
        on(page).as_deref() == Some(read(&results[1]).as_str())
    });
    koema_comp.type_key(&mut painel, UP);
    koema_comp.until(&mut painel, &seen, "the first result again", |page| {
        on(page).as_deref() == Some(read(&results[0]).as_str())
    });
    // Esc: the results are gone, the search is empty and has the keyboard
    koema_comp.type_key(&mut painel, ESC);
    let page = koema_comp.until(&mut painel, &seen, "the search ended", |page| {
        results_of(page).is_none() && page.says("Aplicativos fixados")
    });
    let search = page.find("search box", SEARCH).unwrap();
    assert!(search.focused, "{}", page.dump());
    assert_eq!(seen.text(search), "");
}

/// A click on a result leads to it as Enter does: its page chosen, the keyboard on its control.
#[test]
fn a_click_on_a_result_leads_to_its_line() {
    let (mut koema_comp, mut painel, _, seen) = open_seen("busca-clique", |_| {});
    koema_comp.chord(&mut painel, &[CTRL, F]);
    koema_comp.type_text(&mut painel, "letras do titulo");
    let result = "Letras do título, Ilha › Título da janela ativa";
    let page = koema_comp.until(&mut painel, &seen, "the result", |page| {
        page.find("list item", result).is_some()
    });
    let at = koema_comp.spot(&seen, &page, "list item", result, (0.5, 0.5));
    koema_comp.click_at(&mut painel, at);
    // the Widget is not in the bar, so its gear stays shut: its row, with the keyboard on its switch
    let page = koema_comp.until(
        &mut painel,
        &seen,
        "the page of the result, with the keyboard",
        |page| {
            chosen_pages(page) == ["Ilha"]
                && results_of(page).is_none()
                && (page.find("switch", "Título da janela ativa")).is_some_and(|switch| switch.focused)
        },
    );
    assert_eq!(painel.ended, None, "{}", page.dump());
}

/// An option inside the gear of a Widget that is in the bar: the search opens the gear, the
/// keyboard goes to the option itself, and it is in view with room around it, and stays there:
/// the keyboard going to a control still sliding open once had GTK scroll the page back.
#[test]
fn an_option_of_a_gear_found_opens_the_gear_and_takes_the_keyboard() {
    let (mut koema_comp, mut painel, _, seen) = open_seen("busca-engrenagem", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), ILHA_PADRAO).unwrap();
    });
    // where the row of the Widget is on the page not scrolled
    koema_comp.go(&mut painel, &seen, "ilha");
    let page = koema_comp.until(&mut painel, &seen, "the Ilha page", |page| {
        page.holder("group", "Título da janela ativa").is_some()
    });
    let (natural, _) = seen.top_and_bottom(page.holder("group", "Título da janela ativa").unwrap());
    // from a page already scrolled, to a place on it that the page is not scrolled to
    koema_comp.search(&mut painel, &seen, "timer e cronometro");
    koema_comp.wait(&mut painel, Duration::from_secs(2));
    koema_comp.search(&mut painel, &seen, "letras do titulo");
    koema_comp.until(&mut painel, &seen, "the letters, with the keyboard", |page| {
        (page.find("spin button", "Letras do título")).is_some_and(|letters| letters.focused)
    });
    // later, when whatever scrolls by itself has had its time
    koema_comp.wait(&mut painel, Duration::from_secs(2));
    let page = koema_comp.until(&mut painel, &seen, "the letters, in view", |page| {
        let Some(letters) = page.find("spin button", "Letras do título") else {
            return false;
        };
        let (top, bottom) = seen.top_and_bottom(letters);
        let (_, end) = seen.top_and_bottom(page.all("window")[0]);
        letters.focused && top >= 48 && bottom <= end - 16
    });
    assert!(
        (page.find("toggle button", "Opções: Título da janela ativa")).is_some_and(|gear| gear.chosen),
        "the gear is open:\n{}",
        page.dump()
    );
    assert_eq!(chosen_pages(&page), ["Ilha"]);
    // the page is scrolled to the row of the Widget, which is above where the page not scrolled
    // has it: a third of what the window leaves over is above it
    let (row, _) = seen.top_and_bottom(page.holder("group", "Título da janela ativa").unwrap());
    assert!(
        row + 40 <= natural,
        "the row at {row}, and {natural} with the page at its top"
    );
}

/// A line searched for again and again is in view every time once the page is at rest, and at the
/// same height: also when the keyboard goes far from it, to the way out of a file in error, and with
/// "Menos movimento".
#[test]
fn a_line_searched_for_again_rests_in_view_at_the_same_height() {
    let mut found = Vec::new();
    let still = "[accessibility]\nreduce_motion = true\n";
    for (name, island, appearance) in [
        ("altura", ILHA_PADRAO, ""),
        ("altura-erro", "[[bar]\n", ""),
        ("altura-parada", ILHA_PADRAO, still),
    ] {
        let (mut koema_comp, mut painel, _, seen) = open_seen(&format!("busca-{name}"), |runtime_dir| {
            std::fs::write(runtime_dir.join("config/koema/island.toml"), island).unwrap();
            std::fs::write(runtime_dir.join("config/koema/appearance.toml"), appearance).unwrap();
        });
        let mut heights = Vec::new();
        for _ in 0..4 {
            for (search, line) in [
                ("timer e cronometro", "Timer e cronômetro"),
                ("titulo da janela ativa", "Título da janela ativa"),
                ("titulo da janela ativa", "Título da janela ativa"),
            ] {
                koema_comp.search(&mut painel, &seen, search);
                // later, when whatever scrolls by itself has had its time
                koema_comp.wait(&mut painel, Duration::from_secs(2));
                let page = koema_comp.until(&mut painel, &seen, line, |page| {
                    results_of(page).is_none() && page.holder("group", line).is_some()
                });
                let (top, bottom) = seen.top_and_bottom(page.holder("group", line).unwrap());
                let (_, end) = seen.top_and_bottom(page.all("window")[0]);
                heights.push((top, top >= 48 && bottom <= end - 16));
            }
        }
        found.push((name, heights));
    }
    for (name, heights) in &found {
        assert!(heights.iter().all(|(_, in_view)| *in_view), "{name}: {found:?}");
        // the first round begins with the page at its top
        let rounds: Vec<_> = heights.chunks(3).skip(1).collect();
        assert!(rounds.windows(2).all(|two| two[0] == two[1]), "{name}: {found:?}");
    }
}

/// A page can make its lines again as it is shown, with the monitors there are then: Ilha
/// right after the Painel opens, and it and Monitores after a monitor was plugged in with another page
/// shown. The search leads to the line the page has now.
#[test]
fn a_line_made_again_as_its_page_is_shown_is_the_one_the_search_leads_to() {
    let (mut koema_comp, mut painel, _, seen) = open_seen("busca-linha-refeita", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), ILHA_PADRAO).unwrap();
    });
    let bar = (None, "Monitores da barra “main”", "monitores da barra main");
    // each monitor has its own, and the search leads to the first's
    let on = (Some("Koema Headless"), "Ligado", "liga ou desliga este monitor");
    led_to(&mut koema_comp, &mut painel, &seen, bar, "right after the Painel opened");
    led_to(&mut koema_comp, &mut painel, &seen, on, "the first time");

    koema_comp.go(&mut painel, &seen, "cantos das janelas");
    let properties = PhysicalProperties {
        size: (0, 0).into(),
        subpixel: Subpixel::Unknown,
        make: "Koema".into(),
        model: "Another".into(),
        serial_number: "2".into(),
    };
    let mode = koema_comp.outputs[0].current_mode().unwrap();
    let output = (koema_comp.state).add_output("headless-2".into(), properties, mode, Transform::Normal);
    koema_comp.outputs.push(output);
    led_to(&mut koema_comp, &mut painel, &seen, bar, "a monitor plugged in");
    led_to(&mut koema_comp, &mut painel, &seen, on, "a monitor plugged in");
}

/// Searches for the line `name` with `words` and sees the keyboard in it, in view; in the card of the
/// monitor `card`, if it is on one.
fn led_to(
    koema_comp: &mut KoemaComp,
    painel: &mut Painel,
    seen: &Seen,
    (card, name, words): (Option<&str>, &str, &str),
    when: &str,
) {
    let on_it = |page: &seen::Screen| {
        let line = match card {
            Some(card) => page.inside("grid cell", card).holding("group", name),
            None => page.holding("group", name),
        };
        line.nodes().iter().find(|node| node.focused).cloned()
    };
    koema_comp.search(painel, seen, words);
    koema_comp.until(painel, seen, &format!("the keyboard on {name:?}, {when}"), |page| on_it(page).is_some());
    // the scroll and the blink are over
    koema_comp.wait(painel, Duration::from_secs(2));
    let page = koema_comp.read(painel, seen);
    let (top, bottom) = seen.top_and_bottom(&on_it(&page).unwrap());
    let (start, end) = seen.top_and_bottom(page.all("window")[0]);
    // what is asked of a control starts under the title bar, and the window's height has it
    let end = end - start - 47;
    assert!(top >= 0 && bottom <= end, "{name}, {when}: {top} to {bottom} of {end}");
}

/// A line that leaves the page before the search arrives at it, as a bar's does when the Ilha's file
/// changes, does not leave the page still for good: it goes on following the keyboard.
#[test]
fn a_page_whose_line_left_before_the_search_arrived_still_follows_the_keyboard() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("busca-linha-some", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), ILHA_PADRAO).unwrap();
    });
    // the page shown a first time makes the bars' lines again, with the monitors it has read
    koema_comp.go(&mut painel, &seen, "ilha");
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    koema_comp.chord(&mut painel, &[CTRL, F]);
    koema_comp.focus_on(&mut painel, &seen, SEARCH);
    koema_comp.type_text(&mut painel, "barra main");
    koema_comp.until(&mut painel, &seen, "the bar found", |page| results_of(page).is_some());
    // with no frame given to the Painel, it is on its way to the line until there is one
    let outputs = std::mem::take(&mut koema_comp.outputs);
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "on its way", |page| results_of(page).is_none());
    let other = ILHA_PADRAO.replace("\"volume\", ", "");
    std::fs::write(config.join("island.toml"), other).unwrap();
    // the bars' lines are made again together with the preview
    koema_comp.until(&mut painel, &seen, "the page made again", |page| {
        page.find("list item", "Layout do teclado: Direita, posição 1 de 1").is_some()
    });
    koema_comp.outputs = outputs;
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let mut places: Vec<(String, i32, i32, bool)> = Vec::new();
    // down to a control some 700 px under what the window shows with the page at its top
    for _ in 0..40 {
        if places.last().is_some_and(|(name, ..)| name == "Bateria") {
            break;
        }
        koema_comp.type_key(&mut painel, TAB);
        koema_comp.wait(&mut painel, Duration::from_millis(400));
        let page = koema_comp.read(&mut painel, &seen);
        let (_, end) = seen.top_and_bottom(page.all("window")[0]);
        if let Some(on) = page.nodes().iter().find(|node| node.focused) {
            let (top, bottom) = seen.top_and_bottom(on);
            places.push((on.name.clone(), top, bottom, top >= 0 && bottom <= end));
        }
    }
    assert!(places.iter().all(|(.., in_view)| *in_view), "{places:#?}");
    assert!(places.last().is_some_and(|(name, ..)| name == "Bateria"), "{places:#?}");
}

/// The brightness, over the first 3.5 seconds after the search led to the line of the relógio
/// (Barra de Tarefas), of the strip of its card beside its icon, where nothing is drawn but the
/// highlight; the brightness it has at rest comes first. `appearance` is the file of the
/// accessibility, and `later`, if there is one, is saved over it once the Painel is open: the
/// Painel follows it with no restart.
fn lit_strip_after_a_search(
    name: &str,
    appearance: &str,
    later: Option<&str>,
) -> (f64, Vec<(Duration, f64)>) {
    let (mut koema_comp, mut painel, config, seen) = open_seen(name, |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/appearance.toml"), appearance).unwrap();
    });
    let output = koema_comp.outputs[0].clone();
    let mut screen = camera::Screen::new(&output);
    let width = output.current_mode().unwrap().size.w as usize;
    let page = koema_comp.until(&mut painel, &seen, "the line of the relógio", |page| {
        page.holder("group", "Relógio").is_some()
    });
    let (x, y, _, height) = seen.extents(page.holder("group", "Relógio").unwrap());
    let window = koema_comp.state.space.elements().next().unwrap();
    let at = koema_comp.state.space.element_geometry(window).unwrap().loc;
    // the tree's places leave out the 32 px of padding of the page
    let (left, top) = ((at.x + x + 32 + 4) as usize, (at.y + y + 32 + 8) as usize);
    let strip = |koema_comp: &mut KoemaComp, screen: &mut camera::Screen| -> f64 {
        let rgba = screen.frame(&mut koema_comp.state, true);
        let (mut sum, mut count) = (0.0, 0.0);
        for row in top..top + (height - 16) as usize {
            for column in left..left + 8 {
                let pixel = (row * width + column) * 4;
                sum += rgba[pixel..pixel + 3].iter().map(|&c| f64::from(c)).sum::<f64>();
                count += 3.0;
            }
        }
        sum / count
    };
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let rest = strip(&mut koema_comp, &mut screen);
    if let Some(later) = later {
        save(&config.join("appearance.toml"), later);
        koema_comp.wait(&mut painel, Duration::from_secs(2));
    }
    koema_comp.chord(&mut painel, &[CTRL, F]);
    koema_comp.type_text(&mut painel, "relogio");
    koema_comp.until(&mut painel, &seen, "the relógio found", |page| {
        results_of(page).is_some_and(|shown| shown.len() > 1)
    });
    koema_comp.type_key(&mut painel, ENTER);
    let started = Instant::now();
    let mut series = Vec::new();
    while started.elapsed() < Duration::from_millis(3500) {
        koema_comp.wait(&mut painel, Duration::from_millis(20));
        series.push((started.elapsed(), strip(&mut koema_comp, &mut screen)));
    }
    (rest, series)
}

/// How long the strip is lit, in runs: from when it is above half the way from `rest` to its
/// highest, to when it is not.
fn lit_runs(rest: f64, series: &[(Duration, f64)]) -> (f64, Vec<Duration>) {
    let peak = series
        .iter()
        .map(|(_, brightness)| *brightness)
        .fold(rest, f64::max);
    let lit = |brightness: f64| brightness > rest + (peak - rest) / 2.0;
    let mut runs = Vec::new();
    let mut from = None;
    for &(at, brightness) in series {
        match (lit(brightness), from) {
            (true, None) => from = Some(at),
            (false, Some(start)) => {
                runs.push(at - start);
                from = None;
            }
            _ => {}
        }
    }
    if let (Some(start), Some((end, _))) = (from, series.last()) {
        runs.push(*end - start);
    }
    (peak - rest, runs)
}

/// The line the search led to blinks once and is gone, in under a second and a half; with
/// "Menos movimento" it does not blink but is lit, still, for about two seconds, and is gone
/// too. Read off the pixels of the monitor, frame after frame.
#[test]
fn the_line_found_blinks_once_and_with_menos_movimento_stays_lit_still() {
    let (rest, series) = lit_strip_after_a_search("busca-pisca", "", None);
    let (rise, runs) = lit_runs(rest, &series);
    assert!(
        rise > 6.0,
        "the line is lit: {rise} over {rest}, from\n{series:.5?}"
    );
    assert_eq!(runs.len(), 1, "one blink, not {runs:?}, from\n{series:.5?}");
    assert!(runs[0] < Duration::from_millis(1400), "a blink, not {runs:?}");
    let end = series.last().unwrap().1;
    assert!((end - rest).abs() < 1.0, "gone after: {end} for {rest}");

    let (rest, series) = lit_strip_after_a_search(
        "busca-sem-movimento",
        "[accessibility]\nreduce_motion = true\n",
        None,
    );
    let (rise, runs) = lit_runs(rest, &series);
    assert!(
        rise > 6.0,
        "the line is lit: {rise} over {rest}, from\n{series:.5?}"
    );
    assert_eq!(runs.len(), 1, "one highlight, not {runs:?}, from\n{series:.5?}");
    assert!(
        runs[0] > Duration::from_millis(1600),
        "held, not blinked: {runs:?}"
    );
    let end = series.last().unwrap().1;
    assert!((end - rest).abs() < 1.0, "gone after: {end} for {rest}");
}

/// The fill of the blink is seen on the card of the Tema escuro: the three channels of the strip
/// beside the icon rise by 22 of 255 on the average or more at the top of the blink (17 before, a
/// difference that was too small for the eye, which found only the ring), and the blink is still
/// one that goes.
#[test]
fn the_fill_of_the_blink_is_seen_on_the_card_of_the_dark_tema() {
    let (rest, series) = lit_strip_after_a_search("busca-pisca-escuro", "", None);
    let (rise, runs) = lit_runs(rest, &series);
    assert!(rise > 22.0, "the strip rises by {rise} over {rest}");
    assert_eq!(runs.len(), 1, "one blink, not {runs:?}");
    let end = series.last().unwrap().1;
    assert!((end - rest).abs() < 1.0, "gone after: {end} for {rest}");
}

/// The level and the speed of `[motion]` reach GTK in the running Painel: with the level none the
/// line found is lit still as with "Menos movimento", with reduced it still blinks, and at twice
/// the speed the blink is over in half the time; saved with the Painel open, each takes hold with
/// no restart, and the blink follows what is saved last.
#[test]
fn the_level_and_the_speed_reach_the_blink_of_the_line_found_with_no_restart() {
    let blinks = |series: &[(Duration, f64)], rest: f64| {
        let (rise, runs) = lit_runs(rest, series);
        assert!(
            rise > 6.0,
            "the line is lit: {rise} over {rest}, from\n{series:.5?}"
        );
        assert_eq!(runs.len(), 1, "one highlight, not {runs:?}, from\n{series:.5?}");
        let end = series.last().unwrap().1;
        assert!((end - rest).abs() < 1.0, "gone after: {end} for {rest}");
        runs[0]
    };
    // from the start of the Painel: none holds the highlight still, reduced blinks
    let (rest, series) =
        lit_strip_after_a_search("busca-nivel-nenhuma", "[motion]\nlevel = \"none\"\n", None);
    assert!(
        blinks(&series, rest) > Duration::from_millis(1600),
        "none: held still"
    );
    let (rest, series) =
        lit_strip_after_a_search("busca-nivel-reduzidas", "[motion]\nlevel = \"reduced\"\n", None);
    assert!(
        blinks(&series, rest) < Duration::from_millis(1400),
        "reduced: a blink"
    );
    // saved while it runs: blinking, then still, with the level; the speed halves the blink
    let (rest, series) =
        lit_strip_after_a_search("busca-nivel-ao-vivo", "", Some("[motion]\nlevel = \"none\"\n"));
    assert!(
        blinks(&series, rest) > Duration::from_millis(1600),
        "saved as none: held still"
    );
    let (rest, series) =
        lit_strip_after_a_search("busca-velocidade-lenta", "", Some("[motion]\nspeed = 0.5\n"));
    let slow = blinks(&series, rest);
    let (rest, series) =
        lit_strip_after_a_search("busca-velocidade-dobro", "", Some("[motion]\nspeed = 2\n"));
    let fast = blinks(&series, rest);
    assert!(
        slow > fast * 3 && fast < Duration::from_millis(700),
        "a quarter of the time at four times the speed: {slow:?} and {fast:?}"
    );
}

/// What the search shows for `text` typed: its results, once they are the ones of this text.
fn typed_search(koema_comp: &mut KoemaComp, painel: &mut Painel, seen: &Seen, text: &str) -> seen::Screen {
    // what is in the search is taken out, wherever the keyboard was
    koema_comp.chord(painel, &[CTRL, F]);
    koema_comp.chord(painel, &[CTRL, A]);
    koema_comp.type_key(painel, BACKSPACE);
    koema_comp.type_text(painel, text);
    // the same on two readings in a row, once the search has caught up with the typing
    koema_comp.until(painel, seen, text, |page| results_of(page).is_some())
}

/// The pictures of what the search shows and leads to, named `prefix`-...: the results (several,
/// one, none), the keyboard on one, and the page of each kind of line it led to (the end of a
/// long page, a line of the Galeria, an option of a gear) at the middle of the blink and at rest.
fn pictures_of_a_search(
    koema_comp: &mut KoemaComp,
    painel: &mut Painel,
    seen: &Seen,
    camera: &mut camera::Camera,
    prefix: &str,
) {
    for (what, text) in [
        ("varios", "cor"),
        ("um", "letras do titulo"),
        ("nenhum", "xyzxyz"),
    ] {
        typed_search(koema_comp, painel, seen, text);
        shoot(koema_comp, painel, camera, &format!("{prefix}-{what}"));
    }
    typed_search(koema_comp, painel, seen, "cor");
    koema_comp.type_key(painel, DOWN);
    koema_comp.type_key(painel, DOWN);
    shoot(koema_comp, painel, camera, &format!("{prefix}-foco"));
    for (what, text) in [
        ("longa", "seus atalhos"),
        ("galeria", "timer e cronometro"),
        ("engrenagem", "letras do titulo"),
    ] {
        typed_search(koema_comp, painel, seen, text);
        koema_comp.type_key(painel, ENTER);
        shoot_after(koema_comp, painel, camera, &format!("{prefix}-{what}-meio"), 330);
        shoot_after(koema_comp, painel, camera, &format!("{prefix}-{what}-repouso"), 1500);
    }
}

/// Not compared: pictures of the search, in the Tema escuro and claro, with the text at 1.5 and in
/// alto contraste, with "Menos movimento", and on the window as it opens on a monitor of 1280 x
/// 800 and on one of 1920 x 1080. Run with the folder for the PNGs in `KOEMA_PICTURES`; each
/// window's place is printed.
#[test]
#[ignore]
fn pictures_of_the_search() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let on_title = |runtime_dir: &Path| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), ILHA_PADRAO).unwrap();
    };
    let (mut koema_comp, mut painel, config, seen) = open_seen("fotos-busca", on_title);
    for (look, accessibility, shell) in LOOKS {
        std::fs::write(config.join("appearance.toml"), accessibility).unwrap();
        std::fs::write(config.join("shell.toml"), shell).unwrap();
        koema_comp.wait(&mut painel, Duration::from_secs(2));
        pictures_of_a_search(
            &mut koema_comp,
            &mut painel,
            &seen,
            &mut camera,
            &format!("busca-{look}"),
        );
    }
    // "Menos movimento": the line is highlighted, still, and loses it after a while
    std::fs::write(
        config.join("appearance.toml"),
        "[accessibility]\nreduce_motion = true\n",
    )
    .unwrap();
    std::fs::write(config.join("shell.toml"), "").unwrap();
    koema_comp.wait(&mut painel, Duration::from_secs(2));
    for (what, text) in [("galeria", "timer e cronometro"), ("longa", "seus atalhos")] {
        typed_search(&mut koema_comp, &mut painel, &seen, text);
        koema_comp.type_key(&mut painel, ENTER);
        shoot_after(
            &mut koema_comp,
            &mut painel,
            &mut camera,
            &format!("busca-menos-movimento-{what}-inicio"),
            150,
        );
        shoot_after(
            &mut koema_comp,
            &mut painel,
            &mut camera,
            &format!("busca-menos-movimento-{what}-meio"),
            1000,
        );
        shoot_after(
            &mut koema_comp,
            &mut painel,
            &mut camera,
            &format!("busca-menos-movimento-{what}-depois"),
            1500,
        );
    }
    drop(painel);

    for (name, size) in [("1280x800", (1280, 800)), ("1920x1080", (1920, 1080))] {
        let (mut koema_comp, mut painel, _, seen) = open_sized(&format!("fotos-busca-{name}"), size, on_title);
        pictures_of_a_search(
            &mut koema_comp,
            &mut painel,
            &seen,
            &mut camera,
            &format!("busca-{name}"),
        );
    }
}

/// Not compared: the blink of the line a search led to, as a film. The monitor is drawn over and
/// over for 1.7 seconds after the Enter, as the real clock runs, in the dark and the light Tema:
/// `busca-filme-<tema>-<ms>.png`, `<ms>` the milliseconds from the Enter, five digits. Run with the
/// folder for the PNGs in `KOEMA_PICTURES`; the window's place is printed.
#[test]
#[ignore]
fn pictures_of_the_blink_of_a_search_as_a_film() {
    let Some(folder) = std::env::var_os("KOEMA_PICTURES").map(PathBuf::from) else {
        return;
    };
    std::fs::create_dir_all(&folder).unwrap();
    let (mut koema_comp, mut painel, config, seen) = open_seen("fotos-busca-filme", |_| {});
    let output = koema_comp.outputs[0].clone();
    let size = output.current_mode().unwrap().size;
    for (look, accessibility, shell) in [LOOKS[0], LOOKS[1]] {
        std::fs::write(config.join("appearance.toml"), accessibility).unwrap();
        std::fs::write(config.join("shell.toml"), shell).unwrap();
        koema_comp.wait(&mut painel, Duration::from_secs(2));
        typed_search(&mut koema_comp, &mut painel, &seen, "timer e cronometro");
        let mut screen = camera::Screen::new(&output);
        screen.frame(&mut koema_comp.state, true);
        koema_comp.type_key(&mut painel, ENTER);
        let began = Instant::now();
        let mut frames = Vec::new();
        while began.elapsed() < Duration::from_millis(1700) {
            koema_comp.wait(&mut painel, Duration::from_millis(10));
            let frame = screen.frame(&mut koema_comp.state, false);
            let at = began.elapsed().as_millis() as u64;
            // at least 16 ms apart: a film of 60 frames a second
            if frames
                .last()
                .is_none_or(|(last, _): &(u64, Vec<u8>)| at >= last + 16)
            {
                frames.push((at, frame));
            }
        }
        for (ms, frame) in &frames {
            camera::save(
                &folder.join(format!("busca-filme-{look}-{ms:05}.png")),
                (size.w, size.h),
                frame,
            );
        }
        let window = koema_comp.state.space.elements().next().unwrap();
        let at = koema_comp.state.space.element_location(window).unwrap();
        let window = window.geometry().size;
        eprintln!(
            "busca-filme-{look}: {} frames in {} ms; window {} {} {} {}",
            frames.len(),
            frames.last().map_or(0, |frame| frame.0),
            at.x,
            at.y,
            window.w,
            window.h
        );
    }
}

/// Not compared: the pages the second stop shows, the Ilha, Tiling, Aparência and Barra de Tarefas
/// ones, on the window as it opens on a monitor of 1280 x 800 and on one of 1920 x 1080, in the
/// dark and light looks, with the text at 1.5 and in alto contraste: `pagina-<page>-<monitor>-<look>`,
/// and the end of the Ilha and Tiling pages as `-fim`. Run with the folder for the PNGs in
/// `KOEMA_PICTURES`; each window's place is printed.
#[test]
#[ignore]
fn pictures_of_the_pages_on_two_monitors() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    for (name, size) in [("1280x800", (1280, 800)), ("1920x1080", (1920, 1080))] {
        let (mut koema_comp, mut painel, config, seen) = open_sized(
            &format!("fotos-paginas-{name}"),
            size,
            polish_pictures::sample_apps,
        );
        for (look, accessibility, shell) in LOOKS {
            std::fs::write(config.join("appearance.toml"), accessibility).unwrap();
            std::fs::write(config.join("shell.toml"), shell).unwrap();
            koema_comp.wait(&mut painel, Duration::from_secs(2));
            for (id, search) in [
                ("ilha", "ilha"),
                ("tiling", "tiling"),
                ("aparencia", "aparencia"),
                ("barra", "barra de tarefas"),
            ] {
                koema_comp.search(&mut painel, &seen, search);
                shoot(
                    &mut koema_comp,
                    &mut painel,
                    &mut camera,
                    &format!("pagina-{id}-{name}-{look}"),
                );
                if matches!(id, "ilha" | "tiling") && look != "alto-contraste" {
                    koema_comp.scroll_the_page(&mut painel, 10);
                    shoot(
                        &mut koema_comp,
                        &mut painel,
                        &mut camera,
                        &format!("pagina-{id}-{name}-{look}-fim"),
                    );
                    // a page keeps where it was scrolled to: the next look opens it at its top
                    koema_comp.scroll_the_page(&mut painel, -10);
                }
            }
        }
    }
}

/// Painel de Configurações: abrir, páginas, busca e teclado, the search: the
/// pages of the sidebar in their groups, what each search finds and in which
/// order, Enter going to the first with the keyboard on its control and its page chosen in the
/// sidebar, Esc ending the search, and Koema Claro chosen without the mouse.
#[test]
fn the_search_finds_pages_and_options_and_enter_goes_to_the_first() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("busca", |_| {});
    let pages = [
        "Barra de Tarefas",
        "Temas",
        "Ilha",
        "Aparência",
        "Efeitos de Fundo",
        "Animações",
        "Janelas e Áreas de Trabalho",
        "Tiling",
        "Atalhos",
        "Monitores",
        "Luz noturna",
        "Teclado",
        "Mouse e touchpad",
        "Som",
        "Impressoras",
        "Rede",
        "Bluetooth",
        "Energia",
        "Usuários",
        "Data e hora",
        "Idioma",
        "Acessibilidade",
        "Atualizações",
        "Aplicativos padrão",
        "Sobre",
    ];
    let chosen = |page: &seen::Screen| -> Vec<String> {
        (page.all("list item").into_iter())
            .filter(|row| row.chosen)
            .map(|row| row.name.clone())
            .collect()
    };
    // the window is there before the accessibility tree has its rows
    let groups = ["Personalização", "Janelas", "Dispositivos", "Rede", "Sistema"];
    koema_comp.until(
        &mut painel,
        &seen,
        "the sidebar's pages and groups, the first page",
        |page| {
            page.names("list item") == pages
                && chosen(page) == ["Barra de Tarefas"]
                && groups.iter().all(|group| page.says(group))
                && page.says("Aplicativos fixados")
        },
    );

    // what a search shows: each result's name, or that there is none
    let results = |page: &seen::Screen| -> Option<Vec<String>> {
        Some(
            (results_with_parts(page)?.into_iter())
                .map(|(name, ..)| name)
                .collect(),
        )
    };
    let search = |koema_comp: &mut KoemaComp, painel: &mut Painel, text: &str, finds: &[&str]| {
        koema_comp.type_key(painel, ESC);
        koema_comp.chord(painel, &[CTRL, F]);
        koema_comp.type_text(painel, text);
        let page = koema_comp.until(painel, &seen, text, |page| {
            results(page).is_some_and(|found| found == finds)
        });
        assert!(page.find("search box", "Buscar uma opção").unwrap().focused);
    };
    search(
        &mut koema_comp,
        &mut painel,
        "monitor",
        &[
            "Monitores",
            "Alternador de Áreas de Trabalho",
            "Barras da Ilha",
            // the lines of the bar of the Ilha: its width (said by the monitor) and its monitors
            "Largura da barra “main”",
            "Monitores da barra “main”",
            "Como a imagem ocupa a tela",
            "Áreas de Trabalho ao começar",
            "Levar o teclado à Barra de Tarefas",
            "Levar o teclado à Ilha",
            "Trazer de volta a janela minimizada",
            "Janela para o monitor da esquerda",
            "Janela para o monitor da direita",
            "Mostrar a área de trabalho",
            "Abrir a barra de captura",
            "Gravar a tela",
            // the lines of the Monitores page whose sentence says "monitor", the monitor's own, there
            // from the moment the Painel opens, and the one that resets the set
            "Ligado",
            "Escala",
            "Rotação",
            "Espelhar",
            "Voltar ao padrão",
        ],
    );
    let keyboard = [
        "Teclado",
        // the Galeria's Widget of the Ilha page, before the Atalhos' options
        "Layout do teclado",
        "Levar o teclado à Barra de Tarefas",
        "Levar o teclado à Ilha",
        "Trocar o layout do teclado",
        "Layouts do teclado",
        "Opções do teclado",
        // the line of the terminal, of the Aplicativos padrão page, whose sentence names the shortcut
        "Terminal",
    ];
    search(&mut koema_comp, &mut painel, "teclado", &keyboard);
    search(&mut koema_comp, &mut painel, "xyzxyz", &["Nenhuma opção encontrada"]);
    search(&mut koema_comp, &mut painel, "maximizar", &["Maximizar a janela"]);
    let colour = [
        // the sung line of the Ilha's media Widget, on the Ilha page
        "Cor da linha cantada",
        "Imagem do papel de parede",
        "Cor do fundo",
        "Borda da janela em foco",
        "Borda das janelas sem foco",
        "Borda da janela em monóculo",
        "Borda da janela flutuante",
        "Aba da janela mostrada",
        "Título da aba mostrada",
    ];
    search(&mut koema_comp, &mut painel, "cor", &colour);
    // Esc ends it: the page of before is back
    koema_comp.type_key(&mut painel, ESC);
    let page = koema_comp.until(&mut painel, &seen, "the search ended", |page| {
        results(page).is_none()
    });
    assert!(page.says("Aplicativos fixados"), "{}", page.dump());

    // Enter goes to the first found: an option, with the keyboard on its control
    search(
        &mut koema_comp,
        &mut painel,
        "paineis",
        &["Tema", "Força do Desfoque"],
    );
    search(&mut koema_comp, &mut painel, "claro ou escuro", &["Tema"]);
    koema_comp.type_key(&mut painel, ENTER);
    let page = koema_comp.until(&mut painel, &seen, "the option found", |page| {
        (page.find("toggle button", "Koema Escuro")).is_some_and(|dark| dark.focused && dark.chosen)
    });
    assert_eq!(chosen(&page), ["Temas"]);
    // or a page, chosen in the sidebar
    koema_comp.chord(&mut painel, &[CTRL, F]);
    koema_comp.type_text(&mut painel, "monitores");
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "the page found", |page| {
        chosen(page) == ["Monitores"] && results(page).is_none()
    });

    // without the mouse: from Koema Escuro, the one in force, to Koema Claro, and Espaço
    koema_comp.go(&mut painel, &seen, "claro ou escuro");
    let file = config.join("shell.toml");
    let text = koema_comp.press(&mut painel, &[&[TAB]], &[SPACE], &file);
    assert_eq!(text, "theme = \"Koema Claro\"\n");
    koema_comp.until(
        &mut painel,
        &seen,
        "Koema Claro chosen, with the keyboard",
        |page| (page.find("toggle button", "Koema Claro")).is_some_and(|light| light.chosen && light.focused),
    );
    assert_eq!(painel.ended, None);
}

/// Each monitor is a section of lines (which output it is, on or off, resolution, refresh rate,
/// scale, rotation, mirror) under its name, and the set's reset is a line of its own: the search finds
/// them by their names, and a list out of reach says why where its description is.
#[test]
fn the_monitores_page_is_a_section_of_lines_for_each_monitor_and_a_line_to_reset() {
    let (mut koema_comp, mut painel, _, seen) = open_seen("monitores-linhas", |_| {});
    koema_comp.search(&mut painel, &seen, "monitores");
    let page = koema_comp.until(&mut painel, &seen, "the lines", |page| {
        page.page_lines().iter().any(|(_, _, name)| name == "Espelhar")
    });
    let lines: Vec<(String, String)> = (page.page_lines().into_iter())
        .map(|(_, section, name)| (section, name))
        .collect();
    let monitor = lines.first().map(|(section, _)| section.clone()).unwrap();
    for name in [
        "Saída",
        "Ligado",
        "Resolução",
        "Taxa de atualização",
        "Escala",
        "Rotação",
        "Espelhar",
    ] {
        assert!(
            lines.contains(&(monitor.clone(), name.to_owned())),
            "{name} of {monitor}: {lines:?}"
        );
    }
    assert!(
        lines.contains(&("Arranjo".to_owned(), "Voltar ao padrão".to_owned())),
        "{lines:?}"
    );
    // the only monitor on cannot be turned off, and says so where the description of the line is
    let holding = page.holding("group", "Ligado");
    let on = holding.names("label");
    assert_eq!(on[0], "Ligado");
    assert_eq!(on[1], "É o único monitor ligado.", "{}", page.dump());
    // in the window mode the lists are out of reach for that, and each says it, not the switch's reason
    for list in ["Resolução", "Taxa de atualização", "Rotação", "Espelhar"] {
        let holding = page.holding("group", list);
        let labels = holding.names("label");
        assert_eq!(
            labels[1],
            "No modo janela só a escala vale.",
            "{list}: {}",
            page.dump()
        );
    }
    // the search finds a line of it by its name
    koema_comp.chord(&mut painel, &[CTRL, F]);
    koema_comp.type_text(&mut painel, "taxa de atualizacao");
    koema_comp.until(&mut painel, &seen, "the line found", |page| {
        results_of(page).is_some_and(|shown| shown.iter().any(|(name, _)| name == "Taxa de atualização"))
    });
    assert_eq!(painel.ended, None);
}

/// Monitores no modo janela: with two monitors the page says why only the
/// scale is there to change, a scale chosen from the keyboard is written and applied at once
/// with nothing to confirm and the keyboard left on its list, the page follows scales written
/// by hand, and only "Voltar ao padrão" asks, going back by itself after its 15 seconds.
#[test]
fn in_the_window_mode_the_monitores_page_changes_the_scale_alone_and_only_a_reset_asks() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("monitores", |_| {});
    let properties = PhysicalProperties {
        size: (0, 0).into(),
        subpixel: Subpixel::Unknown,
        make: "Koema".into(),
        model: "Headless".into(),
        serial_number: "2".into(),
    };
    let mode = Mode {
        size: (1280, 720).into(),
        refresh: 60_000,
    };
    let second = koema_comp
        .state
        .add_output("headless-2".into(), properties, mode, Transform::Normal);
    koema_comp.outputs.push(second);
    let file = config.join("koema-comp.toml");
    let read = || std::fs::read_to_string(&file).unwrap_or_default();
    let scales = |page: &seen::Screen| -> Vec<String> {
        ["headless-1", "headless-2"]
            .iter()
            .map(|monitor| {
                let card = page.inside("grid cell", monitor);
                // none while the page makes its cards again
                let lists = card.all("combo box");
                lists.get(2).map(|list| list.name.clone()).unwrap_or_default()
            })
            .collect()
    };
    let asks = |page: &seen::Screen| page.find("button", "Manter").is_some();
    // Koema Comp reads the file as it does when it is saved, and gives each monitor's scale
    let applied = |koema_comp: &mut KoemaComp| -> Vec<f64> {
        koema_comp.state.load_config(&config);
        let scale = |output: &Output| output.current_scale().fractional_scale();
        koema_comp.outputs.iter().map(scale).collect()
    };

    koema_comp.go(&mut painel, &seen, "monitores");
    let page = koema_comp.until(&mut painel, &seen, "the two monitors", |page| {
        page.all("switch").len() == 2
    });
    assert!(
        page.says(
            "No modo janela os monitores são partes da janela: aqui só a escala vale. \
             Resolução, taxa de atualização, posição e desligar valem na sessão real."
        ),
        "{}",
        page.dump()
    );
    assert!(page.all("switch").iter().all(|switch| !switch.sensitive));
    for monitor in ["headless-1", "headless-2"] {
        let lists = page.inside("grid cell", monitor);
        let on: Vec<bool> = lists.all("combo box").iter().map(|l| l.sensitive).collect();
        assert_eq!(
            on,
            [false, false, true, false, false],
            "only the scale of {monitor}"
        );
    }
    assert_eq!(scales(&page), ["Automática", "Automática"]);
    assert!(!page.find("button", "Voltar ao padrão").unwrap().sensitive);

    // from the keyboard: the first Tab is on the first monitor's scale, the next on the second's;
    // each key once the one before took effect, so a loaded machine never opens the list late
    koema_comp.type_key(&mut painel, TAB);
    koema_comp.until(&mut painel, &seen, "the keyboard on the first scale", |page| {
        page.find("toggle button", "Automática")
            .is_some_and(|scale| scale.focused)
    });
    koema_comp.press(
        &mut painel,
        &[&[SPACE], &[DOWN], &[DOWN], &[DOWN]],
        &[ENTER],
        &file,
    );
    let page = koema_comp.until(&mut painel, &seen, "the first at 1,5×", |page| {
        scales(page) == ["1,5×", "Automática"]
    });
    assert!(
        page.find("toggle button", "1,5×").unwrap().focused,
        "the keyboard still on the list:\n{}",
        page.dump()
    );
    assert!(!asks(&page), "a scale is not asked about");
    assert_eq!(applied(&mut koema_comp), [1.5, 1.0]);
    koema_comp.type_key(&mut painel, TAB);
    koema_comp.until(&mut painel, &seen, "the keyboard on the second scale", |page| {
        page.find("toggle button", "Automática")
            .is_some_and(|scale| scale.focused)
    });
    koema_comp.press(&mut painel, &[&[SPACE], &[DOWN], &[DOWN]], &[ENTER], &file);
    let page = koema_comp.until(&mut painel, &seen, "the second at 1,25×", |page| {
        scales(page) == ["1,5×", "1,25×"]
    });
    assert!(page.find("toggle button", "1,25×").unwrap().focused);
    assert!(!asks(&page));
    assert_eq!(applied(&mut koema_comp), [1.5, 1.25]);

    // the scales written by hand in the file
    let by_hand = read()
        .replace("scale = 1.5", "scale = 2")
        .replace("scale = 1.25", "scale = 1");
    // a Koema Comp that takes too long to answer what the Painel asks at the file's change: the
    // page asks again by itself and shows the file's scales
    koema_comp.unanswered(&mut painel, &file, &by_hand);
    assert_eq!(applied(&mut koema_comp), [2.0, 1.0]);
    let page = koema_comp.until(&mut painel, &seen, "the scales of the file", |page| {
        scales(page) == ["2×", "1×"]
    });

    // back to the default: applied, asked about and, with no answer, undone
    seen.click(page.find("button", "Voltar ao padrão").unwrap());
    let question = |page: &seen::Screen| -> String {
        let said = page.all("label").into_iter().map(|label| label.name.clone());
        said.filter(|said| said.starts_with("Manter esta configuração? Sem resposta"))
            .collect()
    };
    // the question counts down each second: one reading each, and no torn one has all three
    let page = koema_comp.until_once(&mut painel, &seen, "the question", |page| {
        asks(page) && !question(page).is_empty() && scales(page) == ["Automática", "Automática"]
    });
    let first = question(&page);
    koema_comp.run_until(&mut painel, &file, "the scales gone", |k| applied(k) == [1.0, 1.0]);
    koema_comp.until_once(&mut painel, &seen, "the countdown", |page| {
        let later = question(page);
        !later.is_empty() && later != first
    });
    // its 15 seconds from the click
    let undone = Duration::from_secs(15) + TIMEOUT;
    koema_comp.until_within(&mut painel, &seen, undone, "the scales from before", |page| {
        !asks(page) && scales(page) == ["2×", "1×"]
    });
    koema_comp.run_until(&mut painel, &file, "and applied", |k| applied(k) == [2.0, 1.0]);
}

/// Makes the Painel of the test wait a minute, not 15 seconds, for an answer to "Manter esta
/// configuração?". The question runs on the Painel's own clock, which the load of the machine can
/// run past while the test is still reading the page, and the page is then back as it was. That
/// the question ends after its time is tested with a clock of its own in `widget_data`.
fn write_confirmation(runtime_dir: &Path) {
    std::fs::write(runtime_dir.join("confirmation-secs"), "60").unwrap();
}

/// Whether the `nth` list of the card (a combo box) has the keyboard: it is its button, the node after
/// it, that has it.
fn has_the_keyboard(card: &seen::Screen, nth: usize) -> bool {
    let nodes = card.nodes();
    let list = (nodes.iter().enumerate())
        .filter(|(_, node)| node.role == "combo box")
        .nth(nth);
    list.is_some_and(|(at, _)| nodes.get(at + 1).is_some_and(|button| button.role == "toggle button" && button.focused))
}

/// The Rotação list of the Monitores page in the real session, from the keyboard in a
/// narrow window: 90° is written and applied and asks "Manter esta configuração?"; with no
/// answer the file and the monitor go back by themselves.
#[test]
fn the_monitores_rotation_list_asks_to_keep_and_goes_back_in_a_narrow_window() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("monitores-rotacao", write_confirmation);
    // the real session: the page offers rotation there, not in the window mode
    koema_comp.state.window_mode = false;
    let file = config.join("koema-comp.toml");
    koema_comp.narrow(&mut painel);
    let window = koema_comp.state.space.elements().next().unwrap().geometry();
    assert!(window.size.w <= 700, "{window:?}");
    let turns = |page: &seen::Screen| -> Vec<String> {
        let card = page.inside("grid cell", "headless-1");
        card.all("combo box")
            .iter()
            .map(|list| list.name.clone())
            .collect()
    };
    let asks = |page: &seen::Screen| page.find("button", "Manter").is_some();

    koema_comp.go(&mut painel, &seen, "monitores");
    let page = koema_comp.until(&mut painel, &seen, "the monitor's five lists", |page| {
        turns(page).len() == 5
    });
    assert_eq!(turns(&page)[3], "Normal");
    assert!(page.inside("grid cell", "headless-1").all("combo box")[3].sensitive);

    // resolution, refresh rate, scale, then rotation (and the mirror list after it)
    koema_comp.tab_to_where(&mut painel, &seen, "the rotation list", |page| {
        has_the_keyboard(&page.inside("grid cell", "headless-1"), 3)
    });
    // opened (the list's rows are in the tree once it is), then the next turn chosen
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.until(&mut painel, &seen, "the turns of the list", |page| {
        page.inside("grid cell", "headless-1").says("90°")
    });
    let text = koema_comp.press(&mut painel, &[&[DOWN]], &[ENTER], &file);
    assert!(text.contains("rotation = 90"), "{text}");
    let page = koema_comp.until(&mut painel, &seen, "90° asked about", |page| {
        asks(page) && turns(page).get(3).is_some_and(|turn| turn == "90°")
    });
    assert!(
        page.find("button", "Desfazer").unwrap().focused,
        "{}",
        page.dump()
    );
    koema_comp.state.load_config(&config);
    let output = koema_comp.outputs[0].clone();
    assert_eq!(output.current_transform(), Transform::_270);
    assert_eq!(
        koema_comp.state.space.output_geometry(&output).unwrap().size,
        (1080, 700).into(),
        "the 700 x 1080 monitor, turned"
    );

    // its minute (see [`write_confirmation`]) and then what a loaded machine takes to show it
    let undone = Duration::from_secs(60) + TIMEOUT;
    koema_comp.until_within(&mut painel, &seen, undone, "the rotation from before", |page| {
        !asks(page) && turns(page).get(3).is_some_and(|turn| turn == "Normal")
    });
    koema_comp.run_until(&mut painel, &file, "and applied", |k| {
        k.state.load_config(&config);
        output.current_transform() == Transform::Normal
    });
    assert_eq!(painel.ended, None);
}

/// The Espelhar list of the Monitores page in the real session with two monitors, from
/// the keyboard in a narrow window: the second mirroring the first is written and applied and
/// asks "Manter esta configuração?"; the mirror's scale list is off and says why; with no answer
/// the file and the monitors go back by themselves.
#[test]
fn the_monitores_mirror_list_asks_to_keep_and_goes_back_in_a_narrow_window() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("monitores-espelho", write_confirmation);
    koema_comp.state.window_mode = false;
    // before the second monitor is there: the window is then on the one made narrow
    koema_comp.narrow(&mut painel);
    let properties = PhysicalProperties {
        size: (0, 0).into(),
        subpixel: Subpixel::Unknown,
        make: "Koema".into(),
        model: "Headless".into(),
        serial_number: "2".into(),
    };
    let mode = Mode {
        size: (1280, 720).into(),
        refresh: 60_000,
    };
    let second = koema_comp
        .state
        .add_output("headless-2".into(), properties, mode, Transform::Normal);
    koema_comp.outputs.push(second.clone());
    let file = config.join("koema-comp.toml");
    let window = koema_comp.state.space.elements().next().unwrap().geometry();
    assert!(window.size.w <= 700, "{window:?}");
    // each card's lists: resolution, refresh rate, scale, rotation, mirror
    let lists = |page: &seen::Screen, monitor: &str| -> Vec<(String, bool)> {
        let card = page.inside("grid cell", monitor);
        card.all("combo box")
            .iter()
            .map(|list| (list.name.clone(), list.sensitive))
            .collect()
    };
    let asks = |page: &seen::Screen| page.find("button", "Manter").is_some();

    koema_comp.go(&mut painel, &seen, "monitores");
    let page = koema_comp.until(&mut painel, &seen, "two cards of five lists", |page| {
        lists(page, "headless-1").len() == 5 && lists(page, "headless-2").len() == 5
    });
    for monitor in ["headless-1", "headless-2"] {
        assert_eq!(lists(&page, monitor)[4], ("Não".to_owned(), true), "{monitor}");
    }

    // every control of the first card, then those of the second up to its Espelhar list
    koema_comp.tab_to_where(&mut painel, &seen, "the Espelhar list of headless-2", |page| {
        has_the_keyboard(&page.inside("grid cell", "headless-2"), 4)
    });
    // opened (the list's rows are in the tree once it is), then the next choice taken
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.until(&mut painel, &seen, "the choices of the list", |page| {
        page.inside("grid cell", "headless-2").says("Koema Headless (headless-1)")
    });
    let text = koema_comp.press(&mut painel, &[&[DOWN]], &[ENTER], &file);
    assert!(text.contains("mirror = "), "{text}");
    let page = koema_comp.until(&mut painel, &seen, "the mirror asked about", |page| {
        asks(page)
            && (lists(page, "headless-2").get(4)).is_some_and(|list| list.0.starts_with("Koema Headless"))
    });
    assert!(
        page.find("button", "Desfazer").unwrap().focused,
        "{}",
        page.dump()
    );
    // its scale is off and says why; the other monitor keeps its lists
    assert!(!lists(&page, "headless-2")[2].1, "{}", page.dump());
    assert!(lists(&page, "headless-1")[2].1);
    assert!(
        page.says("Espelho de Koema Headless: não tem escala nem lugar próprios."),
        "{}",
        page.dump()
    );
    koema_comp.state.load_config(&config);
    assert_eq!(koema_comp.state.mirrors, vec![second.clone()]);
    assert_eq!(koema_comp.state.space.outputs().count(), 1);

    // its minute (see [`write_confirmation`]) and then what a loaded machine takes to show it
    let undone = Duration::from_secs(60) + TIMEOUT;
    koema_comp.until_within(&mut painel, &seen, undone, "the monitors from before", |page| {
        !asks(page) && (lists(page, "headless-2").get(4)).is_some_and(|list| list.0 == "Não")
    });
    koema_comp.run_until(&mut painel, &file, "and applied", |k| {
        k.state.load_config(&config);
        k.state.mirrors.is_empty()
    });
    assert_eq!(koema_comp.state.space.outputs().count(), 2);
    assert_eq!(painel.ended, None);
}

/// A monitor plugged in while the Monitores page is open gets its card, and a mode changed
/// outside the Painel shows in its list, with no leaving and coming back.
#[test]
fn the_monitores_page_follows_a_monitor_plugged_in_while_it_is_open() {
    let (mut koema_comp, mut painel, _config, seen) = open_seen("monitores-ligado", |_| {});
    koema_comp.state.window_mode = false;
    koema_comp.go(&mut painel, &seen, "monitores");
    let lists = |page: &seen::Screen, monitor: &str| page.inside("grid cell", monitor).all("combo box").len();
    koema_comp.until(&mut painel, &seen, "the first monitor's card", |page| {
        lists(page, "headless-1") == 5
    });
    let properties = PhysicalProperties {
        size: (0, 0).into(),
        subpixel: Subpixel::Unknown,
        make: "Koema".into(),
        model: "Headless".into(),
        serial_number: "7".into(),
    };
    let mode = Mode {
        size: (1280, 720).into(),
        refresh: 60_000,
    };
    let second = koema_comp
        .state
        .add_output("headless-7".into(), properties, mode, Transform::Normal);
    koema_comp.outputs.push(second);
    koema_comp.until_within(
        &mut painel,
        &seen,
        Duration::from_secs(10),
        "the new card",
        |page| lists(page, "headless-7") == 5,
    );
    assert_eq!(painel.ended, None);
}

/// The Painel in a Koema Comp with two monitors of one make and model, with a name too long for a
/// small drawing, of `size`, side by side or one `above` the other.
fn open_on_twins(
    name: &str,
    size: (i32, i32),
    above: bool,
    prepare: impl FnOnce(&Path),
) -> (KoemaComp, Painel, PathBuf, Seen) {
    let seen = Seen::start(name);
    let runtime_dir = runtime_dir(name);
    let config = runtime_dir.join("config/koema");
    std::fs::create_dir_all(&config).unwrap();
    write_confirmation(&runtime_dir);
    prepare(&runtime_dir);
    let (x, y) = if above { (0, size.1) } else { (size.0, 0) };
    let twin = "make = \"Red Hat, Inc.\"\nmodel = \"QEMU Monitor\"";
    let arrangement = format!(
        "[[arrangement]]\n[[arrangement.monitor]]\n{twin}\nserial = \"1\"\nscale = 1\n\
         [[arrangement.monitor]]\n{twin}\nserial = \"2\"\nx = {x}\ny = {y}\nscale = 1\n"
    );
    std::fs::write(config.join("koema-comp.toml"), arrangement).unwrap();
    let mut koema_comp = KoemaComp::new();
    let first = koema_comp.outputs.pop().unwrap();
    koema_comp.state.remove_output(&first);
    for number in ["1", "2"] {
        let properties = PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "Red Hat, Inc.".into(),
            model: "QEMU Monitor".into(),
            serial_number: number.into(),
        };
        let mode = Mode {
            size: size.into(),
            refresh: 60_000,
        };
        let output =
            (koema_comp.state).add_output(format!("Virtual-{number}"), properties, mode, Transform::Normal);
        koema_comp.outputs.push(output);
    }
    koema_comp.state.load_config(&config);
    let log = runtime_dir.join("painel.log");
    let mut painel = painel(&mut koema_comp, &runtime_dir, &config, &log, true, Some(&seen));
    koema_comp.run_until(&mut painel, &log, "the Painel's window with the keyboard", |k| {
        k.a_window_has_the_keyboard()
    });
    koema_comp.wait(&mut painel, Duration::from_secs(2));
    (koema_comp, painel, config, seen)
}

const DRAWING: &str = "O arranjo dos monitores: arraste um monitor para junto de outro, ou escolha um com \
                       Espaço e mova com as setas.";

/// Where the drawing is in the window that opens on a monitor of 1280 x 800, scrolled to the top:
/// its left, top, right and bottom from the window's corner.
const DRAWN_AT: (i32, i32, i32, i32) = (337, 161, 1023, 419);

/// Whether the pixels of the monitor in the rectangle `from` to `to` are of one colour.
fn one_colour(koema_comp: &mut KoemaComp, from: (i32, i32), to: (i32, i32)) -> bool {
    let output = koema_comp.outputs[0].clone();
    let width = output.current_mode().unwrap().size.w as usize;
    let (from, to) = (koema_comp.on_screen(from), koema_comp.on_screen(to));
    let rgba = camera::Screen::new(&output).frame(&mut koema_comp.state, true);
    let at = |x: usize, y: usize| &rgba[(y * width + x) * 4..][..3];
    let first = at(from.0 as usize, from.1 as usize);
    (from.1 as usize..to.1 as usize)
        .flat_map(|y| (from.0 as usize..to.0 as usize).map(move |x| (x, y)))
        .all(|(x, y)| at(x, y).iter().zip(first).all(|(a, b)| a.abs_diff(*b) < 6))
}

/// Looks at the pixels again and again until they are as `drawn` says, for a loaded machine.
fn until_drawn(
    koema_comp: &mut KoemaComp,
    painel: &mut Painel,
    what: &str,
    drawn: impl Fn(&mut KoemaComp) -> bool,
) {
    let started = Instant::now();
    while !drawn(koema_comp) {
        assert!(started.elapsed() < TIMEOUT, "never drawn: {what}");
        koema_comp.wait(painel, Duration::from_millis(100));
    }
}

/// With one monitor above the other the drawing is small: a name longer than its monitor ends in
/// it, with nothing of a letter against the edge.
#[test]
fn the_names_in_a_small_drawing_end_inside_their_monitors() {
    let (mut koema_comp, mut painel, _config, seen) =
        open_on_twins("monitores-nome", (1280, 800), true, |_| {});
    koema_comp.go(&mut painel, &seen, "monitores");
    // two of 1280 x 800 in the 260 px of the drawing less its margins
    let (width, height) = (182, 114);
    let middle = (DRAWN_AT.0 + DRAWN_AT.2) / 2;
    for top in [DRAWN_AT.1 + 16, DRAWN_AT.1 + 16 + height] {
        let (left, right) = (middle - width / 2, middle + width / 2);
        let (top, bottom) = (top + 5, top + height - 5);
        until_drawn(&mut koema_comp, &mut painel, "its text, not at its edge", |k| {
            !one_colour(k, (left + 5, top), (right - 15, bottom))
                && one_colour(k, (right - 8, top), (right - 3, bottom))
        });
    }
}

/// Dragged under the other, a monitor is drawn whole while the button is still held.
#[test]
fn a_monitor_dragged_down_stays_whole_in_the_drawing() {
    let (mut koema_comp, mut painel, _config, seen) =
        open_on_twins("monitores-arrastado", (1280, 800), false, |_| {});
    koema_comp.go(&mut painel, &seen, "monitores");
    let (left, _, right, bottom) = DRAWN_AT;
    drag_the_second_down(&mut koema_comp, &mut painel);
    // the drawing's margin all along its bottom, and a monitor there above it
    until_drawn(&mut koema_comp, &mut painel, "the monitor dragged, whole", |k| {
        one_colour(k, (left, bottom - 8), (right, bottom))
            && !one_colour(k, (left, bottom - 24), (right, bottom - 8))
    });
}

/// Drags the second of two monitors side by side under the first, with the button left down.
fn drag_the_second_down(koema_comp: &mut KoemaComp, painel: &mut Painel) {
    let (_, top, right, bottom) = DRAWN_AT;
    let middle = (top + bottom) / 2;
    until_drawn(koema_comp, painel, "the edge of the second monitor", |k| {
        !one_colour(k, (right - 40, middle), (right, middle + 4))
    });
    let from = koema_comp.on_screen((right - 150, middle));
    koema_comp.drag_to(painel, from, (from.0 - 300.0, from.1 + 220.0));
}

/// The monitor being dragged is unplugged: the drag ends there, and the page goes on with the other.
#[test]
fn a_monitor_unplugged_while_it_is_dragged_ends_the_drag() {
    let (mut koema_comp, mut painel, config, seen) =
        open_on_twins("monitores-cabo-fora", (1280, 800), false, |_| {});
    koema_comp.go(&mut painel, &seen, "monitores");
    drag_the_second_down(&mut koema_comp, &mut painel);
    let second = koema_comp.outputs.pop().unwrap();
    koema_comp.state.remove_output(&second);
    koema_comp.until(&mut painel, &seen, "one monitor", |page| {
        page.all("switch").len() == 1
    });

    let file = config.join("koema-comp.toml");
    let before = std::fs::read_to_string(&file).unwrap();
    let time = koema_comp.time();
    (koema_comp.state).pointer_button(BTN_LEFT, ButtonState::Released, time);
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    assert_eq!(painel.ended, None);
    // a move would be asked about, and closing the window would take it back
    let page = koema_comp.read(&mut painel, &seen);
    assert!(page.find("button", "Desfazer").is_none(), "asked to keep a move:\n{}", page.dump());
    koema_comp.quits(&mut painel);
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        before,
        "nothing is moved"
    );
}

/// The screen reader finds the drawing, hears which monitor the arrow keys move, and tells the
/// switches of two monitors of one make and model apart.
#[test]
fn the_screen_reader_hears_which_of_two_equal_monitors_is_which() {
    let (mut koema_comp, mut painel, _config, seen) =
        open_on_twins("monitores-leitor", (1280, 800), false, |_| {});
    koema_comp.go(&mut painel, &seen, "monitores");
    let page = koema_comp.until(&mut painel, &seen, "the drawing with the keyboard", |page| {
        page.nodes()
            .iter()
            .any(|node| node.name == DRAWING && node.focused)
            && page.all("switch").len() == 2
    });
    let switches = page.names("switch");
    assert_ne!(switches[0], switches[1]);
    let chosen = |koema_comp: &mut KoemaComp, painel: &mut Painel| {
        let page = koema_comp.read(painel, &seen);
        let drawing = page.nodes().iter().find(|node| node.name == DRAWING).unwrap();
        thread::scope(|scope| {
            let reading = scope.spawn(|| seen.description(drawing));
            while !reading.is_finished() {
                koema_comp.turn(painel);
            }
            reading.join().unwrap()
        })
    };
    let first = chosen(&mut koema_comp, &mut painel);
    assert!(first.starts_with("Red Hat, Inc. QEMU Monitor ("), "{first:?}");
    assert!(switches[0].ends_with(&first), "{first:?} in {switches:?}");
    koema_comp.type_key(&mut painel, SPACE);
    let started = Instant::now();
    loop {
        let second = chosen(&mut koema_comp, &mut painel);
        if switches[1].ends_with(&second) {
            break;
        }
        assert!(started.elapsed() < TIMEOUT, "{second:?} in {switches:?}");
        koema_comp.wait(&mut painel, Duration::from_millis(100));
    }
}

/// The countdown of a change of the arrangement, told to a screen reader: its question once when
/// it appears, not at each second, and that the arrangement went back, after the time runs out and
/// after "Desfazer"; "Manter" says nothing.
#[test]
fn the_screen_reader_hears_the_countdown_once_and_that_the_arrangement_went_back() {
    let locale = english_locale();
    let languages = [
        (
            "pt",
            "monitores",
            "escolha um com Espaço",
            "Manter esta configuração?",
            "A configuração anterior voltou.",
            ["Manter", "Desfazer"],
        ),
        (
            "en",
            "monitors",
            "pick one with Space",
            "Keep this configuration?",
            "The previous configuration is back.",
            ["Keep", "Undo"],
        ),
        (
            "es",
            "pantallas",
            "elige una con Espacio",
            "¿Mantener esta configuración?",
            "Se restauró la configuración anterior.",
            ["Mantener", "Deshacer"],
        ),
    ];
    for (language, page, drawing, question, back, [keep, undo]) in languages {
        // a short count for the time that runs out, which is only listened to, never looked for on
        // the screen; a long one, in a second Painel, for the two buttons, found and pressed
        for (secs, answers) in [("6", false), ("60", true)] {
            let name = format!("monitores-volta-{language}-{secs}");
            let (mut koema_comp, mut painel, _config, seen) =
                open_on_twins(&name, (1280, 800), false, |runtime_dir| {
                    std::fs::write(runtime_dir.join("confirmation-secs"), secs).unwrap();
                    if language != "pt" {
                        std::fs::write(runtime_dir.join("english-locale"), locale.display().to_string())
                            .unwrap();
                        std::fs::write(runtime_dir.join("locale-language"), language).unwrap();
                    }
                });
            // `go` waits for the search box by its Portuguese name
            koema_comp.chord(&mut painel, &[CTRL, F]);
            koema_comp.until(&mut painel, &seen, "the search with the keyboard", |screen| {
                screen.all("search box").iter().any(|node| node.focused)
            });
            koema_comp.type_text(&mut painel, page);
            koema_comp.type_key(&mut painel, ENTER);
            let has_drawing = |screen: &seen::Screen| {
                (screen.nodes().iter()).any(|node| node.focused && node.name.contains(drawing))
            };
            koema_comp.until(&mut painel, &seen, "the drawing with the keyboard", has_drawing);
            let heard = seen.hear();
            // how many times the question was said, and that the arrangement went back
            let said = || {
                let all = heard.all();
                (
                    all.iter().filter(|said| said.starts_with(question)).count(),
                    all.iter().filter(|said| *said == back).count(),
                )
            };
            // until that much was said, and then what is said right after, for nothing to be twice
            let hears = |koema_comp: &mut KoemaComp, painel: &mut Painel, what: &str, expected| {
                let deadline = Instant::now() + TIMEOUT;
                while said() != expected && Instant::now() < deadline {
                    koema_comp.wait(painel, Duration::from_millis(50));
                }
                koema_comp.wait(painel, Duration::from_millis(700));
                assert_eq!(said(), expected, "{language}: {what}: heard {:?}", heard.all());
            };
            let asked = |screen: &seen::Screen| screen.find("button", undo).is_some();
            if !answers {
                // no answer: the question once, the count, and the arrangement goes back
                koema_comp.type_key(&mut painel, DOWN);
                hears(&mut koema_comp, &mut painel, "time out", (1, 1));
                koema_comp.until(&mut painel, &seen, "the time run out", |screen| !asked(screen));
                continue;
            }
            // "Desfazer"
            koema_comp.type_key(&mut painel, DOWN);
            hears(&mut koema_comp, &mut painel, "the question", (1, 0));
            let screen = koema_comp.until_once(&mut painel, &seen, "the question", asked);
            seen.click(screen.find("button", undo).unwrap());
            koema_comp.until(&mut painel, &seen, "undone", |screen| !asked(screen));
            hears(&mut koema_comp, &mut painel, "undone", (1, 1));
            // "Manter"
            koema_comp.type_key(&mut painel, DOWN);
            hears(&mut koema_comp, &mut painel, "the question again", (2, 1));
            let screen = koema_comp.until_once(&mut painel, &seen, "the question again", asked);
            seen.click(screen.find("button", keep).unwrap());
            koema_comp.until(&mut painel, &seen, "kept", |screen| !asked(screen));
            hears(&mut koema_comp, &mut painel, "kept", (2, 1));
        }
    }
}

/// A way back the disk refuses is not said to have happened: not "Desfazer", not the time run out.
#[test]
fn the_screen_reader_does_not_hear_a_way_back_the_disk_refused() {
    for undo in [true, false] {
        let name = format!("monitores-volta-recusada-{undo}");
        // "Desfazer" is found on the screen and pressed: the count must not run out before that
        let secs = if undo { "60" } else { "8" };
        let (mut koema_comp, mut painel, config, seen) =
            open_on_twins(&name, (1280, 800), false, |runtime_dir| {
                std::fs::write(runtime_dir.join("confirmation-secs"), secs).unwrap();
            });
        koema_comp.go(&mut painel, &seen, "monitores");
        koema_comp.until(&mut painel, &seen, "the drawing with the keyboard", |screen| {
            (screen.nodes().iter()).any(|node| node.focused && node.name.contains("escolha um com Espaço"))
        });
        let heard = seen.hear();
        koema_comp.type_key(&mut painel, DOWN);
        let asked = |screen: &seen::Screen| screen.find("button", "Desfazer").is_some();
        let screen = koema_comp.until(&mut painel, &seen, "the question", asked);
        let file = config.join("koema-comp.toml");
        // where the monitor went is said once the disk has it
        koema_comp.run_until(&mut painel, &file, "the move said", |_| {
            heard.all().iter().any(|said| said.contains("agora abaixo"))
        });
        koema_comp.wait(&mut painel, Duration::from_millis(700));
        let before = heard.all().len();
        fill_the_disk(&file);
        if undo {
            seen.click(screen.find("button", "Desfazer").unwrap());
        }
        koema_comp.until(&mut painel, &seen, "the card gone", |screen| !asked(screen));
        koema_comp.run_until(&mut painel, &file, "said", |_| heard.all().len() > before);
        koema_comp.wait(&mut painel, Duration::from_secs(1));
        assert_eq!(heard.all()[before..], [NOT_SAVED], "undo: {undo}");
    }
}

/// The question of a change made far down the page is in view, whole, with the keyboard on
/// "Desfazer": an Enter already on its way goes back, and never keeps what nobody saw. The page
/// does not move again as the question goes, answered or not: the keyboard is on the drawing, under it.
#[test]
fn the_question_of_a_resolution_chosen_far_down_the_page_is_in_view_with_the_keyboard() {
    let (mut koema_comp, mut painel, config, seen) =
        open_on_twins("monitores-pergunta-a-vista", (1280, 800), false, |runtime_dir| {
            std::fs::write(runtime_dir.join("confirmation-secs"), "15").unwrap();
        });
    offer_two_resolutions(&mut koema_comp);
    let file = config.join("koema-comp.toml");
    koema_comp.go(&mut painel, &seen, "monitores");
    let on_the_list = |page: &seen::Screen| has_the_keyboard(&page.inside("grid cell", "Virtual-2"), 0);
    let asked = |page: &seen::Screen| page.find("button", "Desfazer").is_some();
    for answered in ["by an Enter on its way", "by nobody"] {
        koema_comp.tab_to_where(&mut painel, &seen, "the second monitor's resolutions", on_the_list);
        koema_comp.type_key(&mut painel, SPACE);
        koema_comp.until(&mut painel, &seen, "the resolutions", |page| {
            page.inside("grid cell", "Virtual-2").says("1024 × 768")
        });
        let before = std::fs::read_to_string(&file).unwrap();
        let heard = seen.hear();
        let after = koema_comp.press(&mut painel, &[&[DOWN]], &[ENTER], &file);
        assert_ne!(before, after);
        koema_comp.until(&mut painel, &seen, "the question", asked);
        // the scroll is over
        koema_comp.wait(&mut painel, Duration::from_secs(1));
        let page = koema_comp.read(&mut painel, &seen);
        for name in ["Manter", "Desfazer"] {
            assert_in_view(&page, &seen, page.find("button", name).unwrap());
        }
        assert!(page.find("button", "Desfazer").unwrap().focused, "{}", page.dump());
        let questions = heard.all().iter().filter(|said| said.starts_with("Manter esta")).count();
        assert_eq!(questions, 1, "{:?}", heard.all());
        if answered == "by an Enter on its way" {
            koema_comp.type_key(&mut painel, ENTER);
        }
        let there = page_title(&page, &seen);
        let gone = format!("the drawing with the keyboard, answered {answered}");
        koema_comp.until_within(&mut painel, &seen, Duration::from_secs(15) + TIMEOUT, &gone, |page| {
            !asked(page) && on_the_drawing(page)
        });
        koema_comp.wait(&mut painel, Duration::from_secs(1));
        let page = koema_comp.read(&mut painel, &seen);
        assert_eq!(page_title(&page, &seen), there, "answered {answered}");
        koema_comp.run_until(&mut painel, &file, "the file from before", |_| {
            std::fs::read_to_string(&file).unwrap() == before
        });
    }
}

/// Whoever is at the top of the page, where the question comes, sees it come and nothing scroll; the
/// drawing keeps the keyboard, for the next arrow.
#[test]
fn the_question_of_a_monitor_moved_at_the_top_of_the_page_scrolls_nothing() {
    let (mut koema_comp, mut painel, _, seen) =
        open_on_twins("monitores-pergunta-no-alto", (1280, 800), false, write_confirmation);
    koema_comp.go(&mut painel, &seen, "monitores");
    let page = koema_comp.until(&mut painel, &seen, "the drawing with the keyboard", on_the_drawing);
    let before = page_title(&page, &seen);
    koema_comp.type_key(&mut painel, DOWN);
    koema_comp.until(&mut painel, &seen, "the question", |page| page.find("button", "Desfazer").is_some());
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let page = koema_comp.read(&mut painel, &seen);
    assert_eq!(page_title(&page, &seen), before);
    assert!(on_the_drawing(&page), "{}", page.dump());
}

/// With the pointer alone, which gives a switch no keyboard: the page goes up to the question, which has
/// the keyboard, and stays there once it is answered.
#[test]
fn the_question_of_a_switch_clicked_has_the_keyboard_and_the_page_stays_with_it() {
    for answer in ["Desfazer", "Manter"] {
        let name = format!("monitores-pergunta-mouse-{answer}");
        let (mut koema_comp, mut painel, config, seen) =
            open_on_twins(&name, (1280, 800), false, write_confirmation);
        let before = arrangement(&config);
        koema_comp.go(&mut painel, &seen, "monitores");
        let page = koema_comp.asked_by_a_click(&mut painel, &seen);
        assert_ne!(arrangement(&config), before);
        assert_in_view(&page, &seen, page.find("button", answer).unwrap());
        assert!(page.find("button", "Desfazer").unwrap().focused, "{}", page.dump());
        let there = page_title(&page, &seen);
        let at = koema_comp.middle_of(&seen, page.find("button", answer).unwrap());
        koema_comp.click_at(&mut painel, at);
        koema_comp.until(&mut painel, &seen, "answered", |page| page.find("button", "Desfazer").is_none());
        koema_comp.wait(&mut painel, Duration::from_secs(1));
        let page = koema_comp.read(&mut painel, &seen);
        assert_eq!(page_title(&page, &seen), there);
        assert!(on_the_drawing(&page), "{}", page.dump());
        assert_eq!(arrangement(&config) == before, answer == "Desfazer");
    }
}

/// A click that comes once the question is gone, where its button was, changes no monitor.
#[test]
fn a_click_after_the_question_went_changes_no_monitor() {
    for (after, answered) in [(300, false), (700, false), (300, true), (1000, true)] {
        let name = format!("monitores-clique-tarde-{after}-{answered}");
        let (mut koema_comp, mut painel, config, seen) =
            open_on_twins(&name, (1280, 800), false, |runtime_dir| {
                let secs = if answered { "60" } else { "8" };
                std::fs::write(runtime_dir.join("confirmation-secs"), secs).unwrap();
            });
        let before = arrangement(&config);
        koema_comp.go(&mut painel, &seen, "monitores");
        let page = koema_comp.asked_by_a_key(&mut painel, &seen);
        let at = koema_comp.middle_of(&seen, page.find("button", "Desfazer").unwrap());
        if answered {
            koema_comp.click_at(&mut painel, at);
        } else {
            let time = koema_comp.time();
            koema_comp.state.pointer_motion(at.into(), time);
        }
        let file = config.join("koema-comp.toml");
        koema_comp.run_until(&mut painel, &file, "gone back", |_| arrangement(&config) == before);
        koema_comp.wait(&mut painel, Duration::from_millis(after));
        koema_comp.click_at(&mut painel, at);
        koema_comp.wait(&mut painel, Duration::from_secs(1));
        let page = koema_comp.read(&mut painel, &seen);
        assert!(page.find("button", "Desfazer").is_none(), "{after} ms, {answered}: {}", page.dump());
        assert_eq!(arrangement(&config), before, "{after} ms, {answered}");
    }
}

/// Nor does a key held down on an answer: it answers, and that is all.
#[test]
fn a_key_held_down_on_an_answer_only_answers() {
    for (key, answer) in [(ENTER, "Desfazer"), (SPACE, "Desfazer"), (ENTER, "Manter")] {
        let name = format!("monitores-resposta-presa-{key}-{answer}");
        let (mut koema_comp, mut painel, config, seen) =
            open_on_twins(&name, (1280, 800), false, write_confirmation);
        koema_comp.go(&mut painel, &seen, "monitores");
        to_the_second_switch(&mut koema_comp, &mut painel, &seen);
        let before = arrangement(&config);
        koema_comp.type_key(&mut painel, SPACE);
        koema_comp.until(&mut painel, &seen, "the question", |page| {
            page.find("button", "Desfazer").is_some_and(|undo| undo.focused)
        });
        let changed = arrangement(&config);
        assert_ne!(changed, before);
        if answer == "Manter" {
            koema_comp.chord(&mut painel, &[SHIFT, TAB]);
        }
        let code = Keycode::new(key + 8);
        let time = koema_comp.time();
        koema_comp.state.key(code, KeyState::Pressed, time);
        koema_comp.wait(&mut painel, Duration::from_millis(1500));
        let time = koema_comp.time();
        koema_comp.state.key(code, KeyState::Released, time);
        koema_comp.wait(&mut painel, Duration::from_secs(1));
        let page = koema_comp.read(&mut painel, &seen);
        assert!(page.find("button", "Desfazer").is_none(), "{answer}: {}", page.dump());
        let expected = if answer == "Manter" { &changed } else { &before };
        assert_eq!(&arrangement(&config), expected, "{answer}");
    }
}

/// Who went down the page with the wheel, the question still up, stays there when its time runs out.
#[test]
fn the_time_run_out_does_not_move_a_page_scrolled_away_from_the_question() {
    let (mut koema_comp, mut painel, _, seen) =
        open_on_twins("monitores-pergunta-roda", (1280, 800), false, |runtime_dir| {
            std::fs::write(runtime_dir.join("confirmation-secs"), "10").unwrap();
        });
    koema_comp.go(&mut painel, &seen, "monitores");
    let page = koema_comp.asked_by_a_key(&mut painel, &seen);
    let up = page_title(&page, &seen);
    // not to its end, which comes up as the question goes
    koema_comp.scroll_by(&mut painel, 8);
    let page = koema_comp.read(&mut painel, &seen);
    assert!(page.find("button", "Desfazer").is_some(), "the question is gone already");
    let there = page_title(&page, &seen);
    assert_ne!(there, up, "the wheel did nothing");
    let gone = Duration::from_secs(10) + TIMEOUT;
    koema_comp.until_within(&mut painel, &seen, gone, "the time run out", |page| {
        page.find("button", "Desfazer").is_none()
    });
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    assert_eq!(page_title(&koema_comp.read(&mut painel, &seen), &seen), there);
}

/// Whoever comes back to the page with the question up starts on "Desfazer" too.
#[test]
fn coming_back_to_the_question_puts_the_keyboard_on_undo() {
    let (mut koema_comp, mut painel, _, seen) =
        open_on_twins("monitores-pergunta-de-volta", (1280, 800), false, write_confirmation);
    koema_comp.go(&mut painel, &seen, "monitores");
    koema_comp.asked_by_a_click(&mut painel, &seen);
    koema_comp.go(&mut painel, &seen, "cantos das janelas");
    koema_comp.go(&mut painel, &seen, "monitores");
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let page = koema_comp.read(&mut painel, &seen);
    assert!(page.find("button", "Desfazer").unwrap().focused, "{}", page.dump());
}

/// A key let go with another window in front, as Alt with Tab, is not taken for one still down.
#[test]
fn a_key_let_go_outside_the_window_does_not_keep_the_question_from_the_keyboard() {
    let (mut koema_comp, mut painel, _, seen) =
        open_on_twins("monitores-tecla-fora", (1280, 800), false, write_confirmation);
    koema_comp.go(&mut painel, &seen, "monitores");
    let alt = Keycode::new(ALT + 8);
    let time = koema_comp.time();
    koema_comp.state.key(alt, KeyState::Pressed, time);
    koema_comp.wait(&mut painel, Duration::from_millis(100));
    // the desktop beside the window
    koema_comp.click_at(&mut painel, (3.0, 400.0));
    assert!(!koema_comp.a_window_has_the_keyboard());
    let time = koema_comp.time();
    koema_comp.state.key(alt, KeyState::Released, time);
    koema_comp.wait(&mut painel, Duration::from_millis(300));
    let page = koema_comp.asked_by_a_click(&mut painel, &seen);
    assert!(page.find("button", "Desfazer").unwrap().focused, "{}", page.dump());
}

/// `node` is whole in the part of the page that is seen: what is asked of a node starts under the title
/// bar, and the window's height has it.
fn assert_in_view(page: &seen::Screen, seen: &Seen, node: &seen::Node) {
    let (top, bottom) = seen.top_and_bottom(node);
    let (start, end) = seen.top_and_bottom(page.all("window")[0]);
    let end = end - start - 47;
    assert!(top >= 0 && bottom <= end, "{:?}: {top} to {bottom} of {end}", node.name);
}

fn on_the_drawing(page: &seen::Screen) -> bool {
    (page.nodes().iter()).any(|node| node.focused && node.name.contains("escolha um com Espaço"))
}

/// Where the Monitores page's own title is, which nothing but a scroll moves; the other is the sidebar's.
fn page_title(page: &seen::Screen, seen: &Seen) -> (i32, i32, i32, i32) {
    let mut titles =
        page.nodes().iter().filter(|node| node.role == "label" && node.name == "Monitores");
    seen.extents(titles.next_back().unwrap())
}

impl KoemaComp {
    /// Where on the monitor the middle of `node` is.
    fn middle_of(&self, seen: &Seen, node: &seen::Node) -> (f64, f64) {
        let (x, y, width, height) = seen.extents(node);
        self.on_screen((48 + x + width / 2, 47 + y + height / 2))
    }

    /// The question the switch of the second of [`open_on_twins`]' monitors brings, turned with the keyboard
    /// on the Monitores page, once the page is still.
    fn asked_by_a_key(&mut self, painel: &mut Painel, seen: &Seen) -> seen::Screen {
        to_the_second_switch(self, painel, seen);
        self.type_key(painel, SPACE);
        self.until(painel, seen, "the question", |page| page.find("button", "Desfazer").is_some());
        self.wait(painel, Duration::from_secs(1));
        self.read(painel, seen)
    }

    /// The Monitores page, in front, scrolled with the wheel to the second of [`open_on_twins`]' monitors, its switch
    /// clicked, and the question that brings once the page is still.
    fn asked_by_a_click(&mut self, painel: &mut Painel, seen: &Seen) -> seen::Screen {
        self.scroll_by(painel, 30);
        let page = self.read(painel, seen);
        let at = self.middle_of(seen, page.inside("grid cell", "Virtual-2").all("switch")[0]);
        self.click_at(painel, at);
        self.until(painel, seen, "the question", |page| page.find("button", "Desfazer").is_some());
        self.wait(painel, Duration::from_secs(1));
        self.read(painel, seen)
    }
}

/// A key held down repeats: on the control that made the change, as ever, and never on the question it
/// brought, which has the keyboard once the key is let go.
#[test]
fn a_key_held_down_does_not_answer_the_question_it_brought() {
    for in_a_list in [true, false] {
        let name = format!("monitores-tecla-presa-{in_a_list}");
        let (mut koema_comp, mut painel, config, seen) =
            open_on_twins(&name, (1280, 800), false, write_confirmation);
        offer_two_resolutions(&mut koema_comp);
        let before = arrangement(&config);
        koema_comp.go(&mut painel, &seen, "monitores");
        if in_a_list {
            koema_comp.tab_to_where(&mut painel, &seen, "the second monitor's resolutions", |page| {
                has_the_keyboard(&page.inside("grid cell", "Virtual-2"), 0)
            });
            koema_comp.type_key(&mut painel, SPACE);
            koema_comp.until(&mut painel, &seen, "the resolutions", |page| {
                page.inside("grid cell", "Virtual-2").says("1024 × 768")
            });
            koema_comp.type_key(&mut painel, DOWN);
        } else {
            to_the_second_switch(&mut koema_comp, &mut painel, &seen);
        }
        let on_undo = |page: &seen::Screen| page.find("button", "Desfazer").is_some_and(|undo| undo.focused);
        let code = Keycode::new(ENTER + 8);
        let time = koema_comp.time();
        koema_comp.state.key(code, KeyState::Pressed, time);
        for _ in 0..8 {
            koema_comp.wait(&mut painel, Duration::from_millis(250));
            let page = koema_comp.read(&mut painel, &seen);
            assert!(!on_undo(&page), "{}", page.dump());
        }
        let time = koema_comp.time();
        koema_comp.state.key(code, KeyState::Released, time);
        if in_a_list {
            // the repeats open the list again, which keeps the keyboard; what was chosen stays, asked about
            koema_comp.wait(&mut painel, Duration::from_secs(1));
            let page = koema_comp.read(&mut painel, &seen);
            assert!(page.find("button", "Desfazer").is_some(), "{}", page.dump());
            assert_ne!(arrangement(&config), before);
        } else {
            koema_comp.until(&mut painel, &seen, "the keyboard on the question", on_undo);
        }
    }
}

/// The question is whole in a window that is short, with large text, too.
#[test]
fn the_question_is_in_view_in_a_short_window_with_large_text() {
    for (width, height) in [(1280, 420), (700, 420)] {
        let name = format!("monitores-pergunta-{width}");
        let (mut koema_comp, mut painel, _, seen) =
            open_on_twins(&name, (width, height), false, |runtime_dir| {
                write_confirmation(runtime_dir);
                let text = "[accessibility]\ntext_scale = 1.5\n";
                std::fs::write(runtime_dir.join("config/koema/appearance.toml"), text).unwrap();
            });
        koema_comp.go(&mut painel, &seen, "monitores");
        to_the_second_switch(&mut koema_comp, &mut painel, &seen);
        koema_comp.type_key(&mut painel, SPACE);
        koema_comp.until(&mut painel, &seen, "the question", |page| page.find("button", "Desfazer").is_some());
        koema_comp.wait(&mut painel, Duration::from_secs(1));
        let page = koema_comp.read(&mut painel, &seen);
        let question = page.nodes().iter().find(|node| node.name.starts_with("Manter esta")).unwrap();
        for node in [question, page.find("button", "Manter").unwrap(), page.find("button", "Desfazer").unwrap()] {
            assert_in_view(&page, &seen, node);
        }
    }
}

/// The keyboard to the switch of the second of [`open_on_twins`]' monitors, far down the page.
fn to_the_second_switch(koema_comp: &mut KoemaComp, painel: &mut Painel, seen: &Seen) {
    koema_comp.tab_to_where(painel, seen, "the second monitor's switch", |page| {
        page.inside("grid cell", "Virtual-2").all("switch").iter().any(|on| on.focused)
    });
}

/// Every monitor with a second resolution to choose, 1024 x 768.
fn offer_two_resolutions(koema_comp: &mut KoemaComp) {
    let modes = [(1280, 800), (1024, 768)].map(|size| Mode { size: size.into(), refresh: 60_000 });
    let connected = (koema_comp.outputs.iter())
        .map(|output| koema_comp::arrangement::Connected {
            name: output.name(),
            properties: output.physical_properties(),
            modes: modes.to_vec(),
            preferred: 0,
        })
        .collect();
    koema_comp.state.set_connected(connected);
}

/// A second "Desfazer" before the card hides has nothing to undo: the way back is said once, and
/// not before the disk answers the first.
#[test]
fn a_second_undo_says_nothing_before_the_disk_answers() {
    let (mut koema_comp, mut painel, config, seen) =
        open_on_twins("monitores-desfazer-duas-vezes", (1280, 800), false, |_| {});
    koema_comp.go(&mut painel, &seen, "monitores");
    koema_comp.until(&mut painel, &seen, "the drawing with the keyboard", |screen| {
        (screen.nodes().iter()).any(|node| node.focused && node.name.contains("escolha um com Espaço"))
    });
    let file = config.join("koema-comp.toml");
    let moved = seen.hear();
    koema_comp.type_key(&mut painel, DOWN);
    let asked = |screen: &seen::Screen| screen.find("button", "Desfazer").is_some();
    let screen = koema_comp.until(&mut painel, &seen, "the question", asked);
    // where the monitor went is said once the disk has it
    koema_comp.run_until(&mut painel, &file, "the move said", |_| {
        moved.all().iter().any(|said| said.contains("agora abaixo"))
    });
    koema_comp.wait(&mut painel, Duration::from_millis(700));
    let heard = seen.hear();
    let held = hold_saves(&file);
    // two clicks of the pointer that reach the Painel together, before it hides the card
    let (x, y, width, height) = seen.extents(screen.find("button", "Desfazer").unwrap());
    let button = koema_comp.on_screen((48 + x + width / 2, 47 + y + height / 2));
    let time = koema_comp.time();
    koema_comp.state.pointer_motion(button.into(), time);
    koema_comp.wait(&mut painel, Duration::from_millis(200));
    for _ in 0..2 {
        for state in [ButtonState::Pressed, ButtonState::Released] {
            let time = koema_comp.time();
            koema_comp.state.pointer_button(BTN_LEFT, state, time);
        }
    }
    koema_comp.wait(&mut painel, Duration::from_secs(2));
    assert_eq!(heard.all(), Vec::<String>::new(), "nothing before the disk answers");
    let_saves_go(&held);
    let deadline = Instant::now() + TIMEOUT;
    while heard.all().is_empty() {
        assert!(Instant::now() < deadline, "the way back was never said");
        koema_comp.wait(&mut painel, Duration::from_millis(100));
    }
    koema_comp.wait(&mut painel, Duration::from_millis(700));
    assert_eq!(heard.all(), ["A configuração anterior voltou."]);
}

/// On a disk that takes its time the question waits for it, and is still said before where the
/// monitor went, though the key was let go long before.
#[test]
fn the_question_waits_for_the_disk_and_is_said_before_where_the_monitor_went() {
    let (mut koema_comp, mut painel, config, seen) =
        open_on_twins("monitores-pergunta-espera", (1280, 800), false, |_| {});
    koema_comp.go(&mut painel, &seen, "monitores");
    koema_comp.until(&mut painel, &seen, "the drawing with the keyboard", |screen| {
        (screen.nodes().iter()).any(|node| node.focused && node.name.contains("escolha um com Espaço"))
    });
    let heard = seen.hear();
    let held = hold_saves(&config.join("koema-comp.toml"));
    koema_comp.type_key(&mut painel, DOWN);
    koema_comp.wait(&mut painel, Duration::from_secs(2));
    assert_eq!(heard.all(), Vec::<String>::new(), "nothing before the disk answers");
    let_saves_go(&held);
    let deadline = Instant::now() + TIMEOUT;
    while heard.all().len() < 2 {
        assert!(Instant::now() < deadline, "heard {:?}", heard.all());
        koema_comp.wait(&mut painel, Duration::from_millis(100));
    }
    koema_comp.wait(&mut painel, Duration::from_millis(700));
    let said = heard.all();
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said[0].starts_with("Manter esta configuração?"), "{said:?}");
    assert!(said[1].contains("agora abaixo de"), "{said:?}");
}

/// The countdown goes on with another page in front: the screen changes back under the person,
/// who hears it.
#[test]
fn the_screen_reader_hears_the_way_back_from_another_page() {
    let (mut koema_comp, mut painel, _config, seen) =
        open_on_twins("monitores-volta-de-outra-pagina", (1280, 800), false, |runtime_dir| {
            std::fs::write(runtime_dir.join("confirmation-secs"), "15").unwrap();
        });
    koema_comp.go(&mut painel, &seen, "monitores");
    koema_comp.until(&mut painel, &seen, "the drawing with the keyboard", |screen| {
        (screen.nodes().iter()).any(|node| node.focused && node.name.contains("escolha um com Espaço"))
    });
    let heard = seen.hear();
    koema_comp.type_key(&mut painel, DOWN);
    let asked = |screen: &seen::Screen| screen.find("button", "Desfazer").is_some();
    koema_comp.until(&mut painel, &seen, "the question", asked);
    koema_comp.go(&mut painel, &seen, "cantos das janelas");
    koema_comp.until(&mut painel, &seen, "another page", |screen| !asked(screen));
    let back = || heard.all().iter().any(|said| said == "A configuração anterior voltou.");
    assert!(!back(), "the page was left in time");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !back() {
        assert!(Instant::now() < deadline, "heard {:?}", heard.all());
        koema_comp.wait(&mut painel, Duration::from_millis(200));
    }
}

/// The arrows say, once per hold that leaves a monitor somewhere else, where it went: beside the
/// monitor it touches, in the three languages. A press that moves nothing says nothing.
#[test]
fn the_screen_reader_hears_where_the_arrows_took_a_monitor() {
    let locale = english_locale();
    let one = "Red Hat, Inc. QEMU Monitor (Virtual-1)";
    let two = "Red Hat, Inc. QEMU Monitor (Virtual-2)";
    let languages = [
        (
            "pt",
            "monitores",
            "escolha um com Espaço",
            ["abaixo de", "à esquerda de", "acima de", "à direita de"],
            "agora",
        ),
        (
            "en",
            "monitors",
            "pick one with Space",
            ["below", "to the left of", "above", "to the right of"],
            "now",
        ),
        (
            "es",
            "pantallas",
            "elige una con Espacio",
            ["debajo de", "a la izquierda de", "encima de", "a la derecha de"],
            "ahora",
        ),
    ];
    for (language, page, drawing, [below, left, above, right], now) in languages {
        let name = format!("monitores-setas-{language}");
        let (mut koema_comp, mut painel, _config, seen) =
            open_on_twins(&name, (1280, 800), false, |runtime_dir| {
                if language != "pt" {
                    std::fs::write(runtime_dir.join("english-locale"), locale.display().to_string()).unwrap();
                    std::fs::write(runtime_dir.join("locale-language"), language).unwrap();
                }
            });
        // `go` waits for the search box by its Portuguese name
        koema_comp.chord(&mut painel, &[CTRL, F]);
        koema_comp.until(&mut painel, &seen, "the search with the keyboard", |screen| {
            screen.all("search box").iter().any(|node| node.focused)
        });
        koema_comp.type_text(&mut painel, page);
        koema_comp.type_key(&mut painel, ENTER);
        koema_comp.until(&mut painel, &seen, "the drawing with the keyboard", |screen| {
            screen
                .nodes()
                .iter()
                .any(|node| node.focused && node.name.contains(drawing))
        });
        let heard = seen.hear();
        // the first arrow starts the countdown, whose question is said as it appears, before the
        // move, which waits for the key to be let go
        let question = match language {
            "en" => "Keep this configuration? With no answer, the previous one returns in 60 s.",
            "es" => "¿Mantener esta configuración? Sin respuesta, se restaura la anterior en 60 s.",
            _ => "Manter esta configuração? Sem resposta, a anterior volta em 60 s.",
        };
        let mut expected: Vec<String> = vec![question.to_owned()];
        // the seconds in it are those left when the disk answers: one less on a slow one
        let (before, after) = question.split_once("60").unwrap();
        let said_so_far = || -> Vec<String> {
            (heard.all().into_iter())
                .map(|said| {
                    let seconds = said.strip_prefix(before).and_then(|rest| rest.strip_suffix(after));
                    match seconds.and_then(|seconds| seconds.parse::<u32>().ok()) {
                        Some(50..=60) => question.to_owned(),
                        _ => said,
                    }
                })
                .collect()
        };
        let phrase = |monitor: &str, side: &str, other: &str| format!("{monitor}: {now} {side} {other}");
        let mut press = |koema_comp: &mut KoemaComp, painel: &mut Painel, key: u32, said: Option<String>| {
            koema_comp.type_key(painel, key);
            if let Some(said) = said {
                expected.push(said);
            }
            let deadline = Instant::now() + TIMEOUT;
            while heard.all().len() < expected.len() {
                assert!(
                    Instant::now() < deadline,
                    "{language}: {expected:?}, heard {:?}",
                    heard.all()
                );
                koema_comp.wait(painel, Duration::from_millis(100));
            }
            koema_comp.wait(painel, Duration::from_millis(700));
            assert_eq!(said_so_far(), expected, "{language}");
        };
        // an arrow puts the monitor on that side of the other; there already, nothing is said
        for (key, side) in [(DOWN, below), (UP, above), (RIGHT, right), (LEFT, left)] {
            press(&mut koema_comp, &mut painel, key, Some(phrase(one, side, two)));
            press(&mut koema_comp, &mut painel, key, None);
        }
        // another monitor chosen is in the description of the drawing, which the reader says by itself as
        // it changes: announced too, it would be heard twice
        let chosen = |koema_comp: &mut KoemaComp, painel: &mut Painel| {
            let page = koema_comp.read(painel, &seen);
            let drawing = page.nodes().iter().find(|node| node.focused).expect("the drawing");
            seen.description(drawing)
        };
        assert_eq!(chosen(&mut koema_comp, &mut painel), one);
        press(&mut koema_comp, &mut painel, SPACE, None);
        assert_eq!(chosen(&mut koema_comp, &mut painel), two);
        press(&mut koema_comp, &mut painel, UP, Some(phrase(two, above, one)));
        press(&mut koema_comp, &mut painel, RIGHT, Some(phrase(two, right, one)));

        // held, the key asks again and again: nothing is said until it is let go, and then once
        press(&mut koema_comp, &mut painel, SPACE, None);
        assert_eq!(chosen(&mut koema_comp, &mut painel), one);
        let code = Keycode::new(RIGHT + 8);
        let time = koema_comp.time();
        koema_comp.state.key(code, KeyState::Pressed, time);
        koema_comp.wait(&mut painel, Duration::from_secs(2));
        assert_eq!(said_so_far(), expected, "{language}: nothing while the key is down");
        let time = koema_comp.time();
        koema_comp.state.key(code, KeyState::Released, time);
        expected.push(phrase(one, right, two));
        let deadline = Instant::now() + TIMEOUT;
        while heard.all().len() < expected.len() {
            assert!(
                Instant::now() < deadline,
                "{language}: held, heard {:?}",
                heard.all()
            );
            koema_comp.wait(&mut painel, Duration::from_millis(100));
        }
        koema_comp.wait(&mut painel, Duration::from_millis(700));
        assert_eq!(said_so_far(), expected, "{language}: held");

        // the keyboard leaves the drawing with the arrow down: that move is not told later
        let code = Keycode::new(UP + 8);
        let time = koema_comp.time();
        koema_comp.state.key(code, KeyState::Pressed, time);
        koema_comp.wait(&mut painel, Duration::from_millis(300));
        koema_comp.type_key(&mut painel, TAB);
        let time = koema_comp.time();
        koema_comp.state.key(code, KeyState::Released, time);
        koema_comp.chord(&mut painel, &[SHIFT, TAB]);
        koema_comp.until(&mut painel, &seen, "the drawing with the keyboard again", |screen| {
            screen
                .nodes()
                .iter()
                .any(|node| node.focused && node.name.contains(drawing))
        });
        koema_comp.type_key(&mut painel, UP);
        koema_comp.wait(&mut painel, Duration::from_millis(700));
        assert_eq!(said_so_far(), expected, "{language}: after leaving with the arrow down");
    }
}

/// Not compared: the drawing with two monitors of one make and model, `monitores-<arrangement>-<look>`
/// and `-arrastando` with the second dragged under the first, on a monitor of 1280 x 800, and
/// `-estreito` on one 700 wide; then `monitores-en` and `-es`, in English and Spanish. Run with the folder for the PNGs in `KOEMA_PICTURES`; each
/// window's place is printed.
#[test]
#[ignore]
fn pictures_of_two_monitors_of_one_model() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    for (kind, size) in [("largo", (1280, 800)), ("estreito", (700, 800))] {
        for (arrangement, above) in [("lado", false), ("acima", true)] {
            let name = format!("monitores-{kind}-{arrangement}");
            let (mut koema_comp, mut painel, config, seen) = open_on_twins(&name, size, above, |_| {});
            for (look, accessibility, shell) in &LOOKS[..3] {
                std::fs::write(config.join("appearance.toml"), accessibility).unwrap();
                std::fs::write(config.join("shell.toml"), shell).unwrap();
                koema_comp.wait(&mut painel, Duration::from_secs(2));
                koema_comp.go(&mut painel, &seen, "monitores");
                koema_comp.scroll_the_page(&mut painel, -10);
                shoot(
                    &mut koema_comp,
                    &mut painel,
                    &mut camera,
                    &format!("{name}-{look}"),
                );
                if kind == "largo" && !above {
                    let page = koema_comp.read(&mut painel, &seen);
                    let node = (page.nodes().iter())
                        .find(|node| node.name == DRAWING)
                        .unwrap_or_else(|| panic!("{}", page.dump()));
                    let role = node.role.clone();
                    let from = koema_comp.spot(&seen, &page, &role, DRAWING, (0.75, 0.5));
                    koema_comp.drag_to(&mut painel, from, (from.0 - 300.0, from.1 + 220.0));
                    let dragging = format!("{name}-{look}-arrastando");
                    shoot(&mut koema_comp, &mut painel, &mut camera, &dragging);
                    // back to where it was, so that nothing changes
                    let time = koema_comp.time();
                    koema_comp.state.pointer_motion(from.into(), time);
                    let time = koema_comp.time();
                    (koema_comp.state).pointer_button(BTN_LEFT, ButtonState::Released, time);
                }
            }
        }
    }
    let locale = english_locale();
    for (language, page) in [("en", "monitors"), ("es", "pantallas")] {
        let name = format!("monitores-{language}");
        let (mut koema_comp, mut painel, _, _seen) = open_on_twins(&name, (1280, 800), true, |runtime_dir| {
            std::fs::write(runtime_dir.join("english-locale"), locale.display().to_string()).unwrap();
            std::fs::write(runtime_dir.join("locale-language"), language).unwrap();
        });
        koema_comp.chord(&mut painel, &[CTRL, F]);
        koema_comp.type_text(&mut painel, page);
        koema_comp.wait(&mut painel, Duration::from_secs(2));
        koema_comp.type_key(&mut painel, ENTER);
        koema_comp.scroll_the_page(&mut painel, -10);
        shoot(&mut koema_comp, &mut painel, &mut camera, &name);
    }
}

/// A Koema Comp that takes too long to answer what the Painel asks at a file's change: the Mouse e
/// touchpad page, then the Atalhos page, asks again by itself and shows the window mode again,
/// not what it shows outside Koema Comp, as the Monitores page does.
#[test]
fn the_mouse_and_atalhos_pages_ask_again_a_koema_comp_that_did_not_answer() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("perguntar-de-novo", |_| {});
    let file = config.join("koema-comp.toml");
    let window_mode =
        "No modo janela o mouse e o touchpad são os da outra sessão: estas opções valem na sessão real.";
    let outside = "Fora do Koema Comp não dá para saber se há touchpad: abra o Painel na sessão do KoemaOS.";
    koema_comp.search(&mut painel, &seen, "mouse e touchpad");
    koema_comp.until(&mut painel, &seen, "the window mode's why", |page| {
        page.says(window_mode)
    });
    koema_comp.unanswered(&mut painel, &file, "[mouse]\nspeed = 0.5\n");
    koema_comp.until(&mut painel, &seen, "the window mode's why again", |page| {
        page.says(window_mode) && !page.says(outside)
    });

    koema_comp.go(&mut painel, &seen, "atalhos");
    // "Mod+Up" outside Koema Comp
    let alt = |page: &seen::Screen| page.find("button", "Alt+Up").is_some();
    koema_comp.until(&mut painel, &seen, "the window mode's Alt", alt);
    koema_comp.unanswered(&mut painel, &file, "[mouse]\nspeed = 0.25\n");
    koema_comp.until(&mut painel, &seen, "the window mode's Alt again", alt);
    assert_eq!(painel.ended, None);
}

impl KoemaComp {
    /// Saves `text` to `file` and leaves the Painel's questions at the change unanswered for
    /// longer than it waits.
    fn unanswered(&mut self, painel: &mut Painel, file: &Path, text: &str) {
        save(file, text);
        thread::sleep(Duration::from_secs(2));
        assert!(painel.given_up() > 0, "the Painel gave up on no question");
    }
}

/// Painel de Configurações fora do Koema Comp: with no canal de consultas the
/// Painel opens on the Barra de Tarefas page with the defaults, says on the pages that need
/// Koema Comp that it is outside it, and still writes what is chosen.
#[test]
fn outside_koema_comp_the_pages_say_so_and_a_choice_is_still_written() {
    let seen = Seen::start("fora");
    let (mut koema_comp, mut painel, config, _) = open_where("fora", false, Some(&seen), |_| {});
    // the window is there before the accessibility tree has its rows
    let page = koema_comp.until(&mut painel, &seen, "the Barra de Tarefas page", |page| {
        page.find("list item", "Barra de Tarefas")
            .is_some_and(|item| item.chosen)
    });
    assert!(page.says("24 horas, com a data"), "{}", page.dump());
    assert_eq!(std::fs::read_dir(&config).unwrap().count(), 0, "no file yet");

    koema_comp.go(&mut painel, &seen, "mouse");
    let why = "Fora do Koema Comp não dá para saber se há touchpad: abra o Painel na sessão do KoemaOS.";
    let page = koema_comp.until(&mut painel, &seen, "the touchpad's why", |page| page.says(why));
    let told = page.all("label").iter().filter(|l| l.name == why).count();
    assert_eq!(told, 6, "each card of the touchpad:\n{}", page.dump());
    assert!(!page.find("switch", "Toque para clicar").unwrap().sensitive);
    let mouse = page.find("switch", "Rolagem natural do mouse").unwrap();
    assert!(mouse.sensitive, "the mouse's are not dimmed");

    koema_comp.go(&mut painel, &seen, "atalhos");
    let page = koema_comp.until(&mut painel, &seen, "the shortcuts", |page| {
        page.find("button", "Mod+Up").is_some()
    });
    koema_comp.shows(&mut painel, &seen, "Maximizar a janela", "Mod+Up", None);
    let top = "Fora do Koema Comp: as combinações aparecem como o arquivo as guarda, com Mod";
    assert!(
        page.all("label").iter().any(|l| l.name.starts_with(top)),
        "{}",
        page.dump()
    );

    koema_comp.go(&mut painel, &seen, "qualidade dos efeitos");
    let level = "Fora do Koema Comp não dá para saber qual nível o automático escolheu.";
    koema_comp.until(&mut painel, &seen, "the quality's level not known", |page| {
        page.names("label").iter().any(|label| label.ends_with(level))
    });

    koema_comp.go(&mut painel, &seen, "monitores");
    let only = "Fora do Koema Comp o Painel de Configurações não sabe quais monitores há: \
                esta página só vale dentro dele.";
    let page = koema_comp.until(&mut painel, &seen, "the notice", |page| page.says(only));
    assert!(
        page.all("switch").is_empty() && page.all("combo box").is_empty(),
        "no card of a monitor:\n{}",
        page.dump()
    );

    koema_comp.go(&mut painel, &seen, "temas");
    let page = koema_comp.until(&mut painel, &seen, "Koema Claro", |page| {
        page.find("toggle button", "Koema Claro").is_some()
    });
    seen.click(page.find("toggle button", "Koema Claro").unwrap());
    koema_comp.until(&mut painel, &seen, "Koema Claro chosen", |page| {
        page.find("toggle button", "Koema Claro")
            .is_some_and(|claro| claro.chosen)
    });
    saved!(koema_comp, &mut painel, &config.join("shell.toml"), |text| {
        text.contains("theme = \"Koema Claro\"")
    });
    assert_eq!(painel.ended, None);
}

/// The arrows go from one choice of a group to the next and stop at its ends, choosing nothing.
#[test]
fn the_arrows_move_between_the_choices_of_a_group() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("setas", |_| {});
    koema_comp.go(&mut painel, &seen, "animacao de minimizar");
    let focused = |page: &seen::Screen, name: &str| {
        page.find("toggle button", name)
            .is_some_and(|choice| choice.focused)
    };
    koema_comp.until(&mut painel, &seen, "the keyboard on Encolher", |page| {
        focused(page, "Encolher")
    });
    for (key, choice) in [
        (RIGHT, "Gênio"),
        (RIGHT, "Gênio"),
        (LEFT, "Encolher"),
        (LEFT, "Encolher"),
    ] {
        koema_comp.type_key(&mut painel, key);
        koema_comp.until(&mut painel, &seen, choice, |page| focused(page, choice));
    }
    assert_eq!(std::fs::read_dir(&config).unwrap().count(), 0, "nothing chosen");
}

/// The search: an option found on a long page that was never shown is
/// brought into view, where its highlight is seen, not left below the window's end.
#[test]
fn an_option_found_far_down_a_page_never_shown_is_brought_into_view() {
    let (mut koema_comp, mut painel, _, seen) = open_seen("a-vista", |_| {});
    koema_comp.go(&mut painel, &seen, "maximizar");
    let recorder = |page: &seen::Screen| {
        let card = page.holding("group", "Maximizar a janela");
        // the recorder is the first of the line's buttons but Voltar ao padrão, which is beside the
        // name, before it
        (card.all("button").into_iter())
            .find(|button| !button.name.starts_with("Voltar ao padrão"))
            .cloned()
    };
    let page = koema_comp.until(&mut painel, &seen, "the card of the option", |page| {
        recorder(page).is_some_and(|recorder| recorder.focused)
    });
    koema_comp.wait(&mut painel, Duration::from_millis(500));
    let (top, bottom) = seen.top_and_bottom(&recorder(&page).unwrap());
    let (_, end) = seen.top_and_bottom(page.all("window")[0]);
    assert!(
        0 <= top && bottom <= end,
        "from {top} to {bottom} in a window of {end}"
    );
}

impl KoemaComp {
    /// Presses Tab until the keyboard is on the `role` named `name`, which comes after it.
    fn tab_to(&mut self, painel: &mut Painel, seen: &Seen, role: &str, name: &str) {
        self.tab_until(painel, seen, &[TAB], role, name);
    }

    /// [`KoemaComp::tab_to`] something before, with Shift+Tab.
    fn back_to(&mut self, painel: &mut Painel, seen: &Seen, role: &str, name: &str) {
        self.tab_until(painel, seen, &[SHIFT, TAB], role, name);
    }

    fn tab_until(&mut self, painel: &mut Painel, seen: &Seen, chord: &[u32], role: &str, name: &str) {
        let what = format!("{role} {name:?}");
        self.tab_until_where(painel, seen, chord, &what, |page| {
            page.find(role, name).is_some_and(|node| node.focused)
        });
    }
    /// Presses Tab until `reached` says the keyboard is where it should be.
    fn tab_to_where(&mut self, painel: &mut Painel, seen: &Seen, what: &str, reached: impl Fn(&seen::Screen) -> bool) {
        self.tab_until_where(painel, seen, &[TAB], what, reached);
    }
    fn tab_until_where(
        &mut self,
        painel: &mut Painel,
        seen: &Seen,
        chord: &[u32],
        what: &str,
        reached: impl Fn(&seen::Screen) -> bool,
    ) {
        // where the keyboard is: the place in the tree and the name of what has it
        let on = |page: &seen::Screen| -> Vec<(usize, String)> {
            let nodes = page.nodes().iter().enumerate();
            nodes
                .filter(|(_, node)| node.focused)
                .map(|(i, node)| (i, node.name.clone()))
                .collect()
        };
        let mut page = self.read(painel, seen);
        for _ in 0..40 {
            if reached(&page) {
                return;
            }
            // the next key only once this one moved the keyboard, or one more would go past
            let before = on(&page);
            self.chord(painel, chord);
            page = self.until(painel, seen, "the keyboard moved by the key", |page| {
                on(page) != before
            });
        }
        panic!("the keys never reached {what}:\n{}", seen.screen().dump());
    }
}

/// The Ilha page's preview, as the Widgets it draws in order, each once.
fn preview(page: &seen::Screen) -> Vec<&'static str> {
    // the samples are shown nowhere else on the page
    let mut drawn: Vec<&'static str> = (page.nodes().iter())
        .filter_map(|node| match (node.role.as_str(), node.name.as_str()) {
            ("toggle button", name) if name.starts_with("Área de Trabalho") => Some("workspaces"),
            ("label", name) if name.contains(':') && name.contains('\n') => Some("clock"),
            ("label", name) if name.starts_with("Relatório") => Some("title"),
            ("label", name) if name.starts_with("Águas de Março") => Some("media"),
            ("button", "Volume") => Some("volume"),
            ("button", "br") => Some("keyboard"),
            _ => None,
        })
        .collect();
    drawn.dedup();
    drawn
}

const ILHA: &str = "# my Ilha\n[[bar]]\n# the desk\nname = \"desk\"\nleft = [\"workspaces\", \"clock\"] # first\nright = [\"volume\"]\n";

/// The bars of the `island.toml` in `config`, by the names in their Zonas.
fn zonas(config: &Path) -> Vec<[Vec<String>; 3]> {
    let island = koema_config::load(config, &koema_config::island::Island::default());
    assert_eq!(island.errors, vec![]);
    (island.config.bars.into_iter())
        .map(|bar| [bar.left, bar.center, bar.right])
        .collect()
}

fn strings(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| name.to_string()).collect()
}

/// The Painel of `config` wrote no error to its log: nothing refused, no GTK complaint.
fn log_clean(config: &Path) {
    let log = std::fs::read_to_string(config.join("../../painel.log")).unwrap();
    let wrong = ["panicked", "CRITICAL", "não foi gravad"];
    assert!(!wrong.iter().any(|w| log.contains(w)), "the Painel's log:\n{log}");
}

/// What the Galeria says of `name`'s switch, `None` when the page has no such switch.
fn switched(page: &seen::Screen, name: &str) -> Option<bool> {
    page.find("switch", name).map(|switch| switch.chosen)
}

/// The Ilha page's Galeria: inside Koema Comp, one switch for each type of Widget, on for what the
/// bar cites; from the keyboard alone a switch puts a Widget in the bar and takes it out, keeping
/// the file's comments and the keyboard on the switch, and the preview follows.
#[test]
fn the_galeria_switches_a_widget_on_and_off_from_the_keyboard_and_the_preview_follows() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("ilha-galeria", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), ILHA).unwrap();
    });
    let file = config.join("island.toml");
    let comments_kept = |text: &str| {
        assert!(
            text.starts_with("# my Ilha\n[[bar]]\n# the desk\nname = \"desk\"\n"),
            "{text}"
        );
        assert!(text.contains("] # first\n"), "{text}");
    };
    koema_comp.go(&mut painel, &seen, "ilha");
    let page = koema_comp.until(&mut painel, &seen, "the Galeria", |page| {
        page.find("switch", "Mídia").is_some() && preview(page) == ["workspaces", "clock", "volume"]
    });
    assert!(page.find("list item", "Ilha").unwrap().chosen);
    // a switch for each type of Widget, on for the three the bar cites
    assert_eq!(
        widget_switches(&page).len(),
        koema_config::island::Widget::TYPES.len(),
        "{}",
        page.dump()
    );
    for (name, on) in [
        ("Áreas de Trabalho", true),
        ("Relógio", true),
        ("Volume", true),
        ("Mídia", false),
        ("Título da janela ativa", false),
        ("Calendário", false),
        // off unless the bar cites them: the factory Ilha is not changed by them
        ("Bateria", false),
        ("Brilho", false),
    ] {
        assert_eq!(switched(&page, name), Some(on), "{name}");
    }
    // one line on what each does, and the ones that come and go say so
    assert!(page.says("O volume da saída de som; um clique abre o Painel do volume."));
    assert!(page.says("A carga da bateria; o clique mostra o tempo que falta e o plano de energia."));
    assert!(page.says("O brilho da tela, que a roda do mouse muda; o clique abre a luz noturna."));
    assert!(page.says("Aparece quando há o que mostrar"), "{}", page.dump());

    // on: at the end of the Zona it usually goes to
    koema_comp.tab_to(&mut painel, &seen, "switch", "Mídia");
    let text = koema_comp.press(&mut painel, &[], &[SPACE], &file);
    comments_kept(&text);
    assert_eq!(
        zonas(&config),
        [[
            strings(&["workspaces", "clock"]),
            strings(&["media"]),
            strings(&["volume"])
        ]]
    );
    let page = koema_comp.until(&mut painel, &seen, "the media on", |page| {
        preview(page) == ["workspaces", "clock", "media", "volume"] && switched(page, "Mídia") == Some(true)
    });
    assert!(page.find("switch", "Mídia").unwrap().focused, "{}", page.dump());
    assert!(page.find("list item", "Mídia: Centro, posição 1 de 1").is_some());

    // off: the file as it was
    let text = koema_comp.press(&mut painel, &[], &[SPACE], &file);
    assert_eq!(text, ILHA);
    let page = koema_comp.until(&mut painel, &seen, "the media off", |page| {
        preview(page) == ["workspaces", "clock", "volume"] && switched(page, "Mídia") == Some(false)
    });
    assert!(page.find("switch", "Mídia").unwrap().focused);

    // the last Widgets of the bar off, one after the other: the file stays one the shell loads
    for name in ["Volume", "Relógio", "Áreas de Trabalho"] {
        match name {
            "Áreas de Trabalho" => koema_comp.back_to(&mut painel, &seen, "switch", name),
            _ => koema_comp.tab_to(&mut painel, &seen, "switch", name),
        }
        koema_comp.press(&mut painel, &[], &[SPACE], &file);
        koema_comp.until(&mut painel, &seen, name, |page| {
            switched(page, name) == Some(false)
        });
        let loaded = koema_config::load(&config, &koema_config::island::Island::default());
        assert_eq!(
            loaded.errors,
            vec![],
            "{}",
            std::fs::read_to_string(&file).unwrap()
        );
    }
    assert_eq!(zonas(&config), [[Vec::<String>::new(), Vec::new(), Vec::new()]]);
    let page = koema_comp.until(&mut painel, &seen, "an Ilha with nothing", |page| {
        preview(page).is_empty() && page.find("switch", "Volume").is_some()
    });
    // and a Widget on again in the empty bar
    assert_eq!(switched(&page, "Volume"), Some(false));
    koema_comp.tab_to(&mut painel, &seen, "switch", "Volume");
    koema_comp.press(&mut painel, &[], &[SPACE], &file);
    assert_eq!(zonas(&config), [[vec![], vec![], strings(&["volume"])]]);
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// The Ilha page's preview, from the keyboard alone: a Widget moves with Alt and the arrows inside
/// its Zona and across to the next, keeping the keyboard, and what it says is where it is now;
/// Delete takes it out; what has nowhere to go stays.
#[test]
fn a_widget_of_the_preview_moves_across_zonas_with_alt_and_the_arrows_and_says_where_it_is() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("ilha-teclas", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), ILHA).unwrap();
    });
    let file = config.join("island.toml");
    let comments_kept = |text: &str| {
        assert!(
            text.starts_with("# my Ilha\n[[bar]]\n# the desk\nname = \"desk\"\n"),
            "{text}"
        );
        assert!(text.contains("] # first\n"), "{text}");
    };
    koema_comp.go(&mut painel, &seen, "ilha");
    let page = koema_comp.until(&mut painel, &seen, "the preview", |page| {
        preview(page) == ["workspaces", "clock", "volume"]
    });
    // the Zonas of the preview are lists, with the Widgets in them in order
    for (zone, inside) in [
        (
            "Esquerda",
            vec![
                "Áreas de Trabalho: Esquerda, posição 1 de 2",
                "Relógio: Esquerda, posição 2 de 2",
            ],
        ),
        ("Centro", vec![]),
        ("Direita", vec!["Volume: Direita, posição 1 de 1"]),
    ] {
        let list = page.named("list", zone);
        assert_eq!(list.names("list item"), inside, "{zone}:\n{}", page.dump());
    }

    // the first Widget has the keyboard; the Tab goes on to the next, the arrows too
    koema_comp.tab_to(
        &mut painel,
        &seen,
        "list item",
        "Relógio: Esquerda, posição 2 de 2",
    );
    let said = seen.announcements();
    // Alt+Left: before the one it was after
    let text = koema_comp.press(&mut painel, &[], &[ALT, LEFT], &file);
    comments_kept(&text);
    assert_eq!(
        zonas(&config),
        [[strings(&["clock", "workspaces"]), vec![], strings(&["volume"])]]
    );
    let page = koema_comp.until(&mut painel, &seen, "the clock first", |page| {
        preview(page) == ["clock", "workspaces", "volume"]
    });
    // the keyboard followed it, and its name says where it is now
    let here = "Relógio: Esquerda, posição 1 de 2";
    assert!(
        page.find("list item", here).is_some_and(|chip| chip.focused),
        "{}",
        page.dump()
    );
    // nowhere to go before the first of the first Zona: nothing is written
    let before = std::fs::read_to_string(&file).unwrap();
    koema_comp.chord(&mut painel, &[ALT, LEFT]);
    koema_comp.wait(&mut painel, Duration::from_millis(500));
    koema_comp.restarts(&mut painel, &config, &seen);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    koema_comp.go(&mut painel, &seen, "ilha");
    koema_comp.tab_to(&mut painel, &seen, "list item", here);

    // Alt+Right across the Zonas: to the end of the Zona, then the start of the next, and on
    koema_comp.press(&mut painel, &[], &[ALT, RIGHT], &file);
    koema_comp.press(&mut painel, &[], &[ALT, RIGHT], &file);
    assert_eq!(
        zonas(&config),
        [[
            strings(&["workspaces"]),
            strings(&["clock"]),
            strings(&["volume"])
        ]]
    );
    let page = koema_comp.until(&mut painel, &seen, "the clock in the Centro", |page| {
        page.find("list item", "Relógio: Centro, posição 1 de 1")
            .is_some_and(|chip| chip.focused)
    });
    assert_eq!(
        page.named("list", "Centro").names("list item"),
        ["Relógio: Centro, posição 1 de 1"]
    );
    koema_comp.press(&mut painel, &[], &[ALT, RIGHT], &file);
    assert_eq!(
        zonas(&config),
        [[strings(&["workspaces"]), vec![], strings(&["clock", "volume"])]]
    );
    koema_comp.until(&mut painel, &seen, "the clock on the right", |page| {
        page.find("list item", "Relógio: Direita, posição 1 de 2")
            .is_some_and(|chip| chip.focused)
    });
    // each time the reader has it from the name of what the keyboard went to: announced too, it would
    // be heard twice
    assert_eq!(said.take(), Vec::<String>::new());
    // the last place of the last Zona: nowhere to go
    koema_comp.tab_to(&mut painel, &seen, "list item", "Volume: Direita, posição 2 de 2");
    let before = std::fs::read_to_string(&file).unwrap();
    koema_comp.chord(&mut painel, &[ALT, RIGHT]);
    koema_comp.wait(&mut painel, Duration::from_millis(500));
    koema_comp.restarts(&mut painel, &config, &seen);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    koema_comp.go(&mut painel, &seen, "ilha");
    koema_comp.tab_to(&mut painel, &seen, "list item", "Volume: Direita, posição 2 de 2");

    // Delete takes the Widget out, and the keyboard goes to the one before it
    let text = koema_comp.press(&mut painel, &[], &[DELETE], &file);
    comments_kept(&text);
    assert_eq!(
        zonas(&config),
        [[strings(&["workspaces"]), vec![], strings(&["clock"])]]
    );
    let page = koema_comp.until(&mut painel, &seen, "the volume gone", |page| {
        preview(page) == ["workspaces", "clock"] && switched(page, "Volume") == Some(false)
    });
    assert!(
        page.find("list item", "Relógio: Direita, posição 1 de 1")
            .is_some_and(|chip| chip.focused),
        "{}",
        page.dump()
    );
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// A title and the Tiling's buttons, each with the Widgets' own options behind a gear.
const ILHA_OPCOES: &str = "# my Ilha\n[[bar]]\nname = \"desk\"\ncenter = [\"window_title\"] # the title\nleft = [\"tiling_control\"]\n";

/// The gear of a Widget that has options of its own opens them in the line, in place: the
/// switch beside it is not turned by it, an option is written as a Widget of its own the Zona then
/// cites, and the options stay open and keep the keyboard through the write.
#[test]
fn the_gear_opens_the_options_of_a_widget_in_its_line_and_an_option_is_written_as_a_widget_of_its_own() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("ilha-engrenagem", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), ILHA_OPCOES).unwrap();
    });
    let file = config.join("island.toml");
    koema_comp.go(&mut painel, &seen, "ilha");
    let page = koema_comp.until(&mut painel, &seen, "the Galeria", |page| {
        page.find("switch", "Título da janela ativa").is_some()
    });
    // a gear on the two Widgets that have options, and on no other
    let gears: Vec<&str> = (page.all("toggle button").into_iter())
        .map(|gear| gear.name.as_str())
        .filter(|name| name.starts_with("Opções: "))
        .collect();
    assert_eq!(
        gears,
        ["Opções: Título da janela ativa", "Opções: Controle do Tiling"]
    );
    assert!(page.find("spin button", "Letras do título").is_none(), "closed");

    let opens = |koema_comp: &mut KoemaComp, painel: &mut Painel| {
        koema_comp.tab_to(painel, &seen, "toggle button", "Opções: Título da janela ativa");
        koema_comp.type_key(painel, SPACE);
        koema_comp.until(painel, &seen, "the letters", |page| {
            page.find("spin button", "Letras do título").is_some()
        })
    };
    let page = opens(&mut koema_comp, &mut painel);
    assert!(
        page.find("toggle button", "Opções: Título da janela ativa")
            .unwrap()
            .chosen
    );
    // the gear did not turn the switch of its line
    assert_eq!(switched(&page, "Título da janela ativa"), Some(true));
    koema_comp.restarts(&mut painel, &config, &seen);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), ILHA_OPCOES);
    koema_comp.go(&mut painel, &seen, "ilha");
    opens(&mut koema_comp, &mut painel);

    // the letters: the type gets a Widget of its own for them
    koema_comp.tab_to(&mut painel, &seen, "spin button", "Letras do título");
    // one more than the type's default
    let koema_config::island::Widget::WindowTitle { max_length: default } =
        koema_config::island::Widget::of_type("window_title").unwrap()
    else {
        unreachable!("the title of the window")
    };
    let next = default + 1;
    koema_comp.press(&mut painel, &[], &[UP], &file);
    let text = saved!(koema_comp, &mut painel, &file, |text| text.contains("center = [\"window_title_1\"]"));
    assert!(
        text.starts_with("# my Ilha\n[[bar]]\nname = \"desk\"\ncenter = [\"window_title_1\"] # the title\n"),
        "{text}"
    );
    assert!(text.contains(&format!("max_length = {next}")), "{text}");
    let island = koema_config::load(&config, &koema_config::island::Island::default());
    assert_eq!(island.errors, vec![]);
    assert_eq!(
        island.config.widget("window_title_1"),
        Some(koema_config::island::Widget::WindowTitle { max_length: next })
    );
    // the options stayed open, with the keyboard on the letters, and the switch still on
    let page = koema_comp.until(&mut painel, &seen, "the letters kept", |page| {
        page.find("spin button", "Letras do título")
            .is_some_and(|spin| spin.focused)
    });
    assert_eq!(switched(&page, "Título da janela ativa"), Some(true));
    assert!(
        page.find("toggle button", "Opções: Título da janela ativa")
            .unwrap()
            .chosen
    );

    // the Tiling's buttons: one off, written as a Widget of its own too
    koema_comp.tab_to(&mut painel, &seen, "toggle button", "Opções: Controle do Tiling");
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.until(&mut painel, &seen, "the buttons", |page| {
        page.find("switch", "Botão do monóculo").is_some()
    });
    koema_comp.tab_to(&mut painel, &seen, "switch", "Botão do monóculo");
    koema_comp.press(&mut painel, &[], &[SPACE], &file);
    let text = saved!(koema_comp, &mut painel, &file, |text| text.contains("left = [\"tiling_control_1\"]"));
    assert!(
        text.contains("[widget.tiling_control_1]\ntype = \"tiling_control\"\nmonocle = false\n"),
        "{text}"
    );
    let page = koema_comp.until(&mut painel, &seen, "the monocle off", |page| {
        switched(page, "Botão do monóculo") == Some(false)
    });
    assert_eq!(switched(&page, "Botão do Tiling"), Some(true));
    assert!(
        page.find("switch", "Botão do monóculo").unwrap().focused,
        "{}",
        page.dump()
    );

    // closed again with the gear
    koema_comp.back_to(&mut painel, &seen, "toggle button", "Opções: Controle do Tiling");
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.until(&mut painel, &seen, "the buttons closed", |page| {
        page.find("switch", "Botão do monóculo").is_none()
    });
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// The switch of a line of the Galeria is the same size on every line, with a gear beside it or
/// without, with the Widget in the bar or out of it, at the text as it is and at 1.5: it is centred
/// in its line, never stretched to the height of the gear, and the gear shares its centre.
#[test]
fn the_switch_of_every_line_of_the_galeria_is_the_same_size_with_a_gear_or_without() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("galeria-interruptores", |_| {});
    koema_comp.go(&mut painel, &seen, "ilha");
    let entries = koema_painel::island::gallery::entries();
    let gears = ["Título da janela ativa", "Controle do Tiling"];
    let mut sizes = Vec::new();
    let out = "[[bar]]\nname = \"main\"\nleft = [\"workspaces\"]\n";
    let text_at_1_5 = "[accessibility]\ntext_scale = 1.5\n";
    for (what, accessibility, island, in_the_bar) in [
        ("the Widgets with a gear out of the bar", "", out, false),
        ("the same at 1.5", text_at_1_5, out, false),
        ("the Widgets with a gear in the bar", "", ILHA_OPCOES, true),
        ("the same at 1.5", text_at_1_5, ILHA_OPCOES, true),
    ] {
        std::fs::write(config.join("appearance.toml"), accessibility).unwrap();
        std::fs::write(config.join("island.toml"), island).unwrap();
        koema_comp.wait(&mut painel, Duration::from_secs(2));
        let page = koema_comp.until(&mut painel, &seen, what, |page| {
            entries
                .iter()
                .all(|entry| page.find("switch", &entry.name).is_some())
        });
        // the file was read again: the Widgets with a gear are in the bar or out of it
        assert_eq!(switched(&page, gears[0]), Some(in_the_bar), "{what}");
        for entry in &entries {
            let switch = page.find("switch", &entry.name).unwrap();
            let (_, top, width, height) = seen.extents(switch);
            sizes.push((format!("{what}: {}", entry.name), width, height));
            if gears.contains(&entry.name.as_str()) {
                let gear = page
                    .find("toggle button", &format!("Opções: {}", entry.name))
                    .unwrap_or_else(|| panic!("{what}: no gear on {}", entry.name));
                let (_, gear_top, _, gear_height) = seen.extents(gear);
                // the middle of the gear and of the switch are the same, to a pixel
                assert!(
                    ((top + height / 2) - (gear_top + gear_height / 2)).abs() <= 1,
                    "{what}: {} switch {top}+{height}, gear {gear_top}+{gear_height}",
                    entry.name
                );
            }
        }
    }
    let (_, width, height) = sizes[0].clone();
    assert!(height <= 28, "a switch is about 24 px high: {sizes:?}");
    for (name, w, h) in &sizes {
        assert_eq!((*w, *h), (width, height), "{name}: {sizes:?}");
    }
}

/// Two bars that cite the title at the same place: once the selector of the Galeria is on the second
/// one, the options of the gear are written to it, never to the first.
#[test]
fn the_options_of_the_gear_are_written_to_the_bar_the_galeria_is_for() {
    let written = "[[bar]]\nname = \"a\"\ncenter = [\"window_title\"]\n\n[[bar]]\nname = \"b\"\ncenter = [\"window_title\"]\n";
    let (mut koema_comp, mut painel, config, seen) = open_seen("ilha-duas-engrenagens", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), written).unwrap();
    });
    let file = config.join("island.toml");
    koema_comp.go(&mut painel, &seen, "ilha");
    koema_comp.until(&mut painel, &seen, "the selector", |page| {
        page.find("toggle button", "a").is_some()
    });
    // the second bar, from the keyboard: the list opens, one down, Enter
    koema_comp.tab_to(&mut painel, &seen, "toggle button", "a");
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.wait(&mut painel, Duration::from_millis(500));
    koema_comp.type_key(&mut painel, DOWN);
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "the second bar chosen", |page| {
        page.find("toggle button", "b").is_some()
    });
    koema_comp.tab_to(
        &mut painel,
        &seen,
        "toggle button",
        "Opções: Título da janela ativa",
    );
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.until(&mut painel, &seen, "the letters", |page| {
        page.find("spin button", "Letras do título").is_some()
    });
    koema_comp.tab_to(&mut painel, &seen, "spin button", "Letras do título");
    koema_comp.press(&mut painel, &[], &[UP], &file);
    let text = saved!(koema_comp, &mut painel, &file, |text| text.contains("center = [\"window_title_1\"]"));
    assert!(
        text.contains("name = \"a\"\ncenter = [\"window_title\"]\n"),
        "{text}"
    );
    assert!(
        text.contains("name = \"b\"\ncenter = [\"window_title_1\"]\n"),
        "{text}"
    );
    let island = koema_config::load(&config, &koema_config::island::Island::default());
    assert_eq!(island.errors, vec![]);
    assert_eq!(island.config.bars[0].center, ["window_title"]);
    assert_eq!(island.config.bars[1].center, ["window_title_1"]);
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// What the page does with a file that has Widgets of its own, repeated and with options: a switch
/// of another type leaves every one of them where it was, and the switch of their type takes every
/// citation out and keeps the Widget the file wrote.
#[test]
fn a_file_with_widgets_of_its_own_keeps_them_through_the_switches_of_other_types() {
    let written = "# mine\n[[bar]]\nname = \"desk\"\nleft = [\"short\", \"workspaces\", \"short\"]\n\
                   right = [\"window_title\"]\n\n# the title of the report\n[widget.short]\n\
                   type = \"window_title\"\nmax_length = 30\n";
    let (mut koema_comp, mut painel, config, seen) = open_seen("ilha-nomes", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), written).unwrap();
    });
    let file = config.join("island.toml");
    koema_comp.go(&mut painel, &seen, "ilha");
    let page = koema_comp.until(&mut painel, &seen, "the Galeria", |page| {
        page.find("switch", "Relógio").is_some()
    });
    // the title is cited three times, by two names, and its switch is on
    assert_eq!(switched(&page, "Título da janela ativa"), Some(true));
    // a switch of another type on and off: the file as it was, byte for byte
    koema_comp.tab_to(&mut painel, &seen, "switch", "Relógio");
    let on = koema_comp.press(&mut painel, &[], &[SPACE], &file);
    assert!(on.contains("right = [\"window_title\", \"clock\"]"), "{on}");
    koema_comp.until(&mut painel, &seen, "the clock on", |page| {
        switched(page, "Relógio") == Some(true)
    });
    let off = koema_comp.press(&mut painel, &[], &[SPACE], &file);
    assert_eq!(off, written);
    // the title off: every citation of it, and the Widget the file wrote stays
    koema_comp.back_to(&mut painel, &seen, "switch", "Título da janela ativa");
    let text = koema_comp.press(&mut painel, &[], &[SPACE], &file);
    assert_eq!(
        text,
        "# mine\n[[bar]]\nname = \"desk\"\nleft = [\"workspaces\"]\n\n# the title of the report\n\
         [widget.short]\ntype = \"window_title\"\nmax_length = 30\n"
    );
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// A file with an error is never written over: the Galeria and the preview are dimmed, the page
/// says why at the top, with the way to the file, and a switch changes nothing.
#[test]
fn an_ilha_file_with_an_error_dims_the_galeria_and_says_why_at_the_top_and_is_not_written() {
    let wrong = "[[bar]\nname = \"desk\"\n";
    let (mut koema_comp, mut painel, config, seen) = open_seen("ilha-erro", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), wrong).unwrap();
    });
    let file = config.join("island.toml");
    koema_comp.search(&mut painel, &seen, "ilha");
    let page = koema_comp.until(&mut painel, &seen, "the reason", |page| {
        page.all("label").iter().any(|label| {
            label
                .name
                .starts_with("O arquivo tem um erro e não é mudado até ser corrigido:")
        })
    });
    // at the top: before the Galeria's first line
    let reason = page
        .nodes()
        .iter()
        .position(|node| node.name.starts_with("O arquivo tem um erro"))
        .unwrap();
    let first = page
        .nodes()
        .iter()
        .position(|node| node.role == "switch")
        .unwrap();
    assert!(reason < first, "{}", page.dump());
    assert!(page.find("button", "Abrir o arquivo").is_some());
    for switch in widget_switches(&page) {
        assert!(!switch.sensitive, "{}", switch.name);
    }
    // the preview does not take the keyboard, and nothing can be dropped on it
    let chips: Vec<_> = (page.all("list item").into_iter())
        .filter(|chip| chip.name.contains(", posição "))
        .collect();
    assert!(
        !chips.is_empty() && chips.iter().all(|chip| !chip.sensitive),
        "{}",
        page.dump()
    );
    assert_eq!(painel.ended, None);
    koema_comp.quits(&mut painel);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), wrong);
    log_clean(&config);
}

/// The Ilha page's bars: inside Koema Comp, from the keyboard, a bar's width,
/// its monitor (Koema Comp's, written as Koema Comp tells it) and its name are chosen, a bar is added and
/// taken out, each keeping the
/// file's comments; the page follows the file saved under it, is dimmed with a way to the file
/// while the file is not TOML, and goes back to the default Ilha only once asked.
#[test]
fn the_ilha_page_changes_the_bars_and_follows_the_file() {
    let written =
        "# my Ilha\n[[bar]]\n# the desk\nname = \"desk\"\ncenter = [\"window_title\"] # the title\n";
    let (mut koema_comp, mut painel, config, seen) = open_seen("ilha-barras", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), written).unwrap();
    });
    let file = config.join("island.toml");
    let comments_kept = |text: &str| {
        assert!(
            text.starts_with("# my Ilha\n[[bar]]\n# the desk\nname = \""),
            "{text}"
        );
        assert!(text.contains("] # the title\n"), "{text}");
    };
    let bars = || {
        let island = koema_config::load(&config, &koema_config::island::Island::default());
        assert_eq!(island.errors, vec![]);
        island.config
    };
    koema_comp.go(&mut painel, &seen, "barras da ilha");
    // the keyboard goes to the first control of the option's own line: the field of a new bar,
    // above the lines of the bars
    koema_comp.until(&mut painel, &seen, "the name of a new bar", |page| {
        page.find("text box", "Nome da nova barra")
            .is_some_and(|name| name.focused)
    });

    // the width
    koema_comp.tab_to(&mut painel, &seen, "toggle button", "Inteira");
    let text = koema_comp.press(&mut painel, &[], &[SPACE], &file);
    comments_kept(&text);
    assert_eq!(bars().bars[0].width, koema_config::island::Width::Full);

    // the monitor Koema Comp has, by what it tells of it; then every monitor again
    koema_comp.tab_to(&mut painel, &seen, "checkbox", "Koema Headless");
    let text = koema_comp.press(&mut painel, &[], &[SPACE], &file);
    comments_kept(&text);
    assert!(
        text.contains(r#"monitors = [{ make = "Koema", model = "Headless", serial = "1" }]"#),
        "{text}"
    );
    koema_comp.back_to(&mut painel, &seen, "checkbox", "Todos os monitores");
    let text = koema_comp.press(&mut painel, &[], &[SPACE], &file);
    assert!(!text.contains("monitors"), "{text}");
    // in force, checked and not dimmed; it goes only by choosing a monitor, so a click keeps it
    let all = |page: &seen::Screen| page.find("checkbox", "Todos os monitores").cloned();
    let page = koema_comp.until(&mut painel, &seen, "every monitor", |page| {
        all(page).is_some_and(|all| all.chosen)
    });
    assert!(all(&page).unwrap().sensitive, "{}", page.dump());
    let at = koema_comp.point(&seen, &page, "checkbox", "Todos os monitores", 0.5);
    assert_eq!(koema_comp.drag(&mut painel, at, at, &file), text, "a click");
    let page = koema_comp.read(&mut painel, &seen);
    assert!(all(&page).is_some_and(|all| all.chosen), "{}", page.dump());

    // the bar's name, with the comments inside it
    koema_comp.back_to(&mut painel, &seen, "text box", "Nome da barra");
    koema_comp.chord(&mut painel, &[CTRL, A]);
    koema_comp.type_text(&mut painel, "office");
    let text = koema_comp.press(&mut painel, &[], &[ENTER], &file);
    comments_kept(&text);
    assert!(text.contains("name = \"office\"\n"), "{text}");

    // a bar added with a name, and taken out
    koema_comp.back_to(&mut painel, &seen, "text box", "Nome da nova barra");
    koema_comp.type_text(&mut painel, "extra");
    let text = koema_comp.press(&mut painel, &[], &[ENTER], &file);
    comments_kept(&text);
    assert!(text.contains("\n[[bar]]\nname = \"extra\"\n"), "{text}");
    let page = koema_comp.until(&mut painel, &seen, "the new bar", |page| {
        page.find("group", "Barra “extra”").is_some()
    });
    // the second bar's
    let remove = page
        .all("button")
        .into_iter()
        .filter(|b| b.name == "Tirar a barra")
        .nth(1);
    seen.click(remove.unwrap());
    // asked first: Tab from Cancelar to the yes
    koema_comp.until(&mut painel, &seen, "the question", |page| {
        page.says("Tirar a barra “extra”?")
    });
    koema_comp.press(&mut painel, &[&[TAB]], &[SPACE], &file);
    koema_comp.until(&mut painel, &seen, "the bar taken out", |page| {
        page.find("group", "Barra “extra”").is_none()
    });
    let names: Vec<String> = bars().bars.into_iter().map(|bar| bar.name).collect();
    assert_eq!(names, ["office"]);
    comments_kept(&std::fs::read_to_string(&file).unwrap());

    // saved by hand under the page
    save(&file, "[[bar]]\nname = \"hand\"\nright = [\"clock\"]\n");
    koema_comp.wait(&mut painel, Duration::from_millis(500));
    let page = koema_comp.until(&mut painel, &seen, "the bar of the file", |page| {
        page.find("group", "Barra “hand”").is_some()
    });
    assert_eq!(preview(&page), ["clock"]);

    // a file that is not TOML: dimmed, with why and a way to it
    save(&file, "[[bar]\nname = \"hand\"\n");
    koema_comp.wait(&mut painel, Duration::from_millis(500));
    let page = koema_comp.until(&mut painel, &seen, "the file in error", |page| {
        page.find("button", "Abrir o arquivo").is_some()
    });
    let why = "O arquivo tem um erro e não é mudado até ser corrigido:";
    assert!(
        page.all("label").iter().any(|label| label.name.starts_with(why)),
        "{}",
        page.dump()
    );
    // (the tree does not say a list's card is dimmed: its button to the file tells)
    assert!(
        !page
            .find("button", "Voltar ao padrão: Barras da Ilha")
            .unwrap()
            .sensitive
    );

    // back to the default, only once asked
    let mine = "# mine\n[[bar]]\nname = \"hand\"\nright = [\"clock\"]\n\n[widget.short]\ntype = \"clock\"\n";
    save(&file, mine);
    koema_comp.wait(&mut painel, Duration::from_millis(500));
    let reset = "Voltar ao padrão: Barras da Ilha";
    koema_comp.until(&mut painel, &seen, "the file fixed", |page| {
        page.find("button", reset).is_some_and(|reset| reset.sensitive)
    });
    // from the keyboard: the card's button, then Cancelar, which has the keyboard
    let asked = |koema_comp: &mut KoemaComp, painel: &mut Painel| {
        koema_comp.go(painel, &seen, "barras da ilha");
        koema_comp.back_to(painel, &seen, "button", reset);
        koema_comp.type_key(painel, SPACE);
        koema_comp.until(painel, &seen, "the question", |page| {
            page.says("Voltar a Ilha ao padrão?")
                && page.find("button", "Cancelar").is_some_and(|b| b.focused)
        });
    };
    for _ in 0..2 {
        // the second time in the same Painel, after its own "no"
        asked(&mut koema_comp, &mut painel);
        koema_comp.type_key(&mut painel, SPACE);
        koema_comp.until(&mut painel, &seen, "the question gone", |page| {
            !page.says("Voltar a Ilha ao padrão?")
        });
    }
    koema_comp.restarts(&mut painel, &config, &seen);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), mine, "not asked yet");
    asked(&mut koema_comp, &mut painel);
    koema_comp.press(&mut painel, &[&[TAB]], &[SPACE], &file);
    koema_comp.until(&mut painel, &seen, "the default Ilha", |page| {
        page.find("group", "Barra “main”").is_some()
    });
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.contains("[[bar]]"), "{text}");
    assert!(text.contains("[widget.short]"), "{text}");
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// Outside Koema Comp the Ilha page still shows the bars and their
/// monitors, with the choice of monitors dimmed and why.
#[test]
fn outside_koema_comp_the_monitors_of_a_bar_are_dimmed_with_the_reason() {
    let seen = Seen::start("ilha-fora");
    let (mut koema_comp, mut painel, _, _) = open_where("ilha-fora", false, Some(&seen), |runtime_dir| {
        let text = "[[bar]]\nname = \"laptop\"\nmonitors = [{ connector = \"eDP-1\" }]\n";
        std::fs::write(runtime_dir.join("config/koema/island.toml"), text).unwrap();
    });
    koema_comp.go(&mut painel, &seen, "ilha");
    let why = "Fora do Koema Comp o Painel de Configurações não sabe quais monitores há: os \
               monitores de uma barra se escolhem dentro dele.";
    let page = koema_comp.until(&mut painel, &seen, "the reason", |page| page.says(why));
    let monitor = page.find("checkbox", "eDP-1").unwrap();
    assert!(monitor.chosen && !monitor.sensitive, "{}", page.dump());
    assert!(!page.find("checkbox", "Todos os monitores").unwrap().sensitive);
    // the rest of the bar is not
    assert!(page.find("toggle button", "Inteira").unwrap().sensitive);
}

/// [`open_seen`] with the questions the Painel asks Koema Comp as its window opens left
/// unanswered: Koema Comp turns, but takes no question until the window has the keyboard. Given
/// once the Atalhos page shows that the Painel asked again and was answered.
fn open_unanswered(name: &str, prepare: impl FnOnce(&Path)) -> (KoemaComp, Painel, PathBuf, Seen) {
    let seen = Seen::start(name);
    let runtime_dir = runtime_dir(name);
    let config = runtime_dir.join("config/koema");
    std::fs::create_dir_all(&config).unwrap();
    prepare(&runtime_dir);
    let mut koema_comp = KoemaComp::new();
    koema_comp.state.window_mode = true;
    let painel = unanswered(&mut koema_comp, &config, &seen);
    (koema_comp, painel, config, seen)
}

/// The Painel on `config` with its opening's questions unanswered, on the Atalhos page once answered.
fn unanswered(koema_comp: &mut KoemaComp, config: &Path, seen: &Seen) -> Painel {
    let runtime_dir = config.parent().unwrap().parent().unwrap();
    let log = runtime_dir.join("painel.log");
    let _ = std::fs::remove_file(runtime_dir.join("koema-comp.sock"));
    let mut painel = painel(koema_comp, runtime_dir, config, &log, true, Some(seen));
    let socket = painel.socket.take();
    koema_comp.run_until(&mut painel, &log, "the Painel's window with the keyboard", |k| {
        k.a_window_has_the_keyboard()
    });
    painel.socket = socket;
    assert!(painel.given_up() > 0, "the Painel gave up on no question");
    koema_comp.go(&mut painel, seen, "atalhos");
    koema_comp.until(
        &mut painel,
        seen,
        "the window mode's Alt, once answered",
        |page| page.find("button", "Alt+Up").is_some(),
    );
    painel
}

/// When the question of the window's opening goes unanswered, once the
/// Painel asks again and is answered the note of "Todos os atalhos" is the window mode's, and
/// the Teclado and Mouse e touchpad pages say what Koema Comp answered too.
#[test]
fn after_an_unanswered_opening_the_atalhos_note_is_the_window_modes() {
    let (mut koema_comp, mut painel, config, seen) = open_unanswered("abertura-nota", |_| {});
    let note = "No modo janela os atalhos usam Alt onde a sessão real usa Super";
    let page = koema_comp.read(&mut painel, &seen);
    let labels = page.names("label");
    assert!(
        labels.iter().any(|label| label.starts_with(note)),
        "{}",
        page.dump()
    );

    koema_comp.go(&mut painel, &seen, "layouts do teclado");
    let none = "Nenhum escolhido: vale o do sistema, agora ";
    koema_comp.until(&mut painel, &seen, "the layout in force", |page| {
        page.names("label").iter().any(|label| label.starts_with(none))
    });
    koema_comp.search(&mut painel, &seen, "mouse e touchpad");
    let window_mode =
        "No modo janela o mouse e o touchpad são os da outra sessão: estas opções valem na sessão real.";
    let page = koema_comp.until(&mut painel, &seen, "the window mode's why", |page| {
        page.says(window_mode)
    });
    assert!(!page.find("switch", "Rolagem natural do mouse").unwrap().sensitive);
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// After an unanswered opening, the recorder records with the window
/// mode's modifier: Alt is `Mod`, as when the first question was answered.
#[test]
fn after_an_unanswered_opening_the_recorder_records_with_the_window_modes_modifier() {
    let (mut koema_comp, mut painel, config, seen) = open_unanswered("abertura-gravar", |_| {});
    let file = config.join("koema-comp.toml");
    koema_comp.go(&mut painel, &seen, "maximizar a janela");
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.wait(&mut painel, Duration::from_millis(400));
    koema_comp.shows(&mut painel, &seen, "Maximizar a janela", WAITING, None);
    let text = koema_comp.press(&mut painel, &[], &[ALT, SHIFT, Q], &file);
    assert_eq!(text, "[shortcuts]\nmaximize_window = \"Mod+Shift+Q\"\n");
    koema_comp.shows(
        &mut painel,
        &seen,
        "Maximizar a janela",
        "Alt+Shift+Q",
        Some(true),
    );
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// After an unanswered opening, Deixar sem atalho leaves the action
/// without its window mode's combination.
#[test]
fn after_an_unanswered_opening_an_action_is_left_without_its_combination() {
    let (mut koema_comp, mut painel, config, seen) = open_unanswered("abertura-tirar", |_| {});
    let file = config.join("koema-comp.toml");
    koema_comp.go(&mut painel, &seen, "maximizar a janela");
    // to the button once the keyboard is there, not after a fixed wait that a loaded machine outlasts
    koema_comp.tab_to(
        &mut painel,
        &seen,
        "button",
        "Deixar sem atalho: Maximizar a janela",
    );
    let text = koema_comp.press(&mut painel, &[], &[SPACE], &file);
    assert_eq!(text, "[shortcuts]\nmaximize_window = \"\"\n");
    koema_comp.shows(&mut painel, &seen, "Maximizar a janela", "Nenhum", Some(true));
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// After an unanswered opening, Voltar ao padrão goes back to the window
/// mode's default: Remover a Área de Trabalho's is Alt+Ctrl+W there, which Nova Área de Trabalho
/// has, so the Painel asks first (the real session's, Super+Ctrl+F4, is nobody's).
#[test]
fn after_an_unanswered_opening_an_action_goes_back_to_the_window_modes_default() {
    let mine = "[shortcuts]\nnew_workspace = \"Mod+Ctrl+W\"\nremove_workspace = \"\"\n";
    let (mut koema_comp, mut painel, config, seen) = open_unanswered("abertura-padrao", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/koema-comp.toml"), mine).unwrap();
    });
    let file = config.join("koema-comp.toml");
    let question = "A combinação Alt+Ctrl+W já é de: Nova Área de Trabalho.";
    let ask = |koema_comp: &mut KoemaComp, painel: &mut Painel| {
        koema_comp.go(painel, &seen, "remover a area de trabalho");
        // beside the name, before the recorder
        koema_comp.back_to(painel, &seen, "button", "Voltar ao padrão: Remover a Área de Trabalho");
        koema_comp.chord(painel, &[SPACE]);
        koema_comp.wait(painel, Duration::from_millis(400));
        koema_comp.until(painel, &seen, "the question", |page| page.says(question));
    };
    ask(&mut koema_comp, &mut painel);
    // Cancelar has the keyboard: what is still unwritten after it was not written before Trocar
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.until(&mut painel, &seen, "the question gone", |page| !page.says(question));
    koema_comp.quits(&mut painel);
    log_clean(&config); // the next one empties the log
    assert_eq!(std::fs::read_to_string(&file).unwrap(), mine, "not before Trocar");
    painel = unanswered(&mut koema_comp, &config, &seen);
    ask(&mut koema_comp, &mut painel);
    // on to Trocar, once the keyboard is there
    koema_comp.tab_to(&mut painel, &seen, "button", "Trocar");
    let text = koema_comp.press(&mut painel, &[], &[SPACE], &file);
    assert_eq!(text, "[shortcuts]\nnew_workspace = \"\"\n");
    koema_comp.shows(
        &mut painel,
        &seen,
        "Remover a Área de Trabalho",
        "Alt+Ctrl+W",
        Some(false),
    );
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// A bar added from the keyboard has the default Ilha's Widgets, in the
/// file and on the page; "Tirar a barra" asks first, naming the bar: Cancelar leaves the bar and
/// the file as they were, and the answer yes takes it out.
#[test]
fn the_ilha_page_adds_a_bar_with_the_default_widgets_and_asks_before_taking_one_out() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("ilha-perguntar", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), ILHA).unwrap();
    });
    let file = config.join("island.toml");
    koema_comp.go(&mut painel, &seen, "barras da ilha");
    koema_comp.until(&mut painel, &seen, "the Ilha page", |page| {
        page.find("group", "Barra “desk”").is_some()
    });
    koema_comp.tab_to(&mut painel, &seen, "text box", "Nome da nova barra");
    koema_comp.type_text(&mut painel, "extra");
    let text = koema_comp.press(&mut painel, &[], &[ENTER], &file);
    let new_bar = "\n[[bar]]\nname = \"extra\"\nleft = [\"workspaces\", \"tiling\"]\ncenter = [\"media\"]\n\
                   right = [\"weather\", \"privacy\", \"network\", \"volume\", \"battery\", \"keyboard_layout\", \"notifications\"]\n";
    assert_eq!(text, format!("{ILHA}{new_bar}"));
    let page = koema_comp.until(&mut painel, &seen, "the new bar", |page| {
        page.find("group", "Barra “extra”").is_some()
    });
    // the last bar's Widgets in the preview, in the order of its Zonas
    let rows = page.names("list item");
    assert_eq!(
        rows[rows.len() - 10..],
        [
            "Áreas de Trabalho: Esquerda, posição 1 de 2",
            "Tiling: Esquerda, posição 2 de 2",
            "Mídia: Centro, posição 1 de 1",
            "Clima: Direita, posição 1 de 7",
            "Privacidade: Direita, posição 2 de 7",
            "Rede: Direita, posição 3 de 7",
            "Volume: Direita, posição 4 de 7",
            "Bateria: Direita, posição 5 de 7",
            "Layout do teclado: Direita, posição 6 de 7",
            "Contagem de notificações: Direita, posição 7 de 7",
        ]
    );
    assert_eq!(
        preview(&page),
        [
            "workspaces",
            "clock",
            "volume",
            "workspaces",
            "media",
            "volume",
            "keyboard"
        ]
    );

    // asked first, naming the bar, with the keyboard on Cancelar
    let question = "Tirar a barra “extra”?";
    let asked = |koema_comp: &mut KoemaComp, painel: &mut Painel| {
        let page = koema_comp.read(painel, &seen);
        let remove = page
            .all("button")
            .into_iter()
            .filter(|b| b.name == "Tirar a barra")
            .nth(1);
        seen.click(remove.unwrap());
        koema_comp.until(painel, &seen, "the question", |page| {
            page.says(question) && page.find("button", "Cancelar").is_some_and(|b| b.focused)
        });
    };
    asked(&mut koema_comp, &mut painel);
    koema_comp.type_key(&mut painel, SPACE);
    let page = koema_comp.until(&mut painel, &seen, "the question gone", |page| {
        !page.says(question)
    });
    assert!(page.find("group", "Barra “extra”").is_some());
    koema_comp.restarts(&mut painel, &config, &seen);
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        text,
        "no is nothing written"
    );
    koema_comp.go(&mut painel, &seen, "barras da ilha");

    // yes: the bar goes
    asked(&mut koema_comp, &mut painel);
    let text = koema_comp.press(&mut painel, &[&[TAB]], &[SPACE], &file);
    assert_eq!(text, ILHA);
    koema_comp.until(&mut painel, &seen, "the bar taken out", |page| {
        page.find("group", "Barra “extra”").is_none() && page.find("group", "Barra “desk”").is_some()
    });
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// The title's letters make a Widget of the Painel's own, which goes out of the file once its
/// last citation is taken out; one written by hand stays.
#[test]
fn the_ilha_page_takes_out_of_the_file_a_widget_it_made_once_no_zona_cites_it() {
    let written = "[[bar]]\nname = \"desk\"\ncenter = [\"window_title\"]\nright = [\"short\"]\n\n\
                   [widget.short]\ntype = \"window_title\"\nmax_length = 30\n";
    let (mut koema_comp, mut painel, config, seen) = open_seen("ilha-feito", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), written).unwrap();
    });
    let file = config.join("island.toml");
    koema_comp.go(&mut painel, &seen, "ilha");
    koema_comp.until(&mut painel, &seen, "the Galeria", |page| {
        page.find("switch", "Título da janela ativa").is_some()
    });
    // the title is cited twice, so each citation has its own letters, named by its place
    koema_comp.tab_to(
        &mut painel,
        &seen,
        "toggle button",
        "Opções: Título da janela ativa",
    );
    koema_comp.type_key(&mut painel, SPACE);
    let page = koema_comp.until(&mut painel, &seen, "the letters", |page| {
        page.find("spin button", "Letras do título: Centro, posição 1")
            .is_some()
    });
    assert!(
        page.find("spin button", "Letras do título: Direita, posição 1")
            .is_some()
    );
    koema_comp.tab_to(
        &mut painel,
        &seen,
        "spin button",
        "Letras do título: Centro, posição 1",
    );
    koema_comp.press(&mut painel, &[], &[UP], &file);
    let text = saved!(koema_comp, &mut painel, &file, |text| text.contains("center = [\"window_title_1\"]"));
    let made = format!("{}\n[widget.window_title_1]\n", koema_config::island::MADE);
    assert!(text.contains(&made), "{text}");

    // taken out of its Zona by Delete: the Widget the Painel made goes too
    let gone = "Título da janela ativa (window_title_1): Centro, posição 1 de 1";
    koema_comp.until(&mut painel, &seen, "the chip of the Widget it made", |page| {
        page.find("list item", gone).is_some()
    });
    koema_comp.tab_to(&mut painel, &seen, "list item", gone);
    koema_comp.press(&mut painel, &[], &[DELETE], &file);
    let left = written.replace("center = [\"window_title\"]\n", "");
    saved!(koema_comp, &mut painel, &file, |text| text == left);
    koema_comp.until(&mut painel, &seen, "the title taken out", |page| {
        page.find("list item", gone).is_none()
    });

    // written by hand: it stays
    koema_comp.tab_to(
        &mut painel,
        &seen,
        "list item",
        "Título da janela ativa (short): Direita, posição 1 de 1",
    );
    let text = koema_comp.press(&mut painel, &[], &[DELETE], &file);
    assert!(!text.contains("right"), "{text}");
    assert!(
        text.contains("[widget.short]\ntype = \"window_title\"\nmax_length = 30\n"),
        "{text}"
    );
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// Under a Tema that does not style the Ilha, the preview draws it with the
/// shell's reserve style, whose 40 px the title stands in.
#[test]
fn the_ilha_preview_has_the_reserve_style_under_a_tema_that_does_not_style_it() {
    let (mut koema_comp, mut painel, _, seen) = open_seen("ilha-reserva", |runtime_dir| {
        let config = runtime_dir.join("config/koema");
        std::fs::create_dir_all(config.join("themes")).unwrap();
        std::fs::write(config.join("themes/mine.css"), ".taskbar { min-height: 40px; }\n").unwrap();
        std::fs::write(config.join("shell.toml"), "theme = \"mine.css\"\n").unwrap();
        let text = "[[bar]]\nname = \"desk\"\ncenter = [\"window_title\"]\n";
        std::fs::write(config.join("island.toml"), text).unwrap();
    });
    koema_comp.go(&mut painel, &seen, "ilha");
    let page = koema_comp.until(&mut painel, &seen, "the preview's title", |page| {
        preview(page) == ["title"]
    });
    let title = (page.all("label").into_iter())
        .find(|label| label.name.starts_with("Relatório"))
        .unwrap();
    let (top, bottom) = seen.top_and_bottom(title);
    assert!(bottom - top >= 40, "{top} to {bottom}");
    assert_eq!(painel.ended, None);
}

/// The Ilha page asks a Koema Comp that did not answer again by the shared
/// "ask again", keeping meanwhile the monitors it gave, as before.
#[test]
fn the_ilha_page_asks_again_a_koema_comp_that_did_not_answer_and_keeps_its_monitors() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("ilha-de-novo", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), ILHA).unwrap();
    });
    let file = config.join("island.toml");
    let outside = "Fora do Koema Comp o Painel de Configurações não sabe quais monitores há: os \
                   monitores de uma barra se escolhem dentro dele.";
    let monitor = |page: &seen::Screen| {
        page.find("checkbox", "Koema Headless")
            .is_some_and(|m| m.sensitive)
    };
    koema_comp.go(&mut painel, &seen, "ilha");
    koema_comp.until(&mut painel, &seen, "Koema Comp's monitor", monitor);
    koema_comp.unanswered(&mut painel, &file, &ILHA.replace("desk", "office"));
    koema_comp.until(
        &mut painel,
        &seen,
        "the bar of the file, with the monitor",
        |page| {
            assert!(!page.says(outside), "{}", page.dump());
            page.find("group", "Barra “office”").is_some() && monitor(page)
        },
    );
    assert_eq!(painel.ended, None);
}

impl KoemaComp {
    /// Where the point `(x, y)` of the Painel's window is on the monitor.
    fn on_screen(&self, (x, y): (i32, i32)) -> (f64, f64) {
        let window = self.state.space.elements().next().expect("the Painel's window");
        let at = self.state.space.element_location(window).unwrap();
        let top = at.y + window.title_bar_height();
        (f64::from(at.x + x), f64::from(top + y))
    }

    /// Where on the monitor a point of the node `role` `name` of the Ilha page is: a quarter in
    /// from its left edge, at `share` of its height.
    fn point(&self, seen: &Seen, page: &seen::Screen, role: &str, name: &str, share: f64) -> (f64, f64) {
        let (_, _, _, window_height) = seen.extents(page.all("window")[0]);
        // shortcut: the tree's places leave out the paddings and borders of what is above the node
        // (the page's 32, the card's 1, the line's 16), as GTK 4.24 gives them: the same sum for a
        // node in a line of any page and at any width of the window, since the column's centring
        // is in the places; upgrade when GTK places them right
        const INSET: (i32, i32) = (48, 47);
        let node = (page.find(role, name)).unwrap_or_else(|| panic!("{name}:\n{}", page.dump()));
        let (x, y, width, height) = seen.extents(node);
        let y = INSET.1 + y + (f64::from(height) * share) as i32;
        assert!(
            y > 0 && y < window_height,
            "{name} at {y}, in a window of {window_height}"
        );
        self.on_screen((INSET.0 + x + width / 4, y))
    }

    /// Where on the monitor a point of the node `role` `name` of the Ilha page is, at `share` of its
    /// width and of its height.
    fn spot(
        &self,
        seen: &Seen,
        page: &seen::Screen,
        role: &str,
        name: &str,
        share: (f64, f64),
    ) -> (f64, f64) {
        let (_, _, _, window_height) = seen.extents(page.all("window")[0]);
        // shortcut: as in `point`, the tree's places leave out the paddings and borders above the
        // node: the page's 32, the preview's border and its 8
        const INSET: (i32, i32) = (41, 41);
        let node = (page.find(role, name)).unwrap_or_else(|| panic!("{name}:\n{}", page.dump()));
        let (x, y, width, height) = seen.extents(node);
        let y = INSET.1 + y + (f64::from(height) * share.1) as i32;
        assert!(
            y > 0 && y < window_height,
            "{name} at {y}, in a window of {window_height}"
        );
        self.on_screen((INSET.0 + x + (f64::from(width) * share.0) as i32, y))
    }

    /// Presses the left button at `from` and moves it to `to` in steps, past GTK's 8 px before a
    /// drag starts, the Painel given turns after each: a drag, still held.
    fn drag_to(&mut self, painel: &mut Painel, from: (f64, f64), to: (f64, f64)) {
        let time = self.time();
        self.state.pointer_motion(from.into(), time);
        self.wait(painel, Duration::from_millis(50));
        let time = self.time();
        self.state.pointer_button(BTN_LEFT, ButtonState::Pressed, time);
        self.wait(painel, Duration::from_millis(50));
        for step in 1..=20 {
            let t = f64::from(step) / 20.0;
            let time = self.time();
            let at = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            self.state.pointer_motion(at.into(), time);
            self.wait(painel, Duration::from_millis(20));
        }
        self.wait(painel, Duration::from_millis(200));
    }

    /// Lets go of the left button, and gives `file` once it is no longer `before`, or after a
    /// while.
    fn release(&mut self, painel: &mut Painel, file: &Path, before: &str) -> String {
        let time = self.time();
        self.state.pointer_button(BTN_LEFT, ButtonState::Released, time);
        let until = Instant::now() + Duration::from_secs(3);
        while std::fs::read_to_string(file).unwrap_or_default() == before && Instant::now() < until {
            self.wait(painel, Duration::from_millis(50));
        }
        self.wait(painel, Duration::from_millis(500));
        std::fs::read_to_string(file).unwrap_or_default()
    }

    /// [`KoemaComp::drag_to`], then [`KoemaComp::release`].
    fn drag(&mut self, painel: &mut Painel, from: (f64, f64), to: (f64, f64), file: &Path) -> String {
        let before = std::fs::read_to_string(file).unwrap_or_default();
        self.drag_to(painel, from, to);
        self.release(painel, file, &before)
    }
}

/// A Widget dragged with the pointer in the preview to an empty Zona goes into it, one dropped on
/// the left half of another Widget goes before it, one on the right half of a Widget of its own
/// Zona after it, and one let go outside any Zona stays; each drop is written as the keys write it,
/// keeping the file's comments.
#[test]
fn a_widget_dragged_in_the_preview_goes_where_it_is_dropped() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("ilha-arrastar", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), ILHA).unwrap();
    });
    let file = config.join("island.toml");
    koema_comp.go(&mut painel, &seen, "ilha");
    let page = koema_comp.until(&mut painel, &seen, "the preview", |page| {
        preview(page) == ["workspaces", "clock", "volume"]
    });
    let place = |koema_comp: &KoemaComp, page: &seen::Screen, role: &str, name: &str, share: (f64, f64)| {
        koema_comp.spot(&seen, page, role, name, share)
    };
    let zone = |page: &seen::Screen, zone: &str| -> Vec<String> {
        let list = page.named("list", zone);
        list.names("list item").into_iter().map(str::to_owned).collect()
    };

    // the clock into the empty Centro
    let from = place(
        &koema_comp,
        &page,
        "list item",
        "Relógio: Esquerda, posição 2 de 2",
        (0.5, 0.5),
    );
    let to = place(&koema_comp, &page, "list", "Centro", (0.5, 0.5));
    let text = koema_comp.drag(&mut painel, from, to, &file);
    assert!(
        text.starts_with("# my Ilha\n[[bar]]\n# the desk\nname = \"desk\"\n"),
        "{text}"
    );
    assert!(text.contains("] # first\n"), "{text}");
    assert_eq!(
        zonas(&config),
        [[
            strings(&["workspaces"]),
            strings(&["clock"]),
            strings(&["volume"])
        ]]
    );

    // the workspaces onto the left half of the clock: before it
    let page = koema_comp.until(&mut painel, &seen, "the clock in the Centro", |page| {
        zone(page, "Centro") == ["Relógio: Centro, posição 1 de 1"]
    });
    let from = place(
        &koema_comp,
        &page,
        "list item",
        "Áreas de Trabalho: Esquerda, posição 1 de 1",
        (0.5, 0.5),
    );
    let to = place(
        &koema_comp,
        &page,
        "list item",
        "Relógio: Centro, posição 1 de 1",
        (0.25, 0.5),
    );
    koema_comp.drag(&mut painel, from, to, &file);
    assert_eq!(
        zonas(&config),
        [[vec![], strings(&["workspaces", "clock"]), strings(&["volume"])]]
    );

    // in its own Zona, onto the right half of the Widget after it: after it
    let page = koema_comp.until(&mut painel, &seen, "the workspaces in the Centro", |page| {
        zone(page, "Centro")
            == [
                "Áreas de Trabalho: Centro, posição 1 de 2",
                "Relógio: Centro, posição 2 de 2",
            ]
    });
    let from = place(
        &koema_comp,
        &page,
        "list item",
        "Áreas de Trabalho: Centro, posição 1 de 2",
        (0.5, 0.5),
    );
    let to = place(
        &koema_comp,
        &page,
        "list item",
        "Relógio: Centro, posição 2 de 2",
        (0.75, 0.5),
    );
    koema_comp.drag(&mut painel, from, to, &file);
    assert_eq!(
        zonas(&config),
        [[vec![], strings(&["clock", "workspaces"]), strings(&["volume"])]]
    );

    // let go outside any Zona, on the page's title: nothing written
    let page = koema_comp.until(&mut painel, &seen, "the workspaces after the clock", |page| {
        zone(page, "Centro")
            == [
                "Relógio: Centro, posição 1 de 2",
                "Áreas de Trabalho: Centro, posição 2 de 2",
            ]
    });
    let before = std::fs::read_to_string(&file).unwrap();
    let from = place(
        &koema_comp,
        &page,
        "list item",
        "Relógio: Centro, posição 1 de 2",
        (0.5, 0.5),
    );
    let to = place(&koema_comp, &page, "label", "Ilha", (0.5, 0.5));
    assert_eq!(koema_comp.drag(&mut painel, from, to, &file), before);
    let page = koema_comp.read(&mut painel, &seen);
    assert_eq!(zone(&page, "Centro").len(), 2);
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// A bar "inteira" with a Widget in each Zona.
const ILHA_INTEIRA: &str = "[[bar]]\nname = \"desk\"\nwidth = \"full\"\nleft = [\"workspaces\"]\n\
                            center = [\"clock\"]\nright = [\"volume\", \"keyboard_layout\"]\n";

/// A bar of a long name with eight Widgets in its Centro, four of them of long names of their own.
const ILHA_MUITOS: &str = "[[bar]]\nname = \"barra do escritório com um nome bem comprido para ver onde \
                           ele corta\"\nleft = [\"workspaces\"]\ncenter = [\"window_title\", \"media\", \
                           \"volume\", \"clock\", \"titulo_do_relatorio_trimestral_de_vendas\", \
                           \"relogio_do_escritorio_de_sao_paulo\", \"midia_da_sala_de_estar\", \
                           \"volume_dos_alto_falantes_da_sala\"]\nright = [\"keyboard_layout\"]\n\n\
                           [widget.titulo_do_relatorio_trimestral_de_vendas]\ntype = \"window_title\"\n\
                           max_length = 80\n\n[widget.relogio_do_escritorio_de_sao_paulo]\ntype = \"clock\"\n\n\
                           [widget.midia_da_sala_de_estar]\ntype = \"media\"\n\n\
                           [widget.volume_dos_alto_falantes_da_sala]\ntype = \"volume\"\n";

/// Not compared: pictures of the Temas page and its bar preview, in the Painel's dark and light
/// looks, for the built-in Temas' translucent background over the preview's stage. Run with the folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_temas_page() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koema_comp, mut painel, config, seen) = open_seen("fotos-temas", polish_pictures::sample_apps);
    koema_comp.go(&mut painel, &seen, "temas");
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let output = koema_comp.outputs[0].clone();
    camera.take(&mut koema_comp.state, &output, "painel-temas-escuro");
    std::fs::write(config.join("shell.toml"), "theme = \"Koema Claro\"\n").unwrap();
    koema_comp.wait(&mut painel, Duration::from_secs(2));
    camera.take(&mut koema_comp.state, &output, "painel-temas-claro");
}

/// Takes the picture `name` of the monitor once the Painel had a moment to draw, and prints where
/// its window is, for a person to crop the pictures to it.
fn shoot(koema_comp: &mut KoemaComp, painel: &mut Painel, camera: &mut camera::Camera, name: &str) {
    shoot_after(koema_comp, painel, camera, name, 1000);
}

/// [`shoot`] after `millis`, which is the moment of a blink that the picture is of.
fn shoot_after(
    koema_comp: &mut KoemaComp,
    painel: &mut Painel,
    camera: &mut camera::Camera,
    name: &str,
    millis: u64,
) {
    koema_comp.wait(painel, Duration::from_millis(millis));
    let output = koema_comp.outputs[0].clone();
    camera.take(&mut koema_comp.state, &output, name);
    let window = koema_comp.state.space.elements().next().unwrap();
    let at = koema_comp.state.space.element_location(window).unwrap();
    let size = window.geometry().size;
    eprintln!("window {name}: {} {} {} {}", at.x, at.y, size.w, size.h);
}

/// Appearance of the pictures: the file of the accessibility and the Tema, by the name of the look.
const LOOKS: [(&str, &str, &str); 4] = [
    ("escuro", "", ""),
    ("claro", "", "theme = \"Koema Claro\"\n"),
    ("texto-grande", "[accessibility]\ntext_scale = 1.5\n", ""),
    ("alto-contraste", "[accessibility]\nhigh_contrast = true\n", ""),
];

impl KoemaComp {
    /// A click on a Widget of the preview, which does nothing but take the keyboard with the
    /// pointer, so that the ring of the keyboard goes away; the pointer then moves off it.
    fn rest(&mut self, painel: &mut Painel, seen: &Seen) {
        let page = self.read(painel, seen);
        // the second, if there is one: a click on the one that has the keyboard changes nothing
        let chips: Vec<String> = (page.all("list item").into_iter())
            .filter(|chip| chip.name.contains(", posição "))
            .map(|chip| chip.name.clone())
            .collect();
        let chip = chips.get(1).or(chips.first()).cloned();
        if let Some(chip) = chip {
            let at = self.spot(seen, &page, "list item", &chip, (0.5, 0.5));
            self.click_at(painel, at);
        }
        let width = self.state.space.elements().next().unwrap().geometry().size.w;
        let away = self.on_screen((width - 100, 75));
        let time = self.time();
        self.state.pointer_motion(away.into(), time);
        self.wait(painel, Duration::from_millis(300));
    }

    /// The wheel over the page, `notches` notches down (positive) or up.
    fn scroll_by(&mut self, painel: &mut Painel, notches: i32) {
        use smithay::{
            backend::input::{Axis, AxisSource},
            input::pointer::AxisFrame,
        };
        let at = self.on_screen((600, 500));
        let time = self.time();
        self.state.pointer_motion(at.into(), time);
        for _ in 0..notches.abs() {
            let time = self.time();
            let frame = (AxisFrame::new(time).source(AxisSource::Wheel))
                .value(Axis::Vertical, f64::from(notches.signum()) * 15.0)
                .v120(Axis::Vertical, notches.signum() * 120);
            self.state.pointer_axis(frame);
            self.wait(painel, Duration::from_millis(30));
        }
        self.wait(painel, Duration::from_millis(500));
    }

    /// A drag from `from` to `to` with a picture of each step, `prefix` and its number, in the
    /// folder `frames` of the pictures; then the button let go and some pictures of what follows.
    /// The pictures are the frames of the film of the drag.
    fn drag_with_frames(
        &mut self,
        painel: &mut Painel,
        camera: &mut camera::Camera,
        (from, to): ((f64, f64), (f64, f64)),
        prefix: &str,
    ) {
        let output = self.outputs[0].clone();
        let mut number = 0;
        let mut frame = |koema_comp: &mut KoemaComp| {
            camera.take(
                &mut koema_comp.state,
                &output,
                &format!("quadros/{prefix}-{number:03}"),
            );
            number += 1;
        };
        let time = self.time();
        self.state.pointer_motion(from.into(), time);
        self.wait(painel, Duration::from_millis(50));
        frame(self);
        let time = self.time();
        self.state.pointer_button(BTN_LEFT, ButtonState::Pressed, time);
        self.wait(painel, Duration::from_millis(50));
        frame(self);
        for step in 1..=20 {
            let t = f64::from(step) / 20.0;
            let time = self.time();
            let at = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            self.state.pointer_motion(at.into(), time);
            self.wait(painel, Duration::from_millis(40));
            frame(self);
        }
        self.wait(painel, Duration::from_millis(200));
        frame(self);
        let time = self.time();
        self.state.pointer_button(BTN_LEFT, ButtonState::Released, time);
        for _ in 0..10 {
            self.wait(painel, Duration::from_millis(100));
            frame(self);
        }
    }
}

/// A crowded Ilha, with the Widgets of the factory and a few more.
const ILHA_RICA: &str = "[[bar]]\nname = \"main\"\nleft = [\"workspaces\", \"tiling_layout\", \"tiling_control\"]\n\
                         center = [\"window_title\", \"media\"]\n\
                         right = [\"volume\", \"keyboard_layout\", \"network\", \"clock\"]\n";

/// An Ilha with the title of the window in the centre, which the factory's no longer has: its
/// preview fits the column.
const ILHA_PADRAO: &str = "[[bar]]\nname = \"main\"\nleft = [\"workspaces\"]\ncenter = [\"window_title\"]\n\
                           right = [\"volume\", \"keyboard_layout\"]\n";

/// Two bars, the second with the title and a Widget of the file's own.
const DUAS_BARRAS: &str = "[[bar]]\nname = \"mesa\"\nwidth = \"full\"\nleft = [\"workspaces\"]\n\
                           center = [\"short\"]\nright = [\"volume\", \"clock\"]\n\n\
                           [widget.short]\ntype = \"window_title\"\nmax_length = 30\n\n\
                           [[bar]]\nname = \"portatil\"\nmonitors = [{ connector = \"eDP-1\" }]\n\
                           right = [\"media\", \"clock\"]\n";

/// [`open_seen`] on a monitor of `size`, which the Painel's window opens to fit.
fn open_sized(name: &str, size: (i32, i32), prepare: impl FnOnce(&Path)) -> (KoemaComp, Painel, PathBuf, Seen) {
    let seen = Seen::start(name);
    let runtime_dir = runtime_dir(name);
    let config = runtime_dir.join("config/koema");
    std::fs::create_dir_all(&config).unwrap();
    prepare(&runtime_dir);
    let log = runtime_dir.join("painel.log");
    let mut koema_comp = KoemaComp::new();
    let output = koema_comp.outputs[0].clone();
    koema_comp.state.resize_output(&output, size.into());
    koema_comp.state.window_mode = true;
    let mut painel = painel(&mut koema_comp, &runtime_dir, &config, &log, true, Some(&seen));
    koema_comp.run_until(&mut painel, &log, "the Painel's window with the keyboard", |k| {
        k.a_window_has_the_keyboard()
    });
    koema_comp.wait(&mut painel, Duration::from_secs(2));
    (koema_comp, painel, config, seen)
}

/// The real Koema Shell, started beside the Painel on the same Koema Comp and the same configuration
/// folder, so that what the Painel writes to `island.toml` is what the Ilha on the screen follows.
/// It is the `koema-shell` Cargo built before, in the tests' build (`cargo build -p koema-shell
/// --features test-server`): this package builds only its own program. Everything it reads is in the
/// runtime folder, never the machine's, which only that build does: another one is refused.
fn shell_beside(runtime_dir: &Path) -> ShellSupervisor {
    let program = Path::new(env!("CARGO_BIN_EXE_koema-painel")).with_file_name("koema-shell");
    let for_tests = Command::new("grep").args(["-a", "-q", "KOEMA_RFKILL"]).arg(&program).status().unwrap();
    assert!(
        for_tests.success(),
        "{} is not built for the tests: run `cargo build -p koema-shell --features test-server` first",
        program.display()
    );
    let mut args: Vec<String> = ["WAYLAND_DISPLAY", "DISPLAY", "GDK_BACKEND", "GSK_RENDERER"]
        .iter()
        .flat_map(|var| ["-u".to_owned(), var.to_string()])
        .collect();
    let at = |name: &str| runtime_dir.join(name).display().to_string();
    // stands for `pw-dump`: a graph with no camera that goes on being written, so that the Shell does not
    // take it for a hung one, until the Shell goes
    executable_file::write_executable(
        at("pw-dump"),
        "#!/bin/sh\nwhile printf '[\\n]\\n'; do sleep 2; done\n",
    );
    args.extend([
        format!("XDG_RUNTIME_DIR={}", runtime_dir.display()),
        // an address that leads nowhere: never the user's session bus, nor the machine's
        format!("DBUS_SESSION_BUS_ADDRESS=unix:path={}", at("no-bus")),
        format!(
            "DBUS_SYSTEM_BUS_ADDRESS={}",
            seen::private_bus::system_address(runtime_dir)
        ),
        // nothing of this machine's: no backlight, no `ddcutil`, no CUPS, no processor or network
        // numbers, no radio, no sound server
        format!("KOEMA_BACKLIGHT_DIR={}", at("backlight")),
        format!("KOEMA_DDCUTIL={}", at("ddcutil/ddcutil")),
        format!("KOEMA_PROGRAMS={}", at("bin")),
        format!("KOEMA_PW_DUMP={}", at("pw-dump")),
        format!("KOEMA_CUPS_SOCKET={}", at("no-cups.sock")),
        format!("KOEMA_USAGE_ROOT={}", at("usage")),
        format!("KOEMA_BOOTTIME_SKEW={}", at("boottime-skew")),
        format!("KOEMA_RFKILL={}", at("rfkill")),
        format!("KOEMA_POLKIT_HELPER={}", at("polkit-helper")),
        // the weather of the factory Ilha asks a port nobody listens on, never the service, and
        // keeps its forecast here, never in the user's cache
        "KOEMA_WEATHER_SERVER=http://127.0.0.1:9".to_owned(),
        format!("KOEMA_WEATHER_CACHE={}", at("weather-cache.json")),
        format!(
            "PULSE_SERVER={}",
            private_sound::address(runtime_dir.file_name().unwrap().to_str().unwrap())
        ),
        format!("XDG_CONFIG_HOME={}", at("config")),
        // nor the settings of the session the tests run in (GTK takes its icon theme from the folders of `XDG_CONFIG_DIRS`)
        format!("XDG_CONFIG_DIRS={}", at("config-dirs")),
        format!("XDG_DATA_HOME={}", at("data")),
        format!("HOME={}", at("home")),
        format!(
            "XDG_CACHE_HOME={}",
            Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache").display()
        ),
        format!("XDG_STATE_HOME={}", at("home/.local/state")),
        "LC_ALL=C.UTF-8".to_owned(),
        "GSETTINGS_BACKEND=memory".to_owned(),
        "XDG_CURRENT_DESKTOP=Koema".to_owned(),
    ]);
    // the accessibility bus it is seen by, where a test writes its address
    match std::fs::read_to_string(runtime_dir.join("shell-seen")) {
        Ok(at) => args.extend(["GTK_A11Y=atspi".to_owned(), format!("AT_SPI_BUS_ADDRESS={at}")]),
        Err(_) => args.push("GTK_A11Y=none".to_owned()),
    }
    // the time the calendar takes for now, where a test writes it: the Ilha's and the Painel's alike
    if let Ok(at) = std::fs::read_to_string(runtime_dir.join("calendar-now")) {
        args.push(format!("KOEMA_CALENDAR_NOW={}", at.trim()));
    }
    args.push(program.display().to_string());
    let policy = RestartPolicy {
        delay: Duration::from_millis(100),
        max_failures: 3,
        window: Duration::from_secs(60),
    };
    ShellSupervisor::new("env".into(), args.into_iter().map(Into::into).collect(), policy)
}

/// A shell beside the Painel on `koema-comp`, and runs Koema Comp until the Ilha is on the screen with
/// `widgets` Widgets of the file in it and the Painel has the keyboard again.
fn with_the_real_ilha(koema_comp: &mut KoemaComp, painel: &mut Painel, config: &Path, log: &Path) {
    use smithay::desktop::layer_map_for_output;
    // no pinned app of this machine's, no alternador to move the bar
    koema_shell::pinned::write(config, &[]).unwrap();
    painel.shell = Some(shell_beside(config.parent().unwrap().parent().unwrap()));
    let output = koema_comp.outputs[0].clone();
    koema_comp.run_until(painel, log, "the Ilha on the screen", |_| {
        let map = layer_map_for_output(&output);
        map.layers().any(|layer| {
            layer.namespace() == "koema-island"
                && map.layer_geometry(layer).is_some_and(|g| !g.size.is_empty())
        })
    });
    // the window under the Ilha, as a person's own window would be: the Ilha reserves its room
    let window = koema_comp.state.space.elements().next().unwrap().clone();
    koema_comp.state.space.map_element(window, (400, 64), false);
    koema_comp.wait(painel, Duration::from_secs(3));
}

/// Not compared: pictures of the Ilha page beside the real Ilha at the top of the screen, which
/// changes as the page writes: a Widget switched on and off, one dragged to another place, and the
/// frames of that drag in `quadros/`; the whole monitor each time. Needs `cargo build -p
/// koema-shell --features test-server`. Run with the folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_galeria_with_the_real_ilha() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let pictures = PathBuf::from(std::env::var_os("KOEMA_PICTURES").unwrap());
    std::fs::create_dir_all(pictures.join("quadros")).unwrap();
    for (look, shell) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
        let (mut koema_comp, mut painel, config, seen) =
            open_seen(&format!("fotos-ilha-real-{look}"), |runtime_dir| {
                std::fs::write(runtime_dir.join("config/koema/island.toml"), ILHA_PADRAO).unwrap();
                std::fs::write(runtime_dir.join("config/koema/shell.toml"), shell).unwrap();
            });
        let file = config.join("island.toml");
        let log = config.parent().unwrap().parent().unwrap().join("painel.log");
        with_the_real_ilha(&mut koema_comp, &mut painel, &config, &log);
        let shot = |koema_comp: &mut KoemaComp, painel: &mut Painel, camera: &mut camera::Camera, what: &str| {
            shoot(koema_comp, painel, camera, &format!("real-{look}-{what}"));
        };
        koema_comp.go(&mut painel, &seen, "ilha");
        koema_comp.rest(&mut painel, &seen);
        shot(&mut koema_comp, &mut painel, &mut camera, "antes");
        // the clock on: the Ilha on the screen grows by it
        koema_comp.tab_to(&mut painel, &seen, "switch", "Relógio");
        koema_comp.press(&mut painel, &[], &[SPACE], &file);
        koema_comp.wait(&mut painel, Duration::from_secs(3));
        shot(&mut koema_comp, &mut painel, &mut camera, "relogio-ligado");
        koema_comp.press(&mut painel, &[], &[SPACE], &file);
        koema_comp.wait(&mut painel, Duration::from_secs(3));
        shot(&mut koema_comp, &mut painel, &mut camera, "relogio-desligado");
        // the calendar and the timer: two Widgets of the new ones
        koema_comp.tab_to(&mut painel, &seen, "switch", "Calendário");
        koema_comp.press(&mut painel, &[], &[SPACE], &file);
        koema_comp.tab_to(&mut painel, &seen, "switch", "Timer e cronômetro");
        koema_comp.press(&mut painel, &[], &[SPACE], &file);
        koema_comp.wait(&mut painel, Duration::from_secs(3));
        shot(&mut koema_comp, &mut painel, &mut camera, "calendario-e-timer");
        // the calendar dragged to before the title: the real Ilha follows the drop
        koema_comp.scroll_by(&mut painel, -80);
        koema_comp.rest(&mut painel, &seen);
        let page = koema_comp.read(&mut painel, &seen);
        let from = koema_comp.spot(
            &seen,
            &page,
            "list item",
            "Calendário: Direita, posição 3 de 4",
            (0.5, 0.5),
        );
        let to = koema_comp.spot(
            &seen,
            &page,
            "list item",
            "Título da janela ativa: Centro, posição 1 de 1",
            (0.25, 0.5),
        );
        koema_comp.drag_with_frames(&mut painel, &mut camera, (from, to), &format!("ilha-real-{look}"));
        koema_comp.wait(&mut painel, Duration::from_secs(3));
        shot(&mut koema_comp, &mut painel, &mut camera, "arrasto-solto");
        assert_eq!(painel.ended, None);
    }
}

/// Not compared: the Ilha page with the factory's Ilha, scrolled to the row of the weather, which is
/// on there, in the four looks. Run with the folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_galeria_at_the_weather_row() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koema_comp, mut painel, config, seen) = open_seen("fotos-galeria-clima", |_| {});
    koema_comp.go(&mut painel, &seen, "ilha");
    for (look, accessibility, shell) in LOOKS {
        std::fs::write(config.join("appearance.toml"), accessibility).unwrap();
        std::fs::write(config.join("shell.toml"), shell).unwrap();
        koema_comp.wait(&mut painel, Duration::from_secs(2));
        koema_comp.rest(&mut painel, &seen);
        koema_comp.tab_to(&mut painel, &seen, "switch", "Clima");
        // the row whole, above the edge of the window
        koema_comp.scroll_by(&mut painel, 4);
        shoot(
            &mut koema_comp,
            &mut painel,
            &mut camera,
            &format!("galeria-{look}-clima"),
        );
        koema_comp.scroll_by(&mut painel, -80);
    }
}

/// Not compared: pictures of the Ilha page at rest and scrolled, in the Tema escuro and claro, with the
/// text at 1.5 and in alto contraste, with the default Ilha and with a crowded one whose preview
/// is wider than its column; and the window at 1120 x 700 and maximised. Run with the folder for
/// the PNGs in `KOEMA_PICTURES`; each window's place is printed.
#[test]
#[ignore]
fn pictures_of_the_galeria_at_rest() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koema_comp, mut painel, config, seen) = open_seen("fotos-galeria-repouso", |_| {});
    koema_comp.go(&mut painel, &seen, "ilha");
    for (look, accessibility, shell) in LOOKS {
        std::fs::write(config.join("appearance.toml"), accessibility).unwrap();
        std::fs::write(config.join("shell.toml"), shell).unwrap();
        koema_comp.wait(&mut painel, Duration::from_secs(2));
        koema_comp.rest(&mut painel, &seen);
        koema_comp.scroll_by(&mut painel, -80);
        shoot(
            &mut koema_comp,
            &mut painel,
            &mut camera,
            &format!("galeria-{look}-topo"),
        );
        koema_comp.scroll_by(&mut painel, 14);
        shoot(
            &mut koema_comp,
            &mut painel,
            &mut camera,
            &format!("galeria-{look}-rolada"),
        );
        koema_comp.scroll_by(&mut painel, 80);
        shoot(
            &mut koema_comp,
            &mut painel,
            &mut camera,
            &format!("galeria-{look}-fim"),
        );
        koema_comp.scroll_by(&mut painel, -80);
        // the ring of the keyboard on each kind of control, with the text at 1.5 and in alto contraste
        if look == "texto-grande" || look == "alto-contraste" {
            // the title on, for its gear
            std::fs::write(config.join("island.toml"), ILHA_PADRAO).unwrap();
            koema_comp.wait(&mut painel, Duration::from_secs(2));
            koema_comp.go(&mut painel, &seen, "ilha");
            shoot(
                &mut koema_comp,
                &mut painel,
                &mut camera,
                &format!("galeria-{look}-foco-widget"),
            );
            koema_comp.tab_to(&mut painel, &seen, "switch", "Mídia");
            shoot(
                &mut koema_comp,
                &mut painel,
                &mut camera,
                &format!("galeria-{look}-foco-interruptor"),
            );
            koema_comp.back_to(
                &mut painel,
                &seen,
                "toggle button",
                "Opções: Título da janela ativa",
            );
            koema_comp.type_key(&mut painel, SPACE);
            koema_comp.until(&mut painel, &seen, "the letters", |page| {
                page.find("spin button", "Letras do título").is_some()
            });
            shoot(
                &mut koema_comp,
                &mut painel,
                &mut camera,
                &format!("galeria-{look}-foco-engrenagem"),
            );
            koema_comp.tab_to(&mut painel, &seen, "spin button", "Letras do título");
            shoot(
                &mut koema_comp,
                &mut painel,
                &mut camera,
                &format!("galeria-{look}-foco-campo"),
            );
            // the gear closed again, as the next look finds it
            koema_comp.back_to(
                &mut painel,
                &seen,
                "toggle button",
                "Opções: Título da janela ativa",
            );
            koema_comp.type_key(&mut painel, SPACE);
            koema_comp.until(&mut painel, &seen, "the letters closed", |page| {
                page.find("spin button", "Letras do título").is_none()
            });
            koema_comp.go(&mut painel, &seen, "barras da ilha");
            shoot(
                &mut koema_comp,
                &mut painel,
                &mut camera,
                &format!("galeria-{look}-foco-barras"),
            );
            // back to the top of the page and to the factory's Ilha, as the next look finds it
            std::fs::remove_file(config.join("island.toml")).unwrap();
            koema_comp.wait(&mut painel, Duration::from_secs(2));
            koema_comp.go(&mut painel, &seen, "ilha");
            koema_comp.scroll_by(&mut painel, -80);
        }
    }
    drop(painel);

    // a crowded Ilha: the preview is wider than the column, and scrolls inside its frame
    let (mut koema_comp, mut painel, _, seen) = open_seen("fotos-galeria-cheia", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), ILHA_MUITOS).unwrap();
    });
    koema_comp.go(&mut painel, &seen, "ilha");
    koema_comp.rest(&mut painel, &seen);
    shoot(&mut koema_comp, &mut painel, &mut camera, "galeria-cheia-topo");
    drop(painel);

    // a bar as wide as the monitor, a Widget in each Zona
    let (mut koema_comp, mut painel, _, seen) = open_seen("fotos-galeria-inteira", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), ILHA_INTEIRA).unwrap();
    });
    koema_comp.go(&mut painel, &seen, "ilha");
    koema_comp.rest(&mut painel, &seen);
    shoot(&mut koema_comp, &mut painel, &mut camera, "galeria-inteira-topo");
    drop(painel);

    // the window as it opens on a monitor of 1280 x 800 (1094 x 633) and on one of 1920 x 1080
    // (1280 x 885), and maximised on the second
    let (mut koema_comp, mut painel, _, seen) = open_sized("fotos-galeria-pequena", (1280, 800), |_| {});
    koema_comp.go(&mut painel, &seen, "ilha");
    koema_comp.rest(&mut painel, &seen);
    shoot(&mut koema_comp, &mut painel, &mut camera, "galeria-1280x800-topo");
    koema_comp.scroll_by(&mut painel, 14);
    shoot(&mut koema_comp, &mut painel, &mut camera, "galeria-1280x800-rolada");
    koema_comp.scroll_by(&mut painel, 80);
    shoot(&mut koema_comp, &mut painel, &mut camera, "galeria-1280x800-fim");
    drop(painel);
    let (mut koema_comp, mut painel, _, seen) = open_seen("fotos-galeria-grande", |_| {});
    koema_comp.go(&mut painel, &seen, "ilha");
    koema_comp.rest(&mut painel, &seen);
    shoot(&mut koema_comp, &mut painel, &mut camera, "galeria-1920x1080-topo");
    koema_comp.scroll_by(&mut painel, 14);
    shoot(&mut koema_comp, &mut painel, &mut camera, "galeria-1920x1080-rolada");
    koema_comp.scroll_by(&mut painel, 80);
    shoot(&mut koema_comp, &mut painel, &mut camera, "galeria-1920x1080-fim");
    koema_comp.scroll_by(&mut painel, -80);
    koema_comp.chord(&mut painel, &[ALT, UP]);
    koema_comp.wait(&mut painel, Duration::from_secs(2));
    koema_comp.rest(&mut painel, &seen);
    shoot(&mut koema_comp, &mut painel, &mut camera, "galeria-maximizada-topo");
}

/// Not compared: pictures of the Ilha page in use: the keyboard's ring on each kind of control, the
/// order changed from the keyboard, a Widget switched off and on, the gear open, a Widget dragged
/// (a picture for each step of the drag, in `quadros/`, for the film), the bars' section with one
/// bar and with two; in the Tema escuro and claro. Run with the folder for the PNGs in
/// `KOEMA_PICTURES`; each window's place is printed.
#[test]
#[ignore]
fn pictures_of_the_galeria_in_use() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let pictures = PathBuf::from(std::env::var_os("KOEMA_PICTURES").unwrap());
    std::fs::create_dir_all(pictures.join("quadros")).unwrap();
    for (look, shell) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
        let (mut koema_comp, mut painel, config, seen) =
            open_seen(&format!("fotos-galeria-uso-{look}"), |runtime_dir| {
                std::fs::write(runtime_dir.join("config/koema/island.toml"), ILHA_RICA).unwrap();
                std::fs::write(runtime_dir.join("config/koema/shell.toml"), shell).unwrap();
            });
        let file = config.join("island.toml");
        let shot = |koema_comp: &mut KoemaComp, painel: &mut Painel, camera: &mut camera::Camera, what: &str| {
            shoot(koema_comp, painel, camera, &format!("uso-{look}-{what}"));
        };
        koema_comp.go(&mut painel, &seen, "ilha");
        // the ring on the first Widget of the preview, which the search leaves the keyboard on
        shot(&mut koema_comp, &mut painel, &mut camera, "foco-widget");

        // the order changed from the keyboard: the volume goes after the next Widget, and the ring
        // follows it
        koema_comp.tab_to(&mut painel, &seen, "list item", "Volume: Direita, posição 1 de 4");
        shot(&mut koema_comp, &mut painel, &mut camera, "ordem-antes");
        koema_comp.press(&mut painel, &[], &[ALT, RIGHT], &file);
        koema_comp.until(&mut painel, &seen, "the volume moved", |page| {
            page.find("list item", "Volume: Direita, posição 2 de 4")
                .is_some_and(|chip| chip.focused)
        });
        shot(&mut koema_comp, &mut painel, &mut camera, "ordem-depois");
        koema_comp.press(&mut painel, &[], &[ALT, LEFT], &file);
        koema_comp.until(&mut painel, &seen, "the volume back", |page| {
            page.find("list item", "Volume: Direita, posição 1 de 4")
                .is_some_and(|chip| chip.focused)
        });

        // a switch, off and on: the preview follows
        koema_comp.tab_to(&mut painel, &seen, "switch", "Mídia");
        shot(&mut koema_comp, &mut painel, &mut camera, "foco-interruptor");
        koema_comp.press(&mut painel, &[], &[SPACE], &file);
        koema_comp.until(&mut painel, &seen, "the media off", |page| {
            page.find("switch", "Mídia").is_some_and(|media| !media.chosen)
        });
        koema_comp.scroll_by(&mut painel, -80);
        shot(&mut koema_comp, &mut painel, &mut camera, "midia-desligada");
        koema_comp.tab_to(&mut painel, &seen, "switch", "Mídia");
        koema_comp.press(&mut painel, &[], &[SPACE], &file);
        koema_comp.until(&mut painel, &seen, "the media on", |page| {
            page.find("switch", "Mídia").is_some_and(|media| media.chosen)
        });
        koema_comp.scroll_by(&mut painel, -80);
        shot(&mut koema_comp, &mut painel, &mut camera, "midia-ligada");

        // the gear of the title and the Tiling's three buttons
        koema_comp.back_to(
            &mut painel,
            &seen,
            "toggle button",
            "Opções: Título da janela ativa",
        );
        shot(&mut koema_comp, &mut painel, &mut camera, "foco-engrenagem");
        koema_comp.type_key(&mut painel, SPACE);
        koema_comp.until(&mut painel, &seen, "the letters", |page| {
            page.find("spin button", "Letras do título").is_some()
        });
        koema_comp.tab_to(&mut painel, &seen, "spin button", "Letras do título");
        shot(&mut koema_comp, &mut painel, &mut camera, "engrenagem-titulo");
        koema_comp.tab_to(&mut painel, &seen, "toggle button", "Opções: Controle do Tiling");
        koema_comp.type_key(&mut painel, SPACE);
        koema_comp.until(&mut painel, &seen, "the buttons", |page| {
            page.find("switch", "Botão do monóculo").is_some()
        });
        koema_comp.tab_to(&mut painel, &seen, "switch", "Botão do monóculo");
        shot(&mut koema_comp, &mut painel, &mut camera, "engrenagem-tiling");
        // the same Widget turned off: the gear goes dim, the options close
        koema_comp.back_to(&mut painel, &seen, "switch", "Controle do Tiling");
        koema_comp.press(&mut painel, &[], &[SPACE], &file);
        koema_comp.until(&mut painel, &seen, "the Tiling's buttons off", |page| {
            page.find("switch", "Botão do monóculo").is_none()
        });
        shot(&mut koema_comp, &mut painel, &mut camera, "engrenagem-apagada");

        drop(painel);

        // the drag, on the Ilha that fits the column: the layout of the keyboard to before the title,
        // picture by picture, and what the drop leaves
        let (mut koema_comp, mut painel, _, seen) =
            open_seen(&format!("fotos-galeria-arrasto-{look}"), |runtime_dir| {
                std::fs::write(runtime_dir.join("config/koema/island.toml"), ILHA_PADRAO).unwrap();
                std::fs::write(runtime_dir.join("config/koema/shell.toml"), shell).unwrap();
            });
        koema_comp.go(&mut painel, &seen, "ilha");
        koema_comp.rest(&mut painel, &seen);
        let page = koema_comp.read(&mut painel, &seen);
        let from = koema_comp.spot(
            &seen,
            &page,
            "list item",
            "Layout do teclado: Direita, posição 2 de 2",
            (0.5, 0.5),
        );
        let to = koema_comp.spot(
            &seen,
            &page,
            "list item",
            "Título da janela ativa: Centro, posição 1 de 1",
            (0.25, 0.5),
        );
        koema_comp.drag_with_frames(&mut painel, &mut camera, (from, to), &format!("arrasto-{look}"));
        koema_comp.until(&mut painel, &seen, "the layout in the centre", |page| {
            page.find("list item", "Layout do teclado: Centro, posição 1 de 2")
                .is_some()
        });
        koema_comp.rest(&mut painel, &seen);
        shoot(
            &mut koema_comp,
            &mut painel,
            &mut camera,
            &format!("uso-{look}-arrasto-solto"),
        );
        drop(painel);

        // the bars' section
        let (mut koema_comp, mut painel, _, seen) =
            open_seen(&format!("fotos-galeria-barra-{look}"), |runtime_dir| {
                std::fs::write(runtime_dir.join("config/koema/island.toml"), ILHA_PADRAO).unwrap();
                std::fs::write(runtime_dir.join("config/koema/shell.toml"), shell).unwrap();
            });
        koema_comp.go(&mut painel, &seen, "barras da ilha");
        shot(&mut koema_comp, &mut painel, &mut camera, "barras-uma");
        drop(painel);

        // two bars: the choice of which one the Galeria is for, and the ring on each kind of control
        let (mut koema_comp, mut painel, _, seen) =
            open_seen(&format!("fotos-galeria-barras-{look}"), |runtime_dir| {
                std::fs::write(runtime_dir.join("config/koema/island.toml"), DUAS_BARRAS).unwrap();
                std::fs::write(runtime_dir.join("config/koema/shell.toml"), shell).unwrap();
            });
        let shot = |koema_comp: &mut KoemaComp, painel: &mut Painel, camera: &mut camera::Camera, what: &str| {
            shoot(koema_comp, painel, camera, &format!("barras-{look}-{what}"));
        };
        koema_comp.go(&mut painel, &seen, "ilha");
        koema_comp.rest(&mut painel, &seen);
        shot(&mut koema_comp, &mut painel, &mut camera, "duas-topo");
        koema_comp.tab_to(&mut painel, &seen, "toggle button", "mesa");
        shot(&mut koema_comp, &mut painel, &mut camera, "foco-seletor");
        koema_comp.go(&mut painel, &seen, "barras da ilha");
        shot(&mut koema_comp, &mut painel, &mut camera, "foco-nome");
        for (role, name, what) in [
            ("button", "Tirar a barra", "foco-tirar"),
            ("toggle button", "Inteira", "foco-largura"),
            ("checkbox", "Koema Headless", "foco-monitor"),
        ] {
            koema_comp.tab_to(&mut painel, &seen, role, name);
            shot(&mut koema_comp, &mut painel, &mut camera, what);
        }
    }
}

/// Not compared: pictures of the Efeitos de Fundo and Animações pages in the Painel's
/// dark and light looks, in its own window and maximised on a monitor 700 px wide, with the
/// sidebar of icons only; Efeitos de Fundo under Automático with the level Koema Comp chose. Run
/// with the folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_efeitos_and_animacoes_pages() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let mut picture = |koema_comp: &mut KoemaComp, painel: &mut Painel, name: &str| {
        koema_comp.wait(painel, Duration::from_secs(1));
        let output = koema_comp.outputs[0].clone();
        camera.take(&mut koema_comp.state, &output, name);
    };
    let (mut koema_comp, mut painel, config, seen) = open_seen("fotos-efeitos", |_| {});
    koema_comp.state.renderer = Some("llvmpipe (LLVM 21.1.8, 256 bits)".to_owned());
    koema_comp.state.quality = koema_config::koema_comp::Level::Low;
    // both pages, the dark look then the light, as wide and as narrow
    let pages = |koema_comp: &mut KoemaComp,
                 painel: &mut Painel,
                 picture: &mut dyn FnMut(&mut KoemaComp, &mut Painel, &str),
                 width: &str| {
        for (scheme, file) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
            std::fs::write(config.join("shell.toml"), file).unwrap();
            koema_comp.go(painel, &seen, "qualidade dos efeitos");
            koema_comp.until(painel, &seen, "the level Koema Comp chose", |page| {
                ends_with(page, "pelo programa llvmpipe (LLVM 21.1.8, 256 bits).")
            });
            picture(koema_comp, painel, &format!("painel-efeitos-{scheme}-{width}"));
            koema_comp.go(painel, &seen, "nivel das animacoes");
            picture(koema_comp, painel, &format!("painel-animacoes-{scheme}-{width}"));
        }
    };
    pages(&mut koema_comp, &mut painel, &mut picture, "larga");
    koema_comp.narrow(&mut painel);
    pages(&mut koema_comp, &mut painel, &mut picture, "estreita");
}

/// Not compared: pictures of the Barra de Tarefas page in the
/// Painel's dark and light looks, in its own window and maximised on a monitor 700 px wide, with
/// the alternador, the alignment and the size, and the sample bar at its largest. Run with the
/// folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_barra_de_tarefas_page() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koema_comp, mut painel, config, seen) = open_seen("fotos-barra", polish_pictures::sample_apps);
    save(&config.join("shell.toml"), "taskbar_size = \"large\"\n");
    for width in ["larga", "estreita"] {
        if width == "estreita" {
            koema_comp.narrow(&mut painel);
        }
        for (scheme, look) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
            std::fs::write(config.join("shell.toml"), look).unwrap();
            koema_comp.go(&mut painel, &seen, "alinhamento");
            koema_comp.wait(&mut painel, Duration::from_secs(1));
            let output = koema_comp.outputs[0].clone();
            let name = format!("painel-barra-{scheme}-{width}");
            camera.take(&mut koema_comp.state, &output, &name);
        }
    }
}

/// Not compared: pictures of the Tiling page in the Painel's dark and light
/// looks, in its own window and maximised on a monitor 700 px wide, with the defaults and with
/// the room and the border at their widest; and its rules with the window that edits one
///. Run with the folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_tiling_page() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koema_comp, mut painel, config, seen) = open_seen("fotos-tiling", |_| {});
    let widest = "[tiling]\ngap = 100\nmargin = 100\nborder_width = 16\n";
    for width in ["larga", "estreita"] {
        if width == "estreita" {
            koema_comp.narrow(&mut painel);
        }
        for (scheme, look) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
            std::fs::write(config.join("shell.toml"), look).unwrap();
            for (room, file) in [("padrao", ""), ("maximo", widest)] {
                save(&config.join("koema-comp.toml"), file);
                koema_comp.go(&mut painel, &seen, "layout padrao");
                koema_comp.wait(&mut painel, Duration::from_secs(1));
                let output = koema_comp.outputs[0].clone();
                let name = format!("painel-tiling-{scheme}-{width}-{room}");
                camera.take(&mut koema_comp.state, &output, &name);
            }
        }
    }
    // the rules, one of them wrong, and the window that edits one, in the narrow window
    let rules = "[[tiling.rules]]\napp_id = \"org.gnome.Calculator\"\naction = \"float\"\n\
                 [[tiling.rules]]\napp_id = { starts_with = \"org.kde\" }\ntitle = { regex = \"(\" }\n\
                 action = \"ignore\"\nworkspace = 2\n";
    save(&config.join("koema-comp.toml"), rules);
    koema_comp.go(&mut painel, &seen, "regras por aplicativo");
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let output = koema_comp.outputs[0].clone();
    camera.take(&mut koema_comp.state, &output, "painel-tiling-regras");
    // the keyboard is on the first rule's Mover para baixo: its Editar is the next
    koema_comp.chord(&mut painel, &[TAB]);
    koema_comp.wait(&mut painel, Duration::from_millis(300));
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    camera.take(&mut koema_comp.state, &output, "painel-tiling-regra-janela");
}

/// A fake NetworkManager on the Painel's system bus, both gone with the test.
struct FakeNetwork {
    nm: private_nm::Nm,
    // last: the bus outlives the service on it
    _bus: seen::private_bus::Bus,
}

/// [`open_seen`] with the Painel's system bus started in its runtime folder and a fake
/// NetworkManager on it (see `Nm::start` for the arguments), before the Painel starts.
fn open_network(
    name: &str,
    wifi: Option<bool>,
    wired: bool,
    aps: Vec<private_objects::Interfaces>,
    saved: &[(&[u8], bool)],
) -> (KoemaComp, Painel, PathBuf, Seen, FakeNetwork) {
    let mut fake = None;
    let (koema_comp, painel, config, seen) = open_seen(name, |runtime_dir| {
        let bus = seen::private_bus::Bus::system(runtime_dir);
        let nm = private_nm::Nm::start(&bus.address, wifi, wired, aps, saved);
        fake = Some(FakeNetwork { nm, _bus: bus });
    });
    (koema_comp, painel, config, seen, fake.unwrap())
}

impl KoemaComp {
    /// The Rede page, chosen by the search, once it shows the Wi-Fi's switch.
    fn rede(&mut self, painel: &mut Painel, seen: &Seen) -> seen::Screen {
        self.go(painel, seen, "rede");
        self.until(painel, seen, "the Rede page", |page| {
            page.find("switch", "Wi-Fi").is_some()
        })
    }
}

/// What the Painel's log has: its standard error, which a test sets aside.
fn log_of(config: &Path) -> String {
    let log = config.parent().unwrap().parent().unwrap().join("painel.log");
    std::fs::read_to_string(log).unwrap_or_default()
}

/// The Painel the tests start is on the system bus of its test and nowhere
/// else, so no test reaches the NetworkManager of the machine that runs it; without a bus
/// started, the Rede page says the service is absent, dims its two cards and the switch.
#[test]
fn the_painel_started_by_the_tests_is_not_on_the_machines_system_bus() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("rede-sem-barramento", |_| {});
    let environ = std::fs::read(format!("/proc/{}/environ", painel.child.id())).unwrap();
    let runtime_dir = config.parent().unwrap().parent().unwrap();
    let address = (environ.split(|&b| b == 0))
        .find_map(|var| var.strip_prefix(b"DBUS_SYSTEM_BUS_ADDRESS="))
        .map(|value| String::from_utf8_lossy(value).into_owned());
    assert_eq!(address, Some(seen::private_bus::system_address(runtime_dir)));
    assert!(
        runtime_dir.join("system-bus").symlink_metadata().is_err(),
        "nobody listens there"
    );

    let absent = "O serviço de rede não está rodando";
    koema_comp.rede(&mut painel, &seen);
    // every line of the page is out of reach for it: said once, under the title
    let page = koema_comp.until(&mut painel, &seen, "the service absent, said once", |page| {
        page.all("label")
            .iter()
            .filter(|label| label.name == absent)
            .count()
            == 1
    });
    assert!(
        !page.find("switch", "Wi-Fi").unwrap().sensitive,
        "{}",
        page.dump()
    );
    assert_eq!(painel.ended, None);
}

/// The Rede page against a fake NetworkManager: the networks show once each,
/// as plain text, with the signal and the lock; a click connects and a click on the one in use
/// leaves it; a failure is shown; what would ask an administrator's password is dimmed and says
/// why; the switch switches; NetworkManager leaving and coming back is followed, and the cable
/// with it.
#[test]
fn the_rede_page_follows_networkmanager_connects_a_network_and_switches_the_wifi() {
    use private_nm::{Connect, ap};
    let mut aps = vec![ap(b"Casa", 70, true), ap(b"<b>Mercado</b>", 60, false)];
    let many: Vec<String> = (0..40).map(|n| format!("Rede {n:02}")).collect();
    aps.extend(many.iter().map(|name| ap(name.as_bytes(), 35, true)));
    let (mut koema_comp, mut painel, _, seen, fake) =
        open_network("rede", Some(true), false, aps, &[(b"Casa", true)]);
    let nm = &fake.nm;
    let calls = |method: &str| {
        (nm.service.calls().iter())
            .filter(|call| call.ends_with(&format!(" {method}")))
            .count()
    };
    koema_comp.rede(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the networks, free to click", |page| {
        page.find("button", "Casa").is_some_and(|casa| casa.sensitive)
            && page.find("button", "Rede 39").is_some()
            && page.says("Desconectado")
            && page.says("Sem conexão")
    });
    assert!(page.says("Sistema"), "the group of the page");
    let switch = |page: &seen::Screen| page.find("switch", "Wi-Fi").cloned().expect("the switch");
    assert!(switch(&page).chosen && switch(&page).sensitive, "{}", page.dump());
    assert_eq!(
        seen.description(page.find("button", "Casa").unwrap()),
        "com senha"
    );
    // a name is bytes from the air: text, never markup
    let mercado = page
        .find("button", "<b>Mercado</b>")
        .expect("the network, by its name as text");
    assert_eq!(seen.description(mercado), "");
    koema_comp.until(&mut painel, &seen, "one search asked", |_| {
        calls("RequestScan") == 1
    });

    // a click connects: connecting for a while, then connected
    nm.script.lock().unwrap().connect = Connect::Waits;
    seen.click(page.find("button", "Casa").unwrap());
    koema_comp.until(&mut painel, &seen, "connecting", |page| {
        (page.find("button", "Casa")).is_some_and(|casa| seen.description(casa) == "Conectando…. com senha")
            && page.says("Conectando a Casa…")
    });
    nm.script.lock().unwrap().connect = Connect::Works;
    let page = koema_comp.until(&mut painel, &seen, "connected", |page| {
        (page.find("button", "Casa")).is_some_and(|casa| seen.description(casa) == "Conectada. com senha")
            && page.says("Conectado a Casa")
    });
    // a click on the one in use leaves it
    seen.click(page.find("button", "Casa").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "left", |page| page.says("Sem conexão"));
    assert_eq!(calls("Disconnect"), 1);
    // one that fails says so
    nm.script.lock().unwrap().connect = Connect::Fails;
    seen.click(page.find("button", "Casa").unwrap());
    koema_comp.until(&mut painel, &seen, "the failure", |page| {
        page.says("Não foi possível conectar a Casa")
    });
    nm.script.lock().unwrap().connect = Connect::Works;

    // what would ask an administrator's password is dimmed and says why
    let needs_password = "Esta ação pede a senha de administrador";
    nm.permissions_change(Some("auth"));
    let page = koema_comp.until(&mut painel, &seen, "dimmed", |page| {
        !switch(page).sensitive && page.says(needs_password)
    });
    assert_eq!(seen.description(&switch(&page)), needs_password);
    let casa = page.find("button", "Casa").expect("still listed");
    assert!(!casa.sensitive);
    assert_eq!(seen.description(casa), format!("com senha. {needs_password}"));
    nm.permissions_change(Some("yes"));
    let page = koema_comp.until(&mut painel, &seen, "free again", |page| {
        switch(page).sensitive && !page.says(needs_password)
    });

    // switched off: NetworkManager is asked, the networks go
    seen.click(&switch(&page));
    koema_comp.until(&mut painel, &seen, "off, without the networks", |page| {
        !nm.wifi_enabled() && page.says("Desligado") && page.find("button", "Casa").is_none()
    });
    // and on again with the keyboard, which the search brings to the page's first control
    koema_comp.rede(&mut painel, &seen);
    koema_comp.focus_on(&mut painel, &seen, "Wi-Fi");
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.until(&mut painel, &seen, "on again", |page| {
        nm.wifi_enabled() && page.find("button", "Casa").is_some()
    });

    // NetworkManager goes with the page open: dimmed, the page saying so once; and comes back, on a cable
    let absent = "O serviço de rede não está rodando";
    nm.service.quit();
    koema_comp.until(&mut painel, &seen, "the service gone", |page| {
        page.all("label")
            .iter()
            .filter(|label| label.name == absent)
            .count()
            == 1
            && !switch(page).sensitive
    });
    let _again = private_nm::Nm::start(&fake._bus.address, None, true, vec![], &[]);
    koema_comp.until(&mut painel, &seen, "the service back, on a cable", |page| {
        page.says("Rede cabeada em uso. Nenhum aparelho de Wi-Fi") && page.says("Conectado")
    });
    assert_eq!(painel.ended, None);
}

/// A new network with a password is joined from the page. A click opens the
/// field with the keyboard on it; what cannot be a password is not sent; what is typed is hidden
/// from a screen reader until asked to show; Esc closes the field and leaves the Painel; a wrong
/// password says so and leaves nothing saved; the right one connects, sent as typed. Nothing
/// typed is on the screen reader's tree or in the Painel's log.
#[test]
fn a_new_network_is_joined_from_the_rede_page_and_its_password_is_never_shown() {
    let aps = vec![
        private_nm::ap(b"Nova", 90, true),
        private_nm::ap(b"Mercado", 30, false),
    ];
    let (mut koema_comp, mut painel, config, seen, fake) =
        open_network("rede-senha", Some(true), false, aps, &[]);
    let nm = &fake.nm;
    nm.script.lock().unwrap().password = "senhacerta";
    let added = || {
        (nm.service.calls().iter())
            .filter(|call| call.ends_with(" AddAndActivateConnection"))
            .count()
    };
    koema_comp.rede(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the network, free to click", |page| {
        page.find("button", "Nova").is_some_and(|nova| nova.sensitive)
    });
    let nova = page.find("button", "Nova").unwrap().clone();
    // the entry is named as the line above it
    let entry = |page: &seen::Screen| {
        (page.nodes().iter())
            .find(|node| node.name == "Senha de Nova" && node.role != "label")
            .cloned()
    };
    // nothing the screen reader is told, or the log, says `word`
    let never_said = |koema_comp: &mut KoemaComp, painel: &mut Painel, word: &str| {
        let page = koema_comp.read(painel, &seen);
        assert!(!page.dump().contains(word), "{}", page.dump());
        for node in page.nodes() {
            assert!(!seen.description(node).contains(word), "{node:?}");
        }
        assert!(!log_of(&config).contains(word), "the Painel's log");
    };

    // a click asks the password, with the keyboard on the field, and sends nothing
    seen.click(&nova);
    let page = koema_comp.until(&mut painel, &seen, "the field, with the keyboard", |page| {
        entry(page).is_some_and(|entry| entry.focused)
    });
    let field = entry(&page).unwrap();
    assert!(
        !page.find("button", "Conectar").unwrap().sensitive,
        "nothing typed yet"
    );
    assert_eq!(
        seen.description(page.find("button", "Conectar").unwrap()),
        "A senha tem de 8 a 63 caracteres"
    );
    // too short to be a password: Enter sends nothing
    koema_comp.type_text(&mut painel, "curta");
    koema_comp.until(&mut painel, &seen, "five letters typed, hidden", |_| {
        seen.text(&field).chars().count() == 5
    });
    assert_ne!(seen.text(&field), "curta");
    never_said(&mut koema_comp, &mut painel, "curta");
    koema_comp.type_key(&mut painel, ENTER);
    // shown when asked
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("toggle button", "Mostrar a senha").expect("the toggle"));
    koema_comp.until(&mut painel, &seen, "shown", |_| seen.text(&field) == "curta");
    seen.click(page.find("toggle button", "Mostrar a senha").unwrap());
    koema_comp.until(&mut painel, &seen, "hidden again", |_| {
        seen.text(&field) != "curta"
    });
    assert_eq!(added(), 0);

    // Esc: the field goes, the Painel stays, the keyboard back on the network
    koema_comp.type_key(&mut painel, ESC);
    koema_comp.until(
        &mut painel,
        &seen,
        "the field gone, the keyboard on the network",
        |page| entry(page).is_none() && page.find("button", "Nova").is_some_and(|nova| nova.focused),
    );

    // a wrong password, by Enter: the page says so, nothing stays saved
    seen.click(&nova);
    let page = koema_comp.until(&mut painel, &seen, "the field again", |page| {
        entry(page).is_some_and(|entry| entry.focused)
    });
    assert_eq!(
        seen.text(&entry(&page).unwrap()),
        "",
        "what was typed before is gone"
    );
    koema_comp.type_text(&mut painel, "senhaerrada");
    koema_comp.until(&mut painel, &seen, "typed", |page| {
        page.find("button", "Conectar")
            .is_some_and(|connect| connect.sensitive)
    });
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "the password did not serve", |page| {
        page.says("A senha de Nova não serviu") && entry(page).is_none() && nm.saved() == 0
    });
    assert_eq!(added(), 1);
    never_said(&mut koema_comp, &mut painel, "senhaerrada");

    // the right one, by Conectar: connected, with exactly what was typed
    let page = koema_comp.until(&mut painel, &seen, "free to try again", |page| {
        (page.find("button", "Nova"))
            .is_some_and(|nova| nova.sensitive && seen.description(nova) == "com senha")
    });
    seen.click(page.find("button", "Nova").unwrap());
    koema_comp.until(&mut painel, &seen, "the field, empty", |page| {
        entry(page).is_some_and(|entry| entry.focused && seen.text(&entry).is_empty())
    });
    koema_comp.type_text(&mut painel, "senhacerta");
    let page = koema_comp.until(&mut painel, &seen, "typed", |page| {
        page.find("button", "Conectar")
            .is_some_and(|connect| connect.sensitive)
    });
    never_said(&mut koema_comp, &mut painel, "senhacerta");
    seen.click(page.find("button", "Conectar").unwrap());
    koema_comp.until(&mut painel, &seen, "connected", |page| {
        (page.find("button", "Nova")).is_some_and(|nova| seen.description(nova) == "Conectada. com senha")
            && entry(page).is_none()
    });
    let sent = nm.added().last().unwrap().print(false).to_string();
    assert!(
        sent.contains("'psk': <'senhacerta'>"),
        "what was typed, and nothing else"
    );
    never_said(&mut koema_comp, &mut painel, "senhacerta");
    assert_eq!(painel.ended, None);
}

/// The line "Roteador" of a connection's details names the router of the IPv4 first when there is
/// one, and the one of the IPv6 after it; with only an IPv6 router (a link-local one, as a network
/// advertises) that one is all it says, and an IPv4 configuration that NetworkManager makes later
/// takes the first place at once.
#[test]
fn the_roteador_line_names_the_ipv4_router_first() {
    let (mut koema_comp, mut painel, _, seen, fake) =
        open_network("rede-roteador", Some(true), true, vec![], &[]);
    fake.nm
        .give_ipv6(private_nm::WIRED, "fd00::5", 64, "fe80::2", &[]);
    koema_comp.rede(&mut painel, &seen);
    let router = |page: &seen::Screen| -> Vec<String> {
        (page.holding("group", "Roteador").names("label").into_iter())
            .map(str::to_owned)
            .collect()
    };
    koema_comp.until(&mut painel, &seen, "the IPv6 router alone", |page| {
        router(page) == ["Roteador", "fe80::2"]
    });
    fake.nm
        .give_ipv4(private_nm::WIRED, "10.0.2.15", 24, "10.0.2.2", &["10.0.2.3"]);
    koema_comp.until(&mut painel, &seen, "the IPv4 router first", |page| {
        router(page) == ["Roteador", "10.0.2.2, fe80::2"]
    });
    assert_eq!(painel.ended, None);
}

/// A long name from the air and a field asking a password do not widen the
/// page: in a window as narrow as the monitor the Painel keeps its sidebar of icons and the
/// page still works.
#[test]
fn the_rede_page_works_from_the_keyboard_in_a_narrow_window() {
    // 32 bytes, the most a name has
    let long = "Uma rede com um nome muito longo";
    assert_eq!(long.len(), 32);
    let aps = vec![
        private_nm::ap(long.as_bytes(), 90, true),
        private_nm::ap(b"Casa", 60, true),
    ];
    let (mut koema_comp, mut painel, _, seen, _fake) =
        open_network("rede-estreita", Some(true), false, aps, &[(b"Casa", true)]);
    koema_comp.rede(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "the networks", |page| {
        page.find("button", long).is_some_and(|button| button.sensitive)
    });
    // the field open on the long name, which is the widest the page gets
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", long).unwrap());
    koema_comp.until(&mut painel, &seen, "the field", |page| {
        page.find("button", "Conectar").is_some()
    });
    koema_comp.narrow(&mut painel);
    let window = koema_comp.state.space.elements().next().unwrap().geometry();
    assert!(window.size.w <= 700, "{window:?}");
    // the keyboard still goes from the field to the switch and back
    koema_comp.type_text(&mut painel, "senhacompleta");
    koema_comp.until(&mut painel, &seen, "typed in the narrow window", |page| {
        page.find("button", "Conectar")
            .is_some_and(|connect| connect.sensitive)
    });
    koema_comp.type_key(&mut painel, ESC);
    koema_comp.until(&mut painel, &seen, "the field gone", |page| {
        page.find("button", "Conectar").is_none() && page.find("button", long).is_some_and(|b| b.focused)
    });
    assert_eq!(painel.ended, None);
}

/// A text box of the page by its name (the label above it has the same).
fn text_box(page: &seen::Screen, name: &str) -> Option<seen::Node> {
    (page.nodes().iter())
        .find(|node| node.name == name && node.role != "label")
        .cloned()
}

/// In a list longer than the window, the network with the keyboard goes far down as its signal falls:
/// the page scrolls to where it went. Nothing scrolls when it had been scrolled out of view, nor when the
/// keyboard is not in the list.
#[test]
fn the_network_with_the_keyboard_stays_in_view_while_the_signals_change_the_order() {
    let names: Vec<String> = (1..=30).map(|n| format!("Rede {n:02}")).collect();
    let aps = names.iter().map(|name| private_nm::ap(name.as_bytes(), 60, true)).collect();
    let (mut koema_comp, mut painel, _, seen, fake) =
        open_network("rede-a-vista", Some(true), false, aps, &[]);
    let nm = &fake.nm;
    koema_comp.rede(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "the networks, free to click", |page| {
        page.find("button", "Rede 30").is_some_and(|button| button.sensitive)
    });
    let place = |page: &seen::Screen, name: &str| {
        (page.nodes().iter()).position(|node| node.role == "button" && node.name == name)
    };
    let on = |name: &'static str| {
        move |page: &seen::Screen| page.find("button", name).is_some_and(|button| button.focused)
    };
    koema_comp.tab_to_where(&mut painel, &seen, "the second network", on("Rede 02"));

    nm.set_strength(2, 10);
    koema_comp.until(&mut painel, &seen, "the last", |page| place(page, "Rede 02") > place(page, "Rede 30"));
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let page = koema_comp.read(&mut painel, &seen);
    assert!(on("Rede 02")(&page), "{}", page.dump());
    assert_in_the_window(&page, &seen, "Rede 02");

    // scrolled out of view by hand, then moved again; and with the keyboard in the search
    let wifi = |page: &seen::Screen| seen.extents(page.find("switch", "Wi-Fi").unwrap());
    koema_comp.scroll_by(&mut painel, -40);
    let before = wifi(&koema_comp.read(&mut painel, &seen));
    nm.set_strength(2, 90);
    koema_comp.until(&mut painel, &seen, "the first", |page| place(page, "Rede 02") < place(page, "Rede 01"));
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    assert_eq!(wifi(&koema_comp.read(&mut painel, &seen)), before);
    koema_comp.chord(&mut painel, &[CTRL, F]);
    koema_comp.focus_on(&mut painel, &seen, SEARCH);
    nm.set_strength(3, 10);
    koema_comp.until(&mut painel, &seen, "the last", |page| place(page, "Rede 03") > place(page, "Rede 30"));
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    assert_eq!(wifi(&koema_comp.read(&mut painel, &seen)), before);
}

/// The button `name` is whole in the window: what is asked of a node starts under the title bar, and the
/// window's height has it.
fn assert_in_the_window(page: &seen::Screen, seen: &Seen, name: &str) {
    let (top, bottom) = seen.top_and_bottom(page.find("button", name).unwrap());
    let (start, end) = seen.top_and_bottom(page.all("window")[0]);
    let end = end - start - 33;
    assert!(top >= 0 && bottom <= end, "{name}: {top} to {bottom} of {end}");
}

/// The same on the Bluetooth page: a device paired from the other side comes above the one with the
/// keyboard, near the bottom of the window, among the found ones and among the paired ones.
#[test]
fn the_device_with_the_keyboard_stays_in_view_while_others_come() {
    let mut devices: Vec<_> = (1..=9).map(|n| paired(&format!("Fone {n}"), "audio-headset", false, n)).collect();
    devices.extend((1..=9).map(|n| private_bluez::device(&format!("Mouse {n}"), "input-mouse", false, false)));
    let (mut koema_comp, mut painel, _, seen, fake) =
        open_bluetooth("bluetooth-a-vista", Some("on"), devices);
    koema_comp.bluetooth(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "the devices", |page| {
        page.find("button", "Parear Mouse 9").is_some()
    });
    for (n, name) in [(60, "Esquecer Fone 7"), (70, "Parear Mouse 7")] {
        let on = |page: &seen::Screen| page.find("button", name).is_some_and(|button| button.focused);
        koema_comp.tab_to_where(&mut painel, &seen, name, on);
        koema_comp.wait(&mut painel, Duration::from_secs(1));
        for k in 0..3 {
            fake.bluez.arrives(n + k, paired(&format!("Alto-falante {}", n + k), "audio-speakers", false, n + k));
        }
        let last = format!("Esquecer Alto-falante {}", n + 2);
        koema_comp.until(&mut painel, &seen, &last, |page| page.find("button", &last).is_some());
        koema_comp.wait(&mut painel, Duration::from_secs(1));
        let page = koema_comp.read(&mut painel, &seen);
        assert!(on(&page), "{}", page.dump());
        assert_in_the_window(&page, &seen, name);
    }
}

/// The keyboard on a network stays on it while the signal of the others changes their order and
/// while one comes; an Enter then is for that network. When the network itself goes, the keyboard
/// is on the Wi-Fi's line, where Enter does nothing. The list of the saved ones is the same.
#[test]
fn the_keyboard_stays_on_its_network_while_the_signals_change_the_order() {
    let aps = [b"Antes".as_slice(), b"Casa", b"Depois"].map(|name| private_nm::ap(name, 60, true));
    let saved: [(&[u8], bool); 3] = [(b"Longe", true), (b"Perto", true), (b"Quintal", true)];
    let (mut koema_comp, mut painel, _, seen, fake) =
        open_network("rede-teclado", Some(true), false, aps.into(), &saved);
    let nm = &fake.nm;
    koema_comp.rede(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "the networks, free to click", |page| {
        page.find("button", "Depois")
            .is_some_and(|button| button.sensitive)
            && page
                .find("button", "Esquecer Quintal")
                .is_some_and(|button| button.sensitive)
    });
    koema_comp.focus_on(&mut painel, &seen, "Wi-Fi");
    koema_comp.type_key(&mut painel, TAB);
    koema_comp.focus_on(&mut painel, &seen, "Antes");
    koema_comp.type_key(&mut painel, TAB);
    koema_comp.focus_on(&mut painel, &seen, "Casa");
    let place = |page: &seen::Screen, name: &str| {
        (page.nodes().iter()).position(|node| node.role == "button" && node.name == name)
    };
    let held = |page: &seen::Screen| {
        let nodes = page.nodes();
        let node = nodes.iter().rfind(|node| node.focused)?;
        Some((node.role.clone(), node.name.clone()))
    };
    let on = |name: &str| Some(("button".into(), name.into()));

    // another network's signal rises: it goes to the top, and the keyboard stays
    nm.set_strength(3, 90);
    let page = koema_comp.until(&mut painel, &seen, "another order", |page| {
        place(page, "Depois") < place(page, "Antes")
    });
    assert_eq!(held(&page), on("Casa"), "{}", page.dump());
    // one more comes, above it
    nm.add_ap(4, private_nm::ap(b"Alta", 60, true));
    let page = koema_comp.until(&mut painel, &seen, "one more", |page| {
        place(page, "Alta").is_some()
    });
    assert!(place(&page, "Alta") < place(&page, "Casa"));
    assert_eq!(held(&page), on("Casa"), "{}", page.dump());
    // Enter is for the network the keyboard is on
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "its password asked", |page| {
        page.says("Senha de Casa")
    });
    koema_comp.type_key(&mut painel, ESC);
    koema_comp.focus_on(&mut painel, &seen, "Casa");

    // the network itself goes: Enter and Space do nothing
    nm.remove_ap(2);
    let page = koema_comp.until(&mut painel, &seen, "the network gone", |page| {
        place(page, "Casa").is_none()
    });
    let calls = nm.service.calls().len();
    let before = held(&page);
    // the Wi-Fi's line, which is named as its switch
    let on_the_line = |page: &seen::Screen| {
        let on = held(page);
        assert!(
            matches!(&on, Some((role, name)) if role != "switch" && name == "Wi-Fi"),
            "{on:?}"
        );
    };
    on_the_line(&page);
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.wait(&mut painel, Duration::from_millis(500));
    let page = koema_comp.read(&mut painel, &seen);
    assert_eq!(held(&page), before);
    assert!(!page.dump().contains("Senha de"), "{}", page.dump());
    assert_eq!(nm.service.calls().len(), calls);
    assert!(nm.wifi_enabled());
    // and one Tab goes on from there
    koema_comp.type_key(&mut painel, TAB);
    koema_comp.until(&mut painel, &seen, "the switch", |page| {
        held(page) == Some(("switch".into(), "Wi-Fi".into()))
    });

    // the Wi-Fi switched off elsewhere takes every network, and the section with them
    koema_comp.type_key(&mut painel, TAB);
    koema_comp.focus_on(&mut painel, &seen, "Depois");
    let wifi = |on: bool| {
        let name = "org.freedesktop.NetworkManager";
        (nm.service).set(
            "/org/freedesktop/NetworkManager",
            name,
            "WirelessEnabled",
            glib::variant::ToVariant::to_variant(&on),
        );
    };
    wifi(false);
    let page = koema_comp.until(&mut painel, &seen, "off", |page| place(page, "Depois").is_none());
    on_the_line(&page);
    wifi(true);
    koema_comp.until(&mut painel, &seen, "on again", |page| {
        place(page, "Depois").is_some()
    });

    // a saved network above the one with the keyboard is forgotten elsewhere
    for _ in 0..20 {
        if held(&koema_comp.read(&mut painel, &seen)) == on("Esquecer Perto") {
            break;
        }
        koema_comp.type_key(&mut painel, TAB);
        koema_comp.wait(&mut painel, Duration::from_millis(200));
    }
    koema_comp.focus_on(&mut painel, &seen, "Esquecer Perto");
    let forget = |n: u32| {
        nm.service
            .remove(&format!("/org/freedesktop/NetworkManager/Settings/{n}"))
    };
    forget(1);
    let page = koema_comp.until(&mut painel, &seen, "one saved less", |page| {
        page.find("button", "Esquecer Longe").is_none()
    });
    assert_eq!(held(&page), on("Esquecer Perto"), "{}", page.dump());
    forget(2);
    let page = koema_comp.until(&mut painel, &seen, "its saved one gone", |page| {
        page.find("button", "Esquecer Perto").is_none()
    });
    on_the_line(&page);
    assert_eq!(painel.ended, None);
}

/// What is being typed in the Rede page (a network's password, a company's login, a hidden network's form)
/// goes with its network, with the Wi-Fi or with NetworkManager: the rest of it, spaces and an Enter in it,
/// does nothing, and is not shown where a search is typed.
#[test]
fn the_rest_of_a_password_does_nothing_once_its_network_is_gone() {
    let names = [b"Antes".as_slice(), b"Casa", b"Depois"];
    let aps = || {
        let mut aps = names.map(|name| private_nm::ap(name, 60, true)).to_vec();
        aps.push(private_nm::ap_with(b"Matriz", 60, 1, 0, private_nm::ENTERPRISE));
        aps
    };
    let mut found = Vec::new();
    let cases = [
        ("Casa", "Senha de Casa", "network"),
        ("Casa", "Senha de Casa", "Wi-Fi"),
        ("Casa", "Senha de Casa", "service"),
        ("Matriz", "Usuário", "network"),
        ("Matriz", "Usuário", "Wi-Fi"),
        ("Entrar em uma rede oculta…", "Nome da rede", "Wi-Fi"),
    ];
    for (case, (button, field, goes)) in cases.into_iter().enumerate() {
        let (mut koema_comp, mut painel, _, seen, fake) =
            open_network(&format!("rede-resto-{case}"), Some(true), false, aps(), &[]);
        let nm = &fake.nm;
        koema_comp.rede(&mut painel, &seen);
        // a keyboard with dead keys: what they compose is no key press
        let abnt2 = smithay::input::keyboard::XkbConfig { layout: "br", ..Default::default() };
        let keyboard = koema_comp.state.seat.get_keyboard().unwrap();
        keyboard.set_xkb_config(&mut koema_comp.state, abnt2).unwrap();
        let held = |page: &seen::Screen| {
            let nodes = page.nodes();
            let node = nodes.iter().rfind(|node| node.focused)?;
            Some((node.role.clone(), node.name.clone()))
        };
        let page = koema_comp.until(&mut painel, &seen, "the button, free to click", |page| {
            page.find("button", button).is_some_and(|button| button.sensitive)
        });
        seen.click(page.find("button", button).unwrap());
        koema_comp.until(&mut painel, &seen, "the field, with the keyboard", |page| {
            held(page).is_some_and(|(role, name)| role != "button" && name == field)
        });
        koema_comp.type_text(&mut painel, "comeco");
        let copied = field == "Nome da rede";
        if copied {
            koema_comp.chord(&mut painel, &[CTRL, 30]); // a
            koema_comp.chord(&mut painel, &[CTRL, 46]); // c
        }
        match goes {
            "service" => nm.service.quit(),
            "Wi-Fi" => nm.service.set(
                "/org/freedesktop/NetworkManager",
                "org.freedesktop.NetworkManager",
                "WirelessEnabled",
                glib::variant::ToVariant::to_variant(&false),
            ),
            _ => nm.remove_ap(if button == "Casa" { 2 } else { 4 }),
        }
        koema_comp.until(&mut painel, &seen, "gone", |page| {
            page.find("button", "Cancelar").is_none()
        });
        koema_comp.wait(&mut painel, Duration::from_millis(300));
        let keyboard = held(&koema_comp.read(&mut painel, &seen));
        let calls = nm.service.calls().len();
        koema_comp.type_text(&mut painel, "resto da senha 9-");
        // an acute and a, a tilde and o, Backspace, Delete
        for code in [26, 30, 40, 24, 14, 111] {
            koema_comp.type_key(&mut painel, code);
        }
        // AltGr and w, a question mark, and the 1 of the numeric keypad
        koema_comp.chord(&mut painel, &[100, 17]);
        for code in [69, 79, 69] {
            koema_comp.type_key(&mut painel, code);
        }
        if copied {
            koema_comp.chord(&mut painel, &[CTRL, 47]); // v
        }
        koema_comp.type_key(&mut painel, ENTER);
        koema_comp.wait(&mut painel, Duration::from_millis(500));
        let page = koema_comp.read(&mut painel, &seen);
        let opened = page.find("button", "Cancelar").is_some();
        let search = page.find("search box", "Buscar uma opção").map(|search| seen.text(search));
        let on_the_line = matches!(&keyboard, Some((role, name)) if role == "group" && name == "Wi-Fi");
        let after = (held(&page), search, opened, nm.service.calls().split_off(calls));
        found.push((button, goes, keyboard, after));
        assert_eq!(painel.ended, None);
        // whoever goes on by Tab finds the search as it was
        if on_the_line && goes != "service" {
            koema_comp.wait(&mut painel, A_PAUSE);
            koema_comp.type_key(&mut painel, TAB);
            koema_comp.focus_on(&mut painel, &seen, "Wi-Fi");
            koema_comp.wait(&mut painel, A_PAUSE);
            koema_comp.type_text(&mut painel, "som");
            koema_comp.until(&mut painel, &seen, "a search", |page| {
                page.find("search box", "Buscar uma opção").is_some_and(|search| seen.text(search) == "som")
            });
        }
    }
    // the Wi-Fi's line, named as its switch
    let line = found.iter().map(|(button, goes, ..)| {
        let line = Some(("group".to_owned(), "Wi-Fi".to_owned()));
        (*button, *goes, line.clone(), (line, Some(String::new()), false, Vec::new()))
    });
    let line: Vec<_> = line.collect();
    assert_eq!(found, line);
}

/// The three forms of the Rede page a password is typed in: the button that opens each, and its fields.
const PASSWORD_FORMS: [(&str, &[&str]); 3] = [
    ("Casa", &["Senha de Casa"]),
    ("Matriz", &["Usuário", "Senha"]),
    ("Entrar em uma rede oculta…", &["Nome da rede", "Senha da rede oculta"]),
];

/// The Rede page with the network Casa, the company's Matriz and one more.
fn open_password_forms(name: &str) -> (KoemaComp, Painel, Seen, FakeNetwork) {
    let aps = vec![
        private_nm::ap(b"Casa", 60, true),
        private_nm::ap_with(b"Matriz", 60, 1, 0, private_nm::ENTERPRISE),
        private_nm::ap(b"Outra", 60, true),
    ];
    let (mut koema_comp, mut painel, _, seen, fake) = open_network(name, Some(true), false, aps, &[]);
    koema_comp.rede(&mut painel, &seen);
    (koema_comp, painel, seen, fake)
}

/// The role and the name of what has the keyboard.
fn with_the_keyboard(page: &seen::Screen) -> Option<(String, String)> {
    let nodes = page.nodes();
    let node = nodes.iter().rfind(|node| node.focused)?;
    Some((node.role.clone(), node.name.clone()))
}

/// The keyboard on the Wi-Fi's line, and what the search has.
fn on_the_line_with(search: &str) -> (Option<(String, String)>, String) {
    (Some(("group".to_owned(), "Wi-Fi".to_owned())), search.to_owned())
}

fn keyboard_and_search(koema_comp: &mut KoemaComp, painel: &mut Painel, seen: &Seen) -> (Option<(String, String)>, String) {
    let page = koema_comp.read(painel, seen);
    let search = page.find("search box", "Buscar uma opção").expect("the search");
    (with_the_keyboard(&page), seen.text(search))
}

/// Opens the form of `button` and types in each of its `fields`.
fn fill_the_form(koema_comp: &mut KoemaComp, painel: &mut Painel, seen: &Seen, button: &str, fields: &[&str]) {
    let page = koema_comp.until(painel, seen, "the button, free to click", |page| {
        page.find("button", button).is_some_and(|button| button.sensitive)
    });
    seen.click(page.find("button", button).unwrap());
    let on = |page: &seen::Screen, field: &str| {
        with_the_keyboard(page).is_some_and(|(role, name)| role != "button" && name == field)
    };
    koema_comp.until(painel, seen, "the first field, with the keyboard", |page| on(page, fields[0]));
    for field in fields {
        for _ in 0..12 {
            if on(&koema_comp.read(painel, seen), field) {
                break;
            }
            koema_comp.type_key(painel, TAB);
            koema_comp.wait(painel, Duration::from_millis(100));
        }
        koema_comp.until(painel, seen, field, |page| on(page, field));
        koema_comp.type_text(painel, "algumtexto");
    }
}

fn wait_the_form_gone(koema_comp: &mut KoemaComp, painel: &mut Painel, seen: &Seen) {
    koema_comp.until(painel, seen, "the form gone", |page| page.find("button", "Cancelar").is_none());
    koema_comp.wait(painel, Duration::from_millis(300));
}

/// Whoever goes to another window and comes back, before or after the network went, goes on typing the same
/// password: it does not start a search either.
#[test]
fn the_rest_of_a_password_starts_no_search_after_another_window() {
    let mut found = Vec::new();
    for away_first in [false, true] {
        let (mut koema_comp, mut painel, seen, fake) = open_password_forms(&format!("rede-outra-janela-{away_first}"));
        let (button, fields) = PASSWORD_FORMS[0];
        fill_the_form(&mut koema_comp, &mut painel, &seen, button, fields);
        if !away_first {
            fake.nm.remove_ap(1);
            wait_the_form_gone(&mut koema_comp, &mut painel, &seen);
        }
        let keyboard = koema_comp.state.seat.get_keyboard().unwrap();
        let window = keyboard.current_focus();
        assert!(window.is_some());
        let serial = smithay::utils::SERIAL_COUNTER.next_serial();
        keyboard.set_focus(&mut koema_comp.state, None, serial);
        koema_comp.wait(&mut painel, Duration::from_millis(500));
        assert!(keyboard.current_focus().is_none(), "the window has the keyboard still");
        if away_first {
            fake.nm.remove_ap(1);
            wait_the_form_gone(&mut koema_comp, &mut painel, &seen);
        }
        let serial = smithay::utils::SERIAL_COUNTER.next_serial();
        keyboard.set_focus(&mut koema_comp.state, window, serial);
        koema_comp.wait(&mut painel, Duration::from_millis(500));
        koema_comp.type_text(&mut painel, "resto da senha");
        koema_comp.type_key(&mut painel, ENTER);
        koema_comp.wait(&mut painel, Duration::from_millis(500));
        found.push(keyboard_and_search(&mut koema_comp, &mut painel, &seen));
    }
    assert_eq!(found, [on_the_line_with(""), on_the_line_with("")]);
}

/// Enter sends what a form has and the form goes: what is typed after it does nothing.
#[test]
fn what_is_typed_after_a_password_is_sent_does_nothing() {
    let mut found = Vec::new();
    for (case, (button, fields)) in PASSWORD_FORMS.into_iter().enumerate() {
        let (mut koema_comp, mut painel, seen, fake) = open_password_forms(&format!("rede-enviada-{case}"));
        fill_the_form(&mut koema_comp, &mut painel, &seen, button, fields);
        koema_comp.type_key(&mut painel, ENTER);
        wait_the_form_gone(&mut koema_comp, &mut painel, &seen);
        koema_comp.type_text(&mut painel, "a mais");
        koema_comp.type_key(&mut painel, ENTER);
        koema_comp.wait(&mut painel, Duration::from_millis(500));
        let sent = (fake.nm.service.calls().iter())
            .filter(|call| call.ends_with(" AddAndActivateConnection"))
            .count();
        found.push((sent, keyboard_and_search(&mut koema_comp, &mut painel, &seen)));
    }
    assert_eq!(found, [(); 3].map(|()| (1, on_the_line_with(""))));
}

/// The sentence that says why the form of a network closed.
fn out_of_range(page: &seen::Screen) -> Vec<String> {
    page.nodes().iter().filter(|node| node.name.contains("saiu do alcance")).map(|node| node.name.clone()).collect()
}

/// The form of a network that leaves says why it closed, on the Wi-Fi's line and once to the screen reader, until the
/// network is back or something else is asked for there.
#[test]
fn the_form_of_a_network_that_left_says_why_it_closed() {
    for (form, n) in [(0, 1), (1, 2)] {
        let (mut koema_comp, mut painel, seen, fake) = open_password_forms(&format!("rede-saiu-{form}"));
        let (button, fields) = PASSWORD_FORMS[form];
        let sentence = format!("A rede {button} saiu do alcance.");
        for back in [true, false] {
            fill_the_form(&mut koema_comp, &mut painel, &seen, button, &fields[..1]);
            assert_eq!(out_of_range(&koema_comp.read(&mut painel, &seen)), [""; 0], "{button}");
            let said = seen.announcements();
            fake.nm.remove_ap(n);
            wait_the_form_gone(&mut koema_comp, &mut painel, &seen);
            koema_comp.wait(&mut painel, Duration::from_millis(500));
            assert_eq!(out_of_range(&koema_comp.read(&mut painel, &seen)), [sentence.clone()], "{button}");
            let said: Vec<_> = said.take().into_iter().filter(|said| format!("{said:?}").contains("alcance")).collect();
            assert!(said.len() == 1 && format!("{said:?}").contains(&sentence), "{button}: {said:?}");
            if back {
                let rsn = private_nm::ENTERPRISE;
                fake.nm.add_ap(n, if form == 0 { private_nm::ap(b"Casa", 60, true) } else { private_nm::ap_with(b"Matriz", 60, 1, 0, rsn) });
                koema_comp.until(&mut painel, &seen, "the sentence gone with the network back", |page| out_of_range(page).is_empty());
                koema_comp.wait(&mut painel, A_PAUSE);
            } else {
                let page = koema_comp.read(&mut painel, &seen);
                seen.click(page.find("button", "Outra").unwrap());
                koema_comp.until(&mut painel, &seen, "the sentence gone with another network asked for", |page| {
                    page.find("button", "Cancelar").is_some() && out_of_range(page).is_empty()
                });
            }
        }
    }
}

/// It is not said of a form that the person closed or sent, nor when it is the Wi-Fi that went.
#[test]
fn a_form_closed_by_the_person_or_with_the_wifi_does_not_say_its_network_left() {
    for how in ["Esc", "Cancelar", "Enter", "the Wi-Fi off"] {
        let (mut koema_comp, mut painel, seen, fake) = open_password_forms(&format!("rede-nao-saiu-{}", how.len()));
        let (button, fields) = PASSWORD_FORMS[0];
        fill_the_form(&mut koema_comp, &mut painel, &seen, button, fields);
        let said = seen.announcements();
        match how {
            "Esc" => koema_comp.type_key(&mut painel, ESC),
            "Enter" => koema_comp.type_key(&mut painel, ENTER),
            "Cancelar" => {
                let page = koema_comp.read(&mut painel, &seen);
                seen.click(page.find("button", "Cancelar").unwrap());
            }
            _ => {
                let off = glib::variant::ToVariant::to_variant(&false);
                fake.nm.service.set("/org/freedesktop/NetworkManager", "org.freedesktop.NetworkManager", "WirelessEnabled", off);
            }
        }
        wait_the_form_gone(&mut koema_comp, &mut painel, &seen);
        if how != "the Wi-Fi off" {
            fake.nm.remove_ap(1);
            koema_comp.until(&mut painel, &seen, "the network gone", |page| page.find("button", "Casa").is_none());
        }
        koema_comp.wait(&mut painel, Duration::from_millis(500));
        assert_eq!(out_of_range(&koema_comp.read(&mut painel, &seen)), [""; 0], "{how}");
        let said: Vec<_> = said.take().into_iter().filter(|said| format!("{said:?}").contains("alcance")).collect();
        assert!(said.is_empty(), "{how}: {said:?}");
    }
}

/// Not compared: the Rede page after the network whose password was asked left, in the four Temas, with the text as it is
/// and at 150 %, in the three languages. Run with the folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_a_network_that_left_with_its_password_asked() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let looks = [
        ("escuro", "Koema Escuro", false),
        ("claro", "Koema Claro", false),
        ("escuro-contraste", "Koema Escuro", true),
        ("claro-contraste", "Koema Claro", true),
    ];
    for (language, field) in [("pt", "Senha de Casa"), ("en", "Password for Casa"), ("es", "Contraseña de Casa")] {
        for (scheme, look, contrast) in looks {
            for (size, scale) in [("100", "1.0"), ("150", "1.5")] {
                let name = format!("{language}-{scheme}-{size}");
                let aps = vec![private_nm::ap(b"Casa", 60, true), private_nm::ap(b"Outra", 60, true)];
                let mut fake = None;
                let (mut koema_comp, mut painel, _, seen) = open_seen(&format!("fotos-rede-saiu-{name}"), |runtime_dir| {
                    let dir = runtime_dir.join("config/koema");
                    std::fs::write(dir.join("shell.toml"), format!("theme = \"{look}\"\n")).unwrap();
                    let accessibility = format!("[accessibility]\nhigh_contrast = {contrast}\ntext_scale = {scale}\n");
                    std::fs::write(dir.join("appearance.toml"), accessibility).unwrap();
                    std::fs::write(runtime_dir.join("painel-args"), "--pagina network").unwrap();
                    fontes_page::suspension::speak(runtime_dir, language);
                    let bus = seen::private_bus::Bus::system(runtime_dir);
                    let nm = private_nm::Nm::start(&bus.address, Some(true), false, aps, &[]);
                    fake = Some(FakeNetwork { nm, _bus: bus });
                });
                let fake = fake.unwrap();
                let page = koema_comp.until(&mut painel, &seen, "the network", |page| page.find("button", "Casa").is_some_and(|button| button.sensitive));
                seen.click(page.find("button", "Casa").unwrap());
                koema_comp.until(&mut painel, &seen, "its password asked", |page| with_the_keyboard(page).is_some_and(|(_, name)| name == field));
                fake.nm.remove_ap(1);
                koema_comp.until(&mut painel, &seen, "the network gone", |page| page.find("button", "Casa").is_none());
                shoot(&mut koema_comp, &mut painel, &mut camera, &name);
            }
        }
    }
}

/// A form with a name before its password, its name typed and its network gone: the page, the keyboard on
/// the Wi-Fi's line, one more letter of the name just typed.
fn named_and_gone(name: &str, form: usize) -> (KoemaComp, Painel, Seen, FakeNetwork) {
    let (mut koema_comp, mut painel, seen, fake) = open_password_forms(name);
    let (button, fields) = PASSWORD_FORMS[form];
    fill_the_form(&mut koema_comp, &mut painel, &seen, button, &fields[..1]);
    if button == "Matriz" {
        fake.nm.remove_ap(2);
    } else {
        let off = glib::variant::ToVariant::to_variant(&false);
        let name = "org.freedesktop.NetworkManager";
        fake.nm.service.set("/org/freedesktop/NetworkManager", name, "WirelessEnabled", off);
    }
    wait_the_form_gone(&mut koema_comp, &mut painel, &seen);
    koema_comp.type_text(&mut painel, "o");
    (koema_comp, painel, seen, fake)
}

/// More than the time that tells a person who left from one who goes on typing.
const A_PAUSE: Duration = Duration::from_millis(2300);

/// Whoever types a name, Tab and a password without looking types them all the same when the network goes
/// during the name: by no key that goes on in a form is the password shown, spoken or acted on.
#[test]
fn a_password_typed_after_the_name_of_a_network_that_went_goes_nowhere() {
    let roads: [(&str, &[&[u32]]); 5] = [
        ("Tab", &[&[TAB]]),
        ("Tab, Space", &[&[TAB], &[SPACE]]),
        ("Shift+Tab, Tab, Tab", &[&[SHIFT, TAB], &[TAB], &[TAB]]),
        ("Down", &[&[DOWN]]),
        ("Enter, Tab", &[&[ENTER], &[TAB]]),
    ];
    let mut found = Vec::new();
    for form in [1, 2] {
        for (case, (road, chords)) in roads.into_iter().enumerate() {
            let (mut koema_comp, mut painel, seen, fake) = named_and_gone(&format!("rede-nome-{form}-{case}"), form);
            let said = seen.announcements();
            let calls = fake.nm.service.calls().len();
            for chord in chords {
                koema_comp.chord(&mut painel, chord);
            }
            koema_comp.type_text(&mut painel, "segredo som 1");
            koema_comp.type_key(&mut painel, ENTER);
            koema_comp.wait(&mut painel, Duration::from_millis(500));
            let there = keyboard_and_search(&mut koema_comp, &mut painel, &seen);
            let on = koema_comp.read(&mut painel, &seen).find("switch", "Wi-Fi").map(|switch| switch.chosen);
            found.push((form, road, there, on, fake.nm.service.calls().split_off(calls), said.take()));
        }
    }
    // the Wi-Fi is on, or off as it was for the hidden network
    let nowhere = (1..=2).flat_map(|form| {
        roads.map(|(road, _)| (form, road, on_the_line_with(""), Some(form == 1), vec![], vec![]))
    });
    assert_eq!(found, nowhere.collect::<Vec<_>>());
}

/// Whoever stops, sees the form gone and leaves by Tab goes on as always; a password typed right after that
/// Tab still goes nowhere.
#[test]
fn whoever_leaves_the_line_after_a_pause_has_the_keyboard_back() {
    let switch = Some(("switch".to_owned(), "Wi-Fi".to_owned()));
    let (mut koema_comp, mut painel, seen, fake) = named_and_gone("rede-pausa", 1);
    koema_comp.wait(&mut painel, A_PAUSE);
    koema_comp.type_key(&mut painel, TAB);
    koema_comp.type_text(&mut painel, "segredo som 1");
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.wait(&mut painel, Duration::from_millis(300));
    let there = keyboard_and_search(&mut koema_comp, &mut painel, &seen);
    assert_eq!(there, (switch, String::new()));
    // and a search is a search again
    koema_comp.wait(&mut painel, A_PAUSE);
    koema_comp.type_text(&mut painel, "som");
    koema_comp.until(&mut painel, &seen, "a search", |page| {
        page.find("search box", "Buscar uma opção").is_some_and(|search| seen.text(search) == "som")
    });
    drop((koema_comp, painel, seen, fake));

    // Space right after that Tab is a press of the switch
    let (mut koema_comp, mut painel, seen, fake) = named_and_gone("rede-pausa-espaco", 1);
    koema_comp.wait(&mut painel, A_PAUSE);
    koema_comp.type_key(&mut painel, TAB);
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.until(&mut painel, &seen, "the Wi-Fi off", |page| {
        page.find("switch", "Wi-Fi").is_some_and(|switch| !switch.chosen)
    });
    drop(fake);
}

/// The same by the keys that go back: one leads to the line's own switch, and one more out of the page, to the
/// sidebar.
#[test]
fn a_password_typed_after_going_back_from_the_line_goes_nowhere() {
    let mut found = Vec::new();
    let roads = [("Shift+Tab", &[SHIFT, TAB][..], 1), ("Shift+Tab twice", &[SHIFT, TAB], 2), ("Up", &[UP], 1)];
    for (case, (road, chord, times)) in roads.into_iter().enumerate() {
        let (mut koema_comp, mut painel, seen, fake) = named_and_gone(&format!("rede-volta-{case}"), 1);
        koema_comp.wait(&mut painel, A_PAUSE);
        let calls = fake.nm.service.calls().len();
        for _ in 0..times {
            koema_comp.chord(&mut painel, chord);
        }
        koema_comp.type_text(&mut painel, "segredo som 1");
        koema_comp.type_key(&mut painel, ENTER);
        koema_comp.wait(&mut painel, Duration::from_millis(300));
        let (_, search) = keyboard_and_search(&mut koema_comp, &mut painel, &seen);
        let on = koema_comp.read(&mut painel, &seen).find("switch", "Wi-Fi").map(|switch| switch.chosen);
        found.push((road, search, on, fake.nm.service.calls().split_off(calls)));
        // and then a search is a search again
        if found.last().unwrap().1.is_empty() {
            koema_comp.wait(&mut painel, A_PAUSE);
            koema_comp.type_text(&mut painel, "som");
            koema_comp.until(&mut painel, &seen, "a search", |page| {
                page.find("search box", "Buscar uma opção").is_some_and(|search| seen.text(search) == "som")
            });
        }
    }
    assert_eq!(found, roads.map(|(road, ..)| (road, String::new(), Some(true), vec![])));
}

/// A click on the search asks for it as much, wherever the keyboard was: on what the Tab led to, or on the line.
#[test]
fn what_is_typed_in_the_search_right_after_a_click_on_it_is_a_search() {
    let mut found = Vec::new();
    for (case, tabs) in [1, 0].into_iter().enumerate() {
        let (mut koema_comp, mut painel, seen, _fake) = named_and_gone(&format!("rede-clique-{case}"), 1);
        koema_comp.wait(&mut painel, A_PAUSE);
        for _ in 0..tabs {
            koema_comp.type_key(&mut painel, TAB);
        }
        let page = koema_comp.read(&mut painel, &seen);
        let (x, y, width, height) = seen.extents(page.find("search box", "Buscar uma opção").expect("the search"));
        let window = koema_comp.state.space.elements().next().unwrap();
        let at = koema_comp.state.space.element_location(window).unwrap();
        koema_comp.click_at(&mut painel, (f64::from(at.x + x + width / 2), f64::from(at.y + y + height / 2)));
        koema_comp.type_text(&mut painel, "som");
        koema_comp.wait(&mut painel, Duration::from_millis(500));
        found.push((tabs, keyboard_and_search(&mut koema_comp, &mut painel, &seen).1));
    }
    assert_eq!(found, [1, 0].map(|tabs| (tabs, "som".to_owned())));
}

/// A click on the page with the keyboard still on the line is not somebody who left it.
#[test]
fn a_click_that_leaves_the_keyboard_on_the_line_lets_no_password_through() {
    let (mut koema_comp, mut painel, seen, _fake) = named_and_gone("rede-clique-fora", 1);
    let page = koema_comp.read(&mut painel, &seen);
    let (x, y, width, _) = seen.extents(page.find("label", "O Wi-Fi, o cabo e as redes que você já usou.").expect("what the page is about"));
    let window = koema_comp.state.space.elements().next().unwrap();
    let at = koema_comp.state.space.element_location(window).unwrap();
    koema_comp.click_at(&mut painel, (f64::from(at.x + x + width / 2), f64::from(at.y + y + 4)));
    koema_comp.type_text(&mut painel, "segredo som 1");
    koema_comp.wait(&mut painel, Duration::from_millis(500));
    assert_eq!(keyboard_and_search(&mut koema_comp, &mut painel, &seen), on_the_line_with(""));
}

/// Ctrl+F asks for the search: what is typed in it is not held back, however soon.
#[test]
fn a_search_asked_for_by_its_keys_starts_at_once() {
    let (mut koema_comp, mut painel, seen, _fake) = named_and_gone("rede-ctrl-f", 1);
    koema_comp.wait(&mut painel, A_PAUSE);
    koema_comp.type_key(&mut painel, TAB);
    koema_comp.chord(&mut painel, &[CTRL, 33]); // f
    koema_comp.type_text(&mut painel, "som");
    koema_comp.until(&mut painel, &seen, "a search", |page| {
        page.find("search box", "Buscar uma opção").is_some_and(|search| seen.text(search) == "som")
    });
}

/// A click on Conectar is no typing: what is typed after it is a search, as anywhere.
#[test]
fn what_is_typed_after_a_click_on_conectar_is_a_search() {
    for (case, (button, fields)) in PASSWORD_FORMS.into_iter().enumerate() {
        let (mut koema_comp, mut painel, seen, _fake) = open_password_forms(&format!("rede-clique-{case}"));
        fill_the_form(&mut koema_comp, &mut painel, &seen, button, fields);
        let page = koema_comp.until(&mut painel, &seen, "Conectar, free", |page| {
            page.find("button", "Conectar").is_some_and(|button| button.sensitive)
        });
        seen.click(page.find("button", "Conectar").unwrap());
        wait_the_form_gone(&mut koema_comp, &mut painel, &seen);
        let (keyboard, _) = keyboard_and_search(&mut koema_comp, &mut painel, &seen);
        assert_eq!(keyboard, on_the_line_with("").0, "{button}");
        koema_comp.type_text(&mut painel, "som");
        koema_comp.until(&mut painel, &seen, button, |page| {
            page.find("search box", "Buscar uma opção").is_some_and(|search| seen.text(search) == "som")
        });
    }
}

/// Nothing of what was typed is there when the form is opened again after its network, or the Wi-Fi, came back.
#[test]
fn a_form_that_went_with_its_network_opens_empty() {
    for (case, (button, fields)) in PASSWORD_FORMS.into_iter().enumerate() {
        let (mut koema_comp, mut painel, seen, fake) = open_password_forms(&format!("rede-vazia-{case}"));
        let wifi = |on: bool| {
            let on = glib::variant::ToVariant::to_variant(&on);
            let name = "org.freedesktop.NetworkManager";
            fake.nm.service.set("/org/freedesktop/NetworkManager", name, "WirelessEnabled", on);
        };
        fill_the_form(&mut koema_comp, &mut painel, &seen, button, fields);
        wifi(false);
        wait_the_form_gone(&mut koema_comp, &mut painel, &seen);
        wifi(true);
        let page = koema_comp.until(&mut painel, &seen, "the button again", |page| {
            page.find("button", button).is_some_and(|button| button.sensitive)
        });
        seen.click(page.find("button", button).unwrap());
        let page = koema_comp.until(&mut painel, &seen, "the form again", |page| {
            page.find("button", "Cancelar").is_some()
        });
        for field in fields {
            let nodes = page.nodes();
            let field = (nodes.iter()).find(|node| node.name == *field && node.role != "label").expect("the field");
            assert_eq!(seen.text(field), "", "{button}: {field:?}");
        }
    }
}

/// A saved network is forgotten after a question, from the list of saved
/// networks (whether it is in range or not); Esc and Cancelar forget nothing and give the
/// keyboard back; a connection every user may use asks the system's action, which dims the button
/// and says why without touching the others.
#[test]
fn a_saved_network_is_forgotten_after_a_question_and_each_action_is_dimmed_on_its_own() {
    let aps = vec![private_nm::ap(b"Casa", 70, true)];
    let saved: [(&[u8], bool); 2] = [(b"Casa", true), (b"Longe", true)];
    let (mut koema_comp, mut painel, _, seen, fake) =
        open_network("rede-esquecer", Some(true), false, aps, &saved);
    let nm = &fake.nm;
    let deletes = || {
        (nm.service.calls().iter())
            .filter(|call| call.ends_with(" Delete"))
            .count()
    };
    koema_comp.rede(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "both saved, free to forget", |page| {
        ["Esquecer Casa", "Esquecer Longe"]
            .iter()
            .all(|name| page.find("button", name).is_some_and(|button| button.sensitive))
            && page.says("Redes salvas")
    });
    assert!(page.find("button", "Esquecer").is_none(), "no question yet");

    // a question first, the keyboard on the safe answer; Esc forgets nothing
    seen.click(page.find("button", "Esquecer Longe").unwrap());
    koema_comp.until(&mut painel, &seen, "the question, on Cancelar", |page| {
        page.says("Esquecer Longe?")
            && page
                .find("button", "Cancelar")
                .is_some_and(|cancel| cancel.focused)
    });
    koema_comp.type_key(&mut painel, ESC);
    koema_comp.until(
        &mut painel,
        &seen,
        "the question gone, the keyboard back",
        |page| {
            !page.says("Esquecer Longe?") && page.find("button", "Esquecer Longe").is_some_and(|b| b.focused)
        },
    );
    assert_eq!((deletes(), nm.saved()), (0, 2));

    // what only the system's action allows is dimmed alone, saying why
    nm.system_permission_changes(Some("auth"));
    let needs_password = "Esta ação pede a senha de administrador";
    let page = koema_comp.until(&mut painel, &seen, "the saved ones dimmed", |page| {
        page.find("button", "Esquecer Longe")
            .is_some_and(|button| !button.sensitive)
    });
    assert_eq!(
        seen.description(page.find("button", "Esquecer Longe").unwrap()),
        needs_password
    );
    assert!(
        page.find("switch", "Wi-Fi").unwrap().sensitive,
        "the rest is free"
    );
    nm.system_permission_changes(None);
    koema_comp.until(&mut painel, &seen, "free again", |page| {
        page.find("button", "Esquecer Longe")
            .is_some_and(|button| button.sensitive)
    });

    // Cancelar, then yes: the connection is deleted, and the list follows
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", "Esquecer Longe").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the question", |page| {
        page.find("button", "Esquecer").is_some()
    });
    seen.click(page.find("button", "Cancelar").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the question gone", |page| {
        page.find("button", "Esquecer").is_none()
    });
    assert_eq!(deletes(), 0);
    seen.click(page.find("button", "Esquecer Longe").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the question again", |page| {
        page.find("button", "Esquecer").is_some()
    });
    seen.click(page.find("button", "Esquecer").unwrap());
    koema_comp.until(&mut painel, &seen, "forgotten", |page| {
        page.find("button", "Esquecer Longe").is_none() && page.find("button", "Esquecer").is_none()
    });
    assert_eq!((deletes(), nm.saved()), (1, 1));
    assert!(
        nm.service
            .calls()
            .contains(&"/org/freedesktop/NetworkManager/Settings/2 Delete".to_owned())
    );
    // the one in range stays, listed and saved
    let page = koema_comp.read(&mut painel, &seen);
    assert!(page.find("button", "Casa").is_some() && page.find("button", "Esquecer Casa").is_some());
    assert_eq!(painel.ended, None);
}

/// A hidden network is joined from the page by its name and password. Conectar
/// waits for a name and a password of its kind and says the rule; the password is never in the
/// screen reader's tree or the log; a wrong one says so and leaves nothing saved; the right one
/// connects, the name and the password sent as typed, as a hidden network; saving not free dims
/// the button and says why.
#[test]
fn a_hidden_network_is_joined_from_the_rede_page_and_its_password_is_never_shown() {
    let aps = vec![private_nm::ap(b"Casa", 70, true)];
    let (mut koema_comp, mut painel, config, seen, fake) =
        open_network("rede-oculta", Some(true), false, aps, &[]);
    let nm = &fake.nm;
    nm.script.lock().unwrap().password = "senhacerta";
    koema_comp.rede(&mut painel, &seen);
    let opener = "Entrar em uma rede oculta…";
    let page = koema_comp.until(&mut painel, &seen, "the button, free", |page| {
        page.find("button", opener).is_some_and(|button| button.sensitive)
    });
    let never_said = |koema_comp: &mut KoemaComp, painel: &mut Painel, word: &str| {
        let page = koema_comp.read(painel, &seen);
        assert!(!page.dump().contains(word), "{}", page.dump());
        for node in page.nodes() {
            assert!(!seen.description(node).contains(word), "{node:?}");
        }
        assert!(!log_of(&config).contains(word), "the Painel's log");
    };

    // the form, the keyboard on the name; nothing can be joined yet
    seen.click(page.find("button", opener).unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the form, on the name", |page| {
        text_box(page, "Nome da rede").is_some_and(|name| name.focused)
    });
    let connect = |page: &seen::Screen| page.find("button", "Conectar").cloned().expect("Conectar");
    assert!(!connect(&page).sensitive);
    assert_eq!(seen.description(&connect(&page)), "Digite o nome da rede");
    koema_comp.type_text(&mut painel, "oculta");
    let page = koema_comp.until(&mut painel, &seen, "the name typed, a password missing", |page| {
        seen.description(&connect(page)) == "A senha tem de 8 a 63 caracteres"
    });
    assert!(!connect(&page).sensitive);

    // a wrong password: the page says so, nothing stays saved, nothing of it is shown
    assert!(text_box(&page, "Senha da rede oculta").is_some());
    koema_comp.tab_until(&mut painel, &seen, &[TAB], "text box", "Senha da rede oculta");
    koema_comp.type_text(&mut painel, "senhaerrada");
    let page = koema_comp.until(&mut painel, &seen, "typed", |page| connect(page).sensitive);
    let field = text_box(&page, "Senha da rede oculta").unwrap();
    assert_ne!(seen.text(&field), "senhaerrada");
    never_said(&mut koema_comp, &mut painel, "senhaerrada");
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "the password did not serve", |page| {
        page.says("A senha de oculta não serviu")
            && page.find("button", "Conectar").is_none()
            && nm.saved() == 0
    });
    never_said(&mut koema_comp, &mut painel, "senhaerrada");

    // Esc closes the form and leaves the Painel
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", opener).unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the form again, empty", |page| {
        text_box(page, "Nome da rede").is_some_and(|name| name.focused && seen.text(&name).is_empty())
    });
    assert!(text_box(&page, "Senha da rede oculta").is_some_and(|field| seen.text(&field).is_empty()));
    koema_comp.type_key(&mut painel, ESC);
    koema_comp.until(
        &mut painel,
        &seen,
        "the form gone, the keyboard on its button",
        |page| {
            page.find("button", "Conectar").is_none()
                && page.find("button", opener).is_some_and(|b| b.focused)
        },
    );

    // the right one, by the keyboard: the name, then the password, then Conectar
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.until(&mut painel, &seen, "the form", |page| {
        text_box(page, "Nome da rede").is_some_and(|name| name.focused)
    });
    koema_comp.type_text(&mut painel, "oculta");
    koema_comp.until(&mut painel, &seen, "the name typed", |page| {
        text_box(page, "Nome da rede").is_some_and(|name| seen.text(&name) == "oculta")
    });
    koema_comp.tab_until(&mut painel, &seen, &[TAB], "text box", "Senha da rede oculta");
    koema_comp.type_text(&mut painel, "senhacerta");
    let page = koema_comp.until(&mut painel, &seen, "typed", |page| connect(page).sensitive);
    never_said(&mut koema_comp, &mut painel, "senhacerta");
    seen.click(&connect(&page));
    koema_comp.until(&mut painel, &seen, "connected", |page| {
        (page.find("button", "oculta"))
            .is_some_and(|oculta| seen.description(oculta) == "Conectada. com senha")
            && page.find("button", "Conectar").is_none()
            && page.says("Conectado a oculta")
    });
    let sent = nm.added().last().unwrap().print(false).to_string();
    for part in [
        "'hidden': <true>",
        "'psk': <'senhacerta'>",
        "'key-mgmt': <'wpa-psk'>",
    ] {
        assert!(sent.contains(part), "{part} in {sent}");
    }
    never_said(&mut koema_comp, &mut painel, "senhacerta");

    // saving is not free: the button is dimmed and says why
    nm.permissions_change(Some("auth"));
    let page = koema_comp.until(&mut painel, &seen, "dimmed", |page| {
        page.find("button", opener)
            .is_some_and(|button| !button.sensitive)
    });
    assert_eq!(
        seen.description(page.find("button", opener).unwrap()),
        "Esta ação pede a senha de administrador"
    );
    assert_eq!(painel.ended, None);
}

/// The cable is read from its device: connected, plugged in without a
/// connection, unplugged, and no cable device at all (the card is not there); the details of the
/// cable and of the Wi-Fi in use, read only, come as the service has them and go with the
/// connection; an IPv4 address, a router, servers of both kinds.
#[test]
fn the_cable_and_the_details_of_the_connection_in_use_come_from_the_devices() {
    let aps = vec![private_nm::ap(b"Casa", 70, true)];
    let (mut koema_comp, mut painel, _, seen, fake) =
        open_network("rede-detalhes", Some(true), true, aps, &[(b"Casa", true)]);
    let nm = &fake.nm;
    koema_comp.rede(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the cable up, no details", |page| {
        page.says("Conectado") && page.says("Cabo")
    });
    assert!(
        !page.says("Detalhes") && !page.says("Roteador"),
        "{}",
        page.dump()
    );

    nm.give_ipv4(private_nm::WIRED, "192.168.0.5", 24, "192.168.0.1", &["1.1.1.1"]);
    let page = koema_comp.until(&mut painel, &seen, "the cable's addresses", |page| {
        page.says("192.168.0.5/24") && page.says("192.168.0.1") && page.says("1.1.1.1")
    });
    assert!(page.says("Endereço IPv4") && page.says("Roteador") && page.says("DNS"));
    assert!(!page.says("Endereço IPv6"), "none yet");
    let dns = "2001:4860:4860::8888"
        .parse::<std::net::Ipv6Addr>()
        .unwrap()
        .octets();
    nm.give_ipv6(private_nm::WIRED, "fd00::5", 64, "fd00::1", &[dns]);
    koema_comp.until(&mut painel, &seen, "the IPv6 ones", |page| {
        page.says("Endereço IPv6")
            && page.says("fd00::5/64")
            && page.says("192.168.0.1, fd00::1")
            && page.says("1.1.1.1, 2001:4860:4860::8888")
    });

    // the Wi-Fi's own, once a network is in use
    let page = koema_comp.until(&mut painel, &seen, "the network, free to click", |page| {
        page.find("button", "Casa").is_some_and(|casa| casa.sensitive)
    });
    nm.give_ipv4(private_nm::WIFI, "10.0.0.7", 8, "10.0.0.1", &["10.0.0.1"]);
    seen.click(page.find("button", "Casa").unwrap());
    koema_comp.until(&mut painel, &seen, "connected, with its details", |page| {
        page.says("Conectado a Casa") && page.says("10.0.0.7/8")
    });
    // and gone with the connection
    seen.click(koema_comp.read(&mut painel, &seen).find("button", "Casa").unwrap());
    koema_comp.until(&mut painel, &seen, "left, without them", |page| {
        page.says("Rede cabeada em uso") && !page.says("10.0.0.7/8")
    });

    // the cable's states
    nm.plug(true, false);
    let page = koema_comp.until(&mut painel, &seen, "plugged in, without a connection", |page| {
        page.says("Cabo ligado, sem conexão")
    });
    assert!(!page.says("192.168.0.5/24"));
    nm.plug(false, false);
    koema_comp.until(&mut painel, &seen, "unplugged", |page| page.says("Desconectado"));
    nm.remove_cable();
    let page = koema_comp.until(&mut painel, &seen, "no cable's device, no card", |page| {
        !page.says("Cabo")
    });
    assert!(!page.says("Desconectado"), "{}", page.dump());
    assert_eq!(painel.ended, None);
}

/// The longest of what the new parts show does not widen the page: in a
/// window as narrow as the monitor the details cut their values, and the hidden network's form
/// and the question before forgetting still work from the keyboard.
#[test]
fn the_details_the_hidden_form_and_the_question_fit_a_narrow_window() {
    let aps = vec![private_nm::ap(b"Casa", 70, true)];
    let long = "uma rede com um nome muito longo";
    let saved: [(&[u8], bool); 1] = [(long.as_bytes(), true)];
    let (mut koema_comp, mut painel, _, seen, fake) =
        open_network("rede-estreita-2", Some(true), true, aps, &saved);
    let nm = &fake.nm;
    let dns: Vec<[u8; 16]> = (1..=3u16)
        .map(|n| {
            format!("2001:0db8:85a3:0000:0000:8a2e:0370:{n:04x}")
                .parse::<std::net::Ipv6Addr>()
                .unwrap()
                .octets()
        })
        .collect();
    nm.give_ipv4(
        private_nm::WIRED,
        "192.168.100.200",
        24,
        "192.168.100.1",
        &["192.168.100.1", "8.8.8.8", "8.8.4.4"],
    );
    nm.give_ipv6(
        private_nm::WIRED,
        "2001:0db8:85a3:0000:0000:8a2e:0370:7334",
        64,
        "fe80::1",
        &dns,
    );
    koema_comp.rede(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "the details and the saved network", |page| {
        page.says("192.168.100.200/24") && page.find("button", &format!("Esquecer {long}")).is_some()
    });
    // the question and the form open, then the window narrow
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", &format!("Esquecer {long}")).unwrap());
    koema_comp.until(&mut painel, &seen, "the question", |page| {
        page.find("button", "Esquecer").is_some()
    });
    koema_comp.narrow(&mut painel);
    let window = koema_comp.state.space.elements().next().unwrap().geometry();
    assert!(window.size.w <= 700, "{window:?}");
    // Esc gives the keyboard back to the button, which opens the question again; Cancelar goes
    koema_comp.type_key(&mut painel, ESC);
    koema_comp.until(&mut painel, &seen, "the question gone", |page| {
        page.find("button", "Esquecer").is_none()
    });
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", "Entrar em uma rede oculta…").unwrap());
    koema_comp.until(&mut painel, &seen, "the form", |page| {
        text_box(page, "Nome da rede").is_some_and(|name| name.focused)
    });
    koema_comp.type_text(&mut painel, long);
    koema_comp.until(&mut painel, &seen, "the longest name typed", |page| {
        text_box(page, "Nome da rede").is_some_and(|name| seen.text(&name) == long)
    });
    koema_comp.type_key(&mut painel, ESC);
    koema_comp.until(&mut painel, &seen, "the form gone", |page| {
        page.find("button", "Conectar").is_none()
    });
    let window = koema_comp.state.space.elements().next().unwrap().geometry();
    assert!(window.size.w <= 700, "{window:?}");
    assert_eq!(painel.ended, None);
}

/// The six methods of a company's network, in the order of the list.
const METHODS: [&str; 6] = ["PEAP", "TTLS", "TLS", "LEAP", "FAST", "PWD"];

impl KoemaComp {
    /// Chooses `wanted` in the `at`-th list of the page: the list opened by a click, walked by
    /// the arrows from its first choice once the keyboard is in it, and closed by Enter.
    fn choose(&mut self, painel: &mut Painel, seen: &Seen, at: usize, choices: &[&str], wanted: &str) {
        if self.pick(painel, seen, at, choices, wanted) {
            self.until(painel, seen, &format!("{wanted} chosen"), |page| {
                page.all("combo box")[at].name == wanted
            });
        }
    }

    /// [`choose`](Self::choose) without waiting to see the choice kept, for a list that goes back
    /// to what a service says when the service refuses; whether the list had to be asked at all.
    fn pick(&mut self, painel: &mut Painel, seen: &Seen, at: usize, choices: &[&str], wanted: &str) -> bool {
        let place = |name: &str| choices.iter().position(|choice| *choice == name).expect(name);
        let page = self.read(painel, seen);
        let now = page.all("combo box")[at].name.clone();
        if now == wanted {
            return false;
        }
        seen.click(
            page.all("toggle button")
                .into_iter()
                .find(|b| b.name == now)
                .unwrap(),
        );
        // the open list has the keyboard on one of its rows, a row of no name of its own whose
        // label is a choice; before that, a key would go to the button
        self.until(painel, seen, "the keyboard in the open list", |page| {
            let nodes = page.nodes();
            (0..nodes.len()).any(|at| {
                nodes[at].focused
                    && nodes[at].role == "list item"
                    && (nodes[at + 1..].iter().take(3)).any(|n| choices.contains(&n.name.as_str()))
            })
        });
        // where the keyboard starts in an open list is GTK's business: from the first
        self.type_key(painel, HOME);
        for _ in 0..place(wanted) {
            self.type_key(painel, DOWN);
        }
        self.type_key(painel, ENTER);
        true
    }
}

/// The settings the fake was sent for the connection added last: section, then property.
fn sent_settings(
    nm: &private_nm::Nm,
) -> std::collections::HashMap<String, std::collections::HashMap<String, glib::Variant>> {
    nm.added().last().unwrap().get().expect("settings")
}

/// A company's network is joined from the Rede page by its
/// method, with the fields the method asks and no others; Conectar waits for the required ones
/// and says which; what NetworkManager is sent is what each method needs; nothing typed in a
/// secret field is on the screen reader's tree, in a description or in the Painel's log; Esc and
/// Cancelar empty the form.
#[test]
fn a_company_network_is_joined_from_the_rede_page_by_its_method_and_its_secrets_are_never_shown() {
    let company = |ssid: &[u8], strength| private_nm::ap_with(ssid, strength, 1, 0, private_nm::ENTERPRISE);
    let aps = vec![
        company(b"Matriz", 90),
        company(b"Filial", 80),
        company(b"Campus", 70),
    ];
    let (mut koema_comp, mut painel, config, seen, fake) =
        open_network("rede-empresa", Some(true), false, aps, &[]);
    let nm = &fake.nm;
    koema_comp.rede(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the networks, free to click", |page| {
        ["Matriz", "Filial", "Campus"]
            .iter()
            .all(|name| page.find("button", name).is_some_and(|button| button.sensitive))
    });
    // a company's network says it is one, and not what the Ajustes rápidos say
    assert_eq!(
        seen.description(page.find("button", "Matriz").unwrap()),
        "com senha. de empresa"
    );
    let never_said = |koema_comp: &mut KoemaComp, painel: &mut Painel, word: &str| {
        let page = koema_comp.read(painel, &seen);
        assert!(!page.dump().contains(word), "{}", page.dump());
        for node in page.nodes() {
            assert!(!seen.description(node).contains(word), "{node:?}");
        }
        assert!(!log_of(&config).contains(word), "the Painel's log");
    };
    let connect = |page: &seen::Screen| page.find("button", "Conectar").cloned().expect("Conectar");
    let fields = |page: &seen::Screen| -> Vec<String> {
        (page.nodes().iter())
            .filter(|node| node.role == "text box")
            .map(|node| node.name.clone())
            .collect()
    };

    // PEAP, the usual one: the keyboard on the user, nothing sent before it can be
    seen.click(page.find("button", "Matriz").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the form, on the user", |page| {
        text_box(page, "Usuário").is_some_and(|user| user.focused)
    });
    assert_eq!(page.all("combo box")[0].name, "PEAP");
    assert_eq!(page.all("combo box")[1].name, "MSCHAPv2");
    assert_eq!(
        fields(&page),
        ["Usuário", "Identidade anônima", "Senha", "Certificado da rede"]
    );
    assert!(page.says("Rede de empresa: Matriz"));
    assert!(!connect(&page).sensitive);
    assert_eq!(seen.description(&connect(&page)), "Digite o usuário");
    koema_comp.type_text(&mut painel, "ana");
    let page = koema_comp.until(&mut painel, &seen, "the user typed", |page| {
        seen.description(&connect(page)) == "Digite a senha"
    });
    assert!(!connect(&page).sensitive);
    koema_comp.tab_until(&mut painel, &seen, &[TAB], "text box", "Senha");
    koema_comp.type_text(&mut painel, "segredoana");
    let page = koema_comp.until(&mut painel, &seen, "the password typed", |page| {
        connect(page).sensitive
    });
    assert_ne!(seen.text(&text_box(&page, "Senha").unwrap()), "segredoana");
    never_said(&mut koema_comp, &mut painel, "segredoana");
    // Esc closes the form and gives the keyboard back to the network; it opens again empty
    koema_comp.type_key(&mut painel, ESC);
    koema_comp.until(&mut painel, &seen, "the form gone", |page| {
        page.find("button", "Conectar").is_none() && page.find("button", "Matriz").is_some_and(|b| b.focused)
    });
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", "Matriz").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the form again, empty", |page| {
        text_box(page, "Usuário").is_some_and(|user| user.focused && seen.text(&user).is_empty())
    });
    assert!(text_box(&page, "Senha").is_some_and(|field| seen.text(&field).is_empty()));
    koema_comp.type_text(&mut painel, "ana");
    koema_comp.tab_until(&mut painel, &seen, &[TAB], "text box", "Senha");
    koema_comp.type_text(&mut painel, "segredoana");
    let page = koema_comp.until(&mut painel, &seen, "typed", |page| connect(page).sensitive);
    seen.click(&connect(&page));
    koema_comp.until(&mut painel, &seen, "connected", |page| {
        page.says("Conectado a Matriz") && page.find("button", "Conectar").is_none()
    });
    let settings = sent_settings(nm);
    assert_eq!(
        settings["802-11-wireless-security"]["key-mgmt"]
            .get::<String>()
            .as_deref(),
        Some("wpa-eap")
    );
    let dot1x = &settings["802-1x"];
    assert_eq!(dot1x["eap"].get::<Vec<String>>(), Some(vec!["peap".to_owned()]));
    assert_eq!(dot1x["identity"].get::<String>().as_deref(), Some("ana"));
    assert_eq!(dot1x["password"].get::<String>().as_deref(), Some("segredoana"));
    assert_eq!(dot1x["phase2-auth"].get::<String>().as_deref(), Some("mschapv2"));
    never_said(&mut koema_comp, &mut painel, "segredoana");

    // TLS: no password, the user's certificate and key as paths, the key's password hidden
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", "Filial").unwrap());
    koema_comp.until(&mut painel, &seen, "the form", |page| {
        text_box(page, "Usuário").is_some_and(|user| user.focused && seen.text(&user).is_empty())
    });
    koema_comp.choose(&mut painel, &seen, 0, &METHODS, "TLS");
    let page = koema_comp.read(&mut painel, &seen);
    assert_eq!(
        fields(&page),
        [
            "Usuário",
            "Certificado da rede",
            "Certificado do usuário",
            "Chave do usuário",
            "Senha da chave"
        ]
    );
    assert_eq!(page.all("combo box").len(), 1, "no inner method");
    koema_comp.tab_until(&mut painel, &seen, &[TAB], "text box", "Usuário");
    koema_comp.type_text(&mut painel, "bia");
    let page = koema_comp.until(&mut painel, &seen, "the user typed", |page| {
        seen.description(&connect(page)) == "Escolha o certificado do usuário"
    });
    assert!(!connect(&page).sensitive);
    // a path that is not whole is no path
    koema_comp.tab_until(&mut painel, &seen, &[TAB], "text box", "Certificado do usuário");
    koema_comp.type_text(&mut painel, "bia.pem");
    let page = koema_comp.until(&mut painel, &seen, "the relative path", |page| {
        seen.description(&connect(page)) == "Um arquivo é dado pelo caminho completo, de /"
    });
    assert!(!connect(&page).sensitive);
    for _ in 0.."bia.pem".len() {
        koema_comp.type_key(&mut painel, BACKSPACE);
    }
    koema_comp.type_text(&mut painel, "/certs/bia.pem");
    koema_comp.until(&mut painel, &seen, "the key asked", |page| {
        seen.description(&connect(page)) == "Escolha a chave do usuário"
    });
    koema_comp.tab_until(&mut painel, &seen, &[TAB], "text box", "Chave do usuário");
    koema_comp.type_text(&mut painel, "/certs/bia.key");
    let page = koema_comp.until(&mut painel, &seen, "free", |page| connect(page).sensitive);
    assert_eq!(seen.description(&connect(&page)), "");
    koema_comp.tab_until(&mut painel, &seen, &[TAB], "text box", "Senha da chave");
    koema_comp.type_text(&mut painel, "segredochave");
    koema_comp.until(&mut painel, &seen, "the key's password typed", |page| {
        text_box(page, "Senha da chave").is_some_and(|field| !seen.text(&field).is_empty())
    });
    never_said(&mut koema_comp, &mut painel, "segredochave");
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "connected", |page| {
        page.says("Conectado a Filial") && page.find("button", "Conectar").is_none()
    });
    let settings = sent_settings(nm);
    let dot1x = &settings["802-1x"];
    assert_eq!(dot1x["eap"].get::<Vec<String>>(), Some(vec!["tls".to_owned()]));
    assert_eq!(dot1x["identity"].get::<String>().as_deref(), Some("bia"));
    assert_eq!(
        dot1x["client-cert"].get::<Vec<u8>>(),
        Some(b"file:///certs/bia.pem\0".to_vec())
    );
    assert_eq!(
        dot1x["private-key"].get::<Vec<u8>>(),
        Some(b"file:///certs/bia.key\0".to_vec())
    );
    assert_eq!(
        dot1x["private-key-password"].get::<String>().as_deref(),
        Some("segredochave")
    );
    assert!(!dot1x.contains_key("password") && !dot1x.contains_key("ca-cert"));
    never_said(&mut koema_comp, &mut painel, "segredochave");

    // FAST: the provisioning is on by default, so the login alone is enough; Cancelar empties
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", "Campus").unwrap());
    koema_comp.until(&mut painel, &seen, "the form", |page| {
        text_box(page, "Usuário").is_some_and(|user| user.focused)
    });
    koema_comp.choose(&mut painel, &seen, 0, &METHODS, "FAST");
    let page = koema_comp.read(&mut painel, &seen);
    assert_eq!(
        fields(&page),
        [
            "Usuário",
            "Identidade anônima",
            "Senha",
            "Certificado da rede",
            "Arquivo PAC"
        ]
    );
    assert_eq!(
        page.all("combo box").len(),
        3,
        "the method, the inner one and the provisioning"
    );
    assert_eq!(page.all("combo box")[2].name, "Anônimo");
    koema_comp.tab_until(&mut painel, &seen, &[TAB], "text box", "Usuário");
    koema_comp.type_text(&mut painel, "caio");
    koema_comp.tab_until(&mut painel, &seen, &[TAB], "text box", "Senha");
    koema_comp.type_text(&mut painel, "segredocaio");
    koema_comp.until(&mut painel, &seen, "free", |page| connect(page).sensitive);
    // with the provisioning off, the PAC file is what it needs
    koema_comp.choose(
        &mut painel,
        &seen,
        2,
        &["Desligado", "Anônimo", "Autenticado", "Os dois"],
        "Desligado",
    );
    let page = koema_comp.until(&mut painel, &seen, "the PAC asked", |page| {
        seen.description(&connect(page)) == "Escolha o arquivo PAC ou deixe o provisionamento ligado"
    });
    assert!(!connect(&page).sensitive);
    koema_comp.choose(
        &mut painel,
        &seen,
        2,
        &["Desligado", "Anônimo", "Autenticado", "Os dois"],
        "Autenticado",
    );
    koema_comp.until(&mut painel, &seen, "free again", |page| connect(page).sensitive);
    never_said(&mut koema_comp, &mut painel, "segredocaio");
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", "Cancelar").unwrap());
    koema_comp.until(&mut painel, &seen, "the form gone", |page| {
        page.find("button", "Conectar").is_none()
    });
    assert_eq!(
        calls_of(nm, "AddAndActivateConnection"),
        2,
        "Cancelar sent nothing"
    );
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", "Campus").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the form, empty and PEAP again", |page| {
        text_box(page, "Usuário").is_some_and(|user| user.focused && seen.text(&user).is_empty())
    });
    assert_eq!(page.all("combo box")[0].name, "PEAP");
    assert!(text_box(&page, "Senha").is_some_and(|field| seen.text(&field).is_empty()));
    koema_comp.type_key(&mut painel, ESC);
    koema_comp.until(&mut painel, &seen, "the form gone", |page| {
        page.find("button", "Conectar").is_none()
    });

    // saving is not free: the network is dimmed, as it was before this page asked a login
    nm.permissions_change(Some("auth"));
    let page = koema_comp.until(&mut painel, &seen, "dimmed", |page| {
        page.find("button", "Campus")
            .is_some_and(|button| !button.sensitive)
    });
    assert_eq!(painel.ended, None, "{}", page.dump());
}

/// How many times the fake NetworkManager was asked `method`.
fn calls_of(nm: &private_nm::Nm, method: &str) -> usize {
    (nm.service.calls().iter())
        .filter(|call| call.ends_with(&format!(" {method}")))
        .count()
}

/// The form with the most fields (EAP-FAST, then EAP-TLS) and
/// file paths as long as they come, in a window 700 px wide: the Painel stays in its narrow mode
/// and the keyboard still works there; a file's path is typed in its field (the file chooser has
/// its own button, not tested here).
#[test]
fn the_company_form_with_long_paths_fits_a_narrow_window() {
    let aps = vec![private_nm::ap_with(
        b"Matriz com um nome muito longo",
        90,
        1,
        0,
        private_nm::ENTERPRISE,
    )];
    let (mut koema_comp, mut painel, _, seen, _fake) =
        open_network("rede-empresa-estreita", Some(true), false, aps, &[]);
    koema_comp.rede(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the network", |page| {
        page.find("button", "Matriz com um nome muito longo")
            .is_some_and(|b| b.sensitive)
    });
    seen.click(page.find("button", "Matriz com um nome muito longo").unwrap());
    koema_comp.until(&mut painel, &seen, "the form", |page| {
        page.find("button", "Conectar").is_some()
    });
    koema_comp.choose(&mut painel, &seen, 0, &METHODS, "FAST");
    koema_comp.narrow(&mut painel);
    let width = |koema_comp: &KoemaComp| koema_comp.state.space.elements().next().unwrap().geometry().size.w;
    assert!(width(&koema_comp) <= 700, "{}", width(&koema_comp));
    let long = "/home/ana/documentos/certificados/da/empresa/com/um/caminho/muito/longo/mesmo.pem";
    for field in [
        "Usuário",
        "Identidade anônima",
        "Certificado da rede",
        "Arquivo PAC",
    ] {
        koema_comp.tab_until(&mut painel, &seen, &[TAB], "text box", field);
        koema_comp.type_text(&mut painel, long);
        koema_comp.until(&mut painel, &seen, "typed", |page| {
            text_box(page, field).is_some_and(|text| seen.text(&text) == long)
        });
        assert!(width(&koema_comp) <= 700, "{field}: {}", width(&koema_comp));
    }
    // every control of the form is still on the page: with the password typed, the keyboard
    // reaches Conectar
    // (Senha comes before the paths in the keyboard's order, so back from the last one)
    koema_comp.back_to(&mut painel, &seen, "text box", "Senha");
    koema_comp.type_text(&mut painel, "segredo");
    koema_comp.tab_until(&mut painel, &seen, &[TAB], "button", "Conectar");
    // TLS has the paths of the user's certificate and key
    koema_comp.type_key(&mut painel, ESC);
    koema_comp.until(&mut painel, &seen, "the form gone", |page| {
        page.find("button", "Conectar").is_none()
    });
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", "Matriz com um nome muito longo").unwrap());
    koema_comp.until(&mut painel, &seen, "the form", |page| {
        page.find("button", "Conectar").is_some()
    });
    koema_comp.choose(&mut painel, &seen, 0, &METHODS, "TLS");
    for field in ["Certificado do usuário", "Chave do usuário", "Senha da chave"] {
        koema_comp.tab_until(&mut painel, &seen, &[TAB], "text box", field);
        koema_comp.type_text(&mut painel, long);
        koema_comp.until(&mut painel, &seen, "typed", |page| {
            text_box(page, field).is_some_and(|text| !seen.text(&text).is_empty())
        });
        assert!(width(&koema_comp) <= 700, "{field}: {}", width(&koema_comp));
    }
    koema_comp.type_key(&mut painel, ESC);
    assert_eq!(painel.ended, None);
}

/// Not compared: pictures of the Rede page in the Painel's dark and light
/// looks, in its own window and maximised on a monitor 700 px wide, with the networks of a street,
/// one in use, the details of the connections, and in turn the field of a new network's password, the
/// hidden network's form and the question before forgetting open. Run with the folder for the PNGs in
/// `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_rede_page() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let aps = vec![
        private_nm::ap(b"Casa", 90, true),
        private_nm::ap(b"Uma rede com um nome muito longo", 70, true),
        private_nm::ap(b"Mercado", 40, false),
        private_nm::ap(b"Vizinho", 10, true),
        private_nm::ap_with(b"Matriz", 60, 1, 0, private_nm::ENTERPRISE),
    ];
    let (mut koema_comp, mut painel, config, seen, fake) =
        open_network("fotos-rede", Some(true), true, aps, &[(b"Casa", true)]);
    koema_comp.rede(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the networks", |page| {
        page.find("button", "Casa").is_some_and(|casa| casa.sensitive)
    });
    seen.click(page.find("button", "Casa").unwrap());
    koema_comp.until(&mut painel, &seen, "connected", |page| {
        page.says("Conectado a Casa")
    });
    // what the connections have, on the cable and on the Wi-Fi
    fake.nm.give_ipv4(
        private_nm::WIRED,
        "192.168.0.5",
        24,
        "192.168.0.1",
        &["1.1.1.1", "8.8.8.8"],
    );
    let dns = "2001:4860:4860::8888"
        .parse::<std::net::Ipv6Addr>()
        .unwrap()
        .octets();
    fake.nm
        .give_ipv6(private_nm::WIRED, "fd00::5", 64, "fd00::1", &[dns]);
    fake.nm
        .give_ipv4(private_nm::WIFI, "10.0.0.7", 8, "10.0.0.1", &["10.0.0.1"]);
    koema_comp.until(&mut painel, &seen, "the details", |page| {
        page.says("10.0.0.7/8") && page.says("192.168.0.5/24")
    });
    for width in ["larga", "estreita"] {
        if width == "estreita" {
            koema_comp.narrow(&mut painel);
        }
        // each state of the page, one open at a time, in both Temas
        for state in [
            "senha",
            "oculta",
            "esquecer",
            "detalhes",
            "empresa-peap",
            "empresa-tls",
            "empresa-fast",
        ] {
            let page = koema_comp.read(&mut painel, &seen);
            match state {
                "senha" => {
                    seen.click(page.find("button", "Vizinho").unwrap());
                    koema_comp.until(&mut painel, &seen, "the password's field", |page| {
                        page.find("button", "Conectar").is_some()
                    });
                }
                "oculta" => {
                    koema_comp.type_key(&mut painel, ESC);
                    koema_comp.until(&mut painel, &seen, "the field gone", |page| {
                        page.find("button", "Conectar").is_none()
                    });
                    let page = koema_comp.read(&mut painel, &seen);
                    seen.click(page.find("button", "Entrar em uma rede oculta…").unwrap());
                    koema_comp.until(&mut painel, &seen, "the form", |page| {
                        text_box(page, "Nome da rede").is_some_and(|name| name.focused)
                    });
                    koema_comp.type_text(&mut painel, "minha rede");
                    koema_comp.until(&mut painel, &seen, "the name typed", |page| {
                        text_box(page, "Nome da rede").is_some_and(|name| seen.text(&name) == "minha rede")
                    });
                }
                "esquecer" => {
                    koema_comp.type_key(&mut painel, ESC);
                    koema_comp.until(&mut painel, &seen, "the form gone", |page| {
                        page.find("button", "Conectar").is_none()
                    });
                    let page = koema_comp.read(&mut painel, &seen);
                    seen.click(page.find("button", "Esquecer Casa").unwrap());
                    koema_comp.until(&mut painel, &seen, "the question", |page| {
                        page.says("Esquecer Casa?")
                    });
                }
                "detalhes" => {
                    koema_comp.type_key(&mut painel, ESC);
                    koema_comp.until(&mut painel, &seen, "the question gone", |page| {
                        !page.says("Esquecer Casa?")
                    });
                }
                // a company's form, in three methods: filled as far as it shows each one's fields
                "empresa-peap" => {
                    seen.click(page.find("button", "Matriz").unwrap());
                    koema_comp.until(&mut painel, &seen, "the company's form", |page| {
                        text_box(page, "Usuário").is_some_and(|user| user.focused)
                    });
                    koema_comp.type_text(&mut painel, "ana");
                    koema_comp.until(&mut painel, &seen, "the user typed", |page| {
                        text_box(page, "Usuário").is_some_and(|user| seen.text(&user) == "ana")
                    });
                }
                "empresa-tls" => {
                    koema_comp.choose(&mut painel, &seen, 0, &METHODS, "TLS");
                    koema_comp.tab_until(&mut painel, &seen, &[TAB], "text box", "Certificado do usuário");
                    koema_comp.type_text(&mut painel, "/home/ana/certificados/ana.pem");
                    koema_comp.until(&mut painel, &seen, "the path typed", |page| {
                        text_box(page, "Certificado do usuário")
                            .is_some_and(|path| !seen.text(&path).is_empty())
                    });
                }
                _ => {
                    koema_comp.choose(&mut painel, &seen, 0, &METHODS, "FAST");
                    koema_comp.tab_until(&mut painel, &seen, &[TAB], "text box", "Arquivo PAC");
                    koema_comp.type_text(&mut painel, "/home/ana/certificados/ana.pac");
                    koema_comp.until(&mut painel, &seen, "the path typed", |page| {
                        text_box(page, "Arquivo PAC").is_some_and(|path| !seen.text(&path).is_empty())
                    });
                }
            }
            for (scheme, look) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
                std::fs::write(config.join("shell.toml"), look).unwrap();
                koema_comp.wait(&mut painel, Duration::from_secs(1));
                let output = koema_comp.outputs[0].clone();
                // the first state keeps its old name: the field of a new network's password
                let name = match state {
                    "senha" => format!("painel-rede-{scheme}-{width}"),
                    _ => format!("painel-rede-{state}-{scheme}-{width}"),
                };
                camera.take(&mut koema_comp.state, &output, &name);
            }
        }
        // the next width starts from the page with nothing open
        koema_comp.type_key(&mut painel, ESC);
        koema_comp.until(&mut painel, &seen, "the form gone", |page| {
            page.find("button", "Conectar").is_none()
        });
    }
    // the service gone: the page dimmed and saying so
    fake.nm.service.quit();
    koema_comp.until(&mut painel, &seen, "the service gone", |page| {
        page.says("O serviço de rede não está rodando")
    });
    let output = koema_comp.outputs[0].clone();
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    camera.take(&mut koema_comp.state, &output, "painel-rede-sem-servico-estreita");
}

/// A company's network with no certificate of its own is checked against the system's trusted
/// ones; not checking it is a box ticked on purpose, which says its danger, and a certificate
/// given takes the box away.
#[test]
fn a_company_network_checks_its_server_unless_told_not_to_and_says_the_danger() {
    let company = |ssid: &[u8], strength| private_nm::ap_with(ssid, strength, 1, 0, private_nm::ENTERPRISE);
    let aps = vec![
        company(b"Matriz", 90),
        company(b"Filial", 80),
        company(b"Campus", 70),
    ];
    let (mut koema_comp, mut painel, _, seen, fake) = open_network("rede-servidor", Some(true), false, aps, &[]);
    let nm = &fake.nm;
    let box_name = "Não conferir o servidor";
    let danger = "Sem conferir o servidor, uma rede falsa com o mesmo nome pode pegar a sua senha.";
    koema_comp.rede(&mut painel, &seen);
    // the user and the password of `network`, typed in its form
    let fill = |koema_comp: &mut KoemaComp, painel: &mut Painel, network: &str| {
        let page = koema_comp.until(painel, &seen, &format!("{network}, free to click"), |page| {
            page.find("button", network)
                .is_some_and(|button| button.sensitive)
        });
        seen.click(page.find("button", network).unwrap());
        koema_comp.until(painel, &seen, "the form, on the user", |page| {
            text_box(page, "Usuário").is_some_and(|user| user.focused)
        });
        koema_comp.type_text(painel, "ana");
        koema_comp.tab_until(painel, &seen, &[TAB], "text box", "Senha");
        koema_comp.type_text(painel, "segredoana");
        koema_comp.until(painel, &seen, "Conectar free", |page| {
            page.find("button", "Conectar")
                .is_some_and(|button| button.sensitive)
        })
    };
    let sent = |koema_comp: &mut KoemaComp, painel: &mut Painel, count: usize| {
        koema_comp.settle(painel, "the network asked", |_| nm.added().len() == count);
        let settings: std::collections::HashMap<String, std::collections::HashMap<String, glib::Variant>> =
            nm.added()[count - 1].get().expect("settings");
        settings["802-1x"]
            .get("system-ca-certs")
            .and_then(|value| value.get::<bool>())
    };

    // no certificate: the system's trusted ones check the server, the box unticked
    let page = fill(&mut koema_comp, &mut painel, "Matriz");
    let check = page
        .find("checkbox", box_name)
        .unwrap_or_else(|| panic!("the box in\n{}", page.dump()));
    assert!(!check.chosen);
    assert!(!page.says(danger));
    seen.click(page.find("button", "Conectar").unwrap());
    assert_eq!(sent(&mut koema_comp, &mut painel, 1), Some(true));

    // ticked on purpose: the danger said, and the server not checked
    fill(&mut koema_comp, &mut painel, "Filial");
    koema_comp.tab_until(&mut painel, &seen, &[TAB], "checkbox", box_name);
    koema_comp.type_key(&mut painel, SPACE);
    let page = koema_comp.until(&mut painel, &seen, "the danger said", |page| page.says(danger));
    seen.click(page.find("button", "Conectar").unwrap());
    assert_eq!(sent(&mut koema_comp, &mut painel, 2), None);

    // a certificate of the network's own: no box, no danger
    fill(&mut koema_comp, &mut painel, "Campus");
    koema_comp.tab_until(&mut painel, &seen, &[TAB], "text box", "Certificado da rede");
    koema_comp.type_text(&mut painel, "/certs/ca.pem");
    let page = koema_comp.until(&mut painel, &seen, "the box gone", |page| {
        page.find("checkbox", box_name).is_none()
    });
    assert!(!page.says(danger));
    assert_eq!(painel.ended, None);
}

/// A fake BlueZ on the Painel's system bus, both gone with the test.
struct FakeBluetooth {
    bluez: private_bluez::Bluez,
    // last: the bus outlives the service on it
    _bus: seen::private_bus::Bus,
}

/// [`open_seen`] with the Painel's system bus started in its runtime folder and a fake BlueZ on
/// it (see `Bluez::start` for the arguments), before the Painel starts.
fn open_bluetooth(
    name: &str,
    power_state: Option<&str>,
    devices: Vec<private_objects::Interfaces>,
) -> (KoemaComp, Painel, PathBuf, Seen, FakeBluetooth) {
    let mut fake = None;
    let (koema_comp, painel, config, seen) = open_seen(name, |runtime_dir| {
        let bus = seen::private_bus::Bus::system(runtime_dir);
        let bluez = private_bluez::Bluez::start(&bus.address, power_state, devices);
        fake = Some(FakeBluetooth { bluez, _bus: bus });
    });
    (koema_comp, painel, config, seen, fake.unwrap())
}

/// A device with its address, as BlueZ lists a paired one.
fn paired(alias: &str, icon: &str, connected: bool, n: u8) -> private_objects::Interfaces {
    let address = format!("AA:BB:CC:00:00:{n:02X}");
    private_bluez::with(
        private_bluez::device(alias, icon, true, connected),
        "Address",
        glib::Variant::from(address.as_str()),
    )
}

impl KoemaComp {
    /// The Bluetooth page, chosen by the search, once it shows the switch.
    fn bluetooth(&mut self, painel: &mut Painel, seen: &Seen) -> seen::Screen {
        self.go(painel, seen, "bluetooth");
        self.until(painel, seen, "the Bluetooth page", |page| {
            page.find("switch", "Bluetooth").is_some()
        })
    }
}

/// The Painel started by the tests is on the system bus of its test; without
/// a bus started, the Bluetooth page says the service is absent and dims its switch.
#[test]
fn the_bluetooth_page_without_the_service_is_dimmed_and_says_so() {
    let (mut koema_comp, mut painel, _, seen) = open_seen("bluetooth-sem-barramento", |_| {});
    koema_comp.bluetooth(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the service absent", |page| {
        page.says("O serviço de Bluetooth não está rodando")
    });
    assert!(
        !page.find("switch", "Bluetooth").unwrap().sensitive,
        "{}",
        page.dump()
    );
    assert_eq!(painel.ended, None);
}

/// The switch of the Bluetooth page is a line of the page, which the search finds; the devices
/// that BlueZ lists are lines to look at, drawn as lines, and no option: the search does not hold
/// them.
#[test]
fn the_bluetooth_switch_is_found_by_the_search_and_the_devices_are_not() {
    // not connected: the switch's line says nothing of it
    let devices = vec![paired("Zeta", "audio-headset", false, 1)];
    let (mut koema_comp, mut painel, _, seen, _fake) = open_bluetooth("bluetooth-busca", Some("on"), devices);
    koema_comp.bluetooth(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the device", |page| page.says("Zeta"));
    let sections: Vec<(String, String)> = (page.page_lines().into_iter())
        .map(|(_, section, name)| (section, name))
        .collect();
    assert!(
        sections.contains(&("Bluetooth".to_owned(), "Bluetooth".to_owned())),
        "{sections:?}"
    );
    assert!(
        sections.contains(&("Aparelhos pareados".to_owned(), "Zeta".to_owned())),
        "{sections:?}"
    );
    koema_comp.chord(&mut painel, &[CTRL, F]);
    koema_comp.type_text(&mut painel, "zeta");
    koema_comp.until(&mut painel, &seen, "nothing found", |page| {
        results_of(page) == Some(vec![("Nenhuma opção encontrada".to_owned(), String::new())])
    });
    koema_comp.type_key(&mut painel, ESC);
    koema_comp.chord(&mut painel, &[CTRL, F]);
    koema_comp.type_text(&mut painel, "bluetooth");
    // the line, in the section that has the page's name: the result says the page only
    koema_comp.until(&mut painel, &seen, "the switch found", |page| {
        results_of(page)
            .is_some_and(|shown| shown.contains(&("Bluetooth".to_owned(), "Bluetooth".to_owned())))
    });
}

/// The Bluetooth page against a fake BlueZ: the paired devices show once each,
/// as plain text, with their kind, address and battery (only for the one that tells it); a click
/// connects or disconnects; a refusal is shown in BlueZ's words; the switch switches, with the
/// keyboard too; BlueZ leaving and coming back is followed.
#[test]
fn the_bluetooth_page_follows_bluez_switches_connects_and_disconnects() {
    use private_bluez::{Connect, device};
    let devices = vec![
        paired("Fone", "audio-headset", true, 1),
        paired("<b>Teclado</b>", "input-keyboard", false, 2),
        device("De passagem", "phone", false, false),
    ];
    let (mut koema_comp, mut painel, _, seen, fake) = open_bluetooth("bluetooth-pagina", Some("on"), devices);
    let bluez = &fake.bluez;
    let switch = |page: &seen::Screen| page.find("switch", "Bluetooth").cloned().expect("the switch");
    koema_comp.bluetooth(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the paired devices, free to click", |page| {
        page.find("button", "Desconectar Fone")
            .is_some_and(|b| b.sensitive)
            && page
                .find("button", "Conectar <b>Teclado</b>")
                .is_some_and(|b| b.sensitive)
            && page.says("Conectado a Fone")
    });
    assert!(page.says("Sistema"), "the group of the page");
    assert!(switch(&page).chosen && switch(&page).sensitive, "{}", page.dump());
    // a name is from the device: text, never markup; one not paired is not listed
    assert!(page.says("<b>Teclado</b>"), "{}", page.dump());
    assert!(page.find("button", "Conectar De passagem").is_none());
    // the details: the kind and the address, and the battery only once the device tells it
    assert!(
        page.says("Conectado · Fone com microfone · AA:BB:CC:00:00:01"),
        "{}",
        page.dump()
    );
    assert!(page.says("Teclado · AA:BB:CC:00:00:02"), "{}", page.dump());
    bluez.set_battery(1, Some(80));
    koema_comp.until(&mut painel, &seen, "the battery", |page| {
        page.says("Conectado · Fone com microfone · AA:BB:CC:00:00:01 · Bateria 80%")
            && !(page.names("label").iter())
                .any(|label| label.contains("Teclado ·") && label.contains("Bateria"))
    });
    bluez.set_battery(1, None);
    koema_comp.until(&mut painel, &seen, "the battery gone", |page| {
        page.says("Conectado · Fone com microfone · AA:BB:CC:00:00:01")
    });

    // a click connects: trying for a while, then connected
    bluez.script.lock().unwrap().connect = Connect::Waits;
    seen.click(page.find("button", "Conectar <b>Teclado</b>").unwrap());
    koema_comp.until(&mut painel, &seen, "connecting", |page| {
        page.find("button", "Conectando…")
            .is_some_and(|button| !button.sensitive)
    });
    bluez.script.lock().unwrap().connect = Connect::Works;
    let page = koema_comp.until(&mut painel, &seen, "connected", |page| {
        page.find("button", "Desconectar <b>Teclado</b>").is_some() && page.says("2 aparelhos conectados")
    });
    // a click on one connected disconnects it
    seen.click(page.find("button", "Desconectar Fone").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "disconnected", |page| {
        page.find("button", "Conectar Fone").is_some() && page.says("Conectado a <b>Teclado</b>")
    });
    assert!(!bluez.connected(1) && bluez.connected(2));
    // a refusal says why
    bluez.script.lock().unwrap().connect = Connect::Fails("br-connection-page-timeout");
    seen.click(page.find("button", "Conectar Fone").unwrap());
    koema_comp.until(&mut painel, &seen, "the failure", |page| {
        page.says("Não foi possível conectar a Fone. Deixe-o ligado e perto, e tente de novo.")
            && page.find("button", "Conectar Fone").is_some_and(|b| b.sensitive)
    });
    bluez.script.lock().unwrap().connect = Connect::Works;

    // switched off: BlueZ is asked, the devices go
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(&switch(&page));
    koema_comp.until(&mut painel, &seen, "off, without the devices", |page| {
        !bluez.powered() && page.says("Desligado") && page.find("button", "Conectar Fone").is_none()
    });
    // and on again with the keyboard, which the search brings to the page's first control
    koema_comp.bluetooth(&mut painel, &seen);
    koema_comp.focus_on(&mut painel, &seen, "Bluetooth");
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.until(&mut painel, &seen, "on again", |page| {
        bluez.powered() && page.find("button", "Conectar Fone").is_some()
    });

    // BlueZ goes with the page open: dimmed, saying so; and comes back
    bluez.service.quit();
    koema_comp.until(&mut painel, &seen, "the service gone", |page| {
        page.says("O serviço de Bluetooth não está rodando") && !switch(page).sensitive
    });
    let _again = private_bluez::Bluez::start(
        &fake._bus.address,
        Some("on"),
        vec![paired("Caixa", "audio-card", false, 7)],
    );
    koema_comp.until(&mut painel, &seen, "the service back", |page| {
        page.find("button", "Conectar Caixa").is_some() && switch(page).sensitive
    });
    assert_eq!(painel.ended, None);
}

/// A paired device is forgotten after a question: Esc and Cancelar forget
/// nothing and give the keyboard back to the Esquecer of the device; Esquecer calls
/// `RemoveDevice` and the list follows; a refusal says why.
#[test]
fn a_paired_bluetooth_device_is_forgotten_after_a_question() {
    let devices = vec![
        paired("Fone", "audio-headset", false, 1),
        paired("Teclado", "input-keyboard", true, 2),
    ];
    let (mut koema_comp, mut painel, _, seen, fake) = open_bluetooth("bluetooth-esquecer", Some("on"), devices);
    let bluez = &fake.bluez;
    let removes = || {
        (bluez.service.calls().iter())
            .filter(|call| call.ends_with(" RemoveDevice"))
            .count()
    };
    koema_comp.bluetooth(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "both, free to forget", |page| {
        ["Esquecer Fone", "Esquecer Teclado"]
            .iter()
            .all(|name| page.find("button", name).is_some_and(|b| b.sensitive))
    });
    assert!(page.find("button", "Esquecer").is_none(), "no question yet");

    // a question first, the keyboard on the safe answer; Esc forgets nothing
    seen.click(page.find("button", "Esquecer Fone").unwrap());
    koema_comp.until(&mut painel, &seen, "the question, on Cancelar", |page| {
        page.says("Esquecer Fone?") && page.find("button", "Cancelar").is_some_and(|b| b.focused)
    });
    koema_comp.type_key(&mut painel, ESC);
    koema_comp.until(
        &mut painel,
        &seen,
        "the question gone, the keyboard back",
        |page| {
            !page.says("Esquecer Fone?") && page.find("button", "Esquecer Fone").is_some_and(|b| b.focused)
        },
    );
    assert_eq!(removes(), 0);

    // Cancelar forgets nothing either
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", "Esquecer Fone").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the question", |page| {
        page.find("button", "Esquecer").is_some()
    });
    seen.click(page.find("button", "Cancelar").unwrap());
    koema_comp.until(&mut painel, &seen, "the question gone", |page| {
        page.find("button", "Esquecer").is_none()
    });
    assert_eq!(removes(), 0);

    // a refusal: its words, the device stays
    bluez.script.lock().unwrap().remove_fails = Some("not-ready");
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", "Esquecer Fone").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the question", |page| {
        page.find("button", "Esquecer").is_some()
    });
    seen.click(page.find("button", "Esquecer").unwrap());
    koema_comp.until(&mut painel, &seen, "the refusal", |page| {
        page.says("Não foi possível esquecer Fone.") && page.find("button", "Esquecer Fone").is_some()
    });

    // yes: RemoveDevice, and the list follows
    bluez.script.lock().unwrap().remove_fails = None;
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", "Esquecer Fone").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the question again", |page| {
        page.find("button", "Esquecer").is_some()
    });
    seen.click(page.find("button", "Esquecer").unwrap());
    koema_comp.until(&mut painel, &seen, "forgotten", |page| {
        page.find("button", "Esquecer Fone").is_none() && page.find("button", "Esquecer").is_none()
    });
    assert_eq!(removes(), 2);
    assert!(!bluez.service.tree().contains_key(&private_bluez::device_path(1)));
    let page = koema_comp.read(&mut painel, &seen);
    assert!(page.find("button", "Esquecer Teclado").is_some());
    assert_eq!(painel.ended, None);
}

/// Long names from the devices do not widen the page: in a window as narrow
/// as the monitor the Painel keeps its sidebar of icons, and the page works from the keyboard
/// alone, down to the question before forgetting.
#[test]
fn the_bluetooth_page_works_from_the_keyboard_in_a_narrow_window() {
    let long = "Um aparelho com um nome muito, muito, muito longo mesmo";
    let devices = vec![
        paired(long, "audio-headset", true, 1),
        paired("Teclado", "input-keyboard", false, 2),
    ];
    let (mut koema_comp, mut painel, _, seen, _fake) = open_bluetooth("bluetooth-estreita", Some("on"), devices);
    koema_comp.bluetooth(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "the devices", |page| {
        page.find("button", &format!("Desconectar {long}")).is_some()
    });
    koema_comp.narrow(&mut painel);
    let window = koema_comp.state.space.elements().next().unwrap().geometry();
    assert!(window.size.w <= 700, "{window:?}");
    // from the switch, by Tab, to the long name's Esquecer, and the question on Cancelar
    koema_comp.focus_on(&mut painel, &seen, "Bluetooth");
    let forget = format!("Esquecer {long}");
    koema_comp.tab_until(&mut painel, &seen, &[TAB], "button", &forget);
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "the question, on Cancelar", |page| {
        page.find("button", "Cancelar").is_some_and(|b| b.focused)
    });
    koema_comp.type_key(&mut painel, ESC);
    koema_comp.until(&mut painel, &seen, "the keyboard back on Esquecer", |page| {
        page.find("button", &forget).is_some_and(|b| b.focused) && page.find("button", "Cancelar").is_none()
    });
    // and Space on the button before it disconnects the device
    koema_comp.tab_until(
        &mut painel,
        &seen,
        &[SHIFT, TAB],
        "button",
        &format!("Desconectar {long}"),
    );
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.until(&mut painel, &seen, "disconnected", |page| {
        page.find("button", &format!("Conectar {long}")).is_some()
    });
    assert_eq!(painel.ended, None);
}

impl KoemaComp {
    /// Types `digits` (0 to 9) on the top row of a US keyboard.
    fn type_digits(&mut self, painel: &mut Painel, digits: &str) {
        for digit in digits.chars() {
            let n = digit.to_digit(10).expect("a digit");
            self.type_key(painel, if n == 0 { 11 } else { n + 1 });
        }
    }
}

/// [`open_bluetooth`] with a paired device, and `found` (by number, from 4) coming up once a
/// client looks for devices, as BlueZ finds them.
fn open_pairing(
    name: &str,
    found: Vec<(u8, private_objects::Interfaces)>,
) -> (KoemaComp, Painel, PathBuf, Seen, FakeBluetooth) {
    let devices = vec![paired("Fone", "audio-headset", false, 1)];
    let opened = open_bluetooth(name, Some("on"), devices);
    let appear = found
        .into_iter()
        .map(|(n, device)| (private_bluez::device_path(n), device));
    opened.4.bluez.script.lock().unwrap().appear = appear.collect();
    opened
}

/// What is not the Painel's to show of a pairing: nowhere in the reading of the screen, in a
/// description, or in the Painel's log.
fn never_said_of(koema_comp: &mut KoemaComp, painel: &mut Painel, seen: &Seen, config: &Path, word: &str) {
    let page = koema_comp.read(painel, seen);
    assert!(!page.dump().contains(word), "{}", page.dump());
    for node in page.nodes() {
        assert!(!seen.description(node).contains(word), "{node:?}");
    }
    assert!(!log_of(config).contains(word), "the Painel's log");
}

/// The Painel is BlueZ's agent and looks for devices, visible to
/// them, only while the Bluetooth page is shown: another page, the radio off, the page again.
#[test]
fn the_painel_registers_the_agent_and_looks_for_devices_only_while_the_bluetooth_page_is_shown() {
    let found = vec![(4, private_bluez::device("Celular", "phone", false, false))];
    let (mut koema_comp, mut painel, _, seen, fake) = open_pairing("bluetooth-agente-pagina", found);
    let bluez = &fake.bluez;
    let given_back = || !bluez.agent().0 && !bluez.discovering() && !bluez.discoverable();
    assert!(
        bluez.events().is_empty(),
        "nothing asked of BlueZ before the page is shown"
    );
    koema_comp.bluetooth(&mut painel, &seen);
    let page = koema_comp.until(
        &mut painel,
        &seen,
        "the agent, the discovery, the visibility",
        |page| {
            bluez.agent() == (true, true)
                && bluez.discovering()
                && bluez.discoverable()
                && page.find("button", "Parear Celular").is_some_and(|b| b.sensitive)
        },
    );
    // a section of its own, the device by its name and kind, the paired ones apart
    assert!(page.says("Aparelhos por perto"), "{}", page.dump());
    assert!(page.says("Celular"), "{}", page.dump());
    assert!(page.find("button", "Conectar Fone").is_some());

    // another page: all given back
    koema_comp.go(&mut painel, &seen, "claro ou escuro");
    koema_comp.until(&mut painel, &seen, "all given back", |_| given_back());
    let events = bluez.events();
    assert!(events.contains(&"StopDiscovery".to_owned()), "{events:?}");
    assert_eq!(
        events.last().map(String::as_str),
        Some("UnregisterAgent"),
        "{events:?}"
    );

    // and the page again: asked again
    koema_comp.bluetooth(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "asked again", |page| {
        bluez.agent() == (true, true)
            && bluez.discovering()
            && bluez.discoverable()
            && page.find("button", "Parear Celular").is_some()
    });

    // the radio off: given back, the section gone, the page still there
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("switch", "Bluetooth").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "off, all given back", |page| {
        !bluez.powered() && given_back() && !page.says("Aparelhos por perto")
    });
    assert!(page.says("Desligado"), "{}", page.dump());
    // and on again, with the page shown: asked again by itself
    seen.click(page.find("switch", "Bluetooth").unwrap());
    koema_comp.until(&mut painel, &seen, "on, asked again", |page| {
        bluez.powered() && bluez.agent().0 && bluez.discovering() && page.says("Aparelhos por perto")
    });
    assert_eq!(painel.ended, None);
}

/// A pairing that asks to compare a code: the page says which
/// and the keyboard is on Cancelar; Esc and Cancelar answer Rejected and say so in plain words;
/// Parear pairs, trusts and connects, and the device moves to the paired ones.
#[test]
fn a_bluetooth_device_is_paired_after_comparing_a_code_and_cancelar_or_esc_refuses_it() {
    let found = vec![
        (4, private_bluez::device("Celular", "phone", false, false)),
        (5, private_bluez::device("Caixa", "audio-card", false, false)),
    ];
    let (mut koema_comp, mut painel, config, seen, fake) = open_pairing("bluetooth-parear-codigo", found);
    let bluez = &fake.bluez;
    bluez.pairing(4, private_bluez::Pairing::Confirm(123_456));
    bluez.pairing(5, private_bluez::Pairing::Confirm(7));
    koema_comp.bluetooth(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "both found", |page| {
        page.find("button", "Parear Celular").is_some() && page.find("button", "Parear Caixa").is_some()
    });
    assert!(page.find("button", "Parear").is_none(), "no question yet");

    // Esc refuses
    seen.click(page.find("button", "Parear Caixa").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the question, on Cancelar", |page| {
        page.says("Confirme que o código 000007 aparece em Caixa")
            && page.find("button", "Cancelar").is_some_and(|b| b.focused)
            && page.find("button", "Pareando…").is_some()
    });
    assert!(page.find("button", "Parear").is_some());
    koema_comp.type_key(&mut painel, ESC);
    koema_comp.until(&mut painel, &seen, "refused, in plain words", |page| {
        page.says("O pareamento foi cancelado.")
            && page.find("button", "Parear").is_none()
            && page.find("button", "Parear Caixa").is_some_and(|b| b.sensitive)
    });
    assert_eq!(bluez.answers(), ["RequestConfirmation org.bluez.Error.Rejected"]);

    // Cancelar refuses
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", "Parear Caixa").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the question again", |page| {
        page.find("button", "Cancelar").is_some()
    });
    assert!(
        !page.says("O pareamento foi cancelado."),
        "a new try takes the old error away"
    );
    seen.click(page.find("button", "Cancelar").unwrap());
    koema_comp.until(&mut painel, &seen, "refused again", |page| {
        page.says("O pareamento foi cancelado.") && page.find("button", "Cancelar").is_none()
    });
    assert_eq!(bluez.answers().len(), 2);
    assert!(!bluez.events().iter().any(|event| event.starts_with("Trusted")));

    // Parear, from the keyboard: Tab goes to it from Cancelar
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", "Parear Celular").unwrap());
    koema_comp.until(&mut painel, &seen, "the question, on Cancelar", |page| {
        page.says("Confirme que o código 123456 aparece em Celular")
            && page.find("button", "Cancelar").is_some_and(|b| b.focused)
    });
    koema_comp.tab_until(&mut painel, &seen, &[TAB], "button", "Parear");
    koema_comp.wait(&mut painel, second_enter::READ);
    koema_comp.type_key(&mut painel, ENTER);
    let page = koema_comp.until(&mut painel, &seen, "paired, trusted and connected", |page| {
        page.find("button", "Desconectar Celular").is_some()
            && page.find("button", "Parear Celular").is_none()
            && page.find("button", "Parear").is_none()
    });
    assert!(
        page.find("button", "Parear Caixa").is_some(),
        "the other stays found"
    );
    assert_eq!(bluez.answers()[2], "RequestConfirmation ok");
    assert_eq!(bluez.answers().len(), 3, "each question answered once");
    assert!(
        bluez
            .events()
            .contains(&format!("Trusted {}", private_bluez::device_path(4)))
    );
    assert!(bluez.connected(4));
    assert_eq!(painel.ended, None);
    let log = log_of(&config);
    assert!(!log.contains("CRITICAL") && !log.contains("panicked"), "{log}");
}

/// A PIN is typed from the keyboard in a field that hides it;
/// Parear waits for one of 1 to 16 characters; a wrong one is refused by the device and said in
/// plain words; the PIN is never in the reading of the screen, a description or the Painel's log,
/// and the field is empty when the question comes again.
#[test]
fn a_bluetooth_pin_is_typed_from_the_keyboard_and_is_never_shown_or_logged() {
    let found = vec![(
        4,
        private_bluez::device("Fone antigo", "audio-headset", false, false),
    )];
    let (mut koema_comp, mut painel, config, seen, fake) = open_pairing("bluetooth-parear-pin", found);
    let bluez = &fake.bluez;
    bluez.pairing(4, private_bluez::Pairing::Pin("0000"));
    koema_comp.bluetooth(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "found", |page| {
        page.find("button", "Parear Fone antigo").is_some()
    });
    seen.click(page.find("button", "Parear Fone antigo").unwrap());
    let question = "Digite o PIN de Fone antigo";
    let parear = |page: &seen::Screen| page.find("button", "Parear").cloned().expect("Parear");
    let page = koema_comp.until(&mut painel, &seen, "the question, on the field", |page| {
        text_box(page, question).is_some_and(|field| field.focused)
    });
    assert!(page.says(question));
    // nothing typed: nothing to send
    assert!(!parear(&page).sensitive);
    assert_eq!(seen.description(&parear(&page)), "O PIN tem de 1 a 16 caracteres");

    // a wrong PIN: sent from the keyboard, refused by the device
    koema_comp.type_digits(&mut painel, "1234");
    let page = koema_comp.until(&mut painel, &seen, "typed", |page| parear(page).sensitive);
    let field = text_box(&page, question).unwrap();
    assert_ne!(seen.text(&field), "1234", "hidden");
    never_said_of(&mut koema_comp, &mut painel, &seen, &config, "1234");
    koema_comp.type_key(&mut painel, ENTER);
    let page = koema_comp.until(
        &mut painel,
        &seen,
        "refused by the device, in plain words",
        |page| {
            page.says("Não foi possível parear: o código não confere ou o aparelho recusou.")
                && text_box(page, question).is_none()
        },
    );
    assert!(
        !page.says("refused") && !page.says("org.bluez"),
        "{}",
        page.dump()
    );
    never_said_of(&mut koema_comp, &mut painel, &seen, &config, "1234");

    // the question again: the field is empty; the right PIN pairs
    seen.click(page.find("button", "Parear Fone antigo").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the question again, empty", |page| {
        text_box(page, question).is_some_and(|field| field.focused && seen.text(&field).is_empty())
    });
    assert!(!parear(&page).sensitive);
    koema_comp.type_digits(&mut painel, "0000");
    never_said_of(&mut koema_comp, &mut painel, &seen, &config, "0000");
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "paired", |page| {
        page.find("button", "Desconectar Fone antigo").is_some() && text_box(page, question).is_none()
    });
    assert_eq!(bluez.answers(), ["RequestPinCode ok", "RequestPinCode ok"]);
    never_said_of(&mut koema_comp, &mut painel, &seen, &config, "0000");
    assert_eq!(painel.ended, None);
}

/// A code shown to type on the device has only Cancelar; a device
/// that starts a pairing with no code is asked about (Cancelar has the keyboard, Esc refuses);
/// BlueZ's `Cancel` closes the question; a refused pairing says why in plain words; a page left
/// with a question open answers it.
#[test]
fn bluetooth_questions_without_a_code_to_compare_are_shown_and_answered_once() {
    let found = vec![
        (
            4,
            private_bluez::device("Teclado", "input-keyboard", false, false),
        ),
        (5, private_bluez::device("Mouse", "input-mouse", false, false)),
        (6, private_bluez::device("Relógio", "", false, false)),
    ];
    let (mut koema_comp, mut painel, _, seen, fake) = open_pairing("bluetooth-parear-perguntas", found);
    let bluez = &fake.bluez;
    bluez.pairing(4, private_bluez::Pairing::Display(51));
    bluez.pairing(
        6,
        private_bluez::Pairing::Fails("org.bluez.Error.AuthenticationTimeout"),
    );
    koema_comp.bluetooth(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "found", |page| {
        page.find("button", "Parear Teclado").is_some() && page.find("button", "Parear Relógio").is_some()
    });

    // a code to type on the device: only Cancelar, until the pairing ends
    seen.click(page.find("button", "Parear Teclado").unwrap());
    koema_comp.until(&mut painel, &seen, "the code, on Cancelar", |page| {
        page.says("Digite 000051 em Teclado e aperte Enter")
            && page.find("button", "Cancelar").is_some_and(|b| b.focused)
            && page.find("button", "Parear").is_none()
    });
    bluez.finish_display(4);
    koema_comp.until(&mut painel, &seen, "paired, the code gone", |page| {
        page.find("button", "Desconectar Teclado").is_some() && page.find("button", "Cancelar").is_none()
    });

    // a refusal by the device: in plain words
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", "Parear Relógio").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the device did not answer", |page| {
        page.says("O aparelho não respondeu a tempo. Tente de novo.")
    });
    assert!(
        !page.says("org.bluez") && !page.says("refused"),
        "{}",
        page.dump()
    );

    // a device that starts a pairing: Esc refuses, once
    bluez.incoming_authorization(5);
    koema_comp.until(&mut painel, &seen, "asked, on Cancelar", |page| {
        page.says("Mouse quer parear com este computador")
            && page.find("button", "Cancelar").is_some_and(|b| b.focused)
    });
    koema_comp.type_key(&mut painel, ESC);
    koema_comp.until(&mut painel, &seen, "refused", |page| {
        page.find("button", "Cancelar").is_none()
    });
    assert_eq!(
        bluez.answers().last().map(String::as_str),
        Some("RequestAuthorization org.bluez.Error.Rejected")
    );

    // and one that is allowed, from the keyboard
    bluez.incoming_authorization(5);
    koema_comp.until(&mut painel, &seen, "asked again", |page| {
        page.find("button", "Parear").is_some() && page.says("Mouse quer parear com este computador")
    });
    koema_comp.tab_until(&mut painel, &seen, &[TAB], "button", "Parear");
    koema_comp.wait(&mut painel, second_enter::READ);
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "allowed", |page| {
        page.find("button", "Cancelar").is_none()
    });
    assert_eq!(
        bluez.answers().last().map(String::as_str),
        Some("RequestAuthorization ok")
    );

    // BlueZ takes a question back: it goes
    bluez.incoming_authorization(5);
    koema_comp.until(&mut painel, &seen, "asked a third time", |page| {
        page.find("button", "Cancelar").is_some()
    });
    bluez.tell_agent("Cancel");
    koema_comp.until(&mut painel, &seen, "taken back", |page| {
        page.find("button", "Cancelar").is_none()
    });
    assert_eq!(bluez.answers().last().map(String::as_str), Some("Cancel ok"));

    // the page left with a question open: answered, once
    bluez.incoming_authorization(5);
    koema_comp.until(&mut painel, &seen, "asked a fourth time", |page| {
        page.find("button", "Cancelar").is_some()
    });
    let before = bluez.answers().len();
    koema_comp.go(&mut painel, &seen, "claro ou escuro");
    koema_comp.until(&mut painel, &seen, "answered and all given back", |_| {
        bluez.answers().len() == before + 1 && !bluez.agent().0
    });
    assert_eq!(
        bluez.answers()[before],
        "RequestAuthorization org.bluez.Error.Rejected"
    );
    koema_comp.bluetooth(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the page again, with no question", |page| {
        page.find("button", "Parear Mouse").is_some()
    });
    assert!(page.find("button", "Cancelar").is_none() && !page.says("O aparelho não respondeu"));
    assert_eq!(bluez.answers().len(), before + 1);
    assert_eq!(painel.ended, None);
}

/// In a window as narrow as the monitor the found devices and
/// the question work from the keyboard alone, with a name too long for the line.
#[test]
fn pairing_works_from_the_keyboard_in_a_narrow_window() {
    let long = "Um aparelho com um nome muito, muito, muito longo mesmo";
    let found = vec![
        (4, private_bluez::device(long, "audio-headset", false, false)),
        (5, private_bluez::device("Caixa", "audio-card", false, false)),
    ];
    let (mut koema_comp, mut painel, _, seen, fake) = open_pairing("bluetooth-parear-estreita", found);
    let bluez = &fake.bluez;
    bluez.pairing(4, private_bluez::Pairing::Confirm(654_321));
    koema_comp.bluetooth(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "found", |page| {
        page.find("button", &format!("Parear {long}")).is_some()
            && page.find("button", "Parear Caixa").is_some()
    });
    koema_comp.narrow(&mut painel);
    let window = koema_comp.state.space.elements().next().unwrap().geometry();
    assert!(window.size.w <= 700, "{window:?}");
    koema_comp.focus_on(&mut painel, &seen, "Bluetooth");
    let pair = format!("Parear {long}");
    koema_comp.tab_until(&mut painel, &seen, &[TAB], "button", &pair);
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "the question, on Cancelar", |page| {
        page.says(&format!("Confirme que o código 654321 aparece em {long}"))
            && page.find("button", "Cancelar").is_some_and(|b| b.focused)
    });
    // Tab goes to Parear, and Enter on it pairs
    koema_comp.tab_until(&mut painel, &seen, &[TAB], "button", "Parear");
    koema_comp.wait(&mut painel, second_enter::READ);
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "paired", |page| {
        page.find("button", &format!("Desconectar {long}")).is_some()
    });
    assert_eq!(bluez.answers(), ["RequestConfirmation ok"]);
    let window = koema_comp.state.space.elements().next().unwrap().geometry();
    assert!(window.size.w <= 700, "{window:?}");
    assert_eq!(painel.ended, None);
}

/// Not compared: pictures of the Bluetooth page in the Painel's dark and light
/// looks, in its own window and maximised on a monitor 700 px wide, with the paired devices (a long
/// name, one with its battery), the question before forgetting, the radio off and the service
/// gone. Run with the folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_bluetooth_page() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let devices = vec![
        paired("Fone do mantenedor", "audio-headset", true, 1),
        paired(
            "Um aparelho com um nome muito, muito, muito longo mesmo",
            "input-keyboard",
            false,
            2,
        ),
        paired("Mouse", "input-mouse", true, 3),
        paired("Celular", "phone", false, 4),
        paired("<b>Caixa</b> de som", "audio-card", false, 5),
    ];
    let (mut koema_comp, mut painel, config, seen, fake) =
        open_bluetooth("fotos-bluetooth-pagina", Some("on"), devices);
    koema_comp.bluetooth(&mut painel, &seen);
    fake.bluez.set_battery(1, Some(80));
    fake.bluez.set_battery(3, Some(15));
    koema_comp.until(&mut painel, &seen, "the batteries", |page| {
        page.says("Conectado · Fone com microfone · AA:BB:CC:00:00:01 · Bateria 80%")
    });
    let shoot = |koema_comp: &mut KoemaComp,
                 painel: &mut Painel,
                 camera: &mut camera::Camera,
                 state: &str,
                 width: &str| {
        for (scheme, look) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
            std::fs::write(config.join("shell.toml"), look).unwrap();
            koema_comp.wait(painel, Duration::from_secs(1));
            let output = koema_comp.outputs[0].clone();
            camera.take(
                &mut koema_comp.state,
                &output,
                &format!("painel-bluetooth-{state}-{scheme}-{width}"),
            );
        }
    };
    for width in ["larga", "estreita"] {
        if width == "estreita" {
            koema_comp.narrow(&mut painel);
        }
        shoot(&mut koema_comp, &mut painel, &mut camera, "lista", width);
        let page = koema_comp.read(&mut painel, &seen);
        seen.click(page.find("button", "Esquecer Fone do mantenedor").unwrap());
        koema_comp.until(&mut painel, &seen, "the question", |page| {
            page.says("Esquecer Fone do mantenedor?")
        });
        shoot(&mut koema_comp, &mut painel, &mut camera, "esquecer", width);
        koema_comp.type_key(&mut painel, ESC);
        koema_comp.until(&mut painel, &seen, "the question gone", |page| {
            !page.says("Esquecer Fone do mantenedor?")
        });
    }
    // the radio off, then the service gone: the page dimmed and saying so
    fake.bluez.set_power_state("off");
    koema_comp.until(&mut painel, &seen, "off", |page| page.says("Desligado"));
    shoot(&mut koema_comp, &mut painel, &mut camera, "desligado", "estreita");
    fake.bluez.service.quit();
    koema_comp.until(&mut painel, &seen, "the service gone", |page| {
        page.says("O serviço de Bluetooth não está rodando")
    });
    shoot(&mut koema_comp, &mut painel, &mut camera, "sem-servico", "estreita");
}

/// Not compared: pictures of the Bluetooth page's pairing in the
/// Painel's dark and light looks, in its own window and maximised on a monitor 700 px wide: the
/// devices found, a code to compare, a PIN being typed, a code to type on the device, a device that
/// asks to pair, and a refusal said in plain words. Run with the folder for the PNGs in
/// `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_bluetooth_pairing() {
    use private_bluez::{Pairing, device};
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let found = vec![
        (4, device("Celular do mantenedor", "phone", false, false)),
        (5, device("Fone antigo", "audio-headset", false, false)),
        (
            6,
            device(
                "Um aparelho com um nome muito, muito, muito longo mesmo",
                "input-keyboard",
                false,
                false,
            ),
        ),
        (7, device("Caixa de som", "audio-card", false, false)),
    ];
    let (mut koema_comp, mut painel, config, seen, fake) = open_pairing("fotos-bluetooth-parear", found);
    let bluez = &fake.bluez;
    bluez.pairing(4, Pairing::Confirm(123_456));
    bluez.pairing(5, Pairing::Pin("0000"));
    bluez.pairing(6, Pairing::Display(51));
    bluez.pairing(7, Pairing::Fails("org.bluez.Error.AuthenticationFailed"));
    koema_comp.bluetooth(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "found", |page| {
        page.find("button", "Parear Caixa de som").is_some()
    });
    let shoot = |koema_comp: &mut KoemaComp,
                 painel: &mut Painel,
                 camera: &mut camera::Camera,
                 state: &str,
                 width: &str| {
        for (scheme, look) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
            std::fs::write(config.join("shell.toml"), look).unwrap();
            koema_comp.wait(painel, Duration::from_secs(1));
            let output = koema_comp.outputs[0].clone();
            camera.take(
                &mut koema_comp.state,
                &output,
                &format!("painel-bluetooth2-{state}-{scheme}-{width}"),
            );
        }
    };
    for width in ["larga", "estreita"] {
        if width == "estreita" {
            koema_comp.narrow(&mut painel);
        }
        shoot(&mut koema_comp, &mut painel, &mut camera, "perto", width);

        let page = koema_comp.read(&mut painel, &seen);
        seen.click(page.find("button", "Parear Celular do mantenedor").unwrap());
        koema_comp.until(&mut painel, &seen, "the code", |page| {
            page.says("Confirme que o código 123456 aparece em Celular do mantenedor")
        });
        shoot(&mut koema_comp, &mut painel, &mut camera, "confirmar", width);
        koema_comp.type_key(&mut painel, ESC);
        koema_comp.until(&mut painel, &seen, "refused", |page| {
            page.says("O pareamento foi cancelado.")
        });
        shoot(&mut koema_comp, &mut painel, &mut camera, "cancelado", width);

        let page = koema_comp.read(&mut painel, &seen);
        seen.click(page.find("button", "Parear Fone antigo").unwrap());
        koema_comp.until(&mut painel, &seen, "the PIN's field", |page| {
            text_box(page, "Digite o PIN de Fone antigo").is_some_and(|field| field.focused)
        });
        shoot(&mut koema_comp, &mut painel, &mut camera, "pin-vazio", width);
        koema_comp.type_digits(&mut painel, "1234");
        koema_comp.until(&mut painel, &seen, "typed", |page| {
            page.find("button", "Parear").is_some_and(|b| b.sensitive)
        });
        shoot(&mut koema_comp, &mut painel, &mut camera, "pin-digitado", width);
        koema_comp.type_key(&mut painel, ESC);
        koema_comp.until(&mut painel, &seen, "refused", |page| {
            page.find("button", "Cancelar").is_none()
        });

        let page = koema_comp.read(&mut painel, &seen);
        seen.click(page.find("button", "Parear Caixa de som").unwrap());
        koema_comp.until(&mut painel, &seen, "the failure", |page| {
            page.says("Não foi possível parear: o código não confere ou o aparelho recusou.")
        });
        shoot(&mut koema_comp, &mut painel, &mut camera, "falha", width);

        let long = "Um aparelho com um nome muito, muito, muito longo mesmo";
        // by keyboard: below what the narrow window shows
        koema_comp.tab_until(&mut painel, &seen, &[TAB], "button", &format!("Parear {long}"));
        koema_comp.type_key(&mut painel, ENTER);
        koema_comp.until(&mut painel, &seen, "the code to type", |page| {
            page.says(&format!("Digite 000051 em {long} e aperte Enter"))
                && page.find("button", "Cancelar").is_some()
        });
        shoot(&mut koema_comp, &mut painel, &mut camera, "exibir", width);
        koema_comp.type_key(&mut painel, ESC);
        koema_comp.until(&mut painel, &seen, "refused", |page| {
            page.find("button", "Cancelar").is_none()
        });

        bluez.incoming_authorization(7);
        koema_comp.until(&mut painel, &seen, "asked", |page| {
            page.says("Caixa de som quer parear com este computador")
        });
        shoot(&mut koema_comp, &mut painel, &mut camera, "autorizar", width);
        koema_comp.type_key(&mut painel, ESC);
        koema_comp.until(&mut painel, &seen, "refused", |page| {
            page.find("button", "Cancelar").is_none()
        });
    }
}

/// [`open_seen`] with a private sound server in the Painel's runtime folder, with a null sink for
/// each of `sinks` and a microphone for each of `sources`; `None` when this machine cannot run one.
fn open_sound(
    name: &str,
    sinks: &[&str],
    sources: &[&str],
) -> Option<(KoemaComp, Painel, Seen, private_sound::Sound, PathBuf)> {
    let mut sound = None;
    // the runtime folder is called `runtime-{name}`, and the Painel's PULSE_SERVER is the server of
    // that name
    let (koema_comp, painel, config, seen) = open_seen(name, |_| {
        sound = private_sound::Sound::start_with_microphones(&format!("runtime-{name}"), sinks, sources);
    });
    Some((koema_comp, painel, seen, sound?, config))
}

impl KoemaComp {
    /// The Som page, chosen by the search, once its Aplicativos card is there.
    fn som(&mut self, painel: &mut Painel, seen: &Seen) -> seen::Screen {
        self.go(painel, seen, "som");
        self.until(painel, seen, "the Som page", |page| page.says("Aplicativos"))
    }
}

/// The server's number of the one stream of sound there is.
fn stream_number(sound: &private_sound::Sound) -> String {
    let listed = sound.pactl(&["list", "short", "sink-inputs"]);
    listed.split_whitespace().next().unwrap_or_default().to_owned()
}

/// The default output changes and the sound server hangs at once, for longer than libpulse waits for an
/// answer (30 seconds). When it goes on, the page shows the new one with no other change on the server.
#[test]
fn after_a_long_hang_of_the_server_the_som_page_is_right_by_itself() {
    let Some((mut koema_comp, mut painel, seen, sound, _)) = open_sound("som-trava", &["a", "b"], &["mic"])
    else {
        return;
    };
    sound.pactl(&["set-sink-volume", "a", "55%"]);
    koema_comp.som(&mut painel, &seen);
    let shows = |page: &seen::Screen, output: &str, volume: f64| {
        page.find("combo box", output).is_some()
            && page
                .find("slider", &format!("Volume de {output}"))
                .is_some_and(|slider| seen.value(slider) == volume)
    };
    koema_comp.until(&mut painel, &seen, "a the default", |page| shows(page, "a", 55.0));
    sound.change_and_freeze(painel.child.id(), "b", "30%");
    koema_comp.wait(&mut painel, Duration::from_secs(32));
    sound.thaw_pulse();
    koema_comp.until(&mut painel, &seen, "b the default", |page| shows(page, "b", 30.0));
}

/// The Som page lists the outputs and the microphones of a private sound
/// server, chooses the default of each, moves the volume and the mute of the default, and shows a
/// program's row while it plays; a name with markup is plain text.
#[test]
fn the_som_page_lists_chooses_and_sets_the_volume_and_mute() {
    let Some((mut koema_comp, mut painel, seen, mut sound, _)) =
        open_sound("som-pagina", &["a", "b"], &["mic", "mic2"])
    else {
        return;
    };
    sound.pactl(&["set-sink-volume", "a", "55%"]);
    sound.pactl(&["set-source-volume", "mic", "35%"]);
    sound.set_default_source("mic");
    koema_comp.som(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the devices", |page| {
        // the two lists, each at the device the server has as the default
        page.names("combo box") == ["a", "mic"]
            && page.says("Nenhum aplicativo tocando som")
            && page
                .find("slider", "Volume de a")
                .is_some_and(|slider| seen.value(slider) == 55.0)
            && page
                .find("slider", "Volume de mic")
                .is_some_and(|slider| seen.value(slider) == 35.0)
    });
    assert!(
        !page.says("O servidor de som não está rodando"),
        "{}",
        page.dump()
    );

    // choosing the other output from its list: the server's choice, which a session manager
    // would act on
    koema_comp.tab_to(&mut painel, &seen, "toggle button", "a");
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.wait(&mut painel, Duration::from_millis(400));
    koema_comp.type_key(&mut painel, DOWN);
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "b chosen", |page| {
        page.find("combo box", "b").is_some()
            && sound
                .configured("default.configured.audio.sink")
                .is_some_and(|name| name.contains("\"b\""))
    });
    koema_comp.tab_to(&mut painel, &seen, "toggle button", "mic");
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.wait(&mut painel, Duration::from_millis(400));
    koema_comp.type_key(&mut painel, DOWN);
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "mic2 chosen", |page| {
        page.find("combo box", "mic2").is_some()
            && sound
                .configured("default.configured.audio.source")
                .is_some_and(|name| name.contains("\"mic2\""))
    });

    // a device plugged in joins the list and never takes the default: the list is given what the
    // server says, which it does not send back
    sound.pactl(&[
        "load-module",
        "module-null-sink",
        "sink_name=c",
        "sink_properties=device.description=c",
    ]);
    koema_comp.until(&mut painel, &seen, "c in the list", |page| {
        // the list's own items are not in the tree until it is open: the output's device is
        // still b, and so is the server's
        page.find("combo box", "b").is_some()
    });
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    assert!(
        sound
            .configured("default.configured.audio.sink")
            .is_some_and(|name| name.contains("\"b\"")),
        "the default stays b"
    );
    assert!(
        sound.pactl(&["list", "short", "sinks"]).contains('c'),
        "c was plugged in"
    );

    // the server's default moved with the choice: the controls are b's now
    sound.pactl(&["set-sink-volume", "b", "30%"]);
    koema_comp.until(&mut painel, &seen, "b's volume", |page| {
        page.find("slider", "Volume de b")
            .is_some_and(|slider| seen.value(slider) == 30.0)
    });
    // the slider by the keyboard, once it has it
    // back from the microphone, which it is before: forward would go round through the sidebar,
    // where Tab chooses each page in turn, the last of them Energia and no longer Som
    koema_comp.back_to(&mut painel, &seen, "slider", "Volume de b");
    koema_comp.type_key(&mut painel, RIGHT);
    koema_comp.until(&mut painel, &seen, "31% on the server", |_| {
        sound.pactl(&["get-sink-volume", "b"]).contains("31%")
    });
    // a click on the mute, and the other program's change of it shows
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", "Silenciar b").unwrap());
    koema_comp.until(&mut painel, &seen, "muted", |page| {
        sound.pactl(&["get-sink-mute", "b"]).contains("yes")
            && page.find("button", "Ativar o som de b").is_some()
    });
    sound.pactl(&["set-sink-mute", "b", "no"]);
    koema_comp.until(&mut painel, &seen, "unmuted by the server", |page| {
        page.find("button", "Silenciar b").is_some()
    });
    sound.pactl(&["set-sink-volume", "b", "20%"]);
    koema_comp.until(&mut painel, &seen, "the slider follows the server", |page| {
        page.find("slider", "Volume de b")
            .is_some_and(|slider| seen.value(slider) == 20.0)
    });
    // what the server told is no change asked: the volume is what the server set
    assert!(sound.pactl(&["get-sink-volume", "b"]).contains("20%"));

    // a program's row comes with it, with its volume and mute, and goes when it stops
    let player = sound.play("Tocador", &["application.icon_name=nao-existe-no-tema"]);
    let page = koema_comp.until(&mut painel, &seen, "its row", |page| {
        page.find("slider", "Volume de Tocador").is_some() && !page.says("Nenhum aplicativo tocando som")
    });
    seen.click(page.find("button", "Silenciar Tocador").unwrap());
    koema_comp.until(&mut painel, &seen, "its mute", |_| {
        sound.pactl(&["list", "sink-inputs"]).contains("Mute: yes")
    });
    koema_comp.tab_to(&mut painel, &seen, "slider", "Volume de Tocador");
    koema_comp.type_key(&mut painel, RIGHT);
    koema_comp.until(&mut painel, &seen, "its volume", |_| {
        sound.pactl(&["list", "sink-inputs"]).contains(" 1% ")
    });
    sound.stop_player(player);
    koema_comp.until(&mut painel, &seen, "its row gone", |page| {
        page.find("slider", "Volume de Tocador").is_none() && page.says("Nenhum aplicativo tocando som")
    });
    assert_eq!(painel.ended, None);
}

/// What a program says of itself is plain text on the Som page.
#[test]
fn the_som_page_shows_a_programs_name_as_plain_text() {
    let Some((mut koema_comp, mut painel, seen, mut sound, _)) = open_sound("som-texto", &["a"], &[]) else {
        return;
    };
    koema_comp.som(&mut painel, &seen);
    sound.play("<b>Negrito</b>", &[]);
    let page = koema_comp.until(&mut painel, &seen, "its row", |page| page.says("<b>Negrito</b>"));
    assert!(
        page.find("slider", "Volume de <b>Negrito</b>").is_some(),
        "{}",
        page.dump()
    );
    // no microphone: the card says so
    assert!(page.says("Nenhum microfone"), "{}", page.dump());
    assert_eq!(painel.ended, None);
}

/// With no sound server running, the page says so and has no control.
#[test]
fn the_som_page_without_a_sound_server_says_so() {
    let (mut koema_comp, mut painel, _, seen) = open_seen("som-sem-servidor", |_| {});
    koema_comp.go(&mut painel, &seen, "som");
    let page = koema_comp.until(&mut painel, &seen, "the page saying so", |page| {
        page.says("O servidor de som não está rodando")
    });
    assert!(page.all("slider").is_empty(), "{}", page.dump());
    assert_eq!(painel.ended, None);
}

/// Not compared: pictures of the Som page in the Painel's dark and light
/// looks, in its own window and maximised on a monitor 700 px wide: two outputs and two
/// microphones, programs with a long name and with markup, and no sound server. Run with the
/// folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_som_page() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let Some((mut koema_comp, mut painel, seen, mut sound, config)) =
        open_sound("fotos-som-pagina", &["a", "b"], &["mic", "mic2"])
    else {
        return;
    };
    sound.pactl(&["set-sink-volume", "a", "70%"]);
    sound.pactl(&["set-source-volume", "mic", "35%"]);
    sound.set_default_source("mic");
    let shoot = |koema_comp: &mut KoemaComp,
                 painel: &mut Painel,
                 camera: &mut camera::Camera,
                 state: &str,
                 width: &str| {
        for (scheme, look) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
            std::fs::write(config.join("shell.toml"), look).unwrap();
            koema_comp.wait(painel, Duration::from_secs(1));
            let output = koema_comp.outputs[0].clone();
            camera.take(
                &mut koema_comp.state,
                &output,
                &format!("painel-som-{state}-{scheme}-{width}"),
            );
        }
    };
    koema_comp.som(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "the devices", |page| {
        page.find("combo box", "mic").is_some()
    });
    shoot(&mut koema_comp, &mut painel, &mut camera, "vazia", "larga");
    sound.play("Firefox", &["application.icon_name=firefox"]);
    sound.play(
        "<b>Negrito</b> com um nome muito, muito, muito comprido mesmo",
        &[],
    );
    sound.play("Sem Icone", &[]);
    koema_comp.until(&mut painel, &seen, "the rows", |page| {
        page.find("slider", "Volume de Firefox").is_some()
            && page.find("slider", "Volume de Sem Icone").is_some()
    });
    let number = stream_number(&sound);
    sound.pactl(&["set-sink-input-volume", &number, "60%"]);
    sound.pactl(&["set-sink-input-mute", &number, "yes"]);
    koema_comp.until(&mut painel, &seen, "the first muted", |page| {
        page.find("button", "Ativar o som de Firefox").is_some()
    });
    for width in ["larga", "estreita"] {
        if width == "estreita" {
            koema_comp.narrow(&mut painel);
        }
        shoot(&mut koema_comp, &mut painel, &mut camera, "tocando", width);
    }
    drop(sound);
    koema_comp.until(&mut painel, &seen, "the server gone", |page| {
        page.says("O servidor de som não está rodando")
    });
    shoot(&mut koema_comp, &mut painel, &mut camera, "sem-servidor", "estreita");
}

/// What the fake UPower of a test says.
enum Upowers {
    /// Not on the bus.
    Absent,
    /// On the bus, with no battery: a desktop.
    NoBattery,
    With(private_power::Battery),
}

/// A fake UPower and a fake power-profiles-daemon on the Painel's system bus, all gone with the
/// test.
struct FakeEnergy {
    upower: Option<private_power::Upower>,
    ppd: Option<private_power::Ppd>,
    // last: the bus outlives the services on it
    _bus: seen::private_bus::Bus,
}

/// [`open_seen`] with the Painel's system bus started in its runtime folder, the `upower` and the
/// daemon (`profiles` listed, the second the one in force) on it, before the Painel starts.
fn open_energy(
    name: &str,
    upower: Upowers,
    daemon: Option<(&[&str], &str)>,
) -> (KoemaComp, Painel, PathBuf, Seen, FakeEnergy) {
    let mut fake = None;
    let (koema_comp, painel, config, seen) = open_seen(name, |runtime_dir| {
        let bus = seen::private_bus::Bus::system(runtime_dir);
        let upower = match upower {
            Upowers::Absent => None,
            Upowers::NoBattery => Some(private_power::Upower::start(&bus.address, None)),
            Upowers::With(battery) => Some(private_power::Upower::start(&bus.address, Some(battery))),
        };
        let ppd = daemon.map(|(profiles, active)| {
            private_power::Ppd::start(&bus.address, private_power::Daemon::Upower, profiles, active)
        });
        fake = Some(FakeEnergy {
            upower,
            ppd,
            _bus: bus,
        });
    });
    (koema_comp, painel, config, seen, fake.unwrap())
}

fn on_battery(state: u32, percentage: f64, time_to_empty: i64, time_to_full: i64) -> Upowers {
    Upowers::With(private_power::Battery {
        kind: 2,
        state,
        percentage,
        time_to_empty,
        time_to_full,
    })
}

const ALL_PLANS: &[&str] = &["power-saver", "balanced", "performance"];

/// The three buttons of the plans are under the name of their line, not at its end: on a small
/// monitor the name and the description stay in the width of the line, and the name is on one
/// line, as the name of the Bateria line above it is.
#[test]
fn the_plan_line_of_energia_keeps_its_name_on_one_line_on_a_small_monitor() {
    let mut fakes = None;
    let (mut koema_comp, mut painel, _, seen) = open_sized("energia-854", (854, 534), |runtime_dir| {
        fakes = Some(service_pictures::backing("energia", true, runtime_dir));
    });
    koema_comp.go(&mut painel, &seen, "energia");
    let page = koema_comp.until(&mut painel, &seen, "the plans", |page| {
        page.find("toggle button", "Equilibrado")
            .is_some_and(|b| b.chosen)
            && page.says("Bateria")
    });
    let height = |name: &str| {
        let node = page
            .find("label", name)
            .unwrap_or_else(|| panic!("{name}: {}", page.dump()));
        seen.extents(node).3
    };
    let (plan, battery) = (height("Plano de energia"), height("Bateria"));
    assert!(
        plan <= battery + 2,
        "the name of the plan line is {plan} px tall, a line is {battery}"
    );
    assert_eq!(painel.ended, None);
    drop(fakes);
}

impl KoemaComp {
    /// The Energia page, chosen by the search, once its Plano de energia card is there.
    fn energia(&mut self, painel: &mut Painel, seen: &Seen) -> seen::Screen {
        self.go(painel, seen, "energia");
        self.until(painel, seen, "the Energia page", |page| {
            page.says("Plano de energia")
        })
    }
}

/// Whether the page says a plan was refused: the service's own words follow, which are no concern here.
fn refused(page: &seen::Screen) -> bool {
    (page.names("label").iter()).any(|label| label.starts_with("Não foi possível mudar o plano de energia."))
}

/// The Energia page against a fake UPower and a fake power-profiles-daemon:
/// the battery in a line that follows UPower, the plans the daemon lists with the one in force
/// chosen, a click that reaches the daemon (allowing the password prompt), the reason of a reduced
/// performance, a refusal in plain words that leaves the plan as it was, and another program's
/// change followed.
#[test]
fn the_energia_page_shows_the_battery_and_the_plans_and_a_click_changes_the_plan() {
    let (mut koema_comp, mut painel, _, seen, fake) = open_energy(
        "energia-pagina",
        on_battery(1, 73.0, 0, 4800),
        Some((ALL_PLANS, "balanced")),
    );
    let (upower, ppd) = (fake.upower.as_ref().unwrap(), fake.ppd.as_ref().unwrap());
    koema_comp.energia(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the battery and the plans", |page| {
        page.says("73% · carregando · 1 h 20 min para encher")
            && page
                .find("toggle button", "Equilibrado")
                .is_some_and(|b| b.chosen)
    });
    assert!(page.says("Sistema"), "the group of the page");
    for plan in ["Economia", "Desempenho"] {
        let button = page
            .find("toggle button", plan)
            .unwrap_or_else(|| panic!("{plan}"));
        assert!(button.sensitive && !button.chosen, "{}", page.dump());
    }
    // the two times, the second because there is a battery
    assert_eq!(page.all("combo box").len(), 2, "{}", page.dump());
    assert!(page.says("Suspender na bateria depois de"), "{}", page.dump());

    upower.show(Some(private_power::Battery {
        kind: 2,
        state: 2,
        percentage: 40.0,
        time_to_empty: 11_100,
        time_to_full: 0,
    }));
    koema_comp.until(&mut painel, &seen, "discharging", |page| {
        page.says("40% · descarregando · 3 h 5 min restantes")
    });

    // a click: the daemon is asked, allowing the interactive authorization
    seen.click(page.find("toggle button", "Desempenho").unwrap());
    koema_comp.until(&mut painel, &seen, "performance in force", |page| {
        ppd.active() == "performance" && page.find("toggle button", "Desempenho").is_some_and(|b| b.chosen)
    });
    assert_eq!(ppd.asked_interactively(), [true]);

    // the reason of a reduced performance, in words
    ppd.set_degraded("high-operating-temperature");
    koema_comp.until(&mut painel, &seen, "the reason", |page| {
        page.says("Desempenho reduzido: a temperatura está alta.")
    });
    // another program changes the plan: followed, and no click of ours
    ppd.set_active("power-saver");
    let page = koema_comp.until(&mut painel, &seen, "the other program's plan", |page| {
        page.find("toggle button", "Economia").is_some_and(|b| b.chosen)
    });
    assert_eq!(ppd.asked_interactively().len(), 1);

    // a refusal says so, and the plan is the one the daemon has
    ppd.script.lock().unwrap().refused = true;
    seen.click(page.find("toggle button", "Equilibrado").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the refusal", |page| {
        refused(page) && page.find("toggle button", "Economia").is_some_and(|b| b.chosen)
    });
    assert!(
        !page.find("toggle button", "Equilibrado").unwrap().chosen,
        "{}",
        page.dump()
    );
    assert_eq!(ppd.active(), "power-saver");
    assert_eq!(painel.ended, None);
}

/// Only the plans the daemon lists are offered.
#[test]
fn the_energia_page_offers_only_the_plans_the_daemon_lists() {
    let (mut koema_comp, mut painel, _, seen, _fake) = open_energy(
        "energia-dois-planos",
        Upowers::NoBattery,
        Some((&["balanced", "power-saver"], "power-saver")),
    );
    koema_comp.energia(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the plans", |page| {
        page.find("toggle button", "Economia").is_some_and(|b| b.chosen)
    });
    assert!(page.find("toggle button", "Equilibrado").is_some());
    assert!(
        page.find("toggle button", "Desempenho").is_none(),
        "{}",
        page.dump()
    );
}

/// A machine without a battery (UPower says there is none, or is not there)
/// has no Bateria card and no time to suspend, only the first of the two times.
#[test]
fn the_energia_page_without_a_battery_has_no_battery_and_no_time_to_suspend() {
    for (name, upower) in [
        ("energia-sem-bateria", Upowers::NoBattery),
        ("energia-sem-upower", Upowers::Absent),
    ] {
        let (mut koema_comp, mut painel, _, seen, _fake) =
            open_energy(name, upower, Some((ALL_PLANS, "balanced")));
        koema_comp.energia(&mut painel, &seen);
        let page = koema_comp.until(&mut painel, &seen, "the plans", |page| {
            page.find("toggle button", "Equilibrado")
                .is_some_and(|b| b.chosen)
        });
        assert!(page.says("Bloquear e apagar a tela depois de"), "{}", page.dump());
        assert_eq!(page.all("combo box").len(), 1, "{}", page.dump());
        assert!(!page.says("Suspender na bateria depois de"), "{}", page.dump());
        assert!(
            !page.says("Bateria cheia") && !page.says("carregando"),
            "{}",
            page.dump()
        );
    }
}

/// Without the daemon the plan card is dimmed and says why; the times, which
/// are the file's, stay free.
#[test]
fn the_energia_page_without_the_daemon_dims_the_plans_and_says_why() {
    let (mut koema_comp, mut painel, _, seen, _fake) =
        open_energy("energia-sem-servico", on_battery(1, 50.0, 0, 3600), None);
    koema_comp.energia(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the explanation", |page| {
        page.says("O serviço de planos de energia não está instalado ou não está rodando.")
    });
    for plan in ["Economia", "Equilibrado", "Desempenho"] {
        let button = page
            .find("toggle button", plan)
            .unwrap_or_else(|| panic!("{plan}"));
        assert!(!button.sensitive && !button.chosen, "{}", page.dump());
    }
    assert!(
        page.all("combo box").iter().all(|combo| combo.sensitive),
        "{}",
        page.dump()
    );
    assert_eq!(painel.ended, None);
}

/// A time chosen on the page is written to `koema-comp.toml` as any option is,
/// with the keyboard: "Nunca" is 0.
#[test]
fn the_energia_times_are_written_to_koema_comp_toml() {
    let (mut koema_comp, mut painel, config, seen, _fake) = open_energy(
        "energia-tempos",
        on_battery(2, 80.0, 7200, 0),
        Some((ALL_PLANS, "balanced")),
    );
    let file = config.join("koema-comp.toml");
    koema_comp.energia(&mut painel, &seen);
    // an open list starts before its first row, so the fifth arrow is the fifth choice: 10 min
    koema_comp.go(&mut painel, &seen, "bloquear e apagar a tela");
    let text = koema_comp.press(
        &mut painel,
        &[&[SPACE], &[DOWN], &[DOWN], &[DOWN], &[DOWN], &[DOWN]],
        &[ENTER],
        &file,
    );
    assert!(text.contains("lock_after = 600"), "{text}");
    // the first row of the suspension's list is Nunca: 0
    koema_comp.go(&mut painel, &seen, "suspender na bateria");
    let text = koema_comp.press(&mut painel, &[&[SPACE], &[DOWN]], &[ENTER], &file);
    assert!(text.contains("suspend_on_battery_after = 0"), "{text}");
    let page = koema_comp.until(&mut painel, &seen, "Nunca shown", |page| {
        page.all("combo box").iter().any(|combo| combo.name == "Nunca")
    });
    assert!(
        page.all("combo box").iter().any(|combo| combo.name == "10 min"),
        "{}",
        page.dump()
    );
    assert_eq!(painel.ended, None);
}

/// Not compared: pictures of the Energia page in the Painel's dark and light
/// looks, in its own window and maximised on a monitor 700 px wide: with a battery (charging, then
/// discharging with the performance reduced, then a refusal), without a battery, without the
/// daemon, and Run with the folder for the PNGs in
/// `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_energia_page() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let cases = [
        (
            "com-bateria",
            on_battery(1, 73.0, 0, 4800),
            Some((ALL_PLANS, "balanced")),
        ),
        (
            "sem-bateria",
            Upowers::NoBattery,
            Some((ALL_PLANS, "performance")),
        ),
        ("sem-servico", on_battery(2, 15.0, 1500, 0), None),
    ];
    for (case, upower, daemon) in cases {
        let (mut koema_comp, mut painel, config, seen, fake) =
            open_energy(&format!("fotos-energia-{case}"), upower, daemon);
        koema_comp.energia(&mut painel, &seen);
        koema_comp.until(&mut painel, &seen, "the page", |page| {
            page.find("toggle button", "Equilibrado")
                .is_some_and(|b| b.sensitive)
                || page.says("O serviço de planos de energia não está instalado ou não está rodando.")
        });
        let shoot = |koema_comp: &mut KoemaComp, painel: &mut Painel, camera: &mut camera::Camera, state: &str| {
            for (scheme, look) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
                std::fs::write(config.join("shell.toml"), look).unwrap();
                koema_comp.wait(painel, Duration::from_secs(1));
                let output = koema_comp.outputs[0].clone();
                camera.take(
                    &mut koema_comp.state,
                    &output,
                    &format!("painel-energia-{case}-{state}-{scheme}"),
                );
            }
        };
        shoot(&mut koema_comp, &mut painel, &mut camera, "larga");
        if let Some(ppd) = &fake.ppd {
            // discharging, the performance reduced, and a plan refused
            if let Some(upower) = &fake.upower {
                upower.show(Some(private_power::Battery {
                    kind: 2,
                    state: 2,
                    percentage: 15.0,
                    time_to_empty: 1500,
                    time_to_full: 0,
                }));
            }
            ppd.set_degraded("lap-detected");
            koema_comp.until(&mut painel, &seen, "the reason", |page| {
                page.says("Desempenho reduzido: o computador está no colo.")
            });
            ppd.script.lock().unwrap().refused = true;
            let page = koema_comp.read(&mut painel, &seen);
            seen.click(page.find("toggle button", "Economia").unwrap());
            koema_comp.until(&mut painel, &seen, "the refusal", refused);
            koema_comp.narrow(&mut painel);
            shoot(&mut koema_comp, &mut painel, &mut camera, "estreita");
        } else {
            koema_comp.narrow(&mut painel);
            shoot(&mut koema_comp, &mut painel, &mut camera, "estreita");
        }
    }
}

/// A fake AccountsService on the Painel's system bus, all gone with the test.
struct FakeAccounts {
    accounts: Option<private_accounts::Accounts>,
    /// Where the fake keeps the photo it was given.
    icons: PathBuf,
    // last: the bus outlives the service on it
    _bus: seen::private_bus::Bus,
}

/// The uid the Painel runs as, which is the account the page asks for.
fn own_uid() -> u32 {
    std::os::unix::fs::MetadataExt::uid(&std::fs::metadata("/proc/self").unwrap())
}

/// [`open_seen`] with the Painel's system bus started in its runtime folder and, if `service`,
/// the fake AccountsService on it with the own user, Maria Souza, "maria", a common user.
fn open_accounts(name: &str, service: bool) -> (KoemaComp, Painel, PathBuf, Seen, FakeAccounts) {
    let mut fake = None;
    let (koema_comp, painel, config, seen) = open_seen(name, |runtime_dir| {
        let bus = seen::private_bus::Bus::system(runtime_dir);
        let icons = runtime_dir.join("icons");
        std::fs::create_dir_all(&icons).unwrap();
        let accounts = service.then(|| {
            private_accounts::Accounts::start(&bus.address, own_uid(), "maria", "Maria Souza", false, &icons)
        });
        fake = Some(FakeAccounts {
            accounts,
            icons,
            _bus: bus,
        });
    });
    (koema_comp, painel, config, seen, fake.unwrap())
}

impl KoemaComp {
    /// The Usuários page, chosen by the search, once its two cards are there.
    fn usuarios(&mut self, painel: &mut Painel, seen: &Seen) -> seen::Screen {
        self.go(painel, seen, "usuarios");
        self.until(painel, seen, "the Usuários page", |page| {
            page.says("Sua conta") && page.says("Senha")
        })
    }
}

/// The Usuários page shows the own account as AccountsService has it; a name
/// typed and saved with Enter reaches the service (cleaned, allowing the password prompt), the
/// name another program gives, and the type, are followed, and a refusal is said in plain words.
#[test]
fn the_usuarios_page_shows_the_account_and_a_new_name_reaches_the_service() {
    let (mut koema_comp, mut painel, _, seen, fake) = open_accounts("usuarios-conta", true);
    let accounts = fake.accounts.as_ref().unwrap();
    koema_comp.usuarios(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the account", |page| {
        page.says("maria")
            && text_box(page, "Nome").is_some_and(|name| seen_text(&seen, &name) == "Maria Souza")
    });
    assert!(page.says("Sistema"), "the group of the page");
    // the own account is four lines and the password one, each in the section of what it is
    let lines: Vec<(String, String)> = (page.page_lines().into_iter())
        .map(|(_, section, name)| (section, name))
        .collect();
    for (section, name) in [
        ("Sua conta", "Foto"),
        ("Sua conta", "Nome"),
        ("Sua conta", "Nome de login"),
        ("Sua conta", "Tipo de conta"),
        ("Senha", "Senha"),
    ] {
        assert!(
            lines.contains(&(section.to_owned(), name.to_owned())),
            "{name} in {section}: {lines:?}"
        );
    }
    assert!(
        page.says("Nome de login") && page.says("Tipo de conta") && page.says("Comum"),
        "{}",
        page.dump()
    );
    assert!(
        text_box(&page, "Nome").unwrap().sensitive && page.find("button", "Foto").unwrap().sensitive,
        "{}",
        page.dump()
    );

    // the name: selected and replaced, saved by Enter
    koema_comp.tab_to(&mut painel, &seen, "text box", "Nome");
    koema_comp.chord(&mut painel, &[CTRL, A]);
    koema_comp.type_text(&mut painel, "ana lima");
    koema_comp.until(&mut painel, &seen, "typed", |page| {
        text_box(page, "Nome").is_some_and(|name| seen_text(&seen, &name) == "ana lima")
    });
    assert_eq!(accounts.real_name(), "Maria Souza", "nothing sent before Enter");
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "the name kept", |_| {
        accounts.real_name() == "ana lima"
    });
    assert_eq!(accounts.script.lock().unwrap().interactive, [true]);

    // the name and the type another program gives, which the entry was not edited since
    accounts.rename_elsewhere("Maria Silva");
    accounts.promote_elsewhere(true);
    koema_comp.until(&mut painel, &seen, "the other program's changes", |page| {
        page.says("Administrador")
            && text_box(page, "Nome").is_some_and(|name| seen_text(&seen, &name) == "Maria Silva")
    });
    assert_eq!(
        accounts.script.lock().unwrap().names,
        ["ana lima"],
        "no change of ours"
    );

    // a refusal says so, and the name is the one the service has
    accounts.script.lock().unwrap().refused = Some("org.freedesktop.DBus.Error.AccessDenied");
    koema_comp.chord(&mut painel, &[CTRL, A]);
    koema_comp.type_text(&mut painel, "outra");
    koema_comp.until(&mut painel, &seen, "typed", |page| {
        text_box(page, "Nome").is_some_and(|name| seen_text(&seen, &name) == "outra")
    });
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "the refusal", |page| {
        page.says("Não foi possível mudar a conta: o sistema não autorizou.")
    });
    assert_eq!(accounts.real_name(), "Maria Silva");
    assert_eq!(painel.ended, None);
}

/// The text of a text box as a screen reader reads it.
fn seen_text(seen: &Seen, node: &seen::Node) -> String {
    seen.text(node)
}

/// Without AccountsService the account card is dimmed and says so, its name and
/// photo cannot be touched; the password does not need it and stays free.
#[test]
fn the_usuarios_page_without_the_service_dims_the_account_and_says_so() {
    let (mut koema_comp, mut painel, _, seen, _fake) = open_accounts("usuarios-sem-servico", false);
    koema_comp.usuarios(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the explanation", |page| {
        page.says("O serviço de contas de usuários não está instalado ou não está rodando.")
    });
    assert!(!text_box(&page, "Nome").unwrap().sensitive, "{}", page.dump());
    assert!(!page.find("button", "Foto").unwrap().sensitive, "{}", page.dump());
    assert!(
        page.find("button", "Trocar a senha").unwrap().sensitive,
        "{}",
        page.dump()
    );
    assert_eq!(painel.ended, None);
}

/// Opens the password form of the Usuários page and gives the keyboard to its first entry.
fn open_password_form(koema_comp: &mut KoemaComp, painel: &mut Painel, seen: &Seen) {
    let page = koema_comp.until(painel, seen, "the button of the password", |page| {
        page.find("button", "Trocar a senha")
            .is_some_and(|button| button.sensitive)
    });
    seen.click(page.find("button", "Trocar a senha").unwrap());
    koema_comp.until(painel, seen, "the keyboard on the current password", |page| {
        text_box(page, "Senha atual").is_some_and(|entry| entry.focused && seen.text(&entry).is_empty())
    });
}

/// Types `word` in the entry named `name`, once the keyboard is there, and waits until it shows.
fn type_secret(koema_comp: &mut KoemaComp, painel: &mut Painel, seen: &Seen, name: &str, word: &str) {
    koema_comp.until(painel, seen, &format!("the keyboard on {name}"), |page| {
        text_box(page, name).is_some_and(|entry| entry.focused)
    });
    koema_comp.type_text(painel, word);
    koema_comp.until(painel, seen, "typed, hidden", |page| {
        text_box(page, name).is_some_and(|entry| seen.text(&entry).chars().count() == word.chars().count())
    });
}

/// The password form asks the current, the new and its confirmation, Trocar
/// waits until the two new ones agree, a wrong current password is said and the form stays, the right
/// one changes it in the fake `passwd`, with exactly what was typed; the passwords are never in the
/// tree, the descriptions or the log, and the entries are empty after each try.
#[test]
fn the_password_form_changes_the_password_through_passwd_and_never_shows_it() {
    let (mut koema_comp, mut painel, config, seen, _fake) = open_accounts("usuarios-senha", true);
    let program = config.parent().unwrap().parent().unwrap().join("passwd");
    koema_comp.usuarios(&mut painel, &seen);
    let never_said = |koema_comp: &mut KoemaComp, painel: &mut Painel, words: &[&str]| {
        for word in words {
            never_said_of(koema_comp, painel, &seen, &config, word);
        }
    };
    open_password_form(&mut koema_comp, &mut painel, &seen);
    let change_is = |page: &seen::Screen| page.find("button", "Trocar").map(|button| button.sensitive);
    assert_eq!(
        change_is(&koema_comp.read(&mut painel, &seen)),
        Some(false),
        "nothing typed yet"
    );

    // a wrong current password: said, the form stays, the entries are empty
    type_secret(&mut koema_comp, &mut painel, &seen, "Senha atual", "errada");
    never_said(&mut koema_comp, &mut painel, &["errada"]);
    koema_comp.type_key(&mut painel, ENTER);
    type_secret(&mut koema_comp, &mut painel, &seen, "Nova senha", "novasenhaboa");
    koema_comp.type_key(&mut painel, ENTER);
    type_secret(
        &mut koema_comp,
        &mut painel,
        &seen,
        "Repetir a nova senha",
        "novasenhaboa",
    );
    let page = koema_comp.until(&mut painel, &seen, "Trocar free", |page| {
        change_is(page) == Some(true)
    });
    never_said(&mut koema_comp, &mut painel, &["errada", "novasenhaboa"]);
    seen.click(page.find("button", "Trocar").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the current password was wrong", |page| {
        page.says("A senha atual não está certa.")
            && text_box(page, "Senha atual").is_some_and(|entry| entry.focused)
    });
    for name in ["Senha atual", "Nova senha", "Repetir a nova senha"] {
        assert_eq!(seen.text(&text_box(&page, name).unwrap()), "", "{name} emptied");
    }
    assert_eq!(change_is(&page), Some(false));
    assert_eq!(fake_passwd::changed_to(&program), None);
    never_said(&mut koema_comp, &mut painel, &["errada", "novasenhaboa"]);

    // two new ones that differ: Trocar waits, and nothing runs
    let _ = std::fs::remove_file(format!("{}.pid", program.display()));
    type_secret(&mut koema_comp, &mut painel, &seen, "Senha atual", "atualcerta");
    koema_comp.type_key(&mut painel, ENTER);
    type_secret(&mut koema_comp, &mut painel, &seen, "Nova senha", "novasenhaboa");
    koema_comp.type_key(&mut painel, ENTER);
    type_secret(
        &mut koema_comp,
        &mut painel,
        &seen,
        "Repetir a nova senha",
        "outrasenhaboa",
    );
    koema_comp.type_key(&mut painel, ENTER);
    let page = koema_comp.read(&mut painel, &seen);
    assert_eq!(change_is(&page), Some(false), "{}", page.dump());
    assert!(
        !program.with_file_name("passwd.pid").exists(),
        "Enter sent nothing to passwd"
    );
    // the same ones: free; Backspace over the difference and the right letters
    for _ in 0.."outrasenhaboa".len() {
        koema_comp.type_key(&mut painel, BACKSPACE);
    }
    koema_comp.until(&mut painel, &seen, "emptied", |page| {
        text_box(page, "Repetir a nova senha").is_some_and(|entry| seen.text(&entry).is_empty())
    });
    koema_comp.type_text(&mut painel, "novasenhaboa");
    koema_comp.until(&mut painel, &seen, "Trocar free", |page| {
        change_is(page) == Some(true)
    });
    never_said(
        &mut koema_comp,
        &mut painel,
        &["atualcerta", "novasenhaboa", "outrasenhaboa"],
    );

    // Enter on the confirmation changes it: said, the form gone, exactly what was typed
    koema_comp.type_key(&mut painel, ENTER);
    let page = koema_comp.until(&mut painel, &seen, "the password changed", |page| {
        page.says("A senha foi trocada.") && text_box(page, "Nova senha").is_none()
    });
    assert!(
        page.find("button", "Trocar a senha")
            .is_some_and(|button| button.sensitive),
        "{}",
        page.dump()
    );
    assert_eq!(fake_passwd::changed_to(&program).as_deref(), Some("novasenhaboa"));
    never_said(
        &mut koema_comp,
        &mut painel,
        &["atualcerta", "novasenhaboa", "outrasenhaboa", "errada"],
    );
    assert_eq!(painel.ended, None);
}

/// Esc closes the form and empties what was typed in it.
#[test]
fn escape_closes_the_password_form_and_forgets_what_was_typed() {
    let (mut koema_comp, mut painel, _, seen, _fake) = open_accounts("usuarios-senha-esc", true);
    koema_comp.usuarios(&mut painel, &seen);
    open_password_form(&mut koema_comp, &mut painel, &seen);
    type_secret(&mut koema_comp, &mut painel, &seen, "Senha atual", "segredo");
    koema_comp.type_key(&mut painel, ESC);
    koema_comp.until(
        &mut painel,
        &seen,
        "the form gone, the keyboard on its button",
        |page| {
            text_box(page, "Senha atual").is_none()
                && page
                    .find("button", "Trocar a senha")
                    .is_some_and(|button| button.focused)
        },
    );
    open_password_form(&mut koema_comp, &mut painel, &seen);
    assert_eq!(painel.ended, None);
}

/// Pictures of the Usuários page, in both Temas: the account and the password form open, then
/// the account card dimmed. Run with the folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_usuarios_page() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koema_comp, mut painel, config, seen, fake) = open_accounts("fotos-usuarios", true);
    // a photo, as the service keeps it: a gradient of the shell's own tests' kind
    let photo = fake.icons.join("foto.png");
    {
        let mut encoder = png::Encoder::new(std::fs::File::create(&photo).unwrap(), 256, 256);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let pixels: Vec<u8> = (0..256u32)
            .flat_map(|y| (0..256u32).flat_map(move |x| [x as u8, y as u8, 160]))
            .collect();
        encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
    }
    let shoot = |koema_comp: &mut KoemaComp,
                 painel: &mut Painel,
                 camera: &mut camera::Camera,
                 state: &str,
                 width: &str| {
        for (scheme, look) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
            std::fs::write(config.join("shell.toml"), look).unwrap();
            koema_comp.wait(painel, Duration::from_secs(1));
            let output = koema_comp.outputs[0].clone();
            camera.take(
                &mut koema_comp.state,
                &output,
                &format!("painel-usuarios-{state}-{scheme}-{width}"),
            );
        }
    };
    koema_comp.usuarios(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "the account", |page| page.says("maria"));
    shoot(&mut koema_comp, &mut painel, &mut camera, "sem-foto", "larga");
    fake.accounts.as_ref().unwrap().set_photo(&photo);
    koema_comp.until(&mut painel, &seen, "the photo", |_| {
        !fake.accounts.as_ref().unwrap().icon_file().is_empty()
    });
    koema_comp.wait(&mut painel, Duration::from_millis(500));
    open_password_form(&mut koema_comp, &mut painel, &seen);
    type_secret(&mut koema_comp, &mut painel, &seen, "Senha atual", "errada");
    koema_comp.type_key(&mut painel, ENTER);
    type_secret(&mut koema_comp, &mut painel, &seen, "Nova senha", "novasenhaboa");
    koema_comp.type_key(&mut painel, ENTER);
    type_secret(
        &mut koema_comp,
        &mut painel,
        &seen,
        "Repetir a nova senha",
        "novasenhaboa",
    );
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "the current password was wrong", |page| {
        page.says("A senha atual não está certa.")
    });
    for width in ["larga", "estreita"] {
        if width == "estreita" {
            koema_comp.narrow(&mut painel);
        }
        shoot(&mut koema_comp, &mut painel, &mut camera, "formulario", width);
    }
}

/// The same page without the service, dimmed.
#[test]
#[ignore]
fn pictures_of_the_usuarios_page_without_the_service() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koema_comp, mut painel, config, seen, _fake) = open_accounts("fotos-usuarios-sem-servico", false);
    koema_comp.usuarios(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "the explanation", |page| {
        page.says("O serviço de contas de usuários não está instalado ou não está rodando.")
    });
    for (scheme, look) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
        std::fs::write(config.join("shell.toml"), look).unwrap();
        koema_comp.wait(&mut painel, Duration::from_secs(1));
        let output = koema_comp.outputs[0].clone();
        camera.take(
            &mut koema_comp.state,
            &output,
            &format!("painel-usuarios-sem-servico-{scheme}-larga"),
        );
    }
}

/// A fake PackageKit on the Painel's system bus, all gone with the test.
struct FakeUpdates {
    packagekit: Option<private_packagekit::Packagekit>,
    // last: the bus outlives the service on it
    _bus: seen::private_bus::Bus,
}

/// [`open_seen`] with the Painel's system bus started in its runtime folder and, if `updates`,
/// the fake PackageKit on it listing them.
fn open_updates(
    name: &str,
    updates: Option<Vec<private_packagekit::Package>>,
) -> (KoemaComp, Painel, PathBuf, Seen, FakeUpdates) {
    open_updates_with(name, updates, |_| {})
}

/// [`open_updates`] with `prepare` run in the runtime folder first (the Fontes' files).
fn open_updates_with(
    name: &str,
    updates: Option<Vec<private_packagekit::Package>>,
    prepare: impl FnOnce(&Path),
) -> (KoemaComp, Painel, PathBuf, Seen, FakeUpdates) {
    let mut fake = None;
    let (koema_comp, painel, config, seen) = open_seen(name, |runtime_dir| {
        prepare(runtime_dir);
        let bus = seen::private_bus::Bus::system(runtime_dir);
        let packagekit = updates.map(|updates| private_packagekit::Packagekit::start(&bus.address, updates));
        fake = Some(FakeUpdates {
            packagekit,
            _bus: bus,
        });
    });
    (koema_comp, painel, config, seen, fake.unwrap())
}

/// The updates the fake lists in most of the tests below: 120 MB and 1,5 kB.
fn two_updates() -> Vec<private_packagekit::Package> {
    vec![
        private_packagekit::Package::new("linux", "6.2.1-1", Some(120_000_000)),
        private_packagekit::Package::new("koema-a", "2.0-1", Some(1_500)),
    ]
}

impl KoemaComp {
    /// The Atualizações page, chosen by the search, once its card is there.
    fn atualizacoes(&mut self, painel: &mut Painel, seen: &Seen) -> seen::Screen {
        self.go(painel, seen, "atualizacoes");
        self.until(painel, seen, "the Atualizações page", |page| {
            page.says("Atualizações do sistema")
        })
    }
}

/// The Sobre page shows what the files of the test's own root say (never the
/// machine's) as a line each, a name over its value, in two sections, "desconhecido" for what is
/// not there, and the search finds a fact by its name and by its value; "Copiar tudo" puts it all as
/// text on the clipboard of the Painel's display (the nested compositor's), where the search box
/// pastes it.
#[test]
fn the_sobre_page_shows_the_computer_and_copies_it_all() {
    let (mut koema_comp, mut painel, _, seen) = open_seen("sobre", |runtime_dir| {
        let root = runtime_dir.join("sobre");
        std::fs::create_dir_all(root.join("etc")).unwrap();
        std::fs::create_dir_all(root.join("proc")).unwrap();
        std::fs::write(root.join("etc/os-release"), "PRETTY_NAME=\"KoemaOS Teste\"\n").unwrap();
        std::fs::write(root.join("etc/hostname"), "maquina-de-teste\n").unwrap();
        std::fs::write(
            root.join("proc/cpuinfo"),
            "processor\t: 0\nmodel name\t: Chip Teste 3000\n",
        )
        .unwrap();
    });
    koema_comp.go(&mut painel, &seen, "sobre");
    let page = koema_comp.until(&mut painel, &seen, "the Sobre page", |page| {
        page.says("Este computador") && page.says("Chip Teste 3000")
    });
    // a line is the fact's name over its value, in the section of what it is a fact of; no memory,
    // no graphics card and no kernel in the root
    let sections: Vec<(String, String)> = (page.page_lines().into_iter())
        .map(|(_, section, name)| (section, name))
        .collect();
    for (section, name, value) in [
        ("O KoemaOS", "Sistema", "KoemaOS Teste"),
        ("O KoemaOS", "Versão do sistema", "desconhecido"),
        ("O KoemaOS", "Kernel", "desconhecido"),
        ("Este computador", "Nome do computador", "maquina-de-teste"),
        ("Este computador", "Processador", "Chip Teste 3000"),
        ("Este computador", "Memória", "desconhecido"),
        ("Este computador", "Placa de vídeo", "desconhecido"),
    ] {
        assert!(
            sections.contains(&(section.to_owned(), name.to_owned())),
            "{name} in {section}: {sections:?}"
        );
        assert_eq!(
            page.holding("group", name).names("label"),
            [name, value],
            "{}",
            page.dump()
        );
    }
    // the fact by its name and by its value
    for (typed, name, place) in [
        ("processador", "Processador", "Sobre › Este computador"),
        ("maquina de", "Nome do computador", "Sobre › Este computador"),
    ] {
        koema_comp.chord(&mut painel, &[CTRL, F]);
        koema_comp.type_text(&mut painel, typed);
        koema_comp.until(&mut painel, &seen, typed, |page| {
            results_of(page).is_some_and(|shown| shown.contains(&(name.to_owned(), place.to_owned())))
        });
        koema_comp.type_key(&mut painel, ESC);
    }
    // the line that copies, found by its name, takes the keyboard to its button
    koema_comp.go(&mut painel, &seen, "copiar tudo");
    let page = koema_comp.until(&mut painel, &seen, "the button with the keyboard", |page| {
        page.find("button", "Copiar tudo")
            .is_some_and(|button| button.focused)
    });
    seen.click(page.find("button", "Copiar tudo").unwrap());
    koema_comp.search_box_pastes(&mut painel, &seen);
    let search = seen
        .screen()
        .find("search box", SEARCH)
        .map(|node| seen.text(node))
        .unwrap();
    assert!(search.starts_with("Sistema: KoemaOS Teste"), "{search:?}");
    assert_eq!(painel.ended, None);
}

/// Two browsers, the first the system's default, and a line of the user's own list.
fn two_browsers(runtime_dir: &Path) {
    let applications = runtime_dir.join("share/applications");
    std::fs::create_dir_all(&applications).unwrap();
    for (id, name) in [("alfa", "Navegador Alfa"), ("beta", "Navegador Beta")] {
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName={name}\nExec=true\n\
             MimeType=x-scheme-handler/https;x-scheme-handler/http;\n"
        );
        std::fs::write(applications.join(format!("koema-test-{id}.desktop")), entry).unwrap();
    }
    std::fs::write(
        applications.join("mimeapps.list"),
        "[Default Applications]\nx-scheme-handler/https=koema-test-alfa.desktop;\n",
    )
    .unwrap();
    std::fs::create_dir_all(runtime_dir.join("config")).unwrap();
    std::fs::write(
        runtime_dir.join("config/mimeapps.list"),
        "[Added Associations]\ntext/plain=editor.desktop;\n",
    )
    .unwrap();
}

/// An app the disk refuses is not left chosen, and its line and the screen reader say why, once.
#[test]
fn a_browser_a_protected_folder_refuses_is_not_left_chosen() {
    let name = format!("navegador-protegido-{}", std::process::id());
    let (mut koema_comp, mut painel, config, seen) = open_seen(&name, two_browsers);
    let folder = config.parent().unwrap();
    let list = folder.join("mimeapps.list");
    let before = std::fs::read_to_string(&list).unwrap();
    let said = seen.announcements();
    koema_comp.go(&mut painel, &seen, "aplicativos padrao");
    koema_comp.until(&mut painel, &seen, "the browsers", |page| page.says("Navegador Alfa"));
    protect(folder, true);
    let browsers = ["Navegador Alfa", "Navegador Beta"];
    assert!(koema_comp.pick(&mut painel, &seen, 0, &browsers, "Navegador Beta"));
    koema_comp.until(&mut painel, &seen, "told and back", |page| {
        let line = page.holding("group", "Navegador");
        line.says(PROTECTED) && line.all("combo box")[0].name == "Navegador Alfa"
    });
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    assert_eq!(said.take(), [PROTECTED]);
    koema_comp.quits(&mut painel);
    assert_eq!(std::fs::read_to_string(&list).unwrap(), before);
}

/// The Aplicativos padrão page offers the apps that declare the type, shows the
/// system's default, and a choice reaches the user's `mimeapps.list` (the test's own, under its
/// private `XDG_CONFIG_HOME`; the apps and the system's defaults are in its private `share`),
/// keeping the lines that were there.
#[test]
fn the_aplicativos_page_shows_the_default_and_a_choice_reaches_the_file() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("aplicativos", two_browsers);
    let list = config.parent().unwrap().join("mimeapps.list");
    koema_comp.go(&mut painel, &seen, "aplicativos padrao");
    let page = koema_comp.until(&mut painel, &seen, "the Aplicativos padrão page", |page| {
        page.says("Navegador Alfa") && page.says("Nenhum aplicativo instalado serve para isso")
    });
    // the kinds are all named, a line each in the section of what they are for
    let lines: Vec<(String, String)> = (page.page_lines().into_iter())
        .map(|(_, section, name)| (section, name))
        .collect();
    for (section, kind) in [
        ("Internet", "Navegador"),
        ("Internet", "E-mail"),
        ("Documentos", "Texto"),
        ("Documentos", "PDF"),
        ("Imagens, vídeo e música", "Imagens"),
        ("Imagens, vídeo e música", "Vídeo"),
        ("Imagens, vídeo e música", "Música"),
        ("Ferramentas", "Arquivos"),
        ("Ferramentas", "Terminal"),
    ] {
        assert!(
            lines.contains(&(section.to_owned(), kind.to_owned())),
            "{kind}: {lines:?}"
        );
    }
    // what a kind is for, under its name, and the app chosen at its end; the reason in its place
    // for the kind nothing serves
    assert_eq!(
        page.holding("group", "Navegador").names("label"),
        [
            "Navegador",
            "Abre os links e as páginas da internet.",
            "Navegador Alfa"
        ]
    );
    let none = page.holding("group", "Imagens");
    assert_eq!(
        none.names("label"),
        ["Imagens", "Nenhum aplicativo instalado serve para isso"],
        "{}",
        page.dump()
    );
    assert!(none.all("combo box").is_empty(), "{}", page.dump());
    koema_comp.choose(
        &mut painel,
        &seen,
        0,
        &["Navegador Alfa", "Navegador Beta"],
        "Navegador Beta",
    );
    koema_comp.until(&mut painel, &seen, "the choice in the file", |_| {
        std::fs::read_to_string(&list).is_ok_and(|text| {
            text.lines()
                .any(|line| line == "x-scheme-handler/https=koema-test-beta.desktop;")
        })
    });
    let text = std::fs::read_to_string(&list).unwrap();
    assert!(
        text.contains("[Added Associations]\ntext/plain=editor.desktop;"),
        "{text}"
    );
    assert!(text.contains("text/html=koema-test-beta.desktop;"), "{text}");
    assert_eq!(painel.ended, None);
}

impl KoemaComp {
    /// Ctrl+V in the search box, once it has the keyboard.
    fn search_box_pastes(&mut self, painel: &mut Painel, seen: &Seen) {
        // the click has landed once the button has the keyboard
        self.focus_on(painel, seen, "Copiar tudo");
        self.chord(painel, &[CTRL, F]);
        self.focus_on(painel, seen, SEARCH);
        self.chord(painel, &[CTRL, 47]);
        self.until(painel, seen, "the pasted text", |page| {
            page.find("search box", SEARCH)
                .is_some_and(|node| seen.text(node).starts_with("Sistema"))
        });
    }
}

/// Arch's PackageKit asks for no restart: an update that takes the running kernel's modules away asks
/// for it on the page all the same.
#[test]
fn an_update_that_replaces_the_running_kernel_asks_for_a_restart_on_the_page() {
    let (mut koema_comp, mut painel, config, seen, fake) = open_updates("atualizacoes-kernel", Some(two_updates()));
    let pk = fake.packagekit.as_ref().unwrap();
    koema_comp.atualizacoes(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the list", |page| page.says("2 atualizações · 120 MB"));
    seen.click(page.find("button", "Atualizar tudo").unwrap());
    koema_comp.until(&mut painel, &seen, "PackageKit asked", |_| pk.updating());
    std::fs::remove_file(config.parent().unwrap().parent().unwrap().join("kernel/modules.order")).unwrap();
    pk.finish();
    koema_comp.until(&mut painel, &seen, "the result", |page| {
        page.says("O sistema foi atualizado. Reinicie o computador para terminar.")
    });
}

/// The Atualizações page lists the updates PackageKit has (name, version, size,
/// and how many and how big in all), "Atualizar tudo" sends every id to it, the progress shows what
/// is happening and where, both buttons wait, and the result is said, with a restart asked for.
#[test]
fn the_atualizacoes_page_lists_the_updates_and_updates_everything() {
    let (mut koema_comp, mut painel, _, seen, fake) = open_updates("atualizacoes-tudo", Some(two_updates()));
    let pk = fake.packagekit.as_ref().unwrap();
    pk.script.lock().unwrap().restart = Some(4);
    koema_comp.atualizacoes(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the list", |page| {
        page.says("2 atualizações · 120 MB") && page.says("koema-a")
    });
    assert!(page.says("Sistema"), "the group of the page");
    for text in ["linux", "6.2.1-1", "2.0-1", "120 MB", "1,5 kB"] {
        assert!(page.says(text), "{text}: {}", page.dump());
    }
    // to look at: no checkbox, no choosing
    assert!(page.all("check box").is_empty(), "{}", page.dump());
    for button in ["Procurar agora", "Atualizar tudo"] {
        assert!(
            page.find("button", button).is_some_and(|b| b.sensitive),
            "{button}: {}",
            page.dump()
        );
    }
    assert!(!page.says("O sistema foi atualizado."));

    seen.click(page.find("button", "Atualizar tudo").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "running", |page| {
        page.find("button", "Atualizar tudo")
            .is_some_and(|b| !b.sensitive)
    });
    assert!(
        !page.find("button", "Procurar agora").unwrap().sensitive,
        "{}",
        page.dump()
    );
    koema_comp.until(&mut painel, &seen, "PackageKit asked", |_| pk.updating());
    let asked = pk.asked_of("UpdatePackages");
    assert_eq!(
        asked[0].ids,
        ["linux;6.2.1-1;x86_64;extra", "koema-a;2.0-1;x86_64;extra"],
        "every id of the list"
    );
    assert_eq!((asked[0].flags, asked[0].interactive), (1 << 1, true));

    pk.progress(8, 40, "linux;6.2.1-1;x86_64;extra");
    let page = koema_comp.until(&mut painel, &seen, "downloading", |page| {
        page.says("Baixando · linux")
            && page
                .find("progress bar", "Andamento")
                .is_some_and(|bar| seen.value(bar) > 0.39 && seen.value(bar) < 0.41)
    });
    assert!(
        !page.find("button", "Atualizar tudo").unwrap().sensitive,
        "{}",
        page.dump()
    );
    pk.progress(9, 90, "koema-a;2.0-1;x86_64;extra");
    koema_comp.until(&mut painel, &seen, "installing", |page| {
        page.says("Instalando · koema-a")
    });

    pk.finish();
    let page = koema_comp.until(&mut painel, &seen, "the result", |page| {
        page.says("O sistema foi atualizado. Reinicie o computador para terminar.")
            && page.says("O sistema está atualizado")
    });
    // nothing left: no list, no button, no bar; the search is free again
    assert!(page.find("button", "Atualizar tudo").is_none(), "{}", page.dump());
    assert!(page.find("button", "Procurar agora").is_some_and(|b| b.sensitive));
    assert!(!page.says("linux") && page.find("progress bar", "Andamento").is_none());
    assert_eq!(painel.ended, None);
}

/// A failed update says why in plain words, and the list stays for another try.
#[test]
fn the_atualizacoes_page_says_a_failure_in_plain_words() {
    let (mut koema_comp, mut painel, _, seen, fake) = open_updates("atualizacoes-falha", Some(two_updates()));
    let pk = fake.packagekit.as_ref().unwrap();
    koema_comp.atualizacoes(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the list", |page| page.says("koema-a"));
    seen.click(page.find("button", "Atualizar tudo").unwrap());
    koema_comp.until(&mut painel, &seen, "PackageKit asked", |_| pk.updating());
    pk.fail(26, "alpm: could not lock database");
    let page = koema_comp.until(&mut painel, &seen, "the failure", |page| {
        (page.names("label").iter()).any(|label| label.starts_with("Outro programa está mexendo nos pacotes"))
    });
    assert!(!page.says("alpm: could not lock database"), "{}", page.dump());
    assert!(
        page.says("koema-a") && page.find("button", "Atualizar tudo").is_some_and(|b| b.sensitive),
        "{}",
        page.dump()
    );
    assert_eq!(painel.ended, None);
}

/// "Procurar agora" asks PackageKit to refresh by force and shows the new list.
#[test]
fn the_atualizacoes_page_searches_now() {
    let (mut koema_comp, mut painel, _, seen, fake) = open_updates("atualizacoes-procurar", Some(two_updates()));
    let pk = fake.packagekit.as_ref().unwrap();
    koema_comp.atualizacoes(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the list", |page| {
        page.says("2 atualizações · 120 MB")
    });
    pk.script
        .lock()
        .unwrap()
        .updates
        .push(private_packagekit::Package::new("koema-b", "3-1", Some(7)));
    seen.click(page.find("button", "Procurar agora").unwrap());
    koema_comp.until(&mut painel, &seen, "the new list", |page| {
        page.says("3 atualizações · 120 MB") && page.says("koema-b")
    });
    let refresh = pk.asked_of("RefreshCache");
    assert_eq!(refresh.len(), 1);
    assert!(refresh[0].force && refresh[0].interactive);
    assert_eq!(painel.ended, None);
}

/// A search that fails knows nothing: the page does not say the system is up to date.
#[test]
fn the_atualizacoes_page_does_not_say_up_to_date_after_a_failed_search() {
    let (mut koema_comp, mut painel, _, seen, fake) = open_updates("atualizacoes-procura-falha", Some(Vec::new()));
    let pk = fake.packagekit.as_ref().unwrap();
    koema_comp.atualizacoes(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the system", |page| page.says("O sistema está atualizado"));
    pk.script.lock().unwrap().refused = Some("org.freedesktop.PackageKit.Transaction.Failed");
    seen.click(page.find("button", "Procurar agora").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the failure", |page| {
        page.says("Não foi possível saber se há atualizações")
            && page.says("Um dos repositórios não pôde ser lido. Para ver o motivo, rode no terminal: sudo pacman -Syu")
    });
    assert!(!page.says("O sistema está atualizado"), "{}", page.dump());
    pk.script.lock().unwrap().refused = None;
    seen.click(page.find("button", "Procurar agora").unwrap());
    koema_comp.until(&mut painel, &seen, "the system again", |page| page.says("O sistema está atualizado"));
    assert_eq!(painel.ended, None);
}

/// PackageKit started by the bus can take seconds to list (11 s on the
/// owner's machine): meanwhile the page says it is looking, not nothing.
#[test]
fn the_atualizacoes_page_says_it_is_looking_while_packagekit_is_slow() {
    let (mut koema_comp, mut painel, _, seen, fake) = open_updates("atualizacoes-devagar", Some(two_updates()));
    let pk = fake.packagekit.as_ref().unwrap();
    pk.script.lock().unwrap().hold_list = true;
    koema_comp.atualizacoes(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "PackageKit asked", |_| pk.listing());
    let page = koema_comp.until(&mut painel, &seen, "looking", |page| {
        page.says("Procurando atualizações")
    });
    assert!(page.find("button", "Atualizar tudo").is_none(), "{}", page.dump());
    pk.release_list();
    koema_comp.until(&mut painel, &seen, "the list", |page| {
        page.says("2 atualizações · 120 MB") && !page.says("Procurando atualizações")
    });
    assert_eq!(painel.ended, None);
}

/// What `pacman.conf` holds back PackageKit would upgrade all the same, so
/// then the page offers no "Atualizar tudo" and says to update in the terminal.
#[test]
fn the_atualizacoes_page_does_not_update_what_pacman_conf_holds_back() {
    let (mut koema_comp, mut painel, config, seen, _fake) =
        open_updates("atualizacoes-bloqueio", Some(two_updates()));
    // config is <runtime>/config/koema
    let runtime_dir = config.parent().and_then(Path::parent).unwrap();
    std::fs::write(
        runtime_dir.join("pacman.conf"),
        "[options]\nIgnorePkg = linux\n\n[core]\nInclude = /etc/pacman.d/mirrorlist\n",
    )
    .unwrap();
    koema_comp.atualizacoes(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the list and why", |page| {
        page.says("2 atualizações · 120 MB")
            && (page.names("label").iter()).any(|label| label.starts_with("O pacman.conf bloqueia linux"))
    });
    // the line stays, dimmed, with the reason where its description is, and its button is off
    assert!(
        page.find("button", "Atualizar tudo")
            .is_some_and(|b| !b.sensitive),
        "{}",
        page.dump()
    );
    assert!(
        !page.says("Baixa e instala todas as atualizações da lista."),
        "{}",
        page.dump()
    );
    assert!(page.find("button", "Procurar agora").is_some_and(|b| b.sensitive));
    assert_eq!(painel.ended, None);
}

/// In the live session an update is of no use (the installer copies the image, not what is running):
/// the list is there, and the line of "Atualizar tudo" is dimmed and says to install first, whatever
/// `pacman.conf` holds back.
#[test]
fn the_atualizacoes_page_does_not_update_the_live_session() {
    let (mut koema_comp, mut painel, config, seen, _fake) =
        open_updates("atualizacoes-ao-vivo", Some(two_updates()));
    // config is <runtime>/config/koema
    let runtime_dir = config.parent().and_then(Path::parent).unwrap();
    std::fs::create_dir(runtime_dir.join("archiso")).unwrap();
    std::fs::write(runtime_dir.join("pacman.conf"), "[options]\nIgnorePkg = linux\n").unwrap();
    koema_comp.atualizacoes(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the list and why", |page| {
        page.says("2 atualizações · 120 MB")
            && page.says("Na sessão ao vivo não há o que atualizar; instale o KoemaOS primeiro.")
    });
    assert!(
        page.find("button", "Atualizar tudo")
            .is_some_and(|b| !b.sensitive),
        "{}",
        page.dump()
    );
    assert!(page.says("koema-a"), "{}", page.dump());
    assert!(page.find("button", "Procurar agora").is_some_and(|b| b.sensitive));
    assert_eq!(painel.ended, None);
}

/// Without PackageKit the card is dimmed and says so, and nothing can be asked.
#[test]
fn the_atualizacoes_page_without_the_service_dims_the_card_and_says_so() {
    let (mut koema_comp, mut painel, _, seen, _fake) = open_updates("atualizacoes-sem-servico", None);
    koema_comp.atualizacoes(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the explanation", |page| {
        page.says("O serviço de atualizações não está instalado ou não está rodando.")
    });
    assert!(
        !page.find("button", "Procurar agora").unwrap().sensitive,
        "{}",
        page.dump()
    );
    assert!(page.find("button", "Atualizar tudo").is_none(), "{}", page.dump());
    assert!(!page.says("O sistema está atualizado"), "{}", page.dump());
    assert_eq!(painel.ended, None);
}

/// Pictures of the Atualizações page, in both Temas: with updates, running, a failure, up to date,
/// and without the service. Run with the folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_atualizacoes_page() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koema_comp, mut painel, config, seen, fake) =
        open_updates("fotos-atualizacoes", Some(two_updates()));
    let pk = fake.packagekit.as_ref().unwrap();
    let shoot = |koema_comp: &mut KoemaComp,
                 painel: &mut Painel,
                 camera: &mut camera::Camera,
                 state: &str,
                 width: &str| {
        for (scheme, look) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
            std::fs::write(config.join("shell.toml"), look).unwrap();
            koema_comp.wait(painel, Duration::from_secs(1));
            let output = koema_comp.outputs[0].clone();
            camera.take(
                &mut koema_comp.state,
                &output,
                &format!("painel-atualizacoes-{state}-{scheme}-{width}"),
            );
        }
    };
    koema_comp.atualizacoes(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the list", |page| page.says("koema-a"));
    shoot(
        &mut koema_comp,
        &mut painel,
        &mut camera,
        "com-atualizacoes",
        "larga",
    );
    koema_comp.narrow(&mut painel);
    shoot(
        &mut koema_comp,
        &mut painel,
        &mut camera,
        "com-atualizacoes",
        "estreita",
    );

    seen.click(page.find("button", "Atualizar tudo").unwrap());
    koema_comp.until(&mut painel, &seen, "PackageKit asked", |_| pk.updating());
    pk.progress(8, 40, "linux;6.2.1-1;x86_64;extra");
    koema_comp.until(&mut painel, &seen, "downloading", |page| {
        page.says("Baixando · linux")
    });
    shoot(&mut koema_comp, &mut painel, &mut camera, "andamento", "estreita");
    pk.fail(2, "no route to host");
    koema_comp.until(&mut painel, &seen, "the failure", |page| {
        page.says("Sem conexão com a internet. Confira a rede e tente de novo.")
    });
    shoot(&mut koema_comp, &mut painel, &mut camera, "falha", "estreita");

    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", "Atualizar tudo").unwrap());
    koema_comp.until(&mut painel, &seen, "PackageKit asked again", |_| pk.updating());
    pk.finish();
    koema_comp.until(&mut painel, &seen, "up to date", |page| {
        page.says("O sistema foi atualizado.") && page.says("O sistema está atualizado")
    });
    shoot(&mut koema_comp, &mut painel, &mut camera, "atualizado", "estreita");
}

/// The same page without the service, dimmed.
#[test]
#[ignore]
fn pictures_of_the_atualizacoes_page_without_the_service() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koema_comp, mut painel, config, seen, _fake) = open_updates("fotos-atualizacoes-sem-servico", None);
    koema_comp.atualizacoes(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "the explanation", |page| {
        page.says("O serviço de atualizações não está instalado ou não está rodando.")
    });
    for (scheme, look) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
        std::fs::write(config.join("shell.toml"), look).unwrap();
        koema_comp.wait(&mut painel, Duration::from_secs(1));
        let output = koema_comp.outputs[0].clone();
        camera.take(
            &mut koema_comp.state,
            &output,
            &format!("painel-atualizacoes-sem-servico-{scheme}-larga"),
        );
    }
}

/// A fake `timedated` on the Painel's system bus, all gone with the test.
struct FakeTimedate {
    timedate: Option<private_timedate::Timedate>,
    // last: the bus outlives the service on it
    _bus: seen::private_bus::Bus,
}

/// [`open_seen`] with the Painel's system bus started in its runtime folder and, if `clock` (the
/// zone, the automatic time on, the service for it there), the fake `timedated` on it.
fn open_timedate(
    name: &str,
    clock: Option<(&str, bool, bool)>,
) -> (KoemaComp, Painel, PathBuf, Seen, FakeTimedate) {
    let mut fake = None;
    let (koema_comp, painel, config, seen) = open_seen(name, |runtime_dir| {
        let bus = seen::private_bus::Bus::system(runtime_dir);
        let timedate = clock
            .map(|(zone, ntp, can_ntp)| private_timedate::Timedate::start(&bus.address, zone, ntp, can_ntp));
        fake = Some(FakeTimedate { timedate, _bus: bus });
    });
    (koema_comp, painel, config, seen, fake.unwrap())
}

impl KoemaComp {
    /// The Data e hora page, chosen by the search, once its cards are there.
    fn datahora(&mut self, painel: &mut Painel, seen: &Seen) -> seen::Screen {
        self.go(painel, seen, "data e hora");
        self.until(painel, seen, "the Data e hora page", |page| {
            page.says("Fuso horário") && page.says("Acertar a data e a hora")
        })
    }

    /// `text` typed into the text box `name`, replacing what it had, and the page once it shows it.
    fn fill(&mut self, painel: &mut Painel, seen: &Seen, role: &str, name: &str, text: &str) {
        self.tab_to(painel, seen, role, name);
        self.chord(painel, &[CTRL, A]);
        self.type_text(painel, text);
        self.until(painel, seen, "typed", |page| {
            page.nodes()
                .iter()
                .any(|node| node.name == name && node.role == role && seen.text(node) == text)
        });
    }
}

fn the_switch(page: &seen::Screen) -> seen::Node {
    page.find("switch", "Hora automática")
        .cloned()
        .expect("the switch")
}

/// Whether the page's switch of the automatic time is on.
fn switched_on(page: &seen::Screen) -> bool {
    page.find("switch", "Hora automática")
        .is_some_and(|switch| switch.chosen)
}

/// The Data e hora page shows the zone and the automatic time as `timedated`
/// has them and follows another program's changes; a click on the switch asks `SetNTP`, the
/// search finds a zone and a click on it asks `SetTimezone`, both allowing the password prompt.
#[test]
fn the_datahora_page_shows_the_clock_and_changes_the_zone_and_the_automatic_time() {
    let (mut koema_comp, mut painel, _, seen, fake) =
        open_timedate("datahora-fuso", Some(("America/Recife", true, true)));
    let timedate = fake.timedate.as_ref().unwrap();
    koema_comp.datahora(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the clock", |page| {
        page.says("America/Recife") && switched_on(page)
    });
    assert!(page.says("Sistema"), "the group of the page");
    // the lines of the page: its sections, and what each is for
    assert_eq!(
        page.page_lines()
            .into_iter()
            .map(|(_, section, name)| (section, name))
            .collect::<Vec<_>>(),
        [
            ("Hora e fuso horário", "Hora automática"),
            ("Hora e fuso horário", "Fuso horário"),
            ("Hora e fuso horário", "Formato do relógio"),
            ("Acertar à mão", "Acertar a data e a hora"),
        ]
        .map(|(section, name)| (section.to_owned(), name.to_owned())),
        "{}",
        page.dump()
    );
    assert!(
        page.says("O relógio se acerta sozinho, pela internet."),
        "{}",
        page.dump()
    );
    assert!(
        the_switch(&page).chosen && the_switch(&page).sensitive,
        "{}",
        page.dump()
    );
    // automatic: the time by hand waits
    assert!(
        page.says("Desligue a hora automática para acertar à mão."),
        "{}",
        page.dump()
    );
    assert!(!page.find("button", "Acertar").unwrap().sensitive);
    assert!(!text_box(&page, "Hora").unwrap().sensitive);

    // the search: no zone until something is typed; a word finds it, spaces for underscores
    assert!(page.find("button", "America/Sao Paulo").is_none());
    koema_comp.fill(
        &mut painel,
        &seen,
        "search box",
        "Buscar um fuso horário",
        "paulo",
    );
    let page = koema_comp.until(&mut painel, &seen, "the zone found", |page| {
        page.find("button", "America/Sao Paulo").is_some()
    });
    assert!(page.find("button", "Asia/Tokyo").is_none(), "{}", page.dump());
    seen.click(page.find("button", "America/Sao Paulo").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the zone changed", |page| {
        page.says("America/Sao Paulo") && page.find("button", "America/Sao Paulo").is_none()
    });
    assert_eq!(timedate.timezone(), "America/Sao_Paulo");
    assert!(page.find("search box", "Buscar um fuso horário").is_some());

    // the switch
    seen.click(&the_switch(&page));
    let page = koema_comp.until(&mut painel, &seen, "the automatic time off", |page| {
        !switched_on(page) && page.find("button", "Acertar").is_some_and(|b| b.sensitive)
    });
    assert!(!timedate.ntp());
    assert!(text_box(&page, "Hora").unwrap().sensitive);
    assert!(!page.says("Desligue a hora automática para acertar à mão."));
    let script = timedate.script.lock().unwrap();
    assert_eq!(
        script
            .changes
            .iter()
            .map(|c| (c.method.as_str(), c.argument.as_str()))
            .collect::<Vec<_>>(),
        [("SetTimezone", "America/Sao_Paulo"), ("SetNTP", "false")]
    );
    assert_eq!(script.interactive, [true, true]);
    drop(script);

    // another program switches it on and moves the zone: followed
    timedate.switch_elsewhere(true);
    timedate.move_elsewhere("Asia/Tokyo");
    koema_comp.until(&mut painel, &seen, "the other program's changes", |page| {
        page.says("Asia/Tokyo") && switched_on(page)
    });
    assert_eq!(
        timedate.script.lock().unwrap().changes.len(),
        2,
        "no change of ours"
    );
    assert_eq!(painel.ended, None);
}

/// With the automatic time off, a date and a time typed and Acertar ask
/// `SetTime` for that wall clock in the zone (not relative, allowing the prompt); nonsense is said
/// in plain words and asks nothing.
#[test]
fn the_datahora_page_sets_the_time_by_hand_and_refuses_nonsense() {
    let (mut koema_comp, mut painel, _, seen, fake) = open_timedate("datahora-hora", Some(("UTC", false, true)));
    let timedate = fake.timedate.as_ref().unwrap();
    koema_comp.datahora(&mut painel, &seen);
    // the entries start with the time of the moment
    let page = koema_comp.until(&mut painel, &seen, "the entries", |page| {
        page.find("button", "Acertar").is_some_and(|b| b.sensitive)
            && text_box(page, "Data").is_some_and(|date| seen.text(&date).len() == 10)
    });
    assert_eq!(seen.text(&text_box(&page, "Hora").unwrap()).len(), 5);

    koema_comp.fill(&mut painel, &seen, "text box", "Data", "amanha");
    koema_comp.fill(&mut painel, &seen, "text box", "Hora", "14:30");
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "the nonsense said", |page| {
        page.says("Data ou hora que não dá para usar. Escreva a data como 2026-12-31 e a hora como 14:30.")
    });
    assert!(timedate.script.lock().unwrap().changes.is_empty());

    koema_comp.fill(&mut painel, &seen, "text box", "Data", "31/12/2026");
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "the time asked", |_| {
        !timedate.script.lock().unwrap().changes.is_empty()
    });
    let script = timedate.script.lock().unwrap();
    assert_eq!(script.changes.len(), 1);
    assert_eq!(
        (
            script.changes[0].method.as_str(),
            script.changes[0].argument.as_str()
        ),
        ("SetTime", "1798727400000000")
    );
    assert_eq!(script.interactive, [true]);
    drop(script);
    koema_comp.until(&mut painel, &seen, "the nonsense gone", |page| {
        !page.says("Data ou hora que não dá para usar. Escreva a data como 2026-12-31 e a hora como 14:30.")
    });
}

/// A refusal is said in plain words and the page keeps what the service has.
#[test]
fn the_datahora_page_says_a_refusal() {
    let (mut koema_comp, mut painel, _, seen, fake) =
        open_timedate("datahora-recusa", Some(("UTC", true, true)));
    let timedate = fake.timedate.as_ref().unwrap();
    timedate.script.lock().unwrap().refused = Some("org.freedesktop.DBus.Error.AccessDenied");
    koema_comp.datahora(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the clock", switched_on);
    seen.click(&the_switch(&page));
    let page = koema_comp.until(&mut painel, &seen, "the refusal", |page| {
        page.says("Não foi possível mudar a data e a hora: o sistema não autorizou.")
    });
    assert!(
        the_switch(&page).chosen,
        "the switch is what the service has: {}",
        page.dump()
    );
    assert!(timedate.ntp());
    assert_eq!(painel.ended, None);
}

/// A system without a service for the automatic time says so and its switch waits.
#[test]
fn the_datahora_page_says_a_system_has_no_automatic_time() {
    let (mut koema_comp, mut painel, _, seen, _fake) =
        open_timedate("datahora-sem-ntp", Some(("UTC", false, false)));
    koema_comp.datahora(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the note", |page| {
        page.says("Este sistema não tem um serviço de hora automática (como o systemd-timesyncd).")
    });
    assert!(!the_switch(&page).sensitive, "{}", page.dump());
}

/// Without `timedated` the cards are dimmed and say so, and nothing waits on it.
#[test]
fn the_datahora_page_without_the_service_dims_the_cards_and_says_so() {
    let (mut koema_comp, mut painel, _, seen, _fake) = open_timedate("datahora-ausente", None);
    koema_comp.datahora(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the explanation", |page| {
        page.says("O serviço de data e hora não está instalado ou não está rodando.")
    });
    assert!(!the_switch(&page).sensitive, "{}", page.dump());
    assert!(!page.find("button", "Acertar").unwrap().sensitive);
    assert!(!text_box(&page, "Data").unwrap().sensitive);
    assert!(
        !page
            .find("search box", "Buscar um fuso horário")
            .unwrap()
            .sensitive
    );
    assert_eq!(painel.ended, None);
}

/// The clock's 12 or 24 hours is the Barra de Tarefas page's, and the Data e
/// hora page's button goes there.
#[test]
fn the_datahora_page_points_to_the_barra_de_tarefas_page_for_the_clock_format() {
    let (mut koema_comp, mut painel, _, seen, _fake) =
        open_timedate("datahora-formato", Some(("UTC", true, true)));
    let page = koema_comp.datahora(&mut painel, &seen);
    assert!(
        !page.says("Formato da hora"),
        "the format is not on this page: {}",
        page.dump()
    );
    seen.click(page.find("button", "Ir à Barra de Tarefas").unwrap());
    koema_comp.until(&mut painel, &seen, "the Barra de Tarefas page", |page| {
        page.says("Barra de Tarefas") && !page.says("Acertar a data e a hora")
    });
}

/// The picture of the Data e hora page in both Temas, for looking at.
#[test]
#[ignore]
fn pictures_of_the_datahora_page() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koema_comp, mut painel, config, seen, fake) =
        open_timedate("fotos-datahora", Some(("America/Sao_Paulo", false, true)));
    let timedate = fake.timedate.as_ref().unwrap();
    let mut shoot = |koema_comp: &mut KoemaComp, painel: &mut Painel, state: &str, width: &str| {
        for (scheme, look) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
            std::fs::write(config.join("shell.toml"), look).unwrap();
            koema_comp.wait(painel, Duration::from_secs(1));
            let output = koema_comp.outputs[0].clone();
            camera.take(
                &mut koema_comp.state,
                &output,
                &format!("painel-datahora-{state}-{scheme}-{width}"),
            );
        }
    };
    koema_comp.datahora(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "the entries", |page| {
        text_box(page, "Data").is_some_and(|date| seen.text(&date).len() == 10)
    });
    shoot(&mut koema_comp, &mut painel, "manual", "larga");
    koema_comp.fill(
        &mut painel,
        &seen,
        "search box",
        "Buscar um fuso horário",
        "america",
    );
    koema_comp.until(&mut painel, &seen, "the zones", |page| {
        page.find("button", "America/Recife").is_some()
    });
    shoot(&mut koema_comp, &mut painel, "busca", "larga");
    koema_comp.narrow(&mut painel);
    shoot(&mut koema_comp, &mut painel, "busca", "estreita");
    timedate.script.lock().unwrap().refused = Some("org.freedesktop.DBus.Error.AccessDenied");
    koema_comp.fill(&mut painel, &seen, "text box", "Data", "amanha");
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "the nonsense said", |page| {
        page.says("Data ou hora que não dá para usar. Escreva a data como 2026-12-31 e a hora como 14:30.")
    });
    shoot(&mut koema_comp, &mut painel, "erro", "estreita");
}

/// The same page without the service, dimmed.
#[test]
#[ignore]
fn pictures_of_the_datahora_page_without_the_service() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koema_comp, mut painel, config, seen, _fake) = open_timedate("fotos-datahora-sem-servico", None);
    koema_comp.datahora(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "the explanation", |page| {
        page.says("O serviço de data e hora não está instalado ou não está rodando.")
    });
    for (scheme, look) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
        std::fs::write(config.join("shell.toml"), look).unwrap();
        koema_comp.wait(&mut painel, Duration::from_secs(1));
        let output = koema_comp.outputs[0].clone();
        camera.take(
            &mut koema_comp.state,
            &output,
            &format!("painel-datahora-sem-servico-{scheme}-larga"),
        );
    }
}

/// [`open_seen`] with the session bus the Painel has in its runtime folder started, and `args`
/// (like `--pagina atualizacoes`) given to the Painel when it starts.
fn open_on_session(
    name: &str,
    args: &str,
) -> (KoemaComp, Painel, PathBuf, Seen, seen::private_bus::Bus, PathBuf) {
    let mut bus = None;
    let mut runtime = PathBuf::new();
    let (koema_comp, painel, config, seen) = open_seen(name, |runtime_dir| {
        bus = Some(seen::private_bus::Bus::session(runtime_dir));
        std::fs::write(runtime_dir.join("painel-args"), args).unwrap();
        runtime = runtime_dir.to_owned();
    });
    (koema_comp, painel, config, seen, bus.unwrap(), runtime)
}

/// `--pagina` opens the Painel on that page.
#[test]
fn the_painel_started_with_pagina_shows_that_page() {
    let (mut koema_comp, mut painel, _, seen, _bus, _) =
        open_on_session("painel-pagina", "--pagina atualizacoes");
    koema_comp.until(&mut painel, &seen, "the Atualizações page", |page| {
        page.says("Atualizações do sistema")
    });
    assert_eq!(painel.ended, None);
}

/// The Painel started a second time on the same session bus and folder, which hands `args` to the first.
fn start_again(bus: &seen::private_bus::Bus, runtime: &Path, config: &Path, args: &[&str]) -> Child {
    Command::new(env!("CARGO_BIN_EXE_koema-painel"))
        .env_clear()
        .env("DBUS_SESSION_BUS_ADDRESS", &bus.address)
        .env("XDG_RUNTIME_DIR", runtime)
        .env("HOME", runtime.join("home"))
        .env("XDG_CONFIG_HOME", runtime.join("config"))
        .env("XDG_DATA_HOME", runtime.join("data"))
        .env("XDG_CACHE_HOME", runtime.join("cache"))
        .env("GSETTINGS_BACKEND", "memory")
        .env("GTK_A11Y", "none")
        .arg("--config-dir")
        .arg(config)
        .args(args)
        .stderr(Stdio::null())
        .spawn_tied()
        .unwrap()
}

/// A second start with `--pagina` on a Painel that is open switches its page
/// and ends by itself, leaving the one Painel.
#[test]
fn a_second_start_with_pagina_switches_the_page_of_the_open_painel() {
    let (mut koema_comp, mut painel, config, seen, bus, runtime) = open_on_session("painel-pagina-segunda", "");
    let page = koema_comp.read(&mut painel, &seen);
    assert!(!page.says("Atualizações do sistema"), "{}", page.dump());
    let second = std::cell::RefCell::new(start_again(
        &bus,
        &runtime,
        &config,
        &["--pagina", "atualizacoes"],
    ));
    let ended = std::cell::Cell::new(None);
    koema_comp.until(
        &mut painel,
        &seen,
        "the Atualizações page, the second start gone",
        |page| {
            if ended.get().is_none() {
                ended.set(second.borrow_mut().try_wait().unwrap());
            }
            ended.get().is_some() && page.says("Atualizações do sistema")
        },
    );
    assert!(ended.get().unwrap().success(), "{:?}", ended.get());
    assert_eq!(painel.ended, None);
}

/// The Usuários page's accounts card: the fake AccountsService with the own account, Maria Souza,
/// "maria", an administrator, and joao (a common user) and ana (a common user), and the greetd file
/// of the test's folder if `greetd`. Gives the runtime folder, where the fake helper and the file are.
fn open_contas(name: &str, service: bool, greetd: bool) -> (KoemaComp, Painel, PathBuf, Seen, FakeAccounts) {
    open_contas_with(name, service, greetd, false, ("", ""))
}

/// [`open_contas`], and if `private_apps` the Painel sees three apps of the test's own and no
/// other (nor the machine's): what the Controle parental's list shows. `look` is the text of
/// `appearance.toml` and `shell.toml` it starts with.
fn open_contas_with(
    name: &str,
    service: bool,
    greetd: bool,
    private_apps: bool,
    look: (&str, &str),
) -> (KoemaComp, Painel, PathBuf, Seen, FakeAccounts) {
    let mut fake = None;
    let mut folder = PathBuf::new();
    let (koema_comp, painel, _, seen) = open_seen(name, |runtime_dir| {
        folder = runtime_dir.to_owned();
        let bus = seen::private_bus::Bus::system(runtime_dir);
        let icons = runtime_dir.join("icons");
        std::fs::create_dir_all(&icons).unwrap();
        let accounts = service.then(|| {
            let accounts = private_accounts::Accounts::start(
                &bus.address,
                own_uid(),
                "maria",
                "Maria Souza",
                true,
                &icons,
            );
            accounts.add_user(own_uid() + 1, "joao", "Joao Lima", false);
            accounts.add_user(own_uid() + 2, "ana", "Ana Dias", false);
            if private_apps {
                // malcontent is installed when the service starts, for every account
                accounts.enable_parental(own_uid() + 1);
                accounts.enable_parental(own_uid() + 2);
            }
            accounts
        });
        for (file, text) in [("appearance.toml", look.0), ("shell.toml", look.1)] {
            if !text.is_empty() {
                std::fs::write(runtime_dir.join("config/koema").join(file), text).unwrap();
            }
        }
        if private_apps {
            // an empty `share` makes it the only data folder; the apps are in the data home
            std::fs::create_dir_all(runtime_dir.join("share")).unwrap();
            // the icons are the system's (for the pictures), the apps are not
            let _ = std::os::unix::fs::symlink("/usr/share/icons", runtime_dir.join("share/icons"));
            let applications = runtime_dir.join("data/applications");
            std::fs::create_dir_all(&applications).unwrap();
            for (id, name, program) in PARENTAL_APPS {
                let entry = format!("[Desktop Entry]\nType=Application\nName={name}\nExec={program}\n");
                std::fs::write(applications.join(format!("{id}.desktop")), entry).unwrap();
            }
        }
        // the pictures in another language say it at the end of their name
        for language in ["en", "es"] {
            if name.starts_with("fotos-") && name.ends_with(&format!("-{language}")) {
                std::fs::write(runtime_dir.join("english-locale"), english_locale().display().to_string()).unwrap();
                std::fs::write(runtime_dir.join("locale-language"), language).unwrap();
            }
        }
        if name == "pa-pular" {
            for n in 10..40 {
                let entry = format!("[Desktop Entry]\nType=Application\nName=Programa {n}\nExec=true\n");
                std::fs::write(runtime_dir.join(format!("data/applications/p{n}.desktop")), entry).unwrap();
            }
        }
        if greetd {
            fake_autologin::write_config(runtime_dir, "");
        }
        if name == "contas-ao-vivo" {
            // archiso's folder is there since the boot
            std::fs::create_dir(runtime_dir.join("archiso")).unwrap();
        }
        fake = Some(FakeAccounts {
            accounts,
            icons,
            _bus: bus,
        });
    });
    (koema_comp, painel, folder, seen, fake.unwrap())
}

impl KoemaComp {
    /// The Usuários page once the accounts card has its rows.
    fn contas(&mut self, painel: &mut Painel, seen: &Seen) -> seen::Screen {
        self.go(painel, seen, "usuarios");
        self.until(painel, seen, "the accounts", |page| {
            page.says("Contas do computador") && row_button(page, "Apagar", "joao").is_some()
        })
    }
}

/// The button `name` of the row of the account `login`: its buttons come just before its switch.
fn row_button<'a>(page: &'a seen::Screen, name: &str, login: &str) -> Option<&'a seen::Node> {
    let nodes = page.nodes();
    let switch = format!("Login automático de {login}");
    let at = nodes
        .iter()
        .position(|node| node.role == "switch" && node.name == switch)?;
    nodes[..at]
        .iter()
        .rev()
        .take_while(|node| node.role != "switch")
        .find(|node| node.role == "button" && node.name == name)
}

impl KoemaComp {
    /// Flips the check box `name` with the keyboard (a GtkCheckButton has no action to click),
    /// searching forward, or backward if `back`, from where the keyboard is.
    fn flip(&mut self, painel: &mut Painel, seen: &Seen, name: &str, back: bool) {
        let before = self
            .read(painel, seen)
            .find("checkbox", name)
            .map(|check| check.chosen);
        if back {
            self.back_to(painel, seen, "checkbox", name);
        } else {
            self.tab_to(painel, seen, "checkbox", name);
        }
        self.type_key(painel, SPACE);
        self.until(painel, seen, "the check box flipped", |page| {
            page.find("checkbox", name).map(|check| check.chosen) != before
        });
    }
}

fn button_is(page: &seen::Screen, name: &str) -> Option<bool> {
    page.find("button", name).map(|button| button.sensitive)
}

/// The list shows each account with its login name and type; the own account is
/// not deleted and the last administrator does not become a common one, each with its reason on
/// the row; a type is changed (allowing the password prompt) and the rule follows it.
#[test]
fn the_usuarios_page_lists_the_accounts_and_keeps_the_own_one_and_the_last_administrator() {
    let (mut koema_comp, mut painel, _, seen, fake) = open_contas("contas-lista", true, true);
    let accounts = fake.accounts.as_ref().unwrap();
    let page = koema_comp.contas(&mut painel, &seen);
    for line in [
        "maria · Administrador · sua conta",
        "joao · Comum",
        "ana · Comum",
        "Joao Lima",
        "Ana Dias",
    ] {
        assert!(page.says(line), "{line}\n{}", page.dump());
    }
    assert!(
        page.says("A sua própria conta não pode ser apagada. É a única conta de administrador: precisa continuar sendo."),
        "{}",
        page.dump()
    );
    assert_eq!(
        row_button(&page, "Apagar", "maria").map(|button| button.sensitive),
        Some(false)
    );
    assert_eq!(
        row_button(&page, "Tornar comum", "maria").map(|button| button.sensitive),
        Some(false)
    );
    assert_eq!(
        row_button(&page, "Apagar", "joao").map(|button| button.sensitive),
        Some(true)
    );
    assert_eq!(
        row_button(&page, "Tornar administrador", "joao").map(|button| button.sensitive),
        Some(true)
    );

    seen.click(row_button(&page, "Tornar administrador", "joao").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "joao an administrator", |page| {
        page.says("joao · Administrador")
    });
    assert_eq!(accounts.kind_of("joao"), Some(1));
    assert_eq!(accounts.script.lock().unwrap().kinds, [("joao".to_owned(), 1)]);
    assert_eq!(accounts.script.lock().unwrap().interactive, [true]);
    // two administrators now: the own one may lose the type, and still is not deleted
    assert_eq!(
        row_button(&page, "Tornar comum", "maria").map(|button| button.sensitive),
        Some(true),
        "{}",
        page.dump()
    );
    assert_eq!(
        row_button(&page, "Apagar", "maria").map(|button| button.sensitive),
        Some(false)
    );
    assert!(
        page.says("A sua própria conta não pode ser apagada."),
        "{}",
        page.dump()
    );
    // a refusal is said in plain words and the type stays
    accounts.script.lock().unwrap().refused = Some("org.freedesktop.Accounts.Error.PermissionDenied");
    seen.click(row_button(&page, "Tornar comum", "joao").unwrap());
    koema_comp.until(&mut painel, &seen, "the refusal", |page| {
        page.says("Não foi possível mudar a conta: o sistema não autorizou.")
    });
    assert_eq!(accounts.kind_of("joao"), Some(1));
    assert_eq!(painel.ended, None);
}

/// Without AccountsService the card is dimmed and says so.
#[test]
fn the_usuarios_page_without_the_service_dims_the_accounts_card() {
    let (mut koema_comp, mut painel, _, seen, _fake) = open_contas("contas-sem-servico", false, true);
    koema_comp.go(&mut painel, &seen, "usuarios");
    let page = koema_comp.until(&mut painel, &seen, "the line that adds", |page| {
        page.says("Adicionar uma conta") && page.find("button", "Adicionar conta").is_some()
    });
    assert_eq!(
        button_is(&page, "Adicionar conta"),
        Some(false),
        "{}",
        page.dump()
    );
    // the line is dimmed and says why where its description is; no account, no section of them
    assert!(
        page.says("O serviço de contas de usuários não está instalado ou não está rodando."),
        "{}",
        page.dump()
    );
    assert!(!page.says("Contas do computador"), "{}", page.dump());
    assert!(row_button(&page, "Apagar", "joao").is_none());
    assert_eq!(painel.ended, None);
}

/// A new account is made from the form: its login follows the name until it is
/// edited, a bad login keeps Criar conta dimmed, the type is chosen, and with the password set at
/// the first login the service gets the type and `SetPasswordMode` 1 (allowing the prompt).
#[test]
fn a_new_account_is_created_with_its_password_set_at_the_first_login() {
    let (mut koema_comp, mut painel, _, seen, fake) = open_contas("contas-criar", true, true);
    let accounts = fake.accounts.as_ref().unwrap();
    let page = koema_comp.contas(&mut painel, &seen);
    seen.click(page.find("button", "Adicionar conta").unwrap());
    koema_comp.until(&mut painel, &seen, "the form", |page| {
        text_box(page, "Nome da nova conta").is_some_and(|name| name.focused)
    });
    assert_eq!(
        button_is(&koema_comp.read(&mut painel, &seen), "Criar conta"),
        Some(false)
    );
    koema_comp.type_text(&mut painel, "rui santos");
    let page = koema_comp.until(&mut painel, &seen, "the login suggested", |page| {
        text_box(page, "Nome de login da nova conta").is_some_and(|login| seen.text(&login) == "rui")
    });
    assert_eq!(button_is(&page, "Criar conta"), Some(true), "{}", page.dump());
    // a login that is not one keeps the button dimmed
    koema_comp.type_key(&mut painel, TAB);
    koema_comp.chord(&mut painel, &[CTRL, A]);
    koema_comp.type_text(&mut painel, "rui bad");
    let page = koema_comp.until(&mut painel, &seen, "the bad login", |page| {
        text_box(page, "Nome de login da nova conta").is_some_and(|login| seen.text(&login) == "rui bad")
    });
    assert_eq!(button_is(&page, "Criar conta"), Some(false), "{}", page.dump());
    koema_comp.chord(&mut painel, &[CTRL, A]);
    koema_comp.type_text(&mut painel, "rui");
    let page = koema_comp.until(&mut painel, &seen, "the good login", |page| {
        button_is(page, "Criar conta") == Some(true)
    });
    koema_comp.flip(&mut painel, &seen, "Administrador", false);
    seen.click(page.find("button", "Criar conta").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the account", |page| {
        page.says("rui · Administrador") && page.find("button", "Adicionar conta").is_some()
    });
    assert!(
        page.find("button", "Criar conta").is_none(),
        "the form closed\n{}",
        page.dump()
    );
    koema_comp.until(&mut painel, &seen, "the password mode", |_| {
        !accounts.script.lock().unwrap().modes.is_empty()
    });
    let script = accounts.script.lock().unwrap();
    assert_eq!(script.created, [("rui".to_owned(), "rui santos".to_owned(), 1)]);
    assert_eq!(script.modes, [("rui".to_owned(), 1)]);
    assert!(script.passwords.is_empty());
    assert_eq!(script.interactive, [true, true]);
    assert_eq!(painel.ended, None);
}

/// With an initial password the service gets only a crypted hash of it; Criar
/// conta waits until the two agree, the entries are empty afterwards, and the password is never in
/// the tree; a login that exists is refused in the service's words and the form stays.
#[test]
fn a_new_account_with_an_initial_password_gives_the_service_only_its_hash() {
    let (mut koema_comp, mut painel, _, seen, fake) = open_contas("contas-senha", true, true);
    let accounts = fake.accounts.as_ref().unwrap();
    let page = koema_comp.contas(&mut painel, &seen);
    seen.click(page.find("button", "Adicionar conta").unwrap());
    koema_comp.until(&mut painel, &seen, "the form", |page| {
        text_box(page, "Nome da nova conta").is_some_and(|name| name.focused)
    });
    koema_comp.type_text(&mut painel, "joao outro");
    koema_comp.type_key(&mut painel, TAB);
    koema_comp.chord(&mut painel, &[CTRL, A]);
    koema_comp.type_text(&mut painel, "joao");
    koema_comp.until(&mut painel, &seen, "the login", |page| {
        button_is(page, "Criar conta") == Some(true)
    });
    koema_comp.flip(&mut painel, &seen, "Definir a senha no primeiro login", false);
    type_secret(&mut koema_comp, &mut painel, &seen, "Senha inicial", "umasenhaboa");
    let page = koema_comp.read(&mut painel, &seen);
    assert_eq!(
        button_is(&page, "Criar conta"),
        Some(false),
        "no repetition yet\n{}",
        page.dump()
    );
    koema_comp.type_key(&mut painel, ENTER);
    type_secret(
        &mut koema_comp,
        &mut painel,
        &seen,
        "Repetir a senha inicial",
        "umasenhaboa",
    );
    let page = koema_comp.until(&mut painel, &seen, "agreed", |page| {
        button_is(page, "Criar conta") == Some(true)
    });
    assert!(!page.dump().contains("umasenhaboa"), "{}", page.dump());
    // the login exists: refused in the service's words, the form stays
    seen.click(page.find("button", "Criar conta").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the refusal", |page| {
        page.nodes()
            .iter()
            .any(|node| node.name.contains("already exists"))
    });
    assert!(page.find("button", "Criar conta").is_some(), "{}", page.dump());
    assert!(accounts.script.lock().unwrap().passwords.is_empty());
    // another login: made, with a hash
    koema_comp.until(&mut painel, &seen, "the keyboard on the login", |page| {
        text_box(page, "Nome de login da nova conta").is_some_and(|login| login.focused)
    });
    koema_comp.chord(&mut painel, &[CTRL, A]);
    koema_comp.type_text(&mut painel, "joao2");
    koema_comp.until(&mut painel, &seen, "typed", |page| {
        text_box(page, "Nome de login da nova conta").is_some_and(|login| seen.text(&login) == "joao2")
    });
    // the passwords were emptied when they were sent: typed again, three Tabs on (the check boxes)
    for _ in 0..3 {
        koema_comp.type_key(&mut painel, TAB);
    }
    type_secret(&mut koema_comp, &mut painel, &seen, "Senha inicial", "umasenhaboa");
    koema_comp.type_key(&mut painel, ENTER);
    type_secret(
        &mut koema_comp,
        &mut painel,
        &seen,
        "Repetir a senha inicial",
        "umasenhaboa",
    );
    let page = koema_comp.until(&mut painel, &seen, "agreed", |page| {
        button_is(page, "Criar conta") == Some(true)
    });
    seen.click(page.find("button", "Criar conta").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the account", |page| {
        page.says("joao2 · Comum")
    });
    assert!(!page.dump().contains("umasenhaboa"), "{}", page.dump());
    let script = accounts.script.lock().unwrap();
    let [(who, hashed)] = &script.passwords[..] else {
        panic!("one password: {:?}", script.passwords)
    };
    assert_eq!(who, "joao2");
    assert!(hashed.starts_with("$y$") && koema_shell::accounts::hash::verify("umasenhaboa", hashed));
    assert!(script.modes.is_empty());
    drop(script);
    // the form is empty when it opens again
    seen.click(page.find("button", "Adicionar conta").unwrap());
    koema_comp.until(&mut painel, &seen, "an empty form", |page| {
        text_box(page, "Nome da nova conta").is_some_and(|name| seen.text(&name).is_empty())
            && text_box(page, "Nome de login da nova conta").is_some_and(|login| seen.text(&login).is_empty())
    });
    assert_eq!(painel.ended, None);
}

/// Apagar on a long list shows the question in the window (it is under the list;
/// the page used to jump to the top, and the question was out of sight).
#[test]
fn the_question_to_delete_an_account_is_in_view_on_a_long_list() {
    let (mut koema_comp, mut painel, _, seen, fake) = open_contas("contas-apagar-a-vista", true, true);
    let accounts = fake.accounts.as_ref().unwrap();
    koema_comp.contas(&mut painel, &seen);
    for n in 0..10 {
        accounts.add_user(
            own_uid() + 10 + n,
            &format!("extra{n}"),
            &format!("Extra {n}"),
            false,
        );
    }
    let page = koema_comp.until(&mut painel, &seen, "the long list", |page| {
        row_button(page, "Apagar", "extra9").is_some()
    });
    let (_, _, _, window_height) = seen.extents(page.all("window")[0]);
    // the last row is under the fold, and so is where the question will be
    let last = row_button(&page, "Apagar", "extra9").unwrap();
    assert!(
        seen.extents(last).1 >= window_height,
        "the list must be longer than the window"
    );
    let row_at = |page: &seen::Screen| row_button(page, "Apagar", "joao").map(|row| seen.extents(row).1);
    let before = row_at(&page).unwrap();
    seen.click(row_button(&page, "Apagar", "joao").unwrap());
    let said = std::cell::RefCell::new(String::new());
    let page = koema_comp.until(&mut painel, &seen, "the question in view", |page| {
        let question = page.find("button", "Apagar a conta").map(|button| {
            let (_, y, _, height) = seen.extents(button);
            (y, y + height)
        });
        // for a failure: where the question is and how far the page went
        let now = format!(
            "the question at {question:?} of {window_height}, the page scrolled {:?} since the click",
            row_at(page).map(|row| before - row)
        );
        if *said.borrow() != now {
            eprintln!("{now}");
            said.replace(now);
        }
        question.is_some_and(|(top, bottom)| top >= 0 && bottom <= window_height)
    });
    assert!(
        page.says("Apagar a conta de Joao Lima (joao)?"),
        "{}",
        page.dump()
    );
}

/// An account is deleted after a question that asks about the home folder;
/// Cancelar and Esc delete nothing; a refusal is said.
#[test]
fn an_account_is_deleted_after_a_question_about_its_home_folder() {
    let (mut koema_comp, mut painel, _, seen, fake) = open_contas("contas-apagar", true, true);
    let accounts = fake.accounts.as_ref().unwrap();
    let page = koema_comp.contas(&mut painel, &seen);
    seen.click(row_button(&page, "Apagar", "ana").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the question", |page| {
        page.says("Apagar a conta de Ana Dias (ana)?")
    });
    seen.click(page.find("button", "Cancelar").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "no question", |page| {
        !page.says("Apagar a conta de Ana Dias (ana)?")
    });
    assert!(accounts.script.lock().unwrap().deleted.is_empty());
    // joao, with the home folder
    seen.click(row_button(&page, "Apagar", "joao").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the question", |page| {
        page.says("Apagar a conta de Joao Lima (joao)?")
    });
    let files = "Apagar também a pasta pessoal e os arquivos da conta";
    let kept = page
        .find("checkbox", files)
        .unwrap_or_else(|| panic!("{}", page.dump()));
    assert!(!kept.chosen, "kept by default");
    koema_comp.flip(&mut painel, &seen, files, true);
    seen.click(page.find("button", "Apagar a conta").unwrap());
    koema_comp.until(&mut painel, &seen, "joao gone", |page| {
        row_button(page, "Apagar", "joao").is_none()
    });
    assert_eq!(accounts.logins(), ["maria", "ana"]);
    // ana, keeping the folder, and a refusal first
    accounts.script.lock().unwrap().refused = Some("org.freedesktop.Accounts.Error.PermissionDenied");
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(row_button(&page, "Apagar", "ana").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the question", |page| {
        page.find("button", "Apagar a conta").is_some()
    });
    seen.click(page.find("button", "Apagar a conta").unwrap());
    koema_comp.until(&mut painel, &seen, "the refusal", |page| {
        page.says("Não foi possível mudar a conta: o sistema não autorizou.")
    });
    assert_eq!(accounts.logins(), ["maria", "ana"]);
    accounts.script.lock().unwrap().refused = None;
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(row_button(&page, "Apagar", "ana").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the question", |page| {
        page.find("button", "Apagar a conta").is_some()
    });
    seen.click(page.find("button", "Apagar a conta").unwrap());
    koema_comp.until(&mut painel, &seen, "ana gone", |page| {
        row_button(page, "Apagar", "ana").is_none()
    });
    let script = accounts.script.lock().unwrap();
    let uid = i64::from(own_uid());
    assert_eq!(
        script.deleted,
        [(uid + 1, true), (uid + 2, false)],
        "the refused one never counted"
    );
    assert!(script.interactive.iter().all(|asked| *asked));
    drop(script);
    assert_eq!(painel.ended, None);
}

/// In the live session the automatic login is the live system's own, and its row would change
/// nothing: it is not there for the screen reader, the keyboard, the mouse nor the search. On an
/// installed system it is there, between an account's buttons and the next account's.
#[test]
fn the_row_of_the_automatic_login_is_not_in_the_live_session() {
    for live in [false, true] {
        let name = if live { "contas-ao-vivo" } else { "contas-instalado" };
        let (mut koema_comp, mut painel, folder, seen, _fake) = open_contas(name, true, true);
        koema_comp.go(&mut painel, &seen, "usuarios");
        let page = koema_comp.until(&mut painel, &seen, "the accounts", |page| {
            page.says("Joao Lima") && page.says("Ana Dias")
        });
        let of_it = |page: &seen::Screen| page.nodes().iter().any(|node| node.name.contains("Login automático"));
        assert_eq!(of_it(&page), !live, "live: {live}\n{}", page.dump());
        // the keyboard goes from the last button of an account to what comes after it
        let on = |page: &seen::Screen, name: &str| page.nodes().iter().any(|node| node.focused && node.name == name);
        koema_comp.tab_to_where(&mut painel, &seen, "joao's Apagar", |page| on(page, "Apagar"));
        koema_comp.type_key(&mut painel, TAB);
        let next = if live { "Tornar administrador" } else { "Login automático de joao" };
        koema_comp.until(&mut painel, &seen, next, |page| on(page, next));
        let page = typed_search(&mut koema_comp, &mut painel, &seen, "login automatico");
        let found = results_of(&page).unwrap();
        assert!(!live || !found.iter().any(|(line, _)| line.contains("Login automático")), "{found:?}");
        koema_comp.type_key(&mut painel, ESC);
        if live {
            // nor is anything said of a file that only the row needs
            std::fs::remove_file(fake_autologin::config(&folder)).unwrap();
            koema_comp.wait(&mut painel, Duration::from_secs(2));
            let page = koema_comp.read(&mut painel, &seen);
            assert!(!page.says("O login automático precisa do greetd do KoemaOS: o arquivo de configuração dele não existe neste sistema."));
        }
        assert_eq!(painel.ended, None);
    }
}

/// The automatic login is read from the greetd file and switched by the helper
/// (`on <user>` and `off`), which replaces the user, not stacking sections; another program's
/// change of the file is followed; a refusal of the password window is said and nothing changes.
#[test]
fn the_automatic_login_is_read_from_the_greetd_file_and_switched_by_the_helper() {
    let (mut koema_comp, mut painel, folder, seen, _fake) = open_contas("contas-login-automatico", true, true);
    let page = koema_comp.contas(&mut painel, &seen);
    let switch = |page: &seen::Screen, login: &str| {
        page.find("switch", &format!("Login automático de {login}"))
            .cloned()
            .unwrap()
    };
    assert!(
        switch(&page, "joao").sensitive && !switch(&page, "joao").chosen,
        "{}",
        page.dump()
    );
    assert!(!page.says("O login automático precisa do greetd do KoemaOS: o arquivo de configuração dele não existe neste sistema."));
    let file = fake_autologin::config(&folder);

    seen.click(&switch(&page, "joao"));
    let page = koema_comp.until(&mut painel, &seen, "joao on", |page| {
        page.find("switch", "Login automático de joao")
            .is_some_and(|switch| switch.chosen)
    });
    assert_eq!(fake_autologin::calls(&folder), ["on joao"]);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.ends_with(
            "[initial_session]\ncommand = \"/usr/bin/koema-comp --real-session\"\nuser = \"joao\"\n"
        ),
        "{text}"
    );
    assert!(
        text.starts_with("[terminal]\nvt = 1\n"),
        "the rest is kept\n{text}"
    );
    // another account: replaces
    seen.click(&switch(&page, "ana"));
    let page = koema_comp.until(&mut painel, &seen, "ana on", |page| {
        page.find("switch", "Login automático de ana")
            .is_some_and(|switch| switch.chosen)
            && page
                .find("switch", "Login automático de joao")
                .is_some_and(|switch| !switch.chosen)
    });
    assert_eq!(fake_autologin::calls(&folder), ["on joao", "on ana"]);
    assert_eq!(
        std::fs::read_to_string(&file)
            .unwrap()
            .matches("[initial_session]")
            .count(),
        1
    );
    // a refusal of the password window: said, and the switch is as the file says
    fake_autologin::end_with(&folder, 126);
    seen.click(&switch(&page, "maria"));
    let page = koema_comp.until(&mut painel, &seen, "the refusal", |page| {
        page.says("Não foi possível mudar o login automático: a senha de administrador não foi dada ou não foi aceita.")
    });
    assert!(
        !switch(&page, "maria").chosen && switch(&page, "ana").chosen,
        "{}",
        page.dump()
    );
    std::fs::remove_file(folder.join("autologin-helper.exit")).unwrap();
    // off
    seen.click(&switch(&page, "ana"));
    koema_comp.until(&mut painel, &seen, "off", |page| {
        page.find("switch", "Login automático de ana")
            .is_some_and(|switch| !switch.chosen && switch.sensitive)
    });
    assert_eq!(
        fake_autologin::calls(&folder),
        ["on joao", "on ana", "on maria", "off"]
    );
    assert!(
        !std::fs::read_to_string(&file)
            .unwrap()
            .contains("initial_session")
    );
    // another program turns it on
    std::fs::write(
        &file,
        "[initial_session]\ncommand = \"/usr/bin/koema-comp --real-session\"\nuser = \"joao\"\n",
    )
    .unwrap();
    koema_comp.until(&mut painel, &seen, "followed", |page| {
        page.find("switch", "Login automático de joao")
            .is_some_and(|switch| switch.chosen)
    });
    assert_eq!(painel.ended, None);
}

/// Without greetd's file of the KoemaOS (plain Arch) the switches are dimmed and
/// the page says why; when the file appears they come alive.
#[test]
fn without_the_greetd_file_the_automatic_login_is_dimmed_and_says_why() {
    let (mut koema_comp, mut painel, folder, seen, _fake) = open_contas("contas-sem-greetd", true, false);
    let page = koema_comp.contas(&mut painel, &seen);
    assert!(
        page.says("O login automático precisa do greetd do KoemaOS: o arquivo de configuração dele não existe neste sistema."),
        "{}",
        page.dump()
    );
    assert!(!page.find("switch", "Login automático de joao").unwrap().sensitive);
    // the rest of the card works
    assert_eq!(
        row_button(&page, "Apagar", "joao").map(|button| button.sensitive),
        Some(true)
    );
    fake_autologin::write_config(&folder, "");
    koema_comp.until(&mut painel, &seen, "the file", |page| {
        page.find("switch", "Login automático de joao").is_some_and(|switch| switch.sensitive)
            && !page.says("O login automático precisa do greetd do KoemaOS: o arquivo de configuração dele não existe neste sistema.")
    });
    assert!(fake_autologin::calls(&folder).is_empty());
    assert_eq!(painel.ended, None);
}

/// Pictures of the accounts card, in both Temas: the list with the automatic login on, the form of
/// a new account, the question of a deletion, and the card without greetd. Run with the folder for
/// the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_contas_card() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    for (case, greetd) in [("lista", true), ("sem-greetd", false)] {
        let (mut koema_comp, mut painel, folder, seen, fake) =
            open_contas(&format!("fotos-contas-{case}"), true, greetd);
        let config = folder.join("config/koema");
        let shoot = |koema_comp: &mut KoemaComp,
                     painel: &mut Painel,
                     camera: &mut camera::Camera,
                     state: &str,
                     width: &str| {
            for (scheme, look) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
                std::fs::write(config.join("shell.toml"), look).unwrap();
                koema_comp.wait(painel, Duration::from_secs(1));
                let output = koema_comp.outputs[0].clone();
                camera.take(
                    &mut koema_comp.state,
                    &output,
                    &format!("painel-contas-{case}-{state}-{scheme}-{width}"),
                );
            }
        };
        // a photo for joao, as the service keeps it
        let photo = fake.icons.join("foto.png");
        {
            let mut encoder = png::Encoder::new(std::fs::File::create(&photo).unwrap(), 64, 64);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            let pixels: Vec<u8> = (0..64u32)
                .flat_map(|y| (0..64u32).flat_map(move |x| [(x * 4) as u8, (y * 4) as u8, 160]))
                .collect();
            encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
        }
        let accounts = fake.accounts.as_ref().unwrap();
        let joao = format!("/org/freedesktop/Accounts/User{}", own_uid() + 1);
        accounts.service.set(
            &joao,
            "org.freedesktop.Accounts.User",
            "IconFile",
            glib::variant::ToVariant::to_variant(&photo.to_string_lossy().to_string()),
        );
        let page = koema_comp.contas(&mut painel, &seen);
        koema_comp.wait(&mut painel, Duration::from_millis(500));
        if greetd {
            seen.click(page.find("switch", "Login automático de joao").unwrap());
            koema_comp.until(&mut painel, &seen, "joao on", |page| {
                page.find("switch", "Login automático de joao")
                    .is_some_and(|switch| switch.chosen)
            });
        }
        for width in ["larga", "estreita"] {
            if width == "estreita" {
                koema_comp.narrow(&mut painel);
            }
            shoot(&mut koema_comp, &mut painel, &mut camera, "lista", width);
        }
        if greetd {
            let page = koema_comp.read(&mut painel, &seen);
            seen.click(row_button(&page, "Apagar", "ana").unwrap());
            koema_comp.until(&mut painel, &seen, "the question", |page| {
                page.says("Apagar a conta de Ana Dias (ana)?")
            });
            shoot(&mut koema_comp, &mut painel, &mut camera, "apagar", "estreita");
            let page = koema_comp.read(&mut painel, &seen);
            seen.click(page.find("button", "Cancelar").unwrap());
            let page = koema_comp.until(&mut painel, &seen, "closed", |page| {
                page.find("button", "Adicionar conta").is_some()
            });
            seen.click(page.find("button", "Adicionar conta").unwrap());
            koema_comp.until(&mut painel, &seen, "the form", |page| {
                text_box(page, "Nome da nova conta").is_some_and(|name| name.focused)
            });
            koema_comp.type_text(&mut painel, "rui santos");
            koema_comp.until(&mut painel, &seen, "the login", |page| {
                button_is(page, "Criar conta") == Some(true)
            });
            koema_comp.flip(&mut painel, &seen, "Definir a senha no primeiro login", false);
            type_secret(&mut koema_comp, &mut painel, &seen, "Senha inicial", "umasenhaboa");
            shoot(&mut koema_comp, &mut painel, &mut camera, "formulario", "estreita");
        }
    }
}

/// The apps the Controle parental's list has in these tests: id, name and program.
const PARENTAL_APPS: [(&str, &str, &str); 3] = [
    ("koema-test-dados", "Jogo de Dados", "cat"),
    ("koema-test-calc", "Calculadora", "ls"),
    ("koema-test-nav", "Navegador", "true"),
];

impl KoemaComp {
    /// The Usuários page once the Controle parental of joao is there.
    fn parental(&mut self, painel: &mut Painel, seen: &Seen) -> seen::Screen {
        self.go(painel, seen, "usuarios");
        self.until(painel, seen, "the Controle parental", |page| {
            page.find("switch", "Controle parental (joao)").is_some_and(|switch| switch.sensitive)
        })
    }
}

/// The fake service, and joao's uid (who has malcontent's interface, unlimited).
fn with_parental(fake: &FakeAccounts) -> (&private_accounts::Accounts, u32) {
    (fake.accounts.as_ref().unwrap(), own_uid() + 1)
}

/// An administrator limits joao by the keyboard and by clicks: the switch, the age, installing,
/// the apps with their search; everything reaches the service with the password prompt allowed and
/// the filter last; a refusal is said and changes nothing; what another program does is followed;
/// the page says what the control cannot do, and that an administrator cannot be controlled.
#[test]
fn an_administrator_limits_an_account_in_the_usuarios_page() {
    let (mut koema_comp, mut painel, _, seen, fake) = open_contas_with("parental-pagina", true, true, true, ("", ""));
    let (accounts, joao) = with_parental(&fake);
    let page = koema_comp.parental(&mut painel, &seen);
    for line in [
        "Controle parental",
        "Controle parental de Joao Lima",
        "Controle parental de Ana Dias",
        &koema_painel::usuarios::limit_text(),
    ] {
        assert!(page.says(line), "{line}\n{}", page.dump());
    }
    // a section for each common account, none for an administrator, and it is said why
    assert!(!page.says("Controle parental de Maria Souza"), "{}", page.dump());
    assert!(page.says("Limites para as outras contas"));
    assert!(!page.find("switch", "Controle parental (joao)").unwrap().chosen);
    for off in ["Pode instalar aplicativos (joao)", "Mostrar aplicativos sem classificação (joao)", "Bloquear Calculadora"] {
        assert!(page.find("switch", off).is_none(), "{off} is not in sight while the control is off: {}", page.dump());
    }
    assert!(page.find("combo box", "Qualquer idade").is_none());

    // the keyboard: the switch, with the space bar
    koema_comp.tab_to(&mut painel, &seen, "switch", "Controle parental (joao)");
    koema_comp.type_key(&mut painel, SPACE);
    let page = koema_comp.until(&mut painel, &seen, "the control on", |page| {
        page.find("switch", "Controle parental (joao)").is_some_and(|s| s.chosen)
            && page.find("combo box", "12 anos").is_some_and(|s| s.sensitive)
    });
    assert!(page.find("switch", "Pode instalar aplicativos (joao)").unwrap().chosen);
    let oars = |accounts: &private_accounts::Accounts| {
        accounts
            .parental(joao, "OarsFilter")
            .and_then(|value| value.get::<(String, std::collections::HashMap<String, String>)>())
            .unwrap()
            .1
    };
    assert_eq!(oars(accounts).len(), 28, "the age 12 is kept as OARS values");
    assert_eq!(oars(accounts)["sex-nudity"], "mild");
    // the age: chosen in its list, 16 and then L, and read back by the service
    const AGES: [&str; 7] = ["Qualquer idade", "L (livre para todos)", "10 anos", "12 anos", "14 anos", "16 anos", "18 anos"];
    koema_comp.choose(&mut painel, &seen, 0, &AGES, "16 anos");
    koema_comp.until(&mut painel, &seen, "16 kept", |_| oars(accounts)["sex-nudity"] == "intense");
    koema_comp.choose(&mut painel, &seen, 0, &AGES, "L (livre para todos)");
    koema_comp.until(&mut painel, &seen, "L kept", |_| oars(accounts)["violence-cartoon"] == "none");
    koema_comp.choose(&mut painel, &seen, 0, &AGES, "12 anos");
    koema_comp.until(&mut painel, &seen, "12 kept", |_| oars(accounts)["violence-cartoon"] == "intense");
    {
        let script = accounts.script.lock().unwrap();
        assert!(!script.sets.is_empty() && script.sets.iter().all(|(path, _, interactive)| path.ends_with(&format!("User{joao}")) && *interactive));
    }

    // installing: off; the apps with no rating: shown
    seen.click(page.find("switch", "Pode instalar aplicativos (joao)").unwrap());
    koema_comp.until(&mut painel, &seen, "installing off", |_| {
        accounts.parental(joao, "AllowUserInstallation").and_then(|v| v.get::<bool>()) == Some(false)
    });
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("switch", "Mostrar aplicativos sem classificação (joao)").unwrap());
    koema_comp.until(&mut painel, &seen, "unrated shown", |_| {
        accounts
            .parental(joao, "AppFilter")
            .and_then(|v| v.get::<(bool, Vec<String>)>())
            .is_some_and(|(_, list)| list == ["koema:show-unrated"])
    });

    // an app is blocked by its program; the search narrows the list
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("switch", "Bloquear Jogo de Dados").unwrap());
    koema_comp.until(&mut painel, &seen, "the app blocked", |_| {
        accounts
            .parental(joao, "AppFilter")
            .and_then(|v| v.get::<(bool, Vec<String>)>())
            .is_some_and(|(_, list)| list.len() == 2 && list[0].ends_with("/cat"))
    });
    koema_comp.tab_to(&mut painel, &seen, "search box", "Buscar aplicativos (joao)");
    koema_comp.type_text(&mut painel, "calc");
    // joao's list is the one in reach (ana's has the same apps, off)
    let in_reach = |page: &seen::Screen, app: &str| {
        (page.nodes().iter()).any(|node| node.role == "switch" && node.name == format!("Bloquear {app}") && node.sensitive)
    };
    let page = koema_comp.until(&mut painel, &seen, "the search", |page| {
        in_reach(page, "Calculadora") && !in_reach(page, "Navegador")
    });
    assert!(!in_reach(&page, "Jogo de Dados"), "{}", page.dump());

    // a refused password: said, and the page is as the service has it
    accounts.script.lock().unwrap().refused = Some("org.freedesktop.DBus.Error.AccessDenied");
    seen.click(page.find("switch", "Bloquear Calculadora").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the refusal", |page| {
        page.says("Não foi possível mudar a conta: o sistema não autorizou.")
    });
    assert!(!page.find("switch", "Bloquear Calculadora").unwrap().chosen, "{}", page.dump());
    accounts.script.lock().unwrap().refused = None;

    // another program (malcontent's own) changes it: followed
    accounts.set_parental_elsewhere(joao, "AllowUserInstallation", glib::variant::ToVariant::to_variant(&true));
    koema_comp.until(&mut painel, &seen, "installing back", |page| {
        page.find("switch", "Pode instalar aplicativos (joao)").is_some_and(|s| s.chosen)
    });

    // off: back to no limit at all
    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("switch", "Controle parental (joao)").unwrap());
    koema_comp.until(&mut painel, &seen, "everything back", |_| {
        accounts.parental(joao, "OarsFilter").and_then(|v| v.get::<(String, std::collections::HashMap<String, String>)>()).is_some_and(|(_, o)| o.is_empty())
            && accounts.parental(joao, "AppFilter").and_then(|v| v.get::<(bool, Vec<String>)>()).is_some_and(|(_, l)| l.is_empty())
    });
    // on again, and "Qualquer idade" with no other limit is no limit: the switch goes off with it
    let page = koema_comp.until(&mut painel, &seen, "off", |page| {
        page.find("switch", "Controle parental (joao)").is_some_and(|s| !s.chosen && s.sensitive)
    });
    seen.click(page.find("switch", "Controle parental (joao)").unwrap());
    koema_comp.until(&mut painel, &seen, "on again", |page| page.find("combo box", "12 anos").is_some());
    koema_comp.choose(&mut painel, &seen, 0, &AGES, "Qualquer idade");
    let page = koema_comp.until(&mut painel, &seen, "off by itself", |page| {
        page.find("switch", "Controle parental (joao)").is_some_and(|s| !s.chosen)
    });
    assert!(oars(accounts).is_empty());
    // the lines stay for this visit: an app blocked now is a limit, and the switch goes on with it
    seen.click(page.find("switch", "Bloquear Calculadora").unwrap());
    koema_comp.until(&mut painel, &seen, "on by the app", |page| {
        page.find("switch", "Controle parental (joao)").is_some_and(|s| s.chosen)
    });
}

/// An account without malcontent's files says what is missing, and does not offer the control.
#[test]
fn an_account_without_the_interface_files_says_malcontent_is_missing() {
    let (mut koema_comp, mut painel, _, seen, _fake) = open_contas("parental-sem-interface", true, true);
    koema_comp.go(&mut painel, &seen, "usuarios");
    let page = koema_comp.until(&mut painel, &seen, "the missing files", |page| {
        page.says(&koema_painel::usuarios::missing_text())
    });
    assert!(!page.find("switch", "Controle parental (joao)").unwrap().sensitive, "{}", page.dump());
}

/// In the session of a controlled account the page says what is limited, with no control.
#[test]
fn a_controlled_account_sees_what_is_limited_and_has_no_control() {
    let (mut koema_comp, mut painel, _, seen, fake) = open_accounts("parental-propria", true);
    let accounts = fake.accounts.as_ref().unwrap();
    accounts.enable_parental(own_uid());
    let mut limits = koema_shell::accounts::parental::Limits::default();
    limits.set_age(Some(10));
    limits.install = false;
    limits.list = vec!["/usr/bin/cat".into()];
    accounts.set_parental_elsewhere(own_uid(), "OarsFilter", {
        let oars: std::collections::HashMap<String, String> = limits.oars.clone().into_iter().collect();
        glib::variant::ToVariant::to_variant(&("oars-1.1", oars))
    });
    accounts.set_parental_elsewhere(own_uid(), "AllowUserInstallation", glib::variant::ToVariant::to_variant(&false));
    accounts.set_parental_elsewhere(own_uid(), "AppFilter", glib::variant::ToVariant::to_variant(&(false, vec!["/usr/bin/cat".to_owned()])));
    koema_comp.go(&mut painel, &seen, "usuarios");
    let page = koema_comp.until(&mut painel, &seen, "the limits", |page| page.says("Limites desta conta"));
    for line in [
        "10 anos. Aplicativos sem classificação ficam escondidos.",
        "Não pode. Só usa o que já está instalado.",
        "1 aplicativo ou programa não abre nesta conta.",
        "Desligados nesta conta.",
        &koema_painel::usuarios::limit_text(),
    ] {
        assert!(page.says(line), "{line}\n{}", page.dump());
    }
    assert!(page.find("switch", "Controle parental (joao)").is_none() && !page.says("Limites para as outras contas"));
}

/// Pictures of the Controle parental on the Usuários page, in the dark and light looks, with the
/// text at 1.5 and in alto contraste, wide and narrow, at the section of an account limited (joao,
/// age 10, no installing, apps with no rating shown, one app blocked) and at the end of the page; and
/// with a search that finds no app.
/// Run with the folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_parental_control() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    for (look, accessibility, theme) in LOOKS {
        let (mut koema_comp, mut painel, _, seen, fake) = open_contas_with(
            &format!("fotos-parental-{look}"),
            true,
            true,
            true,
            (accessibility, theme),
        );
        let (accounts, joao) = with_parental(&fake);
        let mut limits = koema_shell::accounts::parental::Limits::default();
        limits.set_age(Some(10));
        let oars: std::collections::HashMap<String, String> = limits.oars.clone().into_iter().collect();
        accounts.set_parental_elsewhere(joao, "OarsFilter", glib::variant::ToVariant::to_variant(&("oars-1.1", oars)));
        accounts.set_parental_elsewhere(joao, "AllowUserInstallation", glib::variant::ToVariant::to_variant(&false));
        // Calculadora runs `ls`
        let program = glib::find_program_in_path("ls").unwrap().to_string_lossy().into_owned();
        accounts.set_parental_elsewhere(
            joao,
            "AppFilter",
            glib::variant::ToVariant::to_variant(&(false, vec![program, "koema:show-unrated".to_owned()])),
        );
        koema_comp.go(&mut painel, &seen, "usuarios");
        koema_comp.until(&mut painel, &seen, "the limits", |page| {
            page.find("switch", "Controle parental (joao)").is_some_and(|s| s.chosen)
                && page.find("switch", "Bloquear Calculadora").is_some_and(|s| s.chosen)
        });
        // at 1.5 the window is never narrower than 992, wider than the narrow monitor
        let widths: &[&str] = if look == "texto-grande" { &["larga"] } else { &["larga", "estreita"] };
        for width in widths {
            if *width == "estreita" {
                koema_comp.narrow(&mut painel);
            }
            koema_comp.tab_to(&mut painel, &seen, "search box", "Buscar aplicativos (joao)");
            koema_comp.type_text(&mut painel, "zzz");
            koema_comp.until(&mut painel, &seen, "nothing found", |page| page.says("Nenhum aplicativo encontrado"));
            koema_comp.wait(&mut painel, Duration::from_millis(600));
            let output = koema_comp.outputs[0].clone();
            camera.take(&mut koema_comp.state, &output, &format!("parental-sem-aplicativo-{look}-{width}"));
            koema_comp.chord(&mut painel, &[CTRL, A]);
            koema_comp.type_key(&mut painel, BACKSPACE);
            for (place, notches) in [("controle", if look == "texto-grande" { 15 } else { 9 }), ("fim", 60)] {
                koema_comp.scroll_by(&mut painel, -80);
                koema_comp.scroll_by(&mut painel, notches);
                koema_comp.wait(&mut painel, Duration::from_millis(600));
                let output = koema_comp.outputs[0].clone();
                camera.take(&mut koema_comp.state, &output, &format!("parental-{place}-{look}-{width}"));
            }
        }
    }
}

/// Pictures of the sentence that says how far the Controle parental goes, in the four looks and the
/// three languages. Run with the folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_how_far_the_parental_control_goes() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    for (look, accessibility, theme) in LOOKS {
        for (language, title) in [("pt", "Até onde isto vai"), ("en", "How far this goes"), ("es", "Hasta dónde llega esto")] {
            let users = if language == "en" { "users" } else { "usuarios" };
            let name = format!("fotos-limite-{look}-{language}");
            let (mut koema_comp, mut painel, _, seen, _fake) = open_contas_with(&name, true, true, true, (accessibility, theme));
            koema_comp.chord(&mut painel, &[CTRL, F]);
            koema_comp.type_text(&mut painel, users);
            koema_comp.wait(&mut painel, Duration::from_secs(2));
            koema_comp.type_key(&mut painel, ENTER);
            let output = koema_comp.outputs[0].clone();
            // down the page until the line is whole in the window
            for _ in 0..40 {
                let page = koema_comp.until(&mut painel, &seen, title, |page| page.says(title));
                let line = page.nodes().iter().find(|node| node.name == title).unwrap();
                if (100..500).contains(&seen.extents(line).1) {
                    break;
                }
                koema_comp.scroll_by(&mut painel, 1);
            }
            koema_comp.wait(&mut painel, Duration::from_millis(600));
            camera.take(&mut koema_comp.state, &output, &name);
        }
    }
}

/// Pictures of what the page says in the session of a controlled account (dark and light, wide and
/// narrow), in the folder `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_limits_of_a_controlled_account() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koema_comp, mut painel, config, seen, fake) = open_accounts("fotos-parental-propria", true);
    let accounts = fake.accounts.as_ref().unwrap();
    accounts.enable_parental(own_uid());
    let mut limits = koema_shell::accounts::parental::Limits::default();
    limits.set_age(Some(12));
    let oars: std::collections::HashMap<String, String> = limits.oars.into_iter().collect();
    accounts.set_parental_elsewhere(own_uid(), "OarsFilter", glib::variant::ToVariant::to_variant(&("oars-1.1", oars)));
    accounts.set_parental_elsewhere(own_uid(), "AllowUserInstallation", glib::variant::ToVariant::to_variant(&false));
    accounts.set_parental_elsewhere(
        own_uid(),
        "AppFilter",
        glib::variant::ToVariant::to_variant(&(false, vec!["/usr/bin/ls".to_owned(), "/usr/bin/cat".to_owned()])),
    );
    koema_comp.go(&mut painel, &seen, "usuarios");
    koema_comp.until(&mut painel, &seen, "the limits", |page| page.says("Limites desta conta"));
    for width in ["larga", "estreita"] {
        if width == "estreita" {
            koema_comp.narrow(&mut painel);
        }
        for (scheme, look) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
            std::fs::write(config.join("shell.toml"), look).unwrap();
            koema_comp.scroll_by(&mut painel, -80);
            koema_comp.scroll_by(&mut painel, 60);
            koema_comp.wait(&mut painel, Duration::from_millis(800));
            let output = koema_comp.outputs[0].clone();
            camera.take(&mut koema_comp.state, &output, &format!("parental-propria-{scheme}-{width}"));
        }
    }
}

// The screen chooser, `koema-painel --escolher-tela`, which
// xdg-desktop-portal-wlr runs as its chooser_cmd.

/// The two monitors, as the portal lists them (`chooser_type=dmenu`).
const TWO_MONITORS: &str =
    "Monitor: DP-1 Dell Inc. U2720Q (DP-1)\nMonitor: HDMI-A-1 LG Electronics 27GL (HDMI-A-1)\n";

/// The chooser asked about `list`, its window open and shown; what it printed and its log are in
/// `runtime_dir`. The list is its standard input as the portal gives it, and the connection to
/// Koema Comp is another descriptor.
fn chooser(name: &str, list: &str) -> (KoemaComp, Painel, PathBuf, Seen) {
    chooser_with_channel(name, list, None)
}

/// [`chooser`] with Koema Comp's query channel at `channel`, as the session tells it.
fn chooser_with_channel(name: &str, list: &str, channel: Option<&Path>) -> (KoemaComp, Painel, PathBuf, Seen) {
    let runtime_dir = runtime_dir(name);
    std::fs::write(runtime_dir.join("lista"), list).unwrap();
    let seen = Seen::start(name);
    let mut koema_comp = KoemaComp::new();
    let (server_end, client_end) = UnixStream::pair().unwrap();
    koema_comp
        .state
        .display_handle
        .insert_client(server_end, Arc::new(ClientState::default()))
        .unwrap();
    let mut args: Vec<String> = [
        "WAYLAND_DISPLAY",
        "DISPLAY",
        "GDK_BACKEND",
        "GSK_RENDERER",
        "KOEMA_COMP_SOCKET",
    ]
    .iter()
    .flat_map(|var| ["-u".to_owned(), var.to_string()])
    .collect();
    args.extend(channel.map(|channel| format!("KOEMA_COMP_SOCKET={}", channel.display())));
    args.extend([
        "WAYLAND_SOCKET=3".to_owned(),
        format!("XDG_RUNTIME_DIR={}", runtime_dir.display()),
        // an address that leads nowhere: never the user's session bus
        format!(
            "DBUS_SESSION_BUS_ADDRESS=unix:path={}",
            runtime_dir.join("no-bus").display()
        ),
        format!("HOME={}", runtime_dir.join("home").display()),
        format!("XDG_CONFIG_HOME={}", runtime_dir.join("config").display()),
        // nor the settings of the session the tests run in (GTK takes its icon theme from the folders of `XDG_CONFIG_DIRS`)
        format!("XDG_CONFIG_DIRS={}", runtime_dir.join("config-dirs").display()),
        format!("XDG_DATA_HOME={}", runtime_dir.join("data").display()),
        format!(
            "XDG_CACHE_HOME={}",
            Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache").display()
        ),
        "LC_ALL=C.UTF-8".to_owned(),
        "GTK_A11Y=atspi".to_owned(),
        format!("AT_SPI_BUS_ADDRESS={}", seen.address()),
        "GSETTINGS_BACKEND=memory".to_owned(),
        "XDG_CURRENT_DESKTOP=Koema".to_owned(),
        "sh".to_owned(),
        "-c".to_owned(),
        // the connection, which is this process's standard input, moves to 3 before the list
        // takes its place
        r#"exec "$0" --escolher-tela 3<&0 <"$1" >"$2" 2>"$3""#.to_owned(),
        env!("CARGO_BIN_EXE_koema-painel").to_owned(),
        runtime_dir.join("lista").display().to_string(),
        runtime_dir.join("escolha").display().to_string(),
        runtime_dir.join("painel.log").display().to_string(),
    ]);
    let mut command = Command::new("env");
    command.args(args).stdin(Stdio::from(OwnedFd::from(client_end)));
    let child = koema_comp::spawn::own_open_files(&mut command).spawn_tied().unwrap();
    let mut painel = Painel {
        child,
        ended: None,
        socket: None,
        asking: Vec::new(),
        shell: None,
    };
    let log = runtime_dir.join("painel.log");
    koema_comp.run_until(&mut painel, &log, "the chooser's window with the keyboard", |k| {
        k.a_window_has_the_keyboard()
    });
    (koema_comp, painel, runtime_dir, seen)
}

/// Runs Koema Comp until the chooser ends: how it ended and what it printed.
fn chooser_ended(koema_comp: &mut KoemaComp, painel: &mut Painel, runtime_dir: &Path) -> (ExitStatus, String) {
    let deadline = Instant::now() + TIMEOUT;
    while painel.ended.is_none() {
        koema_comp.turn(painel);
        assert!(Instant::now() < deadline, "the chooser did not end");
        thread::sleep(Duration::from_millis(5));
    }
    let printed = std::fs::read_to_string(runtime_dir.join("escolha")).unwrap();
    (painel.ended.unwrap(), printed)
}

/// It asks in Portuguese, the first monitor is the one chosen if Enter is all the user does, the
/// arrow keys choose another, and what is printed is the portal's own line, whole.
#[test]
fn the_screen_chooser_lists_the_monitors_and_enter_prints_the_chosen_ones_line() {
    let (mut koema_comp, mut painel, runtime_dir, seen) = chooser("escolher-tela-enter", TWO_MONITORS);
    let page = koema_comp.until(&mut painel, &seen, "the question and the monitors", |page| {
        page.says("Um aplicativo pede para ver a sua tela. Escolha o que compartilhar:")
            && page.find("button", "Compartilhar").is_some()
            && page.find("button", "Cancelar").is_some()
    });
    assert!(page.says("DP-1: Dell Inc. U2720Q (DP-1)"), "{}", page.dump());
    assert!(page.says("HDMI-A-1: LG Electronics 27GL (HDMI-A-1)"));
    let window = koema_comp.state.space.elements().next().unwrap().geometry();
    assert!(window.size.w <= 700, "fits a narrow monitor: {window:?}");

    // the window is deaf to Enter while nobody can have read it
    koema_comp.wait(&mut painel, second_enter::READ);
    koema_comp.type_key(&mut painel, DOWN);
    koema_comp.type_key(&mut painel, ENTER);
    let (status, printed) = chooser_ended(&mut koema_comp, &mut painel, &runtime_dir);
    assert!(status.success(), "{status:?}");
    assert_eq!(printed, "Monitor: HDMI-A-1 LG Electronics 27GL (HDMI-A-1)\n");
}

/// Esc, and the Cancelar button, print nothing and end with an error: nothing is shared.
#[test]
fn the_screen_chooser_prints_nothing_and_fails_when_cancelled() {
    let (mut koema_comp, mut painel, runtime_dir, _seen) = chooser("escolher-tela-esc", TWO_MONITORS);
    koema_comp.wait(&mut painel, Duration::from_millis(500));
    koema_comp.type_key(&mut painel, ESC);
    let (status, printed) = chooser_ended(&mut koema_comp, &mut painel, &runtime_dir);
    assert_eq!((status.code(), printed.as_str()), (Some(1), ""));

    let (mut koema_comp, mut painel, runtime_dir, seen) = chooser("escolher-tela-cancelar", TWO_MONITORS);
    let page = koema_comp.until(&mut painel, &seen, "its buttons", |page| {
        page.find("button", "Cancelar").is_some()
    });
    seen.click(page.find("button", "Cancelar").unwrap());
    let (status, printed) = chooser_ended(&mut koema_comp, &mut painel, &runtime_dir);
    assert_eq!((status.code(), printed.as_str()), (Some(1), ""));
}

/// With one monitor it still asks: the window is the consent, and the Compartilhar button
/// chooses it; and with no monitor to offer it shares nothing.
#[test]
fn the_screen_chooser_asks_even_for_one_monitor_and_offers_nothing_for_none() {
    let (mut koema_comp, mut painel, runtime_dir, seen) =
        chooser("escolher-tela-um", "Monitor: eDP-1 BOE 0x0BCA (eDP-1)\n");
    let page = koema_comp.until(&mut painel, &seen, "the window", |page| {
        page.find("button", "Compartilhar").is_some()
    });
    assert!(painel.ended.is_none(), "it waits for the user");
    seen.click(page.find("button", "Compartilhar").unwrap());
    let (status, printed) = chooser_ended(&mut koema_comp, &mut painel, &runtime_dir);
    assert!(status.success());
    assert_eq!(printed, "Monitor: eDP-1 BOE 0x0BCA (eDP-1)\n");

    // a list with no monitor: no window, and the failure
    let runtime_dir = runtime_dir_with_list("escolher-tela-nenhum", "lixo\nMonitor: \nWindow: \n");
    let out = Command::new(env!("CARGO_BIN_EXE_koema-painel"))
        .arg("--escolher-tela")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DISPLAY")
        .env("XDG_RUNTIME_DIR", &runtime_dir)
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path={}", runtime_dir.join("no-bus").display()),
        )
        .stdin(Stdio::from(
            std::fs::File::open(runtime_dir.join("lista")).unwrap(),
        ))
        .output()
        .unwrap();
    assert_eq!((out.status.code(), out.stdout.as_slice()), (Some(1), &b""[..]));
}

/// Monitors and windows are in one list under their headings, the arrow keys go from one to the
/// other, the pace is 30 until the user says 60, and Koema Comp is told the pace before the
/// portal hears the line.
#[test]
fn the_screen_chooser_lists_windows_under_the_monitors_and_tells_the_pace() {
    let channel_dir = runtime_dir("escolher-tela-canal");
    let channel = channel_dir.join("comp.sock");
    let listener = std::os::unix::net::UnixListener::bind(&channel).unwrap();
    let told = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let thread = {
        let told = told.clone();
        thread::spawn(move || {
            use std::io::{BufRead, Write};
            // the chooser asks which windows there are, then tells the pace, each on its own
            // connection, and is answered as Koema Comp answers the Painel
            for _ in 0..2 {
                let Ok((stream, _)) = listener.accept() else { return };
                let mut line = String::new();
                std::io::BufReader::new(&stream).read_line(&mut line).unwrap();
                let answer: &[u8] = if line.contains("\"query\"") {
                    b"{\"version\":1,\"ok\":[{\"title\":\"Terminal\",\"app_id\":\"foot\"}]}\n"
                } else {
                    b"{\"version\":1,\"ok\":null}\n"
                };
                told.lock().unwrap().push(line);
                (&stream).write_all(answer).unwrap();
            }
        })
    };
    let list = "Monitor: DP-1 Dell Inc. U2720Q (DP-1)\nWindow: Terminal (foot)\nWindow: Notas de hoje (editor)\n";
    let (mut koema_comp, mut painel, runtime_dir, seen) = chooser_with_channel("escolher-tela-janelas", list, Some(&channel));
    let page = koema_comp.until(&mut painel, &seen, "the headings and the rows", |page| {
        page.says("Janelas") && page.says("Monitores") && page.find("button", "Compartilhar").is_some()
    });
    assert!(page.says("DP-1: Dell Inc. U2720Q (DP-1)"), "{}", page.dump());
    assert!(page.says("Terminal") && page.says("foot"), "{}", page.dump());
    assert!(page.says("Notas de hoje") && page.says("editor"));
    assert!(page.says("Quadros por segundo"));
    // the app id Koema Comp keeps out of the list of windows it offers the portal
    let opened = koema_comp.state.space.elements().next().unwrap().class();
    assert_eq!(opened, "org.koema.EscolherTela");

    // the monitor is the first; two arrows reach the second window; Tab goes to the pace
    // the window is deaf to Enter while nobody can have read it
    koema_comp.wait(&mut painel, second_enter::READ);
    koema_comp.type_key(&mut painel, DOWN);
    koema_comp.type_key(&mut painel, DOWN);
    koema_comp.type_key(&mut painel, ENTER);
    let (status, printed) = chooser_ended(&mut koema_comp, &mut painel, &runtime_dir);
    assert!(status.success(), "{status:?}");
    assert_eq!(printed, "Window: Notas de hoje (editor)\n");
    thread.join().unwrap();
    // 30 until the user says 60
    assert_eq!(
        told.lock().unwrap().as_slice(),
        ["{\"query\":\"windows\"}\n", "{\"command\":\"screen-share-rate\",\"fps\":30}\n"]
    );
}

/// With 60 chosen, Koema Comp is told 60.
#[test]
fn the_screen_chooser_tells_sixty_when_the_user_chose_it() {
    let channel_dir = runtime_dir("escolher-tela-sessenta");
    let channel = channel_dir.join("comp.sock");
    let listener = std::os::unix::net::UnixListener::bind(&channel).unwrap();
    let told = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let thread = {
        let told = told.clone();
        thread::spawn(move || {
            use std::io::{BufRead, Write};
            // the chooser asks which windows there are, then tells the pace, each on its own
            // connection, and is answered as Koema Comp answers the Painel
            for _ in 0..2 {
                let Ok((stream, _)) = listener.accept() else { return };
                let mut line = String::new();
                std::io::BufReader::new(&stream).read_line(&mut line).unwrap();
                let answer: &[u8] = if line.contains("\"query\"") {
                    b"{\"version\":1,\"ok\":[{\"title\":\"Terminal\",\"app_id\":\"foot\"}]}\n"
                } else {
                    b"{\"version\":1,\"ok\":null}\n"
                };
                told.lock().unwrap().push(line);
                (&stream).write_all(answer).unwrap();
            }
        })
    };
    let list = "Monitor: DP-1 Dell Inc. U2720Q (DP-1)\nWindow: Terminal (foot)\nWindow: Notas de hoje (editor)\n";
    let (mut koema_comp, mut painel, runtime_dir, seen) = chooser_with_channel("escolher-tela-sessenta-janela", list, Some(&channel));
    let page = koema_comp.until(&mut painel, &seen, "the pace", |page| page.find("toggle button", "60").is_some());
    seen.click(page.find("toggle button", "60").unwrap());
    // the window is deaf to Enter while nobody can have read it
    koema_comp.wait(&mut painel, second_enter::READ);
    koema_comp.type_key(&mut painel, ENTER);
    let (status, printed) = chooser_ended(&mut koema_comp, &mut painel, &runtime_dir);
    assert!(status.success(), "{status:?}");
    assert_eq!(printed, "Monitor: DP-1 Dell Inc. U2720Q (DP-1)\n");
    thread.join().unwrap();
    // what the user chose
    assert_eq!(
        told.lock().unwrap().as_slice(),
        ["{\"query\":\"windows\"}\n", "{\"command\":\"screen-share-rate\",\"fps\":60}\n"]
    );
}

fn runtime_dir_with_list(name: &str, list: &str) -> PathBuf {
    let dir = runtime_dir(name);
    std::fs::write(dir.join("lista"), list).unwrap();
    dir
}

impl KoemaComp {
    /// The Impressoras page, chosen by the search, once it has said something of CUPS.
    fn impressoras(&mut self, painel: &mut Painel, seen: &Seen, ready: &str) -> seen::Screen {
        self.go(painel, seen, "impressoras");
        self.until(painel, seen, "the Impressoras page", |page| page.says(ready))
    }
}

/// Without CUPS (nothing on the socket) the page says so, not an empty list, and the
/// search finds the page.
#[test]
fn the_impressoras_page_says_when_cups_is_not_running() {
    let (mut koema_comp, mut painel, _, seen) = open_seen("impressoras-sem-cups", |_| {});
    let page = koema_comp.impressoras(
        &mut painel,
        &seen,
        "O serviço de impressão (CUPS) não está rodando.",
    );
    assert!(page.says("Sistema"), "{}", page.dump());
    assert!(!page.says("Nenhuma impressora encontrada"), "{}", page.dump());
    assert_eq!(painel.ended, None);
}

/// With no queue at all CUPS answers "not found"; that is an empty list, said in Portuguese, not a
/// refusal in English.
#[test]
fn the_impressoras_page_with_no_printer_invites_to_add_one() {
    let (mut koema_comp, mut painel, _, seen) = open_seen("impressoras-vazia", |runtime_dir| {
        let world = private_cups::start(&runtime_dir.join("cups.sock"));
        world.lock().unwrap().printers.clear();
    });
    let page = koema_comp.impressoras(
        &mut painel,
        &seen,
        "Nenhuma impressora encontrada. Adicione uma pelo endereço.",
    );
    assert!(!page.says("recusou"), "{}", page.dump());
    assert!(!page.says("No destinations"), "{}", page.dump());
}

/// The page lists the printers with their state in words and the default, the queue
/// with Cancelar, and each action asks CUPS: default (a user's own `lpoptions`), cancel, test page,
/// remove (only a queue that is not temporary), add by address; another program's job is followed.
#[test]
fn the_impressoras_page_lists_cancels_adds_and_removes() {
    let mut fake = None;
    let (mut koema_comp, mut painel, config, seen) = open_seen("impressoras-fila", |runtime_dir| {
        fake = Some(private_cups::start(&runtime_dir.join("cups.sock")));
    });
    let world = fake.unwrap();
    let home = config.parent().unwrap().parent().unwrap().join("home");
    let page = koema_comp.impressoras(&mut painel, &seen, "Info Sala");
    for text in [
        "Info Fundos (padrão)",
        "Pronta",
        "Pouca tinta ou toner",
        "Sem papel",
        // a job: its name, and under it its state and whose it is
        "relatorio.pdf",
        "Imprimindo (ana)",
    ] {
        assert!(page.says(text), "{text}\n{}", page.dump());
    }
    // a queue CUPS made by itself is not removed by hand
    assert!(button_for(&seen, &page, "Remover: Fundos").is_none());
    assert!(
        button_for(&seen, &page, "Remover: Sala").is_some(),
        "{}",
        page.dump()
    );
    assert!(
        !button_for(&seen, &page, "Tornar padrão: Fundos")
            .unwrap()
            .sensitive
    );

    // the default is the user's own: a line of ~/.cups/lpoptions
    seen.click(&button_for(&seen, &page, "Tornar padrão: Sala").unwrap());
    koema_comp.until(&mut painel, &seen, "the default changed", |page| {
        page.says("Info Sala (padrão)")
    });
    assert_eq!(
        std::fs::read_to_string(home.join(".cups/lpoptions")).unwrap(),
        "Default Sala\n"
    );

    // cancel a job
    let page = koema_comp.until(&mut painel, &seen, "the queue", |page| {
        button_for(&seen, page, "Cancelar: foto.png (6)").is_some()
    });
    seen.click(&button_for(&seen, &page, "Cancelar: foto.png (6)").unwrap());
    koema_comp.until(&mut painel, &seen, "the job gone", |page| {
        page.says("Trabalho cancelado.") && !page.says("foto.png")
    });

    // another program's job appears by itself
    world
        .lock()
        .unwrap()
        .jobs
        .push((9, "Velha".into(), "outro.pdf".into(), 3));
    koema_comp.until(&mut painel, &seen, "the other program's job", |page| {
        page.says("outro.pdf") && page.says("Na fila (ana)")
    });

    // the test page
    let page = koema_comp.until(&mut painel, &seen, "the buttons", |page| {
        button_for(&seen, page, "Página de teste: Velha").is_some()
    });
    seen.click(&button_for(&seen, &page, "Página de teste: Velha").unwrap());
    koema_comp.until(&mut painel, &seen, "the test page sent", |page| {
        page.says("Página de teste enviada, trabalho 102")
    });

    // add by the address, then remove the one added
    koema_comp.fill(
        &mut painel,
        &seen,
        "text box",
        "Endereço da impressora",
        "192.168.0.20",
    );
    let page = koema_comp.until(&mut painel, &seen, "the button", |page| {
        page.find("button", "Adicionar").is_some()
    });
    seen.click(page.find("button", "Adicionar").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the printer added", |page| {
        page.says("Impressora adicionada: 192_168_0_20")
            && button_for(&seen, page, "Remover: 192_168_0_20").is_some()
    });
    seen.click(&button_for(&seen, &page, "Remover: 192_168_0_20").unwrap());
    koema_comp.until(&mut painel, &seen, "the printer removed", |page| {
        page.says("Impressora removida: 192_168_0_20")
            && button_for(&seen, page, "Remover: 192_168_0_20").is_none()
    });

    // CUPS refuses the administration: said in words
    world.lock().unwrap().admin_needs_auth = true;
    let page = koema_comp.until(&mut painel, &seen, "the button", |page| {
        button_for(&seen, page, "Remover: Sala").is_some()
    });
    seen.click(&button_for(&seen, &page, "Remover: Sala").unwrap());
    koema_comp.until(&mut painel, &seen, "the refusal", |page| {
        page.says("O CUPS pede permissão de administrador para isto.")
            && button_for(&seen, page, "Remover: Sala").is_some()
    });

    // a refused add keeps what was typed (cleared only when it worked)
    koema_comp.fill(
        &mut painel,
        &seen,
        "text box",
        "Endereço da impressora",
        "10.9.9.9",
    );
    let page = koema_comp.until(&mut painel, &seen, "the button", |page| {
        page.find("button", "Adicionar").is_some()
    });
    seen.click(page.find("button", "Adicionar").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the refused add", |page| {
        page.says("O CUPS pede permissão de administrador para isto.")
    });
    let entry = page.find("text box", "Endereço da impressora").unwrap();
    assert_eq!(seen.text(entry), "10.9.9.9", "{}", page.dump());
    assert_eq!(painel.ended, None);
}

/// CUPS with no default printer (`lpstat -d`: no system default destination) has none marked
/// "(padrão)": the first of the list is not the default for being first, and each can be made it.
#[test]
fn the_impressoras_page_marks_no_printer_when_cups_has_no_default() {
    let mut fake = None;
    let (mut koema_comp, mut painel, _, seen) = open_seen("impressoras-sem-padrao", |runtime_dir| {
        let cups = private_cups::start(&runtime_dir.join("cups.sock"));
        cups.lock().unwrap().default = None;
        fake = Some(cups);
    });
    let _cups = fake.unwrap();
    let page = koema_comp.impressoras(&mut painel, &seen, "Info Sala");
    assert!(
        page.names("label")
            .iter()
            .all(|label| !label.contains("(padrão)")),
        "{}",
        page.dump()
    );
    for name in ["Sala", "Fundos", "Velha"] {
        assert!(
            button_for(&seen, &page, &format!("Tornar padrão: {name}"))
                .is_some_and(|button| button.sensitive),
            "{name}: {}",
            page.dump()
        );
    }
    assert_eq!(painel.ended, None);
}

/// When CUPS refuses the administration (a user outside `wheel`) the page asks
/// `cups-pk-helper` on the system bus, which asks the password; polkit's no is said in words; a queue
/// `cups-browsed` keeps has no Remover.
#[test]
fn the_impressoras_page_asks_the_helper_when_cups_refuses() {
    let mut fake = None;
    let (mut koema_comp, mut painel, _, seen) = open_seen("impressoras-ajudante", |runtime_dir| {
        let cups = private_cups::start(&runtime_dir.join("cups.sock"));
        {
            let mut world = cups.lock().unwrap();
            world.admin_needs_auth = true;
            world.browsed = vec!["Fundos".into()];
        }
        let bus = seen::private_bus::Bus::system(runtime_dir);
        let helper = private_cupshelper::Helper::start(&bus.address);
        fake = Some((helper, cups, bus));
    });
    let (helper, _cups, _bus) = fake.unwrap();
    let page = koema_comp.impressoras(&mut painel, &seen, "Info Sala");
    assert!(
        button_for(&seen, &page, "Remover: Fundos").is_none(),
        "{}",
        page.dump()
    );
    // the remove: CUPS says no on its socket, the helper does it
    seen.click(&button_for(&seen, &page, "Remover: Sala").unwrap());
    koema_comp.until(&mut painel, &seen, "the removal", |page| {
        page.says("Impressora removida: Sala")
    });
    assert_eq!(helper.script.lock().unwrap().calls, ["PrinterDelete('Sala',)"]);
    assert_eq!(helper.script.lock().unwrap().interactive, [true]);
    // the add: the three calls, and the box is cleared
    koema_comp.fill(
        &mut painel,
        &seen,
        "text box",
        "Endereço da impressora",
        "192.168.0.20",
    );
    let page = koema_comp.until(&mut painel, &seen, "the button", |page| {
        page.find("button", "Adicionar").is_some()
    });
    seen.click(page.find("button", "Adicionar").unwrap());
    koema_comp.until(&mut painel, &seen, "the printer added", |page| {
        page.says("Impressora adicionada: 192_168_0_20")
    });
    assert_eq!(helper.script.lock().unwrap().calls.len(), 4);
    // polkit says no (the password refused, or no administrator at the prompt)
    helper.script.lock().unwrap().refused = Some("org.freedesktop.PolicyKit1.Error.NotAuthorized");
    let page = koema_comp.until(&mut painel, &seen, "the button", |page| {
        button_for(&seen, page, "Remover: Velha").is_some()
    });
    seen.click(&button_for(&seen, &page, "Remover: Velha").unwrap());
    koema_comp.until(&mut painel, &seen, "the refusal", |page| {
        page.says("O CUPS pede permissão de administrador para isto.")
    });
    assert_eq!(painel.ended, None);
}

/// The button `what` ("Remover: Sala"): its text is the first words, the rest is its description (a
/// button of a row has the same text as the others).
fn button_for(seen: &Seen, page: &seen::Screen, what: &str) -> Option<seen::Node> {
    let text = what.split(": ").next().unwrap();
    (page.all("button").into_iter())
        .find(|node| node.name == text && seen.description(node) == what)
        .cloned()
}

/// A fake `systemd-localed` on the Painel's system bus, all gone with the test.
struct FakeLocale {
    locale: private_locale1::Locale1,
    /// The session's logind, which the page ends the session through.
    logind: private_logind::Logind,
    // last: the bus outlives the service on it
    _bus: seen::private_bus::Bus,
}

/// The languages the Idioma page offers, in the order of its list.
const LANGUAGE_NAMES: [&str; 3] = ["Português (Brasil)", "English", "Español"];

/// The language the Idioma page's list shows: the list is named for what it has chosen.
fn language_of(page: &seen::Screen) -> Option<String> {
    page.all("combo box").first().map(|list| list.name.clone())
}

fn open_locale(name: &str, lang: &str) -> (KoemaComp, Painel, Seen, FakeLocale) {
    open_locale_with(name, &[format!("LANG={lang}")], "Koema")
}

/// [`open_locale`] with the service's `Locale` lines, and the `XDG_CURRENT_DESKTOP` of the Painel.
fn open_locale_with(name: &str, locale: &[String], desktop: &str) -> (KoemaComp, Painel, Seen, FakeLocale) {
    let mut fake = None;
    let (koema_comp, painel, _, seen) = open_seen(name, |runtime_dir| {
        std::fs::write(runtime_dir.join("desktop"), desktop).unwrap();
        let bus = seen::private_bus::Bus::system(runtime_dir);
        fake = Some(FakeLocale {
            locale: private_locale1::Locale1::start_with(&bus.address, locale.to_vec()),
            logind: private_logind::Logind::start(&bus.address),
            _bus: bus,
        });
    });
    (koema_comp, painel, seen, fake.unwrap())
}

/// The Idioma page marks the language `systemd-localed` has, found by the search, and a
/// click on the other language asks `SetLocale` with only the `LANG`, allowing the password
/// prompt, then says it takes effect at the next session and offers to end this one; a refusal is
/// said and the page keeps what the service has.
#[test]
fn the_idioma_page_shows_the_language_and_changes_it() {
    let (mut koema_comp, mut painel, seen, fake) = open_locale("idioma", "pt_BR.UTF-8");
    koema_comp.go(&mut painel, &seen, "idioma");
    let page = koema_comp.until(&mut painel, &seen, "the Idioma page", |page| {
        language_of(page).as_deref() == Some("Português (Brasil)")
    });
    assert!(!page.says("Encerrar a sessão agora"), "nothing changed yet");
    // the language is the line "Idioma", in its section, and what it is for
    assert_eq!(
        page.page_lines()
            .into_iter()
            .map(|(_, section, name)| (section, name))
            .collect::<Vec<_>>(),
        [("Idioma do sistema".to_owned(), "Idioma".to_owned())]
    );
    assert!(page.says("O idioma do login, da Barra de Tarefas e dos programas."));

    koema_comp.choose(&mut painel, &seen, 0, &LANGUAGE_NAMES, "English");
    let page = koema_comp.until(&mut painel, &seen, "the change", |page| {
        page.says("Encerrar a sessão agora")
    });
    assert_eq!(fake.locale.lang(), "en_US.UTF-8");
    let script = fake.locale.script.lock().unwrap();
    assert_eq!(script.changes, [["LANG=en_US.UTF-8"]]);
    assert_eq!(script.interactive, [true]);
    drop(script);
    assert!(page.says(
        "A mudança vale a partir da próxima sessão: o login, a Barra de Tarefas e os programas abrem no novo idioma depois de sair e entrar de novo."
    ), "{}", page.dump());
    assert_eq!(language_of(&page).as_deref(), Some("English"));

    // ending the session asks first: nothing reaches logind before Confirmar, and Cancelar sends none
    assert!(!page.says("Sair agora?"));
    seen.click(page.find("button", "Encerrar a sessão agora").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the question", |page| {
        page.says("Sair agora?")
    });
    assert!(fake.logind.acted().is_empty(), "{}", page.dump());
    seen.click(page.find("button", "Cancelar").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the question gone", |page| {
        !page.says("Sair agora?") && page.find("button", "Encerrar a sessão agora").is_some()
    });
    assert!(fake.logind.acted().is_empty(), "{}", page.dump());
    // a refusal of logind is said
    fake.logind.script.lock().unwrap().refused = Some("no such session");
    seen.click(page.find("button", "Encerrar a sessão agora").unwrap());
    koema_comp.until(&mut painel, &seen, "the question", |page| {
        page.says("Sair agora?")
    });
    let page = koema_comp.until(&mut painel, &seen, "the question", |page| {
        page.find("button", "Confirmar").is_some()
    });
    seen.click(page.find("button", "Confirmar").unwrap());
    koema_comp.until(&mut painel, &seen, "the refusal of logind", |page| {
        page.says("Não foi possível encerrar a sessão. no such session")
    });
    assert_eq!(fake.logind.acted(), [("Terminate".to_owned(), false)]);
    // and Confirmar ends it, once more
    fake.logind.script.lock().unwrap().refused = None;
    let page = koema_comp.until(&mut painel, &seen, "the button back", |page| {
        page.find("button", "Encerrar a sessão agora").is_some()
    });
    seen.click(page.find("button", "Encerrar a sessão agora").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the question", |page| {
        page.find("button", "Confirmar").is_some()
    });
    seen.click(page.find("button", "Confirmar").unwrap());
    koema_comp.until(&mut painel, &seen, "the session ended", |_| {
        fake.logind.acted().len() == 2
    });

    fake.locale.script.lock().unwrap().refused = Some("org.freedesktop.DBus.Error.AccessDenied");
    assert!(koema_comp.pick(&mut painel, &seen, 0, &LANGUAGE_NAMES, "Português (Brasil)"));
    let page = koema_comp.until(&mut painel, &seen, "the refusal", |page| {
        page.says("Não foi possível mudar o idioma: o sistema não autorizou.")
    });
    // the list keeps what the service has
    assert_eq!(language_of(&page).as_deref(), Some("English"), "{}", page.dump());
    assert_eq!(painel.ended, None);
}

/// Outside the Koema's session (the window mode, the developer's own) the page has
/// no button that ends the session; and an `LC_MESSAGES` the service keeps, which beats `LANG`, is
/// what the page shows and what a change overrides, while a clean file gets the `LANG` alone.
#[test]
fn the_idioma_page_follows_lc_messages_and_does_not_end_a_session_outside_koema() {
    let locale = ["LANG=en_US.UTF-8", "LC_MESSAGES=pt_BR.UTF-8", "LANGUAGE=pt_BR:pt"].map(String::from);
    let (mut koema_comp, mut painel, seen, fake) = open_locale_with("idioma-lc-messages", &locale, "KDE");
    koema_comp.go(&mut painel, &seen, "idioma");
    // the messages are in Portuguese, whatever the LANG says
    koema_comp.until(&mut painel, &seen, "the Idioma page", |page| {
        language_of(page).as_deref() == Some("Português (Brasil)")
    });
    koema_comp.choose(&mut painel, &seen, 0, &LANGUAGE_NAMES, "English");
    let page = koema_comp.until(&mut painel, &seen, "the change", |page| {
        page.says(
            "A mudança vale a partir da próxima sessão: o login, a Barra de Tarefas e os programas abrem no novo idioma depois de sair e entrar de novo.",
        )
    });
    assert_eq!(
        fake.locale.script.lock().unwrap().changes,
        [[
            "LANG=en_US.UTF-8",
            "LC_MESSAGES=en_US.UTF-8",
            "LANGUAGE=en_US.UTF-8"
        ]]
    );
    assert_eq!(language_of(&page).as_deref(), Some("English"), "{}", page.dump());
    assert!(!page.says("Encerrar a sessão agora"), "{}", page.dump());
    assert!(fake.logind.acted().is_empty());
}

/// A service with no `LANG` at all says so in words, not with an empty text.
#[test]
fn the_idioma_page_says_so_when_the_system_has_no_language() {
    let (mut koema_comp, mut painel, seen, _fake) = open_locale_with("idioma-no-lang", &[], "Koema");
    koema_comp.go(&mut painel, &seen, "idioma");
    // the list says it as its first item, which is what it shows as chosen
    koema_comp.until(&mut painel, &seen, "the words", |page| {
        language_of(page).as_deref() == Some("O sistema não tem idioma definido: usa o padrão (C).")
    });
}

/// The folder with the English catalogues of every program, built by `scripts/po.sh mo` from
/// `po/en.po` (the way the packages build them), for the Painel to be started with.
fn english_locale() -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("locale");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/po.sh");
    let built = Command::new(script)
        .arg("mo")
        .arg(&dir)
        .output()
        .expect("scripts/po.sh runs (GNU gettext)");
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    dir
}

/// The Painel started in `en_US.UTF-8` with the English catalogue shows its pages in
/// English, none of the Portuguese, and its search finds a page by the English name. It needs the
/// `en_US.UTF-8` locale (glibc ignores `LANGUAGE` in `C.UTF-8`): the Arch container generates it
/// (scripts/arch.Dockerfile).
#[test]
fn the_painel_in_english_names_its_pages_and_finds_them_by_the_english_name() {
    assert!(
        String::from_utf8_lossy(&Command::new("locale").arg("-a").output().unwrap().stdout)
            .contains("en_US.utf8"),
        "this machine has no en_US.UTF-8 locale: generate it (locale-gen), as scripts/arch.Dockerfile does"
    );
    let locale = english_locale();
    let (mut koema_comp, mut painel, _, seen) = open_seen("english", |runtime_dir| {
        std::fs::write(runtime_dir.join("english-locale"), locale.display().to_string()).unwrap();
    });
    let page = koema_comp.until(&mut painel, &seen, "the pages in English", |page| {
        page.find("search box", "Search for an option").is_some()
            && page.find("list item", "Taskbar").is_some()
    });
    for portuguese in ["Barra de Tarefas", "Sistema", "Buscar uma opção"] {
        assert!(
            !page.says(portuguese),
            "{portuguese:?} is still shown:\n{}",
            page.dump()
        );
    }
    koema_comp.chord(&mut painel, &[CTRL, F]);
    koema_comp.focus_on(&mut painel, &seen, "Search for an option");
    koema_comp.type_text(&mut painel, "language");
    koema_comp.type_key(&mut painel, ENTER);
    let page = koema_comp.until(&mut painel, &seen, "the Language page", |page| {
        page.says("System language")
    });
    assert!(
        page.says("Language") && page.says("System language"),
        "{}",
        page.dump()
    );

    // the lines are found by their English names, each with its page and its section in English
    koema_comp.type_key(&mut painel, ESC);
    koema_comp.chord(&mut painel, &[CTRL, F]);
    koema_comp.type_text(&mut painel, "workspace switcher");
    let page = koema_comp.until(&mut painel, &seen, "a line by its English name", |page| {
        results_under(page, "Search results")
            .is_some_and(|shown| shown.contains(&("Workspace switcher".into(), "Taskbar › The bar".into())))
    });
    for portuguese in ["Alternador de Áreas de Trabalho", "Barra de Tarefas", "A barra"] {
        assert!(!page.says(portuguese), "{portuguese:?}:\n{}", page.dump());
    }
    // an option inside the gear of a Widget, which the bar does not have: the Widget's row is
    // shown, with the keyboard on its switch
    koema_comp.type_key(&mut painel, ESC);
    koema_comp.chord(&mut painel, &[CTRL, F]);
    koema_comp.type_text(&mut painel, "title length");
    koema_comp.until(
        &mut painel,
        &seen,
        "an option of a gear by its English name",
        |page| {
            results_under(page, "Search results").is_some_and(|shown| {
                shown == [("Title length".into(), "Island › Active window title".into())]
            })
        },
    );
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "the row of the Widget", |page| {
        (page.find("switch", "Active window title")).is_some_and(|switch| switch.focused)
    });
}

/// The Painel started in a Spanish locale with the Spanish catalogue shows its pages in
/// Spanish, none of the Portuguese or English, and its search finds the Apariencia page by a word
/// only Spanish has. glibc ignores `LANGUAGE` in `C.UTF-8`, so it needs a Spanish UTF-8 locale
/// generated on the machine (the Arch container has `es_MX.UTF-8`, scripts/arch.Dockerfile); on a
/// machine without one the test says so and skips, but in the container (`KOEMA_ARCH_CONTAINER`,
/// set by scripts/check-arch.sh) it fails.
#[test]
fn the_painel_in_spanish_names_its_pages_and_finds_them() {
    let all =
        String::from_utf8_lossy(&Command::new("locale").arg("-a").output().unwrap().stdout).into_owned();
    let Some(lc_all) = ["es_MX.utf8", "es_ES.utf8", "es_AR.utf8"]
        .into_iter()
        .find(|name| all.lines().any(|line| line == *name))
    else {
        // check-arch.sh sets this: a missing locale there is a broken image, not a machine to skip
        assert!(
            std::env::var_os("KOEMA_ARCH_CONTAINER").is_none(),
            "the Arch container has no Spanish UTF-8 locale (scripts/arch.Dockerfile)"
        );
        eprintln!(
            "SKIPPED: this machine has no Spanish UTF-8 locale (locale -a); generate es_MX.UTF-8 (locale-gen) to run it"
        );
        return;
    };
    let locale = english_locale();
    let (mut koema_comp, mut painel, _, seen) = open_seen("spanish", |runtime_dir| {
        std::fs::write(runtime_dir.join("english-locale"), locale.display().to_string()).unwrap();
        std::fs::write(runtime_dir.join("locale-lc-all"), lc_all).unwrap();
    });
    let page = koema_comp.until(&mut painel, &seen, "the pages in Spanish", |page| {
        page.find("search box", "Buscar una opción").is_some()
            && page.find("list item", "Barra de tareas").is_some()
    });
    for other in [
        "Barra de Tarefas",
        "Buscar uma opção",
        "Taskbar",
        "Search for an option",
    ] {
        assert!(!page.says(other), "{other:?} is still shown:\n{}", page.dump());
    }
    koema_comp.chord(&mut painel, &[CTRL, F]);
    koema_comp.focus_on(&mut painel, &seen, "Buscar una opción");
    // a word only Spanish has: "idioma" and "Sistema" are the same in Portuguese
    koema_comp.type_text(&mut painel, "apariencia");
    koema_comp.type_key(&mut painel, ENTER);
    let page = koema_comp.until(&mut painel, &seen, "the Apariencia page", |page| {
        page.says("Imagen del fondo de pantalla")
    });
    assert!(page.says("Apariencia"), "{}", page.dump());
    for portuguese in ["Aparência", "Imagem do papel de parede"] {
        assert!(
            !page.says(portuguese),
            "{portuguese:?} is still shown:\n{}",
            page.dump()
        );
    }
}

/// The Painel in Spanish, by `LANGUAGE=es` under the English locale: the test above needs a
/// Spanish locale of the machine and skips without one. Its search finds a line by the Spanish
/// name, with the page and the section in Spanish, and an option of a gear too.
#[test]
fn the_search_finds_lines_by_their_spanish_names() {
    let locale = english_locale();
    let (mut koema_comp, mut painel, _, seen) = open_seen("spanish-search", |runtime_dir| {
        std::fs::write(runtime_dir.join("english-locale"), locale.display().to_string()).unwrap();
        std::fs::write(runtime_dir.join("locale-language"), "es").unwrap();
    });
    let heading = "Resultados de la búsqueda";
    let page = koema_comp.until(&mut painel, &seen, "the pages in Spanish", |page| {
        page.find("search box", "Buscar una opción").is_some()
            && page.find("list item", "Barra de tareas").is_some()
    });
    for other in ["Barra de Tarefas", "Taskbar", "Buscar uma opção"] {
        assert!(!page.says(other), "{other:?} is still shown:\n{}", page.dump());
    }
    // a line by its Spanish name, with its page and its section in Spanish
    koema_comp.chord(&mut painel, &[CTRL, F]);
    koema_comp.type_text(&mut painel, "selector de espacios");
    let page = koema_comp.until(&mut painel, &seen, "a line by its Spanish name", |page| {
        results_under(page, heading).is_some_and(|shown| {
            shown.contains(&(
                "Selector de espacios de trabajo".into(),
                "Barra de tareas › La barra".into(),
            ))
        })
    });
    for other in [
        "Alternador de Áreas de Trabalho",
        "Workspace switcher",
        "A barra",
        "The bar",
    ] {
        assert!(!page.says(other), "{other:?}:\n{}", page.dump());
    }
    // an option inside the gear of a Widget
    koema_comp.type_key(&mut painel, ESC);
    koema_comp.chord(&mut painel, &[CTRL, F]);
    koema_comp.type_text(&mut painel, "longitud del titulo");
    koema_comp.until(
        &mut painel,
        &seen,
        "an option of a gear by its Spanish name",
        |page| {
            results_under(page, heading).is_some_and(|shown| {
                shown
                    == [(
                        "Longitud del título".into(),
                        "Isla › Título de la ventana activa".into(),
                    )]
            })
        },
    );
}

/// The Idioma page offers three languages; Español writes `es_MX.UTF-8` from another
/// language, and on a system already in an `es_*` (es_AR) it is the current one and choosing it
/// changes nothing.
#[test]
fn the_idioma_page_offers_spanish_and_keeps_any_spanish_the_system_has() {
    let (mut koema_comp, mut painel, seen, fake) = open_locale("idioma-es", "pt_BR.UTF-8");
    koema_comp.go(&mut painel, &seen, "idioma");
    koema_comp.until(&mut painel, &seen, "the Idioma page", |page| {
        language_of(page).as_deref() == Some("Português (Brasil)")
    });
    koema_comp.choose(&mut painel, &seen, 0, &LANGUAGE_NAMES, "Español");
    let page = koema_comp.until(&mut painel, &seen, "the change", |page| {
        page.says("Encerrar a sessão agora")
    });
    assert_eq!(fake.locale.script.lock().unwrap().changes, [["LANG=es_MX.UTF-8"]]);
    assert_eq!(language_of(&page).as_deref(), Some("Español"));
    drop((koema_comp, painel, seen, fake));

    let (mut koema_comp, mut painel, seen, fake) = open_locale("idioma-es-ar", "es_AR.UTF-8");
    koema_comp.go(&mut painel, &seen, "idioma");
    koema_comp.until(&mut painel, &seen, "the Idioma page", |page| {
        language_of(page).as_deref() == Some("Español")
    });
    // choosing the current one: nothing is asked, nothing is said
    assert!(!koema_comp.pick(&mut painel, &seen, 0, &LANGUAGE_NAMES, "Español"));
    std::thread::sleep(std::time::Duration::from_millis(500));
    let page = koema_comp.until(&mut painel, &seen, "the page still", |page| {
        language_of(page).is_some()
    });
    assert!(!page.says("Encerrar a sessão agora"));
    assert!(fake.locale.script.lock().unwrap().changes.is_empty());
    assert_eq!(fake.locale.lang(), "es_AR.UTF-8");
    drop((koema_comp, painel, seen, fake));

    // any pt_* is the Português option, as any es_* is Español
    let (mut koema_comp, mut painel, seen, fake) = open_locale("idioma-pt-pt", "pt_PT.UTF-8");
    koema_comp.go(&mut painel, &seen, "idioma");
    koema_comp.until(&mut painel, &seen, "the Idioma page", |page| {
        language_of(page).as_deref() == Some("Português (Brasil)")
    });
    assert!(!koema_comp.pick(&mut painel, &seen, 0, &LANGUAGE_NAMES, "Português (Brasil)"));
    std::thread::sleep(std::time::Duration::from_millis(500));
    koema_comp.until(&mut painel, &seen, "the page still", |page| {
        language_of(page).is_some()
    });
    assert!(fake.locale.script.lock().unwrap().changes.is_empty());
    assert_eq!(fake.locale.lang(), "pt_PT.UTF-8");
}

impl KoemaComp {
    /// The wheel over the page, `steps` notches at a time and many times: down (positive) to the end
    /// of the page, up (negative) to its top.
    fn scroll_the_page(&mut self, painel: &mut Painel, steps: i32) {
        use smithay::{
            backend::input::{Axis, AxisSource},
            input::pointer::AxisFrame,
        };
        // on the page, right of the sidebar, in a window of any width
        let at = self.on_screen((600, 500));
        let time = self.time();
        self.state.pointer_motion(at.into(), time);
        // `KOEMA_NOTCHES`: fewer, for a picture of a page between its top and its end
        let times: u32 = std::env::var("KOEMA_NOTCHES").ok().and_then(|n| n.parse().ok()).unwrap_or(60);
        for _ in 0..times {
            let time = self.time();
            let frame = (AxisFrame::new(time).source(AxisSource::Wheel))
                .value(Axis::Vertical, f64::from(steps) * 15.0)
                .v120(Axis::Vertical, steps * 120);
            self.state.pointer_axis(frame);
            self.wait(painel, Duration::from_millis(20));
        }
        self.wait(painel, Duration::from_millis(500));
    }
}

/// The 25 pages, by id, with what finds each one in the search.
const EVERY_PAGE: [(&str, &str); 25] = [
    ("taskbar", "barra de tarefas"),
    ("themes", "temas"),
    ("island", "ilha"),
    ("appearance", "aparencia"),
    ("effects", "efeitos de fundo"),
    ("animations", "animacoes"),
    ("windows", "janelas e areas"),
    ("tiling", "tiling"),
    ("shortcuts", "atalhos"),
    ("monitors", "monitores"),
    ("luz-noturna", "luz noturna"),
    ("keyboard", "teclado"),
    ("mouse", "mouse e touchpad"),
    ("som", "som"),
    ("impressoras", "impressoras"),
    ("network", "rede"),
    ("bluetooth", "bluetooth"),
    ("energia", "energia"),
    ("usuarios", "usuarios"),
    ("datahora", "data e hora"),
    ("idioma", "idioma"),
    ("acessibilidade", "acessibilidade"),
    ("atualizacoes", "atualizacoes"),
    ("aplicativos", "aplicativos padrao"),
    ("sobre", "sobre"),
];

/// Not compared: a picture of each of the 25 pages in the Painel's own window at the size it opens
/// with, in the dark and the light looks, with no file and none of the system's services: the
/// pages as a first start shows them. Then each again with the text at 1.5, and again in alto
/// contraste, and the window maximised on the monitor. Run with the folder for the PNGs in
/// `KOEMA_PICTURES`; the window's size is printed.
#[test]
#[ignore]
fn pictures_of_every_page() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koema_comp, mut painel, config, seen) = open_seen("fotos-todas", polish_pictures::sample_apps);
    let output = koema_comp.outputs[0].clone();
    let window = koema_comp.state.space.elements().next().unwrap().geometry();
    eprintln!("the window opens at {}x{}", window.size.w, window.size.h);
    // `end`: each page again, scrolled to its end, as `-fim`
    let mut every_page = |koema_comp: &mut KoemaComp, painel: &mut Painel, suffix: &str, end: bool| {
        for (id, search) in EVERY_PAGE {
            koema_comp.search(painel, &seen, search);
            koema_comp.wait(painel, Duration::from_secs(1));
            camera.take(&mut koema_comp.state, &output, &format!("painel-{id}-{suffix}"));
            if end {
                koema_comp.scroll_the_page(painel, 10);
                camera.take(&mut koema_comp.state, &output, &format!("painel-{id}-{suffix}-fim"));
            }
        }
    };
    for (scheme, look) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
        std::fs::write(config.join("shell.toml"), look).unwrap();
        koema_comp.wait(&mut painel, Duration::from_secs(2));
        every_page(&mut koema_comp, &mut painel, scheme, true);
    }
    // the text at its largest, and the high contrast, in the dark look
    for (suffix, look) in [
        ("texto-grande", "[accessibility]\ntext_scale = 1.5\n"),
        ("alto-contraste", "[accessibility]\nhigh_contrast = true\n"),
    ] {
        std::fs::write(config.join("appearance.toml"), look).unwrap();
        koema_comp.wait(&mut painel, Duration::from_secs(2));
        every_page(&mut koema_comp, &mut painel, suffix, suffix == "texto-grande");
    }
    // maximised on the 1920 px monitor: the column stays 720 wide, in the middle
    std::fs::write(config.join("appearance.toml"), "").unwrap();
    koema_comp.chord(&mut painel, &[ALT, UP]);
    koema_comp.wait(&mut painel, Duration::from_secs(2));
    for (id, search) in [
        ("tiling", "tiling"),
        ("som", "som"),
        ("taskbar", "barra de tarefas"),
    ] {
        koema_comp.search(&mut painel, &seen, search);
        koema_comp.wait(&mut painel, Duration::from_secs(1));
        camera.take(
            &mut koema_comp.state,
            &output,
            &format!("painel-{id}-escuro-maximizada"),
        );
    }
    koema_comp.narrow(&mut painel);
    for (id, search) in [
        ("tiling", "tiling"),
        ("som", "som"),
        ("taskbar", "barra de tarefas"),
    ] {
        koema_comp.search(&mut painel, &seen, search);
        koema_comp.wait(&mut painel, Duration::from_secs(1));
        camera.take(
            &mut koema_comp.state,
            &output,
            &format!("painel-{id}-escuro-estreita"),
        );
    }
}

/// The window opens, on this 1920x1080 monitor, 1280 px wide and 885 tall (nine tenths of what the
/// Barra de Tarefas and the Ilha would leave, up to the widest a page needs; the sidebar, 969 px
/// with the title bar, takes more than 97 hundredths of the 984 that are left, so it scrolls), in
/// the middle of the monitor; and the content of a page is one column, whose lines have their
/// controls ending in one place, and which stays 720 px wide on a window as wide as the monitor.
#[test]
fn the_window_opens_big_and_a_page_is_one_column_with_the_controls_ending_together() {
    let (mut koema_comp, mut painel, _config, seen) = open_seen("janela-e-coluna", |_| {});
    let window = koema_comp.state.space.elements().next().unwrap();
    let window = koema_comp.state.space.element_geometry(window).unwrap();
    eprintln!("the window opens at {window:?}");
    assert_eq!(window.size.w, 1280, "{window:?}");
    assert_eq!(window.size.h, 885, "{window:?}");
    assert_eq!(window.loc.x, 320, "{window:?}");
    assert!((2 * window.loc.y + window.size.h - 1080).abs() <= 1, "{window:?}");
    koema_comp.go(&mut painel, &seen, "cantos das janelas");
    let resets = [
        "Voltar ao padrão: Cantos das janelas",
        "Voltar ao padrão: Sombra das janelas",
        "Voltar ao padrão: Áreas de Trabalho ao começar",
    ];
    let page = koema_comp.until(&mut painel, &seen, "the three lines", |page| {
        resets.iter().all(|reset| page.find("button", reset).is_some())
    });
    // the reset button is beside its option's name on every line, shown or not, and not at the
    // end of the line, where the controls end together (`option_lines`)
    let names = [
        "Cantos das janelas",
        "Sombra das janelas",
        "Áreas de Trabalho ao começar",
    ];
    for (reset, name) in resets.iter().zip(names) {
        let (reset_x, reset_y, _, _) = seen.extents(page.find("button", reset).unwrap());
        let (name_x, name_y, name_width, _) = seen.extents(page.find("label", name).unwrap());
        assert!(
            reset_x >= name_x && reset_x < name_x + name_width + 40,
            "{reset}: {reset_x} {name_x}"
        );
        assert!((reset_y - name_y).abs() < 12, "{reset}: {reset_y} {name_y}");
    }
    // the title, the line under it and the sections' titles are there, over the cards
    assert!(page.says("Janelas e Áreas de Trabalho"));
    assert!(page.says("Os cantos e a sombra das janelas, e quantas Áreas de Trabalho cada monitor começa."));
    assert!(page.says("Áreas de Trabalho"));
    // the sidebar: five groups with their pages, each with its place in the list
    for group in ["Personalização", "Janelas", "Dispositivos", "Rede", "Sistema"] {
        assert!(page.says(group), "{group}");
    }
    assert_eq!(page.all("list item").len(), 25, "the 25 pages of the sidebar");

    // maximised on the 1920 px monitor, the column is no wider than 720 px
    koema_comp.chord(&mut painel, &[ALT, UP]);
    koema_comp.settle(&mut painel, "Alt+Up maximises", |k| {
        k.state
            .focused_window()
            .is_some_and(|window| window.is_maximized())
    });
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let page = koema_comp.until(&mut painel, &seen, "the page in the wide window", |page| {
        resets.iter().all(|reset| page.find("button", reset).is_some())
    });
    // a line is as wide as the card, which is no wider than the column, 720 px less its borders
    let width = seen
        .extents(page.holder("group", "Cantos das janelas").unwrap())
        .2;
    assert!(
        (700..=720).contains(&width),
        "a line {width} px wide, in a window as wide as the monitor"
    );
}

type Rectangle = smithay::utils::Rectangle<i32, smithay::utils::Logical>;

/// The real Painel on a monitor of `monitor` px, as it opens: the window's place and size, with
/// its sidebar and its page read.
fn open_on_a_monitor(name: &str, monitor: (i32, i32)) -> (KoemaComp, Painel, Rectangle) {
    let (koema_comp, painel, window, _seen) = open_on_a_monitor_seen(name, monitor);
    (koema_comp, painel, window)
}

/// [`open_on_a_monitor`], with what reads the Painel kept for the test.
fn open_on_a_monitor_seen(name: &str, monitor: (i32, i32)) -> (KoemaComp, Painel, Rectangle, Seen) {
    let runtime_dir = runtime_dir(name);
    let config = runtime_dir.join("config/koema");
    std::fs::create_dir_all(&config).unwrap();
    let log = runtime_dir.join("painel.log");
    let mut koema_comp = KoemaComp::new();
    let output = koema_comp.outputs[0].clone();
    koema_comp.state.resize_output(&output, monitor.into());
    koema_comp.state.window_mode = true;
    let seen = Seen::start(name);
    let mut painel = painel(&mut koema_comp, &runtime_dir, &config, &log, true, Some(&seen));
    koema_comp.run_until(&mut painel, &log, "the Painel's window with the keyboard", |k| {
        k.a_window_has_the_keyboard()
    });
    koema_comp.wait(&mut painel, Duration::from_secs(2));
    let window = koema_comp.state.space.elements().next().unwrap();
    let window = koema_comp.state.space.element_geometry(window).unwrap();
    // the page and the sidebar are all there, the page of the first window
    let page = koema_comp.read(&mut painel, &seen);
    assert!(page.says("Barra de Tarefas"), "{}", page.dump());
    (koema_comp, painel, window, seen)
}

/// On a small monitor the window opens at nine tenths of what the Barra de Tarefas and the Ilha
/// would leave of it, in the middle of it, and its sidebar scrolls instead of growing past it.
/// Run with the folder for a picture of it in `KOEMA_PICTURES`.
#[test]
fn the_window_fits_a_small_monitor() {
    let (mut koema_comp, _painel, window) = open_on_a_monitor("monitor-pequeno", (1366, 768));
    assert_eq!(
        window.size,
        (1171, 604).into(),
        "nine tenths of what the bars leave"
    );
    assert_eq!(window.loc, (98, 82).into(), "in the middle of the monitor");
    if let Some(mut camera) = camera::Camera::new() {
        let output = koema_comp.outputs[0].clone();
        camera.take(&mut koema_comp.state, &output, "painel-monitor-pequeno");
    }
}

/// The smallest monitor anyone has with a scale (1280 x 800 at 1.5x is 854 x 534 logical): the
/// window opens inside what the Barra de Tarefas and the Ilha would leave (48 px each, above and
/// under), and every page is still all there, its sidebar and its page reached by scrolling, with
/// nothing past the monitor's edge to the right.
#[test]
fn the_window_fits_a_monitor_of_854_by_534() {
    let (mut koema_comp, mut painel, window, seen) = open_on_a_monitor_seen("monitor-854", (854, 534));
    assert!(
        window.loc.x >= 0 && window.loc.x + window.size.w <= 854,
        "inside the monitor's width: {window:?}"
    );
    assert!(
        window.loc.y >= 48 && window.loc.y + window.size.h <= 534 - 48,
        "inside what the bars leave: {window:?}"
    );
    // the window does not outgrow what it was given, whatever page it is shown
    for search in [
        "rede",
        "bluetooth",
        "impressoras",
        "usuarios",
        "atualizacoes",
        "monitores",
    ] {
        koema_comp.search(&mut painel, &seen, search);
        koema_comp.wait(&mut painel, Duration::from_millis(500));
        let now = koema_comp.state.space.elements().next().unwrap();
        let now = koema_comp.state.space.element_geometry(now).unwrap();
        assert_eq!(
            now.size, window.size,
            "{search}: the window is the size it opened at"
        );
    }
}

/// The same monitor with the text at 1.5 (a person who needs large text on a small screen, or the
/// scale at 1.5 on a 1280 x 800 monitor): the window opens inside what the bars leave. It opens 790 px
/// wide, but the surface it reports is 818 with GTK's shadow: the sidebar folds before the window is
/// sized, and by the window's own width, or it stays wide (359 px at this text) and, with the widest
/// page's minimum (613 px, Aparência), the window's minimum is 973 px, which the compositor honours.
#[test]
fn the_window_fits_a_monitor_of_854_by_534_with_the_text_at_1_5() {
    let (koema_comp, _painel, _, _seen) = open_sized("monitor-854-texto", (854, 534), |runtime_dir| {
        std::fs::write(
            runtime_dir.join("config/koema/appearance.toml"),
            "[accessibility]\ntext_scale = 1.5\n",
        )
        .unwrap();
    });
    let window = koema_comp.state.space.elements().next().unwrap();
    let window = koema_comp.state.space.element_geometry(window).unwrap();
    assert!(
        window.loc.x >= 0 && window.loc.x + window.size.w <= 854,
        "inside the monitor's width: {window:?}"
    );
    assert!(
        window.loc.y >= 48 && window.loc.y + window.size.h <= 534 - 48,
        "inside what the bars leave: {window:?}"
    );
}

/// Not compared: a picture of the Painel as it opens on each monitor size, in the middle of it
/// (the bars, which this harness does not draw, are not there). Run with the folder for the
/// PNGs in `KOEMA_PICTURES`; the window's rectangle is printed.
#[test]
#[ignore]
fn pictures_of_the_window_on_each_monitor() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    for monitor in [(1280, 800), (1366, 768), (1920, 1080), (2560, 1440)] {
        let name = format!("{}x{}", monitor.0, monitor.1);
        let (mut koema_comp, _painel, window) = open_on_a_monitor(&format!("fotos-{name}"), monitor);
        eprintln!("{name}: the window is {window:?}");
        let output = koema_comp.outputs[0].clone();
        camera.take(&mut koema_comp.state, &output, &format!("painel-{name}"));
    }
}

impl KoemaComp {
    /// Presses and lets go of the left button at `at`, on the monitor, a moment apart.
    fn click_at(&mut self, painel: &mut Painel, at: (f64, f64)) {
        let time = self.time();
        self.state.pointer_motion(at.into(), time);
        self.wait(painel, Duration::from_millis(100));
        let time = self.time();
        self.state.pointer_button(BTN_LEFT, ButtonState::Pressed, time);
        self.wait(painel, Duration::from_millis(50));
        let time = self.time();
        self.state.pointer_button(BTN_LEFT, ButtonState::Released, time);
        self.wait(painel, Duration::from_millis(300));
    }
}

/// The whole line of a switch is the switch's: a click on its description turns it, and a click
/// on the switch itself turns it once, not twice.
#[test]
fn a_click_on_the_line_of_a_switch_turns_it_once() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("clique-na-linha", |_| {});
    let file = config.join("koema-comp.toml");
    koema_comp.go(&mut painel, &seen, "sombra das janelas");
    let on = |koema_comp: &mut KoemaComp, painel: &mut Painel, on: bool| {
        koema_comp.until(painel, &seen, &format!("the shadow's switch on {on}"), |page| {
            (page.find("switch", "Sombra das janelas")).is_some_and(|switch| switch.chosen == on)
        })
    };
    let page = on(&mut koema_comp, &mut painel, true);
    // the description, at its left: far from the switch, which is at the right of the line
    let (x, y, _, height) = seen.extents(page.find("label", "Uma sombra em volta de cada janela.").unwrap());
    let text = koema_comp.on_screen((48 + x + 24, 47 + y + height / 2));
    koema_comp.click_at(&mut painel, text);
    on(&mut koema_comp, &mut painel, false);
    saved!(koema_comp, &mut painel, &file, |text| text.contains("shadow = false"));
    // and back, by the switch itself: once
    let (x, y, width, height) = seen.extents(page.find("switch", "Sombra das janelas").unwrap());
    let switch = koema_comp.on_screen((48 + x + width / 2, 47 + y + height / 2));
    koema_comp.click_at(&mut painel, switch);
    on(&mut koema_comp, &mut painel, true);
    koema_comp.wait(&mut painel, Duration::from_millis(500));
    on(&mut koema_comp, &mut painel, true);
    saved!(koema_comp, &mut painel, &file, |text| !text.contains("shadow"));
}

/// The button of a switch's line that puts its key back to the default does that and no more: the
/// click does not turn the switch too, as a click on the rest of the line does.
#[test]
fn the_reset_of_a_switch_line_takes_the_key_out_and_does_not_turn_the_switch() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("voltar-na-linha", |runtime_dir| {
        std::fs::write(
            runtime_dir.join("config/koema/koema-comp.toml"),
            "[frame]\nshadow = false\n",
        )
        .unwrap();
    });
    let file = config.join("koema-comp.toml");
    koema_comp.go(&mut painel, &seen, "sombra das janelas");
    let reset = "Voltar ao padrão: Sombra das janelas";
    let page = koema_comp.until(&mut painel, &seen, "the switch off, its reset lit", |page| {
        (page.find("switch", "Sombra das janelas")).is_some_and(|switch| !switch.chosen)
            && page.find("button", reset).is_some_and(|button| button.sensitive)
    });
    let (x, y, width, height) = seen.extents(page.find("button", reset).unwrap());
    let button = koema_comp.on_screen((48 + x + width / 2, 47 + y + height / 2));
    koema_comp.click_at(&mut painel, button);
    let on = |page: &seen::Screen| {
        (page.find("switch", "Sombra das janelas")).is_some_and(|switch| switch.chosen)
            && page.find("button", reset).is_some_and(|button| !button.sensitive)
    };
    koema_comp.until(&mut painel, &seen, "the key out, the switch on", on);
    // and it stays on: the click was not also the line's
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    koema_comp.until(&mut painel, &seen, "still on", on);
    saved!(koema_comp, &mut painel, &file, |text| !text.contains("shadow"));
}

/// The end of a long page is reached by scrolling at the window's size, with the text at its largest
/// and in a narrow window: the last control of the page shows in the window, not below it.
#[test]
fn the_end_of_a_long_page_is_reached_by_scrolling_in_every_size_of_window() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("fim-da-pagina", |_| {});
    let ends = [
        ("regras por aplicativo", "Nova regra"),
        ("seus atalhos", "Novo atalho"),
    ];
    let check = |koema_comp: &mut KoemaComp, painel: &mut Painel, what: &str| {
        for (search, button) in ends {
            koema_comp.go(painel, &seen, search);
            koema_comp.wait(painel, Duration::from_secs(1));
            let page = koema_comp.until(painel, &seen, button, |page| {
                page.find("button", button).is_some()
            });
            let (top, bottom) = seen.top_and_bottom(page.find("button", button).unwrap());
            let (_, end) = seen.top_and_bottom(page.all("window")[0]);
            assert!(
                0 <= top && bottom <= end,
                "{what}: {button} from {top} to {bottom} in a window of {end}"
            );
        }
    };
    check(&mut koema_comp, &mut painel, "at the window's size");
    std::fs::write(
        config.join("appearance.toml"),
        "[accessibility]\ntext_scale = 1.5\n",
    )
    .unwrap();
    koema_comp.wait(&mut painel, Duration::from_secs(2));
    check(&mut koema_comp, &mut painel, "with the text at 1.5");
    // narrow, with the text as it is (at 1.5 the window cannot be 700 px wide)
    std::fs::write(config.join("appearance.toml"), "").unwrap();
    koema_comp.wait(&mut painel, Duration::from_secs(2));
    koema_comp.narrow(&mut painel);
    check(&mut koema_comp, &mut painel, "narrow");
}

/// An option that cannot be changed stays in its place, dimmed: the reason is where its description
/// was, and the line that leads to what unlocks it is under the reason.
#[test]
fn a_dimmed_line_says_why_where_the_description_was_and_leads_to_what_unlocks_it() {
    let (mut koema_comp, mut painel, _config, seen) = open_seen("linha-esmaecida", |runtime_dir| {
        std::fs::write(
            runtime_dir.join("config/koema/appearance.toml"),
            "[accessibility]\nreduce_motion = true\n",
        )
        .unwrap();
    });
    // every option of the page is dimmed: the search ends, with nothing to give the keyboard to
    koema_comp.search(&mut painel, &seen, "nivel das animacoes");
    let why = "Desligadas por Acessibilidade (Menos movimento).";
    let page = koema_comp.until(&mut painel, &seen, "the reason", |page| {
        page.names("label").contains(&why)
    });
    let line = page.holding("group", "Nível das animações");
    assert!(line.names("label").contains(&why), "{}", line.dump());
    assert!(
        !line
            .names("label")
            .iter()
            .any(|label| label.starts_with("Todas: o Painel que nasce")),
        "the reason takes the description's place:\n{}",
        line.dump()
    );
    assert!(line.find("button", "Ir até lá").is_some());
    // the three lines are there, each off, none gone (the two of before the level are not lines
    // of a file that does not have them)
    for name in [
        "Nível das animações",
        "Velocidade das animações",
        "Animação de minimizar",
    ] {
        assert!(page.says(name), "{name}");
    }
}

/// `--pagina` takes the id of every page, as before the pages were regrouped: the Painel starts on
/// that page, and the sidebar has it chosen.
#[test]
fn pagina_opens_each_page_by_the_id_it_always_had() {
    for (id, name) in [
        ("sobre", "Sobre"),
        ("tiling", "Tiling"),
        ("luz-noturna", "Luz noturna"),
    ] {
        let (mut koema_comp, mut painel, _config, seen) = open_seen(&format!("pagina-{id}"), |runtime_dir| {
            std::fs::write(runtime_dir.join("painel-args"), format!("--pagina {id}")).unwrap();
        });
        let chosen = |page: &seen::Screen| {
            (page.all("list item").into_iter())
                .filter(|row| row.chosen)
                .map(|row| row.name.clone())
                .collect::<Vec<_>>()
        };
        koema_comp.until(&mut painel, &seen, &format!("{name} chosen"), |page| {
            chosen(page) == [name]
        });
    }
}

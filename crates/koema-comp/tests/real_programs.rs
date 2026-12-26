//! Who has the keyboard as programs of the machine open, launched as the Koema Shell launches them
//! and as from a terminal. Run by hand:
//! `cargo test -p koema-comp --test real_programs -- --ignored --nocapture`, with `KOEMA_BUSY=1` for
//! busy cores, `KOEMA_PROGRAM=<part of its name>` for one alone, `KOEMA_LAUNCHES=<how many of each>`
//! and `KOEMA_RECORDS=<folder>` to keep what each program said of the protocol.
//!
//! They use the token they were launched with BEFORE their first picture. The tokens they use after
//! it are their own, asked for with no key or click, which Koema Comp does not grant. The launch
//! token used after the picture is exercised here by one window of ours alone,
//! `real_programs_late.py`, and by the clients of `keyboard_turns.rs`.

mod common;

use std::{
    collections::BTreeMap,
    os::fd::AsFd,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use koema_comp::{ClientState, animation::Clock, window::WindowElement};
use rustix::{
    event::{PollFd, PollFlags, poll},
    process::{Pid, Signal, WaitOptions, kill_process, waitpid},
};
use smithay::{
    backend::renderer::utils::with_renderer_surface_state, reexports::wayland_server::ListeningSocket,
    wayland::seat::WaylandFocus,
};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1;
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::Layer, zwlr_layer_surface_v1::KeyboardInteractivity,
};

use common::*;

const LAUNCHES: usize = 10;
/// How long after the first picture who has the keyboard is watched.
const AFTER: Duration = Duration::from_millis(500);
/// A window of ours on a real toolkit, GTK 4, that uses its token late.
const LATE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/real_programs_late.py");
const PROGRAMS: [&[&str]; 4] = [
    &["/usr/bin/kate", "--block"],
    &["/usr/bin/konsole", "--separate"],
    &[
        "/usr/bin/electron43",
        "--ozone-platform=wayland",
        "--no-first-run",
        "--disable-background-networking",
        "--disable-component-update",
    ],
    &["/usr/bin/python3", LATE],
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Before {
    Nothing,
    AWindowInUse,
    /// And a Painel that opens as the program starts.
    APainelToo,
}

/// The programs of one folder, all on a bus of its own that starts nothing.
struct World {
    dir: PathBuf,
    bus: Child,
    address: String,
}

/// A child of the test, with nothing of who runs it: importing Gtk alone connects to the display.
fn clean(program: &str) -> Command {
    let mut command = Command::new(program);
    command.env_clear().env("PATH", "/usr/bin");
    command
}

impl World {
    fn new() -> Self {
        // whatever a program leaves behind becomes a child of the test, however it left
        rustix::process::set_child_subreaper(Pid::from_raw(1)).unwrap();
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("programas-{}", std::process::id()));
        for name in ["run", "home", "config", "cache", "data", "state"] {
            std::fs::create_dir_all(dir.join(name)).unwrap();
        }
        let run = std::fs::File::open(dir.join("run")).unwrap();
        rustix::fs::fchmod(&run, rustix::fs::Mode::RWXU).unwrap();
        let address = format!("unix:path={}", dir.join("run/bus").display());
        let config = format!(
            "<busconfig><type>session</type><listen>{address}</listen><policy context=\"default\">\
             <allow send_destination=\"*\" eavesdrop=\"true\"/><allow eavesdrop=\"true\"/><allow own=\"*\"/>\
             </policy></busconfig>"
        );
        std::fs::write(dir.join("bus.conf"), config).unwrap();
        let bus = clean("/usr/bin/dbus-daemon")
            .arg("--nofork")
            .arg(format!("--config-file={}", dir.join("bus.conf").display()))
            .spawn()
            .unwrap();
        while !dir.join("run/bus").exists() {
            std::thread::sleep(Duration::from_millis(5));
        }
        Self { dir, bus, address }
    }

    /// Without a `token`, as from a terminal: Qt and Electron then ask for one of their own.
    fn start(&self, program: &[&str], token: Option<&str>, record: &Path) -> Child {
        let at = |name: &str| self.dir.join(name);
        clean(program[0])
            .args(&program[1..])
            .env("LANG", "C.UTF-8")
            .env("HOME", at("home"))
            .env("XDG_RUNTIME_DIR", at("run"))
            .env("XDG_CONFIG_HOME", at("config"))
            .env("XDG_CACHE_HOME", at("cache"))
            .env("XDG_DATA_HOME", at("data"))
            .env("XDG_STATE_HOME", at("state"))
            .env("XDG_SESSION_TYPE", "wayland")
            .env("DBUS_SESSION_BUS_ADDRESS", &self.address)
            .env("DBUS_SYSTEM_BUS_ADDRESS", &self.address)
            .env("WAYLAND_DISPLAY", at("run/koema-prova"))
            .env("WAYLAND_DEBUG", "1")
            .env("QT_QPA_PLATFORM", "wayland")
            .env("GDK_DEBUG", "no-portals")
            .envs(token.map(|token| ("XDG_ACTIVATION_TOKEN", token)))
            .current_dir(at("home"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(std::fs::File::create(record).unwrap())
            .spawn()
            .unwrap()
    }

    /// The children of the test, but for the bus.
    fn programs(&self) -> Vec<Pid> {
        let parent = |stat: &str| stat.rsplit_once(") ")?.1.split(' ').nth(1)?.parse().ok();
        (std::fs::read_dir("/proc").unwrap().flatten())
            .filter_map(|entry| {
                let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
                let stat = std::fs::read_to_string(entry.path().join("stat")).ok()?;
                (parent(&stat) == Some(std::process::id()) && pid != self.bus.id()).then_some(pid)
            })
            .filter_map(|pid| Pid::from_raw(pid as i32))
            .collect()
    }

    /// Ends the programs, and what they started, which comes to the test as each parent ends.
    fn end_programs(&self) {
        for _ in 0..200 {
            let programs = self.programs();
            if programs.is_empty() {
                return;
            }
            for pid in programs {
                let _ = kill_process(pid, Signal::KILL);
                let _ = waitpid(Some(pid), WaitOptions::empty());
            }
        }
        panic!("a program does not end");
    }
}

impl Drop for World {
    fn drop(&mut self) {
        self.end_programs();
        let _ = self.bus.kill();
        let _ = self.bus.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn drawn(window: &WindowElement) -> bool {
    let surface = window.wl_surface().unwrap();
    with_renderer_surface_state(&surface, |state| state.buffer().is_some()).unwrap_or(false)
}

/// What the program's own record says: when it used the token it was launched with, and any token,
/// from its first picture, in microseconds, and the times it got (`true`) and lost the keyboard from then on.
#[derive(Default)]
struct Said {
    launch: Option<i64>,
    token: Vec<i64>,
    keyboard: Vec<(i64, bool)>,
}

fn read(record: &Path, launch: &str) -> Said {
    let text = String::from_utf8_lossy(&std::fs::read(record).unwrap()).replace('#', "@");
    // `[12:34:56.123456]`, or `[1234567.890]` of the library inside Electron
    let at = |line: &str| -> Option<i64> {
        let stamp = line.split_once('[')?.1.split_once(']')?.0.trim();
        let micros = |of: &str| {
            of.split_once('.')
                .and_then(|(a, b)| Some((a.parse::<i64>().ok()?, b.parse::<i64>().ok()?)))
        };
        match stamp.split(':').collect::<Vec<_>>()[..] {
            [h, m, s] => {
                let (s, us) = micros(s)?;
                Some(((h.parse::<i64>().ok()? * 60 + m.parse::<i64>().ok()?) * 60 + s) * 1_000_000 + us)
            }
            _ => micros(stamp).map(|(ms, us)| ms * 1000 + us),
        }
    };
    let object = |line: &str, of: &str| -> Option<String> {
        let rest = line.split(of).nth(1)?;
        Some(rest.chars().take_while(char::is_ascii_digit).collect())
    };
    let mut roles = BTreeMap::new();
    let (mut window, mut attached, mut picture) = (None, false, None);
    let (mut token, mut keyboard) = (Vec::new(), Vec::new());
    let mut launched = None;
    for line in text.lines() {
        let Some(at) = at(line) else { continue };
        if line.contains(".get_xdg_surface(") {
            roles.insert(object(line, "new id xdg_surface@"), object(line, "wl_surface@"));
        } else if line.contains(".get_toplevel(") && window.is_none() {
            window = roles.get(&object(line, "xdg_surface@")).cloned().flatten();
        } else if line.contains(".activate(") {
            token.push(at);
            launched = launched.or(line.contains(launch).then_some(at));
        } else if line.contains("wl_keyboard@") && (line.contains(".enter(") || line.contains(".leave(")) {
            keyboard.push((at, line.contains(".enter(")));
        } else if picture.is_none() && window.is_some() && object(line, "wl_surface@") == window {
            attached |= line.contains(".attach(wl_buffer@");
            if attached && line.contains(".commit(") {
                picture = Some(at);
            }
        }
    }
    let Some(picture) = picture else {
        return Said::default();
    };
    Said {
        launch: launched.map(|at| at - picture),
        token: token.into_iter().map(|at| at - picture).collect(),
        keyboard: keyboard
            .into_iter()
            .map(|(at, got)| (at - picture, got))
            .collect(),
    }
}

/// One launch: what is wrong with it, if anything, and its line of the table.
fn one(
    world: &World,
    program: &[&str],
    by_the_shell: bool,
    before: Before,
    record: &Path,
) -> (String, Option<Vec<String>>) {
    let mut koema_comp = Headless::new();
    koema_comp.state.clock = Clock::Monotonic;
    let mut shell = koema_comp.connect_shell();
    let seat: wayland_client::protocol::wl_seat::WlSeat = shell.bind(9);
    seat.get_keyboard(&shell.qh, ());
    koema_comp.roundtrip(&mut shell);
    let mut old = (before != Before::Nothing).then(|| koema_comp.open_app(300, 200));
    let mut windows: Vec<WindowElement> = koema_comp.state.space.elements().cloned().collect();
    assert_eq!(koema_comp.state.focused_window().as_ref(), windows.first());

    let path = world.dir.join("run/koema-prova");
    let _ = std::fs::remove_file(&path);
    let socket = ListeningSocket::bind_absolute(path).unwrap();
    let activation: XdgActivationV1 = shell.bind(1);
    let token = activation.get_activation_token(&shell.qh, ());
    token.commit();
    koema_comp.roundtrip(&mut shell);
    let token = shell.events.activation_token.take().expect("a token");

    let mut program_started = world.start(program, by_the_shell.then_some(token.as_str()), record);
    let started = Instant::now();
    let panel = (before == Before::APainelToo).then(|| {
        open_panel(
            &mut koema_comp,
            &mut shell,
            Layer::Top,
            KeyboardInteractivity::OnDemand,
        )
    });
    let entered = |old: &Option<App>, shell: &TestClient| {
        let of_old = old
            .as_ref()
            .map_or(0, |old| old.client.events.keyboard_entered.len());
        (of_old, shell.events.keyboard_entered.len())
    };
    if let Some(old) = &mut old {
        old.client.read();
    }
    let entered_before = entered(&old, &shell);
    // who has it, each time it is another; a round trip within one turn is in `entered`
    let mut seen: Vec<(u128, &str)> = Vec::new();
    let (mut created, mut picture) = (None, None);
    let mut new: Option<WindowElement> = None;
    let mut last_frame = Instant::now();
    while picture.is_none_or(|at: Instant| at.elapsed() < AFTER) {
        if started.elapsed() > Duration::from_secs(40) {
            break;
        }
        {
            let backend = koema_comp.display.backend();
            let mut fds = [
                PollFd::from_borrowed_fd(backend.poll_fd(), PollFlags::IN),
                PollFd::from_borrowed_fd(socket.as_fd(), PollFlags::IN),
            ];
            let wait = rustix::event::Timespec {
                tv_sec: 0,
                tv_nsec: 5_000_000,
            };
            let _ = poll(&mut fds, Some(&wait));
        }
        while let Some(stream) = socket.accept().unwrap() {
            let client = Arc::new(ClientState::default());
            koema_comp.display.handle().insert_client(stream, client).unwrap();
        }
        koema_comp.dispatch();
        if last_frame.elapsed() > Duration::from_millis(16) {
            last_frame = Instant::now();
            let output = koema_comp.output.clone();
            let _ = koema_comp.state.send_frame_callbacks(&output, true, last_frame);
            koema_comp.dispatch();
        }
        if new.is_none() {
            new = (koema_comp.state.space.elements())
                .find(|window| !windows.contains(window))
                .cloned();
            created = new.is_some().then(Instant::now);
        }
        if picture.is_none() && new.as_ref().is_some_and(drawn) {
            picture = Some(Instant::now());
        }
        let focused = koema_comp.state.focused_window();
        let who = match &focused {
            None => "nobody",
            Some(window) if Some(window) == new.as_ref() => "new",
            Some(window) if windows.contains(window) => "old",
            Some(_) => "another",
        };
        if seen.last().is_none_or(|last| last.1 != who) {
            seen.push((started.elapsed().as_millis(), who));
        }
        if let Some(old) = &mut old {
            old.client.read();
        }
        shell.read();
    }
    let entered_after = entered(&old, &shell);
    windows.extend(new.clone());
    let focused = koema_comp.state.focused_window();
    let asks = new.as_ref().is_some_and(WindowElement::asks_attention);
    let painel_has_it =
        panel.is_some() && shell.events.keyboard_focus == panel.as_ref().map(|panel| panel.surface.clone());
    world.end_programs();
    let _ = program_started.wait();
    let said = read(record, &token);

    let mut wrong = Vec::new();
    let mut check = |right: bool, what: &str| {
        if !right {
            wrong.push(what.to_owned());
        }
    };
    let late = program.contains(&LATE);
    check(picture.is_some(), "no picture");
    check(!by_the_shell || said.launch.is_some(), "the token was not used");
    // the old window has it from before; whatever it gets later is a round trip
    check(entered_after.0 == entered_before.0, "the old window got the keyboard back");
    let got = said.keyboard.iter().filter(|(_, got)| *got).count();
    check(!late || said.launch > Some(0), "the token was not late");
    match before {
        // nothing says before the token that the launch is older than the Painel
        Before::APainelToo if late => {
            check(
                painel_has_it && entered_after.1 == entered_before.1 + 1,
                "the Painel did not get the keyboard back",
            );
            check(asks, "it does not ask for attention");
            check(
                said.keyboard.len() == 2 && got == 1,
                "the keyboard came and went more than once",
            );
        }
        Before::APainelToo => {
            check(
                painel_has_it && entered_after.1 == entered_before.1,
                "the Painel lost the keyboard",
            );
            check(asks, "it does not ask for attention");
            check(got == 0, "the new window had the keyboard");
        }
        _ => {
            check(new.is_some() && focused == new, "it ends without the keyboard");
            check(said.keyboard.len() == 1 && got == 1, "the keyboard came and went");
        }
    }
    // held up beyond what Koema Comp waits for, less the way there: it proves nothing either way
    let counts = !late || said.launch < Some(90_000);
    let ms = |from: Option<Instant>| from.map_or(-1, |at| at.duration_since(started).as_millis() as i64);
    let line = format!(
        "{:<18} {from}-{before:<13} window {:>5} ms, picture {:>5} ms, token {:?} us from it, of all {:?}; the program's keyboard {:?}; who: {seen:?}; {}",
        name(program),
        ms(created),
        ms(picture),
        said.launch,
        said.token,
        said.keyboard,
        if !counts {
            "not counted, the token came too late".to_owned()
        } else if wrong.is_empty() {
            "right".to_owned()
        } else {
            format!("WRONG: {}", wrong.join(", "))
        },
        from = if by_the_shell { "shell" } else { "terminal" },
        before = format!("{before:?}"),
    );
    (line, counts.then_some(wrong))
}

fn name(program: &[&str]) -> String {
    let of = if program.contains(&LATE) { LATE } else { program[0] };
    Path::new(of).file_stem().unwrap().to_string_lossy().into_owned()
}

fn is_installed(program: &[&str]) -> bool {
    let gtk = "import gi; gi.require_version('Gtk', '4.0'); from gi.repository import Gtk";
    let has_gtk = || {
        let mut probe = clean(program[0]);
        probe.args(["-c", gtk]).stderr(Stdio::null());
        probe.status().is_ok_and(|status| status.success())
    };
    Path::new(program[0]).exists() && (!program.contains(&LATE) || has_gtk())
}

#[test]
#[ignore = "starts programs of the machine"]
fn a_real_program_gets_the_keyboard_once_and_keeps_it() {
    let world = World::new();
    let records = std::env::var_os("KOEMA_RECORDS").map_or(world.dir.join("registros"), PathBuf::from);
    std::fs::create_dir_all(&records).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    if std::env::var_os("KOEMA_BUSY").is_some() {
        for _ in 0..8 {
            let stop = stop.clone();
            std::thread::spawn(move || while !stop.load(Ordering::Relaxed) {});
        }
    }
    let launches = std::env::var("KOEMA_LAUNCHES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(LAUNCHES);
    let only = std::env::var("KOEMA_PROGRAM").unwrap_or_default();
    let (mut wrong, mut ran, mut skipped) = (0, 0, Vec::new());
    let mut of_the_machine = false;
    // launches that prove nothing, and the cases where every one was so
    let (mut too_late, mut unproved) = (0, Vec::new());
    for program in PROGRAMS {
        let name = name(program);
        if !name.contains(&only) {
            skipped.push(format!("{name} (not asked for)"));
            continue;
        }
        if !is_installed(program) {
            skipped.push(format!("{name} (not installed)"));
            continue;
        }
        for (by_the_shell, before) in [
            (true, Before::Nothing),
            (true, Before::AWindowInUse),
            (true, Before::APainelToo),
            (false, Before::Nothing),
            (false, Before::AWindowInUse),
        ] {
            if !by_the_shell && program.contains(&LATE) {
                continue; // it has no token then
            }
            let from = if by_the_shell { "shell" } else { "terminal" };
            let ran_before = ran;
            for n in 1..=launches {
                let record = records.join(format!("{name}-{from}-{before:?}-{n}.log"));
                let (line, faults) = one(&world, program, by_the_shell, before, &record);
                println!("{line}");
                let Some(faults) = faults else {
                    too_late += 1;
                    continue;
                };
                wrong += usize::from(!faults.is_empty());
                ran += 1;
                of_the_machine |= !program.contains(&LATE);
            }
            if ran == ran_before {
                unproved.push(format!("{name}-{from}-{before:?}"));
            }
        }
    }
    stop.store(true, Ordering::Relaxed);
    println!(
        "{ran} launches, {wrong} wrong; {too_late} not counted, their token too late; skipped: {skipped:?}"
    );
    assert_ne!(ran, 0, "no program was launched");
    assert!(
        of_the_machine || !only.is_empty(),
        "no program of the machine was launched"
    );
    assert!(
        unproved.is_empty(),
        "cases with no launch that counts: {unproved:?}"
    );
    assert_eq!(wrong, 0, "launches that went wrong");
}

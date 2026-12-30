//! A test program that dies in the middle (a signal, an abort) leaves nothing alive of what its
//! tests started. `the_program_that_gets_killed` is the small program: it brings up the private
//! bus, the private sound set and the accessibility registry through the real helpers and waits.
//! The three tests below start it, take the numbers of everything it started (every descendant),
//! end it one way each, and wait for the condition: none of those processes is alive.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[allow(dead_code)] // each test binary uses a part of it
mod seen;
use seen::Seen;
#[path = "../../koema-shell/tests/private_sound/mod.rs"]
mod private_sound;

const REPORT: &str = "KOEMA_ORPHANS_REPORT";

/// One process of /proc: its number, the moment it started (the pair names it for good, a number
/// can be reused), its program and its parent.
#[derive(Clone, Debug)]
struct Proc {
    pid: u32,
    started: u64,
    comm: String,
    parent: u32,
    zombie: bool,
}

fn processes() -> Vec<Proc> {
    let mut all = Vec::new();
    for entry in std::fs::read_dir("/proc").unwrap().flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok()) else {
            continue;
        };
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
            continue; // ended meanwhile
        };
        // "pid (comm) state ppid ... starttime": the program's name may hold spaces and brackets
        let (open, close) = (stat.find('(').unwrap(), stat.rfind(')').unwrap());
        let rest: Vec<&str> = stat[close + 1..].split_whitespace().collect();
        all.push(Proc {
            pid,
            started: rest[19].parse().unwrap(),
            comm: stat[open + 1..close].to_owned(),
            parent: rest[1].parse().unwrap(),
            zombie: rest[0] == "Z",
        });
    }
    all
}

/// Everything below `root`, children, grandchildren and so on.
fn descendants(root: u32) -> Vec<Proc> {
    let all = processes();
    let mut found: Vec<Proc> = Vec::new();
    let mut frontier = vec![root];
    while let Some(parent) = frontier.pop() {
        for process in all.iter().filter(|process| process.parent == parent) {
            frontier.push(process.pid);
            found.push(process.clone());
        }
    }
    found
}

fn alive(wanted: &Proc) -> bool {
    processes()
        .iter()
        .any(|now| now.pid == wanted.pid && now.started == wanted.started && !now.zombie)
}

/// The small program. Not a test of anything when the three below did not start it.
#[test]
fn the_program_that_gets_killed() {
    let Some(report) = std::env::var_os(REPORT).map(PathBuf::from) else {
        return;
    };
    let name = report.file_name().unwrap().to_str().unwrap().to_owned();
    let _bus = seen::private_bus::Bus::start(&format!("orphans-{name}"));
    let _seen = Seen::start(&format!("orphans-seen-{name}"));
    let mut sound = private_sound::Sound::start(&format!("orphans-{name}"), &["sink"])
        .expect("the private sound set started");
    sound.play("maria", &[]);
    // the numbers, written whole: the other side reads the file once it is there
    let lines: Vec<String> = descendants(std::process::id())
        .iter()
        .map(|process| format!("{} {} {}", process.pid, process.started, process.comm))
        .collect();
    let partial = report.with_extension("partial");
    std::fs::write(&partial, lines.join("\n")).unwrap();
    std::fs::rename(&partial, &report).unwrap();
    let go = report.with_extension("abort");
    loop {
        if go.exists() {
            std::process::abort();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[derive(Clone, Copy)]
enum Way {
    /// `SIGKILL` from outside.
    Kill,
    /// `SIGABRT` from outside.
    Signal,
    /// The program calls `std::process::abort()` itself.
    Abort,
}

/// Starts the small program, ends it as `way` says, and returns what it started, with how many of
/// those were still alive when it ended and how many after the wait.
fn dies(way: Way, label: &str) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("orphans-{label}"));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let report = folder.join(label);
    let mut program = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "the_program_that_gets_killed", "--test-threads=1"])
        .env(REPORT, &report)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !report.exists() {
        assert!(
            program.try_wait().unwrap().is_none(),
            "the small program ended before it started its services"
        );
        assert!(Instant::now() < deadline, "the small program never started its services");
        std::thread::sleep(Duration::from_millis(20));
    }
    let started: Vec<Proc> = std::fs::read_to_string(&report)
        .unwrap()
        .lines()
        .map(|line| {
            let mut parts = line.splitn(3, ' ');
            Proc {
                pid: parts.next().unwrap().parse().unwrap(),
                started: parts.next().unwrap().parse().unwrap(),
                comm: parts.next().unwrap().to_owned(),
                parent: 0,
                zombie: false,
            }
        })
        .collect();
    // the proof is empty if these did not come up
    for wanted in ["dbus-daemon", "at-spi2-regist", "pipewire", "pipewire-pulse", "pw-cat"] {
        assert!(
            started.iter().any(|process| process.comm.starts_with(wanted)),
            "{wanted} was not started: {started:?}"
        );
    }
    let before = started.iter().filter(|process| alive(process)).count();
    match way {
        Way::Kill => program.kill().unwrap(),
        Way::Signal => {
            let sent = Command::new("kill")
                .args(["-ABRT", &program.id().to_string()])
                .status()
                .unwrap();
            assert!(sent.success());
        }
        Way::Abort => std::fs::write(report.with_extension("abort"), "").unwrap(),
    }
    let status = program.wait().unwrap();
    assert!(!status.success(), "{status:?}");
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut left: Vec<&Proc>;
    while {
        left = started.iter().filter(|process| alive(process)).collect();
        !left.is_empty() && Instant::now() < deadline
    } {
        std::thread::sleep(Duration::from_millis(20));
    }
    eprintln!(
        "{label}: {} processes started, {before} alive when the program ended, {} alive after",
        started.len(),
        left.len()
    );
    let survivors: HashMap<u32, String> =
        left.iter().map(|process| (process.pid, process.comm.clone())).collect();
    // the failing run does not leave them behind either: ended by number, only these
    for process in &left {
        let _ = Command::new("kill").args(["-KILL", &process.pid.to_string()]).status();
    }
    assert!(survivors.is_empty(), "still alive after the program ended ({status:?}): {survivors:?}");
}

#[test]
fn nothing_outlives_the_program_killed_by_sigkill() {
    dies(Way::Kill, "sigkill");
}

#[test]
fn nothing_outlives_the_program_killed_by_sigabrt() {
    dies(Way::Signal, "sigabrt");
}

#[test]
fn nothing_outlives_the_program_that_aborts_itself() {
    dies(Way::Abort, "abort");
}

#[path = "../../koema-shell/tests/die_with_parent/mod.rs"]
mod die_with_parent;
use die_with_parent::SpawnTied as _;

fn sleeper(tied: bool) -> Proc {
    // started from a thread that ends at once
    let child = std::thread::spawn(move || {
        let mut command = Command::new("sleep");
        command.arg("60");
        if tied {
            command.spawn_tied().unwrap()
        } else {
            use std::os::unix::process::CommandExt as _;
            // SAFETY: only prctl runs between fork and exec
            unsafe {
                command.pre_exec(|| {
                    unsafe extern "C" {
                        fn prctl(option: i32, ...) -> i32;
                    }
                    prctl(1, 9u64);
                    Ok(())
                });
            }
            command.spawn().unwrap()
        }
    })
    .join()
    .unwrap();
    let process = processes().into_iter().find(|process| process.pid == child.id()).unwrap();
    // never waited for here: the kernel's `init` or this test's end reaps it
    std::mem::forget(child);
    process
}

/// What `prctl(2)` says, shown: the signal comes when the creating thread ends.
#[test]
fn a_child_tied_in_the_plain_way_dies_with_the_thread_that_made_it() {
    let process = sleeper(false);
    let deadline = Instant::now() + Duration::from_secs(10);
    while alive(&process) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!alive(&process));
}

/// So the helper creates every child from a thread of its own that does not end: a service made
/// in a test's thread stays up when that thread is gone.
#[test]
fn a_tied_child_outlives_the_thread_that_asked_for_it_and_dies_with_the_program() {
    let process = sleeper(true);
    std::thread::sleep(Duration::from_millis(500));
    assert!(alive(&process), "gone with the thread that asked for it");
    // ended by number: only this one
    let _ = Command::new("kill").args(["-KILL", &process.pid.to_string()]).status();
}

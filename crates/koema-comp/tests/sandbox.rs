//! A program in a sandbox, with a file of its own at a path Koema Comp trusts, is not taken for the program
//! installed there; nor is the installed one itself, run in a sandbox. Real processes: `bwrap`, and copies of
//! this test program in the place of the installed one and of the sandbox's.
//!
//! It needs `bwrap` with `--overlay-src`, and nothing mounted over a part of `/usr`: the kernel refuses the
//! overlay there.

use std::{
    io::Read,
    os::unix::{
        fs::MetadataExt,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use koema_comp::{State, shell};
use smithay::reexports::{calloop::EventLoop, wayland_server::Display};
use wayland_client::{
    Connection, Dispatch, QueueHandle,
    globals::{GlobalListContents, registry_queue_init},
    protocol::wl_registry::{self, WlRegistry},
};

/// What [`inner_program`] does, and on which socket.
const INNER: &str = "KOEMA_TEST_SANDBOX_INNER";
/// Set where a file of this test's stands at the portal's installed path.
const INSTALLED: &str = "KOEMA_TEST_SANDBOX_INSTALLED";
const SCREENCOPY: &str = "zwlr_screencopy_manager_v1";

struct Client;

impl Dispatch<WlRegistry, GlobalListContents> for Client {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

/// Not a test of its own: the program that connects. `globals:` says what a compositor offers it;
/// `wait:` stays until the other end closes.
#[test]
fn inner_program() {
    let Ok(asked) = std::env::var(INNER) else {
        return;
    };
    let (what, socket) = asked.split_once(':').unwrap();
    let mut stream = UnixStream::connect(socket).unwrap();
    if what == "wait" {
        let _ = stream.read_to_end(&mut Vec::new());
        return;
    }
    let connection = Connection::from_socket(stream).unwrap();
    let (globals, _queue) = registry_queue_init::<Client>(&connection).unwrap();
    globals.contents().with_list(|list| {
        for global in list {
            println!("global {}", global.interface);
        }
    });
}

/// An empty folder of this test's.
fn fresh(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("koema-sandbox-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A copy of this test program at `at`: a file of its own, with its own inode.
fn copy_of_this(at: &Path) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    // by another process: one written by this one may still be open in a child of another test
    let copied = Command::new("cp")
        .arg(std::env::current_exe().unwrap())
        .arg(at)
        .status();
    assert!(copied.unwrap().success());
}

/// `bwrap` as far as the program: namespaces of its own for users, processes and mounts, with
/// `theirs` mounted at `over`.
fn sandbox(theirs: &Path, over: &Path) -> Command {
    let mut command = Command::new("bwrap");
    command
        .args(["--unshare-user", "--unshare-pid", "--die-with-parent"])
        .args(["--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc", "--ro-bind"])
        .args([theirs, over]);
    command
}

/// `command` made to run [`inner_program`].
fn inner(mut command: Command, asked: String) -> Child {
    command
        .args(["inner_program", "--exact", "--nocapture"])
        .env_clear()
        .env("PATH", "/usr/bin")
        .env(INNER, asked)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap()
}

/// The connection `child` makes, and the process at its other end as Koema Comp learns it: the program inside,
/// not `bwrap`.
fn connection(listener: &UnixListener, child: &mut Child) -> (UnixStream, i32) {
    let end = Instant::now() + Duration::from_secs(30);
    let stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(_) => {
                assert!(child.try_wait().unwrap().is_none(), "the sandbox ended");
                assert!(Instant::now() < end, "never connected");
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    };
    let pid = rustix::net::sockopt::socket_peercred(&stream).unwrap().pid;
    (stream, pid.as_raw_nonzero().get())
}

/// The sandbox's runtime brings a folder of its own over the one of the trusted program.
#[test]
fn a_sandboxed_program_at_a_trusted_path_is_not_taken_for_it() {
    let dir = fresh("path");
    let [painel, portal] = ["koema-painel", "xdg-desktop-portal-wlr"].map(|name| dir.join("bin").join(name));
    let listener = UnixListener::bind(dir.join("s")).unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut taken = Vec::new();
    for program in [&painel, &portal] {
        let theirs = dir.join("theirs").join(program.file_name().unwrap());
        copy_of_this(program);
        copy_of_this(&theirs);
        let mut command = sandbox(theirs.parent().unwrap(), program.parent().unwrap());
        command.arg(program);
        let mut child = inner(command, format!("wait:{}", dir.join("s").display()));
        let (stream, pid) = connection(&listener, &mut child);
        let exe = format!("/proc/{pid}/exe");
        let (running, there) = (std::fs::metadata(&exe).unwrap(), std::fs::metadata(program).unwrap());
        eprintln!(
            "{}: seen as the same path: {}; the same file: {}; its mount namespace is ours: {}",
            program.file_name().unwrap().to_string_lossy(),
            std::fs::read_link(&exe).unwrap() == std::fs::canonicalize(program).unwrap(),
            (running.dev(), running.ino()) == (there.dev(), there.ino()),
            std::fs::read_link(format!("/proc/{pid}/ns/mnt")).unwrap()
                == std::fs::read_link("/proc/self/ns/mnt").unwrap(),
        );
        taken.push(match program == &painel {
            true => shell::runs_painel(pid, &dir.join("bin/koema-comp")),
            false => shell::runs_screencast_portal(pid, program),
        });
        drop(stream);
        child.wait().unwrap();
    }
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(taken, [false, false], "[the Painel, the screen portal]");
}

/// The installed file itself, run in a sandbox that shows it: it has the name and it is the file, but it is
/// still a sandboxed program. Only where nothing is trusted to it is it known.
#[test]
fn the_installed_program_run_in_a_sandbox_is_not_trusted_as_it() {
    let dir = fresh("same-file");
    let [painel, portal] = ["koema-painel", "xdg-desktop-portal-wlr"].map(|name| dir.join("bin").join(name));
    let (theirs, over) = (dir.join("theirs"), dir.join("over"));
    std::fs::create_dir_all(&theirs).unwrap();
    std::fs::create_dir_all(&over).unwrap();
    let listener = UnixListener::bind(dir.join("s")).unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut taken = Vec::new();
    for program in [&painel, &portal] {
        copy_of_this(program);
        for sandboxed in [false, true] {
            let mut command = match sandboxed {
                true => sandbox(&theirs, &over),
                false => Command::new("/usr/bin/env"),
            };
            command.arg(program);
            let mut child = inner(command, format!("wait:{}", dir.join("s").display()));
            let (stream, pid) = connection(&listener, &mut child);
            taken.push((
                match program == &painel {
                    true => shell::runs_painel(pid, &dir.join("bin/koema-comp")),
                    false => shell::runs_screencast_portal(pid, program),
                },
                koema_config::own_program::runs_in_any_namespace(pid.unsigned_abs(), program),
            ));
            drop(stream);
            child.wait().unwrap();
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
    let (outside, sandboxed) = ((true, true), (false, true));
    assert_eq!(taken, [outside, sandboxed, outside, sandboxed], "(trusted, known), each outside and in a sandbox");
}

/// Through Koema Comp's own socket, with a program of this test's installed at the portal's path:
/// whether the sandbox's is offered the capture of the screen.
#[test]
fn koema_comp_offers_no_capture_to_a_sandbox_at_the_portals_path() {
    let installed = Path::new(shell::SCREENCAST_PORTAL);
    if std::env::var_os(INSTALLED).is_none() {
        // runs itself again with that file laid over /usr, in a namespace: the machine's is untouched
        let dir = fresh("installed");
        copy_of_this(&dir.join("layer").join(installed.strip_prefix("/usr").unwrap()));
        let again = Command::new("bwrap")
            .args(["--dev-bind", "/", "/", "--overlay-src", "/usr", "--overlay-src"])
            .arg(dir.join("layer"))
            .args(["--ro-overlay", "/usr"])
            .arg(std::env::current_exe().unwrap())
            .args([
                "koema_comp_offers_no_capture_to_a_sandbox_at_the_portals_path",
                "--exact",
                "--nocapture",
            ])
            // its own runtime folder: the socket Koema Comp opens is never in the session's
            .env_clear()
            .env("PATH", "/usr/bin")
            .env("XDG_RUNTIME_DIR", &dir)
            .env(INSTALLED, "1")
            .output()
            .unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let said = [again.stdout, again.stderr].map(|said| String::from_utf8_lossy(&said).into_owned()).concat();
        // by its name: one that is no longer called so would run nothing, and that is a success too
        assert!(again.status.success() && said.contains("1 passed"), "{said}");
        return;
    }
    let display = Display::<State>::new().unwrap();
    let mut state = State::new(&display.handle());
    let mut event_loop = EventLoop::<State>::try_new().unwrap();
    let socket = koema_comp::init_wayland_listener(display, &mut event_loop);
    let socket = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap()).join(socket);
    let mut offered = |command: Command| {
        let mut child = inner(command, format!("globals:{}", socket.display()));
        let end = Instant::now() + Duration::from_secs(30);
        while child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < end, "the client never ended");
            event_loop
                .dispatch(Some(Duration::from_millis(10)), &mut state)
                .unwrap();
            state.display_handle.flush_clients().unwrap();
        }
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        let said = String::from_utf8(output.stdout).unwrap();
        assert!(said.contains("global wl_compositor"), "{said}");
        said.contains(SCREENCOPY)
    };

    let dir = fresh("theirs");
    let theirs = dir.join("portal");
    copy_of_this(&theirs);
    let mut sandboxed = sandbox(&theirs, installed);
    sandboxed.arg(installed);
    let taken = (
        offered(Command::new(installed)),
        offered(Command::new(std::env::current_exe().unwrap())),
        offered(sandboxed),
    );
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(taken, (true, false, false), "(the installed one, another program, the sandbox's)");
}

/// A program outside any sandbox runs, through `/proc`, a file that only a sandbox has at the trusted path.
/// Its mount namespace is Koema Comp's and the file is not; removed, the file has no installed one to be
/// compared with, and the kernel still calls it by that path.
#[test]
fn a_file_of_a_sandbox_run_outside_it_is_not_taken_for_the_program_at_its_path() {
    let dir = fresh("mount");
    let (painel, theirs) = (dir.join("bin/koema-painel"), dir.join("theirs/koema-painel"));
    copy_of_this(&painel);
    copy_of_this(&theirs);
    let listener = UnixListener::bind(dir.join("s")).unwrap();
    listener.set_nonblocking(true).unwrap();
    let wait = || format!("wait:{}", dir.join("s").display());
    let mut command = sandbox(theirs.parent().unwrap(), painel.parent().unwrap());
    command.arg(&painel);
    let mut holder = inner(command, wait());
    let (held, inside) = connection(&listener, &mut holder);
    let its_file = format!("/proc/{inside}/root{}", painel.display());
    let mut outside = inner(Command::new(its_file), wait());
    let (stream, pid) = connection(&listener, &mut outside);

    let taken = || shell::runs_painel(pid, &dir.join("bin/koema-comp"));
    let link = |of: &str| std::fs::read_link(format!("/proc/{of}")).unwrap();
    assert_eq!(link(&format!("{pid}/ns/mnt")), link("self/ns/mnt"));
    assert_eq!(link(&format!("{pid}/exe")), painel);
    let there = taken();
    std::fs::remove_file(&theirs).unwrap();
    assert_eq!(
        link(&format!("{pid}/exe")).to_str().unwrap(),
        format!("{} (deleted)", painel.display())
    );
    let removed = taken();
    drop((stream, held));
    outside.wait().unwrap();
    holder.wait().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!([there, removed], [false, false], "[with the file there, removed]");
}

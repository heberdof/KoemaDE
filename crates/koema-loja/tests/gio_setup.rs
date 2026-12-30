//! GIO sets itself up at its first use, and two threads that make different first uses at the same time,
//! one of a file and one of the network, wait for each other for ever. The tests' server sets it up before
//! anyone asks the network (`gio_ready::set_gio_up`). The two are made to meet here, in this program started
//! again, since a process makes a first use only once.

#[path = "../../koema-shell/tests/die_with_parent/mod.rs"]
mod die_with_parent;
mod server;

use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use die_with_parent::SpawnTied;

/// Set for the program started again: the pipe it is given as dconf's profile.
const INSIDE: &str = "KOEMA_GIO_SETUP_INSIDE";
/// It takes a fraction of a second; one that takes this long is stuck.
const TIMEOUT: Duration = Duration::from_secs(30);
/// The two modules through which the first request comes to ask for a file (glib-networking's and dconf's):
/// without either the two first uses never meet, whatever the server does. libsoup and GTK bring them.
const MODULES: [&str; 2] = ["libgiognomeproxy.so", "libdconfsettings.so"];

#[test]
fn a_first_file_and_a_first_request_at_the_same_time_both_end() {
    let missing: Vec<_> = MODULES.into_iter().filter(|module| !Path::new("/usr/lib/gio/modules").join(module).exists()).collect();
    assert!(missing.is_empty(), "this proves nothing without {missing:?} in GIO's modules");
    let nowhere = env!("CARGO_TARGET_TMPDIR");
    let profile = Path::new(nowhere).join(format!("gio-setup-{}", std::process::id()));
    assert!(Command::new("mkfifo").arg(&profile).status().unwrap().success());
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "--nocapture", "first_uses_at_the_same_time"])
        // the proxy and the settings of nobody's session
        .env_clear()
        .env("PATH", "/usr/bin")
        .env("HOME", nowhere)
        .env("XDG_RUNTIME_DIR", nowhere)
        .env("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={nowhere}/no-bus"))
        .env("DCONF_PROFILE", &profile)
        .env(INSIDE, &profile)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn_tied()
        .unwrap();
    let began = Instant::now();
    let ended = loop {
        if let Some(ended) = child.try_wait().unwrap() {
            break Some(ended);
        }
        if began.elapsed() > TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        thread::sleep(Duration::from_millis(10)); // pacing only
    };
    let _ = fs::remove_file(&profile);
    let ended = ended.unwrap_or_else(|| panic!("a first file and a first request still wait for each other after {TIMEOUT:?}"));
    assert!(ended.success(), "{ended:?}");
}

/// Not a test by itself: the two first uses of the test above.
#[test]
#[ignore = "started by its test"]
fn first_uses_at_the_same_time() {
    let Some(profile) = std::env::var_os(INSIDE) else { return };
    thread::scope(|scope| {
        scope.spawn(|| {
            let server = server::Server::start();
            server.set("GET /", server::Reply::Body(200, b"ok".to_vec()));
            server.client().open(&server.address, None, &gio::Cancellable::new()).unwrap();
        });
        // opens only when the request, which holds the lock of GIO's modules by then, comes to read dconf's
        // profile: right before it asks for a file
        let mut pipe = OpenOptions::new().write(true).open(profile).unwrap();
        eprintln!("the request is at dconf's profile");
        scope.spawn(|| gio::File::for_path("/"));
        thread::sleep(Duration::from_millis(200)); // the file's thread gets to that lock
        pipe.write_all(b"user-db:user\n").unwrap();
    });
}

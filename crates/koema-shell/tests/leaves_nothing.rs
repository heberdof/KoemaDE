//! What a test program puts in the system's temporary folder is gone with it, by any exit.

mod private_bus;
mod short_dir;

use std::{
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const WAY: &str = "KOEMA_TEST_LEAVES";
/// Longer than a socket's path can be.
const LONG: &str =
    "a-name-of-a-folder-that-is-as-long-as-the-build-folder-of-somebody-who-keeps-many-of-them-in-one-place";

/// The small program. Not a test of anything when the ones below did not start it.
#[test]
fn the_program_that_ends() {
    let Ok(way) = std::env::var(WAY) else {
        return;
    };
    let bus = private_bus::Bus::start(&format!("leaves-{way}"));
    let deep = short_dir::folder(&format!("leaves-{way}")).join("deep");
    std::fs::create_dir_all(&deep).unwrap();
    std::fs::write(short_dir::fresh("file").join("a"), "a").unwrap();
    std::fs::write(deep.join("up"), &bus.address).unwrap();
    match way.as_str() {
        "well" => {}
        "panic" => panic!("on purpose"),
        "abort" => std::process::abort(),
        _ => std::thread::sleep(Duration::from_secs(60)),
    }
}

fn ends(way: &str) {
    let up = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("leaves-{way}/deep/up"));
    let _ = std::fs::remove_file(&up);
    let mut program = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "the_program_that_ends"])
        .env(WAY, way)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    // its own, and the one of the bus
    let bases = ["", "-bus"].map(|copy| std::env::temp_dir().join(format!("kt-{}{copy}", program.id())));
    let deadline = Instant::now() + Duration::from_secs(30);
    while !up.exists() {
        assert!(Instant::now() < deadline, "{way}: it never began");
        std::thread::sleep(Duration::from_millis(5));
    }
    if way == "kill" {
        assert!(
            bases[0].is_dir() && bases[1].join("bus-0").is_dir(),
            "its folders were there"
        );
        program.kill().unwrap();
    }
    assert_eq!(program.wait().unwrap().success(), way == "well");
    let deadline = Instant::now() + Duration::from_secs(5);
    while bases.iter().any(|base| base.exists()) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    for base in &bases {
        assert!(!base.exists(), "{way}: {base:?} was left");
    }
    // what the link led to stays, to be looked at
    assert!(up.is_file());
}

#[test]
fn nothing_is_left_by_a_program_that_ends_well() {
    ends("well");
}

#[test]
fn nothing_is_left_by_a_test_that_fails() {
    ends("panic");
}

#[test]
fn nothing_is_left_by_a_program_that_aborts() {
    ends("abort");
}

#[test]
fn nothing_is_left_by_a_program_that_is_killed() {
    ends("kill");
}

/// A name that is taken, by a folder or by a link to one, is not used: nothing is written there.
#[test]
fn a_folder_that_is_there_already_is_refused() {
    let dir = short_dir::fresh("taken");
    let (folder, link) = (dir.join("folder"), dir.join("link"));
    short_dir::create(&folder);
    std::os::unix::fs::symlink(&folder, &link).unwrap();
    for taken in [&folder, &link] {
        let refused = std::panic::catch_unwind(|| short_dir::create(taken)).unwrap_err();
        let said = refused.downcast_ref::<String>().unwrap();
        assert!(
            said.contains("own folder") && said.contains("delete it"),
            "{said}"
        );
    }
}

#[test]
#[should_panic(expected = "a socket in it could pass the 107 that its path holds")]
fn a_folder_too_deep_for_a_socket_says_so() {
    short_dir::short(&Path::new("/tmp").join(LONG));
}

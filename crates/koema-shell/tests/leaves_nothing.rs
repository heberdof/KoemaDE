//! What a test program puts in the system's temporary folder and in Cargo's is gone with it, by any exit; and
//! two of them at the same time do not touch each other's.

mod private_bus;
mod short_dir;

use std::{
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const WAY: &str = "KOEMA_TEST_LEAVES";
const UP: &str = "KOEMA_TEST_LEAVES_UP";
const BOTH: &str = "KOEMA_TEST_LEAVES_BOTH";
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
    let large = [&deep, &bus.files].map(|folder| folder.canonicalize().unwrap().display().to_string());
    // closed to writing, as by a test of a disk that refuses
    std::fs::set_permissions(&deep, PermissionsExt::from_mode(0o555)).unwrap();
    let up = PathBuf::from(std::env::var_os(UP).unwrap());
    std::fs::write(up.with_extension("new"), large.join("\n")).unwrap();
    std::fs::rename(up.with_extension("new"), up).unwrap();
    match way.as_str() {
        "well" => {}
        "panic" => panic!("on purpose"),
        "abort" => std::process::abort(),
        _ => std::thread::sleep(Duration::from_secs(60)),
    }
}

fn ends(way: &str) {
    let up = short_dir::fresh(way).join("up");
    let mut program = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "the_program_that_ends"])
        .env(WAY, way)
        .env(UP, &up)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    // its own, and the one of the bus
    let mut bases =
        Vec::from(["", "-bus"].map(|copy| std::env::temp_dir().join(format!("kt-{}{copy}", program.id()))));
    let deadline = Instant::now() + Duration::from_secs(30);
    while !up.exists() {
        assert!(Instant::now() < deadline, "{way}: it never began");
        std::thread::sleep(Duration::from_millis(5));
    }
    for large in std::fs::read_to_string(&up).unwrap().lines() {
        let own = Path::new(large)
            .ancestors()
            .find(|folder| folder.parent() == Some(Path::new(env!("CARGO_TARGET_TMPDIR"))));
        bases.push(own.expect("in Cargo's test directory").to_owned());
    }
    if way == "kill" {
        assert!(
            bases[1].join("bus-0").is_dir() && bases.iter().all(|base| base.is_dir()),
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
}

/// The same test program run twice at once, from one build folder: each asks for the same names and still
/// finds what it wrote once the other has written its own.
#[test]
fn two_of_one_program_at_the_same_time_do_not_share_a_folder() {
    let both = short_dir::fresh("both");
    let mut programs = [(); 2].map(|()| {
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "one_of_two"])
            .env(BOTH, &both)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    });
    let kept = programs.each_mut().map(|program| program.wait().unwrap().success());
    assert_eq!(kept, [true, true]);
}

/// Not a test of anything when the one above did not start it.
#[test]
fn one_of_two() {
    let Ok(both) = std::env::var(BOTH) else {
        return;
    };
    let me = std::process::id().to_string();
    let mine = short_dir::folder("one-of-two").join("mine");
    std::fs::write(&mine, &me).unwrap();
    let bus = private_bus::Bus::start("one-of-two").files.join("mine");
    std::fs::write(&bus, &me).unwrap();
    std::fs::write(Path::new(&both).join(&me), "").unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while std::fs::read_dir(&both).unwrap().count() < 2 {
        assert!(Instant::now() < deadline, "the other never came");
        std::thread::sleep(Duration::from_millis(5));
    }
    for mine in [mine, bus] {
        assert_eq!(std::fs::read_to_string(&mine).ok().as_ref(), Some(&me), "{mine:?}");
    }
}

/// Whoever was given the first one goes on writing there.
#[test]
fn a_name_asked_for_again_is_another_folder_and_the_first_keeps_what_is_in_it() {
    let first = short_dir::folder("twice");
    std::fs::write(first.join("note"), "kept").unwrap();
    let second = short_dir::folder("twice");
    assert_ne!(first, second);
    assert_eq!(std::fs::read_dir(&second).unwrap().count(), 0, "it is a new one");
    assert_eq!(std::fs::read_to_string(first.join("note")).unwrap(), "kept");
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

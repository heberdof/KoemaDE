//! A short folder in the system's temporary one for what a test program leaves there, its sockets first:
//! a socket's path holds 107 bytes, and Cargo's build folder can be deeper than that. It goes with the
//! program, by any exit: a shell waits for the end of a pipe that only the program holds, and removes it,
//! links and not what they lead to. If that shell is killed too the folder stays, and nobody removes it by
//! itself: `kt-<number>…` with no process of that number is free to be deleted by hand.

#![allow(dead_code)] // no test program uses all of it

use std::{
    os::unix::{fs::DirBuilderExt as _, process::CommandExt as _},
    path::{Path, PathBuf},
    process::{ChildStdin, Command, Stdio},
    sync::OnceLock,
};

const PREFIX: &str = "kt-";
/// What a socket's path holds, and what of it is left for the socket's own name.
const LONGEST: usize = 107;
const NAME: usize = 24;

/// This program's folder, `kt-<its number>`. A program may have more than one copy of this module, each
/// with a folder of its own: the one inside `private_bus` has `kt-<number>-bus`.
#[allow(clippy::zombie_processes)] // it ends after this program
pub fn base() -> &'static Path {
    static BASE: OnceLock<(PathBuf, ChildStdin)> = OnceLock::new();
    &BASE
        .get_or_init(|| {
            let inside: Vec<&str> = module_path!().split("::").collect();
            let copy = match inside[..] {
                [_, .., parent, _] => format!("-{}", parent.trim_start_matches("private_")),
                _ => String::new(),
            };
            let base = std::env::temp_dir().join(format!("{PREFIX}{}{copy}", std::process::id()));
            short(&base);
            create(&base);
            // by its whole path: a test may change `PATH`
            let mut waits = Command::new("/bin/sh")
                .arg("-c")
                // the services of the test may still be ending, and write there
                .arg(
                    "read -r _; for _ in 1 2 3 4 5; do \
                     /usr/bin/rm -rf --one-file-system -- \"$0\" && exit; /usr/bin/sleep 0.2; done",
                )
                .arg(&base)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                // not ended with the program from the keyboard
                .process_group(0)
                .spawn()
                .unwrap();
            let pipe = waits.stdin.take().unwrap();
            (base, pipe)
        })
        .0
}

/// Makes the folder `base`, or fails if anything has that name, a link too: only what this program made is
/// written to and removed.
pub fn create(base: &Path) {
    if let Err(error) = std::fs::DirBuilder::new().mode(0o700).create(base) {
        panic!(
            "the test's own folder {base:?} could not be made ({error}): if an old run left it and no program \
             has that number, delete it"
        );
    }
}

/// The folder `name` of Cargo's test directory, made anew, by a short path: a link to it in [`base`], so
/// that what is in it stays to be looked at. Only for the tests in a `tests` folder.
pub fn folder(name: &str) -> PathBuf {
    // not `env!`: the tests in `src` include this module too, and Cargo does not set it for them
    let cargos: Option<&str> = option_env!("CARGO_TARGET_TMPDIR");
    let cargos = cargos.expect("Cargo sets it for the tests in `tests`");
    let folder = Path::new(cargos).join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&folder)
        .unwrap();
    link(&folder, name)
}

/// A short path to `folder`, whose last part is `name`.
pub fn link(folder: &Path, name: &str) -> PathBuf {
    let link = base().join(name);
    short(&link);
    let _ = std::fs::remove_file(&link);
    std::os::unix::fs::symlink(folder, &link).unwrap();
    link
}

/// A real folder of its own in [`base`], empty, `what` with a number.
pub fn fresh(what: &str) -> PathBuf {
    for number in 0.. {
        let folder = base().join(format!("{what}-{number}"));
        match std::fs::DirBuilder::new().mode(0o700).create(&folder) {
            Ok(()) => {
                short(&folder);
                return folder;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => panic!("{folder:?}: {error}"),
        }
    }
    unreachable!()
}

/// Fails, saying so, if a socket in `folder` could have a path that is too long.
pub fn short(folder: &Path) {
    let length = folder.as_os_str().len();
    assert!(
        length + 1 + NAME <= LONGEST,
        "the path {folder:?} has {length} bytes, and a socket in it could pass the {LONGEST} that its path holds: \
          the test's name or TMPDIR is too long"
    );
}

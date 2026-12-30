//! A short folder in the system's temporary one for what a test program leaves there, its sockets first:
//! a socket's path holds 107 bytes, and Cargo's build folder can be deeper than that. What may be large is
//! in a folder of the program's own in Cargo's test directory, by a link in the short one. Both go with the
//! program, by any exit: a shell waits for the end of a pipe that only the program holds, and removes them.
//! If that shell is killed too they stay, and nobody removes them by itself: `kt-<number>…` with no process
//! of that number is free to be deleted by hand.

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
pub fn base() -> &'static Path {
    &own().0
}

/// [`base`], and this program's folder in Cargo's test directory, if Cargo says where that is.
#[allow(clippy::zombie_processes)] // it ends after this program
fn own() -> &'static (PathBuf, Option<PathBuf>, ChildStdin) {
    static OWN: OnceLock<(PathBuf, Option<PathBuf>, ChildStdin)> = OnceLock::new();
    OWN.get_or_init(|| {
            let inside: Vec<&str> = module_path!().split("::").collect();
            let copy = match inside[..] {
                [_, .., parent, _] => format!("-{}", parent.trim_start_matches("private_")),
                _ => String::new(),
            };
            let name = format!("{PREFIX}{}{copy}", std::process::id());
            let base = std::env::temp_dir().join(&name);
            short(&base);
            create(&base);
            // not `env!`: the tests in `src` include this module too, and Cargo does not set it for them
            let cargos: Option<&str> = option_env!("CARGO_TARGET_TMPDIR");
            // a new one whatever is there: it is left by a power cut, or of a container's process of this number
            let large = cargos.map(|cargos| new_in(Path::new(cargos), &name).0);
            // by its whole path: a test may change `PATH`
            let mut waits = Command::new("/bin/sh")
                .arg("-c")
                // the services of the test may still be ending, and write there; a test may have closed
                // a folder to writing
                .arg(
                    "read -r _; for _ in 1 2 3 4 5; do /usr/bin/chmod -R u+rwx -- \"$@\"; \
                     /usr/bin/rm -rf --one-file-system -- \"$@\" && exit; /usr/bin/sleep 0.2; done",
                )
                .arg("sh")
                .arg(&base)
                .args(&large)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                // not ended with the program from the keyboard
                .process_group(0)
                .spawn()
                .unwrap();
            let pipe = waits.stdin.take().unwrap();
            (base, large, pipe)
        })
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

/// A new folder `name` on the disk, in this program's own in Cargo's test directory, by a short path: a link
/// to it in [`base`]. Asked for again, the name gets a number. Only for the tests in a `tests` folder.
pub fn folder(name: &str) -> PathBuf {
    let large = own().1.as_ref().expect("Cargo sets it for the tests in `tests`");
    let (folder, name) = new_in(large, name);
    link(&folder, &name)
}

/// A folder made now in `parent`, called `name` or, if that is taken, `name` with a number; and what it is
/// called.
fn new_in(parent: &Path, name: &str) -> (PathBuf, String) {
    std::fs::create_dir_all(parent).unwrap();
    for number in 0.. {
        let called = match number {
            0 => name.to_owned(),
            _ => format!("{name}-{number}"),
        };
        let folder = parent.join(&called);
        match std::fs::DirBuilder::new().mode(0o700).create(&folder) {
            Ok(()) => return (folder, called),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => panic!("{folder:?}: {error}"),
        }
    }
    unreachable!()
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

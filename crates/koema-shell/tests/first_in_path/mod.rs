//! That a program is the system's, whatever is put first in the `PATH`. Neither a fake nor the real
//! program is started: the shell's `command -v` only names the file.

use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
    process::Command,
};

#[path = "../executable_file/mod.rs"]
mod executable_file;

/// Fails if `program` is anything but `/usr/bin/name`, as when a fake `name`, first in the `PATH`,
/// is what starting it would run.
pub fn a_fake_is_not_chosen(name: &str, program: &OsStr) {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("first-in-path-{name}"));
    std::fs::create_dir_all(&dir).unwrap();
    let fake = dir.join(name);
    executable_file::write_executable(&fake, "#!/bin/sh\nexit 1\n");
    let output = Command::new("/bin/sh")
        .env("PATH", format!("{}:/usr/bin", dir.display()))
        .args(["-c", r#"command -v "$0""#, name])
        .output()
        .unwrap();
    let chosen = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim_end());
    // the danger is real: starting the bare name runs the fake. It says nothing of `program`
    assert_eq!(chosen, fake, "a bare name finds the fake");
    // this one decides: a full path is never looked for in the `PATH`, and it is the system's
    assert_eq!(
        program,
        OsStr::new(&format!("/usr/bin/{name}")),
        "the fake {name} could be chosen"
    );
}

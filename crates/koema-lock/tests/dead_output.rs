//! Both outputs dead (every write to `/dev/full` fails): what the program itself says is dropped.

use std::process::{Command, Stdio};

/// An option is refused before PAM or the compositor is asked anything; no environment, so this
/// could reach neither.
#[test]
fn a_refusal_that_cannot_be_written_still_exits_as_one() {
    let full = || Stdio::from(std::fs::File::options().write(true).open("/dev/full").unwrap());
    let status = Command::new(env!("CARGO_BIN_EXE_koema-lock"))
        .arg("--no-such-option")
        .env_clear()
        .stdout(full())
        .stderr(full())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(2));
}

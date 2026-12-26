//! Both outputs dead (every write to `/dev/full` fails): what the login screen says is dropped,
//! and it goes on.

use std::process::{Command, Stdio};

#[test]
fn what_cannot_be_written_brings_nothing_down() {
    let full = || Stdio::from(std::fs::File::options().write(true).open("/dev/full").unwrap());
    // a `println!` and, for an option there is not, an `eprintln!`: neither starts a screen
    for (option, code) in [("--help", 0), ("--no-such-option", 2)] {
        let status = Command::new(env!("CARGO_BIN_EXE_koema-login"))
            .arg(option)
            .env_clear()
            .stdout(full())
            .stderr(full())
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(code), "{option}");
    }
}

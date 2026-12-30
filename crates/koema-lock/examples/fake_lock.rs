//! The lock screen with a FAKE check, for the tests only (`tests/with_koema_comp.rs`): not installed,
//! not packaged, and no part of the `koema-lock` binary, whose only check is PAM's. The password
//! `certa123` unlocks; `travada` is refused with what `pam_faillock` says of a locked account;
//! any other is refused, `demorada` after a while, as PAM does. With a file `no-password` in the
//! runtime folder the account has none, and whatever comes unlocks, as PAM does then. Each check is a line of the log, without
//! the password. It never asks the PAM of the machine it runs on.

#[link(name = "gtk4-layer-shell")]
unsafe extern "C" {}

use std::{io::Write as _, sync::Arc};

use koema_lock::{
    authenticator::{Authenticator, Password, Verdict},
    ui,
};

struct Fake;

impl Authenticator for Fake {
    fn check(&self, _user: &str, password: Password) -> Verdict {
        // a test hands it a stderr that cannot be written
        let _ = writeln!(std::io::stderr(), "fake_lock: a check");
        if password.as_bytes() == b"demorada" {
            std::thread::sleep(std::time::Duration::from_millis(1500));
        }
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").expect("the test's folder");
        let no_password = std::path::Path::new(&runtime).join("no-password").exists();
        let granted = no_password || password.as_bytes() == b"certa123";
        let said = if password.as_bytes() == b"travada" {
            vec![
                "The account is locked due to 3 failed logins.".to_owned(),
                "(15 minutes left to unlock)".to_owned(),
            ]
        } else {
            Vec::new()
        };
        Verdict {
            granted,
            said,
            failure: if granted {
                String::new()
            } else {
                "pam_authenticate: AUTH_ERR".to_owned()
            },
        }
    }
}

fn main() -> gtk4::glib::ExitCode {
    ui::run(Arc::new(Fake))
}

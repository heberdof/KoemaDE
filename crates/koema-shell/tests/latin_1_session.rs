//! PAM's messages, from its own catalogue, in a session whose locale is not in UTF-8. Alone in its
//! program: the locale is the whole process's.

use std::path::Path;
use std::process::Command;

use gettextrs::{LocaleCategory, bindtextdomain, setlocale};
use koema_shell::polkit::pam_text;

#[test]
fn what_pam_says_comes_whole_in_a_latin_1_session() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pam-latin-1");
    let _ = std::fs::remove_dir_all(&dir);
    let messages = dir.join("pt_BR/LC_MESSAGES");
    std::fs::create_dir_all(&messages).unwrap();
    let po = "msgid \"\"\nmsgstr \"Content-Type: text/plain; charset=UTF-8\\n\"\n\nmsgid \"Permission denied\"\nmsgstr \"Permissão negada\"\n";
    std::fs::write(dir.join("x.po"), po).unwrap();
    // glibc looks for the locale by its name with the charset normalized
    let made = |program: &str, of: &[&str]| {
        let done = Command::new(program).current_dir(&dir).args(of).output();
        done.is_ok_and(|output| output.status.success())
    };
    if !made("msgfmt", &["-o", "pt_BR/LC_MESSAGES/Linux-PAM.mo", "x.po"])
        || !made(
            "localedef",
            &["-i", "pt_BR", "-f", "ISO-8859-1", "./pt_BR.iso88591"],
        )
    {
        let missing = "msgfmt or localedef could not make the catalogue and the locale";
        assert!(std::env::var_os("KOEMA_ARCH_CONTAINER").is_none(), "{missing}");
        eprintln!("skipped: {missing}");
        return;
    }
    // SAFETY: this test program has no other test and starts no thread of its own
    unsafe {
        std::env::set_var("LOCPATH", &dir);
        std::env::remove_var("LANGUAGE");
        assert!(setlocale(LocaleCategory::LcAll, "pt_BR.ISO-8859-1").is_some());
    }
    bindtextdomain("Linux-PAM", &dir).unwrap();

    assert_eq!(pam_text("Permission denied"), "Permissão negada");
}

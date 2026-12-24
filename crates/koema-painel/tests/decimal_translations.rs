//! The decimal mark of the Painel's numbers in the three languages, read from the catalogues as
//! `scripts/po.sh mo` compiles them. Its own test program: the language is the process's. Without
//! GNU gettext's tools, or the `en_US.UTF-8` locale GNU gettext needs to look at `LANGUAGE`, it
//! says so and passes.

use std::{path::PathBuf, process::Command};

use gettextrs::{LocaleCategory, bind_textdomain_codeset, bindtextdomain, setlocale, textdomain};
use koema_painel::monitors::{refresh_label, scale_label};
use koema_shell::updates::size_text;

#[test]
fn the_decimal_mark_follows_the_language() {
    let root = env!("CARGO_MANIFEST_DIR").to_owned() + "/../..";
    let mo = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("decimal-mo");
    let _ = std::fs::remove_dir_all(&mo);
    match Command::new("sh")
        .arg(format!("{root}/scripts/po.sh"))
        .arg("mo")
        .arg(&mo)
        .output()
    {
        Ok(output) if output.status.success() => {}
        other => {
            eprintln!("skipped: the catalogues could not be compiled ({other:?})");
            return;
        }
    }
    // SAFETY: this test program has no other test and starts no thread of its own
    if unsafe { setlocale(LocaleCategory::LcAll, "en_US.UTF-8") }.is_none() {
        eprintln!("skipped: the en_US.UTF-8 locale is not on this machine");
        return;
    }
    bindtextdomain("koema-painel", mo.to_str().unwrap()).unwrap();
    bind_textdomain_codeset("koema-painel", "UTF-8").unwrap();
    textdomain("koema-painel").unwrap();

    let say = |language: &str| {
        // SAFETY: as above
        unsafe { std::env::set_var("LANGUAGE", language) };
        // GNU gettext looks at the language again when the locale changes
        unsafe { setlocale(LocaleCategory::LcAll, "C") };
        unsafe { setlocale(LocaleCategory::LcAll, "en_US.UTF-8") };
        [
            size_text(4_100_000_000),
            size_text(8_900),
            refresh_label(74_994),
            scale_label(Some(1.25)),
        ]
    };

    assert_eq!(say("pt_BR"), ["4,1 GB", "8,9 kB", "74,994 Hz", "1,25×"]);
    assert_eq!(say("es"), ["4,1 GB", "8,9 kB", "74,994 Hz", "1,25×"]);
    assert_eq!(say("en"), ["4.1 GB", "8.9 kB", "74.994 Hz", "1.25×"]);
}

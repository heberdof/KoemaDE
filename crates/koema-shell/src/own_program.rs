//! The KoemaDE's programs that another of its programs starts, by the rule of
//! [`koema_config::own_program`], as the command line of an app.

use std::path::{Path, PathBuf};

/// The program `name` for the running program; in the tests' build the one of the folder
/// `KOEMA_PROGRAMS` names, if it names one, there or not.
pub fn own_program(name: &str) -> PathBuf {
    match crate::test_var!("KOEMA_PROGRAMS") {
        Some(dir) => Path::new(&dir).join(name),
        None => koema_config::own_program::own_program(name),
    }
}

/// `program` as the first word of an app's command line (`Exec=`), quoted where it has to be: a build
/// folder can be anywhere.
// shortcut: the Controle parental does not find the program of a quoted word with spaces; only a build
// folder can have them, the installed ones never do
pub fn word(program: &Path) -> String {
    let text = program.to_string_lossy().replace('%', "%%");
    if text
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c))
    {
        return text;
    }
    gtk4::glib::shell_quote(text).to_string_lossy().into_owned()
}

/// The command line that starts the program `name` with `arguments`.
pub fn command(name: &str, arguments: &str) -> String {
    format!("{} {arguments}", word(&own_program(name)))
}

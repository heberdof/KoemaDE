//! The KoemaDE's programs that another of its programs starts (the compositor, the lock screen, the
//! Painel de Configurações, the Loja, the one that opens an AppImage). They are never looked for in
//! the `PATH`: another program with the name, put first there, would stand for one that asks for
//! passwords.

use std::path::{Path, PathBuf};

/// The program `name`: the one beside `exe`, the running program, as after `cargo build`, else where
/// the packages put it, as when the running program cannot tell where it is (`None`).
pub fn beside_or_installed(exe: Option<&Path>, name: &str) -> PathBuf {
    exe.map(|exe| exe.with_file_name(name))
        .filter(|sibling| sibling.is_absolute() && sibling.is_file())
        .unwrap_or_else(|| Path::new("/usr/bin").join(name))
}

/// The program `name` for the running program.
pub fn own_program(name: &str) -> PathBuf {
    beside_or_installed(std::env::current_exe().ok().as_deref(), name)
}

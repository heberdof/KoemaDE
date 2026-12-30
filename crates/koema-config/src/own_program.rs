//! The KoemaDE's programs that another of its programs starts (the compositor, the lock screen, the
//! Painel de Configurações, the Loja, the one that opens an AppImage). They are never looked for in
//! the `PATH`: another program with the name, put first there, would stand for one that asks for
//! passwords. And whether a process already running is a program that one of them trusts.

use std::{
    fs::{File, OpenOptions, metadata, read_link, read_to_string},
    os::{
        fd::AsRawFd,
        unix::{
            ffi::OsStrExt,
            fs::{MetadataExt, OpenOptionsExt},
        },
    },
    path::{Path, PathBuf},
};

/// Linux's `O_PATH`: to ask about a file without reading it.
// shortcut: the number of x86, ARM and RISC-V, look it up again for another processor
const O_PATH: i32 = 0o10_000_000;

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

/// Whether the process `pid` runs the program installed at `path`, or ran it before an update put another
/// file in its place, and in the same mount namespace as this process, without which a path says nothing:
/// what a program is asked before it is trusted. What cannot be read is refused.
pub fn runs(pid: u32, path: impl AsRef<Path>) -> bool {
    running(pid, path.as_ref(), true).unwrap_or(false)
}

/// As [`runs`], in whatever mount namespace: not to trust a program with anything. For the keyring's keeper of ssh
/// keys, to which a system may give files of its own (KoemaOS does, in its unit), and so a namespace, and which is
/// known only to choose the language of a question.
pub fn runs_in_any_namespace(pid: u32, path: impl AsRef<Path>) -> bool {
    running(pid, path.as_ref(), false).unwrap_or(false)
}

fn running(pid: u32, path: &Path, ask_namespace: bool) -> std::io::Result<bool> {
    let same = |a: std::fs::Metadata, b: std::fs::Metadata| (a.dev(), a.ino()) == (b.dev(), b.ino());
    // the process is opened once: another that gets its number later does not answer for it
    let process = File::open(format!("/proc/{pid}"))?;
    let of_the_process = format!("/proc/self/fd/{}", process.as_raw_fd());
    // so is its file, as the process may start another program meanwhile. The names are counted before the
    // name is read, as a file could be removed in between; and the namespace is looked at after the file, so
    // that the answer holds for it too
    let file: File = OpenOptions::new()
        .read(true)
        .custom_flags(O_PATH)
        .open(format!("{of_the_process}/exe"))?;
    let names = file.metadata()?.nlink();
    let name = read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))?;
    let same_file = metadata(path).is_ok_and(|installed| file.metadata().is_ok_and(|file| same(file, installed)));
    let same_namespace = match ask_namespace {
        // the file's own mount too: a process of this namespace can run a file of another, through `/proc`
        true => Some(
            same(metadata(format!("{of_the_process}/ns/mnt"))?, metadata("/proc/self/ns/mnt")?)
                && in_a_mount_of_ours(&file)?,
        ),
        false => None,
    };
    Ok(is_the_program(path, &name, names, same_file, same_namespace))
}

/// Whether `file` is in a mount of this process's namespace.
fn in_a_mount_of_ours(file: &File) -> std::io::Result<bool> {
    let about = read_to_string(format!("/proc/self/fdinfo/{}", file.as_raw_fd()))?;
    let mount = about.lines().find_map(|line| line.strip_prefix("mnt_id:")).map(str::trim);
    let ours = read_to_string("/proc/self/mountinfo")?;
    Ok(mount.is_some_and(|mount| ours.lines().any(|line| line.split(' ').next() == Some(mount))))
}

/// Whether a running file is the program installed at `path`: the kernel calls it `name`, it has `names`
/// links left, it is or not the very file installed (`same_file`), and its process and its mount are or not of
/// the same mount namespace as this one (`same_namespace`; `None` when that is not asked, see
/// [`runs_in_any_namespace`]).
///
/// A file replaced or removed has " (deleted)" after its name. That is only text, which a file may have in
/// its name, so it counts only with no link left; there is then no installed file to compare it with, and
/// the name, the count and the namespace are all there is.
fn is_the_program(path: &Path, name: &Path, names: u64, same_file: bool, same_namespace: Option<bool>) -> bool {
    let replaced = || name.as_os_str().as_bytes().strip_suffix(b" (deleted)") == Some(path.as_os_str().as_bytes());
    same_namespace != Some(false) && if name == path { same_file } else { names == 0 && replaced() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_installed_file_or_the_one_it_replaced_in_the_same_namespace_is_the_program() {
        let (path, deleted) = ("/usr/lib/program", "/usr/lib/program (deleted)");
        let twice = "/usr/lib/program (deleted) (deleted)";
        // the name, the links left, the same file; in the same namespace, or where that is not asked
        let accepted = [(path, 1, true), (path, 2, true), (deleted, 0, false)];
        for name in [path, deleted, twice, "/usr/lib/other", "/usr/lib/other (deleted)", ""] {
            for names in [0, 1, 2] {
                for same_file in [false, true] {
                    for same_namespace in [Some(false), Some(true), None] {
                        let facts = (name, names, same_file, same_namespace);
                        // these two cannot be: a file with no link left has the mark, and is not installed
                        if names == 0 && (name == path || same_file) {
                            continue;
                        }
                        let is = is_the_program(Path::new(path), Path::new(name), names, same_file, same_namespace);
                        let known = accepted.contains(&(name, names, same_file));
                        assert_eq!(is, known && same_namespace != Some(false), "{facts:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_process_is_its_own_program_and_one_that_is_not_there_is_refused() {
        let exe = std::env::current_exe().unwrap();
        assert!(runs(std::process::id(), &exe));
        assert!(!runs(std::process::id(), "/usr/bin/env"));
        assert!(!runs(u32::MAX, &exe) && !runs_in_any_namespace(u32::MAX, &exe));
    }
}

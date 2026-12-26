//! `koema-hw`: prints the machine's video, network, sound, Bluetooth and camera devices, and any
//! device with no driver, with what each one needs. `koema-hw instalar` installs it; `koema-hw
//! conferir` checks that the next boot has it. `koema-hw steam`
//! installs Steam with the 32-bit driver of the machine.

#[cfg(test)]
#[path = "../../koema-shell/tests/short_dir/mod.rs"]
mod short_dir;

use std::{
    path::Path,
    process::{Command, ExitCode, Stdio},
};

use gettextrs::gettext;
use koema_hw::Names;

const TEXT_DOMAIN: &str = "koema-hw";
const LOCALE_DIR: &str = "/usr/share/locale";

/// Whether a child keeps this variable of the caller: the language of what it prints, the terminal,
/// and the proxies of pacman's downloads.
fn passes(name: &str) -> bool {
    matches!(name, "LANG" | "LANGUAGE" | "TERM")
        || name.starts_with("LC_")
        || ["http_proxy", "https_proxy", "ftp_proxy", "all_proxy", "no_proxy"]
            .iter()
            .any(|proxy| name.eq_ignore_ascii_case(proxy))
}

/// The system's own `program` (pacman, mkinitcpio, modprobe...), started by its full path: this runs as
/// root, and the environment may be the one of who called it, so the child gets only what [`passes`].
fn system(program: &str) -> Command {
    let mut command = Command::new(Path::new("/usr/bin").join(program));
    // these are scripts too, which look for their own tools by name
    command
        .env_clear()
        .envs(std::env::vars_os().filter(|(name, _)| name.to_str().is_some_and(passes)))
        .env("PATH", "/usr/bin")
        .env("HOME", "/root");
    // the word `instalar` says to pacman's hook. Not in `passes`: compared there, the compiler cuts
    // the name in pieces, and the check of the names in the built program refuses them
    if let Some(value) = std::env::var_os("KOEMA_HW_INSTALANDO") {
        command.env("KOEMA_HW_INSTALANDO", value);
    }
    command
}

/// Where a virtual machine's proofs put a made-up `/sys`: `/run` is root's, so only root makes it.
const STAND_IN: &str = "/run/koema-hw-sys";

/// The folder to read in the place of `default`: what the caller's variable asks for, the tests' way;
/// never as root, whose caller's environment decides nothing.
fn folder(root: bool, asked: Option<String>, default: &str) -> String {
    asked.filter(|_| !root).unwrap_or_else(|| default.to_owned())
}

/// The `/sys` to read. As root, `stand_in` if it is `owner`'s own folder.
fn sys_folder(root: bool, asked: Option<String>, stand_in: &str, owner: u32) -> String {
    use std::os::unix::fs::MetadataExt;
    // not followed: a link is not the folder
    let trusted = std::fs::symlink_metadata(stand_in)
        .is_ok_and(|meta| meta.is_dir() && meta.uid() == owner && meta.mode() & 0o022 == 0);
    if root && trusted {
        return stand_in.to_owned();
    }
    folder(root, asked, "/sys")
}

/// Whether a module of the running kernel matches `modalias` (kmod's `modprobe`). Without
/// `modprobe`, or without the modules of the running kernel, nothing can be said, and the device
/// counts as served.
fn claimed(modalias: &str) -> bool {
    // after a kernel update and before the restart, the running kernel's modules are gone from
    // the disk: nothing can be said then either
    let release = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    // `KOEMA_HW_MODULES`: another folder in the place of /usr/lib/modules, for the tests, not as root
    let asked = std::env::var("KOEMA_HW_MODULES").ok();
    let modules = folder(is_root(), asked, "/usr/lib/modules");
    if !Path::new(&modules)
        .join(release.trim())
        .join("modules.alias")
        .exists()
    {
        return true;
    }
    let status = system("modprobe")
        .args(["--resolve-alias", "--quiet", "--", modalias])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    status.map_or(true, |status| status.success())
}

struct Real;

impl koema_hw::apply::System for Real {
    fn query(&self, program: &str, args: &[&str]) -> (bool, String) {
        match system(program)
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        {
            Ok(output) => (
                output.status.success(),
                String::from_utf8_lossy(&output.stdout).into_owned(),
            ),
            Err(_) => (false, String::new()),
        }
    }

    fn run(&self, program: &str, args: &[&str]) -> bool {
        system(program)
            .args(args)
            .status()
            .is_ok_and(|status| status.success())
    }
}

fn is_root() -> bool {
    use std::os::unix::fs::MetadataExt;
    // the owner of /proc/self is the user the program runs as
    std::fs::metadata("/proc/self").is_ok_and(|meta| meta.uid() == 0)
}

fn main() -> ExitCode {
    // SAFETY: the first thing `main` does; no other thread exists.
    unsafe {
        gettextrs::setlocale(gettextrs::LocaleCategory::LcAll, "");
        koema_config::language::init_installed(TEXT_DOMAIN, LOCALE_DIR);
    }
    let usage = || {
        eprintln!(
            "{}",
            gettext("uso: koema-hw [instalar [--pacotes PASTA] | conferir | steam]")
        );
        ExitCode::from(2)
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    // `KOEMA_HW_SYS`, `KOEMA_HW_IDS`: other folders in the place of /sys and of hwdata's lists,
    // for the tests and to read a saved tree. As root neither is read: the path of a card the machine
    // does not have is tried with a made-up tree in [`STAND_IN`]
    let var = |name: &str| std::env::var(name).ok();
    let root = Path::new("/");
    // the unit koema-hw-inicio-ok.service, when Koema Comp says a frame reached the screen
    if args == ["inicio-ok"] {
        let command_line = std::fs::read_to_string("/proc/cmdline").unwrap_or_default();
        koema_hw::apply::screen_came_up(root, &Real, &command_line);
        return ExitCode::SUCCESS;
    }
    let sys = sys_folder(is_root(), var("KOEMA_HW_SYS"), STAND_IN, 0);
    let items = match koema_hw::devices(Path::new(&sys)) {
        Ok(devices) => koema_hw::plan(&devices, &claimed),
        Err(error) => {
            eprintln!("koema-hw: {sys}: {error}");
            return ExitCode::FAILURE;
        }
    };
    let mut notice = None;
    let outcome = match args.as_slice() {
        [] => {
            let ids = folder(is_root(), var("KOEMA_HW_IDS"), "/usr/share/hwdata");
            let names = Names::read(Path::new(&ids));
            print!("{}", koema_hw::report(&items, &names));
            return ExitCode::SUCCESS;
        }
        ["conferir"] => {
            // the all-clear is not the whole story of a second card with no driver
            notice = koema_hw::apply::without_580_notice(&Real, &items, None)
                .filter(|_| koema_hw::apply::has_current(&items));
            Some(koema_hw::apply::check(root, &Real, &items)).filter(|problems| !problems.is_empty())
        }
        // pacman's hook, after a kernel or the driver changed. Inside `koema-hw instalar` it keeps
        // quiet: the boot image is not remade yet, and `instalar` checks and marks at its end.
        ["conferir", "--gancho"] => {
            if std::env::var_os("KOEMA_HW_INSTALANDO").is_some() {
                return ExitCode::SUCCESS;
            }
            let problems = koema_hw::apply::after_transaction(root, &Real, &items);
            if problems.is_empty() {
                return ExitCode::SUCCESS;
            }
            for problem in problems {
                eprintln!("{problem}");
            }
            eprintln!(
                "{}",
                gettext(
                    "O próximo início vai entrar no vídeo seguro. Rode `koema-hw instalar` para consertar."
                )
            );
            return ExitCode::FAILURE;
        }
        ["steam"] => {
            if !is_root() {
                eprintln!(
                    "{}",
                    gettext("koema-hw steam precisa ser rodado como administrador (root).")
                );
                return ExitCode::FAILURE;
            }
            return match koema_hw::apply::steam(root, &Real, &items) {
                Ok(notice) => {
                    if let Some(notice) = notice {
                        println!("{notice}");
                    }
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::FAILURE
                }
            };
        }
        ["instalar"] | ["instalar", "--pacotes", _] => {
            if !is_root() {
                eprintln!(
                    "{}",
                    gettext("koema-hw instalar precisa ser rodado como administrador (root).")
                );
                return ExitCode::FAILURE;
            }
            // SAFETY: no other thread exists. pacman's hook, a child of this process, reads it.
            unsafe { std::env::set_var("KOEMA_HW_INSTALANDO", "1") };
            let folder = args.get(2).map(Path::new);
            match koema_hw::apply::install(root, &Real, &items, folder) {
                Ok(restart) => {
                    // the current card may lack its 32-bit libraries while the 580 one is told of
                    let said: Vec<String> = koema_hw::apply::without_580_notice(&Real, &items, folder)
                        .into_iter()
                        .chain(koema_hw::apply::without_32_notice(root, &Real, &items))
                        .chain(restart)
                        .collect();
                    notice = (!said.is_empty()).then(|| said.join("\n"));
                    None
                }
                Err(error) => Some(vec![error]),
            }
        }
        _ => return usage(),
    };
    match outcome {
        None => {
            // on the live system the all-clear would promise a boot image that does not exist
            println!(
                "{}",
                koema_hw::apply::without_boot_notice(root).unwrap_or_else(|| gettext(
                    "Tudo certo: o próximo boot tem o driver de cada dispositivo."
                ))
            );
            if let Some(notice) = notice {
                println!("{notice}");
            }
            ExitCode::SUCCESS
        }
        Some(problems) => {
            for problem in problems {
                eprintln!("{problem}");
            }
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
#[path = "../../koema-shell/tests/executable_file/mod.rs"]
mod executable_file;

#[cfg(test)]
mod tests {
    use super::{folder, sys_folder};
    use koema_hw::apply::System;

    /// Held by each test that changes this process's environment.
    static ENVIRONMENT: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// What is started gets the short list and nothing else of the caller's environment.
    #[test]
    fn a_child_gets_a_short_environment_and_nothing_else_of_the_callers() {
        let _guard = ENVIRONMENT
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let kept = [
            "LANG",
            "LANGUAGE",
            "LC_MESSAGES",
            "TERM",
            "KOEMA_HW_INSTALANDO",
            "http_proxy",
            "https_proxy",
            "ftp_proxy",
            "all_proxy",
            "no_proxy",
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "FTP_PROXY",
            "ALL_PROXY",
            "NO_PROXY",
        ];
        let left = [
            "BASH_ENV",
            "LD_LIBRARY_PATH",
            "MODPROBE_OPTIONS",
            "KOEMA_LOCALE_DIR",
            "LOCPATH",
            "MARIA",
        ];
        for name in kept.iter().chain(&left) {
            // SAFETY: the tests that read or change the environment hold the same lock
            unsafe { std::env::set_var(name, "from-the-caller") };
        }
        // SAFETY: as above
        unsafe { std::env::set_var("HOME", "/home/maria") };
        let (ran, told) = super::Real.query("env", &[]);
        assert!(ran);
        let mut told: Vec<&str> = told.lines().collect();
        told.sort_unstable();
        let mut expected: Vec<String> = kept
            .iter()
            .map(|name| format!("{name}=from-the-caller"))
            .collect();
        expected.extend(["PATH=/usr/bin".to_owned(), "HOME=/root".to_owned()]);
        // the other LC_ variables of whoever runs the tests pass too
        expected.extend(
            std::env::vars()
                .filter(|(n, _)| n.starts_with("LC_") && n != "LC_MESSAGES")
                .map(|(n, v)| format!("{n}={v}")),
        );
        expected.sort_unstable();
        assert_eq!(told, expected);
    }

    /// A program that is only in the `PATH` is not started, one of `/usr/bin` is.
    #[test]
    fn what_runs_as_root_is_never_looked_for_in_the_path() {
        let _guard = ENVIRONMENT
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let dir = crate::short_dir::base().join(format!("koema-hw-path-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        super::executable_file::write_executable(dir.join("koema-hw-fake"), "#!/bin/sh\necho ran\n");
        // SAFETY: the tests that read or change the environment hold the same lock
        unsafe { std::env::set_var("PATH", &dir) };
        // the trap works: by its bare name it would run
        assert!(
            std::process::Command::new("koema-hw-fake")
                .output()
                .is_ok_and(|o| o.stdout == b"ran\n")
        );
        assert_eq!(super::Real.query("koema-hw-fake", &[]), (false, String::new()));
        assert!(!super::Real.run("koema-hw-fake", &[]));
        // nor is what the program itself starts
        let told = super::Real.query("sh", &["-c", "echo $PATH; koema-hw-fake"]);
        assert_eq!(told, (false, "/usr/bin\n".to_owned()));
        assert!(super::Real.query("true", &[]).0 && super::Real.run("true", &[]));
        for tool in ["pacman", "mkinitcpio", "lsinitcpio", "grub-editenv", "modprobe"] {
            assert_eq!(
                super::system(tool).get_program(),
                format!("/usr/bin/{tool}").as_str()
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn as_root_the_variables_of_who_called_change_nothing_read() {
        let asked = || Some("/tmp/made-up".to_owned());
        assert_eq!(folder(true, asked(), "/usr/share/hwdata"), "/usr/share/hwdata");
        assert_eq!(folder(true, asked(), "/usr/lib/modules"), "/usr/lib/modules");
        assert_eq!(sys_folder(true, asked(), "/nowhere/at/all", 0), "/sys");
        // not root: as ever
        assert_eq!(folder(false, asked(), "/usr/lib/modules"), "/tmp/made-up");
        assert_eq!(folder(false, None, "/usr/lib/modules"), "/usr/lib/modules");
        assert_eq!(sys_folder(false, asked(), "/nowhere/at/all", 0), "/tmp/made-up");
        assert_eq!(sys_folder(false, None, "/nowhere/at/all", 0), "/sys");
    }

    /// The made-up `/sys` of a proof counts only as a folder of its owner's that nobody else writes.
    #[test]
    fn as_root_only_a_real_folder_of_roots_that_nobody_else_writes_stands_for_sys() {
        use std::{
            fs,
            os::unix::fs::{MetadataExt, PermissionsExt, symlink},
        };
        let dir = crate::short_dir::base().join(format!("koema-hw-stand-in-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let real = dir.join("real");
        fs::create_dir_all(&real).unwrap();
        // this user stands for root, whose folders cannot be made here
        let owner = fs::metadata(&real).unwrap().uid();
        let read = |path: &std::path::Path, owner: u32| sys_folder(true, None, path.to_str().unwrap(), owner);
        let mode = |mode| fs::set_permissions(&real, fs::Permissions::from_mode(mode)).unwrap();
        mode(0o755);
        assert_eq!(read(&real, owner), real.to_str().unwrap());
        assert_eq!(read(&real, owner + 1), "/sys", "another's");
        for open in [0o775, 0o757, 0o777] {
            mode(open);
            assert_eq!(read(&real, owner), "/sys", "{open:o}");
        }
        mode(0o755);
        let link = dir.join("link");
        symlink(&real, &link).unwrap();
        assert_eq!(read(&link, owner), "/sys", "a link to a folder that would do");
        let file = dir.join("file");
        fs::write(&file, "").unwrap();
        assert_eq!(read(&file, owner), "/sys", "a file");
        assert_eq!(read(&dir.join("missing"), owner), "/sys");
        fs::remove_dir_all(&dir).unwrap();
    }
}

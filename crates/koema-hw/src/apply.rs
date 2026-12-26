//! Putting the plan on the system: the packages, the NVIDIA modules in the boot image, and the
//! check that the next boot has a driver for every installed kernel.

use std::cell::Cell;
use std::{fs, path::Path};

use gettextrs::gettext;

use crate::{Driver, Item, drivers32_of_steam, nvidia::Branch, packages, packages32};

/// The commands of the system. The tests have their own: nothing here may reach the real `pacman`.
pub trait System {
    /// Runs it quietly: whether it succeeded, and what it printed.
    fn query(&self, program: &str, args: &[&str]) -> (bool, String);
    /// Runs it with the terminal, for the user to follow: whether it succeeded.
    fn run(&self, program: &str, args: &[&str]) -> bool;
}

/// The packages of every NVIDIA branch: the ones the plan does not want are removed first,
/// because the branches conflict with each other. The 32-bit libraries come first: they ask for
/// the very version of `nvidia-utils`, which cannot go while they stay.
const NVIDIA_PACKAGES: [&str; 6] = [
    "lib32-nvidia-utils",
    "lib32-nvidia-580xx-utils",
    "nvidia-open",
    "nvidia-utils",
    "nvidia-580xx-dkms",
    "nvidia-580xx-utils",
];

/// The drop-in that puts the NVIDIA modules in the boot image: the card is then ready before the
/// login screen starts, which otherwise may come up on the firmware's framebuffer.
pub const DROP_IN: &str = "etc/mkinitcpio.conf.d/60-koema-hw.conf";
const DROP_IN_TEXT: &str = "# Written by koema-hw: the NVIDIA modules in the boot image. Do not edit; `koema-hw instalar` rewrites it.\n\
                            MODULES+=(nvidia nvidia_modeset nvidia_uvm nvidia_drm)\n";

/// GRUB's environment, where the mark `koema_hw` lives (see packaging/koema-hw/11_koema-video-seguro).
pub const GRUBENV: &str = "boot/grub/grubenv";

/// Sets the mark GRUB reads at the next boot (`teste`, `seguro`), or clears it. A system with no
/// GRUB environment has no mark.
pub fn mark(root: &Path, system: &dyn System, value: Option<&str>) {
    let file = root.join(GRUBENV);
    if file.is_file() {
        let file = file.to_string_lossy();
        match value {
            Some(value) => system.run("grub-editenv", &[&file, "set", &format!("koema_hw={value}")]),
            None => system.run("grub-editenv", &[&file, "unset", "koema_hw"]),
        };
    }
}

/// After a transaction of pacman that touched a kernel or the driver: the check, and the mark for
/// the next boot. With a problem the next boot starts in the safe video; without, it is a trial.
/// Nothing is done on a machine with no proprietary NVIDIA driver in its plan.
pub fn after_transaction(root: &Path, system: &dyn System, items: &[Item]) -> Vec<String> {
    if !proprietary(items) {
        return Vec::new();
    }
    let plan = to_check(system, items);
    if !proprietary(&plan) {
        // no safe video for want of a driver that does not exist
        mark(root, system, None);
        return Vec::new();
    }
    let problems = check(root, system, &plan);
    mark(
        root,
        system,
        Some(if problems.is_empty() { "teste" } else { "seguro" }),
    );
    problems
}

/// A frame reached the screen: unless this boot is the safe video itself, the driver works and
/// the mark goes away.
pub fn screen_came_up(root: &Path, system: &dyn System, command_line: &str) {
    if !command_line
        .split_whitespace()
        .any(|word| word == "koema.video=seguro")
    {
        mark(root, system, None);
    }
}

fn proprietary(items: &[Item]) -> bool {
    items
        .iter()
        .any(|item| matches!(item.driver, Driver::Nvidia(Branch::Current | Branch::Legacy580)))
}

/// The installed kernels under `root`: (release, package), as `usr/lib/modules/<release>/pkgbase` says.
pub fn kernels(root: &Path) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(root.join("usr/lib/modules"))
        .into_iter()
        .flatten()
        .flatten()
    {
        if let Ok(package) = fs::read_to_string(entry.path().join("pkgbase")) {
            found.push((
                entry.file_name().to_string_lossy().into_owned(),
                package.trim().to_owned(),
            ));
        }
    }
    found.sort();
    found
}

/// Whether some installed kernel boots from `root`: its `boot/vmlinuz-<package>` is there. The live
/// system has none (its kernel is `usr/lib/modules/<release>/vmlinuz`, loaded from the medium):
/// there is no boot image to remake or to check.
pub fn boots(root: &Path) -> bool {
    kernels(root)
        .iter()
        .any(|(_, package)| root.join(format!("boot/vmlinuz-{package}")).is_file())
}

/// What `instalar` and `conferir` did not do on a system that does not boot from `root` (the live
/// system), to be said instead of the all-clear; nothing for an installed system.
pub fn without_boot_notice(root: &Path) -> Option<String> {
    (!boots(root)).then(|| {
        gettext(
            "Este sistema não tem kernel em /boot (é o sistema vivo?): a imagem de boot (mkinitcpio) não foi refeita nem conferida, e nenhuma marca de teste foi posta no GRUB. Os pacotes e os módulos estão instalados; `modprobe nvidia` já os carrega.",
        )
    })
}

/// Whether the package of this very name is installed: `pacman -Qq` answers for one that only
/// provides it too, with that one's name (the 580 utilities answer to `nvidia-utils`).
///
/// The rule: the very name to remove or to compare versions; one that provides it counts when the
/// question is whether it is served or in the way.
fn installed(system: &dyn System, package: &str) -> bool {
    let (found, name) = system.query("pacman", &["-Qq", package]);
    found && name.trim() == package
}

/// What `instalar` says after the all-clear when the plan's 32-bit libraries are not on the disk
/// (no `multilib` repository, no network, the repositories out of step, a folder of the image
/// that has none): the driver works without them, so it is a notice and not an error. Nothing for
/// the live system, which does not get them, nor for a plan with no such library.
pub fn without_32_notice(root: &Path, system: &dyn System, items: &[Item]) -> Option<String> {
    (boots(root)
        && packages32(items)
            .iter()
            // the 580 twin is not in the repositories yet: nothing to tell while it is not
            .any(|package| {
                !installed(system, package)
                    && (*package != "lib32-nvidia-580xx-utils"
                        || !system.query("pacman", &["-Sp", "--print-format", "%v", package]).1.is_empty())
            }))
    .then(|| {
        gettext(
            "As bibliotecas de 32 bits da NVIDIA (lib32-nvidia-utils), de que o Steam e o Proton precisam, não estão instaladas. Com rede, ligue o repositório multilib em /etc/pacman.conf, atualize o sistema inteiro (`sudo pacman -Syu`) e rode `sudo koema-hw instalar` de novo.",
        )
    })
}

/// The plan as it can be had today. While the 580 branch is neither installed, nor in the folder,
/// nor in the repositories, its card is served as the older ones are: by the open driver. With no
/// list downloaded nobody knows what the repositories have, and the plan stands.
fn served(system: &dyn System, items: &[Item], folder: Option<&Path>) -> Vec<Item> {
    const MODULE_580: &str = "nvidia-580xx-dkms";
    let listed = |package: &str| system.query("pacman", &["-Si", package]).0;
    let in_folder = || {
        folder
            .and_then(|folder| fs::read_dir(folder).ok())
            .is_some_and(|files| {
                files
                    .flatten()
                    .any(|file| file.file_name().to_string_lossy().starts_with(MODULE_580))
            })
    };
    let absent = has_580(items)
        && !installed(system, MODULE_580)
        && !listed(MODULE_580)
        && listed("linux")
        && !in_folder();
    let mut served = items.to_vec();
    for item in &mut served {
        if absent && matches!(item.driver, Driver::Nvidia(Branch::Legacy580)) {
            item.driver = Driver::Nvidia(Branch::Nouveau);
        }
    }
    served
}

/// The plan the next boot is checked against: [`served`]'s, unless what keeps the open driver off
/// is still installed, whoever provides the name.
fn to_check(system: &dyn System, items: &[Item]) -> Vec<Item> {
    let served = served(system, items, None);
    if proprietary(&served) != proprietary(items) && system.query("pacman", &["-Qq", "nvidia-utils"]).0 {
        items.to_vec()
    } else {
        served
    }
}

fn has_580(items: &[Item]) -> bool {
    items
        .iter()
        .any(|item| matches!(item.driver, Driver::Nvidia(Branch::Legacy580)))
}

/// What is said after the all-clear about the card of a branch KoemaOS does not have yet.
pub fn without_580_notice(system: &dyn System, items: &[Item], folder: Option<&Path>) -> Option<String> {
    (has_580(items) && !has_580(&served(system, items, folder))).then(|| {
        // beside a card of the current driver, that one's blacklist keeps the open driver off
        if has_current(items) {
            gettext(
                "A outra placa da NVIDIA desta máquina é do ramo 580, e o KoemaOS ainda não tem o driver dela: ligue o monitor na placa mais nova.",
            )
        } else {
            gettext(
                "Esta placa usa o driver da NVIDIA do ramo 580, e o KoemaOS ainda não tem esse driver: a placa fica com o driver aberto (nouveau).",
            )
        }
    })
}

pub fn has_current(items: &[Item]) -> bool {
    items
        .iter()
        .any(|item| matches!(item.driver, Driver::Nvidia(Branch::Current)))
}

/// The packages whose very version a 32-bit twin asks for (`lib32-glibc` the `glibc`,
/// `lib32-nvidia-utils` the `nvidia-utils`).
const PINNED_BY_32: [&str; 2] = ["glibc", "nvidia-utils"];

/// The 32-bit packages that can go in now: the repositories have them (the `multilib` repository on
/// and its list loaded; asking `pacman` for one it lacks fails the whole transaction, the driver
/// with it), and the system is not behind them. A system whose lists were renewed and not updated
/// has older versions of what the twins pin, and `pacman` would upgrade those alone to satisfy them.
fn available32<'a>(system: &dyn System, packages: &[&'a str]) -> Vec<&'a str> {
    let repository = |package: &str| {
        let (_, version) = system.query("pacman", &["-Sp", "--print-format", "%v", package]);
        version.trim().to_owned()
    };
    let current = PINNED_BY_32.iter().all(|package| {
        let (found, line) = system.query("pacman", &["-Q", package]);
        let mut words = line.split_whitespace();
        // one that is not installed comes with the transaction, in the repositories' version; a
        // package of another name that provides it (the 580 utilities) is not it
        !found || words.next() != Some(*package) || words.next() == Some(repository(package).as_str())
    });
    if !current {
        return Vec::new();
    }
    packages
        .iter()
        .copied()
        .filter(|package| !repository(package).is_empty())
        .collect()
}

/// Installs Steam with this machine's video drivers, 32 and 64-bit, on the same command line, so
/// that `pacman` does not choose one by itself. Nothing is installed unless all of it can go in
/// now. `Ok` holds what is to be said after it, if anything.
pub fn steam(root: &Path, system: &dyn System, items: &[Item]) -> Result<Option<String>, String> {
    // its memory for writing does not hold Steam
    if !boots(root) {
        return Err(gettext(
            "O Steam não foi instalado: este é o sistema vivo, que roda da memória. Instale o KoemaOS no disco e rode `sudo koema-hw steam` depois.",
        ));
    }
    let mut drivers = drivers32_of_steam(items);
    let mut notice = None;
    const BRANCH_580: &str = "lib32-nvidia-580xx-utils";
    if drivers.contains(&BRANCH_580) && available32(system, &[BRANCH_580]).is_empty() {
        // only a card that draws by itself beside it, or one of the current NVIDIA driver: the old
        // NVIDIA ones lose their driver to 580's
        const BESIDE: [&str; 3] = ["lib32-vulkan-intel", "lib32-vulkan-radeon", "lib32-nvidia-utils"];
        if !drivers.iter().any(|driver| BESIDE.contains(driver)) {
            // unless the current driver is in: that is for `instalar` to take out
            if installed(system, "nvidia-utils") {
                return Err(gettext(
                    "O driver da NVIDIA está instalado e não serve para esta máquina. Rode `sudo koema-hw instalar` para tirá-lo antes de reiniciar.",
                ));
            }
            return Err(gettext(
                "Esta placa usa o driver da NVIDIA do ramo 580, e o KoemaOS ainda não tem a parte de 32 bits dele, de que o Steam precisa. Nada foi instalado e não há nada para consertar na sua máquina. Não instale o Steam pelo `pacman` nem pela Loja: eles trariam o driver de outra placa.",
            ));
        }
        drivers.retain(|driver| *driver != BRANCH_580);
        notice = Some(gettext(
            "A parte de 32 bits do driver da NVIDIA do ramo 580 ainda não existe no KoemaOS: o Steam foi instalado para a outra placa de vídeo desta máquina.",
        ));
    }
    // it asks for the very version of the utilities, and brings them when they are not there:
    // without the kernel module, and with the file that turns the open driver off
    if drivers.contains(&"lib32-nvidia-utils") && !installed(system, "nvidia-utils") {
        return Err(gettext(
            "O driver da NVIDIA não está instalado. Rode `sudo koema-hw instalar` e depois `sudo koema-hw steam`.",
        ));
    }
    // lists newer than the system: `pacman` would upgrade alone what the 32-bit packages pin
    let (_, waiting) = system.query("pacman", &["-Qu"]);
    // one it was told to ignore ends in `[ignored]`, in the person's language
    if waiting.lines().any(|line| !line.ends_with(']')) {
        return Err(gettext(
            "O Steam não foi instalado: o sistema não está atualizado. Atualize o sistema inteiro (`sudo pacman -Syu`) e rode `sudo koema-hw steam` de novo.",
        ));
    }
    let repository = system
        .query("pacman", &["-Sp", "--print-format", "%v", "glibc"])
        .1;
    if repository.trim().is_empty() {
        return Err(gettext(
            "O Steam não foi instalado: as listas de pacotes ainda não foram baixadas. Atualize o sistema inteiro (`sudo pacman -Syu`) e rode `sudo koema-hw steam` de novo.",
        ));
    }
    let drivers64 = drivers.iter().map(|driver| driver.trim_start_matches("lib32-"));
    let wanted: Vec<&str> = std::iter::once("steam")
        .chain(drivers.iter().copied())
        .chain(drivers64)
        .collect();
    let available = available32(system, &wanted);
    if available != wanted {
        let missing: Vec<&str> = wanted
            .iter()
            .copied()
            .filter(|package| !available.contains(package))
            .collect();
        return Err(gettext(
            "O Steam não foi instalado: os repositórios não oferecem {packages}, ou o sistema não está atualizado. Ligue o repositório multilib em /etc/pacman.conf, atualize o sistema inteiro (`sudo pacman -Syu`) e rode `sudo koema-hw steam` de novo.",
        )
        .replace("{packages}", &missing.join(" ")));
    }
    if !system.run("pacman", &[&["-S", "--needed"], wanted.as_slice()].concat()) {
        return Err(gettext(
            "O pacman não terminou: ou a resposta foi «não», ou houve um erro, explicado logo acima. Se foi um erro ao baixar, atualize o sistema inteiro (`sudo pacman -Syu`) e rode `sudo koema-hw steam` de novo.",
        ));
    }
    // left there, they keep the open driver of this card off, those of the 580 branch too: here
    // one that provides the name counts
    let utilities = || system.query("pacman", &["-Qq", "nvidia-utils"]).0;
    if !proprietary(items) && utilities() {
        notice = Some(gettext(
            "O driver da NVIDIA está instalado e não serve para esta máquina. Rode `sudo koema-hw instalar` para tirá-lo antes de reiniciar.",
        ));
    }
    Ok(notice)
}

/// What is wrong for the next boot, one line each; nothing when the plan has no proprietary
/// NVIDIA driver. For every installed kernel: the module is there, and it is in the boot image.
pub fn check(root: &Path, system: &dyn System, items: &[Item]) -> Vec<String> {
    let mut problems = Vec::new();
    let items = &to_check(system, items);
    if !proprietary(items) {
        return problems;
    }
    let is_module = |name: &str| name == "nvidia.ko" || name.starts_with("nvidia.ko.");
    let boots = boots(root);
    for (release, package) in kernels(root) {
        // Arch's ready-made modules, then DKMS's
        let module = ["extramodules", "updates/dkms"].iter().any(|dir| {
            let dir = root.join("usr/lib/modules").join(&release).join(dir);
            fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .any(|file| is_module(&file.file_name().to_string_lossy()))
        });
        if !module {
            problems.push(
                gettext("Falta o módulo da NVIDIA para o kernel {kernel}.").replace("{kernel}", &release),
            );
            continue;
        }
        if !boots {
            continue;
        }
        let image = root.join(format!("boot/initramfs-{package}.img"));
        let (listed, files) = system.query("lsinitcpio", &[&image.to_string_lossy()]);
        let inside = files
            .lines()
            .any(|line| is_module(line.rsplit('/').next().unwrap_or_default()));
        if !listed || !inside {
            problems.push(
                gettext("A imagem de boot do kernel {kernel} não tem o módulo da NVIDIA.")
                    .replace("{kernel}", &release),
            );
        }
    }
    problems
}

/// Installs the plan's packages (from `folder` when it has them all, else from the repositories),
/// removes the NVIDIA packages the plan does not want, sets the boot image up and checks the
/// result. The error is the text to show.
pub fn install(
    root: &Path,
    system: &dyn System,
    items: &[Item],
    folder: Option<&Path>,
) -> Result<Option<String>, String> {
    let items = &served(system, items, folder);
    let wanted = packages(items);
    // The 32-bit libraries go only where the system boots from this root: the live system's memory
    // for writing barely holds the 64-bit driver.
    let wanted32 = if boots(root) {
        packages32(items)
    } else {
        Vec::new()
    };
    let installed = |package: &str| installed(system, package);
    let list = |packages: &[&str]| packages.join(" ");

    let unwanted: Vec<&str> = NVIDIA_PACKAGES
        .into_iter()
        .filter(|package| !wanted.contains(package) && !wanted32.contains(package) && installed(package))
        .collect();
    // Steam asks for some 32-bit driver, and pacman does not take its last one out: where the plan
    // wants none of NVIDIA's, the card's own goes in first
    let instead: Vec<&str> = if wanted32.is_empty()
        && unwanted.iter().any(|package| package.starts_with("lib32-"))
        && installed("steam")
        // one of them there already keeps Steam served, and the removal needs no network
        && !drivers32_of_steam(items)
            .iter()
            .any(|driver| !unwanted.contains(driver) && installed(driver))
    {
        drivers32_of_steam(items)
    } else {
        Vec::new()
    };
    let removed = Cell::new(false);
    let remove = || {
        if unwanted.is_empty() {
            return Ok(());
        }
        if !instead.is_empty() {
            let sync = |operation: &str| {
                system.run(
                    "pacman",
                    &[&[operation, "--needed", "--noconfirm"], instead.as_slice()].concat(),
                )
            };
            // nothing tried: `pacman` said nothing to point at
            let available = available32(system, &instead);
            if available != instead {
                let lacking: Vec<&str> = instead
                    .iter()
                    .copied()
                    .filter(|driver| !available.contains(driver))
                    .collect();
                return Err(gettext(
                    "Nada foi removido nem instalado: os repositórios não oferecem {packages}, ou o sistema não está atualizado. Ligue o repositório multilib em /etc/pacman.conf, atualize o sistema inteiro (`sudo pacman -Syu`) e rode `sudo koema-hw instalar` de novo.",
                )
                .replace("{packages}", &list(&lacking)));
            }
            if !sync("-Sw") {
                return Err(gettext(
                    "O driver não pôde ser baixado; nada foi removido nem instalado. O motivo está logo acima. Confira a rede e o espaço em disco, atualize o sistema inteiro (`sudo pacman -Syu`) e rode `sudo koema-hw instalar` de novo.",
                ));
            }
            if !sync("-S") {
                return Err(gettext("O pacman não conseguiu instalar: {packages}")
                    .replace("{packages}", &list(&instead)));
            }
        }
        if !system.run("pacman", &[&["-R", "--noconfirm"], unwanted.as_slice()].concat()) {
            return Err(
                gettext("O pacman não conseguiu remover: {packages}").replace("{packages}", &list(&unwanted))
            );
        }
        removed.set(true);
        Ok(())
    };

    // what will not be served once the unwanted ones are gone: whatever provides a name serves it
    // (`nvidia-open-dkms` the `nvidia-open`)
    let missing: Vec<&str> = wanted
        .iter()
        .copied()
        .filter(|package| {
            let (found, name) = system.query("pacman", &["-Qq", package]);
            !found || unwanted.contains(&name.trim())
        })
        .collect();
    let missing32: Vec<&str> = wanted32
        .iter()
        .copied()
        .filter(|package| !installed(package))
        .collect();
    // What only NVIDIA's own drivers have to wait for: a wrong one comes out whatever becomes of
    // the rest (the Wi-Fi driver of the same plan).
    let waits = missing.iter().any(|package| NVIDIA_PACKAGES.contains(package));
    if !waits {
        remove()?;
    }
    let put = || -> Result<(), String> {
        if missing.is_empty() {
            // the driver is on the disk already: the libraries alone, from the repositories. Their
            // failure is not the driver's, and the notice says they are missing.
            let libraries = available32(system, &missing32);
            if !libraries.is_empty() {
                system.run(
                    "pacman",
                    &[&["-S", "--needed", "--noconfirm"], libraries.as_slice()].concat(),
                );
            }
            return Ok(());
        }
        let mut files: Vec<String> = Vec::new();
        for entry in folder
            .and_then(|folder| fs::read_dir(folder).ok())
            .into_iter()
            .flatten()
            .flatten()
        {
            if entry.file_name().to_string_lossy().ends_with(".pkg.tar.zst") {
                files.push(entry.path().to_string_lossy().into_owned());
            }
        }
        files.sort();
        // a folder of the image may carry the 32-bit files too; they go only where the libraries do
        if wanted32.is_empty() {
            files.retain(|file| !file.rsplit('/').next().unwrap_or_default().starts_with("lib32-"));
        }
        // `nvidia-open-620…` is the file of nvidia-open; `nvidia-open-dkms-…` is not
        let file_of = |package: &str| {
            files.iter().find(|file| {
                let name = file.rsplit('/').next().unwrap_or_default();
                name.strip_prefix(package)
                    .and_then(|rest| rest.strip_prefix('-'))
                    .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
            })
        };
        let offline = missing.iter().all(|package| file_of(package).is_some());
        // A module for a kernel that is not the installed one is the black screen itself: refuse
        // before anything is installed.
        let releases: Vec<String> = kernels(root).into_iter().map(|(release, _)| release).collect();
        if offline {
            if let Some(file) = file_of("nvidia-open") {
                let (_, listing) = system.query("pacman", &["-Qlp", file]);
                let theirs = listing.lines().find_map(|line| {
                    line.split("usr/lib/modules/")
                        .nth(1)?
                        .split('/')
                        .next()
                        .filter(|release| !release.is_empty())
                });
                if let Some(theirs) = theirs.filter(|theirs| !releases.iter().any(|ours| ours == theirs)) {
                    return Err(gettext(
                        "O driver guardado é para o kernel {theirs}, e o sistema tem {ours}. Nada foi instalado.",
                    )
                    .replace("{theirs}", theirs)
                    .replace("{ours}", &releases.join(" ")));
                }
            }
        } else if missing
            .iter()
            .any(|package| matches!(*package, "nvidia-open" | "linux-headers"))
        {
            // nvidia-open and linux-headers are built for the `linux` of the same day of the repositories
            let (_, ours) = system.query("pacman", &["-Q", "linux"]);
            let ours = ours.split_whitespace().nth(1).unwrap_or_default().to_owned();
            let (_, theirs) = system.query("pacman", &["-Sp", "--print-format", "%v", "linux"]);
            let theirs = theirs.trim();
            // a system just installed has not fetched the lists of the repositories yet
            if theirs.is_empty() {
                return Err(gettext(
                    "As listas de pacotes dos repositórios ainda não foram baixadas. Atualize o sistema inteiro primeiro; nada foi instalado.",
                ));
            }
            if ours.is_empty() || ours != theirs {
                return Err(gettext(
                    "O kernel instalado ({ours}) não é o dos repositórios ({theirs}). Atualize o sistema inteiro primeiro; nada foi instalado.",
                )
                .replace("{ours}", &ours)
                .replace("{theirs}", theirs));
            }
        }
        // the old driver goes only when nothing refuses the new one and it is on the disk
        let done = if offline {
            if waits {
                remove()?;
            }
            // the 32-bit files of the folder, if it has any, are in the same transaction; if it has
            // none the libraries wait (the folder is the way to install with no network)
            let files: Vec<&str> = files.iter().map(String::as_str).collect();
            system.run(
                "pacman",
                &[&["-U", "--needed", "--noconfirm"], files.as_slice()].concat(),
            )
        } else {
            let libraries = available32(system, &missing32);
            let sync = |operation: &str, targets: &[&str]| {
                system.run(
                    "pacman",
                    &[&[operation, "--needed", "--noconfirm"], targets].concat(),
                )
            };
            // the driver needs nothing of the 32-bit libraries: a transaction they spoil (the
            // repositories out of step with each other) is made again without them
            let mut targets = [missing.as_slice(), libraries.as_slice()].concat();
            // fetched first: with no network, or a full disk, the old driver stays
            if !sync("-Sw", &targets) {
                if libraries.is_empty() || !sync("-Sw", &missing) {
                    return Err(if removed.get() {
                        gettext(
                            "O driver não pôde ser baixado; nada foi instalado. O motivo está logo acima. Confira a rede e o espaço em disco, atualize o sistema inteiro (`sudo pacman -Syu`) e rode `sudo koema-hw instalar` de novo.",
                        )
                    } else {
                        gettext(
                            "O driver não pôde ser baixado; nada foi removido nem instalado. O motivo está logo acima. Confira a rede e o espaço em disco, atualize o sistema inteiro (`sudo pacman -Syu`) e rode `sudo koema-hw instalar` de novo.",
                        )
                    });
                }
                targets.truncate(missing.len());
            }
            if waits {
                remove()?;
            }
            sync("-S", &targets) || (targets.len() > missing.len() && sync("-S", &missing))
        };
        if !done {
            return Err(
                gettext("O pacman não conseguiu instalar: {packages}").replace("{packages}", &list(&missing))
            );
        }
        Ok(())
    };
    // Once a package is gone an error does not stop here: the boot image is remade, the result
    // checked and the next boot marked, and the error is told at the end.
    let mut failed = match put() {
        Err(error) if !removed.get() => return Err(error),
        done => done.err(),
    };

    let drop_in = root.join(DROP_IN);
    let before = fs::read_to_string(&drop_in).ok();
    // an NVIDIA driver that did not go in has no module to put in the image
    let after = (proprietary(items) && !(waits && failed.is_some())).then_some(DROP_IN_TEXT);
    let written = match after {
        Some(text) if before.as_deref() != Some(text) => {
            fs::create_dir_all(drop_in.parent().unwrap_or(root)).and_then(|()| fs::write(&drop_in, text))
        }
        None if before.is_some() => fs::remove_file(&drop_in),
        _ => Ok(()),
    };
    // whether the boot image on the disk may not be the one of what is installed now
    let mut broken = false;
    let mut breaks = |error: String| {
        broken = true;
        failed = Some(
            failed
                .take()
                .map_or_else(|| error.clone(), |first| format!("{first}\n{error}")),
        );
    };
    if let Err(error) = written {
        breaks(format!("{}: {error}", drop_in.display()));
    }
    // pacman remakes the boot image only for some packages: do it whenever something changed
    // (a run before this one may have left the safe video's mark with the image not remade)
    let marked = fs::read_to_string(root.join(GRUBENV))
        .is_ok_and(|env| env.lines().any(|line| line == "koema_hw=seguro"));
    let changed = marked
        || before.as_deref() != after
        || !unwanted.is_empty()
        || (!missing.is_empty() && after.is_some());
    let boots = boots(root);
    if !boots {
        // nothing to remake (see `boots`), but the live system's module index must know the new modules
        for (release, _) in kernels(root) {
            system.run("depmod", &["-b", &root.to_string_lossy(), &release]);
        }
    } else if changed && !system.run("mkinitcpio", &["-P"]) {
        breaks(gettext("O mkinitcpio falhou ao refazer a imagem de boot."));
    }

    let mut problems = check(root, system, items);
    // asked for by hand on a system that has it all, with the boot image wrong (it is what the
    // login screen of the safe video tells the user to run): remake the image and look again
    let mut remade = false;
    if boots && !problems.is_empty() && !changed && after.is_some() && system.run("mkinitcpio", &["-P"]) {
        remade = true;
        problems = check(root, system, items);
    }
    // the next boot: the safe video if the check failed or the image was not remade, a trial of
    // the driver, nothing to try without it
    if proprietary(items) && !problems.is_empty() {
        // Arch's ready-made module comes with the kernel of the same day
        problems.push(gettext(
            "Se falta o módulo para um kernel, atualize o sistema inteiro e rode `koema-hw instalar` de novo.",
        ));
        broken = true;
    }
    if broken {
        mark(root, system, Some("seguro"));
        if root.join(GRUBENV).is_file() {
            problems.push(gettext(
                "O próximo início vai entrar no vídeo seguro. Rode `koema-hw instalar` para consertar.",
            ));
        }
    } else {
        // no proprietary driver in the plan: no mark has a reason to stay
        mark(root, system, proprietary(items).then_some("teste"));
    }
    if let Some(mut failed) = failed {
        if removed.get() {
            let gone = gettext("Já foi removido: {packages}.").replace("{packages}", &list(&unwanted));
            failed = format!("{failed}\n{gone}");
        }
        problems.insert(0, failed);
    }
    if problems.is_empty() {
        // what is running is not yet what is on the disk
        let restart = boots && (changed || remade || !missing.is_empty());
        Ok(restart.then(|| gettext("Reinicie o computador para terminar.")))
    } else {
        Err(problems.join("\n"))
    }
}

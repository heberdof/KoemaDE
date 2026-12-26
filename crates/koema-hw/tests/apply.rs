//! `install` and `check` against a made-up root folder and made-up commands: the real `pacman`,
//! `mkinitcpio` and `lsinitcpio` are never run.

#[path = "../../koema-shell/tests/short_dir/mod.rs"]
mod short_dir;

use std::{
    cell::{Cell, RefCell},
    fs,
    path::{Path, PathBuf},
};

use koema_hw::{
    Bus, Device, Driver, Item, Kind,
    apply::{
        DROP_IN, GRUBENV, System, after_transaction, check, install, screen_came_up, steam,
        without_32_notice, without_580_notice, without_boot_notice,
    },
    nvidia::Branch,
};

const RELEASE: &str = "7.3.6-arch1-2";

/// A root with the kernel `linux` installed, and `boot/vmlinuz-linux` (it boots from this root, as an installed system).
fn root(name: &str) -> PathBuf {
    let root = short_dir::base().join(format!("koema-hw-apply-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    kernel(&root, RELEASE, "linux");
    fs::create_dir_all(root.join("boot")).unwrap();
    fs::write(root.join("boot/vmlinuz-linux"), "").unwrap();
    root
}

fn kernel(root: &Path, release: &str, package: &str) {
    let dir = root.join("usr/lib/modules").join(release);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("pkgbase"), format!("{package}\n")).unwrap();
}

fn module(root: &Path, release: &str, dir: &str) {
    let dir = root.join("usr/lib/modules").join(release).join(dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("nvidia.ko.zst"), "").unwrap();
}

/// The plan of a machine whose one card gets `driver`.
fn plan(driver: Driver) -> Vec<Item> {
    vec![Item {
        device: Device {
            bus: Bus::Pci,
            address: "0000:01:00.0".to_owned(),
            classes: vec![0x030000],
            vendor: 0x10de,
            device: 0x2882,
            boot_vga: true,
            modaliases: Vec::new(),
            label: None,
        },
        kind: Kind::Video,
        driver,
    }]
}

/// What `pacman -Q` answers to the name `package`: the package of that name, else one that provides
/// it (the 580 utilities and their 32-bit twin; the open driver built by DKMS).
fn answering(installed: &[String], package: &str) -> Option<String> {
    let provider = match package {
        "nvidia-open" => Some("nvidia-open-dkms"),
        "nvidia-utils" => Some("nvidia-580xx-utils"),
        "lib32-nvidia-utils" => Some("lib32-nvidia-580xx-utils"),
        _ => None,
    };
    [Some(package), provider]
        .into_iter()
        .flatten()
        .find(|name| installed.iter().any(|installed| installed == name))
        .map(str::to_owned)
}

/// Made-up commands. `installed`: what `pacman -Qq` finds. `pacman -S` and `pacman -U` put the
/// module of `module_for` in the root and the packages in `installed`; `mkinitcpio -P` puts in the
/// boot images what the drop-in asks for. Every command that changes something is in `ran`.
struct Fake {
    root: PathBuf,
    installed: RefCell<Vec<String>>,
    repository_linux: &'static str,
    module_for: &'static str,
    images_have_module: RefCell<bool>,
    ran: RefCell<Vec<String>>,
    /// The repositories have the 32-bit libraries (the `multilib` repository is on).
    multilib: Cell<bool>,
    /// A transaction with a 32-bit package in it fails and does nothing (the repositories out of step).
    refuse_32: bool,
    /// The lists of the repositories were renewed and the system was not updated: `glibc` is older
    /// than the repositories' (`lib32-glibc` pins the very version of it).
    stale: Cell<bool>,
    /// What `pacman -Qu` lists.
    behind: Cell<&'static str>,
    /// The lists of the repositories were downloaded.
    lists: Cell<bool>,
    /// The lists are there and the network is not: nothing can be fetched.
    no_network: bool,
    /// The installation fails, with the packages already downloaded (a file of no package in the way).
    install_fails: bool,
    /// The repositories have no package of the 580 branch.
    no_580: bool,
    /// `mkinitcpio` fails and leaves the image it found.
    image_fails: bool,
}

impl Fake {
    fn new(root: &Path, installed: &[&str]) -> Self {
        Self {
            root: root.to_owned(),
            installed: RefCell::new(installed.iter().map(|name| name.to_string()).collect()),
            repository_linux: "7.3.6.arch1-2",
            module_for: RELEASE,
            images_have_module: RefCell::new(false),
            ran: RefCell::new(Vec::new()),
            multilib: Cell::new(true),
            refuse_32: false,
            stale: Cell::new(false),
            behind: Cell::new(""),
            lists: Cell::new(true),
            no_network: false,
            install_fails: false,
            no_580: false,
            image_fails: false,
        }
    }
}

impl System for Fake {
    fn query(&self, program: &str, args: &[&str]) -> (bool, String) {
        match (program, args) {
            ("pacman", ["-Sp", ..]) if !self.lists.get() => (false, String::new()),
            ("pacman", ["-Qq", package]) => match answering(&self.installed.borrow(), package) {
                Some(name) => (true, format!("{name}\n")),
                None => (false, String::new()),
            },
            ("pacman", ["-Qu"]) => (!self.behind.get().is_empty(), self.behind.get().to_owned()),
            ("pacman", ["-Q", "linux"]) => (true, "linux 7.3.6.arch1-2\n".to_owned()),
            ("pacman", ["-Sp", "--print-format", "%v", "linux"]) => {
                (true, format!("{}\n", self.repository_linux))
            }
            // the version of a package in the repositories; none for a name they do not have
            ("pacman", ["-Sp", "--print-format", "%v", "lib32-nvidia-utils"]) => (
                self.multilib.get(),
                if self.multilib.get() { "620.85.02-1\n" } else { "" }.to_owned(),
            ),
            // Steam and the 32-bit Vulkan drivers come from multilib; the 580 branch has none there
            ("pacman", ["-Sp", "--print-format", "%v", "lib32-nvidia-580xx-utils"]) => (false, String::new()),
            ("pacman", ["-Sp", "--print-format", "%v", package])
                if *package == "steam" || package.starts_with("lib32-vulkan-") =>
            {
                (
                    self.multilib.get(),
                    if self.multilib.get() { "1.0-1\n" } else { "" }.to_owned(),
                )
            }
            ("pacman", ["-Si", _]) if !self.lists.get() => (false, String::new()),
            ("pacman", ["-Si", package]) => (
                !(self.no_580 && package.starts_with("nvidia-580xx-")),
                String::new(),
            ),
            // the 64-bit drivers come from the base repositories
            ("pacman", ["-Sp", "--print-format", "%v", package])
                if package.starts_with("vulkan-") || package.starts_with("nvidia-580xx-") =>
            {
                (true, "1.0-1\n".to_owned())
            }
            // what a 32-bit twin pins: the installed version, and the repositories'
            ("pacman", ["-Q", "glibc"]) => (true, "glibc 2.44-1\n".to_owned()),
            ("pacman", ["-Q", "nvidia-utils"])
                if self
                    .installed
                    .borrow()
                    .iter()
                    .any(|name| name == "nvidia-580xx-utils") =>
            {
                (true, "nvidia-580xx-utils 580.95.05-1\n".to_owned())
            }
            ("pacman", ["-Q", "nvidia-utils"]) => {
                let has = self.installed.borrow().iter().any(|name| name == "nvidia-utils");
                (
                    has,
                    if has { "nvidia-utils 620.85.02-1\n" } else { "" }.to_owned(),
                )
            }
            ("pacman", ["-Sp", "--print-format", "%v", "glibc"]) => (
                true,
                if self.stale.get() { "2.45-1\n" } else { "2.44-1\n" }.to_owned(),
            ),
            ("pacman", ["-Sp", "--print-format", "%v", "nvidia-utils"]) => (true, "620.85.02-1\n".to_owned()),
            ("pacman", ["-Qlp", _]) => (
                true,
                format!(
                    // `pacman -Qlp` lists the folders first: the first line with `modules/` has no release
                    "nvidia-open /usr/\nnvidia-open /usr/lib/modules/\nnvidia-open /usr/lib/modules/{}/extramodules/nvidia.ko.zst\n",
                    self.module_for
                ),
            ),
            ("lsinitcpio", [_]) if *self.images_have_module.borrow() => (
                true,
                "usr/lib/modules/x/extramodules/nvidia.ko.zst\nusr/bin/init\n".to_owned(),
            ),
            ("lsinitcpio", [_]) => (true, "usr/bin/init\n".to_owned()),
            other => panic!("unexpected query: {other:?}"),
        }
    }

    fn run(&self, program: &str, args: &[&str]) -> bool {
        self.ran
            .borrow_mut()
            .push(format!("{program} {}", args.join(" ")));
        match (program, args.first().copied()) {
            ("pacman", Some("-Sw")) => return !self.no_network,
            ("pacman", Some("-S")) if self.no_network || self.install_fails => return false,
            ("pacman", Some("-S" | "-U")) => {
                let said = |name: &str| args.iter().any(|arg| arg.contains(name));
                if self.refuse_32 && said("lib32-") {
                    return false;
                }
                if said("nvidia-open") {
                    module(&self.root, self.module_for, "extramodules");
                    let names = ["nvidia-open", "nvidia-utils", "libva-nvidia-driver"];
                    self.installed.borrow_mut().extend(names.map(str::to_owned));
                }
                if said("lib32-vulkan-nouveau") {
                    self.installed
                        .borrow_mut()
                        .push("lib32-vulkan-nouveau".to_owned());
                }
                if said("lib32-nvidia-utils") {
                    self.installed.borrow_mut().push("lib32-nvidia-utils".to_owned());
                }
            }
            // it removes by the name of a package only, never by one it provides
            ("pacman", Some("-R")) => {
                let mut installed = self.installed.borrow_mut();
                // Steam asks for some 32-bit driver: the last one does not go
                if installed.iter().any(|name| name == "steam")
                    && args.contains(&"lib32-nvidia-utils")
                    && !installed.iter().any(|name| name.starts_with("lib32-vulkan-"))
                {
                    return false;
                }
                let mut packages = args.iter().filter(|arg| !arg.starts_with('-'));
                if !packages.all(|arg| installed.iter().any(|name| name == arg)) {
                    return false;
                }
                installed.retain(|name| !args.contains(&name.as_str()));
            }
            ("mkinitcpio", _) if self.image_fails => return false,
            ("mkinitcpio", _) => *self.images_have_module.borrow_mut() = self.root.join(DROP_IN).exists(),
            ("grub-editenv", _) => {
                let mark = args.get(2).filter(|_| args[1] == "set");
                fs::write(args[0], mark.map_or_else(String::new, |mark| format!("{mark}\n"))).unwrap();
            }
            ("depmod", _) => {}
            other => panic!("unexpected command: {other:?}"),
        }
        true
    }
}

/// What `instalar` says when it took a package out.
fn restart() -> Option<String> {
    Some("Reinicie o computador para terminar.".to_owned())
}

#[test]
fn a_current_card_gets_its_packages_from_the_repositories_and_the_modules_in_the_boot_image() {
    let root = root("online");
    let fake = Fake::new(&root, &[]);
    let items = plan(Driver::Nvidia(Branch::Current));
    assert_eq!(install(&root, &fake, &items, None), Ok(restart()));
    assert_eq!(
        *fake.ran.borrow(),
        [
            "pacman -Sw --needed --noconfirm nvidia-open nvidia-utils libva-nvidia-driver lib32-nvidia-utils",
            "pacman -S --needed --noconfirm nvidia-open nvidia-utils libva-nvidia-driver lib32-nvidia-utils",
            "mkinitcpio -P"
        ]
    );
    let drop_in = fs::read_to_string(root.join(DROP_IN)).unwrap();
    assert!(
        drop_in.ends_with("MODULES+=(nvidia nvidia_modeset nvidia_uvm nvidia_drm)\n"),
        "{drop_in}"
    );

    // again: everything is there already, nothing is run
    fake.ran.borrow_mut().clear();
    assert_eq!(install(&root, &fake, &items, None), Ok(None));
    assert!(fake.ran.borrow().is_empty(), "{:?}", fake.ran.borrow());

    // again, with the boot image without the module (a kernel update remade it wrong): the image
    // is remade, though no package and no file changed
    *fake.images_have_module.borrow_mut() = false;
    assert_eq!(install(&root, &fake, &items, None), Ok(restart()));
    assert_eq!(*fake.ran.borrow(), ["mkinitcpio -P"]);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_kernel_that_is_not_the_one_of_the_repositories_stops_it_before_anything_is_installed() {
    let root = root("stale");
    let mut fake = Fake::new(&root, &[]);
    fake.repository_linux = "7.3.8.arch1-1";
    let error = install(&root, &fake, &plan(Driver::Nvidia(Branch::Current)), None).unwrap_err();
    assert!(
        error.contains("7.3.6.arch1-2") && error.contains("7.3.8.arch1-1"),
        "{error}"
    );
    assert!(fake.ran.borrow().is_empty() && !root.join(DROP_IN).exists());

    // a system just installed: pacman has no list of the repositories to answer from
    fake.repository_linux = "";
    let error = install(&root, &fake, &plan(Driver::Nvidia(Branch::Current)), None).unwrap_err();
    assert!(error.starts_with("As listas de pacotes"), "{error}");
    assert!(fake.ran.borrow().is_empty());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_folder_of_the_image_is_used_when_it_has_every_package_and_its_kernel_is_the_installed_one() {
    let root = root("offline");
    let folder = root.join("pacotes");
    fs::create_dir_all(&folder).unwrap();
    let names = [
        "nvidia-open-620.85.02-1-x86_64.pkg.tar.zst",
        "nvidia-utils-620.85.02-1-x86_64.pkg.tar.zst",
        "libva-nvidia-driver-0.0.18-1-x86_64.pkg.tar.zst",
        "egl-wayland-4:1.1.24-1-x86_64.pkg.tar.zst",
        "nvidia-utils-620.85.02-1-x86_64.pkg.tar.zst.sig",
    ];
    for name in names {
        fs::write(folder.join(name), "").unwrap();
    }
    let items = plan(Driver::Nvidia(Branch::Current));
    let fake = Fake::new(&root, &[]);
    assert_eq!(install(&root, &fake, &items, Some(&folder)), Ok(restart()));
    let ran = fake.ran.borrow().clone();
    assert_eq!(ran.len(), 2, "{ran:?}");
    // every package file of the folder (the dependencies too), and no signature file
    assert!(
        ran[0].starts_with("pacman -U --needed --noconfirm ") && ran[0].matches(".pkg.tar.zst").count() == 4
    );
    assert!(
        ran[0].contains("egl-wayland") && !ran[0].contains(".sig"),
        "{}",
        ran[0]
    );

    // a folder whose module is for another kernel: refused, nothing installed
    let mut fake = Fake::new(&root, &[]);
    fake.module_for = "7.3.8-arch1-1";
    fs::remove_file(root.join(DROP_IN)).unwrap();
    let error = install(&root, &fake, &items, Some(&folder)).unwrap_err();
    assert!(
        error.contains("7.3.8-arch1-1") && error.contains(RELEASE),
        "{error}"
    );
    assert!(fake.ran.borrow().is_empty() && !root.join(DROP_IN).exists());

    // a folder that lacks a package of the plan: the repositories
    fs::remove_file(folder.join(names[2])).unwrap();
    let fake = Fake::new(&root, &[]);
    assert_eq!(install(&root, &fake, &items, Some(&folder)), Ok(restart()));
    assert!(
        fake.ran.borrow()[0].starts_with("pacman -Sw "),
        "{:?}",
        fake.ran.borrow()
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_card_that_no_longer_wants_the_proprietary_driver_loses_it_and_the_drop_in() {
    let root = root("switch");
    fs::create_dir_all(root.join(DROP_IN).parent().unwrap()).unwrap();
    fs::write(root.join(DROP_IN), "MODULES+=(nvidia)\n").unwrap();
    let fake = Fake::new(&root, &["nvidia-open", "nvidia-utils", "libva-nvidia-driver"]);
    assert_eq!(
        install(&root, &fake, &plan(Driver::Nvidia(Branch::Nouveau)), None),
        Ok(restart())
    );
    assert_eq!(
        *fake.ran.borrow(),
        ["pacman -R --noconfirm nvidia-open nvidia-utils", "mkinitcpio -P"]
    );
    assert!(!root.join(DROP_IN).exists());

    // and a machine with no NVIDIA card and nothing installed: nothing at all is run
    let fake = Fake::new(&root, &[]);
    assert_eq!(install(&root, &fake, &plan(Driver::System), None), Ok(None));
    assert!(fake.ran.borrow().is_empty());
    fs::remove_dir_all(root).unwrap();
}

/// The folder of the image with the 64-bit driver (as `scripts/pacotes-nvidia.sh` leaves it), and the
/// files of the 32-bit libraries when `with_32`.
fn folder_of_the_image(root: &Path, with_32: bool) -> PathBuf {
    let folder = root.join("pacotes");
    fs::create_dir_all(&folder).unwrap();
    let mut names = vec![
        "nvidia-open-620.85.02-1-x86_64.pkg.tar.zst",
        "nvidia-utils-620.85.02-1-x86_64.pkg.tar.zst",
        "libva-nvidia-driver-0.0.18-1-x86_64.pkg.tar.zst",
    ];
    if with_32 {
        names.extend([
            "lib32-nvidia-utils-620.85.02-1-x86_64.pkg.tar.zst",
            "lib32-libglvnd-1.7.1-1-x86_64.pkg.tar.zst",
        ]);
    }
    for name in names {
        fs::write(folder.join(name), "").unwrap();
    }
    folder
}

#[test]
fn the_32_bit_libraries_of_the_current_driver_come_with_it_or_when_the_repositories_have_them() {
    let root = root("x32-online");
    let items = plan(Driver::Nvidia(Branch::Current));

    // no multilib repository: the driver alone, no error, and a notice that says what to do
    let fake = Fake::new(&root, &[]);
    fake.multilib.set(false);
    assert_eq!(install(&root, &fake, &items, None), Ok(restart()));
    assert_eq!(
        fake.ran.borrow()[0],
        "pacman -Sw --needed --noconfirm nvidia-open nvidia-utils libva-nvidia-driver"
    );
    let notice = without_32_notice(&root, &fake, &items).expect("the libraries are not there");
    assert!(
        notice.contains("lib32-nvidia-utils")
            && notice.contains("multilib")
            && notice.contains("pacman -Syu")
            && notice.contains("koema-hw instalar"),
        "{notice}"
    );

    // the repository is on and the lists are renewed: only the libraries are installed, the driver
    // and the boot image are left alone
    fake.multilib.set(true);
    fake.ran.borrow_mut().clear();
    assert_eq!(install(&root, &fake, &items, None), Ok(None));
    assert_eq!(
        *fake.ran.borrow(),
        ["pacman -S --needed --noconfirm lib32-nvidia-utils"]
    );
    assert_eq!(without_32_notice(&root, &fake, &items), None);

    // and a machine that has them all runs nothing
    fake.ran.borrow_mut().clear();
    assert_eq!(install(&root, &fake, &items, None), Ok(None));
    assert!(fake.ran.borrow().is_empty());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_32_bit_libraries_wait_for_an_updated_system_and_the_driver_does_not() {
    let root = root("x32-stale");
    let items = plan(Driver::Nvidia(Branch::Current));

    // a system just installed, its lists renewed and not updated: `lib32-glibc` would upgrade
    // `glibc` alone. The driver goes in, the libraries stay out and the notice says why
    let fake = Fake::new(&root, &[]);
    fake.stale.set(true);
    assert_eq!(install(&root, &fake, &items, None), Ok(restart()));
    assert_eq!(
        fake.ran.borrow()[0],
        "pacman -Sw --needed --noconfirm nvidia-open nvidia-utils libva-nvidia-driver"
    );
    assert!(without_32_notice(&root, &fake, &items).is_some_and(|notice| notice.contains("pacman -Syu")));

    // the driver on the disk, the libraries asked for alone: nothing is run until the system is current
    fake.ran.borrow_mut().clear();
    assert_eq!(install(&root, &fake, &items, None), Ok(None));
    assert!(fake.ran.borrow().is_empty(), "{:?}", fake.ran.borrow());
    fake.stale.set(false);
    assert_eq!(install(&root, &fake, &items, None), Ok(None));
    assert_eq!(
        *fake.ran.borrow(),
        ["pacman -S --needed --noconfirm lib32-nvidia-utils"]
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_transaction_that_cannot_take_the_32_bit_libraries_still_installs_the_driver() {
    let root = root("x32-refused");
    let items = plan(Driver::Nvidia(Branch::Current));
    let mut fake = Fake::new(&root, &[]);
    fake.refuse_32 = true;
    assert_eq!(install(&root, &fake, &items, None), Ok(restart()));
    assert_eq!(
        *fake.ran.borrow(),
        [
            // the first one is refused as a whole: the second is the driver alone
            "pacman -Sw --needed --noconfirm nvidia-open nvidia-utils libva-nvidia-driver lib32-nvidia-utils",
            "pacman -S --needed --noconfirm nvidia-open nvidia-utils libva-nvidia-driver lib32-nvidia-utils",
            "pacman -S --needed --noconfirm nvidia-open nvidia-utils libva-nvidia-driver",
            "mkinitcpio -P"
        ]
    );
    assert!(without_32_notice(&root, &fake, &items).is_some());

    // the driver already there: the libraries are tried once, and their failure is not the driver's
    fake.ran.borrow_mut().clear();
    assert_eq!(install(&root, &fake, &items, None), Ok(None));
    assert_eq!(
        *fake.ran.borrow(),
        ["pacman -S --needed --noconfirm lib32-nvidia-utils"]
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_folder_of_the_image_installs_the_driver_without_the_32_bit_files_and_with_them_when_it_has_them() {
    let root = root("x32-folder");
    let items = plan(Driver::Nvidia(Branch::Current));

    // the folder of today has the 64-bit driver only: offline, with no network and no list of the
    // repositories (nothing may ask them), and the libraries wait for a networked run
    let folder = folder_of_the_image(&root, false);
    let fake = Fake::new(&root, &[]);
    fake.multilib.set(false);
    assert_eq!(install(&root, &fake, &items, Some(&folder)), Ok(restart()));
    let ran = fake.ran.borrow().clone();
    assert!(
        ran[0].starts_with("pacman -U --needed --noconfirm ") && ran[0].matches(".pkg.tar.zst").count() == 3,
        "{ran:?}"
    );
    assert!(!ran[0].contains("lib32-"), "{ran:?}");
    assert!(without_32_notice(&root, &fake, &items).is_some());
    fs::remove_dir_all(&root).unwrap();

    // a folder that has them: the same transaction, one `-U`
    let root = self::root("x32-folder-with");
    let folder = folder_of_the_image(&root, true);
    let fake = Fake::new(&root, &[]);
    assert_eq!(install(&root, &fake, &items, Some(&folder)), Ok(restart()));
    let ran = fake.ran.borrow().clone();
    assert_eq!(
        ran.iter().filter(|command| command.starts_with("pacman")).count(),
        1,
        "{ran:?}"
    );
    assert!(
        ran[0].matches(".pkg.tar.zst").count() == 5 && ran[0].contains("lib32-nvidia-utils-620"),
        "{ran:?}"
    );
    assert_eq!(without_32_notice(&root, &fake, &items), None);

    // the live system (no kernel in /boot) has no room for them: its folder's 32-bit files stay out
    let live = self::root("x32-live");
    fs::remove_file(live.join("boot/vmlinuz-linux")).unwrap();
    let folder = folder_of_the_image(&live, true);
    let fake = Fake::new(&live, &[]);
    assert_eq!(install(&live, &fake, &items, Some(&folder)), Ok(None));
    let ran = fake.ran.borrow().clone();
    assert!(
        ran[0].matches(".pkg.tar.zst").count() == 3 && !ran[0].contains("lib32-"),
        "{ran:?}"
    );
    // and from the repositories likewise, with no notice: nothing is promised there
    let fake = Fake::new(&live, &[]);
    assert_eq!(install(&live, &fake, &items, None), Ok(None));
    assert_eq!(
        fake.ran.borrow()[0],
        "pacman -Sw --needed --noconfirm nvidia-open nvidia-utils libva-nvidia-driver"
    );
    assert_eq!(without_32_notice(&live, &fake, &items), None);
    fs::remove_dir_all(root).unwrap();
    fs::remove_dir_all(live).unwrap();
}

#[test]
fn the_32_bit_libraries_leave_with_the_driver_they_belong_to() {
    let all = [
        "nvidia-open",
        "nvidia-utils",
        "libva-nvidia-driver",
        "lib32-nvidia-utils",
    ];
    // to the open driver: `nvidia-utils` cannot go while the libraries ask for its version
    let root = root("x32-switch");
    fs::create_dir_all(root.join(DROP_IN).parent().unwrap()).unwrap();
    fs::write(root.join(DROP_IN), "MODULES+=(nvidia)\n").unwrap();
    let fake = Fake::new(&root, &all);
    assert_eq!(
        install(&root, &fake, &plan(Driver::Nvidia(Branch::Nouveau)), None),
        Ok(restart())
    );
    assert_eq!(
        fake.ran.borrow()[0],
        "pacman -R --noconfirm lib32-nvidia-utils nvidia-open nvidia-utils"
    );
    assert!(
        fake.installed
            .borrow()
            .iter()
            .all(|name| name == "libva-nvidia-driver"),
        "{:?}",
        fake.installed.borrow()
    );

    // to the 580 branch, which has no 32-bit package of its own yet
    let fake = Fake::new(&root, &all);
    let _ = install(&root, &fake, &plan(Driver::Nvidia(Branch::Legacy580)), None);
    let ran = fake.ran.borrow().clone();
    assert!(ran[0].starts_with("pacman -Sw "), "{ran:?}");
    assert_eq!(
        ran[1],
        "pacman -R --noconfirm lib32-nvidia-utils nvidia-open nvidia-utils"
    );
    assert!(
        ran.iter()
            .enumerate()
            .all(|(n, command)| n == 1 || !command.contains("lib32-")),
        "{ran:?}"
    );

    // no card of NVIDIA's, nothing installed: nothing at all, and no notice
    fs::remove_file(root.join(DROP_IN)).unwrap();
    let fake = Fake::new(&root, &[]);
    assert_eq!(install(&root, &fake, &plan(Driver::System), None), Ok(None));
    assert!(fake.ran.borrow().is_empty());
    assert_eq!(without_32_notice(&root, &fake, &plan(Driver::System)), None);
    assert_eq!(
        without_32_notice(&root, &fake, &plan(Driver::Nvidia(Branch::Nouveau))),
        None
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_check_names_the_kernel_with_no_module_and_the_boot_image_without_it() {
    let root = root("check");
    let items = plan(Driver::Nvidia(Branch::Legacy580));
    let fake = Fake::new(&root, &[]);
    assert!(
        check(&root, &fake, &plan(Driver::System)).is_empty(),
        "nothing to check without the driver"
    );

    // DKMS built it for `linux`, but a second kernel has none
    module(&root, RELEASE, "updates/dkms");
    kernel(&root, "6.18.66-1-lts", "linux-lts");
    let problems = check(&root, &fake, &items);
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(
        problems[0].contains("6.18.66-1-lts") && problems[0].starts_with("Falta o módulo"),
        "{problems:?}"
    );
    assert!(
        problems[1].contains(RELEASE) && problems[1].starts_with("A imagem de boot"),
        "{problems:?}"
    );

    module(&root, "6.18.66-1-lts", "updates/dkms");
    *fake.images_have_module.borrow_mut() = true;
    assert!(check(&root, &fake, &items).is_empty());
    fs::remove_dir_all(root).unwrap();
}

/// A root that has GRUB's environment file, and the start of the commands that touch it.
fn with_grubenv(root: &Path) -> String {
    let file = root.join(GRUBENV);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "").unwrap();
    format!("grub-editenv {}", file.display())
}

#[test]
fn the_mark_for_the_next_boot_follows_what_happened() {
    let root = root("mark");
    let editenv = with_grubenv(&root);
    let current = plan(Driver::Nvidia(Branch::Current));

    // installed and checked: the next boot is a trial
    let fake = Fake::new(&root, &[]);
    assert_eq!(install(&root, &fake, &current, None), Ok(restart()));
    assert_eq!(
        fake.ran.borrow().last().unwrap(),
        &format!("{editenv} set koema_hw=teste")
    );
    // run again by hand, as the login screen of the safe video says to: a trial again, which is
    // what takes the default away from the safe video
    fake.ran.borrow_mut().clear();
    assert_eq!(install(&root, &fake, &current, None), Ok(None));
    assert_eq!(*fake.ran.borrow(), [format!("{editenv} set koema_hw=teste")]);
    // and with a kernel that has no module: safe video, and the error says what to do
    kernel(&root, "6.18.66-1-lts", "linux-lts");
    fake.ran.borrow_mut().clear();
    let error = install(&root, &fake, &current, None).unwrap_err();
    assert!(
        error.contains("6.18.66-1-lts") && error.contains("atualize o sistema inteiro"),
        "{error}"
    );
    assert_eq!(
        *fake.ran.borrow(),
        [
            "mkinitcpio -P".to_owned(),
            format!("{editenv} set koema_hw=seguro")
        ]
    );
    fs::remove_dir_all(root.join("usr/lib/modules/6.18.66-1-lts")).unwrap();

    // pacman brought a kernel with no module for it: the next boot is the safe video
    kernel(&root, "7.4.1-arch1-1", "linux-zen");
    fake.ran.borrow_mut().clear();
    let problems = after_transaction(&root, &fake, &current);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(*fake.ran.borrow(), [format!("{editenv} set koema_hw=seguro")]);
    // and with the module there, a trial again
    module(&root, "7.4.1-arch1-1", "extramodules");
    fake.ran.borrow_mut().clear();
    assert!(after_transaction(&root, &fake, &current).is_empty());
    assert_eq!(*fake.ran.borrow(), [format!("{editenv} set koema_hw=teste")]);

    // a machine with no proprietary driver: the hook does nothing
    fake.ran.borrow_mut().clear();
    assert!(after_transaction(&root, &fake, &plan(Driver::System)).is_empty());
    assert!(fake.ran.borrow().is_empty());

    // the screen came up: the trial is over, unless this boot is the safe video
    screen_came_up(
        &root,
        &fake,
        "root=UUID=1 rw koema.video=seguro koema.motivo=tentado\n",
    );
    assert!(fake.ran.borrow().is_empty());
    screen_came_up(&root, &fake, "root=UUID=1 rw\n");
    assert_eq!(*fake.ran.borrow(), [format!("{editenv} unset koema_hw")]);

    // the driver taken away: nothing left to try
    fake.ran.borrow_mut().clear();
    assert_eq!(install(&root, &fake, &plan(Driver::System), None), Ok(restart()));
    assert_eq!(
        fake.ran.borrow().last().unwrap(),
        &format!("{editenv} unset koema_hw")
    );

    // a system with no GRUB environment: no mark, no command
    fs::remove_file(root.join(GRUBENV)).unwrap();
    fake.ran.borrow_mut().clear();
    screen_came_up(&root, &fake, "root=UUID=1 rw\n");
    assert!(fake.ran.borrow().is_empty());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn on_the_live_system_there_is_no_boot_image_to_remake_and_the_modules_are_indexed_instead() {
    // the live system: the kernel is only in usr/lib/modules, nothing in /boot
    let root = root("live");
    fs::remove_file(root.join("boot/vmlinuz-linux")).unwrap();
    let fake = Fake::new(&root, &[]);
    let items = plan(Driver::Nvidia(Branch::Current));
    assert_eq!(install(&root, &fake, &items, None), Ok(None));
    let base = root.to_string_lossy().into_owned();
    assert_eq!(
        *fake.ran.borrow(),
        [
            "pacman -Sw --needed --noconfirm nvidia-open nvidia-utils libva-nvidia-driver".to_owned(),
            "pacman -S --needed --noconfirm nvidia-open nvidia-utils libva-nvidia-driver".to_owned(),
            format!("depmod -b {base} {RELEASE}"),
        ]
    );
    assert!(root.join(DROP_IN).exists());
    // the check looks at the module, not at a boot image that cannot exist
    assert!(check(&root, &fake, &items).is_empty());
    assert!(without_boot_notice(&root).is_some_and(|notice| notice.contains("/boot")));

    fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_installed_system_has_no_notice_and_still_remakes_its_boot_image() {
    let root = root("installed-notice");
    assert_eq!(without_boot_notice(&root), None);

    let fake = Fake::new(&root, &[]);
    assert_eq!(
        install(&root, &fake, &plan(Driver::Nvidia(Branch::Current)), None),
        Ok(restart())
    );
    assert!(fake.ran.borrow().iter().any(|command| command == "mkinitcpio -P"));
    assert!(
        !fake
            .ran
            .borrow()
            .iter()
            .any(|command| command.starts_with("depmod"))
    );
    fs::remove_dir_all(root).unwrap();
}

/// A video card of `vendor`, with its driver.
fn card(vendor: u16, driver: Driver) -> Item {
    let mut item = plan(driver).remove(0);
    item.device.vendor = vendor;
    item.kind = Kind::Video;
    item
}

#[test]
fn steam_goes_in_with_the_32_bit_driver_of_each_card_of_the_machine() {
    let intel = || card(0x8086, Driver::System);
    let current = || card(0x10de, Driver::Nvidia(Branch::Current));
    for (cards, drivers) in [
        (vec![intel()], "lib32-vulkan-intel vulkan-intel"),
        (
            vec![card(0x1002, Driver::System)],
            "lib32-vulkan-radeon vulkan-radeon",
        ),
        (
            vec![card(0x10de, Driver::Nvidia(Branch::Nouveau))],
            "lib32-vulkan-nouveau vulkan-nouveau",
        ),
        (vec![current()], "lib32-nvidia-utils nvidia-utils"),
        (
            vec![intel(), current()],
            "lib32-vulkan-intel lib32-nvidia-utils vulkan-intel nvidia-utils",
        ),
        // a virtual machine, or no card at all: the driver that needs none
        (
            vec![card(0x1af4, Driver::System)],
            "lib32-vulkan-swrast vulkan-swrast",
        ),
        (vec![], "lib32-vulkan-swrast vulkan-swrast"),
        (
            vec![card(0x1af4, Driver::System), intel()],
            "lib32-vulkan-intel vulkan-intel",
        ),
    ] {
        let root = root("steam");
        let fake = Fake::new(&root, &["nvidia-utils"]);
        assert!(steam(&root, &fake, &cards).is_ok());
        // no --noconfirm: whoever runs it sees what comes and answers
        assert_eq!(
            *fake.ran.borrow(),
            [format!("pacman -S --needed steam {drivers}")]
        );
    }
}

#[test]
fn steam_is_not_installed_when_the_driver_of_the_machine_cannot_go_in_with_it() {
    let current = card(0x10de, Driver::Nvidia(Branch::Current));
    let root = root("steam-refused");
    let refused = |fake: Fake, card: &Item, says: &str| {
        let said = steam(&root, &fake, std::slice::from_ref(card)).expect_err(says);
        assert!(said.contains(says), "{said}");
        assert!(fake.ran.borrow().is_empty(), "{:?}", fake.ran.borrow());
    };
    // the 32-bit utilities alone would bring the 64-bit ones, which turn nouveau off
    refused(Fake::new(&root, &[]), &current, "koema-hw instalar");
    let intel = card(0x8086, Driver::System);
    let fake = Fake::new(&root, &[]);
    fake.multilib.set(false);
    refused(fake, &intel, "multilib");
    let fake = Fake::new(&root, &["nvidia-utils"]);
    fake.stale.set(true);
    fake.behind.set("glibc 2.44-1 -> 2.45-1\n");
    refused(fake, &current, "pacman -Syu");
    // any package waiting to be updated: Steam's 32-bit ones pin more than two
    let fake = Fake::new(&root, &[]);
    fake.behind.set("expat 2.7.1-1 -> 2.8.0-1\n");
    refused(fake, &intel, "não está atualizado");
    let legacy = card(0x10de, Driver::Nvidia(Branch::Legacy580));
    refused(Fake::new(&root, &[]), &legacy, "ramo 580");
}

/// An old NVIDIA card with NVIDIA's utilities in: they keep its open driver off.
#[test]
fn steam_says_that_the_nvidia_driver_in_the_machine_is_not_for_its_card() {
    let root = root("steam-wrong-driver");
    let old = card(0x10de, Driver::Nvidia(Branch::Nouveau));
    let fake = Fake::new(&root, &["nvidia-utils"]);
    let said = steam(&root, &fake, std::slice::from_ref(&old))
        .unwrap()
        .expect("a notice");
    assert!(said.contains("sudo koema-hw instalar"), "{said}");
    assert_eq!(
        steam(&root, &Fake::new(&root, &[]), std::slice::from_ref(&old)),
        Ok(None)
    );
}

/// The 580 utilities answer to `nvidia-utils`, and are not it.
#[test]
fn the_580_utilities_are_not_taken_for_the_current_ones() {
    let root = root("580-not-current");
    let current = [card(0x10de, Driver::Nvidia(Branch::Current))];
    let fake = Fake::new(&root, &["nvidia-580xx-utils"]);
    let said = steam(&root, &fake, &current).unwrap_err();
    assert!(said.contains("sudo koema-hw instalar"), "{said}");
    assert!(fake.ran.borrow().is_empty(), "{:?}", fake.ran.borrow());

    // an older card still has to be told that they are in the way
    let old = [card(0x10de, Driver::Nvidia(Branch::Nouveau))];
    let fake = Fake::new(&root, &["nvidia-580xx-utils"]);
    let said = steam(&root, &fake, &old).unwrap().expect("a notice");
    assert!(said.contains("sudo koema-hw instalar"), "{said}");
}

/// `instalar` removes the 580 packages by their own name, and leaves them on their own card.
#[test]
fn instalar_again_leaves_the_580_driver_where_it_is() {
    let root = root("580-again");
    let current = [card(0x10de, Driver::Nvidia(Branch::Current))];
    let in_580 = [
        "nvidia-580xx-dkms",
        "nvidia-580xx-utils",
        "linux-headers",
        "libva-nvidia-driver",
    ];
    module(&root, RELEASE, "updates/dkms");
    let fake = Fake::new(&root, &in_580);
    fake.images_have_module.replace(true);
    assert_eq!(
        install(&root, &fake, &plan(Driver::Nvidia(Branch::Legacy580)), None),
        Ok(restart())
    );
    let fake = Fake::new(&root, &in_580);
    assert_eq!(install(&root, &fake, &current, None), Ok(restart()));
    assert_eq!(
        fake.ran.borrow()[1],
        "pacman -R --noconfirm nvidia-580xx-dkms nvidia-580xx-utils"
    );
}

/// Whoever built the open driver with DKMS, for another kernel, has it: `instalar`, the repair of
/// the safe video, installs nothing over it.
#[test]
fn instalar_takes_the_driver_built_by_dkms_for_the_open_driver() {
    let root = root("open-dkms");
    module(&root, RELEASE, "updates/dkms");
    let installed = [
        "nvidia-open-dkms",
        "nvidia-utils",
        "libva-nvidia-driver",
        "lib32-nvidia-utils",
    ];
    let fake = Fake::new(&root, &installed);
    fake.images_have_module.replace(true);
    let items = plan(Driver::Nvidia(Branch::Current));
    assert_eq!(install(&root, &fake, &items, None), Ok(restart()));
    assert_eq!(*fake.ran.borrow(), ["mkinitcpio -P"]);
}

/// From a card of the 580 branch to a current one with a system that is behind: what refuses the
/// new driver refuses before the old one goes.
#[test]
fn instalar_removes_no_driver_when_it_cannot_put_the_new_one() {
    let root = root("580-behind");
    let in_580 = ["nvidia-580xx-dkms", "nvidia-580xx-utils", "linux-headers"];
    let items = plan(Driver::Nvidia(Branch::Current));
    for repository in ["", "7.3.8.arch1-1"] {
        let mut fake = Fake::new(&root, &in_580);
        fake.repository_linux = repository;
        let said = install(&root, &fake, &items, None).unwrap_err();
        assert!(said.contains("nada foi instalado"), "{said}");
        assert!(fake.ran.borrow().is_empty(), "{:?}", fake.ran.borrow());
    }
}

/// With the lists and no network, or a disk that is full: the driver is fetched before the old one
/// goes.
#[test]
fn instalar_fetches_the_new_driver_before_it_removes_the_old_one() {
    let root = root("fetch-first");
    let in_580 = ["nvidia-580xx-dkms", "nvidia-580xx-utils", "linux-headers"];
    let items = plan(Driver::Nvidia(Branch::Current));
    let packages = "nvidia-open nvidia-utils libva-nvidia-driver lib32-nvidia-utils";
    let fetch = format!("pacman -Sw --needed --noconfirm {packages}");

    let mut fake = Fake::new(&root, &in_580);
    fake.no_network = true;
    let said = install(&root, &fake, &items, None).unwrap_err();
    assert!(said.contains("nada foi removido"), "{said}");
    let asked = fake.ran.borrow().clone();
    assert!(
        asked.iter().all(|ran| ran.starts_with("pacman -Sw ")),
        "{asked:?}"
    );

    let fake = Fake::new(&root, &in_580);
    assert_eq!(install(&root, &fake, &items, None), Ok(restart()));
    assert_eq!(
        fake.ran.borrow()[..3],
        [
            fetch,
            "pacman -R --noconfirm nvidia-580xx-dkms nvidia-580xx-utils".to_owned(),
            format!("pacman -S --needed --noconfirm {packages}"),
        ]
    );

    // the repair that only takes a wrong driver out needs no network
    let mut fake = Fake::new(&root, &["nvidia-utils"]);
    fake.no_network = true;
    let old = plan(Driver::Nvidia(Branch::Nouveau));
    assert_eq!(install(&root, &fake, &old, None), Ok(restart()));
    assert_eq!(fake.ran.borrow()[0], "pacman -R --noconfirm nvidia-utils");
}

/// An old NVIDIA card whose Wi-Fi driver is missing too: what refuses the Wi-Fi driver does not
/// keep the wrong NVIDIA one in.
#[test]
fn instalar_takes_the_wrong_nvidia_driver_out_when_what_cannot_go_in_is_not_nvidia_s() {
    let root = root("wrong-and-wifi");
    let items = [
        card(0x10de, Driver::Nvidia(Branch::Nouveau)),
        card(0x14e4, Driver::BroadcomWl),
    ];
    let mut fake = Fake::new(&root, &["nvidia-utils"]);
    fake.repository_linux = "";
    let said = install(&root, &fake, &items, None).unwrap_err();
    assert!(
        said.contains("listas de pacotes") && said.contains("Já foi removido: nvidia-utils."),
        "{said}"
    );
    assert_eq!(
        *fake.ran.borrow(),
        ["pacman -R --noconfirm nvidia-utils", "mkinitcpio -P"]
    );
}

/// What fails after a driver went out does not stop `instalar` there: the boot image is remade and
/// the next boot marked, and the person is told what went.
#[test]
fn a_failure_after_a_removal_still_remakes_the_boot_image_and_marks_the_next_boot() {
    let root = root("after-removal");
    fs::create_dir_all(root.join(DROP_IN).parent().unwrap()).unwrap();
    fs::create_dir_all(root.join(GRUBENV).parent().unwrap()).unwrap();
    fs::write(root.join(GRUBENV), "").unwrap();
    let mark = |what: &str| format!("grub-editenv {} {what}", root.join(GRUBENV).display());

    // the installation itself fails: safe video at the next boot
    fs::write(root.join(DROP_IN), "MODULES+=(nvidia)\n").unwrap();
    let mut fake = Fake::new(&root, &["nvidia-580xx-dkms", "nvidia-580xx-utils"]);
    fake.install_fails = true;
    let current = plan(Driver::Nvidia(Branch::Current));
    let said = install(&root, &fake, &current, None).unwrap_err();
    assert!(
        said.contains("não conseguiu instalar")
            && said.contains("Já foi removido: nvidia-580xx-dkms nvidia-580xx-utils."),
        "{said}"
    );
    let ran = fake.ran.borrow().clone();
    assert!(ran.contains(&"mkinitcpio -P".to_owned()), "{ran:?}");
    assert_eq!(ran.last(), Some(&mark("set koema_hw=seguro")));
    assert!(said.contains("vai entrar no vídeo seguro"), "{said}");
    assert!(!root.join(DROP_IN).exists(), "no module to put in the image");

    // the Wi-Fi driver cannot be fetched after the wrong NVIDIA one went
    fs::write(root.join(DROP_IN), "MODULES+=(nvidia)\n").unwrap();
    let items = [
        card(0x10de, Driver::Nvidia(Branch::Nouveau)),
        card(0x14e4, Driver::BroadcomWl),
    ];
    let mut fake = Fake::new(&root, &["nvidia-utils"]);
    fake.no_network = true;
    let said = install(&root, &fake, &items, None).unwrap_err();
    assert!(
        said.contains("Já foi removido: nvidia-utils.") && !said.contains("nada foi removido"),
        "{said}"
    );
    let ran = fake.ran.borrow().clone();
    assert!(ran.contains(&"mkinitcpio -P".to_owned()), "{ran:?}");
    assert_eq!(ran.last(), Some(&mark("unset koema_hw")));
    assert!(!root.join(DROP_IN).exists());
}

/// Until the repositories have the 580 branch, its card keeps the free driver: what keeps that off
/// goes out, no mark stays, and the Wi-Fi driver of the same machine is not held back.
#[test]
fn a_580_card_keeps_the_free_driver_while_koemaos_has_no_580_branch() {
    let root = root("no-580");
    fs::create_dir_all(root.join(GRUBENV).parent().unwrap()).unwrap();
    fs::write(root.join(GRUBENV), "").unwrap();
    let mark = |what: &str| format!("grub-editenv {} {what}", root.join(GRUBENV).display());
    let old = plan(Driver::Nvidia(Branch::Legacy580));

    let mut fake = Fake::new(&root, &["nvidia-utils"]);
    fake.no_580 = true;
    assert_eq!(install(&root, &fake, &old, None), Ok(restart()));
    assert_eq!(
        *fake.ran.borrow(),
        [
            "pacman -R --noconfirm nvidia-utils".to_owned(),
            "mkinitcpio -P".to_owned(),
            mark("unset koema_hw")
        ]
    );
    let said = without_580_notice(&fake, &old, None).unwrap();
    assert!(said.contains("driver aberto (nouveau)"), "{said}");

    let items = [
        card(0x10de, Driver::Nvidia(Branch::Legacy580)),
        card(0x14e4, Driver::BroadcomWl),
    ];
    let mut fake = Fake::new(&root, &[]);
    fake.no_580 = true;
    assert_eq!(install(&root, &fake, &items, None), Ok(restart()));
    assert!(
        fake.ran
            .borrow()
            .iter()
            .any(|command| command.contains("-S --needed --noconfirm broadcom-wl-dkms")),
        "{:?}",
        fake.ran.borrow()
    );

    // the hook of pacman, after a kernel update: no mark for a driver that does not exist
    let mut fake = Fake::new(&root, &[]);
    fake.no_580 = true;
    assert_eq!(after_transaction(&root, &fake, &old), Vec::<String>::new());
    assert_eq!(*fake.ran.borrow(), [mark("unset koema_hw")]);
    // with what keeps the free driver off, the safe video is still the way
    let mut fake = Fake::new(&root, &["nvidia-utils"]);
    fake.no_580 = true;
    assert!(!after_transaction(&root, &fake, &old).is_empty());
    assert_eq!(*fake.ran.borrow(), [mark("set koema_hw=seguro")]);

    // with no list downloaded nobody knows what the repositories have
    let mut fake = Fake::new(&root, &[]);
    fake.no_580 = true;
    fake.lists.set(false);
    let said = install(&root, &fake, &old, None).unwrap_err();
    assert!(said.contains("listas de pacotes"), "{said}");
    assert_eq!(without_580_notice(&fake, &old, None), None);
}

/// The trap of the 580 card: Steam holds the 32-bit library of the wrong driver until another
/// driver for it is there, and the person is told to restart once the wrong one is out.
#[test]
fn steam_does_not_keep_the_wrong_driver_of_a_580_card_in() {
    let root = root("580-steam");
    let trapped = ["steam", "nvidia-utils", "lib32-nvidia-utils"];
    let old = plan(Driver::Nvidia(Branch::Legacy580));

    let mut fake = Fake::new(&root, &trapped);
    fake.no_580 = true;
    let said = steam(&root, &fake, &old).unwrap_err();
    assert!(said.contains("Rode `sudo koema-hw instalar`"), "{said}");

    let said = install(&root, &fake, &old, None).unwrap().unwrap_or_default();
    assert!(said.contains("Reinicie o computador"), "{said}");
    assert_eq!(
        fake.ran.borrow()[..3],
        [
            "pacman -Sw --needed --noconfirm lib32-vulkan-nouveau",
            "pacman -S --needed --noconfirm lib32-vulkan-nouveau",
            "pacman -R --noconfirm lib32-nvidia-utils nvidia-utils",
        ]
    );
    // nothing to remove the next time, nothing to restart for
    assert_eq!(install(&root, &fake, &old, None), Ok(None));

    // with no network nothing goes out
    let mut fake = Fake::new(&root, &trapped);
    fake.no_580 = true;
    fake.no_network = true;
    let said = install(&root, &fake, &old, None).unwrap_err();
    assert!(said.contains("nada foi removido nem instalado"), "{said}");
    assert_eq!(
        *fake.ran.borrow(),
        ["pacman -Sw --needed --noconfirm lib32-vulkan-nouveau"]
    );
}

/// Steam and a wrong NVIDIA driver on a machine where another card's 32-bit driver is wanted.
#[test]
fn what_steam_asks_for_goes_in_first_only_when_none_is_there() {
    let root = root("instead");
    let items = [
        card(0x8086, Driver::System),
        card(0x10de, Driver::Nvidia(Branch::Nouveau)),
    ];
    // one that will stay is there already: the removal needs no network
    let installed = [
        "steam",
        "nvidia-utils",
        "lib32-nvidia-utils",
        "lib32-vulkan-intel",
    ];
    let mut fake = Fake::new(&root, &installed);
    fake.no_network = true;
    assert_eq!(install(&root, &fake, &items, None), Ok(restart()));
    assert_eq!(
        fake.ran.borrow()[0],
        "pacman -R --noconfirm lib32-nvidia-utils nvidia-utils"
    );
    // nothing to fetch it from: the sentence says where to look, and points at nothing above
    let fake = Fake::new(&root, &["steam", "nvidia-utils", "lib32-nvidia-utils"]);
    fake.multilib.set(false);
    let said = install(&root, &fake, &items, None).unwrap_err();
    assert!(
        said.contains("multilib") && !said.contains("logo acima"),
        "{said}"
    );
    assert!(fake.ran.borrow().is_empty(), "{:?}", fake.ran.borrow());
}

/// A current card beside one of the 580 branch: the current driver serves this machine, so nobody
/// is told to take it out, nor that the other card has the open driver; only that it has none.
#[test]
fn a_580_card_beside_a_current_one_is_not_told_to_take_the_driver_out() {
    let root = root("two-nvidia");
    let items = [
        card(0x10de, Driver::Nvidia(Branch::Current)),
        card(0x10de, Driver::Nvidia(Branch::Legacy580)),
    ];
    let mut fake = Fake::new(&root, &["nvidia-open", "nvidia-utils", "libva-nvidia-driver"]);
    fake.no_580 = true;
    let said = steam(&root, &fake, &items).unwrap().unwrap_or_default();
    assert!(said.contains("para a outra placa de vídeo"), "{said}");
    let said = without_580_notice(&fake, &items, None).unwrap();
    assert!(said.ends_with("ligue o monitor na placa mais nova."), "{said}");
    assert!(!said.contains("nouveau"), "{said}");
    // once the branch is in the repositories, nothing to tell
    fake.no_580 = false;
    assert_eq!(without_580_notice(&fake, &items, None), None);
}

/// With `mkinitcpio` failing the image on the disk is the old one, and may hold the old module:
/// the next boot is the safe video whatever the check finds. The same when the file of the modules
/// cannot be written.
#[test]
fn a_boot_image_that_was_not_remade_is_never_a_trial() {
    let root = root("image-fails");
    fs::create_dir_all(root.join(GRUBENV).parent().unwrap()).unwrap();
    fs::write(root.join(GRUBENV), "").unwrap();
    let seguro = format!(
        "grub-editenv {} set koema_hw=seguro",
        root.join(GRUBENV).display()
    );
    let current = plan(Driver::Nvidia(Branch::Current));

    for installed in [&["nvidia-580xx-dkms", "nvidia-580xx-utils"][..], &[][..]] {
        let _ = fs::remove_file(root.join(DROP_IN));
        let mut fake = Fake::new(&root, installed);
        *fake.images_have_module.borrow_mut() = true;
        fake.image_fails = true;
        let said = install(&root, &fake, &current, None).unwrap_err();
        assert!(
            said.contains("mkinitcpio") && said.contains("vai entrar no vídeo seguro"),
            "{said}"
        );
        assert_eq!(fake.ran.borrow().last(), Some(&seguro), "{installed:?}");
        // run again, as it says: there is nothing left to change, and the image is still remade
        fake.image_fails = false;
        fake.ran.borrow_mut().clear();
        assert_eq!(
            install(&root, &fake, &current, None),
            Ok(restart()),
            "{installed:?}"
        );
        assert!(
            fake.ran.borrow().contains(&"mkinitcpio -P".to_owned()),
            "{installed:?}"
        );
    }
    // the same where no proprietary driver is wanted, so that no check looks at the image
    let _ = fs::remove_file(root.join(DROP_IN));
    let old = plan(Driver::Nvidia(Branch::Nouveau));
    let mut fake = Fake::new(&root, &["nvidia-utils"]);
    fake.image_fails = true;
    install(&root, &fake, &old, None).unwrap_err();
    fake.image_fails = false;
    fake.ran.borrow_mut().clear();
    assert_eq!(install(&root, &fake, &old, None), Ok(restart()));
    assert!(fake.ran.borrow().contains(&"mkinitcpio -P".to_owned()));

    // a folder where the file of the modules goes
    let _ = fs::remove_file(root.join(DROP_IN));
    fs::create_dir_all(root.join(DROP_IN)).unwrap();
    let fake = Fake::new(&root, &["nvidia-580xx-dkms", "nvidia-580xx-utils"]);
    let said = install(&root, &fake, &current, None).unwrap_err();
    assert!(said.contains("Já foi removido"), "{said}");
    assert!(fake.ran.borrow().contains(&"mkinitcpio -P".to_owned()));
    assert_eq!(fake.ran.borrow().last(), Some(&seguro));
}

/// The 32-bit twin of the 580 utilities goes out with them; while the repositories do not have it,
/// a 580 card is not told that it is missing.
#[test]
fn the_32_bit_libraries_of_the_580_branch_leave_with_it() {
    let root = root("580-32");
    let in_580 = ["lib32-nvidia-580xx-utils", "nvidia-580xx-utils"];
    let fake = Fake::new(&root, &in_580);
    let current = plan(Driver::Nvidia(Branch::Current));
    assert_eq!(install(&root, &fake, &current, None), Ok(restart()));
    assert_eq!(
        fake.ran.borrow()[1],
        "pacman -R --noconfirm lib32-nvidia-580xx-utils nvidia-580xx-utils"
    );
    let old = plan(Driver::Nvidia(Branch::Legacy580));
    assert_eq!(without_32_notice(&root, &Fake::new(&root, &[]), &old), None);
}

/// A card of the 580 branch beside one that works: Steam goes in for the other.
#[test]
fn steam_goes_in_for_the_other_card_beside_one_of_the_580_branch() {
    let root = root("steam-580-laptop");
    let cards = [
        card(0x8086, Driver::System),
        card(0x10de, Driver::Nvidia(Branch::Legacy580)),
    ];
    // the 580 driver is in, as `koema-hw instalar` leaves it: it provides `nvidia-utils`
    let fake = Fake::new(&root, &["nvidia-580xx-utils"]);
    let said = steam(&root, &fake, &cards).unwrap().expect("a notice");
    assert!(said.contains("ramo 580"), "{said}");
    assert_eq!(
        *fake.ran.borrow(),
        ["pacman -S --needed steam lib32-vulkan-intel vulkan-intel"]
    );
}

/// What `pacman` marks as ignored is said in the person's language.
#[test]
fn steam_goes_in_with_an_ignored_package_waiting_in_any_language() {
    let root = root("steam-ignored");
    let fake = Fake::new(&root, &[]);
    fake.behind.set("linux 7.1.0-1 -> 7.2.0-1 [ignorado]\n");
    assert_eq!(steam(&root, &fake, &[card(0x8086, Driver::System)]), Ok(None));
}

#[test]
fn steam_says_why_it_did_not_go_in_without_lists_on_the_live_system_and_when_pacman_stops() {
    let intel = [card(0x8086, Driver::System)];
    let root = root("steam-why");
    let fake = Fake::new(&root, &[]);
    fake.lists.set(false);
    let said = steam(&root, &fake, &intel).unwrap_err();
    assert!(
        said.contains("listas de pacotes") && !said.contains("multilib"),
        "{said}"
    );
    // `pacman` ends with an error, the answer «no» among them
    let mut fake = Fake::new(&root, &[]);
    fake.refuse_32 = true;
    let said = steam(&root, &fake, &intel).unwrap_err();
    assert!(
        said.contains("«não»") && said.contains("logo acima") && said.contains("pacman -Syu"),
        "{said}"
    );
    fs::remove_file(root.join("boot/vmlinuz-linux")).unwrap();
    let fake = Fake::new(&root, &[]);
    let said = steam(&root, &fake, &intel).unwrap_err();
    assert!(said.contains("sistema vivo"), "{said}");
    assert!(fake.ran.borrow().is_empty(), "{:?}", fake.ran.borrow());
}

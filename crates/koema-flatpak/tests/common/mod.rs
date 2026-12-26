//! A flatpak installation of the test's own: its own folders, a private session bus, the system
//! helper of flatpak started on that bus (`FLATPAK_SYSTEM_HELPER_ON_SESSION`: polkit is not asked in
//! this mode), and a small OSTree repository made with `flatpak build-export` and signed with a key
//! made for the test. The system bus points to nothing, and every proxy to a closed port, so that
//! nothing reaches this machine's flatpak or the internet.
#![allow(dead_code)]

#[path = "../../../koema-shell/tests/short_dir/mod.rs"]
pub mod short_dir;

#[path = "../../../koema-shell/tests/executable_file/mod.rs"]
mod executable_file;

use std::{
    fs,
    io::Read,
    os::unix::{
        fs::{DirBuilderExt, MetadataExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use gio::prelude::*;
use koema_flatpak::Flatpak;

/// Set in a test binary that already runs under its `bwrap`.
pub const WRAPPED: &str = "KOEMA_TEST_WRAPPED";
const REVOKEFS: &str = "FLATPAK_DISABLE_REVOKEFS";

/// Every test binary that has this module runs under a `bwrap` with folders of the tests' own over the
/// person's one of gpg sockets and over `/var/tmp`. ostree checks signatures in gpg homes of its own,
/// whose names no test learns, and the folder gpg makes for each one's sockets outlives it; an install
/// leaves its cache folder in `/var/tmp` as well. Before `main`, so with one thread.
/// `KOEMA_TEST_WRAPPED=1 cargo test -p koema-flatpak` runs them unwrapped: with revokefs, as people
/// have it, and leaving those folders behind.
#[used]
#[unsafe(link_section = ".init_array")]
static WRAP_BEFORE_MAIN: extern "C" fn() = wrap;

extern "C" fn wrap() {
    if std::env::var_os(WRAPPED).is_some() {
        return;
    }
    let var_tmp = Path::new(env!("CARGO_TARGET_TMPDIR")).join("var-tmp");
    // what the runs before left in it; not under the counting test, whose own binary is using it
    if std::env::var_os("KOEMA_TEST_COUNTED").is_none() {
        let _ = fs::remove_dir_all(&var_tmp);
    }
    // without `bwrap` or user namespaces, the tests run as they are
    if let (Ok((mut bwrap, _)), Ok(exe)) = (shut_in(&var_tmp), std::env::current_exe()) {
        let _ = bwrap.arg(exe).args(std::env::args_os().skip(1)).env(WRAPPED, "1").exec();
    }
}

/// A `bwrap` that leaves the machine as it is but for the folder of gpg sockets, empty and its own, and
/// `/var/tmp`, which is `var_tmp`; and the first of the two. Or why there is none.
pub fn shut_in(var_tmp: &Path) -> Result<(Command, String), String> {
    let uid = fs::metadata("/proc/self").map_err(|e| e.to_string())?.uid();
    let dir = format!("/run/user/{uid}/gnupg");
    // where it is missing gpg would make it, and the tmpfs needs it
    if let Err(e) = fs::DirBuilder::new().mode(0o700).create(&dir)
        && e.kind() != std::io::ErrorKind::AlreadyExists
    {
        return Err(format!("{dir}: {e}"));
    }
    fs::create_dir_all(var_tmp).map_err(|e| format!("{}: {e}", var_tmp.display()))?;
    let bwrap = || {
        let mut c = Command::new("bwrap");
        // 0700 as the real one: gpg passes over a socket folder that others may open
        c.args(["--dev-bind", "/", "/", "--perms", "0700", "--tmpfs", &dir]);
        c.arg("--bind").arg(var_tmp).args(["/var/tmp", "--die-with-parent", "--"]);
        // shortcut: the wrapped install path skips revokefs (revokefs-fuse does not unmount inside a user
        // namespace); the unwrapped path, where bwrap is missing, still runs it
        c.env(REVOKEFS, "1");
        c
    };
    // the binary that runs again in there is to be seen in there: a build folder under `/var/tmp` is not
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    match bwrap().args(["test", "-x"]).arg(&exe).output() {
        Ok(o) if o.status.success() => Ok((bwrap(), dir)),
        Ok(o) if o.stderr.is_empty() => Err(format!("{} is not seen inside `bwrap`", exe.display())),
        Ok(o) => Err(String::from_utf8_lossy(&o.stderr).trim().to_string()),
        Err(e) => Err(format!("bwrap: {e}")),
    }
}

pub const HELPER: &str = env!("CARGO_BIN_EXE_koema-flatpak-ajudante");

pub fn cancel() -> gio::Cancellable {
    gio::Cancellable::new()
}

pub fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("koema-flatpak").join(name);
    let _ = Command::new("chmod").args(["-R", "u+rwx"]).arg(&dir).stderr(Stdio::null()).status();
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(command: &mut Command) -> String {
    let out = command.output().unwrap_or_else(|e| panic!("{command:?}: {e}"));
    assert!(out.status.success(), "{command:?}\n{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// One version of the test app.
pub struct App<'a> {
    pub id: &'a str,
    pub version: &'a str,
    pub branch: &'a str,
    /// Arguments of `flatpak build-finish`: `--share=network`, `--socket=x11`...
    pub finish: &'a [&'a str],
    /// Bytes of data that do not compress, so that the download takes a while.
    pub payload: usize,
    pub end_of_life: Option<&'a str>,
    /// The runtime goes in the repository too (once).
    pub runtime: bool,
}

impl Default for App<'_> {
    fn default() -> Self {
        App { id: "org.test.App", version: "1.0", branch: "stable", finish: &["--share=network"], payload: 0, end_of_life: None, runtime: true }
    }
}

pub struct Env {
    pub dir: PathBuf,
    pub sys: PathBuf,
    pub var_app: PathBuf,
    pub repo: PathBuf,
    pub gpg: PathBuf,
    /// Every home a key was made in, the one above and others a test asked for.
    homes: std::cell::RefCell<Vec<PathBuf>>,
    pub key: String,
    vars: Vec<(String, String)>,
    children: Vec<Child>,
}

impl Env {
    pub fn new(name: &str) -> Env {
        let dir = scratch(name);
        let path = |p: &str| {
            let d = dir.join(p);
            fs::create_dir_all(&d).unwrap();
            d
        };
        let (sys, gpg, run_dir) = (path("sys"), short_dir::fresh("gpg"), short_dir::fresh("run"));
        let _ = (path("usr"), path("data"), path("cfg"), path("cache"), path("home"));
        for private in [&gpg, &run_dir] {
            run(Command::new("chmod").arg("700").arg(private));
        }
        let var_app = path("home/.var/app");
        let bus = short_dir::fresh("bus").join("bus");
        let s = |p: &Path| p.to_string_lossy().into_owned();
        let vars = vec![
            ("HOME".to_string(), s(&dir.join("home"))),
            ("XDG_DATA_HOME".into(), s(&dir.join("data"))),
            ("XDG_CONFIG_HOME".into(), s(&dir.join("cfg"))),
            ("XDG_CACHE_HOME".into(), s(&dir.join("cache"))),
            ("XDG_RUNTIME_DIR".into(), s(&run_dir)),
            ("FLATPAK_SYSTEM_DIR".into(), s(&sys)),
            ("FLATPAK_USER_DIR".into(), s(&dir.join("usr"))),
            ("FLATPAK_CONFIG_DIR".into(), s(&dir.join("cfg/flatpak"))),
            ("FLATPAK_SYSTEM_HELPER_ON_SESSION".into(), "1".into()),
            ("DBUS_SESSION_BUS_ADDRESS".into(), format!("unix:path={}", bus.display())),
            ("DBUS_SYSTEM_BUS_ADDRESS".into(), "unix:path=/nonexistent".into()),
            ("GNUPGHOME".into(), s(&gpg)),
            ("https_proxy".into(), "http://127.0.0.1:1".into()),
            ("http_proxy".into(), "http://127.0.0.1:1".into()),
            ("all_proxy".into(), "http://127.0.0.1:1".into()),
            ("LC_ALL".into(), "C.UTF-8".into()),
        ];
        let mut env = Env { dir: dir.clone(), sys, var_app, repo: dir.join("repo"), gpg, homes: Default::default(), key: String::new(), vars, children: Vec::new() };
        env.start_bus(&bus);
        // the installation's repository, with Flathub marked as already applied so that flatpak does not add
        // the one from `/usr/share/flatpak/remotes.d`
        run(Command::new("ostree").arg(format!("--repo={}", env.sys.join("repo").display())).args(["init", "--mode=bare-user-only"]).env_clear());
        run(Command::new("ostree")
            .arg(format!("--repo={}", env.sys.join("repo").display()))
            .args(["config", "set", "core.xa.applied-remotes", "flathub;"])
            .env_clear());
        env.key = env.make_key();
        env.start_system_helper();
        env
    }

    fn start_bus(&mut self, bus: &Path) {
        let conf = self.dir.join("bus.conf");
        fs::write(
            &conf,
            format!(
                "<busconfig><type>session</type><listen>unix:path={}</listen><auth>EXTERNAL</auth>\
                 <policy context=\"default\"><allow send_destination=\"*\" eavesdrop=\"true\"/><allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>",
                bus.display()
            ),
        )
        .unwrap();
        let child = Command::new("dbus-daemon")
            .arg("--nofork")
            .arg(format!("--config-file={}", conf.display()))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .env_clear()
            .spawn()
            .expect("dbus-daemon");
        self.children.push(child);
        let start = Instant::now();
        while !bus.exists() {
            assert!(start.elapsed() < Duration::from_secs(10), "the private bus did not start");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn start_system_helper(&mut self) {
        let log = fs::File::create(self.dir.join("system-helper.log")).unwrap();
        let child = Command::new("/usr/lib/flatpak-system-helper")
            .args(["--session", "--no-idle-exit", "-v"])
            .env_clear()
            .envs(self.vars.clone())
            // what `shut_in` set on this run, and only then
            .envs(std::env::var_os(REVOKEFS).map(|v| (REVOKEFS, v)))
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .expect("flatpak-system-helper");
        self.children.push(child);
        let address = self.vars.iter().find(|(k, _)| k == "DBUS_SESSION_BUS_ADDRESS").unwrap().1.clone();
        let start = Instant::now();
        loop {
            let owned = gio::DBusConnection::for_address_sync(
                &address,
                gio::DBusConnectionFlags::AUTHENTICATION_CLIENT | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
                None,
                gio::Cancellable::NONE,
            )
            .ok()
            .and_then(|c| {
                c.call_sync(
                    Some("org.freedesktop.DBus"),
                    "/org/freedesktop/DBus",
                    "org.freedesktop.DBus",
                    "NameHasOwner",
                    Some(&("org.freedesktop.Flatpak.SystemHelper",).to_variant()),
                    None,
                    gio::DBusCallFlags::NONE,
                    1000,
                    gio::Cancellable::NONE,
                )
                .ok()
            })
            .and_then(|r| r.child_value(0).get::<bool>())
            .unwrap_or(false);
            if owned {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "the flatpak system helper did not start");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// A key for this test only, and its fingerprint.
    fn make_key(&self) -> String {
        self.make_key_in(&self.gpg)
    }

    pub fn make_key_in(&self, home: &Path) -> String {
        self.homes.borrow_mut().push(home.to_owned());
        run(Command::new("gpg").env("GNUPGHOME", home).args(["--batch", "--passphrase", "", "--quick-gen-key", "Test key", "rsa2048", "sign", "never"]));
        let colons = run(Command::new("gpg").env("GNUPGHOME", home).args(["--list-keys", "--with-colons"]));
        colons.lines().find(|l| l.starts_with("fpr")).unwrap().split(':').nth(9).unwrap().to_owned()
    }

    pub fn vars(&self) -> Vec<(String, String)> {
        self.vars.clone()
    }

    /// A `Command` that sees only this test's installation.
    pub fn cmd(&self, program: &str) -> Command {
        let mut c = Command::new(program);
        c.env_clear().env("PATH", "/usr/bin").envs(self.vars.clone());
        c
    }

    pub fn flatpak(&self) -> Flatpak {
        Flatpak::with(HELPER.into(), self.vars.clone(), self.var_app.clone())
    }

    /// The same, with another helper (a script of the test's).
    pub fn flatpak_with(&self, helper: &Path) -> Flatpak {
        Flatpak::with(helper.into(), self.vars.clone(), self.var_app.clone())
    }

    /// Puts the test runtime (once) and a version of an app in the repository `repo`, signed with `key`.
    pub fn publish(&self, repo: &Path, key: &str, home: &Path, app: &App) {
        let work = self.dir.join(format!("build-{}-{}-{}", app.id, app.version, app.branch));
        let _ = fs::remove_dir_all(&work);
        let sign = [format!("--gpg-sign={key}"), format!("--gpg-homedir={}", home.display())];
        let runtime = self.dir.join("runtime-build");
        if app.runtime && !repo.join("refs/heads/runtime").exists() {
            fs::create_dir_all(runtime.join("usr/bin")).unwrap();
            fs::create_dir_all(runtime.join("var")).unwrap();
            fs::create_dir_all(runtime.join("files")).unwrap();
            fs::write(runtime.join("usr/bin/hello"), "hi\n").unwrap();
            fs::write(runtime.join("metadata"), "[Runtime]\nname=org.test.Platform\nruntime=org.test.Platform/x86_64/1\nsdk=org.test.Platform/x86_64/1\n").unwrap();
            run(self.cmd("flatpak").env("GNUPGHOME", home).args(["build-export", "--runtime"]).args(&sign).arg(repo).arg(&runtime).arg("1"));
        }
        fs::create_dir_all(work.join("files/bin")).unwrap();
        fs::create_dir_all(work.join("files/share/applications")).unwrap();
        fs::create_dir_all(work.join("var")).unwrap();
        fs::write(work.join("files/bin/test"), format!("#!/bin/sh\necho {}\n", app.version)).unwrap();
        run(Command::new("chmod").arg("+x").arg(work.join("files/bin/test")));
        fs::write(
            work.join(format!("files/share/applications/{}.desktop", app.id)),
            format!("[Desktop Entry]\nType=Application\nName=Test App\nExec=test\nIcon={}\nCategories=Utility;\n", app.id),
        )
        .unwrap();
        // without an icon the catalogue's composer leaves the app out
        let icons = work.join("files/share/icons/hicolor/scalable/apps");
        fs::create_dir_all(&icons).unwrap();
        fs::write(
            icons.join(format!("{}.svg", app.id)),
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"64\" height=\"64\"><rect width=\"64\" height=\"64\" fill=\"#36c\"/></svg>",
        )
        .unwrap();
        // what the repository's AppStream branch is made from, in the shape Flathub's has: flatpak-builder
        // writes this file into the app, and `build-update-repo` collects it
        let xmls = work.join("files/share/app-info/xmls");
        fs::create_dir_all(&xmls).unwrap();
        let xml = xmls.join(format!("{}.xml", app.id));
        fs::write(
            &xml,
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<components version=\"0.16\" origin=\"flatpak\"><component type=\"desktop-application\"><id>{id}</id>\
                 <name>Test App</name><summary>An app for the tests</summary><developer_name>The tests</developer_name>\
                 <description><p>Only for the tests.</p></description><project_license>MIT</project_license>\
                 <url type=\"homepage\">https://example.invalid/</url><categories><category>Utility</category></categories>\
                 <launchable type=\"desktop-id\">{id}.desktop</launchable><releases><release version=\"{v}\" timestamp=\"1767225600\"/></releases>\
                 <bundle type=\"flatpak\" runtime=\"org.test.Platform/x86_64/1\" sdk=\"org.test.Platform/x86_64/1\">app/{id}/x86_64/{b}</bundle>\
                 <custom><value key=\"flathub::verification::verified\">true</value><value key=\"flathub::verification::method\">website</value></custom>\
                 </component></components>\n",
                id = app.id,
                v = app.version,
                b = app.branch
            ),
        )
        .unwrap();
        run(Command::new("gzip").arg("-f").arg(&xml));
        if app.payload > 0 {
            let mut data = vec![0u8; app.payload];
            fs::File::open("/dev/urandom").unwrap().read_exact(&mut data).unwrap();
            fs::write(work.join("files/payload.bin"), data).unwrap();
        }
        fs::write(
            work.join("metadata"),
            format!("[Application]\nname={}\nruntime=org.test.Platform/x86_64/1\nsdk=org.test.Platform/x86_64/1\ncommand=test\n", app.id),
        )
        .unwrap();
        run(self.cmd("flatpak").arg("build-finish").args(app.finish).arg(&work));
        let mut export = self.cmd("flatpak");
        export.env("GNUPGHOME", home).arg("build-export").args(&sign);
        if let Some(reason) = app.end_of_life {
            export.arg(format!("--end-of-life={reason}"));
        }
        run(export.arg(repo).arg(&work).arg(app.branch));
        run(self.cmd("flatpak").env("GNUPGHOME", home).arg("build-update-repo").args(&sign).arg(repo));
    }

    /// The test's own repository, signed with the test's key.
    pub fn publish_here(&self, app: &App) {
        self.publish(&self.repo, &self.key.clone(), &self.gpg.clone(), app);
    }

    pub fn public_key(&self, home: &Path, to: &Path) {
        let out = Command::new("gpg").env("GNUPGHOME", home).args(["--export", "--output"]).arg(to).output().unwrap();
        assert!(out.status.success());
    }

    /// Adds a remote with the CLI (the library adds only Flathub), trusting the key in `key_file`.
    pub fn add_remote(&self, name: &str, url: &str, key_file: &Path) {
        run(self.cmd("flatpak").args(["remote-add", "--system", "--if-not-exists", "--gpg-import"]).arg(key_file).arg(name).arg(url));
    }

    /// Adds a remote straight into the installation's repository, without asking it for anything
    /// (`flatpak remote-add` reads the summary and refuses one whose signature is wrong).
    pub fn add_remote_raw(&self, name: &str, url: &str, key_file: &Path) {
        let repo = format!("--repo={}", self.sys.join("repo").display());
        run(self.cmd("ostree").arg(&repo).args(["remote", "add", "--if-not-exists"]).arg(format!("--gpg-import={}", key_file.display())).arg(name).arg(url));
        run(self.cmd("ostree").arg(&repo).args(["config", "set"]).arg(format!("remote \"{name}\".gpg-verify-summary")).arg("true"));
    }

    /// The test's repository as a remote called `tr`.
    pub fn add_test_remote(&self) {
        let key = self.dir.join("tr.gpg");
        self.public_key(&self.gpg, &key);
        self.add_remote("tr", &format!("file://{}", self.repo.display()), &key);
    }

    pub fn flatpak_cli(&self, args: &[&str]) -> String {
        run(self.cmd("flatpak").arg("--system").args(args))
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        // the processes this test started, by their handles; and the daemons its GNUPGHOMEs started
        for child in self.children.iter_mut().rev() {
            let _ = child.kill();
            let _ = child.wait();
        }
        for home in self.homes.get_mut().iter() {
            stop_key_daemon(home);
        }
    }
}

/// A script that stands in for the helper.
pub fn fake_helper(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    executable_file::write_executable(&path, format!("#!/bin/sh\n{body}\n"));
    path
}

/// Stops the key daemon a `GNUPGHOME` started (by its folder, never by name), and removes the folder that
/// gpg made for its sockets in the user's own runtime one.
pub fn stop_key_daemon(home: &Path) {
    let _ = Command::new("gpgconf").arg("--homedir").arg(home).args(["--kill", &format!("gpg-{}{}", "ag", "ent")]).status();
    let _ = Command::new("gpgconf").arg("--homedir").arg(home).arg("--remove-socketdir").status();
}

/// A helper that is the real one under another process id the test knows: the script writes its own id
/// (which the `exec` keeps) where the test can read it.
pub fn pid_helper(dir: &Path, name: &str) -> (PathBuf, PathBuf) {
    let pid_file = dir.join(format!("{name}.pid"));
    let script = fake_helper(dir, name, &format!("echo $$ > '{}'\nexec '{HELPER}' \"$@\"", pid_file.display()));
    (script, pid_file)
}

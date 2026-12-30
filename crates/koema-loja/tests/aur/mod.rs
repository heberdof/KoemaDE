//! The AUR in the real window, against the fake PackageKit and a local server that plays the AUR:
//! the switch and what it asks, the search group, the page with the recipe in sight, the acceptance,
//! the Fila (dependencies, isolated build, installing the files) and the removal. Made-up recipes of
//! `arch=any` only, built in the library's own sandbox. Nothing here reaches the real AUR, nor this
//! machine's PackageKit, pacman, home or configuration: the Loja runs with the test's own folders
//! and bus, and its AUR is the address `KOEMA_LOJA_AUR` names (honoured only by a test build).

use super::*;

#[path = "../../../koema-aur/tests/common/mod.rs"]
pub mod aurcommon;

use aurcommon::{Resp, Server, TOY_PKGBUILD, snapshot, srcinfo};
use serde_json::json;
use std::io::Write;

const ONLY_TRUSTED: u64 = 1 << 1;
const SIMULATE: u64 = 1 << 2;

pub fn fake(world: &World) -> &private_packagekit::Packagekit {
    world.packagekit.as_ref().unwrap()
}

/// Where a test drives the stubs of the root helper and of the plan's `pacman` (see `with_koema_comp.rs`).
pub fn ajudante(world: &World) -> std::path::PathBuf {
    world.runtime_dir.join("aur-ajudante")
}

/// What the helper was given, one call per entry: `[sha256, path, sha256, path...]`.
pub fn helper_calls(world: &World) -> Vec<Vec<String>> {
    let text = std::fs::read_to_string(ajudante(world).join("calls")).unwrap_or_default();
    text.lines().map(|line| line.split(' ').map(str::to_owned).collect()).collect()
}

/// The helper has said `start`: pacman is running, and Cancelar is out of reach.
pub fn running(world: &World) -> bool {
    ajudante(world).join("running").exists()
}

/// The helper waits at the password window (a test holds it with `hold_password`).
pub fn waiting(world: &World) -> bool {
    ajudante(world).join("waiting").exists()
}

pub fn hold_password(world: &World) {
    std::fs::write(ajudante(world).join("hold-password"), "").unwrap();
}

pub fn let_password_go(world: &World) {
    let _ = std::fs::remove_file(ajudante(world).join("hold-password"));
}

/// pacman finishes: the helper ends well, and PackageKit then lists `names` as installed.
pub fn release(world: &World, names: &[&str]) {
    for name in names {
        // as the real PackageKit says it: installed, with no word of where it came from
        let package = private_packagekit::Package { id: format!("{name};1-1;any;installed"), summary: format!("The {name} package"), size: Some(1_000), info: 1 };
        fake(world).script.lock().unwrap().packages.push(package);
    }
    std::fs::write(ajudante(world).join("release"), "").unwrap();
}

/// The fake system: the default packages, the build tools installed, and `libaurfoo` in a repository.
pub fn packages(tools: bool) -> Vec<private_packagekit::Package> {
    use private_packagekit::Package;
    let mut list = default_packages();
    list.push(Package::listed("base-devel", "1-1", 5_000_000, tools));
    list.push(Package::listed("passt", "1-1", 1_000_000, tools));
    list.push(Package::listed("libaurfoo", "1.0-1", 2_000_000, false));
    list.push(Package::listed("coreutils", "9.0-1", 9_000_000, false));
    list
}

/// What a package says of itself to the AUR's interface.
pub fn pkg(name: &str, base: &str, version: &str, maintainer: serde_json::Value, modified: i64) -> serde_json::Value {
    json!({"Name": name, "PackageBase": base, "Version": version, "Description": "a made-up package",
        "NumVotes": 42, "Popularity": 1.5, "Maintainer": maintainer, "OutOfDate": null,
        "FirstSubmitted": 1_000_000_000, "LastModified": modified, "URLPath": "/x"})
}

/// A package of the made-up AUR: its info, its search and its recipe (a PKGBUILD and its `.SRCINFO`).
pub fn serve(server: &Server, name: &str, pkgbuild: &str, extra: &str) {
    let (version, maintainer) = ("1-1", json!("someone"));
    let one = json!({"version": 5, "type": "multiinfo", "resultcount": 1, "results": [pkg(name, name, version, maintainer.clone(), 1_700_000_000)]});
    server.set(&format!("/rpc/v5/info?arg%5B%5D={name}"), Resp::json(one));
    let found = json!({"version": 5, "type": "search", "resultcount": 1, "results": [pkg(name, name, version, maintainer, 1_700_000_000)]});
    server.set(&format!("/rpc/v5/search/{name}?by=name-desc"), Resp::json(found));
    serve_recipe(server, name, pkgbuild, extra);
}

pub fn serve_recipe(server: &Server, name: &str, pkgbuild: &str, extra: &str) {
    let files = [("PKGBUILD", pkgbuild.to_owned()), (".SRCINFO", srcinfo(name, "1-1", extra))];
    let files: Vec<(&str, &str)> = files.iter().map(|(n, t)| (*n, t.as_str())).collect();
    server.set(&format!("/cgit/aur.git/snapshot/{name}.tar.gz"), Resp::ok(snapshot(name, &files)));
}

/// A harmless PKGBUILD that builds a package called `name` of nothing.
pub fn toy(name: &str, extra: &str, functions: &str) -> String {
    let base = TOY_PKGBUILD.replace("pkgname=toy", &format!("pkgname={name}")).replace("/usr/bin/toy", &format!("/usr/bin/{name}"));
    format!("{base}{extra}\n{functions}\n")
}

/// What pacman says of a name to the user: these are in a repository, nothing else is (the machine's
/// own databases are never asked).
fn pacman_of_the_tests() -> String {
    static PATH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    PATH.get_or_init(|| {
        let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("pacman-dos-testes-{}", std::process::id()));
        crate::executable_file::write_executable(&path, "#!/bin/sh\ncase \"$3\" in bash|coreutils|libaurfoo|htop|git) exit 0;; esac\nexit 1\n");
        path.display().to_string()
    })
    .clone()
}

/// A made-up `pacman` and `pacman-conf` with sync databases, in a folder of their own: the Loja asks
/// them (never the machine's) which dependencies the installed packages satisfy (`-T`) and which
/// repository packages answer the others (`-Sp`, and `extra.db`). What the packages `list` say is
/// installed satisfies; the others are in `extra`, and `provides` says which names they provide (the
/// first is pacman's pick). Every call is logged in `log`. Returns the environment that names it.
pub fn pacman_dir(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("pacman-{name}-{}", std::process::id()))
}

/// The fake `pacman` of the test `name` is let go when the test ends, by a failure too: it would wait for ever.
struct LetGo(&'static str);

impl Drop for LetGo {
    fn drop(&mut self) {
        for file in ["hold-one", "held"] {
            let _ = std::fs::remove_file(pacman_dir(self.0).join(file));
        }
    }
}

pub fn pacman_env(name: &str, list: &[private_packagekit::Package], provides: &[(&str, &[&str])]) -> Vec<(&'static str, String)> {
    let dir = pacman_dir(name);
    let stage = dir.join("stage");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sync")).unwrap();
    let (mut installed, mut names, mut picks) = (String::new(), String::new(), String::new());
    for package in list {
        let pkg = package.id.split(';').next().unwrap().to_owned();
        let gives: Vec<&str> = provides.iter().filter(|(_, who)| who.contains(&pkg.as_str())).map(|(what, _)| *what).collect();
        if package.info == 1 {
            installed += &format!("{pkg}\n{}", gives.iter().map(|g| format!("{g}\n")).collect::<String>());
            continue;
        }
        names += &format!("{pkg}\n");
        let desc = format!("%NAME%\n{pkg}\n\n%VERSION%\n1-1\n\n%PROVIDES%\n{}\n", gives.iter().map(|g| format!("{g}=27")).collect::<Vec<_>>().join("\n"));
        std::fs::create_dir_all(stage.join(format!("{pkg}-1-1"))).unwrap();
        std::fs::write(stage.join(format!("{pkg}-1-1/desc")), desc).unwrap();
    }
    for (what, who) in provides {
        picks += &format!("{what} {}\n", who[0]);
    }
    for (file, text) in [("installed", installed), ("names", names), ("picks", picks)] {
        std::fs::write(dir.join(file), text).unwrap();
    }
    std::fs::create_dir_all(&stage).unwrap();
    let packed = std::process::Command::new("tar").args(["--sort=name", "-czf"]).arg(dir.join("sync/extra.db")).arg("-C").arg(&stage).arg(".").status().unwrap();
    assert!(packed.success());
    let script = "#!/bin/sh\nd=$(dirname \"$0\")\necho \"$@\" >> \"$d/log\"\nwhile [ -e \"$d/hold\" ]; do sleep 0.02; done\nmv \"$d/hold-one\" \"$d/held\" 2>/dev/null && while [ -e \"$d/held\" ]; do sleep 0.02; done\ncase \"$1\" in\n-T) shift; [ \"$1\" = -- ] && shift; rc=0\n  for a in \"$@\"; do n=${a%%[<>=]*}; grep -qx -- \"$n\" \"$d/installed\" || { echo \"$a\"; rc=127; }; done; exit $rc;;\n-Sp) for a in \"$@\"; do :; done; n=${a%%[<>=]*}\n  p=$(grep \"^$n \" \"$d/picks\" | cut -d' ' -f2); [ -n \"$p\" ] && { echo \"$p\"; exit 0; }\n  grep -qx -- \"$n\" \"$d/names\" && { echo \"$n\"; exit 0; }; exit 1;;\n--repo-list) echo extra; exit 0;;\nesac\nexit 1\n";
    for program in ["pacman", "pacman-conf"] {
        crate::executable_file::write_executable(dir.join(program), script);
    }
    vec![("KOEMA_LOJA_PACMAN_DIR", dir.display().to_string()), ("KOEMA_LOJA_PACMAN_SYNC", dir.join("sync").display().to_string())]
}

pub fn setup(server: &Server) -> Setup {
    let list = packages(true);
    let mut extra_env = vec![("KOEMA_LOJA_AUR", server.host(1)), ("KOEMA_PACMAN", pacman_of_the_tests())];
    // one for all the tests of the process: they run in parallel
    static DEFAULT: std::sync::OnceLock<Vec<(&'static str, String)>> = std::sync::OnceLock::new();
    extra_env.extend(DEFAULT.get_or_init(|| pacman_env("padrao", &list, &[])).clone());
    Setup { files: vec![("store.toml", "[sources]\naur = true\n")], extra_env, packages: Some(list), ..Setup::default() }
}

/// Types `query` in the search and waits for the AUR's group.
pub fn search(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, query: &str) {
    koema_comp.chord(loja, &[CTRL, F]);
    // what was typed before goes: Ctrl+A is "A" of evdev (30)
    koema_comp.chord(loja, &[CTRL, 30]);
    koema_comp.type_text(loja, query);
    koema_comp.until(loja, &world.seen, "the AUR's group", |s| s.find("heading", "Do AUR").is_some() || s.says("Do AUR"));
}

pub fn has(screen: &seen::Screen, part: &str) -> bool {
    screen.nodes().iter().any(|n| n.name.contains(part))
}

/// Presses the button `name` with the keyboard: Tab until it has it, then Enter.
pub fn press(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, name: &str) {
    for _ in 0..60 {
        let screen = koema_comp.read(loja, &world.seen);
        if screen.find("button", name).is_some_and(|button| button.focused) {
            koema_comp.type_key(loja, ENTER);
            return;
        }
        koema_comp.type_key(loja, TAB);
    }
    panic!("the keyboard never reached {name}");
}

pub fn click(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, role: &str, name: &str) {
    let screen = koema_comp.until(loja, &world.seen, &format!("{role} {name}"), |s| s.find(role, name).is_some_and(|n| n.sensitive));
    seen_click(world, &screen, role, name);
}

#[test]
fn with_the_source_off_nothing_of_the_aur_is_asked_and_no_group_is_shown() {
    let server = Server::start();
    serve(&server, "toyaur", &toy("toyaur", "", ""), "");
    let off = Setup { files: vec![], ..setup(&server) };
    let (mut koema_comp, mut loja, world) = open("aur-desligado", &off);
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_text(&mut loja, "toyaur");
    koema_comp.until(&mut loja, &world.seen, "the results", |s| has(s, "Resultados para"));
    // longer than the AUR's idle time and the other packages' delay
    koema_comp.wait(&mut loja, Duration::from_millis(1500));
    let page = koema_comp.read(&mut loja, &world.seen);
    assert!(!has(&page, "Do AUR"), "{}", page.dump());
    assert!(server.hits().is_empty(), "the AUR was asked with the source off: {:?}", server.hits());
    // its page, if somebody got there, says it is off and asks nothing either
    pictures::section(&mut koema_comp, &mut loja, &world, "Configurações");
    let settings = koema_comp.until(&mut loja, &world.seen, "Configurações", |s| s.find("switch", "AUR").is_some());
    assert!(!settings.find("switch", "AUR").unwrap().chosen);
    assert!(server.hits().is_empty());
}

#[test]
fn turning_the_aur_on_says_what_it_is_asks_with_cancelar_first_and_counts_as_on_only_after_the_tools() {
    let server = Server::start();
    let tools = Setup { files: vec![], packages: Some(packages(false)), ..setup(&server) };
    let (mut koema_comp, mut loja, world) = open("aur-ligar", &tools);
    let store = world.config.join("store.toml");
    pictures::section(&mut koema_comp, &mut loja, &world, "Configurações");
    let page = koema_comp.until(&mut loja, &world.seen, "Configurações", |s| s.find("switch", "AUR").is_some());
    seen_click(&world, &page, "switch", "AUR");
    let page = koema_comp.until(&mut loja, &world.seen, "the question", |s| s.find("button", "Ligar o AUR").is_some());
    for part in ["qualquer pessoa pode enviar", "Ninguém do KoemaOS nem do Arch Linux", "senha de administrador", "demora mais", "vai para o site aur.archlinux.org", "base-devel, passt"] {
        assert!(has(&page, part), "{part}: {}", page.dump());
    }
    // the size is the simulation's: 5 MB + 1 MB of the fake, in 2 packages
    koema_comp.until(&mut loja, &world.seen, "the size", |s| has(s, "2 pacotes") && s.find("button", "Ligar o AUR").is_some_and(|b| b.sensitive));
    // Cancelar is where the keyboard is, and says no
    let page = koema_comp.read(&mut loja, &world.seen);
    assert!(page.find("button", "Cancelar").unwrap().focused);
    // the question is one dialog for a screen reader: the first sentence is its name, the rest
    // (with the size, once it is known) its description, and none of it is said twice
    let dialog = page.all("dialog").into_iter().find(|node| node.name.contains("qualquer pessoa pode enviar")).unwrap_or_else(|| panic!("{}", page.dump()));
    let said = world.seen.description(dialog);
    for part in ["senha de administrador", "demora mais", "vai para o site aur.archlinux.org", "2 pacotes"] {
        assert!(said.contains(part) && !dialog.name.contains(part), "{part}: {said}");
    }
    assert!(!store.exists() || !std::fs::read_to_string(&store).unwrap().contains("aur = true"));
    koema_comp.until(&mut loja, &world.seen, "the switch waits, off", |s| s.find("switch", "AUR").is_some_and(|s| !s.chosen));
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.until(&mut loja, &world.seen, "the question closed", |s| s.find("button", "Ligar o AUR").is_none());
    // only the simulation that said the size
    assert!(fake(&world).asked_of("InstallPackages").iter().all(|c| c.flags & SIMULATE != 0 && c.flags & ONLY_TRUSTED != 0));
    // yes: the tools go through the Fila, trusted, and only then is the source on
    let page = koema_comp.read(&mut loja, &world.seen);
    seen_click(&world, &page, "switch", "AUR");
    click(&mut koema_comp, &mut loja, &world, "button", "Ligar o AUR");
    koema_comp.run_until(&mut loja, "the tools install", |_| fake(&world).updating());
    let calls = fake(&world).asked_of("InstallPackages");
    assert!(calls.iter().all(|c| c.flags & ONLY_TRUSTED != 0), "{calls:?}");
    assert!(calls.iter().any(|c| c.flags & SIMULATE == 0), "{calls:?}");
    assert!(calls.last().unwrap().ids.iter().any(|id| id.starts_with("base-devel;")) && calls.last().unwrap().ids.iter().any(|id| id.starts_with("passt;")));
    assert!(!store.exists() || !std::fs::read_to_string(&store).unwrap().contains("aur = true"), "on before the tools");
    fake(&world).finish();
    koema_comp.run_until(&mut loja, "the source is on", |_| std::fs::read_to_string(&store).is_ok_and(|t| t.contains("aur = true")));
    let page = koema_comp.until(&mut loja, &world.seen, "the switch is on", |s| s.find("switch", "AUR").is_some_and(|s| s.chosen));
    // turning it off removes nothing and says what stays
    seen_click(&world, &page, "switch", "AUR");
    let page = koema_comp.until(&mut loja, &world.seen, "what stays", |s| has(s, "Nada foi removido"));
    assert!(has(&page, "continuam no computador"), "{}", page.dump());
    koema_comp.run_until(&mut loja, "off", |_| std::fs::read_to_string(&store).is_ok_and(|t| !t.contains("aur =")));
    assert!(fake(&world).asked_of("RemovePackages").is_empty());
}

#[test]
fn in_the_live_session_the_aur_does_not_install_the_tools() {
    let server = Server::start();
    let live = std::env::temp_dir();
    let tools = Setup {
        files: vec![],
        packages: Some(packages(false)),
        extra_env: vec![("KOEMA_LOJA_AUR", server.host(1)), ("KOEMA_LIVE_SESSION", live.display().to_string())],
        ..setup(&server)
    };
    let (mut koema_comp, mut loja, world) = open("aur-ao-vivo", &tools);
    pictures::section(&mut koema_comp, &mut loja, &world, "Configurações");
    let page = koema_comp.until(&mut loja, &world.seen, "Configurações", |s| s.find("switch", "AUR").is_some());
    seen_click(&world, &page, "switch", "AUR");
    let page = koema_comp.until(&mut loja, &world.seen, "the live session said", |s| has(s, "sessão ao vivo"));
    assert!(page.find("button", "Ligar o AUR").is_none(), "{}", page.dump());
    assert!(fake(&world).asked().iter().all(|c| c.method != "InstallPackages"));
    assert!(!world.config.join("store.toml").exists());
}

#[test]
fn the_search_asks_the_aur_when_the_typing_stops_and_only_for_the_last_text() {
    let server = Server::start();
    serve(&server, "toyaur", &toy("toyaur", "", ""), "");
    let (mut koema_comp, mut loja, world) = open("aur-busca", &setup(&server));
    search(&mut koema_comp, &mut loja, &world, "toyaur");
    let page = koema_comp.until(&mut loja, &world.seen, "the row", |s| s.all("list item").iter().any(|n| n.name == "toyaur"));
    assert!(has(&page, "a made-up package"), "{}", page.dump());
    // the whole word was typed key by key: only the last text was asked
    let hits = server.hits();
    assert!(hits.iter().all(|h| h.starts_with("/rpc/v5/search/toyaur")), "{hits:?}");
    assert_eq!(hits.len(), 1, "{hits:?}");
    // a failure is one quiet line, and the other results are not in the way
    koema_comp.chord(&mut loja, &[CTRL, F]);
    for _ in 0..6 {
        koema_comp.type_key(&mut loja, BACKSPACE);
    }
    server.set("/rpc/v5/search/cantiga?by=name-desc", Resp::status(500));
    koema_comp.type_text(&mut loja, "cantiga");
    let page = koema_comp.until(&mut loja, &world.seen, "the quiet line", |s| has(s, "Não consegui procurar no AUR"));
    assert!(page.all("list item").iter().any(|n| n.name.starts_with("Cantiga")), "{}", page.dump());
}

/// Opens the page of the AUR package `name` from the search.
pub fn open_page(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, name: &str) -> seen::Screen {
    search(koema_comp, loja, world, name);
    koema_comp.until(loja, &world.seen, "the row", |s| s.all("list item").iter().any(|n| n.name == name));
    // the keyboard: out of the search into the page, to the row, and Enter
    koema_comp.type_key(loja, DOWN);
    for _ in 0..40 {
        if koema_comp.read(loja, &world.seen).all("list item").iter().any(|row| row.focused && row.name == name) {
            break;
        }
        koema_comp.type_key(loja, TAB);
    }
    koema_comp.type_key(loja, ENTER);
    koema_comp.until(loja, &world.seen, "the page", |s| s.find("heading", name).is_some() && s.find("button", "Voltar").is_some())
}


/// Opens the Fila's page from the sidebar with the keyboard.
fn open_the_fila(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World) {
    koema_comp.chord(loja, &[CTRL, F]);
    koema_comp.chord(loja, &[SHIFT, TAB]);
    let screen = koema_comp.read(loja, &world.seen);
    if !screen.all("list item").iter().any(|row| row.focused && row.name.starts_with("Fila")) {
        koema_comp.type_key(loja, UP);
    }
    koema_comp.type_key(loja, ENTER);
}

fn record_of(world: &World, base: &str) -> std::path::PathBuf {
    world.runtime_dir.join("data/koema/aur").join(base)
}

fn work_of(world: &World) -> std::path::PathBuf {
    world.runtime_dir.join("cache/koema/aur-work")
}

/// What is left of builds: the private folders, which must be none once a request is over.
fn leftovers(world: &World) -> Vec<String> {
    std::fs::read_dir(work_of(world))
        .map(|dir| dir.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n != ".lock").collect())
        .unwrap_or_default()
}

/// The text of the file `name` of the page shown.
fn file_text(world: &World, screen: &seen::Screen, name: &str) -> String {
    world.seen.text(screen.find("text box", &format!("Arquivo {name}")).unwrap_or_else(|| panic!("{name}: {}", screen.dump())))
}

/// The title of the window of the recipe.
pub const WINDOW: &str = "Receita da comunidade (AUR)";

/// The page's own button is there and within reach: the page is ready to be read.
pub fn ready(screen: &seen::Screen) -> bool {
    screen.find("button", "Instalar").is_some_and(|b| b.sensitive)
}

/// What is inside the window of the recipe (nothing, while it is not up).
pub fn window_of(screen: &seen::Screen) -> seen::Screen {
    screen.named("dialog", WINDOW)
}

/// The page's button `button` opens the window; its yes is out of reach for a moment, which passes.
/// The page of a package that is installed here: Remover is there.
pub fn installed_here(screen: &seen::Screen) -> bool {
    screen.find("button", "Remover").is_some()
}

pub fn open_window(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, button: &str) -> seen::Screen {
    click(koema_comp, loja, world, "button", button);
    koema_comp.until(loja, &world.seen, "the window", |s| s.find("dialog", WINDOW).is_some());
    koema_comp.wait(loja, Duration::from_millis(900));
    koema_comp.read(loja, &world.seen)
}

/// The yes of the window (`Instalar` or `Atualizar`).
pub fn say_yes(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, yes: &str) {
    let screen = koema_comp.until(loja, &world.seen, "the yes", |s| window_of(s).find("button", yes).is_some_and(|b| b.sensitive));
    seen_click(world, &window_of(&screen), "button", yes);
}

fn accept(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World) {
    open_window(koema_comp, loja, world, "Instalar");
    say_yes(koema_comp, loja, world, "Instalar");
}

#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn the_page_has_the_button_at_the_top_and_the_window_shows_the_recipe_as_plain_text_with_the_marks_the_findings_and_the_caveat() {
    let server = Server::start();
    serve(&server, "toyaur", &toy("toyaur", "# hidden: \u{202E}x\u{200b}y\n", ""), "");
    let (mut koema_comp, mut loja, world) = open("aur-pagina", &setup(&server));
    open_page(&mut koema_comp, &mut loja, &world, "toyaur");
    let page = koema_comp.until(&mut loja, &world.seen, "the button", ready);
    for part in ["Mantenedor", "someone", "Votos", "42", "Última mudança", "AUR, receita da comunidade", "1-1"] {
        assert!(has(&page, part), "{part}: {}", page.dump());
    }
    // the recipe is not on the page: the button is, at the top, before what the AUR says
    assert!(page.find("text box", "Arquivo PKGBUILD").is_none() && !has(&page, "A leitura achou") && !has(&page, "Os arquivos da receita"), "{}", page.dump());
    let at = |role: &str, name: &str| page.nodes().iter().position(|n| n.role == role && n.name == name).unwrap_or_else(|| panic!("{name}: {}", page.dump()));
    assert!(at("heading", "toyaur") < at("button", "Instalar") && at("button", "Instalar") < at("label", "O que o AUR diz"), "{}", page.dump());
    // one window: its sentence, the reading's result with the caveat, the link to the recipe, the two buttons
    let page = open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    let window = window_of(&page);
    for part in ["Ao aceitar, você diz", "A leitura achou", "Não ver nada não quer dizer que a receita seja segura"] {
        assert!(has(&window, part), "{part}: {}", page.dump());
    }
    for button in ["Ver a receita", "Cancelar", "Instalar"] {
        assert!(window.find("button", button).is_some(), "{button}: {}", page.dump());
    }
    // the files wait behind "Ver a receita"
    assert!(page.find("text box", "Arquivo PKGBUILD").is_none(), "{}", page.dump());
    // a screen reader enters a finding and hears its severity and title, then the explanation
    let groups: Vec<_> = window.all("panel").into_iter().chain(window.all("grouping")).chain(window.all("group")).filter(|g| g.name.starts_with("Perigo: ") || g.name.starts_with("Atenção: ") || g.name.starts_with("Aviso: ")).collect();
    assert!(!groups.is_empty(), "{}", page.dump());
    for group in &groups {
        assert!(!world.seen.description(group).is_empty(), "{}", group.name);
    }
    // each finding leads to its line: the recipe opens and the file's text has the keyboard
    let go = window.all("button").into_iter().find(|b| b.name.starts_with("Ver a linha")).unwrap_or_else(|| panic!("{}", page.dump()));
    world.seen.click(go);
    let page = koema_comp.until(&mut loja, &world.seen, "the line", |s| s.find("text box", "Arquivo PKGBUILD").is_some_and(|t| t.focused));
    // the hidden characters are marks, never characters
    let text = file_text(&world, &page, "PKGBUILD");
    assert!(text.contains("pkgname=toyaur") && text.contains("⟨U+202E⟩") && text.contains("⟨U+200B⟩"), "{text}");
    assert!(!text.contains('\u{202E}') && !text.contains('\u{200b}'));
    // nothing was accepted by looking, and the AUR was asked only for this page's package
    assert!(!record_of(&world, "toyaur").exists());
    assert!(server.hits().iter().all(|h| h.contains("toyaur")), "{:?}", server.hits());
}

/// "Ver a linha" of a finding, near the top, in the middle or at the end of a recipe, by the button's
/// accessibility action and by the keyboard, and again in the same window: the line is in sight, in its file's
/// box and in the part of the window that scrolls, however the window is still being laid out when it is asked
/// for.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn ver_a_linha_leaves_the_line_in_sight_every_time() {
    let server = Server::start();
    // the name, how many lines are over the finding's and under it, and how many times: it was missed about one
    // time in five, by the keyboard, at the end of a long recipe, and one in seven when asked for again at the
    // end of a short one
    let recipes = [("toyshort", 1, 0, 6), ("toymiddle", 20, 5, 2), ("toylong", 60, 300, 2), ("toyend", 120, 0, 8)];
    for (name, over, under, _) in recipes {
        let lines = |many: usize| (1..=many).map(|n| format!("# line {n}\n")).collect::<String>();
        serve(&server, name, &toy(name, &format!("{}# hidden: \u{202E}x\n{}", lines(over), lines(under)), ""), "");
    }
    let (mut koema_comp, mut loja, world) = open("aur-ver-linha", &setup(&server));
    let mut wrong = Vec::new();
    for (name, .., rounds) in recipes {
        open_page(&mut koema_comp, &mut loja, &world, name);
        koema_comp.until(&mut loja, &world.seen, "the button", ready);
        for round in 0..rounds {
            let page = open_window(&mut koema_comp, &mut loja, &world, "Instalar");
            let go = window_of(&page).all("button").into_iter().find(|b| b.name.starts_with("Ver a linha")).cloned().unwrap_or_else(|| panic!("{}", page.dump()));
            for time in ["first", "again"] {
                if round == 0 {
                    world.seen.click(&go);
                } else {
                    press(&mut koema_comp, &mut loja, &world, &go.name);
                }
                koema_comp.until(&mut loja, &world.seen, "the file", |s| s.find("text box", "Arquivo PKGBUILD").is_some_and(|t| t.focused));
                // what scrolls has scrolled
                koema_comp.wait(&mut loja, Duration::from_millis(700));
                let page = koema_comp.read(&mut loja, &world.seen);
                let text = file_text(&world, &page, "PKGBUILD");
                let at = text.chars().position(|c| c == '⟨').expect("the mark") as i32;
                wrong.extend(out_of_sight(&world, &page, at).map(|said| format!("{name}, round {round}, {time}: {said}")));
                // away from the line, in the file and in the window, for the next time
                koema_comp.chord(&mut loja, &[CTRL, HOME]);
            }
            koema_comp.type_key(&mut loja, ESC);
            koema_comp.until(&mut loja, &world.seen, "closed", |s| s.find("dialog", WINDOW).is_none());
        }
    }
    assert!(wrong.is_empty(), "the line is out of sight: {wrong:#?}");
}

#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn cancelar_in_the_window_touches_nothing_and_the_keyboard_goes_back_to_the_button() {
    let server = Server::start();
    serve(&server, "toyaur", &toy("toyaur", "", ""), "");
    let (mut koema_comp, mut loja, world) = open("aur-janela-cancelar", &setup(&server));
    open_page(&mut koema_comp, &mut loja, &world, "toyaur");
    koema_comp.until(&mut loja, &world.seen, "the button", ready);
    // by the button: the keyboard starts on Cancelar, and Enter on it closes
    let page = open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    assert!(window_of(&page).find("button", "Cancelar").is_some_and(|b| b.focused), "{}", page.dump());
    // a clean recipe: the reading says it found nothing, and the files are still behind the link
    assert!(has(&window_of(&page), "A leitura não achou nada") && !has(&window_of(&page), "Ver a linha"), "{}", page.dump());
    koema_comp.type_key(&mut loja, ENTER);
    let page = koema_comp.until(&mut loja, &world.seen, "closed", |s| s.find("dialog", WINDOW).is_none());
    // the focus is where it was: on the page's button
    assert!(page.find("button", "Instalar").is_some_and(|b| b.focused), "{}", page.dump());
    // by Esc
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.until(&mut loja, &world.seen, "closed by Esc", |s| s.find("dialog", WINDOW).is_none());
    // nothing was accepted, built, asked of the system or left behind
    assert!(!record_of(&world, "toyaur").exists());
    assert!(real_calls(&world).is_empty() && helper_calls(&world).is_empty() && leftovers(&world).is_empty());
    assert!(fake(&world).asked().iter().all(|c| c.method != "InstallFiles" && c.method != "InstallPackages"));
}

#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn a_recipe_that_changes_while_it_is_read_is_shown_again_and_nothing_is_accepted() {
    let server = Server::start();
    serve(&server, "toyaur", &toy("toyaur", "", ""), "");
    let (mut koema_comp, mut loja, world) = open("aur-mudou", &setup(&server));
    open_page(&mut koema_comp, &mut loja, &world, "toyaur");
    koema_comp.until(&mut loja, &world.seen, "the button", ready);
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    // somebody pushes a new recipe while the person reads
    serve_recipe(&server, "toyaur", &toy("toyaur", "# a line that was not here\n", ""), "");
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    // the window comes back with the new recipe and says so
    let page = koema_comp.until(&mut loja, &world.seen, "the new one", |s| has(&window_of(s), "A receita mudou enquanto você lia"));
    assert!(window_of(&page).find("button", "Ver a receita").is_some(), "{}", page.dump());
    world.seen.click(window_of(&page).find("button", "Ver a receita").unwrap());
    let page = koema_comp.until(&mut loja, &world.seen, "files", |s| s.find("text box", "Arquivo PKGBUILD").is_some());
    assert!(file_text(&world, &page, "PKGBUILD").contains("a line that was not here"), "{}", page.dump());
    assert!(!record_of(&world, "toyaur").exists(), "nothing is accepted that was not seen");
    assert!(fake(&world).asked().iter().all(|c| c.method != "InstallFiles" && c.method != "InstallPackages"));
    assert!(leftovers(&world).is_empty());
}

#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn what_was_accepted_is_what_is_built_and_installed_and_the_build_leaves_nothing_behind() {
    let server = Server::start();
    let pkgbuild = toy("toyaur", "", "");
    serve(&server, "toyaur", &pkgbuild, "");
    let (mut koema_comp, mut loja, world) = open("aur-instalar", &setup(&server));
    open_page(&mut koema_comp, &mut loja, &world, "toyaur");
    koema_comp.until(&mut loja, &world.seen, "the review", ready);
    accept(&mut koema_comp, &mut loja, &world);
    // the real call for the file, after the simulation: the password is asked now
    koema_comp.run_until(&mut loja, "the files are installing", |_| running(&world));
    // pacman runs: Cancelar is out of reach, and the line says what is being done
    let page = koema_comp.until(&mut loja, &world.seen, "the Fila's line", |s| has(s, "Ver o que a montagem escreveu") && has(s, "Instalando o pacote"));
    assert!(has(&page, "AUR") && page.find("button", "Cancelar").is_none_or(|b| !b.sensitive), "{}", page.dump());
    // the helper got the hash and the path of the file the build left, and nothing else
    let calls = helper_calls(&world);
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0].len(), 2, "{calls:?}");
    let file = calls[0][1].clone();
    assert!(file.contains("/aur-work/") && file.ends_with("/out/toyaur-1-1-any.pkg.tar.xz"), "{file}");
    assert_eq!(calls[0][0], koema_aur::recipe::sha256(&std::fs::read(&file).unwrap()));
    // what is on disk now is the record of exactly the recipe that was served and shown
    let seen_recipe = aurcommon::recipe("toyaur", &[("PKGBUILD", &pkgbuild), (".SRCINFO", &srcinfo("toyaur", "1-1", ""))]);
    let record = std::fs::read_to_string(record_of(&world, "toyaur").join("record.json")).unwrap();
    assert!(record.contains(&seen_recipe.digest), "{record}");
    // accepted is not installed: until the files are in, the record is not the package's
    assert!(record.contains("\"installed\": false"), "{record}");
    assert_eq!(std::fs::read_to_string(record_of(&world, "toyaur").join("recipe/PKGBUILD")).unwrap(), pkgbuild);
    // PackageKit installed nothing: the file went by the helper alone
    assert!(real_calls(&world).is_empty());
    release(&world, &["toyaur"]);
    // the page now says it is installed, with Remover
    koema_comp.until(&mut loja, &world.seen, "installed", installed_here);
    // the Fila says how it ended, and names no folder of the build
    open_the_fila(&mut koema_comp, &mut loja, &world);
    let page = koema_comp.until(&mut loja, &world.seen, "done", |s| has(s, "toyaur foi instalado"));
    assert!(!has(&page, "aur-work"), "{}", page.dump());
    assert!(!std::path::Path::new(&file).exists(), "the built file stayed behind");
    let record = std::fs::read_to_string(record_of(&world, "toyaur").join("record.json")).unwrap();
    assert!(record.contains("\"installed\": true"), "{record}");
    assert!(leftovers(&world).is_empty(), "{:?}", leftovers(&world));
}

#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn updates_that_wait_hold_what_was_built_and_it_goes_on_by_itself_when_they_are_done() {
    let server = Server::start();
    serve(&server, "toyaur", &toy("toyaur", "", ""), "");
    let (mut koema_comp, mut loja, world) = open("aur-espera", &setup(&server));
    // the system has an update waiting, and the plan of the file says it would need it
    fake(&world).change_updates(vec![private_packagekit::Package::new("cantiga", "2.0-1", None)]);
    std::fs::write(ajudante(&world).join("plan-extra"), "cantiga 2.0-1\n").unwrap();
    open_page(&mut koema_comp, &mut loja, &world, "toyaur");
    koema_comp.until(&mut loja, &world.seen, "the review", ready);
    accept(&mut koema_comp, &mut loja, &world);
    koema_comp.until(&mut loja, &world.seen, "the wait", |s| has(s, "Há 1 atualização do sistema") && s.find("button", "Abrir Atualizações").is_some());
    assert!(real_calls(&world).is_empty() && helper_calls(&world).is_empty());
    let built = leftovers(&world);
    assert!(!built.is_empty(), "what was built waits too");
    // done in the Painel: the same file goes on, with no second build
    std::fs::remove_file(ajudante(&world).join("plan-extra")).unwrap();
    fake(&world).change_updates(Vec::new());
    koema_comp.run_until(&mut loja, "the file installs", |_| running(&world));
    assert_eq!(leftovers(&world), built);
    assert_eq!(helper_calls(&world).len(), 1);
    release(&world, &["toyaur"]);
    koema_comp.until(&mut loja, &world.seen, "installed", installed_here);
    assert!(leftovers(&world).is_empty(), "{:?}", leftovers(&world));
}

#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn a_package_that_would_take_an_installed_one_away_is_refused_and_what_came_before_it_is_said() {
    let server = Server::start();
    serve(&server, "toyaur", &toy("toyaur", "makedepends=(coreutils)\nconflicts=(cantiga)\n", ""), "\tmakedepends = coreutils\n\tconflicts = cantiga");
    let (mut koema_comp, mut loja, world) = open("aur-recusa", &setup(&server));
    open_page(&mut koema_comp, &mut loja, &world, "toyaur");
    koema_comp.until(&mut loja, &world.seen, "the review", |s| ready(s) && has(s, "vai instalar antes: coreutils"));
    accept(&mut koema_comp, &mut loja, &world);
    koema_comp.run_until(&mut loja, "the repository package installs", |_| fake(&world).updating());
    fake(&world).finish();
    let page = koema_comp.until(&mut loja, &world.seen, "the refusal", |s| has(s, "toyaur diz que não convive com cantiga"));
    assert!(has(&page, "O pacote não foi instalado") && has(&page, "O que veio antes ficou instalado: coreutils."), "{}", page.dump());
    assert_eq!(real_calls(&world), ["InstallPackages"]);
    assert!(leftovers(&world).is_empty(), "{:?}", leftovers(&world));
    // a refused build never shows as installed from the recipe ...
    let record = std::fs::read_to_string(record_of(&world, "toyaur").join("record.json")).unwrap();
    assert!(record.contains("\"installed\": false"), "{record}");
    // ... and the request has ended: the button is back without closing its line
    let page = koema_comp.until(&mut loja, &world.seen, "the button again", ready);
    assert!(has(&page, "toyaur diz que não convive com cantiga"), "the line stays: {}", page.dump());
}

#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn a_recipe_that_needs_the_internet_to_build_has_it_only_after_a_yes() {
    let server = Server::start();
    // the build works only where there is a network interface besides the loopback
    serve(&server, "toyaur", &toy("toyaur", "", "build() { tail -n +3 /proc/net/dev | grep -qv ' lo:' || { echo 'curl: (6) Could not resolve host: example.org'; false; }; }"), "");
    let (mut koema_comp, mut loja, world) = open("aur-internet", &setup(&server));
    open_page(&mut koema_comp, &mut loja, &world, "toyaur");
    koema_comp.until(&mut loja, &world.seen, "the review", ready);
    accept(&mut koema_comp, &mut loja, &world);
    koema_comp.until(&mut loja, &world.seen, "the question", |s| has(s, "A montagem de toyaur não deu certo sem internet"));
    assert!(helper_calls(&world).is_empty() && leftovers(&world).is_empty());
    click(&mut koema_comp, &mut loja, &world, "button", "Montar com internet");
    koema_comp.run_until(&mut loja, "the file installs", |_| running(&world));
    release(&world, &["toyaur"]);
    koema_comp.until(&mut loja, &world.seen, "installed", installed_here);
}

#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn cancelar_works_in_each_step_and_nothing_stays_behind() {
    // a sleep nobody else on the machine has: it marks the processes of this run's builds
    let nap = format!("300.{}", std::process::id());
    let (prepare, build) = (format!("prepare() {{ sleep {nap}; }}"), format!("build() {{ sleep {nap}; }}"));
    // (what the recipe does, what the line says while it does it)
    let cases = [
        ("prepare", prepare.as_str(), "Baixando e preparando os arquivos"),
        ("build", build.as_str(), "Montando toyaur neste computador"),
        ("install", "", "Esperando a senha de administrador"),
        // the password was given and the files are being checked: no signal of ours reaches root's process
        ("checking", "", "Esperando a senha de administrador"),
    ];
    for (step, function, doing) in cases {
        let server = Server::start();
        serve(&server, "toyaur", &toy("toyaur", "", function), "");
        let (mut koema_comp, mut loja, world) = open(&format!("aur-cancelar-{step}"), &setup(&server));
        open_page(&mut koema_comp, &mut loja, &world, "toyaur");
        koema_comp.until(&mut loja, &world.seen, "the review", ready);
        let asks = ["install", "checking"].contains(&step);
        if asks {
            hold_password(&world);
        }
        if step == "checking" {
            std::fs::write(ajudante(&world).join("deaf"), "").unwrap();
        }
        accept(&mut koema_comp, &mut loja, &world);
        koema_comp.until(&mut loja, &world.seen, doing, |s| has(s, doing) && s.find("button", "Cancelar").is_some_and(|b| b.sensitive));
        if asks {
            koema_comp.run_until(&mut loja, "the helper waits for the password", |_| waiting(&world));
        }
        click(&mut koema_comp, &mut loja, &world, "button", "Cancelar");
        if step == "checking" {
            koema_comp.wait(&mut loja, Duration::from_millis(300));
            assert!(waiting(&world), "the helper is deaf: it is still there");
            let_password_go(&world);
        }
        let page = koema_comp.until(&mut loja, &world.seen, "cancelled", |s| s.find("button", "Instalar").is_some() || has(s, "Foi cancelado"));
        koema_comp.wait(&mut loja, Duration::from_millis(500));
        assert!(!has(&page, "foi instalado"), "{step}: {}", page.dump());
        assert!(leftovers(&world).is_empty(), "{step}: {:?}", leftovers(&world));
        // what was built stays out of the system: nothing is installed
        assert!(!fake(&world).script.lock().unwrap().packages.iter().any(|p| p.id.starts_with("toyaur;") && p.info == 1), "{step}");
        // the password window was asked for in the last two steps only, and pacman never ran
        assert_eq!(helper_calls(&world).len(), usize::from(asks), "{step}");
        assert!(!running(&world), "{step}");
        // no process of the build is left running; all of /proc, since one that stays has lost its parent
        let cmdline = format!("sleep\0{nap}\0").into_bytes();
        assert!(!std::fs::read_dir("/proc").unwrap().flatten().any(|e| std::fs::read(e.path().join("cmdline"))
            .is_ok_and(|c| c == cmdline)), "{step}: a build process is still running");
    }
}

/// Closes the window (Alt+F4) and waits until the Loja has none.
fn close_window(koema_comp: &mut KoemaComp, loja: &mut Loja) {
    koema_comp.chord(loja, &[ALT, F4]);
    koema_comp.run_until(loja, "the window closes", |k| !k.a_window_has_the_keyboard());
}

#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn closing_the_window_in_the_middle_of_a_build_lets_the_request_end_and_say_so() {
    let server = Server::start();
    serve(&server, "toyaur", &toy("toyaur", "", "build() { sleep 3; }"), "");
    let (mut koema_comp, mut loja, world) = open("aur-fechar", &Setup { session: true, ..setup(&server) });
    open_page(&mut koema_comp, &mut loja, &world, "toyaur");
    koema_comp.until(&mut loja, &world.seen, "the review", ready);
    accept(&mut koema_comp, &mut loja, &world);
    koema_comp.until(&mut loja, &world.seen, "building", |s| has(s, "Montando toyaur") || has(s, "Baixando e preparando"));
    close_window(&mut koema_comp, &mut loja);
    // it lives on, builds, and asks the system for the password with nobody looking
    koema_comp.run_until(&mut loja, "the files are installing", |_| running(&world));
    assert_eq!(loja.ended, None);
    release(&world, &["toyaur"]);
    let notifications = world.notifications.as_ref().unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while loja.ended.is_none() {
        koema_comp.turn(&mut loja);
        assert!(Instant::now() < deadline, "the Loja did not end: {:?}", notifications.shown());
        thread::sleep(Duration::from_millis(5));
    }
    assert!(notifications.shown().iter().any(|(title, body)| title == "toyaur" && body.starts_with("toyaur foi instalado")), "{:?}", notifications.shown());
    assert!(leftovers(&world).is_empty());
}

#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn a_hostile_recipe_is_plain_text_and_a_huge_one_does_not_freeze_the_window() {
    let server = Server::start();
    // markup in the recipe's own words and in a file's name, a 1.9 MB file of one line, hidden characters
    let pkgbuild = toy("toyaur", "# <b>bold</b> &amp; <span foreground=\"red\">red</span> \u{202E}\u{200b}\u{0}end\n", "");
    let huge = "A".repeat(1_900_000);
    let files = [("PKGBUILD", pkgbuild.as_str()), (".SRCINFO", &srcinfo("toyaur", "1-1", "")), ("a<b>b.patch", "x"), ("huge.patch", huge.as_str())];
    let info = json!({"version": 5, "type": "multiinfo", "resultcount": 1, "results": [pkg("toyaur", "toyaur", "1-1", json!("<i>mallory</i>"), 1_700_000_000)]});
    server.set("/rpc/v5/info?arg%5B%5D=toyaur", Resp::json(info));
    server.set("/rpc/v5/search/toyaur?by=name-desc", Resp::json(json!({"version": 5, "type": "search", "resultcount": 1, "results": [pkg("toyaur", "toyaur", "1-1", json!("<i>mallory</i>"), 1_700_000_000)]})));
    server.set("/cgit/aur.git/snapshot/toyaur.tar.gz", Resp::ok(snapshot("toyaur", &files)));
    let (mut koema_comp, mut loja, world) = open("aur-hostil", &setup(&server));
    let started = Instant::now();
    open_page(&mut koema_comp, &mut loja, &world, "toyaur");
    let page = koema_comp.until(&mut loja, &world.seen, "the review", ready);
    assert!(started.elapsed() < Duration::from_secs(30), "the page took {:?}", started.elapsed());
    // the markup is text everywhere: the maintainer, the file's name, the comment
    assert!(has(&page, "<i>mallory</i>"), "{}", page.dump());
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    world.seen.click(window_of(&koema_comp.read(&mut loja, &world.seen)).find("button", "Ver a receita").unwrap());
    let page = koema_comp.until(&mut loja, &world.seen, "the files", |s| s.find("text box", "Arquivo PKGBUILD").is_some());
    assert!(page.all("button").iter().any(|b| b.name.starts_with("a<b>b.patch")), "{}", page.dump());
    let text = file_text(&world, &page, "PKGBUILD");
    assert!(text.contains("<b>bold</b> &amp; <span foreground=\"red\">red</span>") && text.contains("⟨U+202E⟩") && text.contains("⟨U+200B⟩") && text.contains('␀') && !text.contains('\0'), "{text}");
    // the huge file opens in pieces, and the window still answers the keyboard
    let opener = page.all("button").into_iter().find(|b| b.name.starts_with("huge.patch")).unwrap_or_else(|| panic!("{}", page.dump()));
    world.seen.click(opener);
    let page = koema_comp.until(&mut loja, &world.seen, "the huge file", |s| s.find("text box", "Arquivo huge.patch").is_some());
    let shown = world.seen.text(page.find("text box", "Arquivo huge.patch").unwrap());
    assert!(shown.contains("↪ AAAA") && shown.len() >= 1_900_000, "pieces of 300, {} bytes", shown.len());
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.until(&mut loja, &world.seen, "the window closed", |s| s.find("dialog", WINDOW).is_none());
    koema_comp.chord(&mut loja, &[ALT, LEFT]);
    koema_comp.until(&mut loja, &world.seen, "back to the results", |s| has(s, "Resultados para"));
    assert_eq!(loja.ended, None);
}

#[test]
fn a_recipe_over_the_limit_is_refused_in_a_line_and_the_window_goes_on() {
    let server = Server::start();
    serve(&server, "toybig", &toy("toybig", "", ""), "");
    // 5 MB where the library takes 4
    server.set("/cgit/aur.git/snapshot/toybig.tar.gz", Resp::ok(vec![7u8; 5 * 1024 * 1024]));
    let (mut koema_comp, mut loja, world) = open("aur-grande", &setup(&server));
    search(&mut koema_comp, &mut loja, &world, "toybig");
    koema_comp.until(&mut loja, &world.seen, "the row", |s| s.all("list item").iter().any(|n| n.name == "toybig"));
    koema_comp.type_key(&mut loja, DOWN);
    for _ in 0..40 {
        if koema_comp.read(&mut loja, &world.seen).all("list item").iter().any(|row| row.focused && row.name == "toybig") {
            break;
        }
        koema_comp.type_key(&mut loja, TAB);
    }
    koema_comp.type_key(&mut loja, ENTER);
    let page = koema_comp.until(&mut loja, &world.seen, "the refusal", |s| has(s, "Não consegui abrir a receita"));
    assert!(page.find("button", "Instalar").is_none(), "{}", page.dump());
    assert!(record_of(&world, "toybig").exists().eq(&false));
    click(&mut koema_comp, &mut loja, &world, "button", "Voltar");
    koema_comp.until(&mut loja, &world.seen, "back", |s| has(s, "Resultados para"));
}

/// The calls to PackageKit that changed something (no simulation, no read), in order. The AUR's files
/// never go by it (`InstallFiles` is not here: it would be a fault).
fn real_calls(world: &World) -> Vec<String> {
    fake(world)
        .asked()
        .into_iter()
        .filter(|c| ["InstallPackages", "InstallFiles", "RemovePackages"].contains(&c.method.as_str()) && c.flags & SIMULATE == 0)
        .map(|c| c.method)
        .collect()
}

#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn the_dependencies_recipes_are_seen_one_by_one_then_built_in_order_and_what_only_built_is_offered_for_removal() {
    let server = Server::start();
    // `gzip` (the dependency, from the AUR in this test) and `coreutils` (from the repositories) are what
    // this machine's makepkg finds installed when the sandbox checks the dependencies of the build
    let extra = "\tmakedepends = coreutils\n\tdepends = gzip";
    serve(&server, "toyroot", &toy("toyroot", "depends=(gzip)\nmakedepends=(coreutils)\n", ""), extra);
    serve(&server, "gzip", &toy("gzip", "", ""), "");
    let (mut koema_comp, mut loja, world) = open("aur-dependencias", &setup(&server));
    open_page(&mut koema_comp, &mut loja, &world, "toyroot");
    // said at the start: how many recipes of the AUR to see, what comes from the repositories, what is only for building
    let page = koema_comp.until(&mut loja, &world.seen, "the needs", |s| has(s, "Precisa de 1 pacote do AUR além deste: gzip"));
    assert!(has(&page, "Dos repositórios, a Loja vai instalar antes: coreutils"), "{}", page.dump());
    assert!(has(&page, "Só servem para montar: coreutils"), "{}", page.dump());
    accept(&mut koema_comp, &mut loja, &world);
    // the dependency's recipe is shown before anything is built or installed
    let page = koema_comp.until(&mut loja, &world.seen, "the dependency", |s| s.find("heading", "gzip").is_some() && ready(s));
    assert!(has(&page, "dependência de toyroot"), "{}", page.dump());
    assert!(real_calls(&world).is_empty() && leftovers(&world).is_empty());
    assert!(record_of(&world, "toyroot").exists() && !record_of(&world, "gzip").exists());
    accept(&mut koema_comp, &mut loja, &world);
    // 1. the repositories' packages, trusted, in a transaction of their own
    koema_comp.run_until(&mut loja, "the repository package installs", |_| fake(&world).updating());
    let call = fake(&world).asked_of("InstallPackages").into_iter().find(|c| c.flags & SIMULATE == 0).unwrap();
    assert!(call.flags & ONLY_TRUSTED != 0 && call.ids == ["coreutils;9.0-1;x86_64;extra"], "{call:?}");
    assert!(helper_calls(&world).is_empty(), "nothing was built before the repositories' part");
    fake(&world).finish();
    // 2. the dependency, built and installed by the helper
    koema_comp.run_until(&mut loja, "the dependency installs", |_| running(&world));
    let calls = helper_calls(&world);
    assert!(calls.len() == 1 && calls[0][1].ends_with("/gzip-1-1-any.pkg.tar.xz"), "{calls:?}");
    release(&world, &["gzip"]);
    // 3. the package asked for
    koema_comp.run_until(&mut loja, "the package installs", |_| running(&world) && helper_calls(&world).len() == 2);
    let calls = helper_calls(&world);
    assert!(calls[1][1].ends_with("/toyroot-1-1-any.pkg.tar.xz"), "{calls:?}");
    release(&world, &["toyroot"]);
    // 4. what only the build needed: a question, never by itself
    let page = koema_comp.until(&mut loja, &world.seen, "the question", |s| has(s, "coreutils só serviu para montar toyroot"));
    assert!(!fake(&world).asked().iter().any(|c| c.method == "RemovePackages" && c.flags & SIMULATE == 0), "{}", page.dump());
    click(&mut koema_comp, &mut loja, &world, "button", "Remover");
    koema_comp.run_until(&mut loja, "the removal", |_| fake(&world).updating());
    let call = fake(&world).asked_of("RemovePackages").into_iter().find(|c| c.flags & SIMULATE == 0).unwrap();
    assert!(call.flags & ONLY_TRUSTED != 0 && call.ids[0].starts_with("coreutils;"), "{call:?}");
    fake(&world).finish();
    assert_eq!(real_calls(&world), ["InstallPackages", "RemovePackages"]);
    assert_eq!(helper_calls(&world).len(), 2);
    koema_comp.until(&mut loja, &world.seen, "installed", installed_here);
    assert!(leftovers(&world).is_empty(), "{:?}", leftovers(&world));
    assert!(record_of(&world, "toyroot").exists() && record_of(&world, "gzip").exists());
}

/// A made-up root recipe that needs `java-runtime`, a name only a `provides` answers, and a system
/// with the repository packages `names` (installed or not, as `installed` says).
pub fn provides_world(server: &Server, name: &str, names: &[&str], installed: &[&str]) -> (KoemaComp, Loja, World) {
    open(name, &provides_setup(server, name, names, installed))
}

fn provides_setup(server: &Server, name: &str, names: &[&str], installed: &[&str]) -> Setup {
    use private_packagekit::Package;
    serve(server, "toyroot", &toy("toyroot", "depends=(java-runtime)\n", ""), "\tdepends = java-runtime");
    let mut list = packages(true);
    list.extend(names.iter().map(|n| Package::listed(n, "1-1", 3_000_000, installed.contains(n))));
    let mut tools = Setup { packages: Some(list.clone()), ..setup(server) };
    tools.extra_env.retain(|(key, _)| !key.starts_with("KOEMA_LOJA_PACMAN"));
    tools.extra_env.extend(pacman_env(name, &list, &[("java-runtime", names)]));
    tools
}

/// The pick's button (its description says which package it is for).
const TROCAR: &str = "Trocar";

fn radio_of(screen: &seen::Screen, start: &str) -> Option<seen::Node> {
    screen.nodes().iter().find(|n| n.role != "label" && n.name.starts_with(start)).cloned()
}

#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn a_name_only_a_provides_answers_is_picked_by_the_loja_with_trocar_and_changing_it_changes_what_is_installed() {
    let server = Server::start();
    let (mut koema_comp, mut loja, world) = provides_world(&server, "aur-provides", &["jre-a", "jre-b"], &[]);
    open_page(&mut koema_comp, &mut loja, &world, "toyroot");
    // the page says the pick in one line, and there is no question, no list page, no AUR search
    let page = koema_comp.until(&mut loja, &world.seen, "the pick", |s| has(s, "Para java-runtime: jre-a (dos repositórios)"));
    assert!(page.find("button", TROCAR).is_some() && !has(&page, "não escolhe sozinha") && !has(&page, "qual você quer"), "{}", page.dump());
    assert!(has(&page, "Dos repositórios, a Loja vai instalar antes: jre-a"), "{}", page.dump());
    let log = std::fs::read_to_string(pacman_dir("aur-provides").join("log")).unwrap();
    assert!(log.contains("-T -- java-runtime") && log.contains("-Sp -dd --noconfirm --print-format %n -- java-runtime"), "{log}");
    assert!(fake(&world).asked_of("WhatProvides").is_empty());
    assert!(server.hits().iter().all(|h| !h.contains("by=provides")), "{:?}", server.hits());
    // the window has the same line and the button; changing it says so at once and the keyboard stays on the button
    let page = open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    let window = window_of(&page);
    assert!(has(&window, "Para java-runtime: jre-a (dos repositórios)") && window.find("button", TROCAR).is_some(), "{}", page.dump());
    assert!(radio_of(&window, "jre-b, ").is_none(), "the list is closed: {}", page.dump());
    seen_click(&world, &window, "button", TROCAR);
    let page = koema_comp.until(&mut loja, &world.seen, "the list", |s| radio_of(s, "jre-b, dos repositórios").is_some());
    assert!(radio_of(&page, "jre-a, dos repositórios").is_some_and(|r| r.chosen && !radio_of(&page, "jre-b, ").unwrap().chosen), "the current one is marked: {}", page.dump());
    world.seen.click(&radio_of(&page, "jre-b, dos repositórios").unwrap());
    let page = koema_comp.until(&mut loja, &world.seen, "the new pick", |s| has(&window_of(s), "Para java-runtime: jre-b (dos repositórios)"));
    assert!(radio_of(&page, "jre-b, ").is_none(), "the list closed: {}", page.dump());
    assert!(window_of(&page).find("button", TROCAR).is_some_and(|b| b.focused), "{}", page.dump());
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.run_until(&mut loja, "the repository package installs", |_| fake(&world).updating());
    let call = fake(&world).asked_of("InstallPackages").into_iter().find(|c| c.flags & SIMULATE == 0).unwrap();
    assert_eq!(call.ids, ["jre-b;1-1;x86_64;extra"], "{call:?}");
    assert!(server.hits().iter().all(|h| !h.contains("by=provides")), "{:?}", server.hits());
}

#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn the_list_of_trocar_works_with_the_keyboard_tab_enter_and_esc() {
    let server = Server::start();
    let (mut koema_comp, mut loja, world) = provides_world(&server, "aur-provides-teclado", &["jre-a", "jre-b"], &[]);
    open_page(&mut koema_comp, &mut loja, &world, "toyroot");
    koema_comp.until(&mut loja, &world.seen, "the pick", |s| has(s, "Para java-runtime: jre-a (dos repositórios)"));
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    // Enter opens the list; Esc closes the list and not the window; the keyboard is on the button again
    let reach = |koema_comp: &mut KoemaComp, loja: &mut Loja, start: &str| {
        for _ in 0..60 {
            let screen = koema_comp.read(loja, &world.seen);
            if screen.nodes().iter().any(|n| n.focused && n.role != "label" && n.name.starts_with(start)) {
                return;
            }
            koema_comp.type_key(loja, TAB);
        }
        panic!("the keyboard never reached {start}");
    };
    reach(&mut koema_comp, &mut loja, TROCAR);
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.until(&mut loja, &world.seen, "the list", |s| radio_of(s, "jre-b, ").is_some());
    koema_comp.type_key(&mut loja, ESC);
    let page = koema_comp.until(&mut loja, &world.seen, "the list closed", |s| radio_of(s, "jre-b, ").is_none());
    assert!(window_of(&page).find("button", TROCAR).is_some_and(|b| b.focused), "Esc leaves the window up: {}", page.dump());
    // open again, Tab to the other package, Enter takes it
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.until(&mut loja, &world.seen, "the list", |s| radio_of(s, "jre-b, ").is_some());
    reach(&mut koema_comp, &mut loja, "jre-b, ");
    koema_comp.type_key(&mut loja, ENTER);
    let page = koema_comp.until(&mut loja, &world.seen, "the new pick", |s| has(&window_of(s), "Para java-runtime: jre-b (dos repositórios)"));
    assert!(window_of(&page).find("button", TROCAR).is_some_and(|b| b.focused), "{}", page.dump());
}

#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn an_installed_provider_satisfies_the_name_and_nothing_is_picked_nor_installed() {
    let server = Server::start();
    let (mut koema_comp, mut loja, world) = provides_world(&server, "aur-provides-instalado", &["jre-a", "jre-b"], &["jre-b"]);
    open_page(&mut koema_comp, &mut loja, &world, "toyroot");
    let page = koema_comp.until(&mut loja, &world.seen, "the needs", |s| has(s, "Não precisa de nada de outras receitas do AUR."));
    assert!(!has(&page, "Para java-runtime") && !has(&page, "Dos repositórios, a Loja vai instalar") && !has(&page, "Não achei em lugar nenhum") && !has(&page, "Trocar"), "{}", page.dump());
    assert!(server.hits().iter().all(|h| !h.contains("by=provides")), "{:?}", server.hits());
}

#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn a_picked_aur_dependency_still_has_its_own_recipe_window_and_changing_the_pick_changes_which() {
    let server = Server::start();
    serve(&server, "toyroot", &toy("toyroot", "depends=(java-runtime)\n", ""), "\tdepends = java-runtime");
    // two packages of the AUR provide it; the one with more votes and not out of date is picked
    let voted = |name: &str, votes: u32, out_of_date: bool| {
        let mut p = pkg(name, name, "1-1", json!("someone"), 1_700_000_000);
        p["NumVotes"] = json!(votes);
        p["OutOfDate"] = if out_of_date { json!(5) } else { json!(null) };
        p
    };
    server.set("/rpc/v5/info?arg%5B%5D=java-runtime", Resp::json(json!({"version": 5, "type": "multiinfo", "resultcount": 0, "results": []})));
    let found = vec![voted("jre-few", 3, false), voted("jre-many", 90, false), voted("jre-old", 500, true)];
    server.set("/rpc/v5/search/java-runtime?by=provides", Resp::json(json!({"version": 5, "type": "search", "resultcount": 3, "results": found})));
    for name in ["jre-few", "jre-many"] {
        serve_recipe(&server, name, &toy(name, "", ""), "");
        server.set(&format!("/rpc/v5/info?arg%5B%5D={name}"), Resp::json(json!({"version": 5, "type": "multiinfo", "resultcount": 1, "results": [voted(name, if name == "jre-few" { 3 } else { 90 }, false)]})));
    }
    let (mut koema_comp, mut loja, world) = open("aur-provides-aur", &setup(&server));
    open_page(&mut koema_comp, &mut loja, &world, "toyroot");
    let page = koema_comp.until(&mut loja, &world.seen, "the pick", |s| has(s, "Para java-runtime: jre-many (do AUR)"));
    assert!(has(&page, "Precisa de 1 pacote do AUR além deste: jre-many") && !has(&page, "não escolhe sozinha"), "{}", page.dump());
    // the list says where each comes from, the votes, and the out-of-date one
    let page = open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    seen_click(&world, &window_of(&page), "button", TROCAR);
    let page = koema_comp.until(&mut loja, &world.seen, "the list", |s| radio_of(s, "jre-few, ").is_some());
    for part in ["jre-many, do AUR, 90 votos", "jre-few, do AUR, 3 votos", "jre-old, do AUR, 500 votos, marcado como desatualizado"] {
        assert!(radio_of(&page, part).is_some(), "{part}: {}", page.dump());
    }
    world.seen.click(&radio_of(&page, "jre-few, ").unwrap());
    koema_comp.until(&mut loja, &world.seen, "the new pick", |s| has(&window_of(s), "Para java-runtime: jre-few (do AUR)"));
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    // the pick is an AUR need like any other: its recipe is shown, nothing is built before it is accepted
    let page = koema_comp.until(&mut loja, &world.seen, "the dependency", |s| s.find("heading", "jre-few").is_some() && ready(s));
    assert!(has(&page, "dependência de toyroot") && !has(&page, "não escolhe sozinha"), "{}", page.dump());
    assert!(real_calls(&world).is_empty() && helper_calls(&world).is_empty() && !record_of(&world, "jre-few").exists());
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    assert!(record_of(&world, "toyroot").exists() && !record_of(&world, "jre-many").exists());
}

/// What the person accepted before: written by the library into the test's own data folder.
fn accepted_before(server: &Server, world: &World, name: &str, pkgbuild: &str) {
    let host = server.host(1);
    let client = koema_aur::Client::local([(host.as_str(), "http://127.0.0.1:1"); 3]);
    let aur = koema_aur::Aur::with(client, format!("http://{host}"), world.runtime_dir.join("data"), world.runtime_dir.join("cache/koema/aur-work-test"));
    let recipe = aurcommon::recipe(name, &[("PKGBUILD", pkgbuild), (".SRCINFO", &srcinfo(name, "1-1", ""))]);
    aur.accept(&recipe, Some("someone"), 1).unwrap();
    aur.mark_installed(name).unwrap();
}

#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn what_changed_since_the_recipe_that_was_accepted_is_shown_as_a_difference() {
    let server = Server::start();
    let before = toy("toyaur", "", "");
    serve(&server, "toyaur", &toy("toyaur", "# the new line\n", ""), "");
    let (mut koema_comp, mut loja, world) = open("aur-diferenca", &setup(&server));
    accepted_before(&server, &world, "toyaur", &before);
    open_page(&mut koema_comp, &mut loja, &world, "toyaur");
    koema_comp.until(&mut loja, &world.seen, "the button", ready);
    // the difference is in the window, not on the page
    assert!(!has(&koema_comp.read(&mut loja, &world.seen), "O que mudou desde a receita que você aceitou"));
    let page = open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    assert!(has(&window_of(&page), "O que mudou desde a receita que você aceitou"), "{}", page.dump());
    assert!(has(&page, "A receita aceita era da versão 1-1; esta é da 1-1"), "{}", page.dump());
    let diff = world.seen.text(page.find("text box", "Diferença entre a receita aceita e esta").unwrap_or_else(|| panic!("{}", page.dump())));
    assert!(diff.contains("+# the new line") && diff.contains("--- old/PKGBUILD") && diff.contains("+++ new/PKGBUILD"), "{diff}");
    // the same recipe again: it says so, with no difference to read
    click(&mut koema_comp, &mut loja, &world, "button", "Cancelar");
    drop((koema_comp, loja, world));
    serve_recipe(&server, "toyaur", &before, "");
    let (mut koema_comp, mut loja, world) = open("aur-diferenca-igual", &setup(&server));
    accepted_before(&server, &world, "toyaur", &before);
    open_page(&mut koema_comp, &mut loja, &world, "toyaur");
    koema_comp.until(&mut loja, &world.seen, "the button", ready);
    let page = open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    assert!(has(&window_of(&page), "Os arquivos da receita são os mesmos"), "{}", page.dump());
    assert!(page.find("text box", "Diferença entre a receita aceita e esta").is_none());
}

#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn an_installed_package_of_the_aur_is_recognised_in_instalados_and_removing_it_forgets_the_record() {
    let server = Server::start();
    let pkgbuild = toy("toyaur", "", "");
    serve(&server, "toyaur", &pkgbuild, "");
    let mut with = packages(true);
    with.push(private_packagekit::Package { id: "toyaur;1-1;any;installed".into(), summary: "a made-up package".into(), size: Some(1_000), info: 1 });
    // one nobody built through the Loja is not the AUR's
    with.push(private_packagekit::Package { id: "avulso;1-1;any;installed".into(), summary: "by hand".into(), size: Some(1_000), info: 1 });
    let (mut koema_comp, mut loja, world) = open("aur-instalados", &Setup { packages: Some(with), ..setup(&server) });
    accepted_before(&server, &world, "toyaur", &pkgbuild);
    pictures::section(&mut koema_comp, &mut loja, &world, "Instalados");
    let page = koema_comp.until(&mut loja, &world.seen, "the AUR's part", |s| s.all("list item").iter().any(|n| n.name == "toyaur"));
    assert!(has(&page, "Do AUR") && !page.all("list item").iter().any(|n| n.name == "avulso"), "{}", page.dump());
    for _ in 0..60 {
        if koema_comp.read(&mut loja, &world.seen).all("list item").iter().any(|row| row.focused && row.name == "toyaur") {
            break;
        }
        koema_comp.type_key(&mut loja, TAB);
    }
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.until(&mut loja, &world.seen, "its page", |s| s.find("heading", "toyaur").is_some() && installed_here(s));
    press(&mut koema_comp, &mut loja, &world, "Remover");
    // the question of the repositories' removal, with Cancelar as the default
    let page = koema_comp.until(&mut loja, &world.seen, "the question", |s| has(s, "Remover toyaur?"));
    assert!(page.find("button", "Cancelar").is_some_and(|b| b.focused), "{}", page.dump());
    click(&mut koema_comp, &mut loja, &world, "button", "Remover");
    koema_comp.run_until(&mut loja, "the removal", |_| fake(&world).updating());
    let call = fake(&world).asked_of("RemovePackages").into_iter().find(|c| c.flags & SIMULATE == 0).unwrap();
    assert!(call.flags & ONLY_TRUSTED != 0 && call.ids[0].starts_with("toyaur;"), "{call:?}");
    assert!(record_of(&world, "toyaur").exists(), "the record stays until it is gone");
    fake(&world).finish();
    koema_comp.run_until(&mut loja, "the record is forgotten", |_| !record_of(&world, "toyaur").exists());
}

/// The page of `toyaur`, installed, once its removal was answered and runs.
fn removing_it(name: &str) -> (KoemaComp, Loja, World) {
    let server = Server::start();
    serve(&server, "toyaur", &toy("toyaur", "", ""), "");
    let mut with = packages(true);
    with.push(private_packagekit::Package { id: "toyaur;1-1;any;installed".into(), summary: "a made-up package".into(), size: Some(1_000), info: 1 });
    let args = vec!["--aur".to_owned(), "toyaur".to_owned()];
    let (mut koema_comp, mut loja, world) = open(name, &Setup { packages: Some(with), args, ..setup(&server) });
    koema_comp.until(&mut loja, &world.seen, "its page", |s| s.find("heading", "toyaur").is_some() && installed_here(s));
    press(&mut koema_comp, &mut loja, &world, "Remover");
    koema_comp.until(&mut loja, &world.seen, "the question", |s| s.find("button", "Cancelar").is_some_and(|b| b.focused));
    press(&mut koema_comp, &mut loja, &world, "Remover");
    koema_comp.run_until(&mut loja, "the removal", |_| fake(&world).updating());
    koema_comp.wait(&mut loja, Duration::from_millis(400));
    (koema_comp, loja, world)
}

#[test]
fn a_removal_that_ends_on_the_page_of_the_aur_leaves_the_keyboard_on_the_page_or_where_the_person_took_it() {
    use crate::keyboard_elsewhere::{SEARCH, focused, leave_the_page};
    let (mut found, mut want) = (Vec::new(), Vec::new());
    for lap in 0..5 {
        // whoever stays: on the page, and on no button of it
        let (mut koema_comp, mut loja, world) = removing_it("teclado-aur-perto");
        let said = world.seen.announcements();
        fake(&world).finish();
        // "Instalar" is there after the last change of the page; the keyboard arrives a little after it
        let page = koema_comp.until(&mut loja, &world.seen, "the end", |s| s.find("button", "Instalar").is_some() && !focused(s).is_empty());
        found.push((lap, focused(&page)));
        want.push((lap, "group toyaur".to_owned()));
        // and the end is said to them, once
        koema_comp.wait(&mut loja, Duration::from_millis(1500));
        assert_eq!(said.take(), ["toyaur. Removido."]);
        drop((koema_comp, loja, world));
        // whoever goes to the search in the middle of it
        let (mut koema_comp, mut loja, world) = removing_it("teclado-aur-longe");
        let said = world.seen.announcements();
        fake(&world).finish();
        leave_the_page(&mut koema_comp, &mut loja, &world, lap * 12, SEARCH);
        let page = koema_comp.until(&mut loja, &world.seen, "the end", |s| s.find("button", "Instalar").is_some());
        found.push((lap, focused(&page)));
        want.push((lap, SEARCH.to_owned()));
        koema_comp.wait(&mut loja, Duration::from_millis(1500));
        assert_eq!(said.take(), ["toyaur. Removido."]);
    }
    assert_eq!(found, want);
}

/// Whoever waits for the end in another window finds the keyboard on the page of the AUR too.
#[test]
fn a_removal_that_ends_while_another_window_is_in_use_leaves_the_keyboard_on_the_page_of_the_aur() {
    let mut found = Vec::new();
    for away in [false, true] {
        let (mut koema_comp, mut loja, world) = removing_it(&format!("teclado-aur-janela-{away}"));
        let after = crate::keyboard_elsewhere::after_waiting(&mut koema_comp, &mut loja, &world, away, &mut |koema_comp, loja| {
            fake(&world).finish();
            koema_comp.until(loja, &world.seen, "the end", |s| s.find("button", "Instalar").is_some());
        });
        found.push((away, after));
    }
    assert_eq!(found, [false, true].map(|away| (away, "group toyaur".to_owned())));
}

mod pictures_of_the_aur;

#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn the_option_aur_opens_the_page_with_nothing_accepted_and_with_the_source_off_a_card_says_so() {
    let server = Server::start();
    serve(&server, "toyaur", &toy("toyaur", "", ""), "");
    let args = vec!["--aur".to_owned(), "toyaur".to_owned()];
    let (mut koema_comp, mut loja, world) = open("aur-abrir", &Setup { args: args.clone(), ..setup(&server) });
    let page = koema_comp.until(&mut loja, &world.seen, "the page", |s| s.find("button", "Instalar").is_some());
    assert!(page.find("heading", "toyaur").is_some(), "{}", page.dump());
    koema_comp.wait(&mut loja, Duration::from_secs(1));
    only_reads(fake(&world));
    drop((koema_comp, loja, world));
    // the source off: a card that offers the settings, and nothing asked of the AUR
    let (mut koema_comp, mut loja, world) = open("aur-abrir-desligado", &Setup { files: vec![], args, ..setup(&server) });
    let hits = server.hits().len();
    let card = koema_comp.until(&mut loja, &world.seen, "the card", |s| s.find("heading", "O AUR está desligado").is_some());
    assert!(card.find("button", "Ver as configurações").is_some() && card.find("button", "Instalar").is_none(), "{}", card.dump());
    assert_eq!(server.hits().len(), hits);
}

#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn the_page_of_an_installed_package_offers_the_update_after_what_changed_and_only_when_there_is_one() {
    use private_packagekit::Package;
    for (installed, newer) in [("0.9-1", true), ("1-1", true), ("2-1", false), ("3-1", false)] {
        let server = Server::start();
        serve(&server, "toyaur", &toy("toyaur", "# new", ""), "");
        // the recipe the person accepted when it was version 1-1, and the one the AUR has now (2-1)
        let new_files = [("PKGBUILD", toy("toyaur", "# new", "")), (".SRCINFO", srcinfo("toyaur", "2-1", ""))];
        let new_files: Vec<(&str, &str)> = new_files.iter().map(|(n, t)| (*n, t.as_str())).collect();
        server.set("/cgit/aur.git/snapshot/toyaur.tar.gz", Resp::ok(snapshot("toyaur", &new_files)));
        server.set("/rpc/v5/info?arg%5B%5D=toyaur", Resp::json(json!({"version": 5, "type": "multiinfo", "resultcount": 1, "results": [pkg("toyaur", "toyaur", "2-1", json!("someone"), 1_700_000_000)]})));
        let mut list = packages(true);
        list.push(Package::listed("toyaur", installed, 1_000, true));
        let (mut koema_comp, mut loja, world) = open(&format!("aur-atualizar-{installed}"), &Setup { packages: Some(list), session: true, ..setup(&server) });
        aurcommon::aur(&server, &world.runtime_dir).accept(&aurcommon::simple("toyaur", &toy("toyaur", "", "")), Some("someone"), 1_700_000_000).unwrap();
        aurcommon::aur(&server, &world.runtime_dir).mark_installed("toyaur").unwrap();
        crate::appimages::second_start(&mut koema_comp, &mut loja, &world, &["--aur".to_owned(), "toyaur".to_owned()]);
        koema_comp.until(&mut loja, &world.seen, "the page", installed_here);
        koema_comp.wait(&mut loja, Duration::from_millis(1500));
        let page = koema_comp.read(&mut loja, &world.seen);
        assert_eq!(page.find("button", "Atualizar").is_some(), newer, "{installed}: {}", page.dump());
        assert_eq!(has(&page, "Há uma versão nova no AUR"), newer, "{installed}");
        assert!(page.find("button", "Instalar").is_none());
        if newer {
            // the button is at the top; what changed in the recipe is in the window, with the yes
            let at = |part: &str| page.nodes().iter().position(|n| n.name.contains(part)).unwrap_or_else(|| panic!("{part}: {}", page.dump()));
            assert!(at("Atualizar") < at("O que o AUR diz") && !has(&page, "O que mudou desde a receita que você aceitou"), "{}", page.dump());
            let page = open_window(&mut koema_comp, &mut loja, &world, "Atualizar");
            let window = window_of(&page);
            assert!(has(&window, "O que mudou desde a receita que você aceitou") && has(&window, "A receita aceita era da versão 1-1; esta é da 2-1."), "{}", page.dump());
            assert!(window.find("button", "Atualizar").is_some() && window.find("button", "Cancelar").is_some(), "{}", page.dump());
            koema_comp.type_key(&mut loja, ESC);
        }
        only_reads(fake(&world));
    }
}

const AUR_SUSPENDED: &str = "As atualizações do AUR também estão suspensas por enquanto. Elas voltam quando as do sistema forem liberadas.";

/// The Loja with `toyaur` 2-1 in the AUR and 1-1 installed, on its page. `build` is what the recipe
/// needs to be built, if anything.
pub fn with_an_update(server: &Server, name: &str, language: Option<&'static str>, build: &str) -> (KoemaComp, Loja, World) {
    let pkgbuild = toy("toyaur", &format!("makedepends=({build})\n"), "");
    serve(server, "toyaur", &pkgbuild, "");
    let needs = if build.is_empty() { String::new() } else { format!("\tmakedepends = {build}") };
    let info = srcinfo("toyaur", "2-1", &needs);
    server.set("/cgit/aur.git/snapshot/toyaur.tar.gz", Resp::ok(snapshot("toyaur", &[("PKGBUILD", &pkgbuild), (".SRCINFO", &info)])));
    server.set("/rpc/v5/info?arg%5B%5D=toyaur", Resp::json(json!({"version": 5, "type": "multiinfo", "resultcount": 1, "results": [pkg("toyaur", "toyaur", "2-1", json!("someone"), 1_700_000_000)]})));
    let mut list = packages(true);
    list.push(private_packagekit::Package::listed("toyaur", "1-1", 1_000, true));
    let (mut koema_comp, mut loja, world) = open(name, &Setup {
        packages: Some(list),
        session: true,
        locale: if language.is_none() { Setup::default().locale } else { "en_US.UTF-8" },
        language,
        ..setup(server)
    });
    crate::installing::put_state(&world, &suspension_state::suspended([suspension_state::REASON; 3]));
    crate::appimages::second_start(&mut koema_comp, &mut loja, &world, &["--aur".to_owned(), "toyaur".to_owned()]);
    (koema_comp, loja, world)
}

/// The hook holds back every change of what is installed, the AUR's too: nobody builds one, and gives
/// a password, for nothing.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn during_a_suspension_the_update_of_an_aur_package_is_not_offered_nor_built() {
    let server = Server::start();
    let (mut koema_comp, mut loja, world) = with_an_update(&server, "aur-suspensao", None, "");
    let page = koema_comp.until(&mut loja, &world.seen, "the sentence", |s| s.says(AUR_SUSPENDED));
    assert!(page.find("button", "Atualizar").is_none() && page.find("button", "Remover").is_some(), "{}", page.dump());

    crate::installing::put_state(&world, &suspension_state::released());
    let page = koema_comp.until(&mut loja, &world.seen, "the button", |s| s.find("button", "Atualizar").is_some());
    assert!(!page.says(AUR_SUSPENDED), "{}", page.dump());
    // a suspension that comes with the window of the recipe open
    open_window(&mut koema_comp, &mut loja, &world, "Atualizar");
    crate::installing::put_state(&world, &suspension_state::suspended([suspension_state::REASON; 3]));
    say_yes(&mut koema_comp, &mut loja, &world, "Atualizar");
    koema_comp.until(&mut loja, &world.seen, "why it was not done", refused_by_the_suspension);
    assert!(helper_calls(&world).is_empty() && leftovers(&world).is_empty(), "{:?}", leftovers(&world));
}

/// Said twice: in the place of the button, and by the request that ended there.
fn refused_by_the_suspension(screen: &seen::Screen) -> bool {
    screen.all("label").iter().filter(|label| label.name == AUR_SUSPENDED).count() == 2
}

/// What the build needs is not installed either, for an update that would be held.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn during_a_suspension_an_aur_update_installs_nothing_of_what_its_build_needs() {
    let server = Server::start();
    let (mut koema_comp, mut loja, world) = with_an_update(&server, "aur-suspensao-antes", None, "coreutils");
    crate::installing::put_state(&world, &suspension_state::released());
    koema_comp.until(&mut loja, &world.seen, "the button", |s| s.find("button", "Atualizar").is_some());
    open_window(&mut koema_comp, &mut loja, &world, "Atualizar");
    crate::installing::put_state(&world, &suspension_state::suspended([suspension_state::REASON; 3]));
    say_yes(&mut koema_comp, &mut loja, &world, "Atualizar");
    koema_comp.until(&mut loja, &world.seen, "why it was not done", refused_by_the_suspension);
    assert!(real_calls(&world).is_empty() && helper_calls(&world).is_empty(), "{:?}", real_calls(&world));
}

/// A suspension this machine did not know of is found out before the build, as the Painel's click does.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn an_aur_update_fetches_the_state_before_the_build() {
    use crate::private_pkexec::{Fetch, Pkexec};
    let server = Server::start();
    let (mut koema_comp, mut loja, world) = with_an_update(&server, "aur-suspensao-busca", None, "");
    crate::installing::put_state(&world, &suspension_state::released());
    let state = world.config.parent().unwrap().parent().unwrap().join("suspensao/estado");
    let fetch = Fetch::Ends(Box::new(move || suspension_state::write(&state, suspension_state::suspended([suspension_state::REASON; 3]))));
    let pkexec = Pkexec::start(&world.config.parent().unwrap().parent().unwrap().join("bin"), fetch);
    koema_comp.until(&mut loja, &world.seen, "the button", |s| s.find("button", "Atualizar").is_some());
    open_window(&mut koema_comp, &mut loja, &world, "Atualizar");
    assert!(pkexec.asked().is_empty());
    say_yes(&mut koema_comp, &mut loja, &world, "Atualizar");
    koema_comp.until(&mut loja, &world.seen, "why it was not done", refused_by_the_suspension);
    assert_eq!(pkexec.asked(), [["--disable-internal-agent", "/usr/lib/koema-suspensao/pedir"]]);
    assert!(helper_calls(&world).is_empty() && leftovers(&world).is_empty(), "{:?}", leftovers(&world));
}

/// A new one changes nothing that is installed: the hook lets it pass, and so does the Loja.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn during_a_suspension_a_new_aur_package_installs() {
    let server = Server::start();
    serve(&server, "toyaur", &toy("toyaur", "", ""), "");
    let (mut koema_comp, mut loja, world) = open("aur-suspensao-novo", &setup(&server));
    crate::installing::put_state(&world, &suspension_state::suspended([suspension_state::REASON; 3]));
    open_page(&mut koema_comp, &mut loja, &world, "toyaur");
    koema_comp.until(&mut loja, &world.seen, "the review", ready);
    accept(&mut koema_comp, &mut loja, &world);
    koema_comp.run_until(&mut loja, "the files are installing", |_| running(&world));
    release(&world, &["toyaur"]);
    let page = koema_comp.until(&mut loja, &world.seen, "installed", installed_here);
    assert!(!page.says(AUR_SUSPENDED), "{}", page.dump());
}

#[test]
fn with_only_packages_of_no_repository_installed_instalados_shows_the_aur_s_or_says_there_is_none() {
    let installed = |name: &str| private_packagekit::Package { id: format!("{name};1-1;any;installed"), summary: "a made-up package".into(), size: Some(1_000), info: 1 };
    let server = Server::start();
    let pkgbuild = toy("toyaur", "", "");
    serve(&server, "toyaur", &pkgbuild, "");
    // one put in by hand is nobody's here
    let (mut koema_comp, mut loja, world) = open("aur-avulso", &Setup { packages: Some(vec![installed("avulso")]), ..setup(&server) });
    pictures::section(&mut koema_comp, &mut loja, &world, "Instalados");
    koema_comp.until(&mut loja, &world.seen, "the empty page", |s| s.says("Nenhum aplicativo instalado por aqui ainda"));
    drop((koema_comp, loja, world));
    let (mut koema_comp, mut loja, world) = open("aur-sozinho", &Setup { packages: Some(vec![installed("toyaur")]), ..setup(&server) });
    accepted_before(&server, &world, "toyaur", &pkgbuild);
    pictures::section(&mut koema_comp, &mut loja, &world, "Instalados");
    let page = koema_comp.until(&mut loja, &world.seen, "the AUR's part", |s| s.all("list item").iter().any(|n| n.name == "toyaur"));
    assert!(!page.says("Nenhum aplicativo instalado por aqui ainda"), "{}", page.dump());
}

#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn the_page_of_a_name_that_is_the_systems_says_so_at_the_top_and_has_no_button_to_accept() {
    use private_packagekit::Package;
    let server = Server::start();
    serve(&server, "bash", &toy("bash", "", ""), "");
    for installed in [false, true] {
        let mut list = packages(true);
        list.push(Package::listed("bash", "0.5-1", 1_000, installed));
        let (mut koema_comp, mut loja, world) = open(&format!("aur-sistema-{installed}"), &Setup { packages: Some(list), session: true, ..setup(&server) });
        crate::appimages::second_start(&mut koema_comp, &mut loja, &world, &["--aur".to_owned(), "bash".to_owned()]);
        koema_comp.until(&mut loja, &world.seen, "the notice", |s| has(s, "bash já está nos repositórios do sistema"));
        koema_comp.wait(&mut loja, Duration::from_millis(1500));
        let page = koema_comp.read(&mut loja, &world.seen);
        assert!(page.find("button", "Instalar").is_none() && page.find("button", "Atualizar").is_none(), "{}", page.dump());
        assert!(!has(&page, "Há uma versão nova no AUR"), "{}", page.dump());
        // the notice comes before what the AUR says
        let at = |part: &str| page.nodes().iter().position(|n| n.name.contains(part)).unwrap_or_else(|| panic!("{part}: {}", page.dump()));
        assert!(at("já está nos repositórios do sistema") < at("O que o AUR diz"));
    }
}

/// The lines named `name` that the search shows, once the other packages have been looked for.
fn lines_of(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, name: &str) -> usize {
    koema_comp.until(loja, &world.seen, "the other packages", |s| !s.says("Procurando outros pacotes"));
    koema_comp.wait(loja, Duration::from_millis(1000));
    koema_comp.read(loja, &world.seen).all("list item").iter().filter(|n| n.name == name).count()
}

#[test]
fn a_package_built_from_the_aur_has_one_line_in_the_search_and_never_says_dos_repositorios() {
    let installed = |name: &str| private_packagekit::Package { id: format!("{name};1-1;any;installed"), summary: "a made-up package".into(), size: Some(1_000), info: 1 };
    let server = Server::start();
    let pkgbuild = toy("toyaur", "", "");
    serve(&server, "toyaur", &pkgbuild, "");
    // with the AUR on: in "Do AUR" only
    let (mut koema_comp, mut loja, world) = open("aur-uma-linha", &Setup { packages: Some(vec![installed("toyaur")]), ..setup(&server) });
    accepted_before(&server, &world, "toyaur", &pkgbuild);
    search(&mut koema_comp, &mut loja, &world, "toyaur");
    assert_eq!(lines_of(&mut koema_comp, &mut loja, &world, "toyaur"), 1);
    assert!(!koema_comp.read(&mut loja, &world.seen).says("Outros pacotes: toyaur"));
    drop((koema_comp, loja, world));
    // with the AUR off: in "Outros pacotes", and its page does not say "Dos repositórios"
    let off = Setup { packages: Some(vec![installed("toyaur")]), files: vec![("store.toml", "")], ..setup(&server) };
    let (mut koema_comp, mut loja, world) = open("aur-uma-linha-desligado", &off);
    accepted_before(&server, &world, "toyaur", &pkgbuild);
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_text(&mut loja, "toyaur");
    koema_comp.until(&mut loja, &world.seen, "the row", |s| s.all("list item").iter().any(|n| n.name == "toyaur"));
    koema_comp.type_key(&mut loja, DOWN);
    for _ in 0..40 {
        if koema_comp.read(&mut loja, &world.seen).all("list item").iter().any(|row| row.focused && row.name == "toyaur") {
            break;
        }
        koema_comp.type_key(&mut loja, TAB);
    }
    koema_comp.type_key(&mut loja, ENTER);
    let page = koema_comp.until(&mut loja, &world.seen, "its page", |s| s.find("heading", "toyaur").is_some() && s.says("Do AUR"));
    assert!(!page.says("Dos repositórios"), "{}", page.dump());
}

#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn a_page_of_the_aur_that_is_left_leaves_no_widget_alive() {
    let server = Server::start();
    serve(&server, "toyaur", &toy("toyaur", "", ""), "");
    serve(&server, "toyhere", &toy("toyhere", "", ""), "");
    let mut list = packages(true);
    list.push(private_packagekit::Package::listed("toyhere", "1-1", 1_000, true));
    let (setup, sobras) = counting_what_is_left("sobras-aur-conta", Setup { packages: Some(list), ..setup(&server) });
    let (mut koema_comp, mut loja, world) = open("sobras-aur", &setup);
    accepted_before(&server, &world, "toyhere", &toy("toyhere", "", ""));
    // one that is not installed and one that is
    for name in ["toyaur", "toyhere", "toyaur", "toyhere"] {
        open_page(&mut koema_comp, &mut loja, &world, name);
        koema_comp.until(&mut loja, &world.seen, "what the AUR says", |s| has(s, "Mantenedor") && installed_here(s) == (name == "toyhere"));
        koema_comp.type_key(&mut loja, ESC);
        koema_comp.type_key(&mut loja, ESC);
        koema_comp.until(&mut loja, &world.seen, "the Início again", |s| s.find("heading", "Destaques").is_some() && !has(s, "Resultados para"));
    }
    pictures::section(&mut koema_comp, &mut loja, &world, "Configurações");
    nothing_is_left(&mut koema_comp, &mut loja, &world, &sobras);
}

/// Enter on "Ver a linha" in the same breath as the Tab that reaches it, while the window is still sliding to
/// the button: that slide does not take the line out of sight.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn ver_a_linha_pressed_while_the_window_still_slides_to_it_leaves_the_line_in_sight() {
    pressed_while_the_window_slides("aur-ver-linha-tab", 10);
}

/// The same, often enough to see a miss of one time in ten.
#[test]
#[ignore = "slow: 30 windows, run before an image and when GTK changes"]
fn ver_a_linha_pressed_while_the_window_still_slides_to_it_thirty_times() {
    pressed_while_the_window_slides("aur-ver-linha-tab-30", 30);
}

fn pressed_while_the_window_slides(run: &str, rounds: usize) {
    let server = Server::start();
    // enough findings for the last one's button to be out of the window at first
    let many: String = (1..=10).map(|n| format!("# hidden {n}: \u{202E}x\n# line {n}\n")).collect();
    serve(&server, "toymany", &toy("toymany", &many, ""), "");
    let (mut koema_comp, mut loja, world) = open(run, &setup(&server));
    open_page(&mut koema_comp, &mut loja, &world, "toymany");
    koema_comp.until(&mut loja, &world.seen, "the button", ready);
    let last = |s: &seen::Screen| window_of(s).all("button").into_iter().rfind(|b| b.name.starts_with("Ver a linha")).cloned().unwrap_or_else(|| panic!("{}", s.dump()));
    // how many steps back from Cancelar, where the keyboard starts
    let mut page = open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    let (_, bottom) = world.seen.top_and_bottom(&last(&page));
    let (buttons, _) = world.seen.top_and_bottom(window_of(&page).find("button", "Cancelar").unwrap());
    assert!(bottom > buttons, "nothing to slide to: the button is at {bottom}, over {buttons}");
    // the line that button says it leads to, as the window has it
    let line: usize = labels_with(&page, "Em PKGBUILD, linha ").last().and_then(|said| said.split("linha ").last()?.trim_end_matches('.').parse().ok()).unwrap_or_else(|| panic!("{}", page.dump()));
    let mut steps = 0;
    while !last(&page).focused {
        assert!(steps < 20, "the keyboard never reached the last finding: {}", page.dump());
        koema_comp.chord(&mut loja, &[SHIFT, TAB]);
        steps += 1;
        page = koema_comp.read(&mut loja, &world.seen);
    }
    koema_comp.type_key(&mut loja, ESC);
    let mut wrong = Vec::new();
    for round in 0..rounds {
        koema_comp.until(&mut loja, &world.seen, "closed", |s| s.find("dialog", WINDOW).is_none());
        open_window(&mut koema_comp, &mut loja, &world, "Instalar");
        for _ in 0..steps {
            koema_comp.chord(&mut loja, &[SHIFT, TAB]);
        }
        koema_comp.type_key(&mut loja, ENTER);
        koema_comp.until(&mut loja, &world.seen, "the file", |s| s.find("text box", "Arquivo PKGBUILD").is_some_and(|t| t.focused));
        // what scrolls has scrolled
        koema_comp.wait(&mut loja, Duration::from_millis(700));
        let page = koema_comp.read(&mut loja, &world.seen);
        let file = window_of(&page).find("text box", "Arquivo PKGBUILD").unwrap().clone();
        let at: usize = world.seen.text(&file).split_inclusive('\n').take(line - 1).map(|l| l.chars().count()).sum();
        wrong.extend(out_of_sight(&world, &page, at as i32).map(|said| format!("round {round}: {said}")));
        koema_comp.type_key(&mut loja, ESC);
    }
    assert!(wrong.is_empty(), "the line is out of sight: {wrong:#?}");
}

/// Shift+Tab right after "Ver a linha", on a low screen where the file's box fills the window: the window goes to
/// what has the keyboard now, the file's title over the box, and is not pulled back to the line.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn the_keyboard_taken_elsewhere_right_after_ver_a_linha_leaves_what_has_the_keyboard_in_sight() {
    let server = Server::start();
    // enough findings for the ones on top to be out of the window when the file is in it
    let many: String = (1..=10).map(|n| format!("# hidden {n}: \u{202E}x\n# line {n}\n")).collect();
    serve(&server, "toymany", &toy("toymany", &many, ""), "");
    let (mut koema_comp, mut loja, world) = open("aur-ver-linha-sai", &Setup { size: (1280, 400), ..setup(&server) });
    open_page(&mut koema_comp, &mut loja, &world, "toymany");
    koema_comp.until(&mut loja, &world.seen, "the button", ready);
    let (mut wrong, mut judged) = (Vec::new(), 0);
    let mut skipped = Vec::new();
    // at another moment each time, until enough presses came while the window scrolled
    for gap in (240..340).step_by(10).cycle().take(25) {
        if judged == 8 {
            break;
        }
        let page = open_window(&mut koema_comp, &mut loja, &world, "Instalar");
        let go = window_of(&page).all("button").into_iter().rfind(|b| b.name.starts_with("Ver a linha")).cloned().unwrap_or_else(|| panic!("{}", page.dump()));
        world.seen.click(&go);
        koema_comp.wait(&mut loja, Duration::from_millis(gap));
        koema_comp.chord(&mut loja, &[SHIFT, TAB]);
        koema_comp.wait(&mut loja, Duration::from_millis(900));
        let page = koema_comp.read(&mut loja, &world.seen);
        let window = window_of(&page);
        let on = window.nodes().iter().rfind(|n| n.focused).unwrap_or_else(|| panic!("{}", page.dump()));
        let (top, bottom) = world.seen.top_and_bottom(on);
        let (_, title) = world.seen.top_and_bottom(window.find("heading", WINDOW).unwrap());
        let (buttons, _) = world.seen.top_and_bottom(window.find("button", "Cancelar").unwrap());
        // not judged: pressed before the button did its work, or before the file's text scrolled. The window may have
        // gone to the file's box by then, and the title that has the keyboard may be out of sight: a known limit
        let file = window.find("text box", "Arquivo PKGBUILD").unwrap();
        let begun = world.seen.characters(file, 0, 1).is_some_and(|(_, start, _, _)| start < world.seen.top_and_bottom(file).0);
        if on.role != "text box" && begun {
            judged += 1;
            if top < title || top >= buttons {
                wrong.push(format!("{gap} ms: {} {}, {top}..{bottom}, window {title}..{buttons}", on.role, on.name));
            }
        } else {
            skipped.push(format!("{gap} ms: on the {}, {top}..{bottom}", if on.role == "text box" { "file still" } else { "title" }));
        }
        koema_comp.type_key(&mut loja, ESC);
        koema_comp.until(&mut loja, &world.seen, "closed", |s| s.find("dialog", WINDOW).is_none());
    }
    // straight to the terminal, for a test that passes too: how much of it was judged
    let _ = writeln!(std::io::stderr(), "Shift+Tab after Ver a linha: {judged} judged, {} out of sight; {} too early, not judged: {skipped:?}", wrong.len(), skipped.len());
    assert!(judged == 8, "only {judged} presses came while the window scrolled");
    assert!(wrong.is_empty(), "what has the keyboard is out of sight: {wrong:#?}");
}

/// Where the character `at` of the PKGBUILD is, when it is not in its file's box and in the part of the window
/// that scrolls, which is between the title and the buttons.
fn out_of_sight(world: &World, page: &seen::Screen, at: i32) -> Option<String> {
    let window = window_of(page);
    let file = window.find("text box", "Arquivo PKGBUILD").unwrap();
    let (_, top, _, height) = world.seen.characters(file, at, at + 1).expect("the line has a place");
    let (box_top, box_bottom) = world.seen.top_and_bottom(file);
    let (_, title) = world.seen.top_and_bottom(window.find("heading", WINDOW).unwrap());
    let (buttons, _) = world.seen.top_and_bottom(window.find("button", "Cancelar").unwrap());
    let seen = height > 0 && top >= box_top.max(title) && top + height <= box_bottom.min(buttons);
    (!seen).then(|| format!("line {top}+{height}, file {box_top}..{box_bottom}, window {title}..{buttons}"))
}

/// The window of the recipe closed while it is still going to a line, and the list of "Trocar", on
/// the page and in the window: nothing of them stays.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn the_window_of_the_recipe_and_the_list_of_trocar_leave_no_widget_alive() {
    let server = Server::start();
    let (setup, sobras) = counting_what_is_left("sobras-receita-conta", provides_setup(&server, "sobras-receita", &["jre-a", "jre-b"], &[]));
    serve(&server, "toyroot", &toy("toyroot", "depends=(java-runtime)\n# hidden: \u{202E}x\n", ""), "\tdepends = java-runtime");
    let (mut koema_comp, mut loja, world) = open("sobras-receita", &setup);
    for gap in [10, 25, 40, 60] {
        open_page(&mut koema_comp, &mut loja, &world, "toyroot");
        koema_comp.until(&mut loja, &world.seen, "the pick", |s| ready(s) && s.find("button", TROCAR).is_some());
        // another package on the page, and again in the window: each time what the page says of the needs is made anew
        change_the_pick(&mut koema_comp, &mut loja, &world);
        koema_comp.until(&mut loja, &world.seen, "the button again", ready);
        open_window(&mut koema_comp, &mut loja, &world, "Instalar");
        let page = change_the_pick(&mut koema_comp, &mut loja, &world);
        let go = window_of(&page).all("button").into_iter().find(|b| b.name.starts_with("Ver a linha")).cloned().unwrap_or_else(|| panic!("{}", page.dump()));
        let cancel = window_of(&page).find("button", "Cancelar").unwrap().clone();
        // one right after the other: the window closes in the first frames of the recipe on it
        world.seen.click(&go);
        koema_comp.wait(&mut loja, Duration::from_millis(gap));
        world.seen.click(&cancel);
        koema_comp.until(&mut loja, &world.seen, "closed", |s| s.find("dialog", WINDOW).is_none());
        koema_comp.type_key(&mut loja, ESC);
        koema_comp.type_key(&mut loja, ESC);
        koema_comp.until(&mut loja, &world.seen, "the Início again", |s| s.find("heading", "Destaques").is_some() && !has(s, "Resultados para"));
    }
    pictures::section(&mut koema_comp, &mut loja, &world, "Configurações");
    nothing_is_left(&mut koema_comp, &mut loja, &world, &sobras);
}

#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn the_keyboard_stays_on_trocar_after_another_package_is_taken_on_the_page() {
    let server = Server::start();
    let (mut koema_comp, mut loja, world) = provides_world(&server, "aur-trocar-pagina", &["jre-a", "jre-b"], &[]);
    open_page(&mut koema_comp, &mut loja, &world, "toyroot");
    koema_comp.until(&mut loja, &world.seen, "the page", ready);
    let mut found = Vec::new();
    for _ in 0..4 {
        change_the_pick(&mut koema_comp, &mut loja, &world);
        // the needs are asked again and shown a second time
        koema_comp.wait(&mut loja, Duration::from_secs(1));
        found.push(crate::keyboard_elsewhere::focused(&koema_comp.read(&mut loja, &world.seen)));
    }
    assert_eq!(found, ["button Trocar"; 4]);
}

const TWO: [(&str, u32); 2] = [("jre-plain", 90), ("jre-fonts", 3)];
/// The one that needs some-font is the first of the list.
const FONTS_FIRST: [(&str, u32); 2] = [("jre-plain", 90), ("jre-fonts", 500)];
const THREE: [(&str, u32); 3] = [("jre-plain", 90), ("jre-fonts", 3), ("jre-new", 50)];

/// The packages of the AUR that provide java-runtime, with their votes.
fn java_is_provided_by(server: &Server, all: &[(&str, u32)]) {
    let found: Vec<_> = all.iter().map(|(name, votes)| voted(name, *votes)).collect();
    server.set("/rpc/v5/search/java-runtime?by=provides", Resp::json(json!({"version": 5, "type": "search", "resultcount": found.len(), "results": found})));
}

fn voted(name: &str, votes: u32) -> serde_json::Value {
    let mut p = pkg(name, name, "1-1", json!("someone"), 1_700_000_000);
    p["NumVotes"] = json!(votes);
    p
}

/// The Loja with a `toyroot` that needs some-shell (two in the repositories) and java-runtime (of the AUR); of those
/// that provide the second, jre-fonts needs some-font, which is a third choice.
fn three_needs(server: &Server, name: &str) -> (KoemaComp, Loja, World) {
    three_needs_with(server, name, &[])
}

fn three_needs_with(server: &Server, name: &str, installed: &[private_packagekit::Package]) -> (KoemaComp, Loja, World) {
    let nothing = || Resp::json(json!({"version": 5, "type": "multiinfo", "resultcount": 0, "results": []}));
    for path in ["info?arg%5B%5D=java-runtime", "info?arg%5B%5D=some-font", "search/some-font?by=provides"] {
        server.set(&format!("/rpc/v5/{path}"), nothing());
    }
    for (name, votes) in TWO {
        server.set(&format!("/rpc/v5/info?arg%5B%5D={name}"), Resp::json(json!({"version": 5, "type": "multiinfo", "resultcount": 1, "results": [voted(name, votes)]})));
    }
    let (fonts, shells) = (["font-a", "font-b"], ["shell-a", "shell-b"]);
    let mut list = packages(true);
    list.extend_from_slice(installed);
    list.extend(fonts.into_iter().chain(shells).map(|n| private_packagekit::Package::listed(n, "1-1", 3_000_000, false)));
    let mut tools = Setup { packages: Some(list.clone()), session: !installed.is_empty(), ..setup(server) };
    tools.extra_env.retain(|(key, _)| !key.starts_with("KOEMA_LOJA_PACMAN"));
    tools.extra_env.extend(pacman_env(name, &list, &[("some-font", &fonts), ("some-shell", &shells)]));
    serve(server, "toyroot", &toy("toyroot", "depends=(some-shell java-runtime)\n", ""), "\tdepends = some-shell\n\tdepends = java-runtime");
    let (tools, _) = counting_what_is_left(name, tools);
    let (koema_comp, loja, world) = open(name, &tools);
    // accepted before, so that what it needs is asked too
    let recipe = [("PKGBUILD", toy("jre-fonts", "depends=(some-font)\n", "")), (".SRCINFO", srcinfo("jre-fonts", "1-1", "\tdepends = some-font"))];
    let recipe = aurcommon::recipe("jre-fonts", &recipe.each_ref().map(|(name, text)| (*name, text.as_str())));
    aurcommon::aur(server, &world.runtime_dir).accept(&recipe, Some("someone"), 1).unwrap();
    (koema_comp, loja, world)
}

/// A package that brings a choice of its own, or that takes it away again, and a list that is itself another one by
/// the time it is asked again: the keyboard is on the "Trocar" that was used, on the page and in the window.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn the_keyboard_stays_on_trocar_when_the_package_taken_changes_the_choices_themselves() {
    let server = Server::start();
    let (mut koema_comp, mut loja, world) = three_needs(&server, "aur-trocar-escolhas");
    let mut found = Vec::new();
    for window in [false, true] {
        java_is_provided_by(&server, &TWO);
        open_page(&mut koema_comp, &mut loja, &world, "toyroot");
        koema_comp.until(&mut loja, &world.seen, "the pick", |s| ready(s) && has(s, "Para java-runtime: jre-plain ("));
        if window {
            open_window(&mut koema_comp, &mut loja, &world, "Instalar");
        }
        let on_top = |s: &seen::Screen| if window { window_of(s) } else { s.clone() };
        // the line whose "Trocar" is used, what is taken in it, what the AUR lists for the first one by then, and how many
        // lines that makes. The first line is never touched: GTK gives the keyboard of what goes away to the first button
        for (line, taken, listed, lines) in [(1, "jre-fonts", &TWO[..], 3), (2, "font-b", &THREE, 3), (2, "font-a", &TWO, 3), (1, "jre-plain", &THREE, 2), (1, "jre-fonts", &TWO, 3), (1, "jre-plain", &TWO, 2)] {
            java_is_provided_by(&server, listed);
            let trocar = |s: &seen::Screen| on_top(s).all("button").into_iter().filter(|b| b.name == TROCAR).cloned().collect::<Vec<_>>();
            let page = koema_comp.read(&mut loja, &world.seen);
            world.seen.click(&trocar(&page)[line]);
            let page = koema_comp.until(&mut loja, &world.seen, "the list", |s| radio_of(&on_top(s), &format!("{taken}, ")).is_some());
            world.seen.click(&radio_of(&on_top(&page), &format!("{taken}, ")).unwrap());
            let need = ["some-shell", "java-runtime", "some-font"][line];
            koema_comp.until(&mut loja, &world.seen, "the choices of the new pick", |s| has(&on_top(s), &format!("Para {need}: {taken} (")) && trocar(s).len() == lines);
            // the needs are asked again and shown a second time
            koema_comp.wait(&mut loja, Duration::from_secs(1));
            let page = koema_comp.read(&mut loja, &world.seen);
            found.push((window, line, taken, trocar(&page).iter().position(|b| b.focused), crate::keyboard_elsewhere::focused(&page)));
        }
        koema_comp.type_key(&mut loja, ESC);
        koema_comp.type_key(&mut loja, ESC);
        koema_comp.type_key(&mut loja, ESC);
        koema_comp.until(&mut loja, &world.seen, "the Início again", |s| s.find("heading", "Destaques").is_some() && !has(s, "Resultados para"));
    }
    assert!(found.iter().all(|(_, line, _, keyboard, _)| *keyboard == Some(*line)), "{found:#?}");
    // and of the lines that were made again beside others that stayed, nothing is alive
    pictures::section(&mut koema_comp, &mut loja, &world, "Configurações");
    let sobras = world.sobras.as_deref().expect("it was told to count");
    nothing_is_left(&mut koema_comp, &mut loja, &world, sobras);
}

/// Where the keyboard is, among the buttons "Trocar" and by its name.
fn on_which_trocar(page: &seen::Screen) -> (Option<usize>, String) {
    (trocars(page).iter().position(|b| b.focused), crate::keyboard_elsewhere::focused(page))
}

fn trocars(page: &seen::Screen) -> Vec<seen::Node> {
    page.all("button").into_iter().filter(|b| b.name == TROCAR).cloned().collect()
}

/// Takes `package` in the list of the "Trocar" of the line `line`.
fn take(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, line: usize, package: &str) {
    let page = koema_comp.read(loja, &world.seen);
    world.seen.click(&trocars(&page)[line]);
    let page = koema_comp.until(loja, &world.seen, "the list", |s| radio_of(s, &format!("{package}, ")).is_some());
    world.seen.click(&radio_of(&page, &format!("{package}, ")).unwrap());
    koema_comp.until(loja, &world.seen, "the pick", |s| has(s, &format!(": {package} (")));
}

/// While the answer to a pick is on its way, the person opens the list of another line, or goes to the line that the
/// answer takes away. The list stays open only if it still says what can be taken, and the keyboard never goes to the
/// "Trocar" of another line, which the next Enter would open.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn the_choices_that_arrive_leave_the_open_list_and_never_give_the_keyboard_to_another_trocar() {
    let server = Server::start();
    java_is_provided_by(&server, &TWO);
    let name = "aur-trocar-enquanto";
    let (mut koema_comp, mut loja, world) = three_needs(&server, name);
    let hold = pacman_dir(name).join("hold");
    open_page(&mut koema_comp, &mut loja, &world, "toyroot");
    koema_comp.until(&mut loja, &world.seen, "the pick", |s| ready(s) && trocars(s).len() == 2);

    // a list opened meanwhile, of a line that stays as it was: it is open still, and works
    std::fs::write(&hold, "").unwrap();
    take(&mut koema_comp, &mut loja, &world, 1, "jre-fonts");
    let page = koema_comp.read(&mut loja, &world.seen);
    world.seen.click(&trocars(&page)[0]);
    koema_comp.until(&mut loja, &world.seen, "the list", |s| radio_of(s, "shell-a, ").is_some_and(|r| r.focused));
    std::fs::remove_file(&hold).unwrap();
    let page = koema_comp.until(&mut loja, &world.seen, "the third line", |s| trocars(s).len() == 3);
    assert!(radio_of(&page, "shell-a, ").is_some_and(|r| r.focused), "{}", page.dump());
    world.seen.click(&radio_of(&page, "shell-b, ").unwrap());
    koema_comp.until(&mut loja, &world.seen, "what the resolver took", |s| has(s, "Dos repositórios, a Loja vai instalar antes: ") && has(s, "Para some-shell: shell-b ("));

    // on the line that goes away: Enter does nothing there, and Tab goes to the first line
    std::fs::write(&hold, "").unwrap();
    take(&mut koema_comp, &mut loja, &world, 1, "jre-plain");
    koema_comp.type_key(&mut loja, TAB);
    koema_comp.until(&mut loja, &world.seen, "on the third line", |s| on_which_trocar(s).0 == Some(2));
    std::fs::remove_file(&hold).unwrap();
    koema_comp.until(&mut loja, &world.seen, "the third line gone", |s| trocars(s).len() == 2);
    koema_comp.wait(&mut loja, Duration::from_millis(700));
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.wait(&mut loja, Duration::from_millis(700));
    let page = koema_comp.read(&mut loja, &world.seen);
    let (trocar, keyboard) = on_which_trocar(&page);
    assert!(trocar.is_none() && keyboard == "group O que ele precisa", "{keyboard}: {}", page.dump());
    assert!(radio_of(&page, "shell-a, ").is_none() && radio_of(&page, "jre-plain, ").is_none(), "{}", page.dump());
    koema_comp.type_key(&mut loja, TAB);
    koema_comp.until(&mut loja, &world.seen, "the first line", |s| on_which_trocar(s).0 == Some(0));

    // a list opened meanwhile, that is another one when the answer comes: what is not offered any more cannot be taken
    std::fs::write(&hold, "").unwrap();
    java_is_provided_by(&server, &[THREE[0], THREE[2]]);
    take(&mut koema_comp, &mut loja, &world, 0, "shell-a");
    let page = koema_comp.read(&mut loja, &world.seen);
    world.seen.click(&trocars(&page)[1]);
    koema_comp.until(&mut loja, &world.seen, "the old list", |s| radio_of(s, "jre-fonts, ").is_some_and(|_| radio_of(s, "jre-plain, ").is_some_and(|r| r.focused)));
    std::fs::remove_file(&hold).unwrap();
    let page = koema_comp.until(&mut loja, &world.seen, "the old list gone", |s| radio_of(s, "jre-fonts, ").is_none());
    assert_eq!(on_which_trocar(&page).0, Some(1), "{}", page.dump());
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.until(&mut loja, &world.seen, "the new list", |s| radio_of(s, "jre-new, ").is_some() && radio_of(s, "jre-fonts, ").is_none());
}

/// In the window, the only choice there is goes away with the keyboard on it: the keyboard does not go to "Instalar",
/// which the next Enter would press.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn the_last_choice_that_goes_away_in_the_window_does_not_give_the_keyboard_to_instalar() {
    let server = Server::start();
    java_is_provided_by(&server, &TWO);
    let (mut koema_comp, mut loja, world) = three_needs(&server, "aur-trocar-nenhuma");
    serve(&server, "toyone", &toy("toyone", "depends=(java-runtime)\n", ""), "\tdepends = java-runtime");
    open_page(&mut koema_comp, &mut loja, &world, "toyone");
    koema_comp.until(&mut loja, &world.seen, "the pick", |s| ready(s) && trocars(s).len() == 1);
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    // the first makes two choices; the second leaves one package alone, and no choice
    change_to(&mut koema_comp, &mut loja, &world, "jre-fonts");
    koema_comp.until(&mut loja, &world.seen, "two", |s| trocars(&window_of(s)).len() == 2);
    java_is_provided_by(&server, &TWO[..1]);
    change_to(&mut koema_comp, &mut loja, &world, "jre-plain");
    koema_comp.until(&mut loja, &world.seen, "none", |s| trocars(&window_of(s)).is_empty());
    koema_comp.wait(&mut loja, Duration::from_millis(700));
    // Enter does nothing there: the window stays, and nothing is accepted
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.wait(&mut loja, Duration::from_millis(700));
    let page = koema_comp.read(&mut loja, &world.seen);
    assert_eq!(crate::keyboard_elsewhere::focused(&page), "group O que ele precisa", "{}", page.dump());
    assert!(page.find("dialog", WINDOW).is_some() && !record_of(&world, "toyone").exists(), "{}", page.dump());
}

fn change_to(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, package: &str) {
    let page = koema_comp.read(loja, &world.seen);
    world.seen.click(&trocars(&window_of(&page))[0]);
    let page = koema_comp.until(loja, &world.seen, "the list", |s| radio_of(&window_of(s), &format!("{package}, ")).is_some());
    world.seen.click(&radio_of(&window_of(&page), &format!("{package}, ")).unwrap());
}

/// Two picks, one right after the other, and the answer to the first one comes last: the line, the list and what is
/// installed say the second one.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn the_answer_to_an_older_pick_that_comes_last_does_not_undo_the_newer_one() {
    let server = Server::start();
    let name = "aur-trocar-duas-vezes";
    let _let_go = LetGo(name);
    let (mut koema_comp, mut loja, world) = provides_world(&server, name, &["jre-a", "jre-b"], &[]);
    let (hold, held) = (pacman_dir(name).join("hold-one"), pacman_dir(name).join("held"));
    open_page(&mut koema_comp, &mut loja, &world, "toyroot");
    koema_comp.until(&mut loja, &world.seen, "the pick", |s| ready(s) && has(s, "Para java-runtime: jre-a ("));
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    std::fs::write(&hold, "").unwrap();
    change_the_pick(&mut koema_comp, &mut loja, &world);
    koema_comp.run_until(&mut loja, "the first question is held", |_| held.exists());
    change_the_pick(&mut koema_comp, &mut loja, &world);
    koema_comp.wait(&mut loja, Duration::from_secs(1));
    let page = koema_comp.read(&mut loja, &world.seen);
    assert!(has(&window_of(&page), "Para java-runtime: jre-a ("), "{}", page.dump());
    std::fs::remove_file(&held).unwrap();
    koema_comp.wait(&mut loja, Duration::from_secs(2));
    let page = koema_comp.read(&mut loja, &world.seen);
    let line = page.nodes().iter().find(|n| n.name.starts_with("Para java-runtime: ")).unwrap().name.clone();
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.run_until(&mut loja, "the repository package installs", |_| fake(&world).updating());
    let call = fake(&world).asked_of("InstallPackages").into_iter().find(|c| c.flags & SIMULATE == 0).unwrap();
    assert_eq!((line.as_str(), call.ids), ("Para java-runtime: jre-a (dos repositórios)", vec!["jre-a;1-1;x86_64;extra".to_owned()]));
}

/// The page of `toyroot` open, saying `shown`; `hold` keeps the first question on its way.
fn toyroot_open(server: &Server, name: &str, hold: bool, shown: &str) -> (KoemaComp, Loja, World) {
    let (mut koema_comp, mut loja, world) = three_needs(server, name);
    if hold {
        std::fs::write(pacman_dir(name).join("hold-one"), "").unwrap();
    }
    open_page(&mut koema_comp, &mut loja, &world, "toyroot");
    koema_comp.until(&mut loja, &world.seen, shown, |s| ready(s) && has(s, shown));
    (koema_comp, loja, world)
}

/// While the question is on its way "Instalar" is out of reach, and the window and the screen reader say why; with the
/// answer both say what the program needs, and what is installed is that.
fn out_of_reach_until_answered(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, name: &str, said: &seen::Announcements) {
    koema_comp.wait(loja, Duration::from_millis(2500));
    let page = koema_comp.read(loja, &world.seen);
    let window = window_of(&page);
    assert!(!window.find("button", "Instalar").unwrap().sensitive && has(&window, "Vendo do que ele precisa…"), "{}", page.dump());
    assert_eq!(said.take(), ["Vendo do que ele precisa…"]);
    std::fs::remove_file(pacman_dir(name).join("held")).unwrap();
    let page = koema_comp.until(loja, &world.seen, "the yes", |s| window_of(s).find("button", "Instalar").is_some_and(|b| b.sensitive));
    let window = window_of(&page);
    assert!(!has(&window, "Vendo do que ele precisa…") && has(&window, "Para some-font: font-a ("), "{}", page.dump());
    koema_comp.wait(loja, Duration::from_secs(2));
    let heard = said.take();
    assert!(heard.len() == 1 && heard[0].contains("a Loja vai instalar antes: shell-a, font-a."), "{heard:?}");
    say_yes(koema_comp, loja, world, "Instalar");
    koema_comp.run_until(loja, "what the window said installs", |_| fake(world).updating());
    let ids = fake(world).asked_of("InstallPackages").into_iter().find(|c| c.flags & SIMULATE == 0).unwrap().ids;
    assert_eq!(ids, ["shell-a;1-1;x86_64;extra", "font-a;1-1;x86_64;extra"]);
}

/// "Instalar" was pressed in the window before the page said that jre-fonts comes, and font-a with it: nothing is
/// installed, the window is back with it said, and what is installed after another "Instalar" is what it says.
fn comes_back_with(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, server: &Server, held: &std::path::Path) {
    let installs = |world: &World| fake(world).asked_of("InstallPackages").into_iter().filter(|c| c.flags & SIMULATE == 0).collect::<Vec<_>>();
    koema_comp.wait(loja, Duration::from_secs(4));
    let page = koema_comp.read(loja, &world.seen);
    assert!(installs(world).is_empty(), "installed unseen: {:?}, in {}", installs(world), page.dump());
    let page = koema_comp.until(loja, &world.seen, "the window again", |s| s.find("dialog", WINDOW).is_some() && has(&window_of(s), "Para some-font: font-a ("));
    assert!(has(&window_of(&page), "Para java-runtime: jre-fonts (") && has(&window_of(&page), "Para some-shell: shell-a ("), "{}", page.dump());
    for said in ["Nada foi instalado. Esta é a lista atual do que este programa precisa: confira antes de aceitar.", "a Loja vai instalar antes: shell-a, font-a.", "a Loja vai montar antes: jre-fonts."] {
        assert!(has(&window_of(&page), said), "{said}: {}", page.dump());
    }
    if held.exists() {
        // the question that was on its way is answered last, and otherwise: what the window says stays
        java_is_provided_by(server, &TWO[..1]);
        std::fs::remove_file(held).unwrap();
        koema_comp.wait(loja, Duration::from_secs(3));
        let page = koema_comp.read(loja, &world.seen);
        assert!(has(&window_of(&page), "Para java-runtime: jre-fonts (") && has(&window_of(&page), "Para some-font: font-a ("), "{}", page.dump());
        java_is_provided_by(server, &FONTS_FIRST);
    }
    say_yes(koema_comp, loja, world, "Instalar");
    koema_comp.run_until(loja, "what the window said installs", |_| fake(world).updating());
    let mut ids = installs(world).swap_remove(0).ids;
    ids.sort();
    assert_eq!(ids, ["font-a;1-1;x86_64;extra", "shell-a;1-1;x86_64;extra"]);
}

#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn instalar_right_after_trocar_does_not_install_a_choice_that_was_not_shown() {
    let server = Server::start();
    java_is_provided_by(&server, &TWO);
    let name = "aur-antes-trocar";
    let _let_go = LetGo(name);
    let (mut koema_comp, mut loja, world) = toyroot_open(&server, name, false, "Para java-runtime: jre-plain (");
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    std::fs::write(pacman_dir(name).join("hold-one"), "").unwrap();
    let page = koema_comp.read(&mut loja, &world.seen);
    let trocar = window_of(&page).all("button").into_iter().filter(|b| b.name == TROCAR).nth(1).unwrap().clone();
    world.seen.click(&trocar);
    let page = koema_comp.until(&mut loja, &world.seen, "the list", |s| radio_of(&window_of(s), "jre-fonts, ").is_some());
    let said = world.seen.announcements();
    world.seen.click(&radio_of(&window_of(&page), "jre-fonts, ").unwrap());
    koema_comp.run_until(&mut loja, "the question is on its way", |_| pacman_dir(name).join("held").exists());
    out_of_reach_until_answered(&mut koema_comp, &mut loja, &world, name, &said);
}

#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn instalar_before_the_first_answer_does_not_install_what_was_not_shown() {
    let server = Server::start();
    java_is_provided_by(&server, &FONTS_FIRST);
    let _let_go = LetGo("aur-antes-primeira");
    let (mut koema_comp, mut loja, world) = toyroot_open(&server, "aur-antes-primeira", true, "Vendo do que ele precisa…");
    let said = world.seen.announcements();
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    out_of_reach_until_answered(&mut koema_comp, &mut loja, &world, "aur-antes-primeira", &said);
}

#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn instalar_after_a_question_that_failed_does_not_install_what_was_not_shown() {
    let server = Server::start();
    server.set("/rpc/v5/search/java-runtime?by=provides", Resp::status(500));
    let (mut koema_comp, mut loja, world) = toyroot_open(&server, "aur-antes-falhou", false, "Não consegui ver do que ele precisa");
    java_is_provided_by(&server, &FONTS_FIRST);
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    comes_back_with(&mut koema_comp, &mut loja, &world, &server, &pacman_dir("aur-antes-falhou").join("held"));
}

#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn a_pick_that_changed_by_itself_since_it_was_shown_is_not_installed() {
    let server = Server::start();
    java_is_provided_by(&server, &TWO);
    let (mut koema_comp, mut loja, world) = toyroot_open(&server, "aur-antes-votos", false, "Para java-runtime: jre-plain (");
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    // the votes of the AUR moved while the window was open
    java_is_provided_by(&server, &FONTS_FIRST);
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    comes_back_with(&mut koema_comp, &mut loja, &world, &server, &pacman_dir("aur-antes-votos").join("held"));
}

/// The same, found out on the page of a dependency: the Loja goes back to the package asked for, with its window open.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn a_pick_that_changed_while_a_dependency_was_read_goes_back_to_the_window_of_the_package() {
    let server = Server::start();
    java_is_provided_by(&server, &TWO);
    serve_recipe(&server, "jre-plain", &toy("jre-plain", "", ""), "");
    let (mut koema_comp, mut loja, world) = toyroot_open(&server, "aur-antes-dependencia", false, "Para java-runtime: jre-plain (");
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.until(&mut loja, &world.seen, "the dependency", |s| s.find("heading", "jre-plain").is_some() && ready(s));
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    java_is_provided_by(&server, &FONTS_FIRST);
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    comes_back_with(&mut koema_comp, &mut loja, &world, &server, &pacman_dir("aur-antes-dependencia").join("held"));
}

/// What was said, on the page of the package and on the one of its dependency, is installed with no window coming back.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn what_was_said_page_by_page_goes_to_the_fila_at_once() {
    let server = Server::start();
    java_is_provided_by(&server, &TWO);
    serve_recipe(&server, "jre-plain", &toy("jre-plain", "depends=(some-font)\n", ""), "\tdepends = some-font");
    let (mut koema_comp, mut loja, world) = toyroot_open(&server, "aur-antes-dito", false, "Para java-runtime: jre-plain (");
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    // font-a is said here only
    koema_comp.until(&mut loja, &world.seen, "the dependency", |s| s.find("heading", "jre-plain").is_some() && has(s, "Para some-font: font-a ("));
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.run_until(&mut loja, "the Fila installs what comes first", |_| fake(&world).updating());
    let mut ids = fake(&world).asked_of("InstallPackages").into_iter().find(|c| c.flags & SIMULATE == 0).unwrap().ids;
    ids.sort();
    assert_eq!(ids, ["font-a;1-1;x86_64;extra", "shell-a;1-1;x86_64;extra"]);
}

/// The same for an update: the window that comes back still says "Atualizar".
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn the_window_that_comes_back_from_a_dependency_of_an_update_says_atualizar() {
    let server = Server::start();
    java_is_provided_by(&server, &TWO);
    serve_recipe(&server, "jre-plain", &toy("jre-plain", "", ""), "");
    let older = private_packagekit::Package::listed("toyroot", "0-1", 1_000, true);
    let (mut koema_comp, mut loja, world) = three_needs_with(&server, "aur-antes-atualizar", &[older]);
    crate::appimages::second_start(&mut koema_comp, &mut loja, &world, &["--aur".to_owned(), "toyroot".to_owned()]);
    koema_comp.until(&mut loja, &world.seen, "the pick", |s| has(s, "Para java-runtime: jre-plain ("));
    open_window(&mut koema_comp, &mut loja, &world, "Atualizar");
    say_yes(&mut koema_comp, &mut loja, &world, "Atualizar");
    koema_comp.until(&mut loja, &world.seen, "the dependency", |s| s.find("heading", "jre-plain").is_some() && ready(s));
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    java_is_provided_by(&server, &FONTS_FIRST);
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    let page = koema_comp.until(&mut loja, &world.seen, "the window again", |s| s.find("dialog", WINDOW).is_some() && has(&window_of(s), "Para some-font: font-a ("));
    let window = window_of(&page);
    assert!(window.find("button", "Atualizar").is_some() && window.find("button", "Instalar").is_none(), "{}", page.dump());
}

/// The page that was to open the window again did not load: a later visit does not open it by itself.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn a_window_that_could_not_come_back_does_not_open_by_itself_later() {
    let server = Server::start();
    java_is_provided_by(&server, &TWO);
    serve_recipe(&server, "jre-plain", &toy("jre-plain", "", ""), "");
    let (mut koema_comp, mut loja, world) = toyroot_open(&server, "aur-antes-rede", false, "Para java-runtime: jre-plain (");
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.until(&mut loja, &world.seen, "the dependency", |s| s.find("heading", "jre-plain").is_some() && ready(s));
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    java_is_provided_by(&server, &FONTS_FIRST);
    server.set("/rpc/v5/info?arg%5B%5D=toyroot", Resp::status(500));
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.until(&mut loja, &world.seen, "no page", |s| has(s, "Não consegui abrir a receita"));
    serve(&server, "toyroot", &toy("toyroot", "depends=(some-shell java-runtime)\n", ""), "\tdepends = some-shell\n\tdepends = java-runtime");
    open_page(&mut koema_comp, &mut loja, &world, "toyroot");
    koema_comp.until(&mut loja, &world.seen, "the page", |s| ready(s) && has(s, "Para some-font: font-a ("));
    koema_comp.wait(&mut loja, Duration::from_secs(2));
    let page = koema_comp.read(&mut loja, &world.seen);
    assert!(page.find("dialog", WINDOW).is_none(), "{}", page.dump());
}

/// "Instalar" twice, the second while the first is still asking: one installation, and no window coming back.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn instalar_again_before_the_first_ends_installs_once_and_brings_no_window_back() {
    let server = Server::start();
    java_is_provided_by(&server, &FONTS_FIRST);
    let name = "aur-antes-dois-sins";
    let _let_go = LetGo(name);
    let (mut koema_comp, mut loja, world) = toyroot_open(&server, name, false, "Para some-font: font-a (");
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    std::fs::write(pacman_dir(name).join("hold-one"), "").unwrap();
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    let held = pacman_dir(name).join("held");
    koema_comp.run_until(&mut loja, "the first is asking", |_| held.exists());
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.run_until(&mut loja, "it installs", |_| fake(&world).updating());
    std::fs::remove_file(held).unwrap();
    koema_comp.wait(&mut loja, Duration::from_secs(3));
    let page = koema_comp.read(&mut loja, &world.seen);
    assert!(page.find("dialog", WINDOW).is_none(), "{}", page.dump());
    fake(&world).finish();
    koema_comp.wait(&mut loja, Duration::from_secs(3));
    let installs = fake(&world).asked_of("InstallPackages").into_iter().filter(|c| c.flags & SIMULATE == 0).count();
    assert_eq!(installs, 1);
}

/// The same on the page of a dependency: the program that was asked for is not forgotten.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn instalar_again_on_the_page_of_a_dependency_still_installs_the_program_asked_for() {
    let server = Server::start();
    java_is_provided_by(&server, &TWO);
    serve_recipe(&server, "jre-plain", &toy("jre-plain", "", ""), "");
    let name = "aur-antes-dois-sins-dep";
    let _let_go = LetGo(name);
    let (mut koema_comp, mut loja, world) = toyroot_open(&server, name, false, "Para java-runtime: jre-plain (");
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.until(&mut loja, &world.seen, "the dependency", |s| s.find("heading", "jre-plain").is_some() && ready(s));
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    std::fs::write(pacman_dir(name).join("hold-one"), "").unwrap();
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    let held = pacman_dir(name).join("held");
    koema_comp.run_until(&mut loja, "the first is asking", |_| held.exists());
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.wait(&mut loja, Duration::from_secs(2));
    std::fs::remove_file(held).unwrap();
    // the order is of toyroot, which some-shell is for: the Loja goes back to its page
    koema_comp.until(&mut loja, &world.seen, "the order of toyroot", |s| s.find("heading", "toyroot").is_some() && s.find("list item", "Fila: 1 pedido para fazer").is_some());
    koema_comp.run_until(&mut loja, "it installs", |_| fake(&world).updating());
}

/// The recipe of the dependency changes between two yeses: its page is made again, and the program asked for is still
/// what is installed.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn a_dependency_whose_recipe_changed_after_a_yes_still_leads_to_the_program_asked_for() {
    let server = Server::start();
    java_is_provided_by(&server, &TWO);
    serve_recipe(&server, "jre-plain", &toy("jre-plain", "", ""), "");
    let name = "aur-antes-mudou-dep";
    let _let_go = LetGo(name);
    let (mut koema_comp, mut loja, world) = toyroot_open(&server, name, false, "Para java-runtime: jre-plain (");
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.until(&mut loja, &world.seen, "the dependency", |s| s.find("heading", "jre-plain").is_some() && ready(s));
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    std::fs::write(pacman_dir(name).join("hold-one"), "").unwrap();
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    let held = pacman_dir(name).join("held");
    koema_comp.run_until(&mut loja, "the first is asking", |_| held.exists());
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    serve_recipe(&server, "jre-plain", &toy("jre-plain", "# another one\n", ""), "");
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.until(&mut loja, &world.seen, "the new recipe", |s| s.find("dialog", WINDOW).is_some() && has(&window_of(s), "A receita mudou enquanto você lia."));
    std::fs::remove_file(held).unwrap();
    koema_comp.wait(&mut loja, Duration::from_secs(1));
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.until(&mut loja, &world.seen, "the order of toyroot", |s| s.find("heading", "toyroot").is_some() && s.find("list item", "Fila: 1 pedido para fazer").is_some());
    koema_comp.run_until(&mut loja, "it installs", |_| fake(&world).updating());
}

/// The window that is open when the first "Instalar" goes to the Fila closes by itself, and "Trocar" is out of reach until
/// the order ends: neither would change what is on its way.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn with_the_package_in_the_fila_the_window_closes_and_its_picks_are_only_read() {
    let server = Server::start();
    java_is_provided_by(&server, &FONTS_FIRST);
    let name = "aur-antes-ja-na-fila";
    let _let_go = LetGo(name);
    let (mut koema_comp, mut loja, world) = toyroot_open(&server, name, false, "Para some-font: font-a (");
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    std::fs::write(pacman_dir(name).join("hold-one"), "").unwrap();
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    let held = pacman_dir(name).join("held");
    koema_comp.run_until(&mut loja, "the first is asking", |_| held.exists());
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    std::fs::remove_file(held).unwrap();
    koema_comp.run_until(&mut loja, "it installs", |_| fake(&world).updating());
    let page = koema_comp.until(&mut loja, &world.seen, "no window", |s| s.find("dialog", WINDOW).is_none());
    let picks = |s: &seen::Screen| s.all("button").iter().filter(|b| b.name == TROCAR).map(|b| b.sensitive).collect::<Vec<_>>();
    assert_eq!((picks(&page), page.find("list item", "Fila: 1 pedido para fazer").is_some()), (vec![false; 3], true), "{}", page.dump());
    assert!(!focused_name(&page).is_empty(), "the keyboard is on nothing: {}", page.dump());
    click(&mut koema_comp, &mut loja, &world, "button", "Cancelar");
    koema_comp.until(&mut loja, &world.seen, "the picks again", |s| picks(s) == [true; 3]);
}

/// A pick changed after "Instalar", on the page and then in the window opened again, while the Loja asks once more what
/// the package needs: nothing is installed, and the window is there with the new pick, for another "Instalar".
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn a_pick_changed_after_instalar_is_not_passed_over() {
    let server = Server::start();
    java_is_provided_by(&server, &FONTS_FIRST);
    let name = "aur-depois-do-sim";
    let _let_go = LetGo(name);
    let (mut koema_comp, mut loja, world) = toyroot_open(&server, name, false, "Para some-font: font-a (");
    let (hold, held) = (pacman_dir(name).join("hold-one"), pacman_dir(name).join("held"));
    let installs = |world: &World| fake(world).asked_of("InstallPackages").into_iter().filter(|c| c.flags & SIMULATE == 0).map(|c| c.ids).collect::<Vec<_>>();
    let said_yes = |s: &seen::Screen| s.find("dialog", WINDOW).is_some() && window_of(s).find("button", "Instalar").is_some_and(|b| b.sensitive);

    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    std::fs::write(&hold, "").unwrap();
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.run_until(&mut loja, "the yes is asking", |_| held.exists());
    take(&mut koema_comp, &mut loja, &world, 2, "font-b");
    std::fs::remove_file(&held).unwrap();
    koema_comp.wait(&mut loja, Duration::from_secs(3));
    let page = koema_comp.read(&mut loja, &world.seen);
    assert!(installs(&world).is_empty(), "installed: {:?}, in {}", installs(&world), page.dump());
    let page = koema_comp.until(&mut loja, &world.seen, "the window again", said_yes);
    assert!(has(&window_of(&page), "Para some-font: font-b (") && has(&window_of(&page), "Nada foi instalado. Esta é a lista atual"), "{}", page.dump());

    std::fs::write(&hold, "").unwrap();
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.run_until(&mut loja, "the second yes is asking", |_| held.exists());
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    let page = koema_comp.read(&mut loja, &world.seen);
    world.seen.click(&trocars(&window_of(&page))[2]);
    let page = koema_comp.until(&mut loja, &world.seen, "the list", |s| radio_of(&window_of(s), "font-a, ").is_some());
    world.seen.click(&radio_of(&window_of(&page), "font-a, ").unwrap());
    koema_comp.until(&mut loja, &world.seen, "the pick", |s| has(&window_of(s), "Para some-font: font-a ("));
    std::fs::remove_file(&held).unwrap();
    koema_comp.wait(&mut loja, Duration::from_secs(3));
    let page = koema_comp.until(&mut loja, &world.seen, "the window stays", said_yes);
    assert!(installs(&world).is_empty() && has(&window_of(&page), "Para some-font: font-a ("), "{:?}, in {}", installs(&world), page.dump());

    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.run_until(&mut loja, "it installs", |_| fake(&world).updating());
    let mut ids = installs(&world).swap_remove(0);
    ids.sort();
    assert_eq!(ids, ["font-a;1-1;x86_64;extra", "shell-a;1-1;x86_64;extra"]);
}

/// A list of "Trocar" that was open when the order went to the Fila closes: what is taken there would be shown and not installed.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn a_list_open_when_the_order_goes_to_the_fila_closes() {
    let server = Server::start();
    java_is_provided_by(&server, &FONTS_FIRST);
    let name = "aur-lista-aberta";
    let _let_go = LetGo(name);
    let (mut koema_comp, mut loja, world) = toyroot_open(&server, name, false, "Para some-font: font-a (");
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    std::fs::write(pacman_dir(name).join("hold-one"), "").unwrap();
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    let held = pacman_dir(name).join("held");
    koema_comp.run_until(&mut loja, "the yes is asking", |_| held.exists());
    let page = koema_comp.read(&mut loja, &world.seen);
    world.seen.click(&trocars(&page)[2]);
    koema_comp.until(&mut loja, &world.seen, "the list", |s| radio_of(s, "font-b, ").is_some());
    std::fs::remove_file(held).unwrap();
    koema_comp.run_until(&mut loja, "it installs", |_| fake(&world).updating());
    koema_comp.wait(&mut loja, Duration::from_secs(1));
    let page = koema_comp.read(&mut loja, &world.seen);
    if let Some(open) = radio_of(&page, "font-b, ") {
        world.seen.click(&open);
        koema_comp.wait(&mut loja, Duration::from_secs(1));
        panic!("the list is open, and taking font-b in it leaves the page so: {}", koema_comp.read(&mut loja, &world.seen).dump());
    }
    assert!(has(&page, "Para some-font: font-a (") && !focused_name(&page).is_empty(), "{}", page.dump());
}

/// The same for whoever went to another window with the keyboard in the list, just before the order went to the Fila.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn the_list_that_closes_while_another_window_is_in_use_leaves_the_keyboard_on_the_page() {
    let mut found = Vec::new();
    for (away, name) in [(false, "aur-lista-perto"), (true, "aur-lista-longe")] {
        let server = Server::start();
        java_is_provided_by(&server, &FONTS_FIRST);
        let _let_go = LetGo(name);
        let (mut koema_comp, mut loja, world) = toyroot_open(&server, name, false, "Para some-font: font-a (");
        open_window(&mut koema_comp, &mut loja, &world, "Instalar");
        std::fs::write(pacman_dir(name).join("hold-one"), "").unwrap();
        say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
        let held = pacman_dir(name).join("held");
        koema_comp.run_until(&mut loja, "the yes is asking", |_| held.exists());
        let page = koema_comp.read(&mut loja, &world.seen);
        world.seen.click(&trocars(&page)[2]);
        koema_comp.until(&mut loja, &world.seen, "the keyboard in the list", |s| radio_of(s, "font-a, ").is_some_and(|option| option.focused));
        found.push(crate::keyboard_elsewhere::after_waiting(&mut koema_comp, &mut loja, &world, away, &mut |koema_comp, loja| {
            std::fs::remove_file(&held).unwrap();
            koema_comp.run_until(loja, "it installs", |_| fake(&world).updating());
        }));
    }
    assert!(!found[0].is_empty() && found[1] == found[0], "{found:?}");
}

fn focused_name(screen: &seen::Screen) -> String {
    screen.nodes().iter().find(|n| n.focused).map(|n| n.name.clone()).unwrap_or_default()
}

/// font-a, said to come from the repositories, left them: the one of the AUR, accepted once, does not take its place unsaid.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn a_package_that_changed_from_the_repositories_to_the_aur_is_not_installed_unseen() {
    let server = Server::start();
    java_is_provided_by(&server, &TWO);
    let name = "aur-antes-origem";
    let (mut koema_comp, mut loja, world) = three_needs(&server, name);
    serve(&server, "toyroot", &toy("toyroot", "depends=(font-a)\n", ""), "\tdepends = font-a");
    serve(&server, "font-a", &toy("font-a", "", ""), "");
    let recipe = aurcommon::recipe("font-a", &[("PKGBUILD", &toy("font-a", "", "")), (".SRCINFO", &srcinfo("font-a", "1-1", ""))]);
    aurcommon::aur(&server, &world.runtime_dir).accept(&recipe, Some("someone"), 1).unwrap();
    open_page(&mut koema_comp, &mut loja, &world, "toyroot");
    koema_comp.until(&mut loja, &world.seen, "the repositories", |s| ready(s) && has(s, "Dos repositórios, a Loja vai instalar antes: font-a."));
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    let names = pacman_dir(name).join("names");
    let left = std::fs::read_to_string(&names).unwrap().replace("font-a\n", "");
    std::fs::write(&names, left).unwrap();
    std::fs::remove_file(pacman_dir(name).join("sync/extra.db")).unwrap();
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.wait(&mut loja, Duration::from_secs(4));
    let page = koema_comp.read(&mut loja, &world.seen);
    assert!(page.find("dialog", WINDOW).is_some() && has(&page, "com receitas que você já aceitou, a Loja vai montar antes: font-a."), "{}", page.dump());
}

/// A pick changed on the page of a dependency is the one that counts: what the first page said for it is past.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn a_pick_changed_on_the_page_of_a_dependency_is_installed_at_once() {
    let server = Server::start();
    java_is_provided_by(&server, &TWO);
    serve_recipe(&server, "jre-plain", &toy("jre-plain", "depends=(some-shell)\n", ""), "\tdepends = some-shell");
    let (mut koema_comp, mut loja, world) = toyroot_open(&server, "aur-antes-escolha", false, "Para some-shell: shell-a (");
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.until(&mut loja, &world.seen, "the dependency", |s| s.find("heading", "jre-plain").is_some() && has(s, "Para some-shell: shell-a ("));
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    let page = koema_comp.read(&mut loja, &world.seen);
    seen_click(&world, &window_of(&page), "button", TROCAR);
    let page = koema_comp.until(&mut loja, &world.seen, "the list", |s| radio_of(&window_of(s), "shell-b, ").is_some());
    world.seen.click(&radio_of(&window_of(&page), "shell-b, ").unwrap());
    koema_comp.until(&mut loja, &world.seen, "the other", |s| has(&window_of(s), "Para some-shell: shell-b ("));
    koema_comp.wait(&mut loja, Duration::from_secs(1));
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.run_until(&mut loja, "it installs", |_| fake(&world).updating());
    let ids = fake(&world).asked_of("InstallPackages").into_iter().find(|c| c.flags & SIMULATE == 0).unwrap().ids;
    assert_eq!(ids, ["shell-b;1-1;x86_64;extra"]);
}

/// Opens the list of "Trocar" in what is on top, the page or its window, and takes the package that is not chosen.
fn change_the_pick(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World) -> seen::Screen {
    let on_top = |s: &seen::Screen| if s.find("dialog", WINDOW).is_some() { window_of(s) } else { s.clone() };
    let page = koema_comp.until(loja, &world.seen, "Trocar", |s| on_top(s).find("button", TROCAR).is_some());
    seen_click(world, &on_top(&page), "button", TROCAR);
    let page = koema_comp.until(loja, &world.seen, "the list", |s| radio_of(&on_top(s), "jre-a, ").is_some());
    let other = if radio_of(&on_top(&page), "jre-a, ").unwrap().chosen { "jre-b" } else { "jre-a" };
    world.seen.click(&radio_of(&on_top(&page), &format!("{other}, ")).unwrap());
    koema_comp.until(loja, &world.seen, "the new pick", |s| has(&on_top(s), &format!("Para java-runtime: {other} (")))
}

/// The window of the recipe before the first answer and once it is back, and the page behind it:
/// `aur-<state>-<look>`.
#[test]
#[ignore = "pictures"]
fn pictures_of_the_window_of_a_recipe_that_comes_back() {
    use crate::pictures::{DARK, LIGHT, camera, look, shoot};
    let mut camera = camera();
    let both = |koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, camera: &mut _, state: &str| {
        for (name, shell) in [("escuro", DARK), ("claro", LIGHT)] {
            look(koema_comp, loja, world, shell, "");
            shoot(koema_comp, loja, camera, &format!("aur-{state}-{name}"));
        }
    };
    let server = Server::start();
    java_is_provided_by(&server, &FONTS_FIRST);
    let _let_go = LetGo("foto-aur-espera");
    let (mut koema_comp, mut loja, world) = toyroot_open(&server, "foto-aur-espera", true, "Vendo do que ele precisa…");
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    both(&mut koema_comp, &mut loja, &world, &mut camera, "1-esperando");
    drop((koema_comp, loja, world));

    let server = Server::start();
    java_is_provided_by(&server, &TWO);
    let (mut koema_comp, mut loja, world) = toyroot_open(&server, "foto-aur-volta", false, "Para java-runtime: jre-plain (");
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    java_is_provided_by(&server, &FONTS_FIRST);
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.until(&mut loja, &world.seen, "the window again", |s| s.find("dialog", WINDOW).is_some() && has(&window_of(s), "Para some-font: font-a ("));
    both(&mut koema_comp, &mut loja, &world, &mut camera, "2-de-volta");
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.until(&mut loja, &world.seen, "the page", |s| s.find("dialog", WINDOW).is_none());
    both(&mut koema_comp, &mut loja, &world, &mut camera, "3-pagina");
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.run_until(&mut loja, "it installs", |_| fake(&world).updating());
    koema_comp.chord(&mut loja, &[ALT, UP]);
    koema_comp.run_until(&mut loja, "Alt+Up maximises", |k| k.state.focused_window().is_some_and(|window| window.is_maximized()));
    both(&mut koema_comp, &mut loja, &world, &mut camera, "4-na-fila");
}

/// The walk of `toyroot` stopped on the page of its dependency: the yes there could not see what `toyroot` needs.
fn stopped_on_the_dependency(server: &Server, name: &str) -> (KoemaComp, Loja, World) {
    java_is_provided_by(server, &TWO);
    serve_recipe(server, "jre-plain", &toy("jre-plain", "", ""), "");
    server.set("/rpc/v5/search/jre-plain?by=name-desc", Resp::json(json!({"version": 5, "type": "search", "resultcount": 1, "results": [voted("jre-plain", 90)]})));
    let (mut koema_comp, mut loja, world) = toyroot_open(server, name, false, "Para java-runtime: jre-plain (");
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.until(&mut loja, &world.seen, "the dependency", |s| s.find("heading", "jre-plain").is_some() && ready(s));
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    server.set("/rpc/v5/search/java-runtime?by=provides", Resp::status(500));
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.until(&mut loja, &world.seen, "the yes failed", |s| has(s, "Não consegui ver do que ele precisa"));
    java_is_provided_by(server, &TWO);
    (koema_comp, loja, world)
}

/// The page of the dependency, looked for by its own name.
fn look_for_the_dependency(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World) -> seen::Screen {
    koema_comp.chord(loja, &[CTRL, F]);
    for _ in 0.."toyroot".len() {
        koema_comp.type_key(loja, BACKSPACE);
    }
    open_page(koema_comp, loja, world, "jre-plain");
    koema_comp.until(loja, &world.seen, "the page of the dependency", ready)
}

const OF_TOYROOT: &str = "Este pacote é uma dependência de toyroot.";

/// Going to a section of the sidebar gives up what was being installed: the dependency looked for later is installed alone.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn a_section_of_the_sidebar_ends_the_walk_and_the_dependency_is_installed_alone() {
    let server = Server::start();
    let (mut koema_comp, mut loja, world) = stopped_on_the_dependency(&server, "aur-caminhada-secao");
    crate::pictures::section(&mut koema_comp, &mut loja, &world, "Início");
    koema_comp.until(&mut loja, &world.seen, "the Início", |s| s.find("heading", "jre-plain").is_none());
    let page = look_for_the_dependency(&mut koema_comp, &mut loja, &world);
    assert!(!has(&page, OF_TOYROOT), "{}", page.dump());
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    // running, or already over where nothing can be built
    let one = |s: &seen::Screen| s.all("list item").iter().any(|row| row.name.starts_with("Fila: ") && row.name.contains('1'));
    koema_comp.until(&mut loja, &world.seen, "one order", |s| one(s));
    koema_comp.wait(&mut loja, Duration::from_secs(2));
    let page = koema_comp.read(&mut loja, &world.seen);
    assert!(one(&page) && page.find("heading", "jre-plain").is_some() && !page.dump().contains("toyroot"), "{}", page.dump());
}

/// So does Configurações, and so it is with the question of a yes still on its way: its answer takes the person nowhere.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn configuracoes_with_a_yes_on_its_way_ends_the_walk_and_nothing_is_installed() {
    let server = Server::start();
    java_is_provided_by(&server, &TWO);
    serve_recipe(&server, "jre-plain", &toy("jre-plain", "", ""), "");
    server.set("/rpc/v5/search/jre-plain?by=name-desc", Resp::json(json!({"version": 5, "type": "search", "resultcount": 1, "results": [voted("jre-plain", 90)]})));
    let name = "aur-caminhada-config";
    let _let_go = LetGo(name);
    let (mut koema_comp, mut loja, world) = toyroot_open(&server, name, false, "Para java-runtime: jre-plain (");
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.until(&mut loja, &world.seen, "the dependency", |s| s.find("heading", "jre-plain").is_some() && ready(s));
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    std::fs::write(pacman_dir(name).join("hold-one"), "").unwrap();
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    let held = pacman_dir(name).join("held");
    koema_comp.run_until(&mut loja, "the yes is asking", |_| held.exists());
    crate::pictures::section(&mut koema_comp, &mut loja, &world, "Configurações");
    std::fs::remove_file(held).unwrap();
    koema_comp.wait(&mut loja, Duration::from_secs(3));
    let page = koema_comp.until(&mut loja, &world.seen, "Configurações", |s| s.find("switch", "AUR").is_some());
    assert!(page.find("list item", "Fila: 1 pedido para fazer").is_none(), "{}", page.dump());
    let page = look_for_the_dependency(&mut koema_comp, &mut loja, &world);
    assert!(!has(&page, OF_TOYROOT), "{}", page.dump());
}

/// The window of the recipe given up, "Voltar" and the pages of the walk itself end nothing.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn voltar_and_the_window_given_up_keep_the_walk() {
    let server = Server::start();
    let (mut koema_comp, mut loja, world) = stopped_on_the_dependency(&server, "aur-caminhada-voltar");
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    click(&mut koema_comp, &mut loja, &world, "button", "Cancelar");
    koema_comp.until(&mut loja, &world.seen, "no window", |s| s.find("dialog", WINDOW).is_none());
    click(&mut koema_comp, &mut loja, &world, "button", "Voltar");
    koema_comp.until(&mut loja, &world.seen, "toyroot again", |s| s.find("heading", "toyroot").is_some() && ready(s));
    let page = look_for_the_dependency(&mut koema_comp, &mut loja, &world);
    assert!(has(&page, OF_TOYROOT), "{}", page.dump());
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.until(&mut loja, &world.seen, "the order of toyroot", |s| s.find("list item", "Fila: 1 pedido para fazer").is_some() && s.find("heading", "toyroot").is_some());
}

/// On the page, Esc with a list of "Trocar" open closes the list and leaves the keyboard on its "Trocar"; the next Esc goes back.
#[test]
#[cfg_attr(arch_container, ignore = "needs user namespaces and the user's systemd, which the Arch container has not")]
fn on_the_page_esc_closes_the_open_list_before_it_goes_back() {
    let server = Server::start();
    java_is_provided_by(&server, &TWO);
    let (mut koema_comp, mut loja, world) = toyroot_open(&server, "aur-esc-lista", false, "Para java-runtime: jre-plain (");
    // the keyboard on an option of the list, and then on the "Trocar" that opened it
    for back_to_trocar in [false, true] {
        let page = koema_comp.read(&mut loja, &world.seen);
        world.seen.click(&trocars(&page)[1]);
        koema_comp.until(&mut loja, &world.seen, "the list", |s| radio_of(s, "jre-plain, ").is_some_and(|r| r.focused));
        if back_to_trocar {
            koema_comp.chord(&mut loja, &[SHIFT, TAB]);
            koema_comp.until(&mut loja, &world.seen, "on Trocar", |s| on_which_trocar(s).0 == Some(1));
        }
        koema_comp.type_key(&mut loja, ESC);
        koema_comp.wait(&mut loja, Duration::from_secs(1));
        let page = koema_comp.read(&mut loja, &world.seen);
        assert!(page.find("heading", "toyroot").is_some() && radio_of(&page, "jre-plain, ").is_none(), "{back_to_trocar}: {}", page.dump());
        assert_eq!(on_which_trocar(&page).0, Some(1), "{back_to_trocar}: {}", page.dump());
    }
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.until(&mut loja, &world.seen, "the page before", |s| s.find("heading", "toyroot").is_none());
}

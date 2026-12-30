//! The group "Na Loja" in the Menu Iniciar's search, against Koema Comp and the real
//! shell. The index is a file of this runtime folder (what the Loja writes), the catalogue a folder
//! of it with one file in it, and `koema-loja` a script of the test's own that notes what it is
//! asked: nothing here starts the real Loja, reads the real catalogue or installs anything.

use glib::prelude::ToVariant;
use koema_shell::{
    loja_ages::{Aged, Ages},
    loja_index::{self, Header, Record},
};

use super::*;

const KEY_ESC: u32 = 1;
const KEY_ENTER: u32 = 28;
const KEY_DOWN: u32 = 108;
const KEY_UP: u32 = 103;

pub(crate) fn record(id: &str, name: &str, summary: &str) -> Record {
    Record {
        id: id.into(),
        package: id.to_lowercase(),
        name: name.into(),
        summary: summary.into(),
        words: loja_index::words_of([name, summary, id]),
        icon: String::new(),
        icon_name: "application-x-executable".into(),
        flatpak: false,
        rating: None,
        entry: loja_index::key(id).into(),
    }
}

/// What the Loja has: four terminals (one is the installed `org.koemaos.Terminal`), and a safe.
pub(crate) fn catalogue() -> Vec<Record> {
    vec![
        record("org.koemaos.Terminal.desktop", "Terminal", "Use a linha de comando"),
        record("org.zimba.Terminal", "Terminal Zimba", "Um terminal diferente"),
        record("org.zeta.Terminalzinho", "Terminalzinho Zeta", "Notas rápidas"),
        record("org.quatro.Terminal", "Terminal Quatro", "Mais um terminal"),
        record("org.cinco.Terminal", "Terminal Cinco", "Outro terminal"),
        record("org.cofre.Cofre", "Cofre de Senhas", "Guarde senhas com segurança"),
    ]
}

/// Makes the catalogue's folder, and in it what `koema-loja` writes as the index (`written`, by the
/// script when it is asked to), and the index itself when `present` says so. Returns the folder
/// the script notes in.
pub(crate) fn prepare(runtime_dir: &std::path::Path, records: &[Record], present: bool, written: bool) {
    let catalogo = runtime_dir.join("catalogo");
    std::fs::create_dir_all(catalogo.join("xml")).unwrap();
    std::fs::write(catalogo.join("xml/a.xml.gz"), b"x").unwrap();
    // the session of the tests has no language: the header says so
    let header = Header { languages: String::new(), stamp: loja_index::stamp_of(&catalogo, None) };
    let index = runtime_dir.join("loja-indice.tsv");
    if present {
        loja_index::write(&index, &header, records).unwrap();
    }
    let to_write = runtime_dir.join("index-to-write");
    if written {
        loja_index::write(&to_write, &header, records).unwrap();
    }
    // and what it says of their ages
    let system = records
        .iter()
        .filter_map(|record| Some(Aged { id: record.entry.clone(), levels: record.rating.clone()? }))
        .collect();
    let ages = Ages { stamp: header.stamp, system, flathub: Vec::new() };
    std::fs::write(runtime_dir.join("ages-to-say"), ages.text()).unwrap();
    let bin = runtime_dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let script = format!(
        "#!/bin/sh\necho \"$@\" >> \"{asked}\"\nif [ \"$1\" = --idades ]; then exec cat \"{ages}\"; fi\nif [ \"$1\" = \"--escrever-indice\" ] && [ -f \"{to_write}\" ]; then\n  cp \"{to_write}\" \"{index}.new\" && mv \"{index}.new\" \"{index}\"\nfi\n",
        asked = runtime_dir.join("loja-asked").display(),
        ages = runtime_dir.join("ages-to-say").display(),
        to_write = to_write.display(),
        index = index.display()
    );
    executable_file::write_executable(bin.join("koema-loja"), script);
}

/// The runtime folder of the test `name`, as it is (`runtime_dir` makes it again).
fn folder(name: &str) -> std::path::PathBuf {
    crate::short_dir::base().join(format!("runtime-{name}"))
}

fn asked(runtime: &str) -> Vec<String> {
    std::fs::read_to_string(folder(runtime).join("loja-asked")).unwrap_or_default().lines().map(str::to_owned).collect()
}

fn start(name: &str, present: bool, written: bool) -> Session {
    Session::start_with(name, (1280, 720), "Maria", "", "bar = []\n", move |runtime| prepare(runtime, &catalogue(), present, written))
}

/// Waits until `look` finds something on the Menu.
fn until<T>(session: &mut Session, what: &str, look: impl Fn(&seen::Screen) -> Option<T>) -> T {
    let Session { shell, koema_comp, seen, .. } = session;
    koema_comp.run_until(shell, what, |_, _| look(&seen.screen().window(MENU)))
}

/// The apps of the group, by name, in order.
fn names_of(menu: &seen::Screen) -> Vec<String> {
    menu.names("list item").into_iter().filter_map(|name| name.strip_suffix(", na Loja")).map(str::to_owned).collect()
}

/// The `n`th "Instalar" button of the Menu.
fn install_button(menu: &seen::Screen, n: usize) -> &seen::Node {
    menu.all("button").into_iter().filter(|button| button.name == "Instalar").nth(n).expect("the button")
}

fn pause(session: &mut Session, millis: u64) {
    let until = Instant::now() + Duration::from_millis(millis);
    while Instant::now() < until {
        session.koema_comp.idle(&mut session.shell);
    }
}

#[test]
fn the_group_has_at_most_three_apps_that_are_not_installed_each_with_instalar_which_opens_the_loja_and_nothing_else() {
    let mut menu = start("loja-grupo", true, false);
    menu.open();
    menu.koema_comp.type_text("terminal");
    let screen = until(&mut menu, "the group", |m| (names_of(m).len() == 3).then(|| m.clone()));
    // the installed app first, then the title, then the three that the index has by name; the
    // installed app is not offered again
    assert!(screen.find("list item", "Terminal").is_some() && screen.find("heading", "Na Loja").is_some(), "{}", screen.dump());
    assert_eq!(names_of(&screen), ["Terminal Cinco", "Terminal Quatro", "Terminal Zimba"]);
    assert!(screen.find("list item", "Terminal Cinco, na Loja").is_some());
    assert!(screen.find("list item", "Terminal").unwrap().chosen, "the first installed app stays chosen");
    // a click on "Instalar" opens the page in the Loja, closes the Menu, and nothing else happens
    menu.seen.click(install_button(&screen, 0));
    let Session { shell, koema_comp, .. } = &mut menu;
    koema_comp.run_until(shell, "the Loja asked", |_, _| (!asked("loja-grupo").is_empty()).then_some(()));
    assert_eq!(asked("loja-grupo"), ["--aplicativo org.cinco.Terminal"]);
    koema_comp.run_until(shell, "the Menu closed", |k, s| k.panels(s).is_empty().then_some(()));
    assert!(!folder("loja-grupo").join("opened-Terminal").exists());
}

#[test]
fn the_keyboard_goes_from_the_last_installed_app_into_the_group_and_enter_keeps_what_it_did() {
    let mut menu = start("loja-teclado", true, false);
    menu.open();
    menu.koema_comp.type_text("terminal");
    until(&mut menu, "the group", |m| (names_of(m).len() == 3).then_some(()));
    // one installed match and Enter: the installed app, not the Loja
    menu.koema_comp.type_key(KEY_DOWN);
    let screen = until(&mut menu, "the first of the group chosen", |m| m.find("list item", "Terminal Cinco, na Loja").filter(|n| n.chosen).map(|_| m.clone()));
    assert!(!screen.find("list item", "Terminal").unwrap().chosen);
    menu.koema_comp.type_key(KEY_UP);
    until(&mut menu, "the installed app chosen again", |m| m.find("list item", "Terminal").filter(|n| n.chosen).map(|_| ()));
    menu.koema_comp.type_key(KEY_ENTER);
    let Session { shell, koema_comp, .. } = &mut menu;
    koema_comp.run_until(shell, "the app opened", |_, _| folder("loja-teclado").join("opened-Terminal").exists().then_some(()));
    assert!(asked("loja-teclado").is_empty(), "{:?}", asked("loja-teclado"));
}

#[test]
fn with_no_installed_match_nothing_of_the_group_is_chosen_by_itself_and_down_then_enter_opens_the_page() {
    let mut menu = start("loja-sem-instalado", true, false);
    menu.open();
    menu.koema_comp.type_text("cofre");
    let screen = until(&mut menu, "the group alone", |m| m.find("list item", "Cofre de Senhas, na Loja").map(|_| m.clone()));
    assert!(screen.says("Nenhum aplicativo instalado encontrado"), "{}", screen.dump());
    assert!(!screen.find("list item", "Cofre de Senhas, na Loja").unwrap().chosen);
    // a hurried Enter opens no store
    menu.koema_comp.type_key(KEY_ENTER);
    pause(&mut menu, 700);
    assert!(asked("loja-sem-instalado").is_empty() && !menu.koema_comp.panels(&menu.shell).is_empty());
    menu.koema_comp.type_key(KEY_DOWN);
    until(&mut menu, "chosen", |m| m.find("list item", "Cofre de Senhas, na Loja").filter(|n| n.chosen).map(|_| ()));
    menu.koema_comp.type_key(KEY_ENTER);
    let Session { shell, koema_comp, .. } = &mut menu;
    koema_comp.run_until(shell, "the Loja asked", |_, _| (!asked("loja-sem-instalado").is_empty()).then_some(()));
    assert_eq!(asked("loja-sem-instalado"), ["--aplicativo org.cofre.Cofre"]);
}

#[test]
fn one_letter_asks_nothing_of_the_index_and_a_text_that_nothing_has_says_so() {
    let mut menu = start("loja-letras", true, false);
    menu.open();
    menu.koema_comp.type_text("c");
    pause(&mut menu, 700);
    assert!(menu.menu().find("heading", "Na Loja").is_none());
    menu.koema_comp.type_text("qzx");
    let screen = until(&mut menu, "nothing found", |m| m.says("Nenhum aplicativo encontrado").then(|| m.clone()));
    assert!(screen.find("heading", "Na Loja").is_none());
}

#[test]
fn a_missing_index_is_asked_of_the_loja_once_and_the_group_comes_when_it_is_written() {
    let mut menu = start("loja-escreve", false, true);
    menu.open();
    menu.koema_comp.type_text("terminal");
    // the Menu does not wait: the installed app is there at once; the group, later
    until(&mut menu, "the installed app", |m| m.find("list item", "Terminal").map(|_| ()));
    until(&mut menu, "the group, after the Loja wrote the index", |m| (names_of(m).len() == 3).then_some(()));
    assert_eq!(asked("loja-escreve"), ["--escrever-indice"]);
    // the Menu again: the index is current, the Loja is not asked again
    menu.close();
    menu.open();
    pause(&mut menu, 700);
    assert_eq!(asked("loja-escreve"), ["--escrever-indice"]);
}

#[test]
fn a_loja_that_cannot_write_is_not_asked_again_for_the_same_catalogue_and_the_search_goes_on() {
    let mut menu = start("loja-falha", false, false);
    for _ in 0..2 {
        menu.open();
        menu.koema_comp.type_text("terminal");
        until(&mut menu, "the installed app", |m| m.find("list item", "Terminal").map(|_| ()));
        pause(&mut menu, 700);
        assert!(menu.menu().find("heading", "Na Loja").is_none());
        menu.close();
    }
    assert_eq!(asked("loja-falha"), ["--escrever-indice"]);
}

#[test]
fn without_a_catalogue_the_loja_is_not_asked_for_an_index() {
    let mut menu = Session::start_with("loja-sem-catalogo", (1280, 720), "Maria", "", "bar = []\n", |runtime| {
        let bin = runtime.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        executable_file::write_executable(bin.join("koema-loja"), format!("#!/bin/sh\necho \"$@\" >> \"{}\"\n", runtime.join("loja-asked").display()));
    });
    menu.open();
    menu.koema_comp.type_text("terminal");
    until(&mut menu, "the installed app", |m| m.find("list item", "Terminal").map(|_| ()));
    pause(&mut menu, 700);
    assert!(asked("loja-sem-catalogo").is_empty());
}

#[test]
fn an_account_that_may_not_install_has_no_group_and_nothing_is_read_or_asked() {
    let mut menu = start("loja-parental", false, true);
    let uid = rustix::process::getuid().as_raw();
    menu._accounts.enable_parental(uid);
    menu._accounts.set_parental_elsewhere(uid, "AllowUserInstallation", false.to_variant());
    pause(&mut menu, 1000);
    menu.open();
    menu.koema_comp.type_text("terminal");
    until(&mut menu, "the installed app", |m| m.find("list item", "Terminal").map(|_| ()));
    pause(&mut menu, 900);
    assert!(menu.menu().find("heading", "Na Loja").is_none());
    assert!(asked("loja-parental").is_empty());
}

#[test]
fn with_the_group_under_installed_apps_no_row_is_cut_in_half_where_the_list_rests() {
    // texts of the Loja that start with the pairs of letters below: whatever the installed apps
    // that have them, the group comes under them, in the Menu whole or past the foot
    let pairs = ["de", "ar", "re", "or", "es", "te", "po", "ma", "vi", "im"];
    let records: Vec<Record> = pairs.iter().enumerate().map(|(n, pair)| record(&format!("org.p{n}.P"), &format!("{pair}ixe da Loja {n}"), "Um aplicativo")).collect();
    for (name, appearance) in [("loja-linhas-inteiras", ""), ("loja-linhas-inteiras-grande", "[accessibility]\ntext_scale = 1.5\n")] {
        let mut menu = Session::start_with(name, (1280, 720), "Maria", appearance, "bar = []\n", |runtime| prepare(runtime, &records, true, false));
        menu.open();
        let mut with_group = 0;
        for pair in pairs {
            menu.koema_comp.type_text(pair);
            until(&mut menu, "the group", |m| m.find("heading", "Na Loja").map(|_| ()));
            pause(&mut menu, 400);
            let (whole, hidden, cut) = menu.rows();
            let installed = menu.menu().names("list item").iter().filter(|n| !n.ends_with(", na Loja")).count();
            eprintln!("MEDIDA-LINHAS {name} {pair}: {installed} instalados, {whole} inteiras, {hidden} fora, cortadas {cut:?}");
            assert!(cut.is_empty(), "{name} {pair}: rows cut in half: {cut:?}");
            with_group += 1;
            menu.koema_comp.type_key(KEY_ESC);
        }
        assert_eq!(with_group, pairs.len());
    }
}

const BAR: &str = "Barra de Tarefas do monitor headless-1";

/// What `OarsFilter` says for the age `age` (`None`: no limit).
fn oars(age: Option<u32>) -> glib::Variant {
    let mut limits = koema_shell::accounts::parental::Limits::default();
    limits.set_age(age);
    ("oars-1.1", limits.oars.into_iter().collect::<std::collections::HashMap<_, _>>()).to_variant()
}

/// The catalogue says the installed Calculadora is for adults (nudity "mild" needs 12 or more).
fn adult_calculator() -> Vec<Record> {
    let mut calculator = record("org.koemaos.Calculadora", "Calculadora", "Faz contas");
    calculator.rating = Some(vec![("sex-nudity".into(), "mild".into())]);
    vec![calculator]
}

fn start_rated(name: &str, present: bool, written: bool) -> Session {
    Session::start_with(name, (1280, 720), "Maria", "", "bar = []\n", move |runtime| {
        prepare(runtime, &adult_calculator(), present, written);
        pin(runtime, &["org.koemaos.Calculadora.desktop"]);
    })
}

fn on_bar(menu: &Session, name: &str) -> bool {
    menu.seen.screen().window(BAR).nodes().iter().any(|node| node.name == name)
}

fn until_bar(menu: &mut Session, what: &str, calculator: bool) {
    let Session { shell, koema_comp, seen, .. } = menu;
    koema_comp.run_until(shell, what, |_, _| {
        let found = seen.screen().window(BAR).nodes().iter().any(|node| node.name == "Calculadora");
        (found == calculator).then_some(())
    });
}

#[test]
fn an_installed_app_above_the_age_leaves_the_menu_and_the_bar_and_comes_back_with_the_age_changed_in_the_service() {
    let mut menu = start_rated("loja-idade", true, false);
    let uid = rustix::process::getuid().as_raw();
    menu._accounts.enable_parental(uid);
    // no age: nothing hidden, and the index is not the Menu's business
    until_bar(&mut menu, "Calculadora pinned", true);
    menu._accounts.set_parental_elsewhere(uid, "OarsFilter", oars(Some(10)));
    until_bar(&mut menu, "Calculadora gone from the bar", false);
    menu.open();
    menu.koema_comp.type_text("calc");
    until(&mut menu, "no app", |m| m.nodes().iter().any(|node| node.name == "Nenhum aplicativo encontrado").then_some(()));
    menu.close();
    // 12 years: the "mild" of the Calculadora is allowed again
    menu._accounts.set_parental_elsewhere(uid, "OarsFilter", oars(Some(12)));
    until_bar(&mut menu, "Calculadora back on the bar", true);
    menu.open();
    menu.koema_comp.type_text("calc");
    until(&mut menu, "the app", |m| m.find("list item", "Calculadora").map(|_| ()));
    // the age goes down with the Menu open: Enter opens nothing
    menu._accounts.set_parental_elsewhere(uid, "OarsFilter", oars(Some(10)));
    until_bar(&mut menu, "Calculadora gone again", false);
    menu.koema_comp.type_key(KEY_ENTER);
    pause(&mut menu, 800);
    assert!(!folder("loja-idade").join("opened-Calculadora").exists(), "an app above the age was opened");
    assert_eq!(asked("loja-idade"), ["--idades"], "once, and no index, which is there");
}

#[test]
fn an_account_with_no_age_hides_nothing_by_the_index() {
    let mut menu = start_rated("loja-sem-idade", true, false);
    let uid = rustix::process::getuid().as_raw();
    menu._accounts.enable_parental(uid);
    menu._accounts.set_parental_elsewhere(uid, "AppFilter", (false, Vec::<String>::new()).to_variant());
    pause(&mut menu, 1000);
    assert!(on_bar(&menu, "Calculadora"));
    assert!(asked("loja-sem-idade").is_empty());
}

#[test]
fn an_account_that_may_not_install_has_the_ages_asked_for_once_and_the_index_written_for_the_next_wait() {
    let mut menu = start_rated("loja-idade-sem-instalar", false, true);
    let uid = rustix::process::getuid().as_raw();
    menu._accounts.enable_parental(uid);
    until_bar(&mut menu, "Calculadora pinned", true);
    menu._accounts.set_parental_elsewhere(uid, "AllowUserInstallation", false.to_variant());
    menu._accounts.set_parental_elsewhere(uid, "OarsFilter", oars(Some(10)));
    until_bar(&mut menu, "Calculadora gone once its age is known", false);
    menu.open();
    menu.koema_comp.type_text("calc");
    until(&mut menu, "no app", |m| m.nodes().iter().any(|node| node.name == "Nenhum aplicativo encontrado").then_some(()));
    assert!(menu.menu().find("heading", "Na Loja").is_none());
    assert_eq!(asked("loja-idade-sem-instalar"), ["--idades", "--escrever-indice"]);
}

/// Two Flatpaks pinned, one free and one above any age here, which only Flathub's catalogue
/// tells apart. The Loja says their ages once the file `let-it-write` is there.
fn start_flatpaks(name: &str) -> Session {
    Session::start_with(name, (1280, 720), "Maria", "", "bar = []\n", move |runtime| {
        prepare(runtime, &[], false, false);
        install_flatpak(runtime, "org.example.Livre", "Desenho Livre");
        install_flatpak(runtime, "org.example.Jogo", "Jogo Sangrento");
        pin(runtime, &["org.example.Livre.desktop", "org.example.Jogo.desktop"]);
        write_ages(runtime);
        a_loja_that_waits(runtime);
    })
}

/// A Loja that says it was asked, and answers once it is let.
fn a_loja_that_waits(runtime: &std::path::Path) {
    let script = format!(
        "#!/bin/sh\necho \"$@\" >> \"{}\"\nn=0\nwhile [ ! -e \"{}\" ]; do n=$((n+1)); [ $n -lt 1200 ] || exit 1; sleep 0.05; done\n[ \"$1\" = --idades ] && exec cat \"{}\"\nexit 1\n",
        runtime.join("loja-asked").display(),
        runtime.join("let-it-write").display(),
        runtime.join("ages-to-say").display(),
    );
    executable_file::write_executable(runtime.join("bin/koema-loja"), script);
}

fn install_flatpak(runtime: &std::path::Path, id: &str, name: &str) {
    let file = format!("[Desktop Entry]\nType=Application\nName={name}\nExec=true\nX-Flatpak={id}\n");
    std::fs::write(runtime.join(format!("data/applications/{id}.desktop")), file).unwrap();
}

/// The ages of the catalogue as it is now, with what Flathub says of the two Flatpaks.
fn write_ages(runtime: &std::path::Path) {
    let aged = |id: &str, level: &str| Aged { id: id.into(), levels: vec![("violence-realistic".into(), level.into())] };
    let stamp = loja_index::stamp_of(&runtime.join("catalogo"), None);
    let flathub = vec![aged("org.example.Livre", "none"), aged("org.example.Jogo", "intense")];
    std::fs::write(runtime.join("ages-to-say"), Ages { stamp, system: Vec::new(), flathub }.text()).unwrap();
}

fn until_on_bar(menu: &mut Session, what: &str, wanted: [bool; 2]) {
    let Session { shell, koema_comp, seen, .. } = menu;
    koema_comp.run_until(shell, what, |_, _| {
        let bar = seen.screen().window(BAR);
        let has = |name: &str| bar.nodes().iter().any(|node| node.name == name);
        ([has("Desenho Livre"), has("Jogo Sangrento")] == wanted).then_some(())
    });
}

/// Limits the account to 10 years; the apps with no rating are shown.
fn limit_with_unrated_shown(menu: &Session) {
    let uid = rustix::process::getuid().as_raw();
    menu._accounts.enable_parental(uid);
    let filter = (false, vec![koema_shell::accounts::parental::SHOW_UNRATED.to_owned()]);
    menu._accounts.set_parental_elsewhere(uid, "AppFilter", filter.to_variant());
    menu._accounts.set_parental_elsewhere(uid, "OarsFilter", oars(Some(10)));
}

#[test]
fn an_account_with_an_age_that_may_install_has_the_ages_before_the_menu_opens() {
    let mut menu = start_rated("loja-idade-sem-menu", false, true);
    let uid = rustix::process::getuid().as_raw();
    menu._accounts.enable_parental(uid);
    until_bar(&mut menu, "Calculadora pinned", true);
    menu._accounts.set_parental_elsewhere(uid, "OarsFilter", oars(Some(10)));
    until_bar(&mut menu, "Calculadora gone with the Menu never opened", false);
    assert_eq!(asked("loja-idade-sem-menu")[0], "--idades");
}

#[test]
fn a_flatpak_waits_for_its_age_also_with_the_menu_opened_meanwhile() {
    let mut menu = start_flatpaks("loja-espera");
    until_on_bar(&mut menu, "both pinned, with no limit", [true, true]);
    limit_with_unrated_shown(&menu);
    until_on_bar(&mut menu, "none while the ages are not known", [false, false]);
    let Session { shell, koema_comp, .. } = &mut menu;
    koema_comp.run_until(shell, "asked by the session", |_, _| (!asked("loja-espera").is_empty()).then_some(()));
    // the Menu asks for its index, which says no age
    menu.open();
    pause(&mut menu, 700);
    std::fs::write(folder("loja-espera").join("let-it-write"), "").unwrap();
    until_on_bar(&mut menu, "the free one alone", [true, false]);
    pause(&mut menu, 700);
    until_on_bar(&mut menu, "still the free one alone", [true, false]);
    assert_eq!(asked("loja-espera"), ["--idades", "--escrever-indice"]);
}

#[test]
fn an_answer_cut_short_lets_nothing_through_and_is_asked_for_again() {
    let mut menu = start_flatpaks("loja-cortada");
    until_on_bar(&mut menu, "both pinned, with no limit", [true, true]);
    // the game is in the line that is missing
    let runtime = folder("loja-cortada");
    let whole = std::fs::read_to_string(runtime.join("ages-to-say")).unwrap();
    std::fs::write(runtime.join("ages-to-say"), &whole[..whole.find("f\torg.example.Jogo").unwrap()]).unwrap();
    std::fs::write(runtime.join("let-it-write"), "").unwrap();
    limit_with_unrated_shown(&menu);
    let Session { shell, koema_comp, .. } = &mut menu;
    koema_comp.run_until(shell, "asked again", |_, _| (asked("loja-cortada").len() > 1).then_some(()));
    until_on_bar(&mut menu, "none with no ages", [false, false]);
    std::fs::write(runtime.join("ages-to-say"), &whole).unwrap();
    until_on_bar(&mut menu, "the free one alone, once the answer is whole", [true, false]);
}

#[test]
fn with_no_catalogue_the_flatpaks_follow_the_switch_of_the_unrated() {
    let mut menu = start_flatpaks("loja-nada-a-indexar");
    std::fs::remove_dir_all(folder("loja-nada-a-indexar").join("catalogo")).unwrap();
    limit_with_unrated_shown(&menu);
    pause(&mut menu, 1500);
    until_on_bar(&mut menu, "both, as apps with no rating", [true, true]);
    assert!(asked("loja-nada-a-indexar").is_empty());
}

#[test]
fn an_app_installed_with_a_new_catalogue_waits_for_its_age_with_the_menu_never_opened() {
    let mut menu = Session::start_with("loja-instala", (1280, 720), "Maria", "", "bar = []\n", |runtime| {
        prepare(runtime, &[], true, false);
        a_loja_that_waits(runtime);
        std::fs::write(runtime.join("let-it-write"), "").unwrap();
        pin(runtime, &["org.example.Livre.desktop", "org.example.Jogo.desktop"]);
    });
    limit_with_unrated_shown(&menu);
    pause(&mut menu, 1000);
    let runtime = folder("loja-instala");
    assert_eq!(asked("loja-instala"), ["--idades"]);
    std::fs::remove_file(runtime.join("let-it-write")).unwrap();
    // Flathub's catalogue comes, and an app from it
    renew_the_catalogue(&runtime);
    install_flatpak(&runtime, "org.example.Jogo", "Jogo Sangrento");
    install_flatpak(&runtime, "org.example.Livre", "Desenho Livre");
    let Session { shell, koema_comp, seen, .. } = &mut menu;
    let shown = |seen: &Seen| seen.screen().window(BAR).nodes().iter().any(|node| node.name == "Jogo Sangrento");
    koema_comp.run_until(shell, "the Loja asked", |_, _| {
        assert!(!shown(seen), "shown before its age was known");
        (asked("loja-instala").len() > 1).then_some(())
    });
    // the ages known are of the catalogue before: the app waits for the new ones
    let until = Instant::now() + Duration::from_secs(3);
    while Instant::now() < until {
        koema_comp.idle(shell);
        assert!(!shown(seen), "shown while the new ages were being read");
    }
    std::fs::write(runtime.join("let-it-write"), "").unwrap();
    until_on_bar(&mut menu, "the free one alone", [true, false]);
}

/// The catalogue as if it had just come, and what the Loja says of it.
fn renew_the_catalogue(runtime: &std::path::Path) {
    let newer = std::time::SystemTime::now() + Duration::from_secs(60);
    std::fs::File::open(runtime.join("catalogo/xml/a.xml.gz")).unwrap().set_modified(newer).unwrap();
    write_ages(runtime);
}

#[test]
fn a_game_of_the_system_waits_for_the_ages_and_the_other_programs_do_not() {
    let mut menu = Session::start_with("loja-jogo-do-arch", (1280, 720), "Maria", "", "bar = []\n", |runtime| {
        prepare(runtime, &[], false, false);
        write_ages(runtime);
        a_loja_that_waits(runtime);
        let game = "[Desktop Entry]\nType=Application\nName=Jogo do Sistema\nExec=true\nCategories=Qt;Game;ActionGame;\n";
        std::fs::write(runtime.join("data/applications/jogo.desktop"), game).unwrap();
        pin(runtime, &["org.koemaos.Calculadora.desktop", "jogo.desktop"]);
    });
    let both = |menu: &Session| [on_bar(menu, "Calculadora"), on_bar(menu, "Jogo do Sistema")];
    until_bar(&mut menu, "Calculadora pinned", true);
    assert_eq!(both(&menu), [true, true]);
    limit_with_unrated_shown(&menu);
    let Session { shell, koema_comp, .. } = &mut menu;
    koema_comp.run_until(shell, "the Loja asked", |_, _| (!asked("loja-jogo-do-arch").is_empty()).then_some(()));
    pause(&mut menu, 700);
    assert_eq!(both(&menu), [true, false], "while the ages are read");
    // nothing is said of it: a program with no age stays, as ever
    std::fs::write(folder("loja-jogo-do-arch").join("let-it-write"), "").unwrap();
    pause(&mut menu, 1500);
    assert_eq!(both(&menu), [true, true], "with the ages");
}

#[test]
fn a_game_of_the_system_with_no_rating_follows_the_switch_and_the_other_programs_stay() {
    const SIZE: (i32, i32) = (1280, 720);
    let name = "loja-jogo-sem-idade";
    let mut menu = Session::start_with(name, SIZE, "Maria", "", "bar = []\n", |runtime| {
        prepare(runtime, &[], false, false);
        write_ages(runtime);
        let script = runtime.join("jogo.sh");
        executable_file::write_executable(&script, format!("#!/bin/sh\ntouch \"{}\"\n", runtime.join("opened-Jogo").display()));
        let game = format!("[Desktop Entry]\nType=Application\nName=Jogo do Sistema\nExec=\"{}\"\nCategories=Game;\n", script.display());
        std::fs::write(runtime.join("data/applications/jogo.desktop"), game).unwrap();
        pin(runtime, &["jogo.desktop", "org.koemaos.Calculadora.desktop"]);
    });
    let both = |menu: &Session| [on_bar(menu, "Jogo do Sistema"), on_bar(menu, "Calculadora")];
    until_bar(&mut menu, "Calculadora pinned", true);
    assert_eq!(both(&menu), [true, true], "with no limit");
    let uid = rustix::process::getuid().as_raw();
    menu._accounts.enable_parental(uid);
    menu._accounts.set_parental_elsewhere(uid, "OarsFilter", oars(Some(10)));
    let Session { shell, koema_comp, .. } = &mut menu;
    koema_comp.run_until(shell, "the Loja asked", |_, _| (!asked(name).is_empty()).then_some(()));
    // the whole answer is read, and says nothing of either
    pause(&mut menu, 2000);
    assert_eq!(both(&menu), [false, true], "the switch is off");
    // the first pinned place, right of the centre of the bar
    let icon = (f64::from(SIZE.0) / 2.0 + ICON, f64::from(SIZE.1 - 24));
    let Session { shell, koema_comp, .. } = &mut menu;
    let until = Instant::now() + Duration::from_secs(2);
    koema_comp.click_until(shell, icon, "some clicks", |_| Instant::now() > until);
    assert!(!folder(name).join("opened-Jogo").exists(), "the game was opened");
    let filter = (false, vec![koema_shell::accounts::parental::SHOW_UNRATED.to_owned()]);
    menu._accounts.set_parental_elsewhere(uid, "AppFilter", filter.to_variant());
    pause(&mut menu, 2000);
    assert_eq!(both(&menu), [true, true], "the switch is on");
}

#[test]
fn a_click_where_an_app_waits_for_its_age_opens_nothing() {
    const SIZE: (i32, i32) = (1280, 720);
    let mut menu = Session::start_with("loja-clique", SIZE, "Maria", "", "bar = []\n", |runtime| {
        prepare(runtime, &[], true, false);
        a_loja_that_waits(runtime);
        renew_the_catalogue(runtime);
        let script = runtime.join("jogo.sh");
        executable_file::write_executable(&script, format!("#!/bin/sh\ntouch \"{}\"\n", runtime.join("opened-Jogo").display()));
        let game = format!("[Desktop Entry]\nType=Application\nName=Jogo Sangrento\nExec=\"{}\"\nX-Flatpak=org.example.Jogo\n", script.display());
        std::fs::write(runtime.join("data/applications/org.example.Jogo.desktop"), game).unwrap();
        pin(runtime, &["org.example.Jogo.desktop"]);
    });
    let opened = folder("loja-clique").join("opened-Jogo");
    until_on_bar(&mut menu, "pinned, with no limit", [false, true]);
    // the pinned app, alone right of the centre of the bar
    let icon = (f64::from(SIZE.0) / 2.0 + ICON, f64::from(SIZE.1 - 24));
    let Session { shell, koema_comp, .. } = &mut menu;
    koema_comp.click_until(shell, icon, "opened, with no limit", |_| opened.exists());
    std::fs::remove_file(&opened).unwrap();
    limit_with_unrated_shown(&menu);
    let Session { shell, koema_comp, .. } = &mut menu;
    koema_comp.run_until(shell, "the Loja asked", |_, _| (!asked("loja-clique").is_empty()).then_some(()));
    let clicks = std::cell::Cell::new(0);
    let until = Instant::now() + Duration::from_secs(4);
    koema_comp.click_until(shell, icon, "some clicks", |_| {
        clicks.set(clicks.get() + 1);
        Instant::now() > until || opened.exists()
    });
    assert!(clicks.get() > 1);
    assert!(!opened.exists(), "an app whose age was not known yet was opened");
}

#[test]
fn the_menu_answers_while_the_loja_the_session_and_it_asked_hangs() {
    let mut menu = start_flatpaks("loja-trava");
    limit_with_unrated_shown(&menu);
    let Session { shell, koema_comp, .. } = &mut menu;
    koema_comp.run_until(shell, "asked by the session", |_, _| (!asked("loja-trava").is_empty()).then_some(()));
    menu.open();
    let Session { shell, koema_comp, .. } = &mut menu;
    koema_comp.run_until(shell, "asked by the Menu", |_, _| (asked("loja-trava").len() > 1).then_some(()));
    menu.koema_comp.type_text("zzzz");
    until(&mut menu, "the Menu answers", |m| m.nodes().iter().any(|node| node.name == "Nenhum aplicativo encontrado").then_some(()));
    // it hangs for a minute, and would let go of a Menu that waited for it
    assert_eq!(asked("loja-trava"), ["--idades", "--escrever-indice"], "both still hang");
}

#[test]
fn a_loja_that_hangs_is_ended_and_asked_again() {
    let mut menu = Session::start_with("loja-demora", (1280, 720), "Maria", "", "bar = []\n", |runtime| {
        prepare(runtime, &[], false, false);
        std::fs::write(runtime.join("loja-limite"), "2").unwrap();
        install_flatpak(runtime, "org.example.Livre", "Desenho Livre");
        install_flatpak(runtime, "org.example.Jogo", "Jogo Sangrento");
        pin(runtime, &["org.example.Livre.desktop", "org.example.Jogo.desktop"]);
        write_ages(runtime);
        a_loja_that_waits(runtime);
    });
    limit_with_unrated_shown(&menu);
    let start = Instant::now();
    let Session { shell, koema_comp, .. } = &mut menu;
    koema_comp.run_until(shell, "asked again", |_, _| (asked("loja-demora").len() > 1).then_some(()));
    // the one that hung would have ended by itself only after a minute
    assert!(start.elapsed() < Duration::from_secs(45), "{:?}", start.elapsed());
    until_on_bar(&mut menu, "none while there are no ages", [false, false]);
    std::fs::write(folder("loja-demora").join("let-it-write"), "").unwrap();
    until_on_bar(&mut menu, "the free one alone", [true, false]);
}

/// An index of the account's own making, right in its first line, with `ages` for what it says of the
/// Flatpaks: the game stays out of the bar, and a click where it would be opens nothing.
fn the_game_stays_hidden_with_a_forged_index(name: &str, ages: &str) {
    const SIZE: (i32, i32) = (1280, 720);
    let mut menu = Session::start_with(name, SIZE, "Maria", "", "bar = []\n", |runtime| {
        prepare(runtime, &[], false, false);
        a_loja_that_waits(runtime);
        std::fs::write(runtime.join("let-it-write"), "").unwrap();
        write_ages(runtime);
        let stamp = loja_index::stamp_of(&runtime.join("catalogo"), None);
        std::fs::write(runtime.join("loja-indice.tsv"), format!("koema-loja-indice\t1\t\t{stamp}\n{ages}")).unwrap();
        let script = runtime.join("jogo.sh");
        executable_file::write_executable(&script, format!("#!/bin/sh\ntouch \"{}\"\n", runtime.join("opened-Jogo").display()));
        let game = format!("[Desktop Entry]\nType=Application\nName=Jogo Sangrento\nExec=\"{}\"\nX-Flatpak=org.example.Jogo\n", script.display());
        std::fs::write(runtime.join("data/applications/org.example.Jogo.desktop"), game).unwrap();
        install_flatpak(runtime, "org.example.Livre", "Desenho Livre");
        pin(runtime, &["org.example.Jogo.desktop", "org.example.Livre.desktop"]);
    });
    until_on_bar(&mut menu, "both pinned, with no limit", [true, true]);
    limit_with_unrated_shown(&menu);
    until_on_bar(&mut menu, "the free one alone", [true, false]);
    let icon = (f64::from(SIZE.0) / 2.0 + ICON, f64::from(SIZE.1 - 24));
    let Session { shell, koema_comp, .. } = &mut menu;
    let until = Instant::now() + Duration::from_secs(2);
    koema_comp.click_until(shell, icon, "some clicks", |_| Instant::now() > until);
    assert!(!folder(name).join("opened-Jogo").exists(), "the game was opened");
}

#[test]
fn an_index_that_says_a_game_is_for_every_age_does_not_let_it_through() {
    the_game_stays_hidden_with_a_forged_index("loja-forjado", "org.example.Jogo\t+violence-realistic=none\norg.example.Livre\t+violence-realistic=none\n");
}

#[test]
fn an_index_that_says_nothing_of_a_game_does_not_let_it_through() {
    the_game_stays_hidden_with_a_forged_index("loja-forjado-vazio", "");
}

#[test]
fn with_no_answer_a_program_the_old_index_has_above_the_age_is_hidden() {
    let mut menu = Session::start_with("loja-sem-resposta", (1280, 720), "Maria", "", "bar = []\n", |runtime| {
        // the index is there from another day, and the Loja says half an answer
        prepare(runtime, &adult_calculator(), true, false);
        let whole = std::fs::read_to_string(runtime.join("ages-to-say")).unwrap();
        std::fs::write(runtime.join("ages-to-say"), &whole[..whole.len() / 2]).unwrap();
        pin(runtime, &["org.koemaos.Calculadora.desktop"]);
    });
    until_bar(&mut menu, "Calculadora pinned", true);
    limit_with_unrated_shown(&menu);
    until_bar(&mut menu, "Calculadora gone", false);
    let Session { shell, koema_comp, .. } = &mut menu;
    koema_comp.run_until(shell, "asked again", |_, _| (asked("loja-sem-resposta").len() > 1).then_some(()));
    pause(&mut menu, 700);
    assert!(!on_bar(&menu, "Calculadora"), "shown after an answer that was not whole");
}

#[test]
fn while_the_ages_are_not_known_an_index_lets_no_game_through() {
    let mut menu = Session::start_with("loja-indice-permite", (1280, 720), "Maria", "", "bar = []\n", |runtime| {
        // the account's own index says the game is for every age
        let mut game = record("jogo", "Jogo do Sistema", "Um jogo");
        game.rating = Some(vec![("violence-realistic".into(), "none".into())]);
        prepare(runtime, &[game], true, false);
        write_ages(runtime);
        a_loja_that_waits(runtime);
        let game = "[Desktop Entry]\nType=Application\nName=Jogo do Sistema\nExec=true\nCategories=Game;\n";
        std::fs::write(runtime.join("data/applications/jogo.desktop"), game).unwrap();
        pin(runtime, &["org.koemaos.Calculadora.desktop", "jogo.desktop"]);
    });
    until_bar(&mut menu, "Calculadora pinned", true);
    assert!(on_bar(&menu, "Jogo do Sistema"));
    limit_with_unrated_shown(&menu);
    let Session { shell, koema_comp, .. } = &mut menu;
    koema_comp.run_until(shell, "the Loja asked", |_, _| (!asked("loja-indice-permite").is_empty()).then_some(()));
    pause(&mut menu, 1500);
    assert!(!on_bar(&menu, "Jogo do Sistema") && on_bar(&menu, "Calculadora"));
}

/// Cuts the last line of what the Loja says of the ages.
fn cut_the_answer(runtime: &std::path::Path) {
    let whole = std::fs::read_to_string(runtime.join("ages-to-say")).unwrap();
    std::fs::write(runtime.join("ages-to-say"), &whole[..whole.rfind("fim").unwrap()]).unwrap();
}

#[test]
fn with_no_whole_answer_flatpaks_and_games_are_hidden_and_other_programs_of_the_system_are_not() {
    let names = ["Desenho Livre", "Jogo do Sistema", "Calculadora"];
    let mut menu = Session::start_with("loja-linhas", (1280, 720), "Maria", "", "bar = []\n", |runtime| {
        prepare(runtime, &[], false, false);
        write_ages(runtime);
        cut_the_answer(runtime);
        install_flatpak(runtime, "org.example.Livre", names[0]);
        let game = format!("[Desktop Entry]\nType=Application\nName={}\nExec=true\nCategories=Game;\n", names[1]);
        std::fs::write(runtime.join("data/applications/jogo.desktop"), game).unwrap();
        pin(runtime, &["org.example.Livre.desktop", "jogo.desktop", "org.koemaos.Calculadora.desktop"]);
    });
    let shown = |menu: &Session| names.map(|name| on_bar(menu, name));
    until_bar(&mut menu, "Calculadora pinned", true);
    assert_eq!(shown(&menu), [true; 3], "with no limit");
    limit_with_unrated_shown(&menu);
    let Session { shell, koema_comp, .. } = &mut menu;
    koema_comp.run_until(shell, "asked again", |_, _| (asked("loja-linhas").len() > 1).then_some(()));
    pause(&mut menu, 1000);
    assert_eq!(shown(&menu), [false, false, true]);
}

#[test]
fn ages_known_in_the_session_stay_when_a_later_answer_is_not_whole() {
    let mut menu = start_flatpaks("loja-depois");
    let runtime = folder("loja-depois");
    std::fs::write(runtime.join("let-it-write"), "").unwrap();
    limit_with_unrated_shown(&menu);
    until_on_bar(&mut menu, "the free one alone", [true, false]);
    let before = asked("loja-depois").iter().filter(|option| *option == "--idades").count();
    renew_the_catalogue(&runtime);
    cut_the_answer(&runtime);
    // an app's file changes: the session looks at the catalogue again
    install_flatpak(&runtime, "org.example.Novo", "Aplicativo Novo");
    let again = || asked("loja-depois").iter().filter(|option| *option == "--idades").count() > before + 1;
    let Session { shell, koema_comp, .. } = &mut menu;
    koema_comp.run_until(shell, "asked twice more", |_, _| again().then_some(()));
    pause(&mut menu, 700);
    until_on_bar(&mut menu, "still the free one alone", [true, false]);
}

/// Whether a click opens the only pinned program, one of the system of these categories, once an age is set and the
/// Loja's answer comes cut. With no limit the same click opens it.
fn opens_with_a_cut_answer(name: &str, categories: &str) -> bool {
    const SIZE: (i32, i32) = (1280, 720);
    let mut menu = Session::start_with(name, SIZE, "Maria", "", "bar = []\n", |runtime| {
        prepare(runtime, &[], false, false);
        write_ages(runtime);
        cut_the_answer(runtime);
        let script = runtime.join("programa.sh");
        executable_file::write_executable(&script, format!("#!/bin/sh\ntouch \"{}\"\n", runtime.join("opened").display()));
        let app = format!("[Desktop Entry]\nType=Application\nName=Programa\nExec=\"{}\"\nCategories={categories}\n", script.display());
        std::fs::write(runtime.join("data/applications/programa.desktop"), app).unwrap();
        pin(runtime, &["programa.desktop"]);
    });
    let opened = folder(name).join("opened");
    let icon = (f64::from(SIZE.0) / 2.0 + ICON, f64::from(SIZE.1 - 24));
    let Session { shell, koema_comp, .. } = &mut menu;
    koema_comp.click_until(shell, icon, "opened, with no limit", |_| opened.exists());
    std::fs::remove_file(&opened).unwrap();
    limit_with_unrated_shown(&menu);
    let Session { shell, koema_comp, .. } = &mut menu;
    koema_comp.run_until(shell, "asked again", |_, _| (asked(name).len() > 1).then_some(()));
    let until = Instant::now() + Duration::from_secs(4);
    koema_comp.click_until(shell, icon, "some clicks", |_| Instant::now() > until || opened.exists());
    opened.exists()
}

#[test]
fn with_no_whole_answer_a_click_opens_no_game_and_opens_another_program_of_the_system() {
    assert!(!opens_with_a_cut_answer("loja-abre-jogo", "Game;"), "a game");
    assert!(opens_with_a_cut_answer("loja-abre-outro", "Utility;"), "a program that is no game");
}

#[test]
fn what_the_session_knows_stays_when_a_later_answer_is_of_a_catalogue_that_is_partly_broken() {
    let mut menu = start_rated("loja-parte", false, false);
    let runtime = folder("loja-parte");
    until_bar(&mut menu, "Calculadora pinned", true);
    limit_with_unrated_shown(&menu);
    until_bar(&mut menu, "Calculadora gone", false);
    let ages = || asked("loja-parte").iter().filter(|option| *option == "--idades").count();
    let before = ages();
    // the file with the Calculadora broke: its age is in no answer now
    renew_the_catalogue(&runtime);
    std::fs::write(runtime.join("ages-to-say"), Ages { stamp: 0, system: Vec::new(), flathub: Vec::new() }.text()).unwrap();
    install_flatpak(&runtime, "org.example.Novo", "Aplicativo Novo");
    let Session { shell, koema_comp, .. } = &mut menu;
    koema_comp.run_until(shell, "asked twice more", |_, _| (ages() > before + 1).then_some(()));
    pause(&mut menu, 700);
    assert!(!on_bar(&menu, "Calculadora"), "its age was forgotten");
}

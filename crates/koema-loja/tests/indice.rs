//! `koema-loja --escrever-indice`: the made-up catalogue becomes the small index the Menu Iniciar
//! searches. The program is started with an empty environment and nothing but the test's own
//! folders: no window, no bus, no session. And `koema-loja --idades`, what the Controle parental asks.

#[allow(dead_code)]
mod fixture;

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use koema_shell::{loja_ages::Ages, loja_index};

fn folder(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("loja-indice-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(catalogue: &std::path::Path, cache: &std::path::Path, extra: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_koema-loja"))
        .args(extra)
        .env_clear()
        .env("KOEMA_LOJA_CATALOGO", catalogue)
        .env("XDG_CACHE_HOME", cache)
        .env("HOME", cache)
        .env("LC_ALL", "pt_BR.UTF-8")
        .output()
        .expect("the program starts")
}

#[test]
fn the_index_has_what_the_menu_searches_and_is_current_for_this_catalogue_and_language() {
    let dir = folder("catalogo");
    let cache = folder("cache");
    fixture::write(&dir, &fixture::Options::default());
    let done = run(&dir, &cache, &["--escrever-indice"]);
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    let file = cache.join("koema/loja/indice.tsv");
    let (header, records) = loja_index::read(&file).expect("an index");
    assert_eq!(records.len(), 60);
    assert_eq!(header.stamp, loja_index::stamp_of(&dir, None));
    // current for this catalogue; the language the program had is what it says
    assert_eq!(header.languages, "pt_BR,pt");
    assert!(loja_index::read_header(&file).is_some());
    let cantiga = records.iter().find(|r| r.id == "cantiga.desktop").expect("Cantiga");
    assert_eq!((cantiga.name.as_str(), cantiga.package.as_str()), ("Cantiga", "cantiga"));
    assert_eq!(cantiga.entry, "cantiga");
    assert!(!cantiga.words.is_empty() && cantiga.words.contains("cantiga") && !cantiga.flatpak);
    assert!(loja_index::valid_icon(&cantiga.icon) && dir.join(&cantiga.icon).is_file(), "{}", cantiga.icon);
    assert_eq!(cantiga.rating, Some(vec![("violence-cartoon".to_owned(), "mild".to_owned())]));
    // no half-written file is left beside it
    let left: Vec<_> = std::fs::read_dir(file.parent().unwrap()).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(left.len(), 1, "{left:?}");
}

#[test]
fn without_a_catalogue_it_says_so_and_writes_nothing() {
    let cache = folder("sem-catalogo");
    let done = run(&folder("vazio"), &cache, &["--escrever-indice"]);
    assert!(!done.status.success());
    assert!(!cache.join("koema/loja/indice.tsv").exists());
}

/// An app of Flathub's catalogue with the ratings `levels` (none: no rating at all).
fn flat(id: &str, name: &str, levels: &[(&str, &str)]) -> String {
    let rating = if levels.is_empty() {
        String::new()
    } else {
        let attributes: String = levels.iter().map(|(k, v)| format!("<content_attribute id=\"{k}\">{v}</content_attribute>")).collect();
        format!("<content_rating type=\"oars-1.1\">{attributes}</content_rating>")
    };
    format!(
        "<component type=\"desktop-application\"><id>{id}</id><name>{name}</name><summary>Summary of {name}</summary>{rating}\
         <bundle type=\"flatpak\" runtime=\"org.x.Platform/x86_64/1\">app/{id}/x86_64/stable</bundle></component>"
    )
}

/// The ages the Loja says of the catalogues in `dir` and `flathub`, for an account whose home is `home`.
fn ages(dir: &Path, flathub: &Path, home: &Path) -> Option<Ages> {
    let done = Command::new(env!("CARGO_BIN_EXE_koema-loja"))
        .arg("--idades")
        .env_clear()
        .env("KOEMA_LOJA_CATALOGO", dir)
        .env("KOEMA_LOJA_CATALOGO_FLATPAK", flathub)
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env("HOME", home)
        .env("LC_ALL", "pt_BR.UTF-8")
        .output()
        .expect("the program starts");
    done.status.success().then(|| Ages::parse(std::str::from_utf8(&done.stdout).unwrap()).expect("a whole answer"))
}

fn flathub_xml(apps: &[String]) -> String {
    format!("<?xml version=\"1.0\"?>\n<components version=\"0.8\" origin=\"flatpak\">\n{}\n</components>", apps.concat())
}

#[test]
fn the_ages_are_what_the_two_catalogues_say_of_the_rated_apps_and_no_file_is_made() {
    let (dir, home, flathub) = (folder("idades"), folder("idades-casa"), folder("idades-flathub"));
    fixture::write(&dir, &fixture::Options::default());
    let xml = flathub_xml(&[
        flat("com.play0ad.zeroad", "ZeroAD", &[("violence-realistic", "moderate"), ("sex-nudity", "none")]),
        flat("org.example.Sem", "Sem Nota", &[]),
        flat("org.example.Outro", "Outro", &[("language-profanity", "mild")]),
    ]);
    fixture::write_gz(&flathub.join("appstream.xml.gz"), &xml);
    let said = ages(&dir, &flathub, &home).unwrap();
    let cantiga = said.system.iter().find(|a| a.id == "cantiga").expect("Cantiga, by its menu entry");
    assert_eq!(cantiga.levels, [("violence-cartoon".to_owned(), "mild".to_owned())]);
    let mut ids: Vec<_> = said.flathub.iter().map(|a| a.id.as_str()).collect();
    ids.sort();
    assert_eq!(ids, ["com.play0ad.zeroad", "org.example.Outro"]);
    let zero = said.flathub.iter().find(|a| a.id == "com.play0ad.zeroad").unwrap();
    assert_eq!(zero.levels, [("violence-realistic".to_owned(), "moderate".to_owned()), ("sex-nudity".to_owned(), "none".to_owned())]);
    // both catalogues are in what makes them old: Flathub's file of another second is another stamp
    assert_eq!(said.stamp, loja_index::stamp_of(&dir, Some(&flathub)));
    assert_ne!(said.stamp, loja_index::stamp_of(&dir, None));
    let when = std::time::SystemTime::now() + std::time::Duration::from_secs(120);
    std::fs::File::options().write(true).open(flathub.join("appstream.xml.gz")).unwrap().set_modified(when).unwrap();
    assert_ne!(said.stamp, loja_index::stamp_of(&dir, Some(&flathub)));
    assert!(!home.join(".cache").exists(), "it left something in the account's folder");
}

#[test]
fn what_the_account_can_write_says_no_age() {
    let (dir, home, flathub) = (folder("idades-forja"), folder("idades-forja-casa"), folder("idades-forja-flathub"));
    fixture::write(&dir, &fixture::Options::default());
    fixture::write_gz(&flathub.join("appstream.xml.gz"), &flathub_xml(&[flat("org.example.Jogo", "Jogo", &[("violence-realistic", "intense")])]));
    let said = ages(&dir, &flathub, &home).unwrap();
    // an index, a catalogue and a remote of the account's own, that say the game is for every age
    let forged = flathub_xml(&[flat("org.example.Jogo", "Jogo", &[("violence-realistic", "none")])]);
    let stamp = said.stamp;
    std::fs::create_dir_all(home.join(".cache/koema/loja")).unwrap();
    std::fs::write(home.join(".cache/koema/loja/indice.tsv"), format!("koema-loja-indice\t1\tpt_BR,pt\t{stamp}\norg.example.Jogo\t+violence-realistic=none\n")).unwrap();
    let arch = std::env::consts::ARCH;
    for place in [".local/share/swcatalog/xml/a.xml.gz".to_owned(), ".cache/swcatalog/xml/a.xml.gz".to_owned()]
        .into_iter()
        .chain(["flathub", "meu"].map(|remote| format!(".local/share/flatpak/appstream/{remote}/{arch}/active/appstream.xml.gz")))
    {
        let file = home.join(place);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        fixture::write_gz(&file, &forged);
    }
    assert_eq!(ages(&dir, &flathub, &home), Some(said));
}

#[test]
fn a_broken_catalogue_of_flathub_makes_the_ages_of_no_catalogue_and_with_none_of_the_system_there_is_no_answer() {
    let (dir, home, flathub) = (folder("idades-quebrado"), folder("idades-quebrado-casa"), folder("idades-quebrado-flathub"));
    fixture::write(&dir, &fixture::Options::default());
    std::fs::write(flathub.join("appstream.xml.gz"), b"nada disto e gzip").unwrap();
    let said = ages(&dir, &flathub, &home).unwrap();
    assert!(said.stamp == 0 && said.flathub.is_empty() && !said.system.is_empty());
    // not on this machine: the ages are whole without it
    let said = ages(&dir, &folder("idades-sem-flathub"), &home).unwrap();
    assert_eq!(said.stamp, loja_index::stamp_of(&dir, None));
    assert_eq!(ages(&folder("idades-vazio"), &flathub, &home), None);
}

#[test]
fn a_file_of_the_systems_catalogue_that_is_broken_or_cut_makes_the_ages_of_no_catalogue() {
    let (dir, home, flathub) = (folder("idades-parte"), folder("idades-parte-casa"), folder("idades-parte-flathub"));
    fixture::write(&dir, &fixture::Options::default());
    assert_ne!(ages(&dir, &flathub, &home).unwrap().stamp, 0);
    let other = dir.join("xml/zz-outro.xml.gz");
    let game = |n: usize| {
        let rating = "<content_rating type=\"oars-1.1\"><content_attribute id=\"violence-realistic\">intense</content_attribute></content_rating>";
        format!("<component type=\"desktop-application\"><id>org.example.J{n}.desktop</id><name>J{n}</name><pkgname>j{n}</pkgname>{rating}</component>")
    };
    let xml = format!("<components origin=\"archlinux-outro\">{}</components>", (0..4000).map(game).collect::<String>());
    fixture::write_gz(&other, &xml);
    let whole = std::fs::read(&other).unwrap();
    let said = ages(&dir, &flathub, &home).unwrap();
    assert!(said.stamp != 0 && said.system.iter().any(|a| a.id == "org.example.J3999"), "the file is good while it is whole");
    // not a gzip; one cut in the middle, in its last bytes, and before its first; none of it
    for broken in [&b"nada disto e gzip"[..], &whole[..whole.len() / 2], &whole[..whole.len() - 4], &whole[..5], &[]] {
        std::fs::write(&other, broken).unwrap();
        let said = ages(&dir, &flathub, &home).unwrap();
        assert_eq!(said.stamp, 0, "{} bytes of {}", broken.len(), whole.len());
        assert!(said.system.iter().any(|a| a.id == "cantiga"), "what the good file says is said");
    }
}

/// The two places the ages come from in what is installed: the tests above put others there.
#[test]
fn with_nothing_said_the_catalogues_are_the_systems_own() {
    assert_eq!(loja_index::catalogue_dir(), Path::new("/usr/share/swcatalog"));
    let flathub = format!("/var/lib/flatpak/appstream/flathub/{}/active", std::env::consts::ARCH);
    assert_eq!(loja_index::flatpak_catalogue_dir().as_deref(), Some(Path::new(&flathub)));
}

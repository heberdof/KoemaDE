//! The Atualizações page during a Suspensão das atualizações: said in the place of the system's
//! update, found out by the click that updates, and the reason of a transaction a hook stopped. The
//! state is a file of the test's (`KOEMA_SUSPENSAO_ESTADO`) and `pkexec` a stand-in.
use super::*;
use crate::{
    private_pkexec::{Fetch, Pkexec},
    suspension_state::{self, LONG, REASON, expired, released, suspended},
};

const TITLE: &str = "Atualizações do sistema suspensas por enquanto";
const FAILED: &str = "Não foi possível terminar. Tente de novo.";

/// What the page and the window say under the title, with `reason` as the Motivo.
fn body(reason: &str) -> String {
    format!(
        "Para proteger o seu computador, o KoemaOS suspendeu as atualizações do sistema.\n\n\
         Motivo: {reason}\n\n\
         Já estamos resolvendo. Assim que estiver resolvido, as atualizações serão liberadas e você receberá um aviso. \
         Enquanto isso, pode continuar usando o computador normalmente."
    )
}

fn state_of(runtime_dir: &Path) -> PathBuf {
    runtime_dir.join("suspensao/estado")
}

/// The folder of the state, as the package makes it, with `text` in the state.
pub fn put(runtime_dir: &Path, text: &str) {
    suspension_state::write(&state_of(runtime_dir), text);
}

fn button(page: &seen::Screen, name: &str) -> bool {
    page.find("button", name).is_some_and(|button| button.sensitive)
}

/// In force: the approved sentences where the system is updated, the Motivo as the plain text it is,
/// and no button; the list and the search stay. Over, or in doubt: the page as it always was.
#[test]
fn a_suspension_is_said_in_the_place_of_the_system_update_while_it_holds() {
    let reason = "Uma <b>atualização</b> &amp; o kernel";
    let (mut koema_comp, mut painel, config, seen, _fake) =
        open_updates_with("suspensao-pagina", Some(two_updates()), |runtime_dir| put(runtime_dir, &suspended([reason; 3])));
    let runtime_dir = runtime_of(&config);
    koema_comp.atualizacoes(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the suspension", |page| {
        page.says("2 atualizações · 120 MB") && page.says(TITLE) && page.says(&body(reason))
    });
    assert!(page.find("button", "Atualizar tudo").is_none(), "{}", page.dump());
    assert!(page.says("koema-a") && button(&page, "Procurar agora"), "{}", page.dump());

    for (what, text) in [
        ("expired", expired()),
        ("released", released()),
        ("another format", suspended([REASON; 3]).replace("formato=1", "formato=2")),
        ("not a state", "<html>".to_owned()),
    ] {
        put(&runtime_dir, &text);
        let page = koema_comp.until(&mut painel, &seen, what, |page| button(page, "Atualizar tudo"));
        assert!(!page.says(TITLE), "{what}: {}", page.dump());
        put(&runtime_dir, &suspended([REASON; 3]));
        koema_comp.until(&mut painel, &seen, "suspended again", |page| {
            page.says(&body(REASON)) && page.find("button", "Atualizar tudo").is_none()
        });
    }
    std::fs::remove_file(state_of(&runtime_dir)).unwrap();
    koema_comp.until(&mut painel, &seen, "no file", |page| button(page, "Atualizar tudo") && !page.says(TITLE));
    assert_eq!(painel.ended, None);
}

/// The state is read after the fetch ended, not when it was asked: the click that updates finds the
/// suspension out, says it in a window, and PackageKit is asked nothing.
#[test]
fn the_click_that_finds_a_suspension_out_opens_a_window_and_updates_nothing() {
    let mut pkexec = None;
    let (mut koema_comp, mut painel, config, seen, fake) =
        open_updates_with("suspensao-clique", Some(two_updates()), |runtime_dir| put(runtime_dir, &released()));
    let runtime_dir = runtime_of(&config);
    let state = runtime_dir.clone();
    let late = Fetch::Ends(Box::new(move || {
        thread::sleep(Duration::from_millis(700));
        put(&state, &suspended([REASON; 3]));
    }));
    pkexec.replace(Pkexec::start(&runtime_dir.join("bin"), late));
    koema_comp.atualizacoes(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the list", |page| button(page, "Atualizar tudo"));
    seen.click(page.find("button", "Atualizar tudo").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the window", |page| page.find("alert dialog", TITLE).is_some());
    let window = page.named("alert dialog", TITLE);
    assert!(window.says(TITLE) && window.says(&body(REASON)), "{}", page.dump());
    assert!(window.find("button", "Fechar").is_some_and(|close| close.focused), "{}", page.dump());
    // a screen reader says the whole of it when it opens
    assert_eq!(seen.description(page.find("alert dialog", TITLE).unwrap()), body(REASON));
    assert_eq!(pkexec.unwrap().asked(), [["--disable-internal-agent", "/usr/lib/koema-suspensao/pedir"]]);

    koema_comp.type_key(&mut painel, ESC);
    let page = koema_comp.until(&mut painel, &seen, "the page alone", |page| page.find("alert dialog", TITLE).is_none());
    assert!(page.says(TITLE) && page.find("button", "Atualizar tudo").is_none(), "{}", page.dump());
    assert!(page.find("progress bar", "Andamento").is_none(), "{}", page.dump());
    assert!(fake.packagekit.as_ref().unwrap().asked_of("UpdatePackages").is_empty());
    assert_eq!(painel.ended, None);
}

/// How the helper ended decides nothing: only the state that is stored then does.
#[test]
fn a_helper_that_fails_or_hangs_leaves_the_decision_to_the_stored_state() {
    for (name, held) in [("falha", true), ("trava", false)] {
        let (mut koema_comp, mut painel, config, seen, fake) =
            open_updates_with(&format!("suspensao-ajudante-{name}"), Some(two_updates()), |runtime_dir| put(runtime_dir, &released()));
        let runtime_dir = runtime_of(&config);
        let state = runtime_dir.clone();
        let fetch = if held { Fetch::Fails(Box::new(move || put(&state, &suspended([REASON; 3])))) } else { Fetch::Hangs };
        let pkexec = Pkexec::start(&runtime_dir.join("bin"), fetch);
        koema_comp.atualizacoes(&mut painel, &seen);
        let page = koema_comp.until(&mut painel, &seen, "the list", |page| button(page, "Atualizar tudo"));
        seen.click(page.find("button", "Atualizar tudo").unwrap());
        let pk = fake.packagekit.as_ref().unwrap();
        if held {
            koema_comp.until(&mut painel, &seen, "the window", |page| page.find("alert dialog", TITLE).is_some());
            assert!(!pk.updating());
        } else {
            koema_comp.until(&mut painel, &seen, "the update", |_| pk.updating());
        }
        assert_eq!(pkexec.asked().len(), 1, "{name}");
    }
}

/// PackageKit does not say that a hook stopped the transaction: the state does, and only then is the
/// notice in the place of "it could not be done".
#[test]
fn a_transaction_a_hook_stopped_is_told_by_the_state() {
    let (mut koema_comp, mut painel, config, seen, fake) =
        open_updates_with("suspensao-gancho", Some(two_updates()), |runtime_dir| put(runtime_dir, &released()));
    let runtime_dir = runtime_of(&config);
    let pk = fake.packagekit.as_ref().unwrap();
    koema_comp.atualizacoes(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the list", |page| button(page, "Atualizar tudo"));
    seen.click(page.find("button", "Atualizar tudo").unwrap());
    koema_comp.until(&mut painel, &seen, "PackageKit asked", |_| pk.updating());
    pk.fail(0, "failed to run transaction hooks");
    let page = koema_comp.until(&mut painel, &seen, "no suspension: as always", |page| {
        page.says(FAILED) && button(page, "Atualizar tudo")
    });
    assert!(!page.says(TITLE), "{}", page.dump());

    seen.click(page.find("button", "Atualizar tudo").unwrap());
    koema_comp.until(&mut painel, &seen, "PackageKit asked again", |_| pk.updating());
    put(&runtime_dir, &suspended([REASON; 3]));
    pk.fail(0, "failed to run transaction hooks");
    let page = koema_comp.until(&mut painel, &seen, "the reason", |page| {
        page.says(TITLE) && page.says(&body(REASON)) && page.find("progress bar", "Andamento").is_none()
    });
    assert!(!page.says(FAILED), "{}", page.dump());
    assert_eq!(painel.ended, None);
}

/// Flatpak and the AppImages on, with an update each.
fn fontes(runtime_dir: &Path) -> AppImages {
    store_toml(runtime_dir, &format!("{FLATPAK_ON}{}", APPIMAGE_ON.replace("[sources]\n", "")));
    let flatpak = Flatpak::new(runtime_dir);
    flatpak_world(&flatpak);
    flatpak.plan("plan-all.json", vec![operation(CALM, "app", "update", "a1", 10_000_000, "", "")]);
    let apps = AppImages::new(runtime_dir);
    apps.keep(runtime_dir, "Tool", Some("dono/tool"), "v1.0", T1);
    apps.release("dono/tool", "Tool", "v2.0", T2, 1_000);
    apps
}

/// "Atualizar tudo" goes on for Flatpak and the AppImages, and says that it is them.
#[test]
fn atualizar_tudo_leaves_a_suspended_system_out() {
    let mut world = None;
    let (mut koema_comp, mut painel, config, seen, fake) = open_updates_with("suspensao-tudo", Some(two_updates()), |runtime_dir| {
        put(runtime_dir, &suspended([REASON; 3]));
        world = Some(fontes(runtime_dir));
    });
    koema_comp.atualizacoes(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "everything is looked at", |page| {
        page.says("2 atualizações · 120 MB") && page.says("1 atualização · 10 MB") && page.says("1 atualização · 1,0 kB")
    });
    assert!(page.says(TITLE) && page.find("button", "Atualizar o sistema").is_none(), "{}", page.dump());
    assert!(page.says("Atualiza o Flatpak e os AppImages, um depois do outro, e diz no fim o que deu certo e o que não. Nada se atualiza sem o seu clique."), "{}", page.dump());
    seen.click(page.find("button", "Atualizar tudo").unwrap());
    koema_comp.until(&mut painel, &seen, "both done", |page| page.says("Flatpak: atualizado\nAppImages: atualizado"));
    assert_eq!(flatpak_of(&runtime_of(&config)).ran(), ["todos"]);
    assert!(fake.packagekit.as_ref().unwrap().asked_of("UpdatePackages").is_empty());
    assert_eq!(painel.ended, None);
}

/// Found out in the middle of "Atualizar tudo", the suspension stops the system alone.
#[test]
fn a_suspension_found_out_by_atualizar_tudo_does_not_stop_the_others() {
    let mut world = None;
    let (mut koema_comp, mut painel, config, seen, fake) = open_updates_with("suspensao-tudo-clique", Some(two_updates()), |runtime_dir| {
        put(runtime_dir, &released());
        world = Some(fontes(runtime_dir));
    });
    let runtime_dir = runtime_of(&config);
    let state = runtime_dir.clone();
    let fetch = Fetch::Ends(Box::new(move || put(&state, &suspended([REASON; 3]))));
    let _pkexec = Pkexec::start(&runtime_dir.join("bin"), fetch);
    koema_comp.atualizacoes(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "everything is looked at", |page| {
        page.says("2 atualizações · 120 MB") && page.says("1 atualização · 10 MB") && page.says("1 atualização · 1,0 kB")
    });
    seen.click(page.find("button", "Atualizar tudo").unwrap());
    koema_comp.until(&mut painel, &seen, "the others done", |page| {
        page.find("alert dialog", TITLE).is_some()
            && page.says(&format!("Sistema: não foi atualizado ({TITLE})\nFlatpak: atualizado\nAppImages: atualizado"))
    });
    assert!(fake.packagekit.as_ref().unwrap().asked_of("UpdatePackages").is_empty());
    assert_eq!(painel.ended, None);
}

/// A list that could not be read is not an update the hook stopped: nobody says "up to date" for it.
#[test]
fn a_list_that_cannot_be_read_is_said_during_a_suspension_too() {
    let (mut koema_comp, mut painel, config, seen, fake) = open_updates_with("suspensao-lista", Some(vec![]), |_: &Path| {});
    put(&runtime_of(&config), &suspended([REASON; 3]));
    koema_comp.atualizacoes(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "up to date", |page| page.says("O sistema está atualizado") && page.says(TITLE));
    let pk = fake.packagekit.as_ref().unwrap();
    pk.script.lock().unwrap().hold_list = true;
    pk.change_updates(Vec::new());
    koema_comp.until(&mut painel, &seen, "the list is read", |_| pk.listing());
    pk.fail_list(0);
    let page = koema_comp.until(&mut painel, &seen, "not known", |page| page.says("Não foi possível saber se há atualizações"));
    assert!(!page.says("O sistema está atualizado"), "{}", page.dump());
}

/// A fetch that ends when the sender says so, one end for each word sent; after ten seconds by
/// itself, as long as the stand-in waits for it.
fn held_fetch() -> (std::sync::mpsc::Sender<()>, Fetch) {
    let (answer, told) = std::sync::mpsc::channel();
    let fetch = Fetch::Ends(Box::new(move || {
        let _ = told.recv_timeout(Duration::from_secs(10));
    }));
    (answer, fetch)
}

/// The list is being read again when the wait for the state ends: nothing starts, and the page says so.
#[test]
fn a_click_that_could_not_start_the_update_says_so() {
    // the fetch ends when the test says so, not by a clock: the list must be held before that
    let (answer, fetch) = held_fetch();
    let (mut koema_comp, mut painel, config, seen, fake) =
        open_updates_with("suspensao-ocupado", Some(two_updates()), |runtime_dir| put(runtime_dir, &released()));
    let pkexec = Pkexec::start(
        &runtime_of(&config).join("bin"),
        fetch,
    );
    let pk = fake.packagekit.as_ref().unwrap();
    koema_comp.atualizacoes(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the list", |page| button(page, "Atualizar tudo"));
    seen.click(page.find("button", "Atualizar tudo").unwrap());
    let log = runtime_of(&config).join("painel.log");
    // no reading of the page in these two waits: one takes seconds on a loaded machine
    koema_comp.run_until(&mut painel, &log, "the wait", |_| !pkexec.asked().is_empty());
    pk.script.lock().unwrap().hold_list = true;
    pk.change_updates(two_updates());
    koema_comp.run_until(&mut painel, &log, "the list is read", |_| pk.listing());
    answer.send(()).unwrap();
    koema_comp.until(&mut painel, &seen, "it did not start", |page| page.says(FAILED));
    assert!(pk.asked_of("UpdatePackages").is_empty());
    pk.release_list();
    let page = koema_comp.until(&mut painel, &seen, "the button again", |page| button(page, "Atualizar tudo"));
    answer.send(()).unwrap(); // and the second fetch ends at once
    seen.click(page.find("button", "Atualizar tudo").unwrap());
    koema_comp.until(&mut painel, &seen, "the second try", |page| pk.updating() && !page.says(FAILED));
}

/// What did not start was that click: with the list read again and empty, the system is up to date.
#[test]
fn a_click_that_could_not_start_says_nothing_of_a_list_that_is_now_empty() {
    // the fetch ends when the test says so, not by a clock: the list must be held before that
    let (answer, fetch) = held_fetch();
    let (mut koema_comp, mut painel, config, seen, fake) =
        open_updates_with("suspensao-ocupado-vazia", Some(two_updates()), |runtime_dir| put(runtime_dir, &released()));
    let pkexec = Pkexec::start(
        &runtime_of(&config).join("bin"),
        fetch,
    );
    let pk = fake.packagekit.as_ref().unwrap();
    koema_comp.atualizacoes(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the list", |page| button(page, "Atualizar tudo"));
    seen.click(page.find("button", "Atualizar tudo").unwrap());
    let log = runtime_of(&config).join("painel.log");
    // no reading of the page in these two waits: one takes seconds on a loaded machine
    koema_comp.run_until(&mut painel, &log, "the wait", |_| !pkexec.asked().is_empty());
    pk.script.lock().unwrap().hold_list = true;
    pk.change_updates(Vec::new());
    koema_comp.run_until(&mut painel, &log, "the list is read", |_| pk.listing());
    answer.send(()).unwrap();
    koema_comp.until(&mut painel, &seen, "it did not start", |page| page.says(FAILED));
    pk.release_list();
    koema_comp.until(&mut painel, &seen, "up to date", |page| page.says("O sistema está atualizado") && !page.says(FAILED));
    // nor of a later one, which that click knew nothing of
    pk.change_updates(two_updates());
    let page = koema_comp.until(&mut painel, &seen, "the later list", |page| button(page, "Atualizar tudo"));
    assert!(!page.says(FAILED), "{}", page.dump());
}

/// The state changes before the fetch ends: the window says it, and the page not before the window.
#[test]
fn the_page_does_not_say_a_suspension_before_the_window_that_says_it() {
    let (mut koema_comp, mut painel, config, seen, _fake) =
        open_updates_with("suspensao-uma-vez", Some(two_updates()), |runtime_dir| put(runtime_dir, &released()));
    let runtime_dir = runtime_of(&config);
    let state = runtime_dir.clone();
    let over = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let end = over.clone();
    let fetch = Fetch::Ends(Box::new(move || {
        put(&state, &suspended([REASON; 3]));
        // a reading takes over a second on a loaded machine: long enough for one to fit whole
        thread::sleep(Duration::from_millis(4000));
        end.store(true, std::sync::atomic::Ordering::SeqCst);
    }));
    let _pkexec = Pkexec::start(&runtime_dir.join("bin"), fetch);
    koema_comp.atualizacoes(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the list", |page| button(page, "Atualizar tudo"));
    seen.click(page.find("button", "Atualizar tudo").unwrap());
    // both appear at once after the fetch, and a reading may take the windows just before and the page
    // just after; one that is whole before the end of the fetch has no such excuse
    koema_comp.until(&mut painel, &seen, "the window", |page| {
        let window = page.find("alert dialog", TITLE).is_some();
        assert!(window || over.load(std::sync::atomic::Ordering::SeqCst) || !page.says(TITLE), "{}", page.dump());
        window
    });
}

/// With one other Fonte there is nothing left for "Atualizar tudo", which says no more that it updates the system.
#[test]
fn atualizar_tudo_with_one_other_fonte_does_not_promise_a_suspended_system() {
    let (mut koema_comp, mut painel, config, seen, _fake) = open_updates_with("suspensao-uma-fonte", Some(two_updates()), |runtime_dir: &Path| {
        store_toml(runtime_dir, "[sources]\nflatpak = true\n");
        flatpak_world(&Flatpak::new(runtime_dir));
        put(runtime_dir, &released());
    });
    let runtime_dir = runtime_of(&config);
    let state = runtime_dir.clone();
    let fetch = Fetch::Ends(Box::new(move || put(&state, &suspended([REASON; 3]))));
    let _pkexec = Pkexec::start(&runtime_dir.join("bin"), fetch);
    koema_comp.atualizacoes(&mut painel, &seen);
    const WITH: &str = "Atualiza o sistema e o Flatpak, um depois do outro, e diz no fim o que deu certo e o que não. Nada se atualiza sem o seu clique.";
    let page = koema_comp.until(&mut painel, &seen, "both", |page| page.says(WITH) && page.find("button", "Atualizar tudo").is_some_and(|b| b.sensitive));
    seen.click(page.find("button", "Atualizar tudo").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the end", |page| page.says(&format!("Sistema: não foi atualizado ({TITLE})\nFlatpak: atualizado")));
    assert!(!page.says(WITH), "{}", page.dump());
}

/// The Painel in `language` (`en`, `es`; Portuguese otherwise), by the catalogues of the sources.
pub fn speak(runtime_dir: &Path, language: &str) {
    if language != "pt" {
        std::fs::write(runtime_dir.join("english-locale"), english_locale().display().to_string()).unwrap();
        std::fs::write(runtime_dir.join("locale-language"), language).unwrap();
    }
}

/// The Motivo is the one of the language the page is in.
#[test]
fn the_motivo_is_in_the_language_of_the_page() {
    for (language, title, reason) in [
        ("en", "System updates suspended for now", "Reason: does not start"),
        ("es", "Actualizaciones del sistema suspendidas por ahora", "Motivo: no arranca"),
    ] {
        let (mut koema_comp, mut painel, _, seen, _fake) =
            open_updates_with(&format!("suspensao-lingua-{language}"), Some(two_updates()), |runtime_dir| {
                put(runtime_dir, &suspended(["não inicia", "does not start", "no arranca"]));
                speak(runtime_dir, language);
                std::fs::write(runtime_dir.join("painel-args"), "--pagina atualizacoes").unwrap();
            });
        koema_comp.until(&mut painel, &seen, language, |page| {
            page.says(title) && page.names("label").iter().any(|label| label.contains(&format!("\n{reason}\n")))
        });
        assert_eq!(painel.ended, None);
    }
}

/// Not compared: the page before, during, and with the window of the click, in the light and dark
/// looks and the three languages, with Motivos as long as one may be:
/// `suspensao-painel-<state>-<language>-<look>`. Run with the folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_a_suspension() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    for language in ["pt", "en", "es"] {
        let (mut koema_comp, mut painel, config, seen, _fake) =
            open_updates_with(&format!("fotos-suspensao-{language}"), Some(two_updates()), |runtime_dir| {
                put(runtime_dir, &released());
                speak(runtime_dir, language);
                std::fs::write(runtime_dir.join("painel-args"), "--pagina atualizacoes").unwrap();
            });
        let runtime_dir = runtime_of(&config);
        let state = runtime_dir.clone();
        let fetch = Fetch::Ends(Box::new(move || put(&state, &suspended(LONG))));
        let _pkexec = Pkexec::start(&runtime_dir.join("bin"), fetch);
        let mut shoot_both = |koema_comp: &mut KoemaComp, painel: &mut Painel, state: &str| {
            for (look, _, shell) in &LOOKS[..2] {
                std::fs::write(config.join("shell.toml"), shell).unwrap();
                koema_comp.wait(painel, Duration::from_secs(2));
                shoot(koema_comp, painel, &mut camera, &format!("suspensao-painel-{state}-{language}-{look}"));
            }
        };
        let (update, title) = match language {
            "pt" => ("Atualizar tudo", TITLE),
            "en" => ("Update all", "System updates suspended for now"),
            _ => ("Actualizar todo", "Actualizaciones del sistema suspendidas por ahora"),
        };
        let page = koema_comp.until(&mut painel, &seen, "the list", |page| button(page, update));
        shoot_both(&mut koema_comp, &mut painel, "1-antes");
        seen.click(page.find("button", update).unwrap());
        koema_comp.until(&mut painel, &seen, "the window", |page| page.find("alert dialog", title).is_some());
        shoot_both(&mut koema_comp, &mut painel, "3-janela-do-clique");
        koema_comp.type_key(&mut painel, ESC);
        koema_comp.until(&mut painel, &seen, "the page", |page| page.says(title) && page.find("alert dialog", title).is_none());
        shoot_both(&mut koema_comp, &mut painel, "2-durante");
    }
}

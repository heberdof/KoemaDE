//! Two Enter one after the other, with real keys: the button that was pressed goes away, and the second
//! Enter must not press another that came in its place or that the keyboard was handed on to.

use super::*;

const SIMULATE: u64 = 1 << 2;

fn fake(world: &World) -> &private_packagekit::Packagekit {
    world.packagekit.as_ref().unwrap()
}

/// The page of the app that the search `query` finds first, with its button `button` in reach.
fn open_app(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, query: &str, button: &str) {
    koema_comp.chord(loja, &[CTRL, F]);
    koema_comp.type_text(loja, query);
    koema_comp.until(loja, &world.seen, "the result", |s| !s.all("list item").is_empty() && s.says(&format!("Resultados para «{query}»")));
    koema_comp.type_key(loja, DOWN);
    koema_comp.type_key(loja, ENTER);
    koema_comp.until(loja, &world.seen, "the page", |s| s.find("button", "Voltar").is_some() && s.find("button", button).is_some_and(|b| b.sensitive));
}

/// Tab, until the button `name` has the keyboard.
fn reach(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, name: &str) {
    for _ in 0..40 {
        if koema_comp.read(loja, &world.seen).find("button", name).is_some_and(|button| button.focused) {
            return;
        }
        koema_comp.type_key(loja, TAB);
    }
    panic!("the keyboard never reached {name}: {}", koema_comp.read(loja, &world.seen).dump());
}

fn really(world: &World, method: &str) -> usize {
    fake(world).asked_of(method).iter().filter(|call| call.flags & SIMULATE == 0).count()
}

fn no_button_has_the_keyboard(screen: &seen::Screen) {
    assert!(screen.all("button").iter().all(|button| !button.focused), "{}", screen.dump());
}

/// The Fila's page with its button `button`, by the keyboard alone.
fn open_the_fila(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, button: &str) {
    koema_comp.chord(loja, &[CTRL, F]);
    koema_comp.chord(loja, &[SHIFT, TAB]);
    if !koema_comp.read(loja, &world.seen).all("list item").iter().any(|row| row.focused && row.name.starts_with("Fila")) {
        koema_comp.type_key(loja, UP);
    }
    koema_comp.type_key(loja, ENTER);
    koema_comp.until(loja, &world.seen, "the Fila", |s| s.says("Fila") && s.find("button", "Voltar").is_none() && s.find("button", button).is_some());
}

fn close_the_only_line(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World) {
    reach(koema_comp, loja, world, "Fechar");
    koema_comp.type_key(loja, ENTER);
    koema_comp.until(loja, &world.seen, "the empty Fila", |s| s.says("A fila está vazia"));
    koema_comp.wait(loja, Duration::from_secs(1));
}

fn on_the_group(screen: &seen::Screen, name: &str) -> bool {
    screen.all("group").iter().any(|group| group.focused && group.name == name)
}

#[test]
fn a_second_enter_on_instalar_does_not_cancel_the_installation() {
    let (mut koema_comp, mut loja, world) = open("dois-enter-instalar", &Setup::default());
    open_app(&mut koema_comp, &mut loja, &world, "compilador", "Instalar");
    reach(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.run_until(&mut loja, "the installation goes on", |_| fake(&world).updating());
    fake(&world).progress(8, 40, "compilador-facil;5.1-1;x86_64;extra");
    koema_comp.until(&mut loja, &world.seen, "the progress", |s| s.says("Instalando 40%") && s.find("button", "Cancelar").is_some());
    // and one more, long after
    koema_comp.wait(&mut loja, Duration::from_secs(1));
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.wait(&mut loja, Duration::from_millis(500));
    assert!(fake(&world).asked_of("Cancel").is_empty() && fake(&world).updating(), "the second Enter cancelled the installation");
    no_button_has_the_keyboard(&koema_comp.read(&mut loja, &world.seen));
    // Cancelar is one Tab away
    koema_comp.type_key(&mut loja, TAB);
    let page = koema_comp.read(&mut loja, &world.seen);
    assert!(page.find("button", "Cancelar").is_some_and(|b| b.focused), "{}", page.dump());
    fake(&world).finish();
    koema_comp.until(&mut loja, &world.seen, "installed", |s| s.find("button", "Remover").is_some());
    assert_eq!(really(&world, "InstallPackages"), 1);
}

#[test]
fn an_enter_held_on_remover_does_not_answer_the_question_and_after_the_removal_the_keyboard_is_on_the_page() {
    let (mut koema_comp, mut loja, world) = open("dois-enter-remover", &Setup::default());
    open_app(&mut koema_comp, &mut loja, &world, "cantiga", "Remover");
    reach(&mut koema_comp, &mut loja, &world, "Remover");
    // Enter held down: the Loja's own repeats go on for as long as the question is up
    let questions = || fake(&world).asked_of("RemovePackages").iter().filter(|call| call.flags & SIMULATE != 0).count();
    let before = questions();
    let (enter, time) = (Keycode::new(ENTER + 8), koema_comp.time());
    koema_comp.state.key(enter, KeyState::Pressed, time);
    let asked = |s: &seen::Screen| s.find("button", "Cancelar").is_some_and(|b| b.focused);
    koema_comp.until(&mut loja, &world.seen, "the question", asked);
    koema_comp.wait(&mut loja, Duration::from_millis(1500));
    let time = koema_comp.time();
    koema_comp.state.key(enter, KeyState::Released, time);
    let page = koema_comp.read(&mut loja, &world.seen);
    assert!(asked(&page), "the same Enter answered the question: {}", page.dump());
    assert_eq!(questions(), before + 1, "the same Enter answered the question and asked it again");
    // yes, by the keyboard
    koema_comp.chord(&mut loja, &[SHIFT, TAB]);
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.run_until(&mut loja, "the removal runs", |_| fake(&world).updating());
    fake(&world).finish();
    koema_comp.until(&mut loja, &world.seen, "removed", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    koema_comp.wait(&mut loja, Duration::from_secs(1));
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.wait(&mut loja, Duration::from_millis(500));
    no_button_has_the_keyboard(&koema_comp.read(&mut loja, &world.seen));
    // the button in the same place is one Tab away
    koema_comp.type_key(&mut loja, TAB);
    let page = koema_comp.read(&mut loja, &world.seen);
    assert!(page.find("button", "Instalar").is_some_and(|b| b.focused), "{}", page.dump());
}

#[test]
fn an_enter_after_cancelar_does_not_install_again() {
    let (mut koema_comp, mut loja, world) = open("dois-enter-cancelar", &Setup::default());
    open_app(&mut koema_comp, &mut loja, &world, "compilador", "Instalar");
    reach(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.run_until(&mut loja, "the installation runs", |_| fake(&world).updating());
    reach(&mut koema_comp, &mut loja, &world, "Cancelar");
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.until(&mut loja, &world.seen, "Instalar again", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.wait(&mut loja, Duration::from_millis(1000));
    assert_eq!(really(&world, "InstallPackages"), 1, "the second Enter installed it again");
    no_button_has_the_keyboard(&koema_comp.read(&mut loja, &world.seen));
}

#[test]
fn after_fechar_and_after_the_question_of_the_aur_the_keyboard_is_where_enter_does_nothing() {
    let (mut koema_comp, mut loja, world) = open("dois-enter-resto", &Setup::default());
    open_app(&mut koema_comp, &mut loja, &world, "compilador", "Instalar");
    reach(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.run_until(&mut loja, "the installation runs", |_| fake(&world).updating());
    reach(&mut koema_comp, &mut loja, &world, "Cancelar");
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.until(&mut loja, &world.seen, "Instalar again", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    // the Fila: the only line is closed, and the page is made again without it
    open_the_fila(&mut koema_comp, &mut loja, &world, "Fechar");
    close_the_only_line(&mut koema_comp, &mut loja, &world);
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.wait(&mut loja, Duration::from_millis(500));
    let page = koema_comp.read(&mut loja, &world.seen);
    assert!(page.says("A fila está vazia"), "the Enter left the page: {}", page.dump());
    assert!(on_the_group(&page, "A fila está vazia"), "{}", page.dump());
    // Configurações: the question of the AUR, answered with Cancelar
    pictures::section(&mut koema_comp, &mut loja, &world, "Configurações");
    let page = koema_comp.until(&mut loja, &world.seen, "Configurações", |s| s.find("switch", "AUR").is_some());
    let switches = |s: &seen::Screen| s.all("switch").iter().map(|switch| (switch.name.clone(), switch.chosen)).collect::<Vec<_>>();
    let before = switches(&page);
    seen_click(&world, &page, "switch", "AUR");
    koema_comp.until(&mut loja, &world.seen, "the question", |s| s.find("button", "Cancelar").is_some_and(|b| b.focused));
    koema_comp.wait(&mut loja, Duration::from_secs(1));
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.until(&mut loja, &world.seen, "the question closed", |s| s.find("button", "Ligar o AUR").is_none());
    koema_comp.wait(&mut loja, Duration::from_secs(1));
    let page = koema_comp.read(&mut loja, &world.seen);
    assert!(on_the_group(&page, "AUR"), "{}", page.dump());
    assert!(page.all("group").iter().all(|group| group.name != "A fila está vazia"), "the page has the name of the one before: {}", page.dump());
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.wait(&mut loja, Duration::from_millis(500));
    let page = koema_comp.read(&mut loja, &world.seen);
    assert!(switches(&page) == before && page.find("button", "Ligar o AUR").is_none(), "{}", page.dump());
}

#[test]
fn a_page_opened_with_enter_has_the_keyboard_and_its_name() {
    let (mut koema_comp, mut loja, world) = open("dois-enter-pagina", &Setup::default());
    open_app(&mut koema_comp, &mut loja, &world, "compilador", "Instalar");
    koema_comp.wait(&mut loja, Duration::from_secs(1));
    let page = koema_comp.read(&mut loja, &world.seen);
    assert!(on_the_group(&page, "Compilador Fácil"), "{}", page.dump());
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.wait(&mut loja, Duration::from_millis(500));
    let page = koema_comp.read(&mut loja, &world.seen);
    assert!(page.find("button", "Instalar").is_some(), "the Enter left the page: {}", page.dump());
    // Voltar is one Tab away, and leaves the keyboard on the first result
    koema_comp.type_key(&mut loja, TAB);
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.until(&mut loja, &world.seen, "the results", |s| s.all("list item").iter().any(|row| row.focused && row.name == "Compilador Fácil"));
}

/// The page has no list to go on from, and its only button cancels.
#[test]
fn coming_back_to_the_fila_does_not_put_the_keyboard_on_cancelar() {
    let (mut koema_comp, mut loja, world) = open("dois-enter-voltar", &Setup::default());
    open_app(&mut koema_comp, &mut loja, &world, "compilador", "Instalar");
    reach(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.run_until(&mut loja, "the installation runs", |_| fake(&world).updating());
    open_the_fila(&mut koema_comp, &mut loja, &world, "Cancelar");
    search_and_come_back(&mut koema_comp, &mut loja, &world, "the Fila again", |s| s.find("button", "Cancelar").is_some());
    let page = koema_comp.read(&mut loja, &world.seen);
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.wait(&mut loja, Duration::from_secs(1));
    assert!(fake(&world).asked_of("Cancel").is_empty() && fake(&world).updating(), "the Enter cancelled the installation: {}", page.dump());
    assert!(on_the_group(&page, "Fila"), "{}", page.dump());
    fake(&world).finish();
}

/// From the page shown to the results of a search, and back with Esc.
pub fn search_and_come_back(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, what: &str, there: impl Fn(&seen::Screen) -> bool) {
    koema_comp.chord(loja, &[CTRL, F]);
    koema_comp.type_text(loja, "cantiga");
    koema_comp.until(loja, &world.seen, "the results", |s| s.says("Resultados para «cantiga»") && s.find("list item", "Cantiga").is_some());
    koema_comp.type_key(loja, DOWN);
    koema_comp.type_key(loja, ESC);
    koema_comp.until(loja, &world.seen, what, |s| !s.says("Resultados para «cantiga»") && there(s));
    koema_comp.wait(loja, Duration::from_secs(1));
}

/// A press that the guard stopped does not make the person wait longer.
#[test]
fn who_presses_enter_again_and_again_is_heard_once_the_question_was_there_to_read() {
    let (mut koema_comp, mut loja, world) = open("dois-enter-insistir", &Setup::default());
    open_app(&mut koema_comp, &mut loja, &world, "cantiga", "Remover");
    reach(&mut koema_comp, &mut loja, &world, "Remover");
    koema_comp.type_key(&mut loja, ENTER);
    let asked = |s: &seen::Screen| s.find("button", "Cancelar").is_some_and(|b| b.focused);
    koema_comp.until(&mut loja, &world.seen, "the question", asked);
    for _ in 0..6 {
        koema_comp.type_key(&mut loja, ENTER);
        koema_comp.wait(&mut loja, Duration::from_millis(300));
    }
    let page = koema_comp.read(&mut loja, &world.seen);
    assert!(page.find("button", "Cancelar").is_none(), "no press got through: {}", page.dump());
    assert_eq!(really(&world, "RemovePackages"), 0);
}

#[test]
fn how_it_ended_is_said_to_the_screen_reader() {
    let (mut koema_comp, mut loja, world) = open("dois-enter-dito", &Setup::default());
    let said = world.seen.announcements();
    open_app(&mut koema_comp, &mut loja, &world, "compilador", "Instalar");
    let mut end = |fails: bool| {
        if !fails {
            reach(&mut koema_comp, &mut loja, &world, "Fechar");
            koema_comp.type_key(&mut loja, ENTER);
            koema_comp.until(&mut loja, &world.seen, "Instalar again", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
        }
        reach(&mut koema_comp, &mut loja, &world, "Instalar");
        koema_comp.type_key(&mut loja, ENTER);
        koema_comp.run_until(&mut loja, "the installation runs", |_| fake(&world).updating());
        if fails { fake(&world).fail(1, "") } else { fake(&world).finish() }
        koema_comp.wait(&mut loja, Duration::from_secs(2));
        let page = koema_comp.read(&mut loja, &world.seen);
        let heard = said.take();
        assert_eq!(heard.len(), 1, "{heard:?}");
        let words = heard[0].strip_prefix("Compilador Fácil. ").unwrap_or_else(|| panic!("{heard:?}")).to_owned();
        (words, page)
    };
    // a failure stays on the line, where the keyboard already is: the words are the line's
    let (words, page) = end(true);
    let line: Vec<String> = page.all("label").iter().map(|label| label.name.clone()).filter(|name| name.len() > 20 && words.contains(name.as_str())).collect();
    assert_eq!(line.join(" "), words, "{}", page.dump());
    let (words, page) = end(false);
    assert!(words.starts_with("Instalado"), "{words}: {}", page.dump());
}

#[test]
#[ignore = "pictures"]
fn pictures_of_where_the_keyboard_rests() {
    let (mut koema_comp, mut loja, world) = open("fotos-descanso", &Setup::default());
    let mut camera = pictures::camera();
    open_app(&mut koema_comp, &mut loja, &world, "compilador", "Instalar");
    pictures::shoot(&mut koema_comp, &mut loja, &mut camera, "descanso-1-pagina-aberta-com-enter");
    reach(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.run_until(&mut loja, "the installation runs", |_| fake(&world).updating());
    fake(&world).progress(8, 40, "compilador-facil;5.1-1;x86_64;extra");
    koema_comp.until(&mut loja, &world.seen, "the progress", |s| s.says("Instalando 40%"));
    pictures::shoot(&mut koema_comp, &mut loja, &mut camera, "descanso-2-instalando");
    fake(&world).finish();
    koema_comp.until(&mut loja, &world.seen, "installed", |s| s.find("button", "Remover").is_some());
    koema_comp.wait(&mut loja, Duration::from_secs(1));
    pictures::shoot(&mut koema_comp, &mut loja, &mut camera, "descanso-3-instalado");
    open_the_fila(&mut koema_comp, &mut loja, &world, "Fechar");
    close_the_only_line(&mut koema_comp, &mut loja, &world);
    pictures::shoot(&mut koema_comp, &mut loja, &mut camera, "descanso-4-fila-depois-de-fechar");
    drop((koema_comp, loja, world));
    let (mut koema_comp, mut loja, world) = open("fotos-descanso-texto", &Setup::default());
    pictures::look(&mut koema_comp, &mut loja, &world, "", pictures::TEXT_BIG);
    open_app(&mut koema_comp, &mut loja, &world, "cantiga", "Remover");
    reach(&mut koema_comp, &mut loja, &world, "Remover");
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.until(&mut loja, &world.seen, "the question", |s| s.find("button", "Cancelar").is_some_and(|b| b.focused));
    koema_comp.wait(&mut loja, Duration::from_secs(1));
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.until(&mut loja, &world.seen, "Remover again", |s| s.find("button", "Cancelar").is_none() && s.find("button", "Remover").is_some());
    pictures::shoot(&mut koema_comp, &mut loja, &mut camera, "descanso-5-texto-150");
}

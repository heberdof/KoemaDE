//! The stars and the reviews of ODRS in the real window, against the test's own server (`server`):
//! the Loja is told its address by `KOEMA_LOJA_ODRS_LOCAL` and, without it, reaches a closed port and
//! nothing else. Nothing here talks to the real service. What is proved is in the window: what is
//! asked and when (the server hears every request whole), what is said, and that nothing is sent by
//! typing, by Cancelar or by Esc.

use serde_json::{Value, json};

use super::*;
use crate::{
    keyboard_elsewhere::{SEARCH, focused},
    server::{Reply, Server},
};

const STATE_FILE: &str = "home/.local/state/koema/odrs-user";

fn setup(server: &Server) -> Setup {
    Setup { extra_env: vec![("KOEMA_LOJA_ODRS_LOCAL", server.address.clone())], ..Setup::default() }
}

/// What the ratings file of the service looks like, for Cantiga (212 ratings, 4,3) and Cofre with three.
fn ratings() -> Reply {
    Reply::json(json!({
        "cantiga": {"star0": 0, "star1": 5, "star2": 7, "star3": 20, "star4": 70, "star5": 110, "total": 212},
        "cofre": {"star5": 2, "star4": 1, "total": 3},
    }))
}

fn review(id: u64, rating: u32, summary: &str, text: &str) -> Value {
    json!({"review_id": id, "rating": rating, "summary": summary, "description": text, "user_display": "Ana",
        "version": "1.0", "distro": "Arch", "date_created": 1700000000.0, "karma_up": 2, "karma_down": 0, "reported": 0,
        "user_hash": "d".repeat(40), "user_skey": "a".repeat(40)})
}

fn many(n: u64) -> Reply {
    let mut list: Vec<Value> = (1..=n).map(|id| review(id, 80, &format!("Titulo {id}"), &format!("Texto {id}"))).collect();
    // markup and a very long text are a stranger's: plain, and cut
    list[0] = review(1, 100, "<b>Gostei</b> muito", "Linha <i>um</i> <script>x</script>\nLinha dois");
    list[1] = review(2, 40, "Longo", &"palavra comprida de muitas letras ".repeat(40));
    Reply::json(json!(list))
}

fn names_with<'a>(screen: &'a seen::Screen, part: &str) -> Vec<&'a str> {
    screen.nodes().iter().filter(|n| n.name.contains(part)).map(|n| n.name.as_str()).collect()
}

fn fetches(server: &Server) -> Vec<server::Request> {
    server.requests().into_iter().filter(|r| r.path == "/fetch").collect()
}

/// The page of Cantiga, installed in the made-up system, from the search.
fn cantiga(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World) -> seen::Screen {
    koema_comp.chord(loja, &[CTRL, F]);
    koema_comp.type_text(loja, "cantiga");
    koema_comp.until(loja, &world.seen, "the result", |s| s.find("list item", "Cantiga").is_some());
    koema_comp.type_key(loja, DOWN);
    koema_comp.type_key(loja, ENTER);
    koema_comp.until(loja, &world.seen, "the page", |s| s.find("heading", "Cantiga").is_some() && s.says("Avaliações"))
}

fn press(koema_comp: &mut KoemaComp, loja: &mut Loja, key: u32, times: usize) {
    for _ in 0..times {
        koema_comp.type_key(loja, key);
    }
}

#[test]
fn the_stars_are_on_the_cards_and_the_head_and_few_ratings_say_only_their_number() {
    let server = Server::start();
    server.set("GET /ratings", ratings());
    server.set("POST /fetch", Reply::json(json!([])));
    let (mut koema_comp, mut loja, world) = open("notas", &setup(&server));
    // Cofre, on a tile of the Início, has three ratings: it says three, not an average
    let home = koema_comp.until(&mut loja, &world.seen, "the number of a few", |s| names_with(s, "3 notas").len() == 1);
    assert!(names_with(&home, "de 5, 3 notas").is_empty() && names_with(&home, "4,3 de 5, 212 notas").len() <= 1, "{}", home.dump());
    // the stars of Cantiga on its card in the search, with the words a screen reader says
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_text(&mut loja, "cantiga");
    let results = koema_comp.until(&mut loja, &world.seen, "the stars of the result", |s| s.find("list item", "Cantiga").is_some() && names_with(s, "4,3 de 5, 212 notas").len() == 1);
    assert!(results.find("label", "4,3 de 5, 212 notas").is_some(), "{}", results.dump());
    koema_comp.type_key(&mut loja, DOWN);
    koema_comp.type_key(&mut loja, ENTER);
    let page = koema_comp.until(&mut loja, &world.seen, "the page with its numbers", |s| {
        s.find("heading", "Cantiga").is_some() && s.find("meter", "5 de 5 estrelas: 110 notas").is_some()
    });
    assert!(page.find("label", "4,3 de 5, 212 notas").is_some(), "{}", page.dump());
    assert!(page.find("meter", "1 de 5 estrelas: 5 notas").is_some(), "{}", page.dump());
    // the ratings file was asked for once and nothing else but the reading of the page
    koema_comp.wait(&mut loja, Duration::from_secs(2));
    let asked: Vec<String> = server.requests().iter().map(|r| format!("{} {}", r.method, r.path)).collect();
    assert_eq!(asked.iter().filter(|a| *a == "GET /ratings").count(), 1, "{asked:?}");
    assert_eq!(asked.iter().filter(|a| *a == "POST /fetch").count(), 1, "{asked:?}");
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!(loja.ended, None);
}

#[test]
fn opening_a_page_sends_only_the_reading_request_and_nothing_is_asked_again_for_what_is_known() {
    let server = Server::start();
    server.set("GET /ratings", ratings());
    server.set("POST /fetch", many(7));
    let (mut koema_comp, mut loja, world) = open("lendo", &setup(&server));
    koema_comp.wait(&mut loja, Duration::from_secs(1));
    // typing and moving about a Início and the search ask nothing of the reviews
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_text(&mut loja, "cantiga");
    koema_comp.until(&mut loja, &world.seen, "the result", |s| s.find("list item", "Cantiga").is_some());
    assert!(fetches(&server).is_empty());
    koema_comp.type_key(&mut loja, DOWN);
    koema_comp.type_key(&mut loja, ENTER);
    let page = koema_comp.until(&mut loja, &world.seen, "the reviews", |s| s.says("Titulo 3"));
    koema_comp.wait(&mut loja, Duration::from_secs(2));
    let sent = fetches(&server);
    assert_eq!(sent.len(), 1, "one reading request for the page");
    assert_eq!(sent[0].json(), json!({"app_id": "cantiga", "locale": "pt_BR", "distro": "KoemaOS", "version": "1.4.2", "limit": 20}));
    assert!(!sent[0].head.contains("cookie") && !sent[0].head.contains("referer"), "{}", sent[0].head);
    // no number is made for the person by reading
    assert!(!world.runtime_dir.join(STATE_FILE).exists());
    // five at first, the markup of a stranger gone, and "Ver mais" brings the others
    assert!(page.says("Gostei muito") && page.says("Linha um x\nLinha dois") && labels_with(&page, "<").is_empty(), "{}", page.dump());
    assert!(page.says("Titulo 5") && !page.says("Titulo 6"), "{}", page.dump());
    assert!(names_with(&page, "Ana · 14/11/2023 · versão 1.0 · usando Arch").len() == 5, "{}", page.dump());
    assert!(page.find("image", "5 de 5 estrelas").is_some(), "{}", page.dump());
    seen_click(&world, &page, "button", "Ver mais");
    let page = koema_comp.until(&mut loja, &world.seen, "the other two", |s| s.says("Titulo 7"));
    assert!(page.find("button", "Ver mais").is_none(), "{}", page.dump());
    // the long one is cut, and "Ler tudo" shows all of it
    let long = page.nodes().iter().find(|n| n.name.starts_with("palavra comprida")).expect("the long text");
    let cut = world.seen.lines(long).len();
    seen_click(&world, &page, "button", "Ler tudo");
    let page = koema_comp.until(&mut loja, &world.seen, "the whole text", |s| s.find("button", "Ler tudo").is_none_or(|b| !b.sensitive));
    let long = page.nodes().iter().find(|n| n.name.starts_with("palavra comprida")).expect("the long text");
    assert!(world.seen.lines(long).len() > cut, "{cut} lines before, {} after", world.seen.lines(long).len());
    // leaving and coming back asks again (what was asked for stops with the page), nothing else does
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.until(&mut loja, &world.seen, "the results", |s| s.says("Resultados para «cantiga»"));
    koema_comp.wait(&mut loja, Duration::from_secs(1));
    assert_eq!(fetches(&server).len(), 1);
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.until(&mut loja, &world.seen, "the page again", |s| s.find("heading", "Cantiga").is_some() && s.says("Titulo 3"));
    assert_eq!(fetches(&server).len(), 2);
    assert_eq!(loja.ended, None);
}

#[test]
fn an_empty_and_an_offline_page_say_it_in_one_quiet_sentence_and_no_stars_come() {
    let server = Server::start();
    server.set("GET /ratings", Reply::Body(500, Vec::new()));
    server.set("POST /fetch", Reply::json(json!([])));
    let (mut koema_comp, mut loja, world) = open("vazio", &setup(&server));
    cantiga(&mut koema_comp, &mut loja, &world);
    let page = koema_comp.until(&mut loja, &world.seen, "the empty page", |s| s.says("Ainda não há avaliações deste aplicativo."));
    // the ratings file that does not come is no stars and no error in the way
    assert!(names_with(&page, "de 5,").is_empty() && page.find("button", "Voltar").is_some(), "{}", page.dump());
    drop((koema_comp, loja, world));
    // nobody answers: the reading is refused by a closed port
    let (mut koema_comp, mut loja, world) = open("fora", &Setup::default());
    cantiga(&mut koema_comp, &mut loja, &world);
    let page = koema_comp.until(&mut loja, &world.seen, "the offline sentence", |s| s.says("Não consegui trazer as avaliações agora. Confira a conexão com a internet."));
    assert!(names_with(&page, "de 5,").is_empty() && page.find("meter", "5 de 5 estrelas: 110 notas").is_none(), "{}", page.dump());
    // the rest of the page is whole
    assert!(page.says("Informações") && page.find("button", "Remover").is_some(), "{}", page.dump());
}

#[test]
fn the_window_to_write_a_review_and_the_line_of_the_fila_on_the_page_leave_no_widget_alive() {
    let server = Server::start();
    server.set("GET /ratings", ratings());
    server.set("POST /fetch", Reply::json(json!([])));
    let (setup, sobras) = counting_what_is_left("sobras-escrever-conta", setup(&server));
    let (mut koema_comp, mut loja, world) = open("sobras-escrever", &setup);
    cantiga(&mut koema_comp, &mut loja, &world);
    // the page stays open all along: closing the window is what has the count written
    let write_and_cancel = |koema_comp: &mut KoemaComp, loja: &mut Loja| {
        koema_comp.wait(loja, Duration::from_secs(1));
        let _ = std::fs::remove_file(&sobras);
        let screen = koema_comp.until(loja, &world.seen, "the button", |s| s.find("button", "Escrever uma avaliação").is_some());
        seen_click(&world, &screen, "button", "Escrever uma avaliação");
        let card = koema_comp.until(loja, &world.seen, "the card", |s| s.find("button", "Enviar").is_some());
        seen_click(&world, &card, "button", "Cancelar");
        koema_comp.run_until(loja, "the count of what is left", |_| std::fs::read_to_string(&sobras).is_ok_and(|text| text.ends_with('\n')));
        std::fs::read_to_string(&sobras).unwrap()
    };
    let left = write_and_cancel(&mut koema_comp, &mut loja);
    assert!(left.starts_with("0 "), "widgets of the window are alive: {left}");
    // the question of the removal is asked in the line, which goes with Cancelar
    let screen = koema_comp.until(&mut loja, &world.seen, "Remover", |s| s.find("button", "Remover").is_some());
    seen_click(&world, &screen, "button", "Remover");
    let screen = koema_comp.until(&mut loja, &world.seen, "the question", |s| s.find("button", "Cancelar").is_some());
    seen_click(&world, &screen, "button", "Cancelar");
    koema_comp.until(&mut loja, &world.seen, "Remover again", |s| s.find("button", "Cancelar").is_none() && s.find("button", "Remover").is_some());
    let left = write_and_cancel(&mut koema_comp, &mut loja);
    assert!(left.starts_with("0 "), "widgets of the line are alive: {left}");
}

#[test]
fn a_review_is_written_only_for_an_installed_app_and_nothing_is_sent_before_enviar() {
    let server = Server::start();
    server.set("GET /ratings", ratings());
    server.set("POST /fetch", Reply::json(json!([])));
    server.set("POST /submit", Reply::json(json!({"success": true, "review_id": 41})));
    let (mut koema_comp, mut loja, world) = open("escrever", &setup(&server));
    // a Destaque is not installed: no button
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_key(&mut loja, TAB);
    koema_comp.type_key(&mut loja, ENTER);
    let page = koema_comp.until(&mut loja, &world.seen, "its page", |s| s.find("heading", fixture::invented(1)).is_some() && s.says("Avaliações"));
    koema_comp.wait(&mut loja, Duration::from_secs(1));
    assert!(page.find("button", "Escrever uma avaliação").is_none(), "{}", page.dump());
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.until(&mut loja, &world.seen, "the Início", |s| s.find("heading", "Destaques").is_some());
    // an installed one has it
    cantiga(&mut koema_comp, &mut loja, &world);
    let screen = koema_comp.until(&mut loja, &world.seen, "the button", |s| s.find("button", "Escrever uma avaliação").is_some());
    seen_click(&world, &screen, "button", "Escrever uma avaliação");
    let card = koema_comp.until(&mut loja, &world.seen, "the card", |s| s.find("heading", "Escrever uma avaliação").is_some() && s.find("button", "Enviar").is_some());
    // what is sent is said before anything is, in plain words
    for said in [
        "As estrelas, o título, o texto e o nome que você digitar (sem nome, vai «Anônimo»).",
        "O aplicativo Cantiga e a versão 1.4.2.",
        "O idioma do seu sistema (pt_BR) e que este computador usa o KoemaOS.",
        "O serviço também vê o endereço de internet deste computador.",
        "A avaliação fica pública. A Loja não consegue apagá-la nem tirá-la de quem já a leu.",
    ] {
        assert!(names_with(&card, said).len() == 1, "{said}: {}", card.dump());
    }
    assert!(names_with(&card, "Um número sorteado que identifica esta conta neste computador").len() == 1 && names_with(&card, "liga entre si todas as avaliações").len() == 1);
    // the name starts empty, never the account's; Enviar is out of reach until the review is in order
    let name = card.find("text box", "Seu nome").unwrap_or_else(|| panic!("{}", card.dump()));
    assert_eq!(world.seen.text(name), "");
    assert!(card.find("button", "Enviar").is_some_and(|b| !b.sensitive), "{}", card.dump());
    let before = server.count();
    // the stars by the keyboard: the card starts on them
    koema_comp.until(&mut loja, &world.seen, "the keyboard on the stars", |s| s.find("toggle button", "1 estrela").is_some_and(|b| b.focused));
    press(&mut koema_comp, &mut loja, TAB, 4);
    koema_comp.type_key(&mut loja, SPACE);
    koema_comp.until(&mut loja, &world.seen, "five stars", |s| s.find("toggle button", "5 estrelas").is_some_and(|b| b.chosen));
    // the title, then the text
    koema_comp.type_key(&mut loja, TAB);
    koema_comp.type_text(&mut loja, "otimo app");
    koema_comp.type_key(&mut loja, TAB);
    koema_comp.type_text(&mut loja, "gostei muito");
    // Enviar: within reach once the guard has passed and the review is whole
    koema_comp.until(&mut loja, &world.seen, "Enviar within reach", |s| s.find("button", "Enviar").is_some_and(|b| b.sensitive));
    assert_eq!(server.count(), before, "typing sends nothing");
    // Esc is Cancelar: nothing goes, no number is made, and what was typed comes back
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.until(&mut loja, &world.seen, "the card gone", |s| s.find("heading", "Escrever uma avaliação").is_none() && s.find("button", "Escrever uma avaliação").is_some());
    koema_comp.wait(&mut loja, Duration::from_millis(500));
    assert_eq!(server.count(), before, "Esc sends nothing");
    assert!(!world.runtime_dir.join(STATE_FILE).exists());
    let screen = koema_comp.read(&mut loja, &world.seen);
    seen_click(&world, &screen, "button", "Escrever uma avaliação");
    let card = koema_comp.until(&mut loja, &world.seen, "the card again with what was typed", |s| s.find("button", "Enviar").is_some_and(|b| b.sensitive) || s.find("toggle button", "5 estrelas").is_some_and(|b| b.chosen));
    let title = card.find("text box", "Título da avaliação").unwrap_or_else(|| panic!("{}", card.dump()));
    assert_eq!(world.seen.text(title), "otimo app");
    // Cancelar by the button is the same
    seen_click(&world, &card, "button", "Cancelar");
    koema_comp.until(&mut loja, &world.seen, "the card gone again", |s| s.find("heading", "Escrever uma avaliação").is_none());
    assert_eq!(server.count(), before);
    // and now it goes: the name typed is sent as it is
    let screen = koema_comp.read(&mut loja, &world.seen);
    seen_click(&world, &screen, "button", "Escrever uma avaliação");
    koema_comp.until(&mut loja, &world.seen, "Enviar within reach", |s| s.find("button", "Enviar").is_some_and(|b| b.sensitive));
    // the stars (4 more stops), the title, the text, then the name
    press(&mut koema_comp, &mut loja, TAB, 7);
    koema_comp.until(&mut loja, &world.seen, "the keyboard on the name", |s| s.find("text box", "Seu nome").is_some_and(|b| b.focused));
    koema_comp.type_text(&mut loja, "maria");
    let card = koema_comp.read(&mut loja, &world.seen);
    seen_click(&world, &card, "button", "Enviar");
    let page = koema_comp.until(&mut loja, &world.seen, "the thanks", |s| s.says("Obrigado! A sua avaliação foi enviada."));
    assert!(page.find("heading", "Escrever uma avaliação").is_none());
    let submits: Vec<_> = server.requests().into_iter().filter(|r| r.path == "/submit").collect();
    assert_eq!(submits.len(), 1);
    let body = submits[0].json();
    let hash = std::fs::read_to_string(world.runtime_dir.join(STATE_FILE)).unwrap();
    assert_eq!(hash.trim().len(), 40);
    assert_eq!(body["user_hash"], hash.trim());
    assert_eq!(
        (body["app_id"].clone(), body["rating"].clone(), body["summary"].clone(), body["description"].clone(), body["version"].clone(), body["distro"].clone()),
        (json!("cantiga"), json!(100), json!("otimo app"), json!("gostei muito"), json!("1.4.2"), json!("KoemaOS"))
    );
    assert_eq!(body["user_display"], "maria");
    assert_eq!(body.as_object().unwrap().len(), 9);
    assert_eq!(loja.ended, None);
}

/// Opens the page of Cantiga, writes a review and sends it.
fn send_a_review(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World) {
    cantiga(koema_comp, loja, world);
    let screen = koema_comp.until(loja, &world.seen, "the button", |s| s.find("button", "Escrever uma avaliação").is_some());
    seen_click(world, &screen, "button", "Escrever uma avaliação");
    koema_comp.until(loja, &world.seen, "the stars", |s| s.find("toggle button", "1 estrela").is_some_and(|b| b.focused));
    press(koema_comp, loja, TAB, 4);
    koema_comp.type_key(loja, SPACE);
    koema_comp.type_key(loja, TAB);
    koema_comp.type_text(loja, "otimo app");
    koema_comp.type_key(loja, TAB);
    koema_comp.type_text(loja, "gostei muito");
    let card = koema_comp.until(loja, &world.seen, "Enviar", |s| s.find("button", "Enviar").is_some_and(|b| b.sensitive));
    seen_click(world, &card, "button", "Enviar");
}

/// Opens the page of Cantiga and votes on its first review, through the card of the first vote.
fn send_a_vote(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World) {
    cantiga(koema_comp, loja, world);
    let screen = koema_comp.until(loja, &world.seen, "the reviews", |s| s.says("Titulo 3"));
    seen_click(world, &screen, "button", "Útil");
    let card = koema_comp.until(loja, &world.seen, "Votar", |s| s.find("button", "Votar").is_some_and(|b| b.sensitive));
    seen_click(world, &card, "button", "Votar");
}

/// Waits until the service has the request on `path`, which it holds; then the person goes to the search, or stays.
fn held_and_away(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, server: &Server, path: &str, away: bool) {
    koema_comp.run_until(loja, "the service has it", |_| server.requests().iter().any(|r| r.path == path));
    koema_comp.wait(loja, Duration::from_millis(500));
    if away {
        koema_comp.chord(loja, &[CTRL, F]);
        koema_comp.until(loja, &world.seen, "the search", |s| focused(s) == SEARCH);
    }
}

/// What has the keyboard and what was said once the answer is on the page, and the second it waits is over.
fn after_the_answer(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, said: &seen::Announcements, words: &str) -> (String, Vec<String>) {
    koema_comp.until(loja, &world.seen, words, |s| !names_with(s, words).is_empty());
    koema_comp.wait(loja, Duration::from_millis(1500));
    (focused(&koema_comp.read(loja, &world.seen)), said.take())
}

#[test]
fn a_review_that_is_answered_is_said_and_leaves_the_keyboard_where_it_was() {
    let (thanks, refused) = ("Obrigado! A sua avaliação foi enviada.", "Não foi enviada.");
    for (away, reply, words) in [
        (true, json!({"success": true, "review_id": 41}), thanks),
        (true, json!({"success": false, "msg": "no"}), refused),
        (false, json!({"success": true, "review_id": 41}), thanks),
    ] {
        let server = Server::start();
        server.set("GET /ratings", ratings());
        server.set("POST /fetch", Reply::json(json!([])));
        server.set("POST /submit", Reply::Held);
        let (mut koema_comp, mut loja, world) = open("avaliacao-longe", &setup(&server));
        send_a_review(&mut koema_comp, &mut loja, &world);
        held_and_away(&mut koema_comp, &mut loja, &world, &server, "/submit", away);
        let said = world.seen.announcements();
        server.set("POST /submit", Reply::json(reply));
        judge(after_the_answer(&mut koema_comp, &mut loja, &world, &said, words), away, words);
    }
}

#[test]
fn a_vote_that_is_answered_is_said_and_leaves_the_keyboard_where_it_was() {
    let (thanks, refused) = ("Você votou nesta avaliação. Obrigado.", "O serviço");
    for (away, reply, words) in [
        (true, json!({"success": true, "msg": "ok"}), thanks),
        (true, json!({"success": false, "msg": "no"}), refused),
        (false, json!({"success": true, "msg": "ok"}), thanks),
    ] {
        let server = Server::start();
        server.set("GET /ratings", ratings());
        server.set("POST /fetch", many(3));
        server.set("POST /upvote", Reply::Held);
        let (mut koema_comp, mut loja, world) = open("voto-longe", &setup(&server));
        send_a_vote(&mut koema_comp, &mut loja, &world);
        held_and_away(&mut koema_comp, &mut loja, &world, &server, "/upvote", away);
        let said = world.seen.announcements();
        server.set("POST /upvote", Reply::json(reply));
        judge(after_the_answer(&mut koema_comp, &mut loja, &world, &said, words), away, words);
    }
}

/// A service that answers at once does so while the card closes and the keyboard goes back to the page, which stops a
/// screen reader: the answer waits a second for that, and is said after it.
#[test]
fn an_answer_that_comes_at_once_is_said_after_the_keyboard_has_settled() {
    type Send = fn(&mut KoemaComp, &mut Loja, &World);
    let review = ("/submit", json!({"success": true, "review_id": 41}), send_a_review as Send, "Obrigado! A sua avaliação foi enviada.");
    let vote = ("/upvote", json!({"success": true, "msg": "ok"}), send_a_vote as Send, "Você votou nesta avaliação. Obrigado.");
    for (path, reply, send, words) in [review, vote] {
        let server = Server::start();
        server.set("GET /ratings", ratings());
        server.set("POST /fetch", many(3));
        server.set(&format!("POST {path}"), Reply::json(reply));
        let (mut koema_comp, mut loja, world) = open("resposta-na-hora", &setup(&server));
        let said = world.seen.announcements();
        send(&mut koema_comp, &mut loja, &world);
        let heard = std::cell::RefCell::new(Vec::new());
        koema_comp.run_until(&mut loja, "it is said", |_| {
            heard.borrow_mut().extend(said.take());
            !heard.borrow().is_empty()
        });
        let after = server.requests().iter().find(|r| r.path == path).unwrap().came.elapsed();
        assert!(after > Duration::from_millis(900), "{path}: {heard:?} said after {after:?}");
        let (keyboard, more) = after_the_answer(&mut koema_comp, &mut loja, &world, &said, words);
        assert_eq!((keyboard.as_str(), heard.into_inner(), more), ("group Cantiga", vec![words.to_owned()], vec![]), "{path}");
    }
}

/// The keyboard is where the person had it, the search or the page, and the answer is heard once.
fn judge((keyboard, said): (String, Vec<String>), away: bool, words: &str) {
    assert_eq!(keyboard, if away { SEARCH } else { "group Cantiga" }, "said: {said:?}");
    assert!(said.len() == 1 && said[0].starts_with(words), "{said:?}");
}

#[test]
fn the_refusal_of_the_service_is_said_in_our_words_and_what_was_typed_stays() {
    let server = Server::start();
    server.set("GET /ratings", ratings());
    server.set("POST /fetch", Reply::json(json!([])));
    server.set("POST /submit", Reply::Body(400, serde_json::to_vec(&json!({"success": false, "msg": "already reviewed this app"})).unwrap()));
    let (mut koema_comp, mut loja, world) = open("recusa", &setup(&server));
    cantiga(&mut koema_comp, &mut loja, &world);
    let screen = koema_comp.until(&mut loja, &world.seen, "the button", |s| s.find("button", "Escrever uma avaliação").is_some());
    seen_click(&world, &screen, "button", "Escrever uma avaliação");
    koema_comp.until(&mut loja, &world.seen, "the card", |s| s.find("toggle button", "1 estrela").is_some_and(|b| b.focused));
    press(&mut koema_comp, &mut loja, TAB, 3);
    koema_comp.type_key(&mut loja, SPACE);
    press(&mut koema_comp, &mut loja, TAB, 2);
    koema_comp.type_text(&mut loja, "ruim");
    koema_comp.type_key(&mut loja, TAB);
    koema_comp.type_text(&mut loja, "nao gostei");
    let card = koema_comp.until(&mut loja, &world.seen, "Enviar within reach", |s| s.find("button", "Enviar").is_some_and(|b| b.sensitive));
    seen_click(&world, &card, "button", "Enviar");
    koema_comp.until(&mut loja, &world.seen, "the refusal in our words", |s| names_with(s, "Não foi enviada. Você já avaliou este aplicativo.").len() == 1);
    let page = koema_comp.read(&mut loja, &world.seen);
    // no name typed: it goes as the service's own "no name"
    let sent = server.requests().into_iter().find(|r| r.path == "/submit").unwrap().json();
    assert_eq!((sent["user_display"].clone(), sent["rating"].clone()), (json!("Unknown"), json!(80)));
    // the text is still there for another try
    seen_click(&world, &page, "button", "Escrever uma avaliação");
    let card = koema_comp.until(&mut loja, &world.seen, "the card with the text", |s| s.find("text box", "Título da avaliação").is_some());
    assert_eq!(world.seen.text(card.find("text box", "Título da avaliação").unwrap()), "ruim");
}

#[test]
fn a_vote_says_what_it_sends_the_first_time_a_report_asks_and_a_vote_is_given_once() {
    let server = Server::start();
    server.set("GET /ratings", ratings());
    server.set("POST /fetch", many(3));
    for path in ["upvote", "downvote", "report"] {
        server.set(&format!("POST /{path}"), Reply::json(json!({"success": true, "msg": "ok"})));
    }
    let (mut koema_comp, mut loja, world) = open("votos", &setup(&server));
    cantiga(&mut koema_comp, &mut loja, &world);
    let screen = koema_comp.until(&mut loja, &world.seen, "the reviews", |s| s.says("Titulo 3"));
    let votes = |server: &Server| server.requests().into_iter().filter(|r| ["/upvote", "/downvote", "/report"].contains(&r.path.as_str())).count();
    // the first vote says what goes; Cancelar sends nothing and makes no number
    seen_click(&world, &screen, "button", "Útil");
    let card = koema_comp.until(&mut loja, &world.seen, "the card", |s| s.find("heading", "Mandar o seu voto?").is_some());
    assert!(!names_with(&card, "Seu voto vai para o serviço de avaliações do GNOME e do KDE").is_empty(), "{}", card.dump());
    // the card is a modal dialog with a name, so that a screen reader says it when the keyboard enters
    let dialog = card.all("dialog").into_iter().find(|node| node.name == "Mandar o seu voto?").unwrap_or_else(|| panic!("{}", card.dump()));
    assert!(dialog.modal, "{}", card.dump());
    seen_click(&world, &card, "button", "Cancelar");
    koema_comp.until(&mut loja, &world.seen, "the card gone", |s| s.find("heading", "Mandar o seu voto?").is_none());
    assert_eq!(votes(&server), 0);
    assert!(!world.runtime_dir.join(STATE_FILE).exists());
    // Votar: the key is asked for with the number, then the vote goes
    let screen = koema_comp.read(&mut loja, &world.seen);
    seen_click(&world, &screen, "button", "Útil");
    koema_comp.until(&mut loja, &world.seen, "Votar within reach", |s| s.find("button", "Votar").is_some_and(|b| b.sensitive));
    let card = koema_comp.read(&mut loja, &world.seen);
    seen_click(&world, &card, "button", "Votar");
    let page = koema_comp.until(&mut loja, &world.seen, "the vote given", |s| s.says("Você votou nesta avaliação. Obrigado."));
    assert_eq!(votes(&server), 1);
    let up = server.requests().into_iter().find(|r| r.path == "/upvote").unwrap().json();
    let hash = std::fs::read_to_string(world.runtime_dir.join(STATE_FILE)).unwrap();
    assert_eq!((up["review_id"].clone(), up["user_hash"].clone(), up["app_id"].clone()), (json!(1), json!(hash.trim()), json!("cantiga")));
    let keyed = server.requests().into_iter().filter(|r| r.path == "/fetch").nth(1).expect("the fetch that gets the key").json();
    assert_eq!((keyed["limit"].clone(), keyed["user_hash"].clone()), (json!(1), json!(hash.trim())));
    // given once: that review's buttons are gone, the others' stay
    assert_eq!(page.all("button").iter().filter(|b| b.name == "Útil").count(), 2, "{}", page.dump());
    // the second one goes at once (the person was told); a report asks, and Cancelar sends nothing
    seen_click(&world, &page, "button", "Não útil");
    koema_comp.until(&mut loja, &world.seen, "the second vote", |s| votes_given(s) == 2);
    assert_eq!(votes(&server), 2);
    let screen = koema_comp.read(&mut loja, &world.seen);
    seen_click(&world, &screen, "button", "Denunciar");
    let card = koema_comp.until(&mut loja, &world.seen, "the question", |s| s.find("heading", "Denunciar esta avaliação?").is_some());
    assert!(!names_with(&card, "Com duas denúncias o serviço esconde a avaliação de todos.").is_empty(), "{}", card.dump());
    seen_click(&world, &card, "button", "Cancelar");
    koema_comp.until(&mut loja, &world.seen, "the question gone", |s| s.find("heading", "Denunciar esta avaliação?").is_none());
    assert_eq!(votes(&server), 2);
    let screen = koema_comp.read(&mut loja, &world.seen);
    seen_click(&world, &screen, "button", "Denunciar");
    // the card's own button is the last of the name, after the page's
    let confirm = |s: &seen::Screen| s.all("button").into_iter().rfind(|b| b.name == "Denunciar").filter(|b| b.sensitive).is_some();
    let card = koema_comp.until(&mut loja, &world.seen, "Denunciar within reach", |s| s.find("heading", "Denunciar esta avaliação?").is_some() && confirm(s));
    world.seen.click(card.all("button").into_iter().rfind(|b| b.name == "Denunciar").unwrap());
    koema_comp.until(&mut loja, &world.seen, "the report", |s| s.says("Você denunciou esta avaliação. Obrigado."));
    assert_eq!(votes(&server), 3);
    assert_eq!(server.requests().last().unwrap().path, "/report");
}

fn votes_given(screen: &seen::Screen) -> usize {
    screen.nodes().iter().filter(|n| n.name.starts_with("Você votou nesta avaliação")).count()
}

/// The page, down at the reviews, and the card to write one, in each look and narrow, for a person
/// to look at: `KOEMA_PICTURES=<folder> cargo test -p koema-loja --test with_koema_comp -- --ignored pictures_of_the_reviews`.
#[test]
#[ignore = "pictures"]
fn pictures_of_the_reviews() {
    const PAGE_DOWN: u32 = 109;
    let server = Server::start();
    server.set("GET /ratings", ratings());
    server.set("POST /fetch", many(7));
    server.set("POST /submit", Reply::json(json!({"success": true, "review_id": 41})));
    let looks = [("escuro", pictures::DARK, ""), ("claro", pictures::LIGHT, ""), ("contraste", pictures::DARK, pictures::CONTRAST), ("texto-grande", pictures::DARK, pictures::TEXT_BIG)];
    let mut camera = pictures::camera();
    let (mut koema_comp, mut loja, world) = open("foto-avaliacoes", &setup(&server));
    cantiga(&mut koema_comp, &mut loja, &world);
    koema_comp.until(&mut loja, &world.seen, "the reviews", |s| s.says("Titulo 3"));
    for (name, shell, appearance) in looks {
        pictures::look(&mut koema_comp, &mut loja, &world, shell, appearance);
        pictures::shoot(&mut koema_comp, &mut loja, &mut camera, &format!("avaliacoes-topo-{name}"));
        press(&mut koema_comp, &mut loja, PAGE_DOWN, 8);
        pictures::shoot(&mut koema_comp, &mut loja, &mut camera, &format!("avaliacoes-lista-{name}"));
        press(&mut koema_comp, &mut loja, 104, 8);
    }
    pictures::look(&mut koema_comp, &mut loja, &world, pictures::DARK, "");
    let screen = koema_comp.read(&mut loja, &world.seen);
    seen_click(&world, &screen, "button", "Escrever uma avaliação");
    koema_comp.until(&mut loja, &world.seen, "the card", |s| s.find("toggle button", "1 estrela").is_some_and(|b| b.focused));
    press(&mut koema_comp, &mut loja, TAB, 3);
    koema_comp.type_key(&mut loja, SPACE);
    press(&mut koema_comp, &mut loja, TAB, 2);
    koema_comp.type_text(&mut loja, "otimo e leve");
    koema_comp.type_key(&mut loja, TAB);
    koema_comp.type_text(&mut loja, "abre rapido e nao trava nunca");
    for (name, shell, appearance) in looks {
        pictures::look(&mut koema_comp, &mut loja, &world, shell, appearance);
        pictures::shoot(&mut koema_comp, &mut loja, &mut camera, &format!("avaliacoes-escrever-{name}"));
    }
    koema_comp.type_key(&mut loja, ESC);
    pictures::look(&mut koema_comp, &mut loja, &world, pictures::DARK, "");
    let screen = koema_comp.read(&mut loja, &world.seen);
    seen_click(&world, &screen, "button", "Denunciar");
    koema_comp.until(&mut loja, &world.seen, "the question", |s| s.find("heading", "Denunciar esta avaliação?").is_some());
    for (name, shell, appearance) in looks {
        pictures::look(&mut koema_comp, &mut loja, &world, shell, appearance);
        pictures::shoot(&mut koema_comp, &mut loja, &mut camera, &format!("avaliacoes-denunciar-{name}"));
    }
    // the stars on the cards of the Início and of a category
    koema_comp.type_key(&mut loja, ESC);
    pictures::look(&mut koema_comp, &mut loja, &world, pictures::DARK, "");
    pictures::section(&mut koema_comp, &mut loja, &world, "Início");
    pictures::shoot(&mut koema_comp, &mut loja, &mut camera, "avaliacoes-cartoes-inicio-escuro");
    pictures::look(&mut koema_comp, &mut loja, &world, pictures::LIGHT, "");
    pictures::section(&mut koema_comp, &mut loja, &world, "Áudio e vídeo");
    pictures::shoot(&mut koema_comp, &mut loja, &mut camera, "avaliacoes-cartoes-categoria-claro");
    drop((koema_comp, loja, world));
    let (mut koema_comp, mut loja, world) = open("foto-avaliacoes-estreita", &setup(&server));
    koema_comp.narrow(&mut loja, 600);
    cantiga(&mut koema_comp, &mut loja, &world);
    koema_comp.until(&mut loja, &world.seen, "the reviews", |s| s.says("Titulo 3"));
    press(&mut koema_comp, &mut loja, PAGE_DOWN, 8);
    pictures::shoot(&mut koema_comp, &mut loja, &mut camera, "avaliacoes-lista-estreita");
    let screen = koema_comp.read(&mut loja, &world.seen);
    seen_click(&world, &screen, "button", "Escrever uma avaliação");
    koema_comp.until(&mut loja, &world.seen, "the card", |s| s.find("heading", "Escrever uma avaliação").is_some());
    pictures::shoot(&mut koema_comp, &mut loja, &mut camera, "avaliacoes-escrever-estreita");
}

fn accepted() -> Reply {
    Reply::json(json!({"success": true, "review_id": 41, "msg": "ok"}))
}

/// The page of Cantiga with three reviews, for a service that answers a review and a vote only when let.
fn slow_service(name: &str) -> (Server, KoemaComp, Loja, World) {
    let server = Server::start();
    server.set("GET /ratings", ratings());
    server.set("POST /fetch", many(3));
    for route in ["POST /submit", "POST /upvote"] {
        server.set(route, Reply::Held);
    }
    let (koema_comp, loja, world) = open(name, &setup(&server));
    (server, koema_comp, loja, world)
}

/// An installation starts, and `finish` of the made-up PackageKit makes the page that is open again.
fn something_installs(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World) {
    flatpak::open_card(koema_comp, loja, world, "compilador", "Compilador Fácil");
    flatpak::press(koema_comp, loja, world, "Instalar");
    koema_comp.run_until(loja, "it runs", |_| world.packagekit.as_ref().unwrap().updating());
    koema_comp.chord(loja, &[CTRL, F]);
    for _ in 0.."compilador".len() {
        koema_comp.type_key(loja, BACKSPACE);
    }
}

/// The page is made again while the review is on its way: the new one still says so, and says and tells the answer.
#[test]
fn the_page_made_again_while_a_review_goes_still_says_so_and_then_the_answer() {
    let (server, mut koema_comp, mut loja, world) = slow_service("avaliar-refeita");
    something_installs(&mut koema_comp, &mut loja, &world);
    send_a_review(&mut koema_comp, &mut loja, &world);
    held_and_away(&mut koema_comp, &mut loja, &world, &server, "/submit", false);
    world.packagekit.as_ref().unwrap().finish();
    koema_comp.wait(&mut loja, Duration::from_secs(2));
    let page = koema_comp.read(&mut loja, &world.seen);
    let write = |s: &seen::Screen| s.find("button", "Escrever uma avaliação").unwrap().sensitive;
    assert!(page.says("Enviando a sua avaliação…") && !write(&page), "{}", page.dump());
    let said = world.seen.announcements();
    server.set("POST /submit", accepted());
    let page = koema_comp.until(&mut loja, &world.seen, "the answer", |s| s.says("Obrigado! A sua avaliação foi enviada."));
    assert!(write(&page), "{}", page.dump());
    koema_comp.wait(&mut loja, Duration::from_secs(2));
    assert_eq!(said.take(), ["Obrigado! A sua avaliação foi enviada."]);
}

/// The same for a vote: it is not asked for twice, and the new page says that it was given.
#[test]
fn the_page_made_again_while_a_vote_goes_says_the_answer() {
    let (server, mut koema_comp, mut loja, world) = slow_service("votar-refeita");
    something_installs(&mut koema_comp, &mut loja, &world);
    send_a_vote(&mut koema_comp, &mut loja, &world);
    held_and_away(&mut koema_comp, &mut loja, &world, &server, "/upvote", false);
    world.packagekit.as_ref().unwrap().finish();
    koema_comp.wait(&mut loja, Duration::from_secs(2));
    let page = koema_comp.read(&mut loja, &world.seen);
    assert_eq!(page.all("button").iter().filter(|b| b.name == "Útil" && !b.sensitive).count(), 1, "{}", page.dump());
    let said = world.seen.announcements();
    server.set("POST /upvote", accepted());
    koema_comp.until(&mut loja, &world.seen, "the answer", |s| s.says("Você votou nesta avaliação. Obrigado."));
    koema_comp.wait(&mut loja, Duration::from_secs(2));
    assert_eq!(said.take(), ["Você votou nesta avaliação. Obrigado."]);
}

/// Who left the page finds the answer there on coming back.
#[test]
fn the_answer_to_a_review_that_came_with_the_person_elsewhere_is_there_on_coming_back() {
    let (server, mut koema_comp, mut loja, world) = slow_service("avaliar-volta");
    send_a_review(&mut koema_comp, &mut loja, &world);
    held_and_away(&mut koema_comp, &mut loja, &world, &server, "/submit", false);
    pictures::section(&mut koema_comp, &mut loja, &world, "Configurações");
    server.set("POST /submit", accepted());
    koema_comp.wait(&mut loja, Duration::from_secs(2));
    koema_comp.chord(&mut loja, &[CTRL, F]);
    for _ in 0.."cantiga".len() {
        koema_comp.type_key(&mut loja, BACKSPACE);
    }
    cantiga(&mut koema_comp, &mut loja, &world);
    koema_comp.until(&mut loja, &world.seen, "the answer", |s| s.says("Obrigado! A sua avaliação foi enviada."));
}

/// After the first, a vote goes at once: the keyboard stays in the review while it goes and after the answer, and is
/// never on nothing.
#[test]
fn a_vote_that_goes_at_once_leaves_the_keyboard_in_its_review() {
    for (case, answer) in [("sim", accepted()), ("nao", Reply::json(json!({"success": false, "msg": "no"})))] {
        let (server, mut koema_comp, mut loja, world) = slow_service(&format!("votar-de-novo-{case}"));
        server.set("POST /upvote", accepted());
        send_a_vote(&mut koema_comp, &mut loja, &world);
        koema_comp.until(&mut loja, &world.seen, "voted", |s| s.says("Você votou nesta avaliação. Obrigado."));
        koema_comp.wait(&mut loja, Duration::from_millis(1500));
        server.set("POST /upvote", Reply::Held);
        flatpak::focus(&mut koema_comp, &mut loja, &world, "button", "Útil");
        koema_comp.type_key(&mut loja, ENTER);
        koema_comp.wait(&mut loja, Duration::from_secs(1));
        let on = focused(&koema_comp.read(&mut loja, &world.seen));
        assert!(on == "group Longo" || on.starts_with("group Titulo "), "{case}: on its way: «{on}»");
        server.set("POST /upvote", answer);
        koema_comp.wait(&mut loja, Duration::from_secs(2));
        assert_eq!(focused(&koema_comp.read(&mut loja, &world.seen)), on, "{case}: answered");
    }
}

/// "Ler tudo" goes once pressed: the keyboard stays in the review, and Tab goes on from there.
#[test]
fn ler_tudo_leaves_the_keyboard_in_the_review() {
    let (_server, mut koema_comp, mut loja, world) = slow_service("ler-tudo");
    cantiga(&mut koema_comp, &mut loja, &world);
    koema_comp.until(&mut loja, &world.seen, "the reviews", |s| s.says("Titulo 3"));
    flatpak::focus(&mut koema_comp, &mut loja, &world, "button", "Ler tudo");
    koema_comp.type_key(&mut loja, ENTER);
    let page = koema_comp.until(&mut loja, &world.seen, "the button goes", |s| s.find("button", "Ler tudo").is_none());
    assert_eq!(focused(&page), "group Longo");
    koema_comp.type_key(&mut loja, TAB);
    koema_comp.wait(&mut loja, Duration::from_millis(500));
    assert_eq!(focused(&koema_comp.read(&mut loja, &world.seen)), "button Útil");
}

/// Who stayed on the page hears that it was refused, and the keyboard is not moved.
#[test]
fn a_refusal_is_heard_and_leaves_the_keyboard_where_it_is() {
    type Send = fn(&mut KoemaComp, &mut Loja, &World);
    let refused = "O serviço recusou: no";
    for (path, send, words) in [("/submit", send_a_review as Send, format!("Não foi enviada. {refused} O que você escreveu continua guardado: toque em Escrever uma avaliação para tentar de novo.")), ("/upvote", send_a_vote, refused.to_owned())] {
        let (server, mut koema_comp, mut loja, world) = slow_service(&format!("recusa-{}", &path[1..]));
        send(&mut koema_comp, &mut loja, &world);
        held_and_away(&mut koema_comp, &mut loja, &world, &server, path, false);
        let (said, before) = (world.seen.announcements(), focused(&koema_comp.read(&mut loja, &world.seen)));
        server.set(&format!("POST {path}"), Reply::json(json!({"success": false, "msg": "no"})));
        koema_comp.wait(&mut loja, Duration::from_millis(2500));
        assert_eq!((said.take(), focused(&koema_comp.read(&mut loja, &world.seen))), (vec![words], before), "{path}");
    }
}

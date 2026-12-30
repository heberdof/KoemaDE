//! The keyboard is seen wherever it stops: pages that between them have every kind of control are
//! walked with Tab, and at each stop the picture must show a ring. A line has none of its own when a
//! control in it has the keyboard, so a control with no ring would have no sign at all.

use super::polish_pictures::{STILL, put_on};
use super::ring::{AROUND, Place, a_ring, apart, cut};
use super::*;

/// A control the keyboard was on, and what was drawn there then.
struct Stop {
    what: String,
    place: Place,
    with: Vec<[u8; 3]>,
}

/// What a walk found.
#[derive(Default)]
struct Walked {
    stops: Vec<String>,
    wrong: Vec<String>,
}

/// Walks the page shown with Tab until the keyboard is back where it began. A stop is compared with
/// what is drawn there once the keyboard is away from it. A press that leaves the keyboard on
/// nothing the tree has is wrong too: a screen reader would have nothing to say. A second ring farther
/// than [`AROUND`] from the control on every side is not seen here: that a line has none of its own is
/// what `the_keyboard_on_a_control_does_not_ring_its_line` reads.
fn walk(koema_comp: &mut KoemaComp, painel: &mut Painel, seen: &Seen, screen: &mut camera::Screen) -> Walked {
    let width = koema_comp.outputs[0].current_mode().unwrap().size.w as usize;
    let mut walked = Walked::default();
    let mut known: Vec<(String, Place)> = Vec::new();
    let mut waiting: Vec<Stop> = Vec::new();
    // where the keyboard was before the last Tab
    let mut was = None;
    let on = |node: &&seen::Node| node.focused && node.role != "window";
    let at = |page: &seen::Screen| page.nodes().iter().rfind(on).map(|node| (node.name.clone(), seen.extents(node)));
    for _ in 0..120 {
        koema_comp.until_still(painel, Duration::from_millis(300), Duration::from_secs(5));
        let mut page = koema_comp.read(painel, seen);
        // a picture drawn meanwhile, as a caret's blink, is no proof that Tab was taken: the next one
        // would be pressed before it, and a stop skipped
        let taken = Instant::now() + Duration::from_secs(20);
        while was.is_some() && at(&page) == was && Instant::now() < taken {
            koema_comp.wait(painel, Duration::from_millis(200));
            page = koema_comp.read(painel, seen);
        }
        was = at(&page);
        let rgba = screen.frame(&mut koema_comp.state, true);
        if let Some(node) = page.nodes().iter().rfind(on) {
            let what = format!(
                "{} {:?}{}",
                node.role,
                node.name,
                if node.chosen { ", chosen" } else { "" }
            );
            let (x, y, w, h) = seen.extents(node);
            // the pages' own list has less around it than a page has
            let inset = if x < 100 { (16, 16) } else { (48, 47) };
            let (x, y) = koema_comp.on_screen((inset.0 + x, inset.1 + y));
            let place = (x as i32, y as i32, w, h);
            waiting.retain(|stop| {
                if !apart(stop.place, place) {
                    return true;
                }
                let without = cut(&rgba, width, stop.place);
                // the row of the page shown has a bar of the ring's own colour at its left
                let sides = if stop.place.0 < 100
                    && stop.what.starts_with("list item")
                    && stop.what.ends_with(", chosen")
                {
                    3
                } else {
                    4
                };
                let across = (stop.place.2 + 2 * AROUND) as usize;
                if let Err(why) = a_ring(&stop.with, &without, across, sides) {
                    walked.wrong.push(format!("{}: {why}", stop.what));
                }
                false
            });
            let stop = (what.clone(), place);
            if known.first() == Some(&stop) && waiting.is_empty() {
                return walked;
            }
            if !known.contains(&stop) {
                known.push(stop);
                walked.stops.push(what.clone());
                let with = cut(&rgba, width, place);
                waiting.push(Stop { what, place, with });
            }
        } else {
            let after = walked.stops.last();
            walked
                .wrong
                .push(format!("after {after:?} nothing has the keyboard"));
        }
        let before = koema_comp.painel_pictures();
        koema_comp.type_key(painel, TAB);
        koema_comp.until_drawn(painel, before, Duration::from_secs(3));
    }
    panic!("the keyboard never came back: {:#?}", walked.stops);
}

/// Joao under the Controle parental, so that its page shows all it has.
fn limit_joao(fake: &FakeAccounts) {
    let (accounts, joao) = with_parental(fake);
    let mut limits = koema_shell::accounts::parental::Limits::default();
    limits.set_age(Some(10));
    let oars: std::collections::HashMap<String, String> = limits.oars.clone().into_iter().collect();
    accounts.set_parental_elsewhere(
        joao,
        "OarsFilter",
        glib::variant::ToVariant::to_variant(&("oars-1.1", oars)),
    );
}

/// The pages walked, by what the search finds in each, and stops each must have: of every kind of
/// control it is walked for, so that a page that comes up without them fails.
const PAGES: [(&str, &[&str]); 7] = [
    (
        "alternador de areas",
        &[
            "switch \"Alternador de Áreas de Trabalho\"",
            "toggle button \"Ao centro\", chosen",
            "toggle button \"À esquerda\"",
            "button \"Voltar ao padrão",
        ],
    ),
    (
        "cor do fundo",
        &["button \"Cor do fundo\"", "toggle button \"Preencher\""],
    ),
    (
        "temas",
        &["toggle button \"Koema Escuro\"", "toggle button \"Koema Claro\""],
    ),
    (
        "layouts do teclado",
        &[
            "slider \"Atraso da repetição\"",
            "text box \"Campo",
            "search box \"Buscar para",
        ],
    ),
    (
        "layout padrao",
        &[
            "grid cell \"BSP\", chosen",
            "grid cell \"Colunas\"",
            "slider \"Margem\"",
            "switch \"Foco segue o mouse\"",
            "button \"Borda da janela em foco\"",
        ],
    ),
    (
        "ilha",
        &[
            "list item \"Controle do Tiling: Esquerda",
            "toggle button \"Opções: Título da janela ativa\", chosen",
            "spin button \"Letras do título\"",
            "switch \"Mídia\"",
            "text box \"Nome da barra\"",
            "toggle button \"Pelo conteúdo\", chosen",
            "checkbox ",
        ],
    ),
    (
        "usuarios",
        &[
            "text box \"Nome\"",
            "switch \"Controle parental (joao)\", chosen",
            "search box \"Buscar aplicativos (joao)\"",
            "switch \"Bloquear Navegador\"",
        ],
    ),
];

/// [`walk`]s the pages in the look `look`, on a monitor as tall as they are, so that none scrolls.
fn the_keyboard_is_seen_at_every_stop(name: &str, look: (&str, &str, &str)) {
    let (mut koema_comp, mut painel, folder, seen, fake) = open_contas_with(name, true, true, true, ("", ""));
    let config = folder.join("config/koema");
    std::fs::write(config.join("island.toml"), ILHA_OPCOES).unwrap();
    limit_joao(&fake);
    koema_comp.chord(&mut painel, &[ALT, UP]);
    koema_comp.settle(&mut painel, "Alt+Up maximises", |k| {
        (k.state.focused_window()).is_some_and(|window| window.is_maximized())
    });
    let output = koema_comp.outputs[0].clone();
    koema_comp.state.resize_output(&output, (1400, 5000).into());
    koema_comp.settle(&mut painel, "the window as tall as the monitor", |k| {
        (k.state.space.elements().next()).is_some_and(|window| window.geometry().size.h > 4000)
    });
    let mut screen = camera::Screen::new(&output);
    put_on(&mut koema_comp, &mut painel, &config, look, "");
    let large = look.0 == LOOKS[2].0;
    let mut wrong = Vec::new();
    for (search, has) in PAGES {
        koema_comp.go(&mut painel, &seen, search);
        match search {
            // changed, the option has the button that puts it back
            "alternador de areas" => {
                koema_comp.type_key(&mut painel, SPACE);
                koema_comp.until(&mut painel, &seen, "the switch turned", |page| {
                    page.nodes().iter().any(|node| node.name.starts_with("Voltar ao padrão"))
                });
            }
            "ilha" => {
                for gear in ["Opções: Título da janela ativa", "Opções: Controle do Tiling"] {
                    let page = koema_comp.until(&mut painel, &seen, gear, |page| {
                        page.find("toggle button", gear).is_some()
                    });
                    seen.click(page.find("toggle button", gear).unwrap());
                    koema_comp.until(&mut painel, &seen, "the gear open", |page| {
                        page.find("toggle button", gear).is_some_and(|node| node.chosen)
                    });
                }
                koema_comp.until(&mut painel, &seen, "the options of the first gear", |page| {
                    page.find("spin button", "Letras do título").is_some()
                });
            }
            // with the text this large the list of apps scrolls by itself between two stops: one app is left
            "usuarios" if large => {
                koema_comp.tab_to(&mut painel, &seen, "search box", "Buscar aplicativos (joao)");
                koema_comp.type_text(&mut painel, "nav");
                koema_comp.until(&mut painel, &seen, "one app", |page| {
                    page.find("switch", "Bloquear Calculadora").is_none()
                        && page.find("switch", "Bloquear Navegador").is_some()
                });
            }
            _ => {}
        }
        // the highlight of the search is over
        koema_comp.until_still(&mut painel, STILL, Duration::from_secs(10));
        let walked = walk(&mut koema_comp, &mut painel, &seen, &mut screen);
        println!("{search}: {:#?}", walked.stops);
        for has in has {
            if !walked.stops.iter().any(|stop| stop.starts_with(has)) {
                wrong.push(format!(
                    "{search}: the keyboard never came to {has} (renamed? update PAGES)"
                ));
            }
        }
        wrong.extend((walked.wrong.into_iter()).map(|stop| format!("{search}: {stop}")));
    }
    assert!(wrong.is_empty(), "{}: {wrong:#?}", look.0);
}

#[test]
fn the_keyboard_is_seen_at_every_stop_in_koema_escuro() {
    the_keyboard_is_seen_at_every_stop("pa-aneis-escuro", LOOKS[0]);
}

#[test]
fn the_keyboard_is_seen_at_every_stop_in_koema_claro() {
    the_keyboard_is_seen_at_every_stop("pa-aneis-claro", LOOKS[1]);
}

#[test]
fn the_keyboard_is_seen_at_every_stop_in_large_text() {
    the_keyboard_is_seen_at_every_stop("pa-aneis-grande", LOOKS[2]);
}

#[test]
fn the_keyboard_is_seen_at_every_stop_in_high_contrast() {
    the_keyboard_is_seen_at_every_stop("pa-aneis-contraste", LOOKS[3]);
}

#[test]
fn the_keyboard_is_seen_at_every_stop_in_light_high_contrast() {
    let look = ("alto-contraste-claro", LOOKS[3].1, LOOKS[1].2);
    the_keyboard_is_seen_at_every_stop("pa-aneis-contraste-claro", look);
}

/// With no app found, what holds the list of apps is no stop of the keyboard: it is empty, it has no
/// ring and no name.
#[test]
fn a_search_that_finds_no_app_leaves_nothing_empty_for_the_keyboard() {
    let (mut koema_comp, mut painel, _, seen, fake) =
        open_contas_with("pa-sem-app", true, true, true, ("", ""));
    limit_joao(&fake);
    koema_comp.parental(&mut painel, &seen);
    let (search, next) = ("Buscar aplicativos (joao)", "Controle parental (ana)");
    koema_comp.tab_to(&mut painel, &seen, "search box", search);
    koema_comp.type_text(&mut painel, "zzz");
    koema_comp.until(&mut painel, &seen, "no app", |page| {
        page.find("switch", "Bloquear Navegador").is_none()
    });
    koema_comp.type_key(&mut painel, TAB);
    let page = koema_comp.until(&mut painel, &seen, "the keyboard off the search", |page| {
        page.find("search box", search)
            .is_some_and(|search| !search.focused)
    });
    assert!(
        page.find("switch", next).is_some_and(|next| next.focused),
        "{}",
        page.dump()
    );
    // and with one found again it is reached
    koema_comp.back_to(&mut painel, &seen, "search box", search);
    koema_comp.chord(&mut painel, &[CTRL, A]);
    koema_comp.type_text(&mut painel, "nav");
    koema_comp.until(&mut painel, &seen, "the app", |page| {
        page.find("switch", "Bloquear Navegador").is_some()
    });
    koema_comp.tab_to(&mut painel, &seen, "switch", "Bloquear Navegador");
}

/// The list follows the apps of the machine with the page open: the search finds one just installed, the
/// keyboard stays where it is, and goes to the search when the app it is on is removed.
#[test]
fn an_app_installed_or_removed_with_the_page_open_comes_to_the_list_or_leaves_it() {
    let (mut koema_comp, mut painel, folder, seen, fake) =
        open_contas_with("pa-instala", true, true, true, ("", ""));
    limit_joao(&fake);
    koema_comp.parental(&mut painel, &seen);
    let app = folder.join("data/applications/org.example.Novo.desktop");
    koema_comp.tab_to(&mut painel, &seen, "switch", "Bloquear Navegador");
    std::fs::write(&app, "[Desktop Entry]\nType=Application\nName=Aplicativo Novo\nExec=true\n").unwrap();
    let page = koema_comp.until(&mut painel, &seen, "the new app", |page| {
        page.find("switch", "Bloquear Aplicativo Novo").is_some()
    });
    assert!(page.find("switch", "Bloquear Navegador").unwrap().focused, "{}", page.dump());
    koema_comp.back_to(&mut painel, &seen, "search box", "Buscar aplicativos (joao)");
    koema_comp.type_text(&mut painel, "novo");
    koema_comp.until(&mut painel, &seen, "the new app alone", |page| {
        page.find("switch", "Bloquear Aplicativo Novo").is_some() && page.find("switch", "Bloquear Navegador").is_none()
    });
    koema_comp.tab_to(&mut painel, &seen, "switch", "Bloquear Aplicativo Novo");
    std::fs::remove_file(&app).unwrap();
    koema_comp.until(&mut painel, &seen, "no app, and the keyboard on the search", |page| {
        page.says("Nenhum aplicativo encontrado")
            && page.find("switch", "Bloquear Aplicativo Novo").is_none()
            && page.find("search box", "Buscar aplicativos (joao)").is_some_and(|search| search.focused)
    });
}

/// A search that finds no app says so in the place of the list, and has the screen reader say it: once
/// for as long as nothing is found, and again the next time.
#[test]
fn a_search_that_finds_no_app_says_so_on_the_screen_and_to_the_reader() {
    const NOTHING: &str = "Nenhum aplicativo encontrado";
    let (mut koema_comp, mut painel, _, seen, fake) =
        open_contas_with("pa-sem-app-diz", true, true, true, ("", ""));
    limit_joao(&fake);
    // the section of ana, open too, is what the page scrolls through under this one
    let (accounts, joao) = with_parental(&fake);
    accounts.set_parental_elsewhere(joao + 1, "AllowUserInstallation", glib::variant::ToVariant::to_variant(&false));
    let page = koema_comp.parental(&mut painel, &seen);
    assert!(!page.says(NOTHING), "{}", page.dump());
    koema_comp.tab_to(&mut painel, &seen, "search box", "Buscar aplicativos (joao)");
    // the search at the bottom edge of the page, with no room under it
    let place = |koema_comp: &mut KoemaComp, painel: &mut Painel, of: &dyn Fn(&seen::Node) -> bool| {
        let page = koema_comp.read(painel, &seen);
        let (_, y, _, height) = seen.extents(page.nodes().iter().find(|node| of(node)).unwrap());
        (y, y + height)
    };
    // the places leave out the title of the window and the page's own space, 45 in all: with them the
    // page is in sight from -12 to the window's height less 45
    let bottom = |koema_comp: &mut KoemaComp, painel: &mut Painel| {
        place(koema_comp, painel, &|node| node.role == "window").1 - 45
    };
    let window = bottom(&mut koema_comp, &mut painel);
    let focused = |node: &seen::Node| node.role == "search box" && node.focused;
    for _ in 0..40 {
        if place(&mut koema_comp, &mut painel, &focused).1 > window - 20 {
            break;
        }
        scroll_a_little_up(&mut koema_comp, &mut painel);
    }
    let (top, end) = place(&mut koema_comp, &mut painel, &focused);
    assert!(top < window && end > window - 20, "the search from {top} to {end}, the window {window}");
    let said = seen.announcements();
    // the sentence with the room the line has under it, and the search it answers
    let in_sight = |koema_comp: &mut KoemaComp, painel: &mut Painel| {
        let window = bottom(koema_comp, painel);
        let (_, end) = place(koema_comp, painel, &|node| node.name == NOTHING);
        assert!(end <= window - 8, "the sentence ends at {end}, the page at {window}");
        let (top, _) = place(koema_comp, painel, &focused);
        assert!(top >= 0, "the search is out of sight, at {top}");
    };
    let mut heard = Vec::new();
    // two letters more, and nothing still: not said again
    for text in ["zzz", "zz"] {
        koema_comp.type_text(&mut painel, text);
        koema_comp.until(&mut painel, &seen, "nothing found", |page| page.says(NOTHING));
        koema_comp.wait(&mut painel, Duration::from_millis(700));
        heard.extend(said.take());
        in_sight(&mut koema_comp, &mut painel);
    }
    assert_eq!(heard, [NOTHING]);
    // cleared, every app is back and nothing is said
    koema_comp.chord(&mut painel, &[CTRL, A]);
    koema_comp.type_key(&mut painel, BACKSPACE);
    koema_comp.until(&mut painel, &seen, "every app and no sentence", |page| {
        ["Bloquear Calculadora", "Bloquear Navegador"].iter().all(|app| page.find("switch", app).is_some())
            && !page.says(NOTHING)
    });
    koema_comp.wait(&mut painel, Duration::from_millis(700));
    assert_eq!(said.take(), Vec::<String>::new());
    // the search scrolled away above the page, low so that there is enough under it, and typed in still
    koema_comp.narrow(&mut painel);
    let output = koema_comp.outputs[0].clone();
    koema_comp.state.resize_output(&output, (700, 700).into());
    koema_comp.settle(&mut painel, "the window as low as the monitor", |k| {
        (k.state.space.elements().next()).is_some_and(|window| window.geometry().size.h <= 700)
    });
    koema_comp.scroll_by(&mut painel, 60);
    let (_, end) = place(&mut koema_comp, &mut painel, &focused);
    assert!(end < -12, "the search is still in sight, to {end}");
    koema_comp.type_text(&mut painel, "zzz");
    koema_comp.until(&mut painel, &seen, "nothing found, the search away", |page| page.says(NOTHING));
    koema_comp.wait(&mut painel, Duration::from_millis(700));
    assert_eq!(said.take(), [NOTHING]);
    in_sight(&mut koema_comp, &mut painel);
    koema_comp.chord(&mut painel, &[CTRL, A]);
    koema_comp.type_text(&mut painel, "nav");
    koema_comp.until(&mut painel, &seen, "the app and no sentence", |page| {
        page.find("switch", "Bloquear Navegador").is_some() && !page.says(NOTHING)
    });
    assert_eq!(said.take(), Vec::<String>::new());
    koema_comp.type_text(&mut painel, "zzz");
    koema_comp.until(&mut painel, &seen, "nothing found again", |page| page.says(NOTHING));
    koema_comp.wait(&mut painel, Duration::from_millis(700));
    assert_eq!(said.take(), [NOTHING]);
}

/// A screen reader has something to say at every stop of the page with the Controle parental, and an
/// app is one stop, its switch, going forward and going back.
#[test]
fn every_stop_of_the_parental_page_has_a_name_and_an_app_is_one_stop() {
    let (mut koema_comp, mut painel, _, seen, fake) =
        open_contas_with("pa-nomes", true, true, true, ("", ""));
    limit_joao(&fake);
    koema_comp.parental(&mut painel, &seen);
    let first = "search box \"Buscar aplicativos (joao)\"";
    for (chord, apps) in [
        (&[TAB][..], ["Calculadora", "Jogo de Dados", "Navegador"]),
        (&[SHIFT, TAB][..], ["Navegador", "Jogo de Dados", "Calculadora"]),
    ] {
        koema_comp.tab_to(&mut painel, &seen, "search box", "Buscar aplicativos (joao)");
        let mut stops = vec![first.to_owned()];
        loop {
            assert!(stops.len() < 120, "the keyboard never came back: {stops:#?}");
            koema_comp.chord(&mut painel, chord);
            koema_comp.until_still(&mut painel, Duration::from_millis(300), Duration::from_secs(5));
            let page = koema_comp.read(&mut painel, &seen);
            let on = (page.nodes().iter()).rfind(|node| node.focused && node.role != "window");
            let stop = on.map_or("nothing \"\"".to_owned(), |node| {
                format!("{} {:?}", node.role, node.name)
            });
            if stop == first {
                break;
            }
            stops.push(stop);
        }
        println!("{chord:?}: {stops:#?}");
        let nameless: Vec<_> = stops
            .iter()
            .enumerate()
            .filter(|(_, stop)| stop.ends_with(" \"\""))
            .collect();
        assert!(nameless.is_empty(), "{chord:?}: {nameless:?} of {stops:#?}");
        let wanted = apps.map(|app| format!("switch \"Bloquear {app}\""));
        assert!(
            stops.windows(3).any(|three| three == wanted),
            "{chord:?}: {stops:#?}"
        );
    }
}

/// The keyboard on the last app of the list, at the edge of what is in sight: the page and the list
/// bring its line whole, so its ring is not cut.
#[test]
fn the_ring_of_an_app_at_the_edge_of_the_page_is_whole() {
    let (mut koema_comp, mut painel, _, seen, fake) =
        open_contas_with("pa-borda", true, true, true, ("", ""));
    limit_joao(&fake);
    koema_comp.parental(&mut painel, &seen);
    let output = koema_comp.outputs[0].clone();
    let width = output.current_mode().unwrap().size.w as usize;
    let mut screen = camera::Screen::new(&output);
    koema_comp.tab_to(&mut painel, &seen, "switch", "Bloquear Navegador");
    koema_comp.until_still(&mut painel, STILL, Duration::from_secs(10));
    let with = screen.frame(&mut koema_comp.state, true);
    // the line above is in sight already: nothing scrolls, and only the two rings change
    koema_comp.back_to(&mut painel, &seen, "switch", "Bloquear Jogo de Dados");
    koema_comp.until_still(&mut painel, STILL, Duration::from_secs(10));
    let without = screen.frame(&mut koema_comp.state, true);
    let changed = changed(&koema_comp, &with, &without, width);
    let (left, right) = (
        changed.iter().map(|at| at.0).min().unwrap(),
        changed.iter().map(|at| at.0).max().unwrap(),
    );
    let bottom = changed.iter().map(|at| at.1).max().unwrap();
    // the lower ring, 34 high: the other's end is 42 above its own
    let place = (
        left + AROUND,
        bottom - 38 + AROUND,
        right - left + 1 - 2 * AROUND,
        39 - 2 * AROUND,
    );
    let (with, without) = (cut(&with, width, place), cut(&without, width, place));
    a_ring(&with, &without, (right - left + 1) as usize, 4).unwrap();
}

/// A touchpad's small step up, over the page.
fn scroll_a_little_up(koema_comp: &mut KoemaComp, painel: &mut Painel) {
    use smithay::{
        backend::input::{Axis, AxisSource},
        input::pointer::AxisFrame,
    };
    let at = koema_comp.on_screen((600, 500));
    let time = koema_comp.time();
    koema_comp.state.pointer_motion(at.into(), time);
    let time = koema_comp.time();
    let frame = AxisFrame::new(time)
        .source(AxisSource::Wheel)
        .value(Axis::Vertical, -1.0)
        .v120(Axis::Vertical, -8);
    koema_comp.state.pointer_axis(frame);
    koema_comp.wait(painel, Duration::from_millis(200));
}

/// The pixels of the monitor that are not the same in the two pictures, without the window's right edge: the
/// bar of the page is drawn there after a scroll and goes by itself seconds later, between them or not.
fn changed(koema_comp: &KoemaComp, with: &[u8], without: &[u8], width: usize) -> Vec<(i32, i32)> {
    let window = koema_comp.state.space.elements().next().unwrap();
    let window = koema_comp.state.space.element_geometry(window).unwrap();
    let edge = window.loc.x + window.size.w - 24;
    (with.chunks(4).zip(without.chunks(4)).enumerate())
        .filter(|(_, (a, b))| a != b)
        .map(|(at, _)| ((at % width) as i32, (at / width) as i32))
        .filter(|at| at.0 < edge)
        .collect()
}

/// How far the window's places of the tree are from the monitor's for the switch of `app`, which has
/// the keyboard: read from its ring, which goes when the keyboard goes to `other`.
fn found_by_its_ring(
    koema_comp: &mut KoemaComp,
    painel: &mut Painel,
    seen: &Seen,
    screen: &mut camera::Screen,
    app: &str,
) -> (i32, i32) {
    let width = koema_comp.outputs[0].current_mode().unwrap().size.w as usize;
    let page = koema_comp.read(painel, seen);
    let (x, y, w, h) = seen.extents(page.find("switch", app).unwrap());
    let with = screen.frame(&mut koema_comp.state, true);
    koema_comp.back_to(painel, seen, "switch", "Bloquear Jogo de Dados");
    koema_comp.until_still(painel, STILL, Duration::from_secs(10));
    let without = screen.frame(&mut koema_comp.state, true);
    let changed = changed(koema_comp, &with, &without, width);
    let right = changed.iter().map(|at| at.0).max().unwrap();
    let bottom = changed.iter().map(|at| at.1).max().unwrap();
    // the ring is 4 out of the control
    (right - 4 - (x + w - 1), bottom - 4 - (y + h - 1))
}

/// The page was scrolled away from the app with the keyboard: coming back to the window leaves the
/// page where it was.
#[test]
fn coming_back_to_the_window_does_not_scroll_the_page() {
    let (mut koema_comp, mut painel, _, seen, fake) =
        open_contas_with("pa-volta", true, true, true, ("", ""));
    limit_joao(&fake);
    koema_comp.parental(&mut painel, &seen);
    koema_comp.tab_to(&mut painel, &seen, "switch", "Bloquear Navegador");
    koema_comp.until_still(&mut painel, STILL, Duration::from_secs(10));
    let place = |k: &mut KoemaComp, painel: &mut Painel| {
        let page = k.read(painel, &seen);
        seen.extents(page.find("switch", "Bloquear Navegador").unwrap())
    };
    let at_the_app = place(&mut koema_comp, &mut painel);
    koema_comp.scroll_by(&mut painel, -5);
    koema_comp.until_still(&mut painel, STILL, Duration::from_secs(10));
    let away = place(&mut koema_comp, &mut painel);
    assert_ne!(at_the_app.1, away.1, "the wheel scrolled the page");
    let window = koema_comp.state.space.elements().next().unwrap().clone();
    koema_comp.state.minimize_window(&window);
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    koema_comp.state.unminimize_window(&window);
    koema_comp.settle(&mut painel, "the window with the keyboard again", |k| {
        k.state.focused_window().as_ref() == Some(&window)
    });
    koema_comp.until_still(&mut painel, STILL, Duration::from_secs(10));
    assert_eq!(
        place(&mut koema_comp, &mut painel),
        away,
        "the page scrolled by itself"
    );
    // left for another control and come back to, the app is brought into sight as before
    koema_comp.back_to(&mut painel, &seen, "switch", "Bloquear Jogo de Dados");
    koema_comp.scroll_by(&mut painel, -5);
    koema_comp.tab_to(&mut painel, &seen, "switch", "Bloquear Navegador");
    koema_comp.until_still(&mut painel, STILL, Duration::from_secs(10));
    assert_eq!(place(&mut koema_comp, &mut painel), at_the_app);
}

/// A switch half under the page's edge, clicked: the page is still while the button is down, and the
/// click is the switch's.
#[test]
fn a_click_on_an_app_half_in_sight_does_not_move_it_from_under_the_pointer() {
    let (mut koema_comp, mut painel, _, seen, fake) =
        open_contas_with("pa-clique", true, true, true, ("", ""));
    limit_joao(&fake);
    koema_comp.parental(&mut painel, &seen);
    let mut screen = camera::Screen::new(&koema_comp.outputs[0].clone());
    let app = "Bloquear Navegador";
    koema_comp.tab_to(&mut painel, &seen, "switch", app);
    koema_comp.until_still(&mut painel, STILL, Duration::from_secs(10));
    let from_tree = found_by_its_ring(&mut koema_comp, &mut painel, &seen, &mut screen, app);
    let place = |k: &mut KoemaComp, painel: &mut Painel| {
        let page = k.read(painel, &seen);
        let (x, y, w, h) = seen.extents(page.find("switch", app).unwrap());
        (from_tree.0 + x + w / 2, from_tree.1 + y + h / 2)
    };
    let window = koema_comp.state.space.elements().next().unwrap().clone();
    let end = koema_comp.state.space.element_geometry(&window).unwrap();
    let end = end.loc.y + end.size.h;
    // the switch is 26 high: its middle a few pixels above the edge
    for _ in 0..60 {
        if place(&mut koema_comp, &mut painel).1 >= end - 9 {
            break;
        }
        scroll_a_little_up(&mut koema_comp, &mut painel);
    }
    koema_comp.until_still(&mut painel, STILL, Duration::from_secs(10));
    let at = place(&mut koema_comp, &mut painel);
    assert!(
        (end - 9..end).contains(&at.1),
        "the switch at {at:?}, the edge at {end}"
    );
    let time = koema_comp.time();
    (koema_comp.state).pointer_motion((f64::from(at.0), f64::from(at.1)).into(), time);
    koema_comp.wait(&mut painel, Duration::from_millis(100));
    let time = koema_comp.time();
    koema_comp
        .state
        .pointer_button(BTN_LEFT, ButtonState::Pressed, time);
    koema_comp.wait(&mut painel, Duration::from_millis(500));
    let held = place(&mut koema_comp, &mut painel);
    let time = koema_comp.time();
    koema_comp
        .state
        .pointer_button(BTN_LEFT, ButtonState::Released, time);
    koema_comp.wait(&mut painel, Duration::from_millis(800));
    let page = koema_comp.read(&mut painel, &seen);
    let after = place(&mut koema_comp, &mut painel);
    println!("edge {end}, the switch at {at:?}, held {held:?}, after {after:?}");
    assert!(
        page.find("switch", app).unwrap().chosen,
        "the click was lost: {at:?}, then {held:?}"
    );
    assert_eq!(held, at, "the page moved with the button down");
}

/// Up and Down go from an app to the next, and at the ends of the list out of it.
#[test]
fn the_arrows_go_through_the_apps_and_out_of_the_list() {
    let (mut koema_comp, mut painel, _, seen, fake) =
        open_contas_with("pa-setas", true, true, true, ("", ""));
    limit_joao(&fake);
    koema_comp.parental(&mut painel, &seen);
    let search = "Buscar aplicativos (joao)";
    koema_comp.tab_to(&mut painel, &seen, "search box", search);
    koema_comp.tab_to(&mut painel, &seen, "switch", "Bloquear Calculadora");
    for (key, role, name) in [
        (DOWN, "switch", "Bloquear Jogo de Dados"),
        (DOWN, "switch", "Bloquear Navegador"),
        (DOWN, "switch", "Controle parental (ana)"),
        (UP, "switch", "Bloquear Navegador"),
        (UP, "switch", "Bloquear Jogo de Dados"),
        (UP, "switch", "Bloquear Calculadora"),
        (UP, "search box", search),
    ] {
        koema_comp.type_key(&mut painel, key);
        koema_comp.until(&mut painel, &seen, name, |page| {
            page.find(role, name).is_some_and(|node| node.focused)
        });
    }
}

/// Pictures of the switch of the apps with no rating and of what it says: in Portuguese in the four looks,
/// and with the text at 1.5 in the other two languages. Run with the folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_switch_of_the_apps_with_no_rating() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let titles = [
        ("pt", "Mostrar aplicativos sem classificação"),
        ("en", "Show apps with no rating"),
        ("es", "Mostrar aplicaciones sin clasificación"),
    ];
    for (look, accessibility, theme) in LOOKS {
        for (language, title) in titles {
            if language != "pt" && look != "texto-grande" {
                continue;
            }
            let name = format!("fotos-classificacao-{look}-{language}");
            let (mut koema_comp, mut painel, _, seen, fake) = open_contas_with(&name, true, true, true, (accessibility, theme));
            limit_joao(&fake);
            koema_comp.chord(&mut painel, &[CTRL, F]);
            koema_comp.type_text(&mut painel, if language == "en" { "users" } else { "usuarios" });
            koema_comp.wait(&mut painel, Duration::from_secs(2));
            koema_comp.type_key(&mut painel, ENTER);
            let output = koema_comp.outputs[0].clone();
            // down the page until the line is whole in the window
            for _ in 0..60 {
                let page = koema_comp.until(&mut painel, &seen, title, |page| page.says(title));
                let line = page.nodes().iter().find(|node| node.name == title).unwrap();
                if (100..500).contains(&seen.extents(line).1) {
                    break;
                }
                koema_comp.scroll_by(&mut painel, 1);
            }
            koema_comp.wait(&mut painel, Duration::from_millis(600));
            camera.take(&mut koema_comp.state, &output, &name);
        }
    }
}

/// Home, End, Page Up and Page Down move the focus in a long list of apps: End and Tab leave it.
#[test]
fn a_long_list_of_apps_is_skipped_with_the_keyboard() {
    const PAGE_UP: u32 = 104;
    const PAGE_DOWN: u32 = 109;
    let (mut koema_comp, mut painel, _, seen, fake) =
        open_contas_with("pa-pular", true, true, true, ("", ""));
    limit_joao(&fake);
    koema_comp.parental(&mut painel, &seen);
    koema_comp.tab_to(&mut painel, &seen, "search box", "Buscar aplicativos (joao)");
    koema_comp.tab_to(&mut painel, &seen, "switch", "Bloquear Calculadora");
    // 3 apps and 30 programs; a page is the apps in sight at once, and goes no further than the ends
    let apps = |page: &seen::Screen| -> Vec<String> {
        let apps = page.nodes().iter().filter(|node| node.name.starts_with("Bloquear "));
        apps.map(|node| node.name.clone()).collect()
    };
    let all = apps(&koema_comp.read(&mut painel, &seen));
    assert_eq!(all.len(), 33, "{all:?}");
    let mut press = |key: u32, wanted: &dyn Fn(usize) -> bool| {
        koema_comp.type_key(&mut painel, key);
        let at = std::cell::Cell::new(None);
        koema_comp.until(&mut painel, &seen, &format!("the focus after the key {key}"), |page| {
            let on = page.nodes().iter().rfind(|node| node.focused);
            at.set(on.and_then(|node| all.iter().position(|app| *app == node.name)));
            at.get().is_some_and(wanted)
        });
        at.get().unwrap()
    };
    press(END, &|at| at == 32);
    press(HOME, &|at| at == 0);
    let page = press(PAGE_DOWN, &|at| at > 1);
    assert!(page < 15, "{page}");
    press(PAGE_DOWN, &|at| at == 2 * page);
    press(PAGE_UP, &|at| at == page);
    press(PAGE_UP, &|at| at == 0);
    press(PAGE_UP, &|at| at == 0);
    press(END, &|at| at == 32);
    press(PAGE_DOWN, &|at| at == 32);
    koema_comp.type_key(&mut painel, TAB);
    koema_comp.until(&mut painel, &seen, "out of the list", |page| {
        page.find("switch", "Controle parental (ana)").is_some_and(|node| node.focused)
    });
    // of the apps a search leaves, and of no other
    koema_comp.back_to(&mut painel, &seen, "search box", "Buscar aplicativos (joao)");
    koema_comp.type_text(&mut painel, "programa 1");
    koema_comp.until(&mut painel, &seen, "the apps found", |page| apps(page).len() == 10);
    koema_comp.tab_to(&mut painel, &seen, "switch", "Bloquear Programa 10");
    for (key, name) in [(END, "Bloquear Programa 19"), (HOME, "Bloquear Programa 10")] {
        koema_comp.type_key(&mut painel, key);
        koema_comp.until(&mut painel, &seen, name, |page| page.find("switch", name).is_some_and(|node| node.focused));
    }
}

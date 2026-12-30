//! A button that acts and then goes, or is made again: a second Enter, of a hand that hits the key
//! twice, does nothing the person did not ask, wherever the keyboard went.

use super::*;

/// When the second Enter comes after the one that acted.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Again {
    /// At once, as a hand that hits the key twice.
    AtOnce,
    /// When the page shows what the first one did, its lines made again.
    Shown,
}

impl KoemaComp {
    /// Enter on the button `reached` finds, got to with Tab, and another Enter `again`. The page once
    /// `done`, and what both did had the time to show.
    fn enter_twice(
        &mut self,
        painel: &mut Painel,
        seen: &Seen,
        again: Again,
        reached: impl Fn(&seen::Screen) -> Option<seen::Node>,
        done: impl Fn(&seen::Screen) -> bool,
    ) -> seen::Screen {
        self.tab_to_where(painel, seen, "the button", |page| {
            reached(page).is_some_and(|button| button.focused)
        });
        self.type_key(painel, ENTER);
        if again == Again::Shown {
            self.until(painel, seen, "what the first Enter did", &done);
        }
        self.type_key(painel, ENTER);
        self.wait(painel, Duration::from_millis(1500));
        self.until(painel, seen, "what the first Enter did", &done)
    }
}

impl KoemaComp {
    /// Holds a key down `for_long`.
    fn hold_key(&mut self, painel: &mut Painel, evdev_code: u32, for_long: Duration) {
        for (state, then) in [
            (KeyState::Pressed, for_long),
            (KeyState::Released, Duration::from_millis(300)),
        ] {
            let time = self.time();
            self.state.key(Keycode::new(evdev_code + 8), state, time);
            self.wait(painel, then);
        }
    }
}

/// The keyboard is on a line itself, where Enter does nothing, and not on a control of one.
fn on_a_line(page: &seen::Screen) -> bool {
    let mut on = page.nodes().iter().filter(|node| node.focused);
    on.next().is_some_and(|node| node.role == "group") && on.next().is_none()
}

/// The accounts' lines are made again when one changes: a second Enter changes no other account,
/// nor this one back, and the keyboard is on the line of the account that changed.
#[test]
fn a_second_enter_after_changing_an_account_changes_nothing_else() {
    for again in [Again::AtOnce, Again::Shown] {
        let (mut koema_comp, mut painel, _, seen, fake) = open_contas("contas-dois-enter", true, true);
        let accounts = fake.accounts.as_ref().unwrap();
        koema_comp.contas(&mut painel, &seen);
        let page = koema_comp.enter_twice(
            &mut painel,
            &seen,
            again,
            |page| row_button(page, "Tornar administrador", "joao").cloned(),
            |page| page.says("joao · Administrador"),
        );
        let kinds = accounts.script.lock().unwrap().kinds.clone();
        assert_eq!(kinds, [("joao".to_owned(), 1)], "{again:?}\n{}", page.dump());
        assert!(
            !page.says("Apagar a conta de Joao Lima (joao)?"),
            "{again:?}\n{}",
            page.dump()
        );
        assert!(on_a_line(&page), "{again:?}\n{}", page.dump());
        assert_eq!(painel.ended, None);
    }
}

/// The question that deletes an account goes with its answer: a second Enter does not reach
/// a button of another account, nor open the form of a new one.
#[test]
fn a_second_enter_after_deleting_an_account_does_nothing() {
    for again in [Again::AtOnce, Again::Shown] {
        let (mut koema_comp, mut painel, _, seen, fake) = open_contas("contas-apagar-dois", true, true);
        let accounts = fake.accounts.as_ref().unwrap();
        let page = koema_comp.contas(&mut painel, &seen);
        seen.click(row_button(&page, "Apagar", "joao").unwrap());
        koema_comp.until(&mut painel, &seen, "the question", |page| {
            page.says("Apagar a conta de Joao Lima (joao)?")
                && page
                    .find("button", "Cancelar")
                    .is_some_and(|button| button.focused)
        });
        let page = koema_comp.enter_twice(
            &mut painel,
            &seen,
            again,
            |page| page.find("button", "Apagar a conta").cloned(),
            |page| !page.says("joao · Comum"),
        );
        let script = accounts.script.lock().unwrap();
        assert_eq!(script.deleted.len(), 1, "{again:?}");
        assert!(script.kinds.is_empty(), "{again:?}: {:?}", script.kinds);
        assert!(
            !page.says("Apagar a conta de Joao Lima (joao)?"),
            "{again:?}\n{}",
            page.dump()
        );
        assert!(
            page.find("button", "Criar conta").is_none(),
            "{again:?}\n{}",
            page.dump()
        );
        assert!(on_a_line(&page), "{again:?}\n{}", page.dump());
    }
}

/// The printers' lines are made again after each action. A second Enter prints no second test page,
/// cancels no other job, removes no printer and changes nothing else.
#[test]
fn a_second_enter_after_an_action_on_a_printer_does_nothing() {
    for (button, said) in [
        ("Tornar padrão: Sala", "Info Sala (padrão)"),
        ("Página de teste: Velha", "Página de teste enviada, trabalho 102"),
        ("Cancelar: foto.png (6)", "Trabalho cancelado."),
        ("Remover: Velha", "Impressora removida: Velha"),
    ] {
        for again in [Again::AtOnce, Again::Shown] {
            let mut fake = None;
            let (mut koema_comp, mut painel, _, seen) = open_seen("impressoras-dois-enter", |runtime_dir| {
                fake = Some(private_cups::start(&runtime_dir.join("cups.sock")));
            });
            let world = fake.unwrap();
            koema_comp.impressoras(&mut painel, &seen, "Info Sala");
            let count = || {
                let world = world.lock().unwrap();
                (world.printers.len(), world.jobs.len())
            };
            let (printers, jobs) = count();
            let page = koema_comp.enter_twice(
                &mut painel,
                &seen,
                again,
                |page| button_for(&seen, page, button),
                |page| page.says(said),
            );
            let expected = match button.split(':').next().unwrap() {
                "Página de teste" => (printers, jobs + 1),
                "Cancelar" => (printers, jobs - 1),
                "Remover" => (printers - 1, jobs),
                _ => (printers, jobs),
            };
            assert_eq!(count(), expected, "{button}, {again:?}\n{}", page.dump());
            assert!(page.says(said), "{button}, {again:?}\n{}", page.dump());
            assert!(on_a_line(&page), "{button}, {again:?}\n{}", page.dump());
            assert_eq!(painel.ended, None);
        }
    }
}

/// The lines made again by what another program did take the keyboard from nothing: it stays on the
/// button it was on, and with its printer gone it is on the line that took its place.
#[test]
fn the_keyboard_stays_on_a_printers_button_as_the_list_changes() {
    let mut fake = None;
    let (mut koema_comp, mut painel, _, seen) = open_seen("impressoras-teclado", |runtime_dir| {
        fake = Some(private_cups::start(&runtime_dir.join("cups.sock")));
    });
    let world = fake.unwrap();
    koema_comp.impressoras(&mut painel, &seen, "Info Sala");
    let test = "Página de teste: Velha";
    koema_comp.tab_to_where(&mut painel, &seen, test, |page| {
        button_for(&seen, page, test).is_some_and(|button| button.focused)
    });
    world
        .lock()
        .unwrap()
        .jobs
        .insert(0, (9, "Sala".into(), "outro.pdf".into(), 3));
    let page = koema_comp.until(&mut painel, &seen, "the other program's job", |page| {
        page.says("outro.pdf")
    });
    assert!(button_for(&seen, &page, test).unwrap().focused, "{}", page.dump());
    world
        .lock()
        .unwrap()
        .printers
        .retain(|printer| printer.0 != "Velha");
    let page = koema_comp.until(&mut painel, &seen, "the printer gone", |page| {
        !page.says("Info Velha")
    });
    assert!(on_a_line(&page), "{}", page.dump());
}

/// How many buttons whose name starts with `start` the page has.
fn buttons(page: &seen::Screen, start: &str) -> usize {
    (page.all("button").into_iter())
        .filter(|button| button.name.starts_with(start))
        .count()
}

/// The lists of the options, with one thing taken out at a time: the search of the page, what the
/// name of the button that takes one out starts with, and what the files start with, for `apps`
/// names.
const LISTS: [(&str, &str); 4] = [
    ("regras por aplicativo", "Apagar: "),
    ("seus atalhos", "Apagar: "),
    ("layouts do teclado", "Tirar da lista: "),
    ("aplicativos fixados", "Tirar da barra: "),
];

fn fill_lists(runtime_dir: &Path, how_many: usize) {
    let some = |all: [String; 3]| all[..how_many].concat();
    let rules = some(["um", "dois", "tres"].map(|app| ONE_RULE.replace("koema", app)));
    let shortcuts = some(
        [("J", "alfa"), ("K", "beta"), ("L", "gama")].map(|(key, command)| {
            format!("\n[[shortcuts.custom]]\nkeys = \"Mod+Ctrl+{key}\"\ncommand = [\"{command}\"]\n")
        }),
    );
    let layouts = some(["br", "us", "mv"].map(|layout| format!("{{ layout = \"{layout}\" }}, ")));
    let layouts = layouts.trim_end_matches(", ");
    let config = runtime_dir.join("config/koema");
    let written = format!("{rules}{shortcuts}\n[keyboard]\nlayouts = [{layouts}]\n");
    std::fs::write(config.join("koema-comp.toml"), written).unwrap();
    let applications = runtime_dir.join("data/applications");
    std::fs::create_dir_all(&applications).unwrap();
    let ids = ["um", "dois", "tres"].map(|app| format!("koema-test-{app}.desktop"));
    for id in &ids {
        let entry = format!("[Desktop Entry]\nType=Application\nName={id}\nExec=true\n");
        std::fs::write(applications.join(id), entry).unwrap();
    }
    koema_shell::pinned::write(&config, &ids[..how_many]).unwrap();
}

/// What of [`LISTS`] is wrong, each with `how_many` names, after one is taken out with Enter twice:
/// another went too, or the keyboard is on a control.
fn after_taking_one_out(how_many: usize, lists: &[(&str, &str)]) -> Vec<String> {
    let mut wrong = Vec::new();
    for again in [Again::AtOnce, Again::Shown] {
        for (search, start) in lists {
            let (mut koema_comp, mut painel, _, seen) =
                open_seen(&format!("dois-enter-listas-{how_many}"), |runtime_dir| {
                    fill_lists(runtime_dir, how_many);
                });
            koema_comp.go(&mut painel, &seen, search);
            koema_comp.until(&mut painel, &seen, "the list", |page| {
                buttons(page, start) == how_many
            });
            let first = |page: &seen::Screen| {
                (page.all("button").into_iter())
                    .find(|button| button.name.starts_with(start))
                    .cloned()
            };
            let page = koema_comp.enter_twice(&mut painel, &seen, again, first, |page| {
                buttons(page, start) < how_many
            });
            let left = buttons(&page, start);
            if left != how_many - 1 || !on_a_line(&page) {
                let on: Vec<_> = (page.nodes().iter().filter(|node| node.focused))
                    .map(|node| (&node.role, &node.name))
                    .collect();
                wrong.push(format!(
                    "{search}, {again:?}: {left} left, the keyboard on {on:?}"
                ));
            }
        }
    }
    wrong
}

/// A rule, a shortcut, a layout or an app taken out of its list: a second Enter does not take the
/// next out.
#[test]
fn a_second_enter_after_taking_one_out_of_a_list_leaves_the_others() {
    assert_eq!(after_taking_one_out(3, &LISTS), Vec::<String>::new());
}

/// The last one of each list taken out: a second Enter opens no window for a new one, and does not
/// choose the clock's format, which is below the pinned apps.
#[test]
fn a_second_enter_after_taking_the_last_one_out_of_a_list_does_nothing() {
    assert_eq!(after_taking_one_out(1, &LISTS), Vec::<String>::new());
}

/// Space, and Enter held for longer than the keys take to repeat, take one out as Enter does.
#[test]
fn space_twice_or_enter_held_takes_only_one_out_of_a_list() {
    let mut wrong = Vec::new();
    for held in [false, true] {
        for (search, start) in LISTS {
            let (mut koema_comp, mut painel, _, seen) = open_seen("tecla-segurada", |runtime_dir| {
                fill_lists(runtime_dir, 3);
            });
            koema_comp.go(&mut painel, &seen, search);
            koema_comp.tab_to_where(&mut painel, &seen, "the button", |page| {
                (page.all("button").iter()).any(|button| button.focused && button.name.starts_with(start))
            });
            if held {
                koema_comp.hold_key(&mut painel, ENTER, Duration::from_secs(2));
            } else {
                koema_comp.type_key(&mut painel, SPACE);
                koema_comp.type_key(&mut painel, SPACE);
                koema_comp.wait(&mut painel, Duration::from_millis(1500));
            }
            let page = koema_comp.read(&mut painel, &seen);
            if buttons(&page, start) != 2 || !on_a_line(&page) {
                wrong.push(format!("{search}, held: {held}\n{}", page.dump()));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The row that has the keyboard is no stop of it: Tab goes to its buttons, and once out of the row
/// nothing comes back to the row itself.
#[test]
fn tab_leaves_a_row_that_holds_the_keyboard_for_good() {
    let (mut koema_comp, mut painel, _, seen) = open_seen("linha-tab", |runtime_dir| {
        fill_lists(runtime_dir, 3);
    });
    let (search, start) = LISTS[0];
    koema_comp.go(&mut painel, &seen, search);
    let first = |page: &seen::Screen| {
        (page.all("button").into_iter())
            .find(|button| button.name.starts_with(start))
            .cloned()
    };
    let shown = |page: &seen::Screen| buttons(page, start) == 2;
    koema_comp.enter_twice(&mut painel, &seen, Again::Shown, first, shown);
    let on = |page: &seen::Screen| {
        let mut on = page.nodes().iter().filter(|node| node.focused);
        on.next().map(|node| (node.role.clone(), node.name.clone()))
    };
    koema_comp.type_key(&mut painel, TAB);
    let page = koema_comp.until(&mut painel, &seen, "off the row", |page| !on_a_line(page));
    let (role, name) = on(&page).unwrap();
    assert!(role == "button" && name.contains("dois"), "{role} {name}");
    // to the other rule, and back past the first
    koema_comp.tab_to_where(&mut painel, &seen, "the other rule", |page| {
        on(page).is_some_and(|(_, name)| name.contains("tres"))
    });
    let mut back = Vec::new();
    for _ in 0..6 {
        koema_comp.chord(&mut painel, &[SHIFT, TAB]);
        koema_comp.wait(&mut painel, Duration::from_millis(200));
        back.extend(on(&koema_comp.read(&mut painel, &seen)));
    }
    assert!(back.iter().any(|(_, name)| name.contains("dois")), "{back:?}");
    assert!(back.iter().all(|(role, _)| role != "group"), "{back:?}");
}

/// What the disk refuses to take out comes back, and the list is made again a second time: the
/// keyboard stays on a row all the same.
#[test]
fn the_keyboard_is_on_a_row_after_the_disk_refuses_to_take_one_out() {
    let mut wrong = Vec::new();
    for (search, start) in LISTS {
        let (mut koema_comp, mut painel, config, seen) = open_seen("dois-enter-recusado", |runtime_dir| {
            fill_lists(runtime_dir, 3);
        });
        let file = match start {
            "Tirar da barra: " => koema_shell::pinned::FILE,
            _ => "koema-comp.toml",
        };
        let file = config.join(file);
        fill_the_disk(&file);
        koema_comp.go(&mut painel, &seen, search);
        koema_comp.tab_to_where(&mut painel, &seen, "the button", |page| {
            (page.all("button").iter()).any(|button| button.focused && button.name.starts_with(start))
        });
        koema_comp.type_key(&mut painel, ENTER);
        koema_comp.until(&mut painel, &seen, "refused, and back", |page| {
            page.says(NOT_SAVED) && buttons(page, start) == 3
        });
        koema_comp.wait(&mut painel, Duration::from_millis(500));
        let page = koema_comp.read(&mut painel, &seen);
        if !on_a_line(&page) {
            let on: Vec<_> = (page.nodes().iter().filter(|node| node.focused))
                .map(|node| (&node.role, &node.name))
                .collect();
            wrong.push(format!("{search}: the keyboard on {on:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The line that says why there are no printers has the keyboard while CUPS does not answer. Once
/// they are back it goes to the first one's line, and not to a button of it.
#[test]
fn the_keyboard_is_on_a_printers_line_once_cups_answers_again() {
    let mut fake = None;
    let mut socket = PathBuf::new();
    let (mut koema_comp, mut painel, _, seen) = open_seen("impressoras-volta", |runtime_dir| {
        socket = runtime_dir.join("cups.sock");
        fake = Some(private_cups::start(&socket));
    });
    let world = fake.unwrap();
    koema_comp.impressoras(&mut painel, &seen, "Info Sala");
    let test = "Página de teste: Velha";
    koema_comp.tab_to_where(&mut painel, &seen, test, |page| {
        button_for(&seen, page, test).is_some_and(|button| button.focused)
    });
    let jobs = world.lock().unwrap().jobs.len();
    let away = socket.with_extension("away");
    std::fs::rename(&socket, &away).unwrap();
    let long = Duration::from_secs(15);
    koema_comp.until_within(&mut painel, &seen, long, "no printers", |page| {
        !page.says("Info Velha") && on_a_line(page)
    });
    std::fs::rename(&away, &socket).unwrap();
    koema_comp.until_within(&mut painel, &seen, long, "the printers back", |page| {
        page.says("Info Velha")
    });
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let page = koema_comp.read(&mut painel, &seen);
    assert!(on_a_line(&page), "{}", page.dump());
    assert_eq!(world.lock().unwrap().jobs.len(), jobs);
}

/// A double click of the mouse prints one test page, whether or not the lines are made again between
/// its two clicks.
#[test]
fn a_double_click_prints_one_test_page() {
    let mut fake = None;
    let (mut koema_comp, mut painel, _, seen) = open_seen("impressoras-dois-cliques", |runtime_dir| {
        fake = Some(private_cups::start(&runtime_dir.join("cups.sock")));
    });
    let world = fake.unwrap();
    koema_comp.impressoras(&mut painel, &seen, "Info Sala");
    // the page is where it stays
    koema_comp.wait(&mut painel, Duration::from_millis(500));
    let page = koema_comp.read(&mut painel, &seen);
    let at = koema_comp.spot(&seen, &page, "button", "Página de teste", (0.5, 0.5));
    let time = koema_comp.time();
    koema_comp.state.pointer_motion(at.into(), time);
    koema_comp.wait(&mut painel, Duration::from_millis(100));
    // how long the button is down, and the time to the second click
    for (down, between) in [(0, 0), (60, 200)] {
        let jobs = world.lock().unwrap().jobs.len();
        for _ in 0..2 {
            for (state, then) in [(ButtonState::Pressed, down), (ButtonState::Released, between)] {
                let time = koema_comp.time();
                koema_comp.state.pointer_button(BTN_LEFT, state, time);
                if then > 0 {
                    koema_comp.wait(&mut painel, Duration::from_millis(then));
                }
            }
        }
        koema_comp.wait(&mut painel, Duration::from_millis(1500));
        let sent = world.lock().unwrap().jobs.len() - jobs;
        assert_eq!(sent, 1, "{between} ms between the clicks");
    }
}

/// Not compared: pictures of where the keyboard is after an action on each kind of line, in the four
/// looks. Run with the folder for the PNGs in `KOEMA_PICTURES`; nothing is asked of where the
/// keyboard is, so that the same test makes the pictures of before and after.
#[test]
#[ignore]
fn pictures_of_the_ring_on_each_line() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let mut shoot =
        |koema_comp: &mut KoemaComp, painel: &mut Painel, seen: &Seen, look: &str, name: &str| {
            koema_comp.wait(painel, Duration::from_millis(1500));
            let output = koema_comp.outputs[0].clone();
            camera.take(&mut koema_comp.state, &output, &format!("anel-{name}-{look}"));
            let page = koema_comp.read(painel, seen);
            for node in page.nodes().iter().filter(|node| node.focused) {
                let (x, y, width, height) = seen.extents(node);
                let at = koema_comp.on_screen((x, y));
                println!("AT anel-{name}-{look} {} {} {width} {height} {}", at.0, at.1, node.name);
            }
        };
    type Reached<'a> = &'a dyn Fn(&seen::Screen) -> Option<seen::Node>;
    let press = |koema_comp: &mut KoemaComp, painel: &mut Painel, seen: &Seen, reached: Reached| {
        koema_comp.tab_to_where(painel, seen, "the button", |page| {
            reached(page).is_some_and(|button| button.focused)
        });
        koema_comp.type_key(painel, ENTER);
    };

    for look in LOOKS {
        let (mut koema_comp, mut painel, folder, seen, _fake) = open_contas("fotos-anel-contas", true, true);
        let config = folder.join("config/koema");
        polish_pictures::put_on(&mut koema_comp, &mut painel, &config, look, "");
        koema_comp.contas(&mut painel, &seen);
        press(&mut koema_comp, &mut painel, &seen, &|page| {
            row_button(page, "Tornar administrador", "joao").cloned()
        });
        koema_comp.until(&mut painel, &seen, "changed", |page| {
            page.says("joao · Administrador")
        });
        shoot(&mut koema_comp, &mut painel, &seen, look.0, "conta");
        drop((painel, koema_comp));

        let mut fake = None;
        let (mut koema_comp, mut painel, config, seen) = open_seen("fotos-anel-impressoras", |runtime_dir| {
            fake = Some(private_cups::start(&runtime_dir.join("cups.sock")));
        });
        polish_pictures::put_on(&mut koema_comp, &mut painel, &config, look, "");
        koema_comp.impressoras(&mut painel, &seen, "Info Sala");
        press(&mut koema_comp, &mut painel, &seen, &|page| {
            button_for(&seen, page, "Tornar padrão: Sala")
        });
        koema_comp.until(&mut painel, &seen, "the default", |page| {
            page.says("Info Sala (padrão)")
        });
        shoot(&mut koema_comp, &mut painel, &seen, look.0, "impressora");
        drop((painel, koema_comp));

        let names = ["regra", "atalho", "layout", "fixado"];
        for how_many in [3, 1] {
            for ((search, start), name) in LISTS.iter().zip(names) {
                let folder = format!("fotos-anel-{name}-{how_many}");
                let (mut koema_comp, mut painel, config, seen) = open_seen(&folder, |runtime_dir| {
                    fill_lists(runtime_dir, how_many);
                });
                polish_pictures::put_on(&mut koema_comp, &mut painel, &config, look, "");
                koema_comp.go(&mut painel, &seen, search);
                press(&mut koema_comp, &mut painel, &seen, &|page| {
                    (page.all("button").into_iter())
                        .find(|button| button.name.starts_with(start))
                        .cloned()
                });
                koema_comp.until(&mut painel, &seen, "one out", |page| {
                    buttons(page, start) == how_many - 1
                });
                let name = if how_many == 1 {
                    format!("{name}-nenhum")
                } else {
                    name.to_owned()
                };
                shoot(&mut koema_comp, &mut painel, &seen, look.0, &name);
            }
        }

        let devices = vec![paired("Fone", "audio-headset", false, 1)];
        let (mut koema_comp, mut painel, config, seen, fake) =
            open_bluetooth("fotos-anel-bluetooth", Some("on"), devices);
        polish_pictures::put_on(&mut koema_comp, &mut painel, &config, look, "");
        koema_comp.bluetooth(&mut painel, &seen);
        koema_comp.tab_to(&mut painel, &seen, "button", "Esquecer Fone");
        fake.bluez.gone(1);
        koema_comp.until(&mut painel, &seen, "none left", |page| {
            page.find("button", "Esquecer Fone").is_none()
        });
        shoot(&mut koema_comp, &mut painel, &seen, look.0, "bluetooth-nenhum");
    }
}

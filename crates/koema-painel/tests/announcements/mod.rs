//! What the Painel has the screen reader say, by itself, in a session with the accessibility service and
//! in those without it. Nothing here reads the Painel's tree: a reader that walks it puts to use what
//! GTK had not, and hides an announcement that nobody else would hear.
use super::*;

/// The accessibility the Painel is started with.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Service {
    There,
    /// Turned off by the user.
    Off,
    /// Neither the variables nor anybody on the session's bus say where it is.
    Nowhere,
    /// Said to be where nobody answers.
    Silent,
    /// Of a kind GTK may be built without.
    AccessKit,
    /// Gone with the Painel open.
    Dies,
}

/// Every place where what comes by itself was announced, and what is announced there now. Nothing where
/// the reader says it from what has the keyboard: the piece a Widget moved to has the place in its name,
/// and the drawing has the monitor chosen in its description. The monitors last: a move nobody confirms
/// is undone by itself after a while, which is a save of its own.
const PLACES: [(&str, &[&str]); 6] = [
    ("the Widget moved", &[]),
    (
        "the suspension",
        &["Atualizações do sistema suspensas por enquanto"],
    ),
    ("the refusal", &[PROTECTED]),
    ("the monitor chosen", &[]),
    ("the monitor moved", &["Manter esta configuração?", " agora "]),
    ("the way back", &["A configuração anterior voltou."]),
];

/// A Painel started with `service` stays open through each of [`PLACES`], and where there is an
/// accessibility service that hears it, each is said once.
fn stays_and_says(service: Service) {
    let name = format!("{service:?}");
    let name = format!("anuncio-{name}-{}", std::process::id());
    let seen = Seen::start(&name);
    let runtime_dir = runtime_dir(&name);
    let config = runtime_dir.join("config/koema");
    std::fs::create_dir_all(&config).unwrap();
    let at = format!("AT_SPI_BUS_ADDRESS={}", seen.address());
    let own = match service {
        Service::There | Service::Dies => at,
        Service::Off => format!("{at}\nGTK_A11Y=none"),
        Service::Nowhere => String::new(),
        Service::Silent => format!(
            "AT_SPI_BUS_ADDRESS=unix:path={}",
            runtime_dir.join("nobody").display()
        ),
        Service::AccessKit => format!("{at}\nGTK_A11Y=accesskit"),
    };
    std::fs::write(runtime_dir.join("accessibility"), own).unwrap();
    std::fs::write(config.join("island.toml"), ILHA).unwrap();
    std::fs::write(runtime_dir.join("confirmation-secs"), "6").unwrap();
    // the package's folder, which the Painel watches from its start
    let state = runtime_dir.join("suspensao/estado");
    suspension_state::write(&state, suspension_state::released());
    // a session bus with no accessibility service on it, nor a way to start one
    let _session = seen::private_bus::Bus::session(&runtime_dir);

    let mut koema_comp = KoemaComp::new();
    let second = PhysicalProperties {
        size: (0, 0).into(),
        subpixel: Subpixel::Unknown,
        make: "Koema".into(),
        model: "Headless".into(),
        serial_number: "2".into(),
    };
    let mode = Mode {
        size: (1920, 1080).into(),
        refresh: 60_000,
    };
    let second = (koema_comp.state).add_output("headless-2".into(), second, mode, Transform::Normal);
    koema_comp.outputs.push(second);
    koema_comp.state.load_config(&config);
    let log = runtime_dir.join("painel.log");
    let mut painel = painel(&mut koema_comp, &runtime_dir, &config, &log, true, Some(&seen));
    koema_comp.run_until(&mut painel, &log, "the Painel's window with the keyboard", |k| {
        k.a_window_has_the_keyboard()
    });
    let said = seen.announcements();
    // the bus goes with it
    let _seen = (service != Service::Dies).then_some(seen);
    koema_comp.wait(&mut painel, Duration::from_secs(2));

    let go = |koema_comp: &mut KoemaComp, painel: &mut Painel, search: &str| {
        koema_comp.chord(painel, &[CTRL, F]);
        koema_comp.wait(painel, Duration::from_millis(500));
        koema_comp.type_text(painel, search);
        koema_comp.wait(painel, Duration::from_millis(500));
        koema_comp.type_key(painel, ENTER);
        koema_comp.wait(painel, Duration::from_millis(1500));
    };
    for (place, words) in PLACES {
        match place {
            "the monitor chosen" => {
                go(&mut koema_comp, &mut painel, "monitores");
                koema_comp.type_key(&mut painel, SPACE);
            }
            "the monitor moved" => {
                go(&mut koema_comp, &mut painel, "monitores");
                koema_comp.type_key(&mut painel, DOWN);
            }
            "the Widget moved" => {
                go(&mut koema_comp, &mut painel, "ilha");
                koema_comp.chord(&mut painel, &[ALT, RIGHT]);
                koema_comp.wait(&mut painel, Duration::from_secs(1));
                // a Painel that ended is told apart below
                if painel.ended.is_none() {
                    saved!(koema_comp, &mut painel, &config.join("island.toml"), |text| text != ILHA);
                }
            }
            "the suspension" => {
                go(&mut koema_comp, &mut painel, "atualizacoes");
                suspension_state::write(&state, suspension_state::suspended([suspension_state::REASON; 3]));
            }
            "the refusal" => {
                go(&mut koema_comp, &mut painel, "foco segue o mouse");
                protect(&config, true);
                koema_comp.type_key(&mut painel, SPACE);
            }
            // nobody answers the question
            "the way back" => koema_comp.wait(&mut painel, Duration::from_secs(8)),
            other => unreachable!("{other}"),
        }
        koema_comp.wait(&mut painel, Duration::from_millis(1500));
        protect(&config, false);
        assert_eq!(painel.ended, None, "{service:?}, {place}");
        let heard = said.take();
        let words = if service == Service::There { words } else { &[] };
        assert!(
            heard.len() == words.len() && heard.iter().zip(words).all(|(said, words)| said.contains(words)),
            "{service:?}, {place}: {heard:?}"
        );
    }
}

#[test]
fn what_comes_by_itself_is_said_once_and_ends_no_painel_without_the_accessibility_service() {
    stays_and_says(Service::There);
    stays_and_says(Service::Nowhere);
}

/// The other sessions, slow to go through: run when what the Painel says, or GTK, changes.
#[test]
#[ignore]
fn what_comes_by_itself_ends_no_painel_whatever_the_accessibility_service() {
    for service in [Service::Off, Service::Silent, Service::AccessKit, Service::Dies] {
        stays_and_says(service);
    }
}

/// With one monitor, Space chooses the same again: nothing changes for the reader to say by itself, and it
/// is announced, each time.
#[test]
fn the_only_monitor_chosen_again_is_announced() {
    let (mut koema_comp, mut painel, _config, seen) = open_seen("anuncio-um-monitor", |_| {});
    koema_comp.go(&mut painel, &seen, "monitores");
    let chosen = |koema_comp: &mut KoemaComp, painel: &mut Painel| {
        let page = koema_comp.read(painel, &seen);
        let drawing = page
            .nodes()
            .iter()
            .find(|node| node.focused)
            .expect("the drawing");
        seen.description(drawing)
    };
    let before = chosen(&mut koema_comp, &mut painel);
    assert_eq!(before, "Koema Headless");
    let said = seen.announcements();
    for _ in 0..2 {
        koema_comp.type_key(&mut painel, SPACE);
        koema_comp.wait(&mut painel, Duration::from_secs(1));
        assert_eq!(said.take(), [before.as_str()]);
        assert_eq!(chosen(&mut koema_comp, &mut painel), before);
    }
}

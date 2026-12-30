//! What the Koema Shell has the screen reader say, once, in a session with the accessibility service
//! and in those without it. Nothing here reads the Shell's tree while it listens: a reader that walks
//! it puts to use what GTK had not, and an announcement of GTK's that is dropped would be sent.

use super::*;
use crate::pictures::calendar::{NOW, calendar, to_import};

const SIZE: (i32, i32) = (1280, 720);
const CALENDAR: &str = "Calendário do monitor headless-1";
/// The clock of the Barra de Tarefas.
const CLOCK: (f64, f64) = (SIZE.0 as f64 - 30.0, SIZE.1 as f64 - 24.0);
/// The space around a Painel's content, which the places of the accessibility tree leave out.
const PADDING: i32 = 16;
const KEY_CAPSLOCK: u32 = 58;
const KEY_LEFTALT: u32 = 56;
const KEY_T: u32 = 20;

/// The accessibility the Shell is started with.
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
    /// Gone with the Shell open.
    Dies,
}

/// Every place where what comes by itself was announced through GTK, and what is said of it.
/// Nothing of the card of the Caps Lock: Orca says that key by itself.
const PLACES: [(&str, Option<&str>); 4] = [
    ("an Aviso", Some("chegou")),
    ("the card of the Tiling", Some("Tiling ligado: BSP")),
    ("the card of the Caps Lock", None),
    ("the import", Some("Importado: ")),
];

/// A Shell with the calendar and a file to import, its session bus and Koema Comp.
fn start(name: &str, seen: &Seen, accessibility: &str) -> (KoemaComp, ShellSupervisor, Bus, PathBuf) {
    let runtime_dir = runtime_dir(name);
    pin(&runtime_dir, &[]);
    std::fs::write(runtime_dir.join("accessibility"), accessibility).unwrap();
    let data = runtime_dir.join("data");
    std::fs::create_dir_all(data.join("koema")).unwrap();
    std::fs::write(data.join("koema/calendar.ics"), calendar()).unwrap();
    std::fs::write(data.join("para-importar.ics"), to_import()).unwrap();
    let environment = [
        format!("KOEMA_CALENDAR_NOW={NOW}"),
        format!("XDG_DATA_HOME={}", data.display()),
        format!(
            "KOEMA_CALENDAR_IMPORT={}",
            data.join("para-importar.ics").display()
        ),
    ];
    let command: Vec<&str> = (environment.iter().map(String::as_str))
        .chain([env!("CARGO_BIN_EXE_koema-shell")])
        .collect();
    // a session bus with no accessibility service on it, nor a way to start one
    let bus = Bus::start(&format!("with-koema-comp-{name}"));
    let probe = bus.connect();
    let mut koema_comp = KoemaComp::new();
    // where the shortcuts are with Alt
    koema_comp.state.window_mode = true;
    koema_comp.add_monitor("1", SIZE);
    let mut shell = started_as_the_shell(&runtime_dir, None, Some(&bus), Some(seen), &command);
    koema_comp.run_until(&mut shell, "the bars, and the shell answering", |k, s| {
        k.bars_with_blur(s, 3)
            .filter(|_| owner(&probe, "org.freedesktop.Notifications").is_some())
    });
    koema_comp.idle(&mut shell);
    (koema_comp, shell, bus, data.join("koema/calendar.ics"))
}

/// Where the button that imports is in the calendar's Painel, read in a Shell of its own.
fn import_button(name: &str) -> (i32, i32) {
    let seen = Seen::start(name);
    let at = format!("AT_SPI_BUS_ADDRESS={}", seen.address());
    let (mut koema_comp, mut shell, _bus, _) = start(name, &seen, &at);
    koema_comp.press_and_release(CLOCK);
    koema_comp.run_until(&mut shell, "the button that imports", |k, s| {
        k.panel_with_the_keyboard(s)?;
        let screen = seen.screen().window(CALENDAR);
        let (x, y, width, height) = seen.place(screen.find("button", "Importar arquivo .ics…")?)?;
        Some((PADDING + x + width / 2, PADDING + y + height / 2))
    })
}

/// What a Shell started with `service` has a screen reader say from each of [`PLACES`]: once, and by
/// Orca's own service, never by GTK's announcement too. The Shell is the same one to the end.
fn says_each_once(name: &str, service: Service, import: (i32, i32)) {
    let seen = Seen::start(name);
    let at = format!("AT_SPI_BUS_ADDRESS={}", seen.address());
    let own = match service {
        Service::There | Service::Dies => at,
        Service::Off => format!("{at}\nGTK_A11Y=none"),
        Service::Nowhere => String::new(),
        Service::Silent => format!("{at}-nobody"),
        Service::AccessKit => format!("{at}\nGTK_A11Y=accesskit"),
    };
    let (mut koema_comp, mut shell, bus, file) = start(name, &seen, &own);
    let started = shell.pid();
    let said = seen.announcements();
    // the bus goes with it
    let _seen = (service != Service::Dies).then_some(seen);
    // the Tiling arranges it
    let _window = TestWindow::open(&mut koema_comp, &mut shell, "org.example.One", "Um");
    koema_comp.idle(&mut shell);
    let (heard, stop, orca) = fake_orca(bus.address.clone());
    let probe = bus.connect();
    koema_comp.run_until(&mut shell, "Orca answering", |_, _| {
        owner(&probe, ORCA_SERVICE).map(|_| ())
    });

    for (place, words) in PLACES {
        match place {
            "an Aviso" => {
                let sent = notify(&bus, "chegou", 0, 1);
                koema_comp.run_until(&mut shell, "the Aviso", |k, s| {
                    (s.pid() != started || k.avisos_when(1).is_some()).then_some(())
                });
                drop(sent);
            }
            "the card of the Tiling" => koema_comp.chord(&[KEY_LEFTALT, KEY_T]),
            "the card of the Caps Lock" => {
                koema_comp.type_key(KEY_CAPSLOCK);
                koema_comp.run_until(&mut shell, "the card", |k, s| {
                    let map = layer_map_for_output(&k.outputs[0]);
                    let there = map.layers().any(|layer| layer.namespace() == "koema-osd");
                    (s.pid() != started || there).then_some(())
                });
            }
            "the import" => {
                koema_comp.press_and_release(CLOCK);
                let panel =
                    koema_comp.run_until(&mut shell, "the calendar", |k, s| k.panel_with_the_keyboard(s));
                koema_comp.idle(&mut shell);
                let corner = panel.geometry.loc;
                koema_comp
                    .press_and_release((f64::from(corner.x + import.0), f64::from(corner.y + import.1)));
                koema_comp.run_until(&mut shell, "the import", |_, s| {
                    let imported = std::fs::read_to_string(&file)
                        .unwrap()
                        .contains("Matrícula na academia");
                    (s.pid() != started || imported).then_some(())
                });
            }
            other => unreachable!("{other}"),
        }
        for _ in 0..3 {
            koema_comp.idle(&mut shell);
        }
        assert_eq!(shell.pid(), started, "{service:?}, {place}: the Shell ended");
        let heard = std::mem::take(&mut *heard.lock().unwrap());
        match words {
            Some(words) => assert!(
                heard.len() == 1 && heard[0].contains(words),
                "{service:?}, {place}: {heard:?}"
            ),
            None => assert_eq!(heard, Vec::<String>::new(), "{service:?}, {place}"),
        }
        assert_eq!(
            said.take(),
            Vec::<String>::new(),
            "{service:?}, {place}: by GTK too"
        );
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    orca.join().unwrap();
}

#[test]
fn what_comes_by_itself_is_said_once_with_or_without_the_accessibility_service() {
    let import = import_button("anuncio-lugar");
    says_each_once("anuncio-com", Service::There, import);
    says_each_once("anuncio-sem", Service::Nowhere, import);
}

/// The other sessions, slow to go through: run when what the Shell says, or GTK, changes.
#[test]
#[ignore]
fn what_comes_by_itself_is_said_once_whatever_the_accessibility_service() {
    let import = import_button("anuncio-lugar-outros");
    for service in [Service::Off, Service::Silent, Service::AccessKit, Service::Dies] {
        says_each_once(&format!("anuncio-{service:?}"), service, import);
    }
}

/// GTK's own announcement is called in one place, which first looks at whether it can be: with no
/// accessibility service the call ends the program.
#[test]
fn nothing_calls_gtks_announcement_but_the_function_that_looks_first() {
    fn sources(folder: &std::path::Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            match path.is_dir() {
                true => sources(&path, found),
                false if path.extension().is_some_and(|kind| kind == "rs") => found.push(path),
                false => {}
            }
        }
    }
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    for each in std::fs::read_dir(crates).unwrap() {
        let src = each.unwrap().path().join("src");
        if src.is_dir() {
            sources(&src, &mut files);
        }
    }
    let mut calls: Vec<_> = (files.iter())
        .filter_map(|file| {
            let text = std::fs::read_to_string(file).unwrap();
            let count = text.matches(".announce(").count() + text.matches("accessible_announce").count();
            let name = file.strip_prefix(crates).unwrap().display().to_string();
            (count > 0).then_some((name, count))
        })
        .collect();
    calls.sort();
    let expected = [
        // the window list tells its clients of a window: nothing of GTK's
        ("koema-comp/src/foreign_toplevel.rs", 2),
        ("koema-shell/src/accessibility.rs", 1),
    ];
    assert_eq!(calls, expected.map(|(name, count)| (name.to_owned(), count)));
    // and the Shell uses its own way to Orca only: with both, one thing would be heard twice
    for file in files
        .iter()
        .filter(|file| file.starts_with(crates.join("koema-shell")))
    {
        let text = std::fs::read_to_string(file).unwrap();
        assert!(!text.contains("accessibility::announce("), "{}", file.display());
    }
}

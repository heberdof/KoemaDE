//! Tab and Shift+Tab all the way round what the Koema Shell shows, against Koema Comp and the real
//! shell, with keys pressed: a part that scrolls must not keep the keyboard on the control before
//! it, neither with something in it to stop on nor with nothing (an empty list, or one whose every
//! row is off).
use super::*;
use crate::{ilha_teclado::KEY_TAB, widget_painels::widget_of};

const KEY_ENTER: u32 = 28;
const KEY_ESC: u32 = 1;
const KEY_HOME: u32 = 102;
const FORWARD: &[u32] = &[KEY_TAB];
const BACK: &[u32] = &[42, KEY_TAB];
/// How long the keyboard has to leave a control before it is said to be held there.
const HELD: Duration = Duration::from_secs(4);

/// The stops of the keyboard, each once, in the order the key took it to them.
#[derive(Debug)]
struct Lap {
    stops: Vec<String>,
    /// Whether it came back to the first; otherwise it stayed on the last.
    round: bool,
}

impl Lap {
    fn has(&self, stop: &str) -> bool {
        self.stops.iter().any(|on| on == stop)
    }
}

/// What in the window `window` has the keyboard: its role and its name, less the digits, for the
/// clock to be the same stop a minute later.
fn on(screen: &seen::Screen, window: &str) -> Option<String> {
    let screen = screen.window(window);
    let node = screen.nodes().iter().find(|node| node.focused && node.role != "window")?;
    let name = node.name.replace(|c: char| c.is_ascii_digit(), "");
    Some(format!("{} {name}", node.role))
}

/// Presses `keys` until the keyboard is back on a control it was on, or does not leave one.
fn lap(
    koema_comp: &mut KoemaComp,
    shell: &mut ShellSupervisor,
    seen: &Seen,
    window: &str,
    keys: &[u32],
) -> Lap {
    let mut stops: Vec<String> = Vec::new();
    let mut now = on(&koema_comp.read_the_ilha(shell, seen), window);
    let round = loop {
        if let Some(stop) = &now {
            if stops.contains(stop) {
                assert_eq!(stop, &stops[0], "{window}: back on another than the first of {stops:?}");
                break true;
            }
            stops.push(stop.clone());
        }
        koema_comp.chord(keys);
        let deadline = Instant::now() + HELD;
        let next = loop {
            let next = on(&koema_comp.read_the_ilha(shell, seen), window);
            if next.is_some() && next != now {
                break next;
            }
            if Instant::now() > deadline {
                break None;
            }
        };
        if next.is_none() {
            break false;
        }
        now = next;
    };
    let way = if keys == FORWARD { "Tab" } else { "Shift+Tab" };
    eprintln!("{window}, {way}: {} stops, round {round}: {stops:?}", stops.len());
    Lap { stops, round }
}

/// Both ways round `window`: they must come back to where they began, by the same controls, `on`
/// among them. How many there are.
fn both_ways(
    koema_comp: &mut KoemaComp,
    shell: &mut ShellSupervisor,
    seen: &Seen,
    window: &str,
    on: &[&str],
) -> usize {
    let forward = lap(koema_comp, shell, seen, window, FORWARD);
    let back = lap(koema_comp, shell, seen, window, BACK);
    assert!(forward.round, "{window}: Tab is held: {forward:?}");
    assert!(back.round, "{window}: Shift+Tab is held: {back:?}");
    for stop in on {
        assert!(forward.has(stop), "{window}: Tab does not reach {stop}: {forward:?}");
        assert!(back.has(stop), "{window}: Shift+Tab does not reach {stop}: {back:?}");
    }
    assert_eq!(forward.stops.len(), back.stops.len(), "{forward:?} {back:?}");
    forward.stops.len()
}

/// Opens the Painel of the Ilha's Widget `name`; its window's name.
fn open(koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor, seen: &Seen, name: &str) -> String {
    let widget = koema_comp.run_until(shell, "the Widget", |_, _| widget_of(seen, name));
    seen.click(&widget);
    koema_comp.run_until(shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
    koema_comp.idle(shell);
    format!("{name} do monitor headless-1")
}

fn close(koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor) {
    koema_comp.type_key(KEY_ESC);
    koema_comp.run_until(shell, "the Painel closed", |k, s| k.no_panel(s, None));
}

/// The Wi-Fi with a network that cannot be joined from here as the only one, then with one that can.
#[test]
fn tab_goes_round_the_wifi_when_no_network_can_be_used() {
    use crate::private_nm::{ENTERPRISE, Nm, ap, ap_with};
    let runtime_dir = runtime_dir("tab-rede");
    pin(&runtime_dir, &[]);
    island(&runtime_dir, "[[bar]]\nname = \"main\"\nright = [\"network\", \"quick_settings\"]\n");
    let system = Bus::system(&runtime_dir);
    let nm = Nm::start(
        &system.address,
        Some(true),
        false,
        vec![ap_with(b"Empresa", 70, 1, 0, ENTERPRISE)],
        &[],
    );
    // the row under it in the Ajustes rápidos, for the keyboard to go on to
    let _bluez = private_bluez::Bluez::start(&system.address, Some("on"), Vec::new());
    let seen = Seen::start("shell-tab-rede");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    let (k, s) = (&mut koema_comp, &mut shell);
    let ends = ["switch Wi-Fi", "button Configurações de rede"];

    let painel = open(k, s, &seen, "Rede");
    k.run_until(s, "a network that is off", |_, _| {
        (seen.screen().window(&painel).find("button", "Empresa")).filter(|b| !b.sensitive).cloned()
    });
    let none = both_ways(k, s, &seen, &painel, &ends);
    // one that can be used comes, with the Painel open: the keyboard stops on it
    nm.add_ap(9, ap("Café".as_bytes(), 60, false));
    k.run_until(s, "a network that is on", |_, _| {
        (seen.screen().window(&painel).find("button", "Café")).filter(|b| b.sensitive).cloned()
    });
    let one = both_ways(k, s, &seen, &painel, &[ends[0], ends[1], "button Café"]);
    assert_eq!(one, none + 1);
    nm.remove_ap(9);
    k.run_until(s, "it gone", |_, _| {
        (seen.screen().window(&painel).find("button", "Café").is_none()).then_some(())
    });
    assert_eq!(both_ways(k, s, &seen, &painel, &ends), none);
    close(k, s);
    // the same row in the Ajustes rápidos
    let painel = open(k, s, &seen, "Ajustes rápidos");
    k.run_until(s, "the network", |_, _| {
        let shown = seen.screen().window(&painel);
        shown.find("switch", "Bluetooth").and(shown.find("button", "Empresa")).cloned()
    });
    both_ways(k, s, &seen, &painel, &[ends[0], "switch Bluetooth"]);
}

/// The Bluetooth with its only device, then with that device being connected, which turns it off
/// under the keyboard, and then connected.
#[test]
fn tab_goes_round_the_bluetooth_while_its_only_device_connects() {
    use crate::private_bluez::{Bluez, Connect, device};
    let runtime_dir = runtime_dir("tab-bluetooth");
    pin(&runtime_dir, &[]);
    island(&runtime_dir, "[[bar]]\nname = \"main\"\nright = [\"bluetooth\"]\n");
    let system = Bus::system(&runtime_dir);
    let bluez = Bluez::start(
        &system.address,
        Some("on"),
        vec![device("Fone", "audio-headset", true, false)],
    );
    bluez.script.lock().unwrap().connect = Connect::Waits;
    let seen = Seen::start("shell-tab-bluetooth");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    let (k, s) = (&mut koema_comp, &mut shell);
    let ends = ["switch Bluetooth", "button Configurações de Bluetooth"];

    let painel = open(k, s, &seen, "Bluetooth");
    k.run_until(s, "the device", |_, _| {
        seen.screen().window(&painel).find("button", "Fone").cloned()
    });
    let one = both_ways(k, s, &seen, &painel, &[ends[0], ends[1], "button Fone"]);
    for _ in 0..one {
        if on(&k.read_the_ilha(s, &seen), &painel).as_deref() == Some("button Fone") {
            break;
        }
        k.type_key(KEY_TAB);
        k.idle(s);
    }
    k.type_key(KEY_ENTER);
    k.run_until(s, "the device off", |_, _| {
        (seen.screen().window(&painel).find("button", "Fone")).filter(|b| !b.sensitive).cloned()
    });
    k.idle(s);
    assert_eq!(both_ways(k, s, &seen, &painel, &ends), one - 1);
}

/// The volume with nothing to play on, nothing to record with and nothing playing, whose one control is
/// the footer; then with an output, and with a program too.
#[test]
fn tab_reaches_the_footer_of_the_volume_with_no_device() {
    for (name, sinks) in [("tab-volume-vazio", &[][..]), ("tab-volume", &["a"][..])] {
        let runtime_dir = runtime_dir(name);
        let Some(mut sound) = private_sound::Sound::start(&format!("runtime-{name}"), sinks) else {
            return;
        };
        pin(&runtime_dir, &[]);
        island(&runtime_dir, "[[bar]]\nname = \"main\"\nright = [\"volume\"]\n");
        let seen = Seen::start(&format!("shell-{name}"));
        let mut koema_comp = KoemaComp::new();
        koema_comp.add_monitor("1", (1280, 720));
        let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
        let (k, s) = (&mut koema_comp, &mut shell);
        let painel = open(k, s, &seen, "Volume");
        k.run_until(s, "its parts", |_, _| {
            let shown = seen.screen().window(&painel);
            (shown.says("Nenhuma saída de som") == sinks.is_empty() && shown.says("Aplicativos")).then_some(())
        });
        let footer = "button Configurações de som";
        if sinks.is_empty() {
            for keys in [FORWARD, BACK] {
                let lap = lap(k, s, &seen, &painel, keys);
                assert_eq!(lap.stops, [footer], "{}", seen.screen().window(&painel).dump());
            }
        } else {
            let none = both_ways(k, s, &seen, &painel, &[footer, "button Silenciar a"]);
            // a program that plays: the list of programs, which is hidden without one, has two stops
            sound.play("Um", &[]);
            k.run_until(s, "the program", |_, _| {
                seen.screen().window(&painel).find("slider", "Volume de Um").cloned()
            });
            k.idle(s);
            let one = both_ways(k, s, &seen, &painel, &[footer, "slider Volume de Um"]);
            assert_eq!(one, none + 2);
        }
    }
}

/// The search for a city with none found, then with some.
#[test]
fn tab_goes_round_the_search_for_a_city_with_none_found() {
    let mut scene = weather_widget::Scene::start("tab-clima", "\"quick_settings\"", None);
    scene.open();
    scene.koema_comp.idle(&mut scene.shell);
    let field = "text box Buscar cidade";
    let window = weather_widget::PAINEL;
    let none = both_ways(&mut scene.koema_comp, &mut scene.shell, &scene.seen, window, &[field]);
    scene.type_text("lis");
    let city = "Lisboa, Distrito de Lisboa, Portugal";
    scene.until("the cities", |seen| {
        weather_widget::painel(seen).find("list item", city).cloned()
    });
    let some = both_ways(&mut scene.koema_comp, &mut scene.shell, &scene.seen, window, &[field]);
    assert!(some > none, "the cities are a stop: {some}, {none}");
}

/// The Barra de Tarefas with no icon of an app in it, and with two: its own keys stop at the ends.
#[test]
fn tab_goes_along_the_bar_with_no_icon_on_it_and_with_two() {
    let runtime_dir = runtime_dir("tab-barra");
    pin(&runtime_dir, &[]);
    let seen = Seen::start("shell-tab-barra");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    let (k, s) = (&mut koema_comp, &mut shell);
    k.run_until(s, "the bar", |k, s| k.bars_with_blur(s, 3));
    let mut counts = Vec::new();
    let mut windows = Vec::new();
    for titles in [&[][..], &["Primeira", "Segunda"][..]] {
        for title in titles {
            windows.push(TestWindow::open(k, s, &format!("org.koemaos.{title}"), title));
        }
        k.idle(s);
        k.chord(&[56, 48]);
        k.run_until(s, "the bar with the keyboard", |k, s| k.taskbar_with_the_keyboard(s));
        k.type_key(KEY_HOME);
        k.idle(s);
        let name = (k.read_the_ilha(s, &seen).nodes().iter())
            .filter(|node| node.role == "window")
            .map(|node| node.name.clone())
            .find(|name| name.starts_with("Barra de Tarefas"))
            .expect("the bar's window");
        let forward = lap(k, s, &seen, &name, FORWARD);
        let back = lap(k, s, &seen, &name, BACK);
        assert!(!forward.round && !back.round, "{forward:?} {back:?}");
        assert!(forward.has("button Menu Iniciar"));
        let reversed: Vec<_> = back.stops.iter().rev().collect();
        assert_eq!(forward.stops.iter().collect::<Vec<_>>(), reversed);
        counts.push(forward.stops.len());
        k.type_key(KEY_ESC);
        k.idle(s);
    }
    assert!(counts[0] > 2 && counts[1] == counts[0] + 2, "{counts:?}");
}

/// The Menu Iniciar with its apps, with one found and with none.
#[test]
fn tab_goes_round_the_menu_iniciar_with_nothing_found() {
    let runtime_dir = runtime_dir("tab-menu");
    pin(&runtime_dir, &[]);
    pictures::menu::install_apps(&runtime_dir);
    let seen = Seen::start("shell-tab-menu");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", (1920, 1080));
    let data_dirs = format!("XDG_DATA_DIRS={}", system_data_without_apps(&runtime_dir).display());
    let command = [data_dirs.as_str(), env!("CARGO_BIN_EXE_koema-shell")];
    let mut shell = started_as_the_shell(&runtime_dir, Some("cairo"), None, Some(&seen), &command);
    let (k, s) = (&mut koema_comp, &mut shell);
    k.run_until(s, "the bar", |k, s| k.bars_with_blur(s, 3));
    let window = "Menu Iniciar do monitor headless-1";
    let field = "text box Buscar aplicativos";
    let mut counts = Vec::new();
    for (text, shown) in [("", "Terminal"), ("terminal", "Terminal"), ("zzz", "Nenhum aplicativo encontrado")] {
        k.chord(&[56, 31]);
        k.run_until(s, "the Menu", |k, s| k.panel_with_the_keyboard(s));
        k.idle(s);
        k.type_text(text);
        k.run_until(s, shown, |_, _| {
            (seen.screen().window(window).nodes().iter().any(|node| node.name == shown)).then_some(())
        });
        k.idle(s);
        counts.push(both_ways(k, s, &seen, window, &[field]));
        k.type_key(KEY_ESC);
        k.idle(s);
        if !text.is_empty() {
            k.type_key(KEY_ESC);
        }
        k.run_until(s, "the Menu closed", |k, s| k.no_panel(s, None));
    }
    assert_eq!(counts[1], counts[2] + 1, "the app found is a stop: {counts:?}");
}

/// The Histórico with a Notificação and emptied, and an event's editor.
#[test]
fn tab_goes_round_the_historico_and_the_editor_of_an_event() {
    let runtime_dir = runtime_dir("tab-historico");
    pin(&runtime_dir, &[]);
    island(&runtime_dir, "[[bar]]\nname = \"main\"\nleft = [\"notifications\", \"calendar\"]\n");
    let bus = Bus::start("with-koema-comp-tab-historico");
    let probe = bus.connect();
    let seen = Seen::start("shell-tab-historico");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    let (k, s) = (&mut koema_comp, &mut shell);
    k.run_until(s, "the shell answering", |k, s| {
        k.islands(s, 1).filter(|_| owner(&probe, "org.freedesktop.Notifications").is_some())
    });
    // the Widget is on the Ilha only while there is a Notificação
    notify(&bus, "uma", 500, 1);
    k.run_until(s, "its Aviso", |k, _| k.avisos_when(1));
    k.run_until(s, "its Aviso gone", |k, _| k.avisos_when(0));
    let painel = open(k, s, &seen, "Notificações");
    let one = both_ways(k, s, &seen, &painel, &[]);
    let clear = (seen.screen().window(&painel))
        .find("button", "Limpar")
        .cloned()
        .expect("the button that empties it");
    seen.click(&clear);
    k.run_until(s, "it emptied", |_, _| {
        seen.screen().window(&painel).says("Nenhuma notificação").then_some(())
    });
    let none = lap(k, s, &seen, &painel, FORWARD);
    assert!(!none.stops.is_empty() && none.stops.len() < one, "{none:?}");
    close(k, s);

    let painel = open(k, s, &seen, "Calendário");
    let new = k.run_until(s, "the button of a new event", |_, _| {
        seen.screen().window(&painel).find("button", "Novo evento").cloned()
    });
    seen.click(&new);
    k.run_until(s, "the editor", |_, _| {
        seen.screen().window(&painel).find("text box", "Notas").cloned()
    });
    k.idle(s);
    both_ways(k, s, &seen, &painel, &["text box Notas"]);
}

/// The month with a day that has no event.
#[test]
fn tab_goes_round_the_month_on_a_day_with_no_event() {
    let runtime_dir = runtime_dir("tab-mes");
    pin(&runtime_dir, &[]);
    island(&runtime_dir, "[[bar]]\nname = \"main\"\nleft = [\"calendar\"]\n");
    let seen = Seen::start("shell-tab-mes");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    let (k, s) = (&mut koema_comp, &mut shell);
    let painel = open(k, s, &seen, "Calendário");
    k.run_until(s, "the empty day", |_, _| {
        (seen.screen().window(&painel).says("Nenhum evento neste dia")).then_some(())
    });
    both_ways(k, s, &seen, &painel, &["button Novo evento"]);
}

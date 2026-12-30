//! The Painéis of the Ilha's network, Bluetooth, media and notifications Widgets, against the
//! real shell on a headless Koema Comp, each over fakes on the test's own buses: NetworkManager and
//! BlueZ on a private system bus, a player and the Notificações on a private session bus. A
//! click on the Widget opens the Painel, which has what the Ajustes rápidos have of that, and the
//! way to the page of the Painel de Configurações; the Ajustes rápidos are still what the bar's
//! button opens.

use super::*;

const KEY_ESC: u32 = 1;
const KEY_TAB: u32 = 15;
const KEY_ENTER: u32 = 28;
const SIZE: (i32, i32) = (1280, 720);

/// The Painel a Widget of the Ilha opens, named as the accessibility tree names its window.
pub fn window(seen: &Seen, name: &str) -> seen::Screen {
    seen.screen().window(&format!("{name} do monitor headless-1"))
}

/// A stand-in for the Painel de Configurações in the runtime folder, which records what it was
/// asked to open in `painel-asked`: the file there is the arguments, once it was started.
fn stand_in_for_the_settings(runtime_dir: &std::path::Path) -> std::path::PathBuf {
    let bin = runtime_dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let asked = runtime_dir.join("painel-asked");
    executable_file::write_executable(
        bin.join("koema-painel"),
        format!("#!/bin/sh\necho \"$@\" > \"{}\"\n", asked.display()),
    );
    asked
}

/// Presses Tab until the `role` `name` of the Painel `window` has the keyboard.
fn tab_to(
    koema_comp: &mut KoemaComp,
    shell: &mut ShellSupervisor,
    seen: &Seen,
    window: &str,
    role: &str,
    name: &str,
) {
    for _ in 0..16 {
        if window_node_focused(seen, window, role, name) {
            return;
        }
        koema_comp.type_key(KEY_TAB);
        koema_comp.idle(shell);
    }
    let screen = self::window(seen, window);
    panic!("the keyboard never reached {role} {name}: {}", screen.dump());
}

fn window_node_focused(seen: &Seen, window: &str, role: &str, name: &str) -> bool {
    self::window(seen, window)
        .find(role, name)
        .is_some_and(|node| node.focused)
}

/// The Ilha's Widget `name` on the first monitor, once the shell has made it.
fn widget(koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor, seen: &Seen, name: &str) -> seen::Node {
    koema_comp.run_until(shell, "the Widget", |_, _| {
        island_window(&seen.screen(), "main", "headless-1")
            .find("button", name)
            .cloned()
    })
}

/// The Painel of the Wi-Fi: the row of the Ajustes rápidos with the networks, the switch that
/// turns the Wi-Fi off and on, and the footer that leads to the network's page.
#[test]
fn the_ilhas_network_opens_the_wifi_painel_with_the_networks_the_switch_and_the_page() {
    use crate::private_nm::{Nm, ap};
    let runtime_dir = runtime_dir("painel-rede");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nright = [\"network\", \"quick_settings\"]\n",
    );
    let asked = stand_in_for_the_settings(&runtime_dir);
    let system = Bus::system(&runtime_dir);
    let aps = vec![ap(b"Casa", 70, true), ap("Café da esquina".as_bytes(), 60, false)];
    let nm = Nm::start(&system.address, Some(true), false, aps, &[(b"Casa", true)]);
    let seen = Seen::start("shell-painel-rede");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    let widget = widget(&mut koema_comp, &mut shell, &seen, "Rede");
    let bars = koema_comp.run_until(&mut shell, "the Ilha", |k, s| k.islands(s, 1));
    let below = bars[0][0].geometry.loc.y + bars[0][0].geometry.size.h + 8;
    // the Tema, with the rules of the new Painéis, is read without an error: there is no strip
    // of configuration errors on the screen
    koema_comp.idle(&mut shell);
    assert!(
        koema_comp.no_error_strip(),
        "an error of configuration is on the screen"
    );

    // the Painel opens below the Ilha, as the Painel do volume does, with the Widget marked open
    seen.click(&widget);
    let open = koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
    assert_eq!(open.geometry.loc.y, below);
    let painel = || window(&seen, "Rede");
    let casa = koema_comp.run_until(&mut shell, "the networks", |_, _| {
        painel().find("button", "Casa").filter(|b| b.sensitive).cloned()
    });
    assert!(
        painel().find("button", "Café da esquina").is_some(),
        "{}",
        painel().dump()
    );
    assert_eq!(seen.description(&casa), "com senha");
    let widget_now = widget_of(&seen, "Rede").expect("the Widget");
    assert!(widget_now.expanded, "the Widget says its Painel is open");
    let switch = || painel().find("switch", "Wi-Fi").cloned().expect("the switch");
    assert!(switch().chosen && switch().sensitive);
    let footer = painel()
        .find("button", "Configurações de rede")
        .cloned()
        .expect("the way to the network's page");
    assert!(footer.sensitive);

    // the switch turns the Wi-Fi off, and the Painel says so and stays; the footer stays too
    seen.click(&switch());
    koema_comp.run_until(&mut shell, "off", |k, s| {
        k.panel_with_the_keyboard(s)?;
        (!nm.wifi_enabled() && painel().says("Desligado") && painel().find("button", "Casa").is_none())
            .then_some(())
    });
    assert!(painel().find("button", "Configurações de rede").is_some());
    seen.click(&switch());
    koema_comp.run_until(&mut shell, "on again", |_, _| {
        (nm.wifi_enabled() && painel().find("button", "Casa").is_some()).then_some(())
    });

    // a click on the footer opens the page and takes the Painel away
    seen.click(&painel().find("button", "Configurações de rede").cloned().unwrap());
    koema_comp.run_until(&mut shell, "the page asked, the Painel gone", |k, s| {
        k.no_panel(s, None)?;
        let said = std::fs::read_to_string(&asked).ok()?;
        (said.trim() == "--pagina network").then_some(())
    });
    std::fs::remove_file(&asked).unwrap();

    // from the keyboard: Esc closes the Painel; reopened, Tab reaches the footer and Enter works
    seen.click(&widget_of(&seen, "Rede").unwrap());
    koema_comp.run_until(&mut shell, "the Painel again", |k, s| {
        k.panel_with_the_keyboard(s)
    });
    koema_comp.type_key(KEY_ESC);
    koema_comp.run_until(&mut shell, "closed by Esc", |k, s| k.no_panel(s, None));
    seen.click(&widget_of(&seen, "Rede").unwrap());
    koema_comp.run_until(&mut shell, "the Painel once more", |k, s| {
        k.panel_with_the_keyboard(s)
    });
    koema_comp.run_until(&mut shell, "the networks", |_, _| {
        painel().find("button", "Casa").cloned()
    });
    tab_to(
        &mut koema_comp,
        &mut shell,
        &seen,
        "Rede",
        "button",
        "Configurações de rede",
    );
    koema_comp.type_key(KEY_ENTER);
    koema_comp.run_until(&mut shell, "the page asked by Enter", |k, s| {
        k.no_panel(s, None)?;
        (std::fs::read_to_string(&asked).ok()?.trim() == "--pagina network").then_some(())
    });

    // and the Ajustes rápidos, from the bar's other Widget, still have the Wi-Fi row
    let quick = widget_of(&seen, "Ajustes rápidos").expect("the other Widget");
    seen.click(&quick);
    koema_comp.run_until(&mut shell, "the Ajustes rápidos with the networks", |k, s| {
        k.panel_with_the_keyboard(s)?;
        let painel = window(&seen, "Ajustes rápidos");
        (painel.find("switch", "Wi-Fi").is_some() && painel.find("button", "Casa").is_some()).then_some(())
    });
}

/// The Ilha's Widget `name`, as the tree has it now.
pub fn widget_of(seen: &Seen, name: &str) -> Option<seen::Node> {
    island_window(&seen.screen(), "main", "headless-1")
        .find("button", name)
        .cloned()
}

/// The Painel do Bluetooth: the paired devices and the switch, a click that connects, the page of
/// the Bluetooth's settings, and BlueZ going away with the Painel open, which the Painel says.
#[test]
fn the_ilhas_bluetooth_opens_its_painel_with_the_devices_the_switch_and_the_page() {
    use crate::private_bluez::{Bluez, device};
    let runtime_dir = runtime_dir("painel-bluetooth");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nright = [\"bluetooth\"]\n",
    );
    let asked = stand_in_for_the_settings(&runtime_dir);
    let system = Bus::system(&runtime_dir);
    let devices = vec![
        device("Fone de ouvido", "audio-headset", true, false),
        device("Teclado", "input-keyboard", true, true),
        device("De passagem", "phone", false, false),
    ];
    let bluez = Bluez::start(&system.address, Some("on"), devices);
    let seen = Seen::start("shell-painel-bluetooth");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    let widget = widget(&mut koema_comp, &mut shell, &seen, "Bluetooth");
    let bars = koema_comp.run_until(&mut shell, "the Ilha", |k, s| k.islands(s, 1));
    let below = bars[0][0].geometry.loc.y + bars[0][0].geometry.size.h + 8;

    seen.click(&widget);
    let open = koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
    assert_eq!(open.geometry.loc.y, below);
    let painel = || window(&seen, "Bluetooth");
    let fone = koema_comp.run_until(&mut shell, "the devices", |_, _| {
        painel()
            .find("button", "Fone de ouvido")
            .filter(|b| b.sensitive)
            .cloned()
    });
    assert!(painel().find("button", "Teclado").is_some());
    assert!(
        painel().find("button", "De passagem").is_none(),
        "not paired, not listed: pairing is on the page"
    );
    assert!(widget_of(&seen, "Bluetooth").unwrap().expanded);
    let switch = || painel().find("switch", "Bluetooth").cloned().expect("the switch");
    assert!(switch().chosen && switch().sensitive);

    // a click on a device connects it, and the Painel stays
    seen.click(&fone);
    koema_comp.run_until(&mut shell, "connected", |k, s| {
        k.panel_with_the_keyboard(s)?;
        bluez.connected(1).then_some(())
    });

    // the footer leads to the Bluetooth's page, and the Painel goes
    seen.click(
        &painel()
            .find("button", "Configurações de Bluetooth")
            .cloned()
            .expect("the footer"),
    );
    koema_comp.run_until(&mut shell, "the page asked, the Painel gone", |k, s| {
        k.no_panel(s, None)?;
        (std::fs::read_to_string(&asked).ok()?.trim() == "--pagina bluetooth").then_some(())
    });

    // BlueZ goes with the Painel open: the Painel says so, dimmed, and the way to the page stays
    seen.click(&widget_of(&seen, "Bluetooth").unwrap());
    koema_comp.run_until(&mut shell, "the Painel again", |k, s| {
        k.panel_with_the_keyboard(s)
    });
    bluez.service.quit();
    let absent = "O serviço de Bluetooth não está rodando";
    koema_comp.run_until(&mut shell, "the service gone", |_, _| {
        (painel().says(absent) && !switch().sensitive && painel().find("button", "Teclado").is_none())
            .then_some(())
    });
    assert!(
        koema_comp.panel_with_the_keyboard(&shell).is_some(),
        "the Painel stays"
    );
    let footer = painel()
        .find("button", "Configurações de Bluetooth")
        .cloned()
        .expect("the footer, with no service");
    assert!(footer.sensitive, "the page can still be opened");
}

/// A PNG of `width` by `height` in `path`: a gradient, which a cover that is cropped shows.
fn write_cover(path: &std::path::Path, width: u32, height: u32) {
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    let pixels: Vec<u8> = (0..height)
        .flat_map(|y| (0..width).flat_map(move |x| [(x * 255 / width) as u8, (y * 255 / height) as u8, 160]))
        .collect();
    writer.write_image_data(&pixels).unwrap();
}

/// The Painel de mídia: the cover of a local file, the title and the artists whole, and the
/// buttons that reach the player, by the pointer and by the keyboard; it follows the player (a
/// song from the next file, a cover that is not a local file) and says so when the player goes.
#[test]
fn the_ilhas_media_opens_its_painel_with_the_cover_the_words_and_the_buttons() {
    use crate::fake_player::{FakePlayer, State, song};
    use glib::variant::ToVariant;
    let runtime_dir = runtime_dir("painel-midia");
    pin(&runtime_dir, &[]);
    island(&runtime_dir, "[[bar]]\nname = \"main\"\nright = [\"media\"]\n");
    // a name with a space, which the URL spells with %20
    let cover = runtime_dir.join("capa do disco.png");
    write_cover(&cover, 120, 80);
    let url = format!("file://{}", cover.display()).replace(' ', "%20");
    let bus = Bus::start("painel-midia");
    let mut state = State {
        can_go_previous: false,
        ..song("Águas de Março", &["Elis Regina", "Tom Jobim"], "Playing")
    };
    state.metadata.insert("mpris:artUrl".to_owned(), url.to_variant());
    let player = FakePlayer::start(&bus.address, "org.mpris.MediaPlayer2.fake", state);
    let seen = Seen::start("shell-painel-midia");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    let song = "Águas de Março – Elis Regina, Tom Jobim";
    let widget = widget(&mut koema_comp, &mut shell, &seen, song);
    let bars = koema_comp.run_until(&mut shell, "the Ilha", |k, s| k.islands(s, 1));
    let below = bars[0][0].geometry.loc.y + bars[0][0].geometry.size.h + 8;

    // the title of the Widget opens the Painel, below the Ilha
    seen.click(&widget);
    let open = koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
    assert_eq!(open.geometry.loc.y, below);
    let painel = || window(&seen, "Mídia");
    koema_comp.run_until(&mut shell, "the words", |_, _| {
        painel().says("Águas de Março").then_some(())
    });
    let image = koema_comp.run_until(&mut shell, "the cover", |_, _| {
        painel().find("image", "Capa").cloned()
    });
    let (_, _, width, height) = seen.extents(&image);
    assert_eq!((width, height), (96, 96), "a square, cropped from 120 by 80");
    assert!(painel().says("Águas de Março"), "{}", painel().dump());
    assert!(painel().says("Elis Regina, Tom Jobim"));
    assert!(widget_of(&seen, song).unwrap().expanded);
    let button = |name: &str| painel().find("button", name).cloned();
    assert!(!button("Anterior").unwrap().sensitive, "the player cannot");
    assert!(button("Próxima").unwrap().sensitive);

    // the buttons ask the player: by the pointer, and by the keyboard
    seen.click(&button("Pausar").unwrap());
    koema_comp.run_until(&mut shell, "paused", |_, _| {
        (player.calls() == ["Pause"]).then_some(())
    });
    player.set(|state| state.status = "Paused");
    koema_comp.run_until(&mut shell, "the button to continue", |_, _| button("Continuar"));
    tab_to(&mut koema_comp, &mut shell, &seen, "Mídia", "button", "Próxima");
    koema_comp.type_key(KEY_ENTER);
    koema_comp.run_until(&mut shell, "the player asked for the next", |_, _| {
        (player.calls() == ["Pause", "Next"]).then_some(())
    });

    // the Painel follows the player: another song, whose cover is from the network, which cannot
    // be fetched (the test's server is a port nobody listens on): the place of a cover stays
    player.set(|state| {
        state
            .metadata
            .insert("xesam:title".to_owned(), "Outra canção".to_variant());
        state.metadata.insert(
            "mpris:artUrl".to_owned(),
            "https://203.0.113.9/capa.jpg".to_variant(),
        );
    });
    koema_comp.run_until(&mut shell, "the new song", |_, _| {
        (painel().says("Outra canção")
            && painel().find("image", "Capa").is_none()
            && painel().find("image", "Sem capa").is_some())
        .then_some(())
    });

    // no player: the Painel says so, the buttons dimmed, and it stays until it is closed
    player.quit();
    koema_comp.run_until(&mut shell, "no player", |_, _| {
        (painel().says("Nenhum tocador") && !button("Próxima")?.sensitive).then_some(())
    });
    assert!(
        koema_comp.panel_with_the_keyboard(&shell).is_some(),
        "the Painel stays"
    );
    assert!(!button("Continuar").unwrap().sensitive && !button("Anterior").unwrap().sensitive);
    koema_comp.type_key(KEY_ESC);
    koema_comp.run_until(&mut shell, "closed by Esc", |k, s| k.no_panel(s, None));
}

/// The Painel das notificações: the Histórico of the Painel do calendário, the same one, with the
/// Não perturbe and the Limpar and no month. It follows a Notificação that arrives, also after
/// the calendar's Painel was open before it; the Não perturbe goes along with the Ilha's Widget;
/// emptied, it says so and stays.
#[test]
fn the_ilhas_notifications_open_the_historico_the_calendar_has_and_follow_it() {
    const NAME: &str = "org.freedesktop.Notifications";
    let runtime_dir = runtime_dir("painel-notificacoes");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nleft = [\"notifications\", \"do_not_disturb\", \"calendar\"]\n",
    );
    let bus = Bus::start("with-koema-comp-painel-notificacoes");
    let probe = bus.connect();
    let seen = Seen::start("shell-painel-notificacoes");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    koema_comp.run_until(&mut shell, "the shell answering", |k, s| {
        k.islands(s, 1).filter(|_| owner(&probe, NAME).is_some())
    });
    for (summary, count) in [("uma", 1), ("duas", 2)] {
        notify(&bus, summary, 500, 1);
        koema_comp.run_until(&mut shell, "its Aviso", |k, _| k.avisos_when(1));
        koema_comp.run_until(&mut shell, "its Aviso gone", |k, _| k.avisos_when(0));
        koema_comp.run_until(&mut shell, "counted", |_, _| {
            let said = format!("{count} notificaç");
            island_window(&seen.screen(), "main", "headless-1")
                .find("button", "Notificações")
                .filter(|button| seen.description(button).starts_with(&said))
                .map(|_| ())
        });
    }
    let bars = koema_comp.run_until(&mut shell, "the Ilha", |k, s| k.islands(s, 1));
    let below = bars[0][0].geometry.loc.y + bars[0][0].geometry.size.h + 8;
    let count = widget(&mut koema_comp, &mut shell, &seen, "Notificações");

    // the calendar's Painel first: the Histórico under the month
    let calendar = widget_of(&seen, "Calendário").expect("the calendar Widget");
    seen.click(&calendar);
    koema_comp.run_until(&mut shell, "the calendar's Painel", |k, s| {
        k.panel_with_the_keyboard(s)?;
        let painel = window(&seen, "Calendário");
        (painel.says("uma") && painel.says("duas")).then_some(())
    });

    // the count's Painel takes its place: the same two, and no month
    seen.click(&count);
    let open = koema_comp.run_until(&mut shell, "the Painel of the count", |k, s| {
        k.panel_with_the_keyboard(s)
            .filter(|_| window(&seen, "Notificações").says("duas"))
    });
    assert_eq!(open.geometry.loc.y, below);
    let painel = || window(&seen, "Notificações");
    assert!(painel().says("uma"), "{}", painel().dump());
    assert!(painel().find("button", "Novo evento").is_none(), "no month here");
    assert!(widget_of(&seen, "Notificações").unwrap().expanded);
    let switch = || {
        painel()
            .find("switch", "Não perturbe")
            .cloned()
            .expect("the switch")
    };
    assert!(switch().sensitive && !switch().chosen);
    assert!(painel().find("button", "Limpar").is_some());

    // one that arrives now is in this Painel, and not only in the one before it
    notify(&bus, "nova", 500, 1);
    koema_comp.run_until(&mut shell, "the new one in the Painel", |_, _| {
        painel().says("nova").then_some(())
    });

    // the Não perturbe goes along with the Widget of the Ilha, both ways
    let quiet = || widget_toggle(&seen, "Não perturbe");
    seen.click(&switch());
    koema_comp.run_until(&mut shell, "both on", |_, _| {
        (switch().chosen && quiet()?.chosen).then_some(())
    });
    seen.click(&quiet().unwrap());
    koema_comp.run_until(&mut shell, "both off", |_, _| {
        (!switch().chosen && !quiet()?.chosen).then_some(())
    });

    // emptied: the Painel says so and stays, and Esc closes it
    seen.click(&painel().find("button", "Limpar").cloned().unwrap());
    koema_comp.run_until(&mut shell, "empty", |_, _| {
        painel().says("Nenhuma notificação").then_some(())
    });
    koema_comp.idle(&mut shell);
    assert!(
        koema_comp.panel_with_the_keyboard(&shell).is_some(),
        "the Painel stays"
    );
    koema_comp.type_key(KEY_ESC);
    koema_comp.run_until(&mut shell, "closed by Esc", |k, s| k.no_panel(s, None));
}

/// The Ilha's toggle button `name`, as the tree has it now.
fn widget_toggle(seen: &Seen, name: &str) -> Option<seen::Node> {
    island_window(&seen.screen(), "main", "headless-1")
        .find("toggle button", name)
        .cloned()
}

/// With the text at 1,5 on a monitor of 720 px: the Wi-Fi's Painel with forty networks and the
/// field of a password, the Bluetooth's with twenty devices, and the Painel das notificações with a
/// full Histórico are each on the monitor, below the Ilha and above the bar, and none is wider than
/// the Painel do volume's 360 px.
#[test]
fn the_painels_fit_a_monitor_of_720_with_the_text_at_one_and_a_half() {
    use crate::private_bluez::{Bluez, device};
    use crate::private_nm::{Nm, ap};
    const NAME: &str = "org.freedesktop.Notifications";
    let large = "[accessibility]\ntext_scale = 1.5\n";
    let fits = |koema_comp: &KoemaComp, shell: &ShellSupervisor| {
        let panel = koema_comp
            .panel_with_the_keyboard(shell)
            .expect("the Painel")
            .geometry;
        assert_eq!(panel.size.w, 360, "as wide as the Painel do volume: {panel:?}");
        assert!(
            panel.loc.y >= 56 && panel.loc.y + panel.size.h <= SIZE.1 - BAR,
            "between the Ilha and the bar: {panel:?}"
        );
    };

    // the Wi-Fi: forty networks, and the field that asks the password of a new one
    {
        let runtime_dir = runtime_dir("painel-cabe-rede");
        pin(&runtime_dir, &[]);
        island(&runtime_dir, "[[bar]]\nname = \"main\"\nright = [\"network\"]\n");
        std::fs::write(runtime_dir.join("config/koema/appearance.toml"), large).unwrap();
        let system = Bus::system(&runtime_dir);
        let mut aps = vec![ap(b"Nova", 90, true)];
        aps.extend((0..40).map(|n| ap(format!("Rede {n:02}").as_bytes(), 40, true)));
        let _nm = Nm::start(&system.address, Some(true), false, aps, &[]);
        let seen = Seen::start("shell-painel-cabe-rede");
        let mut koema_comp = KoemaComp::new();
        koema_comp.add_monitor("1", SIZE);
        let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
        let widget = widget(&mut koema_comp, &mut shell, &seen, "Rede");
        seen.click(&widget);
        koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
        let nova = koema_comp.run_until(&mut shell, "the networks", |_, _| {
            window(&seen, "Rede").find("button", "Nova").cloned()
        });
        seen.click(&nova);
        koema_comp.run_until(&mut shell, "the field", |_, _| {
            window(&seen, "Rede").find("button", "Conectar").map(|_| ())
        });
        koema_comp.idle(&mut shell);
        fits(&koema_comp, &shell);
    }

    // the Bluetooth: twenty devices
    {
        let runtime_dir = runtime_dir("painel-cabe-bluetooth");
        pin(&runtime_dir, &[]);
        island(
            &runtime_dir,
            "[[bar]]\nname = \"main\"\nright = [\"bluetooth\"]\n",
        );
        std::fs::write(runtime_dir.join("config/koema/appearance.toml"), large).unwrap();
        let system = Bus::system(&runtime_dir);
        let devices = (0..20)
            .map(|n| device(&format!("Aparelho {n:02}"), "audio-headset", true, n == 0))
            .collect();
        let _bluez = Bluez::start(&system.address, Some("on"), devices);
        let seen = Seen::start("shell-painel-cabe-bluetooth");
        let mut koema_comp = KoemaComp::new();
        koema_comp.add_monitor("1", SIZE);
        let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
        let widget = widget(&mut koema_comp, &mut shell, &seen, "Bluetooth");
        seen.click(&widget);
        koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
        koema_comp.run_until(&mut shell, "the devices", |_, _| {
            window(&seen, "Bluetooth")
                .find("button", "Aparelho 19")
                .map(|_| ())
        });
        koema_comp.idle(&mut shell);
        fits(&koema_comp, &shell);
    }

    // the Histórico: twelve Notificações, more than the list shows
    {
        let runtime_dir = runtime_dir("painel-cabe-notificacoes");
        pin(&runtime_dir, &[]);
        island(
            &runtime_dir,
            "[[bar]]\nname = \"main\"\nright = [\"notifications\"]\n",
        );
        std::fs::write(runtime_dir.join("config/koema/appearance.toml"), large).unwrap();
        let bus = Bus::start("with-koema-comp-painel-cabe-notificacoes");
        let probe = bus.connect();
        let seen = Seen::start("shell-painel-cabe-notificacoes");
        let mut koema_comp = KoemaComp::new();
        koema_comp.add_monitor("1", SIZE);
        let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
        koema_comp.run_until(&mut shell, "the shell answering", |k, s| {
            k.islands(s, 1).filter(|_| owner(&probe, NAME).is_some())
        });
        for _ in 0..12 {
            notify(&bus, "uma", 500, 1);
            koema_comp.run_until(&mut shell, "its Aviso", |k, _| k.avisos_when(1));
            koema_comp.run_until(&mut shell, "its Aviso gone", |k, _| k.avisos_when(0));
        }
        let count = widget(&mut koema_comp, &mut shell, &seen, "Notificações");
        seen.click(&count);
        koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
        koema_comp.run_until(&mut shell, "the Histórico", |_, _| {
            window(&seen, "Notificações").says("uma").then_some(())
        });
        koema_comp.idle(&mut shell);
        fits(&koema_comp, &shell);
    }
}

/// The Painel de mídia is as wide as the others whatever the title and the artists say and
/// whatever size the text has: what is long is cut, not given more room.
#[test]
fn the_media_painel_keeps_its_width_with_long_words_and_the_text_at_one_and_a_half() {
    use crate::fake_player::{FakePlayer, song};
    let runtime_dir = runtime_dir("painel-midia-largo");
    pin(&runtime_dir, &[]);
    island(&runtime_dir, "[[bar]]\nname = \"main\"\nright = [\"media\"]\n");
    std::fs::write(
        runtime_dir.join("config/koema/appearance.toml"),
        "[accessibility]\ntext_scale = 1.5\n",
    )
    .unwrap();
    let bus = Bus::start("painel-midia-largo");
    let _player = FakePlayer::start(
        &bus.address,
        "org.mpris.MediaPlayer2.fake",
        song(
            "Uma canção de nome tão comprido que não cabe numa linha só do Painel",
            &["Banda de Exemplo e Seus Convidados Especiais", "Outra Pessoa"],
            "Playing",
        ),
    );
    let seen = Seen::start("shell-painel-midia-largo");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    let widget = koema_comp.run_until(&mut shell, "the Widget", |_, _| {
        island_window(&seen.screen(), "main", "headless-1")
            .all("button")
            .into_iter()
            .find(|button| button.name.starts_with("Uma canção de nome"))
            .cloned()
    });
    seen.click(&widget);
    koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
    koema_comp.run_until(&mut shell, "its words", |_, _| {
        window(&seen, "Mídia")
            .all("label")
            .iter()
            .any(|label| label.name.starts_with("Banda de Exemplo"))
            .then_some(())
    });
    koema_comp.idle(&mut shell);
    let panel = koema_comp.panel_with_the_keyboard(&shell).unwrap().geometry;
    assert_eq!(panel.size.w, 360, "as wide as the Painel do volume: {panel:?}");
    assert!(panel.loc.y + panel.size.h <= SIZE.1 - BAR, "{panel:?}");
}

/// The lyrics a player announces, with only the first switch on: the Ilha sings the line, the
/// Painel de mídia has the whole text with the line sung now apart, and the stand-in server of the
/// test, where the Widget would ask if it asked anything, never hears from it.
#[test]
fn the_ilha_sings_the_announced_line_and_the_painel_has_the_lyrics_with_no_request() {
    use crate::fake_player::{FakePlayer, song};
    use crate::stand_in::{Reply, Server};
    use glib::variant::ToVariant;
    let server = Server::start(|_, _| Reply::Status(500));
    let runtime_dir = runtime_dir("letras-anunciada");
    pin(&runtime_dir, &[]);
    island(&runtime_dir, "[[bar]]\nname = \"main\"\nright = [\"media\"]\n");
    std::fs::write(runtime_dir.join("config/koema/media.toml"), "lyrics = true\n").unwrap();
    std::fs::write(runtime_dir.join("media-server"), server.target()).unwrap();
    let bus = Bus::start("letras-anunciada");
    let mut state = song("Faixa Inventada", &["Ana Inventada"], "Playing");
    state.metadata.insert("mpris:length".to_owned(), 400_000_000i64.to_variant());
    state.position_us = 1_000_000;
    state.metadata.insert(
        "xesam:asText".to_owned(),
        "[00:00.00]primeiro verso inventado\n[05:00.00]segundo verso inventado".to_variant(),
    );
    let _player = FakePlayer::start(&bus.address, "org.mpris.MediaPlayer2.fake", state);
    let seen = Seen::start("shell-letras-anunciada");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    let song = "Faixa Inventada – Ana Inventada";
    let widget = widget(&mut koema_comp, &mut shell, &seen, song);
    // the line sung now, beside the buttons
    koema_comp.run_until(&mut shell, "the sung line", |_, _| {
        island_window(&seen.screen(), "main", "headless-1")
            .says("primeiro verso inventado")
            .then_some(())
    });
    seen.click(&widget);
    koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
    let painel = || window(&seen, "Mídia");
    koema_comp.run_until(&mut shell, "the lyrics", |_, _| {
        (painel().says("primeiro verso inventado") && painel().says("segundo verso inventado")).then_some(())
    });
    assert!(!painel().says("Letra do lrclib.net"), "announced by the player: no service to credit");
    assert_eq!(server.count(), 0, "nothing was asked of the network");
}

/// A verse and its translation at one time: the Ilha sings the verse, and the Painel de mídia, which has
/// both, keeps the last of the two as the line sung now, larger than the other.
#[test]
fn of_a_verse_and_its_translation_the_ilha_sings_the_first_and_the_painel_marks_the_last() {
    use crate::fake_player::{FakePlayer, song};
    use glib::variant::ToVariant;
    let runtime_dir = runtime_dir("letras-traducao");
    pin(&runtime_dir, &[]);
    island(&runtime_dir, "[[bar]]\nname = \"main\"\nright = [\"media\"]\n");
    std::fs::write(runtime_dir.join("config/koema/media.toml"), "lyrics = true\n").unwrap();
    let bus = Bus::start("letras-traducao");
    let mut state = song("Faixa Inventada", &["Ana Inventada"], "Playing");
    state.metadata.insert("mpris:length".to_owned(), 400_000_000i64.to_variant());
    state.position_us = 1_000_000;
    state.metadata.insert(
        "xesam:asText".to_owned(),
        "[00:00.00]verso inventado\n[00:00.00]invented verse\n[05:00.00]outro".to_variant(),
    );
    let _player = FakePlayer::start(&bus.address, "org.mpris.MediaPlayer2.fake", state);
    let seen = Seen::start("shell-letras-traducao");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    let widget = widget(&mut koema_comp, &mut shell, &seen, "Faixa Inventada – Ana Inventada");
    koema_comp.run_until(&mut shell, "the verse on the Ilha", |_, _| {
        island_window(&seen.screen(), "main", "headless-1").says("verso inventado").then_some(())
    });
    seen.click(&widget);
    koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
    let height = |line: &str| {
        let painel = window(&seen, "Mídia");
        painel.find("label", line).map(|label| seen.extents(label).3)
    };
    koema_comp.run_until(&mut shell, "the translation marked, not the verse", |_, _| {
        (height("invented verse")? > height("verso inventado")?).then_some(())
    });
}

/// A synced lyric of `count` made-up lines, one every ten seconds from the first second.
fn long_lyrics(count: usize) -> String {
    (0..count)
        .map(|n| format!("[{:02}:{:02}.00]Verso {:02} de uma canção inventada", n * 10 / 60, n * 10 % 60, n))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The lyrics in the Painel de mídia, opened with the lyrics the player announces: the cover and
/// the line sung now have a gap between them, the keyboard goes through the buttons and then the
/// lyrics' list (which has a name), and a screen reader reads the cover, the buttons and the list
/// by their names.
#[test]
fn the_painel_de_midia_has_a_gap_under_the_cover_and_the_keyboard_and_names_of_the_lyrics() {
    use crate::fake_player::{FakePlayer, song};
    use glib::variant::ToVariant;
    let runtime_dir = runtime_dir("letras-teclado");
    pin(&runtime_dir, &[]);
    island(&runtime_dir, "[[bar]]\nname = \"main\"\nright = [\"media\"]\n");
    std::fs::write(runtime_dir.join("config/koema/media.toml"), "lyrics = true\n").unwrap();
    let bus = Bus::start("letras-teclado");
    let mut state = song("Faixa Inventada", &["Ana Inventada"], "Playing");
    state.metadata.insert("mpris:length".to_owned(), 400_000_000i64.to_variant());
    state.position_us = 25_000_000;
    state.metadata.insert("xesam:asText".to_owned(), long_lyrics(8).to_variant());
    let _player = FakePlayer::start(&bus.address, "org.mpris.MediaPlayer2.fake", state);
    let seen = Seen::start("shell-letras-teclado");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    let widget = widget(&mut koema_comp, &mut shell, &seen, "Faixa Inventada – Ana Inventada");
    seen.click(&widget);
    koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
    let painel = || window(&seen, "Mídia");
    koema_comp.run_until(&mut shell, "the lyrics", |_, _| painel().says("Verso 02 de uma canção inventada").then_some(()));
    koema_comp.idle(&mut shell);

    // the gap: the list of lyrics starts 12 px under the row of the cover, the Painel's own room
    // round a rule
    let screen = painel();
    let cover = screen.find("image", "Sem capa").expect("the cover's place");
    let list = screen.find("group", "Letra da música").unwrap_or_else(|| panic!("{}", screen.dump()));
    let (_, cover_top, _, cover_height) = seen.place(cover).expect("the cover's extents");
    let (_, list_top, _, _) = seen.place(list).expect("the list's extents");
    // the node is the note of the place that stands for the cover, in the middle of its 96 px
    let cover_bottom = cover_top + cover_height / 2 + 48;
    assert_eq!(list_top - cover_bottom, 12, "{}", screen.dump());

    // the names a screen reader reads, in the order of the page
    let names: Vec<(String, String)> = screen
        .nodes()
        .iter()
        .filter(|node| ["image", "button", "group"].contains(&node.role.as_str()))
        .map(|node| (node.role.clone(), node.name.clone()))
        .collect();
    let names: Vec<_> = names.iter().map(|(role, name)| format!("{role}: {name}")).collect();
    assert_eq!(
        names,
        ["image: Sem capa", "button: Anterior", "button: Pausar", "button: Próxima", "group: Letra da música"],
        "{}",
        screen.dump()
    );

    // the keyboard: the three buttons, then the list of lyrics, then round again
    let focused = || {
        painel().nodes().iter().find(|node| node.focused).map(|node| format!("{}: {}", node.role, node.name))
    };
    let mut order = vec![focused().unwrap_or_default()];
    for _ in 0..4 {
        koema_comp.type_key(KEY_TAB);
        koema_comp.idle(&mut shell);
        order.push(focused().unwrap_or_default());
    }
    assert_eq!(
        order,
        ["button: Anterior", "button: Pausar", "button: Próxima", "group: Letra da música", "button: Anterior"],
        "{}",
        painel().dump()
    );
}

/// The switch of the lyrics turned off, as the Painel de Configurações writes it, with the Painel de
/// mídia open: the lyrics leave it and the sung line leaves the Ilha, at once.
#[test]
fn turning_the_lyrics_off_takes_them_from_the_open_painel_and_from_the_ilha() {
    use crate::fake_player::{FakePlayer, song};
    use glib::variant::ToVariant;
    let runtime_dir = runtime_dir("letras-desligadas");
    pin(&runtime_dir, &[]);
    island(&runtime_dir, "[[bar]]\nname = \"main\"\nright = [\"media\"]\n");
    let options = runtime_dir.join("config/koema/media.toml");
    std::fs::write(&options, "lyrics = true\n").unwrap();
    let bus = Bus::start("letras-desligadas");
    let mut state = song("Faixa Inventada", &["Ana Inventada"], "Playing");
    state.metadata.insert("mpris:length".to_owned(), 400_000_000i64.to_variant());
    // one line in view for as long as the test lasts, so that no change of line redraws anything
    state.metadata.insert(
        "xesam:asText".to_owned(),
        "[00:00.00]primeiro verso inventado\n[05:00.00]segundo verso inventado".to_variant(),
    );
    let _player = FakePlayer::start(&bus.address, "org.mpris.MediaPlayer2.fake", state);
    let seen = Seen::start("shell-letras-desligadas");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    let widget = widget(&mut koema_comp, &mut shell, &seen, "Faixa Inventada – Ana Inventada");
    let ilha = || island_window(&seen.screen(), "main", "headless-1");
    seen.click(&widget);
    koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
    let painel = || window(&seen, "Mídia");
    koema_comp.run_until(&mut shell, "the lyrics", |_, _| {
        (painel().says("primeiro verso inventado") && ilha().says("primeiro verso inventado")).then_some(())
    });

    std::fs::write(&options, "lyrics = false\n").unwrap();
    koema_comp.run_until(&mut shell, "the lyrics gone", |_, _| {
        (!painel().says("primeiro verso inventado") && !ilha().says("primeiro verso inventado")).then_some(())
    });
    assert!(painel().find("group", "Letra da música").is_none(), "{}", painel().dump());
    assert!(painel().says("Faixa Inventada"), "the Painel stays, with the song: {}", painel().dump());
}

/// A long lyric that scrolls: the line sung now is in the middle of what shows, and when the song
/// goes on the next one is, with no line of the first part left in the middle.
#[test]
fn the_line_sung_stays_in_the_middle_of_a_long_lyric() {
    use crate::fake_player::{FakePlayer, song};
    use glib::variant::ToVariant;
    let runtime_dir = runtime_dir("letras-meio");
    pin(&runtime_dir, &[]);
    island(&runtime_dir, "[[bar]]\nname = \"main\"\nright = [\"media\"]\n");
    std::fs::write(runtime_dir.join("config/koema/media.toml"), "lyrics = true\n").unwrap();
    let bus = Bus::start("letras-meio");
    let mut state = song("Faixa Inventada", &["Ana Inventada"], "Playing");
    state.metadata.insert("mpris:length".to_owned(), 600_000_000i64.to_variant());
    // the twentieth line is sung at 200 s
    state.position_us = 205_000_000;
    state.metadata.insert("xesam:asText".to_owned(), long_lyrics(40).to_variant());
    let _player = FakePlayer::start(&bus.address, "org.mpris.MediaPlayer2.fake", state);
    let seen = Seen::start("shell-letras-meio");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    let widget = widget(&mut koema_comp, &mut shell, &seen, "Faixa Inventada – Ana Inventada");
    seen.click(&widget);
    koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
    let painel = || window(&seen, "Mídia");
    koema_comp.run_until(&mut shell, "the lyrics", |_, _| painel().says("Verso 20 de uma canção inventada").then_some(()));
    koema_comp.idle(&mut shell);
    let screen = painel();
    let list = screen.find("group", "Letra da música").unwrap_or_else(|| panic!("{}", screen.dump()));
    let (_, top, _, height) = seen.place(list).expect("the list's extents");
    let line = screen.find("label", "Verso 20 de uma canção inventada").unwrap();
    let (_, line_top, _, line_height) = seen.place(line).expect("the line's extents");
    let middle = (top + height / 2) - (line_top + line_height / 2);
    assert!(middle.abs() <= 2, "the sung line is {middle} px off the middle of the list\n{}", screen.dump());
    // the first lines are far above what shows
    let first = screen.find("label", "Verso 00 de uma canção inventada").unwrap();
    let (_, first_top, _, first_height) = seen.place(first).expect("the first line's extents");
    assert!(first_top + first_height < top, "the first line is out of sight, above the list");
    // the song goes on (the clock of the Widget, 100 ms): the next line takes the middle
    koema_comp.run_until(&mut shell, "the next line in the middle", |_, _| {
        let screen = painel();
        let (_, top, _, height) = seen.place(screen.find("group", "Letra da música")?)?;
        let (_, line_top, _, line_height) = seen.place(screen.find("label", "Verso 21 de uma canção inventada")?)?;
        (((top + height / 2) - (line_top + line_height / 2)).abs() <= 2).then_some(())
    });
}

/// Enter pressed twice on what dismisses one Notificação of the Histórico: the others stay.
#[test]
fn a_second_enter_after_dismissing_a_notification_leaves_the_others() {
    for at_once in [true, false] {
        let runtime_dir = runtime_dir(&format!("painel-dispensar-{at_once}"));
        pin(&runtime_dir, &[]);
        island(&runtime_dir, "[[bar]]\nname = \"main\"\nleft = [\"notifications\"]\n");
        let bus = Bus::start(&format!("with-koema-comp-painel-dispensar-{at_once}"));
        let probe = bus.connect();
        let seen = Seen::start(&format!("shell-painel-dispensar-{at_once}"));
        let mut koema_comp = KoemaComp::new();
        koema_comp.add_monitor("1", SIZE);
        let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
        koema_comp.run_until(&mut shell, "the shell answering", |k, s| {
            k.islands(s, 1)
                .filter(|_| owner(&probe, "org.freedesktop.Notifications").is_some())
        });
        for summary in ["uma", "duas", "tres"] {
            notify(&bus, summary, 500, 1);
            koema_comp.run_until(&mut shell, "its Aviso", |k, _| k.avisos_when(1));
            koema_comp.run_until(&mut shell, "its Aviso gone", |k, _| k.avisos_when(0));
        }
        let count = widget(&mut koema_comp, &mut shell, &seen, "Notificações");
        seen.click(&count);
        let painel = || window(&seen, "Notificações");
        let left = || painel().all("button").iter().filter(|button| button.name == "Dispensar").count();
        koema_comp.run_until(&mut shell, "the three", |k, s| {
            k.panel_with_the_keyboard(s)?;
            (left() == 3).then_some(())
        });
        koema_comp.idle(&mut shell);
        tab_to(&mut koema_comp, &mut shell, &seen, "Notificações", "button", "Dispensar");
        koema_comp.type_key(KEY_ENTER);
        if !at_once {
            koema_comp.run_until(&mut shell, "one gone", |_, _| (left() == 2).then_some(()));
        }
        koema_comp.type_key(KEY_ENTER);
        koema_comp.idle(&mut shell);
        thread::sleep(Duration::from_millis(500));
        koema_comp.idle(&mut shell);
        assert_eq!(left(), 2, "at once: {at_once}\n{}", painel().dump());
        let on = || {
            (painel().nodes().iter().filter(|node| node.focused))
                .map(|node| format!("{} {}", node.role, node.name))
                .collect::<Vec<_>>()
        };
        assert_eq!(on(), ["group Teste, duas"], "at once: {at_once}");
        // the next one is a Tab away, and Limpar, back from it, leaves the keyboard on what it says
        tab_to(&mut koema_comp, &mut shell, &seen, "Notificações", "button", "Dispensar");
        tab_to(&mut koema_comp, &mut shell, &seen, "Notificações", "button", "Limpar");
        for _ in 0..2 {
            koema_comp.type_key(KEY_ENTER);
            koema_comp.run_until(&mut shell, "empty", |_, _| {
                painel().says("Nenhuma notificação").then_some(())
            });
        }
        koema_comp.idle(&mut shell);
        assert_eq!(on(), ["group Nenhuma notificação"], "at once: {at_once}");
        assert!(!painel().find("switch", "Não perturbe").unwrap().chosen);
        // one that comes takes that line's place: the keyboard is on it, not on a button of it
        notify(&bus, "nova", 500, 1);
        koema_comp.run_until(&mut shell, "the new one", |_, _| (left() == 1).then_some(()));
        koema_comp.idle(&mut shell);
        assert_eq!(on(), ["group Teste, nova"], "at once: {at_once}");
    }
}

/// Not compared: pictures of the ring on a Notificação of the Histórico and on the line that says that
/// there is none, in the four looks. Run with the folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_ring_in_the_historico() {
    let Some(mut camera) = camera::Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-anel-historico");
    pin(&runtime_dir, &[]);
    island(&runtime_dir, "[[bar]]\nname = \"main\"\nleft = [\"notifications\"]\n");
    let bus = Bus::start("fotos-anel-historico");
    let probe = bus.connect();
    let seen = Seen::start("fotos-anel-historico");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    koema_comp.run_until(&mut shell, "the shell answering", |k, s| {
        k.islands(s, 1)
            .filter(|_| owner(&probe, "org.freedesktop.Notifications").is_some())
    });
    for summary in ["uma", "duas", "tres"] {
        notify(&bus, summary, 500, 1);
        koema_comp.run_until(&mut shell, "its Aviso", |k, _| k.avisos_when(1));
        koema_comp.run_until(&mut shell, "its Aviso gone", |k, _| k.avisos_when(0));
    }
    let count = widget(&mut koema_comp, &mut shell, &seen, "Notificações");
    seen.click(&count);
    koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
    koema_comp.idle(&mut shell);
    let config = runtime_dir.join("config/koema");
    for (button, picture) in [("Dispensar", "notificacao"), ("Limpar", "notificacao-nenhuma")] {
        tab_to(&mut koema_comp, &mut shell, &seen, "Notificações", "button", button);
        koema_comp.type_key(KEY_ENTER);
        for (look, appearance, theme) in [
            ("escuro", "", ""),
            ("claro", "", "theme = \"Koema Claro\"\n"),
            ("texto-grande", "[accessibility]\ntext_scale = 1.5\n", ""),
            ("alto-contraste", "[accessibility]\nhigh_contrast = true\n", ""),
        ] {
            std::fs::write(config.join("appearance.toml"), appearance).unwrap();
            std::fs::write(config.join("shell.toml"), theme).unwrap();
            koema_comp.state.load_config(&config);
            for _ in 0..3 {
                thread::sleep(Duration::from_millis(500));
                koema_comp.idle(&mut shell);
            }
            let output = koema_comp.outputs[0].clone();
            camera.take(&mut koema_comp.state, &output, &format!("anel-{picture}-{look}"));
        }
    }
}

/// Enter pressed twice on a network's password: no other network is joined, left or asked about.
#[test]
fn a_second_enter_after_a_networks_password_touches_no_other() {
    use crate::private_nm::{Nm, ap};
    for at_once in [true, false] {
        let runtime_dir = runtime_dir(&format!("painel-rede-senha-{at_once}"));
        pin(&runtime_dir, &[]);
        island(&runtime_dir, "[[bar]]\nname = \"main\"\nright = [\"network\"]\n");
        let system = Bus::system(&runtime_dir);
        let aps = vec![ap(b"Nova", 90, true), ap(b"Mercado", 30, false)];
        let nm = Nm::start(&system.address, Some(true), false, aps, &[]);
        nm.script.lock().unwrap().password = "senhacerta";
        let seen = Seen::start(&format!("shell-painel-rede-senha-{at_once}"));
        let mut koema_comp = KoemaComp::new();
        koema_comp.add_monitor("1", SIZE);
        let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
        let widget = widget(&mut koema_comp, &mut shell, &seen, "Rede");
        koema_comp.idle(&mut shell);
        seen.click(&widget);
        koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
        let painel = || window(&seen, "Rede");
        let nova = koema_comp.run_until(&mut shell, "the networks", |_, _| {
            painel().find("button", "Nova").filter(|b| b.sensitive).cloned()
        });
        seen.click(&nova);
        let asked = || painel().find("button", "Conectar").is_some();
        koema_comp.run_until(&mut shell, "the field", |_, _| asked().then_some(()));
        koema_comp.idle(&mut shell);
        koema_comp.type_text("senhacerta");
        koema_comp.idle(&mut shell);
        koema_comp.type_key(KEY_ENTER);
        if !at_once {
            koema_comp.run_until(&mut shell, "the field gone", |_, _| (!asked()).then_some(()));
        }
        koema_comp.type_key(KEY_ENTER);
        koema_comp.idle(&mut shell);
        thread::sleep(Duration::from_millis(700));
        koema_comp.idle(&mut shell);
        let calls: Vec<_> = (nm.service.calls().into_iter())
            .filter(|call| call.contains("ctivate"))
            .collect();
        assert_eq!(calls.len(), 1, "at once: {at_once}, {calls:?}\n{}", painel().dump());
        assert!(nm.wifi_enabled());
    }
}

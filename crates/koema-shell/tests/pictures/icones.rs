//! The icons beside the text at the three sizes of the Acessibilidade (1.0, 1.25 and 1.5), in both
//! built-in Temas: the Barra de Tarefas in its three sizes, the Ilha with every Widget that has an
//! icon, the Menu Iniciar with its foot and with a search, and the Painel of each Widget. The
//! machine is the test's own: a fake UPower, NetworkManager, BlueZ, logind and AccountsService, a
//! player, a sound server, a weather server and a clock that starts at the same minute each time.
//!
//! The pictures are `<surface>-<tema>-<text>.png`, the whole monitor, and each prints a line
//! `PLACE` with its name and where the surface is, for the crops. `KOEMA_SCENE` keeps only the
//! surfaces it names, with a comma between, and `KOEMA_TEXT` only the sizes of the text.

use super::{barra::tray_app, ilha_sem_titulo::dress, menu::install_apps, menu_polish::ALT_S, *};
use crate::{
    fake_player::{FakePlayer, State, song},
    private_accounts::Accounts,
    private_bluez::{Bluez, device},
    private_logind::Logind,
    private_nm::{Nm, ap},
    private_power::{Battery, Daemon, Ppd, Upower},
    private_sound::Sound,
    usage_widgets::{Machine, usual},
    weather_server::{Reply, Server},
    weather_widget::{LISBON, Sky, forecast_json},
};

/// Wide enough for every Widget at the largest text.
const MONITOR: (i32, i32) = (3200, 1080);

const ILHA: &str = "[[bar]]\nname = \"main\"\nleft = [\"workspaces\", \"tiling\", \"tiling_control\", \"stack\"]\n\
    center = [\"media\"]\nright = [\"cpu_memory\", \"network_speed\", \"weather\", \"timer\", \"volume\", \
    \"brightness\", \"battery\", \"network\", \"bluetooth\", \"notifications\", \"do_not_disturb\", \
    \"quick_settings\", \"calendar\"]\n";

const TEMAS: [(&str, (&str, &str)); 2] = [
    ("escuro", ("dark", "koema-plumagem-escuro-3840x2160.png")),
    ("claro", ("light", "koema-plumagem-claro-3840x2160.png")),
];

/// The Widgets that open a Painel, by the start of their names, and the picture's name.
const PAINEIS: [(&str, &str); 14] = [
    ("Águas de Março", "painel-midia"),
    ("Tiling", "painel-tiling"),
    ("Processador e memória", "painel-processador"),
    ("Velocidade da rede", "painel-velocidade"),
    ("Clima", "painel-clima"),
    ("Timer", "painel-timer"),
    ("Volume", "painel-volume"),
    ("Brilho", "painel-brilho"),
    ("Bateria", "painel-bateria"),
    ("Rede", "painel-rede"),
    ("Bluetooth", "painel-bluetooth"),
    ("Notificações", "painel-notificacoes"),
    ("Ajustes rápidos", "painel-ajustes"),
    ("Calendário", "painel-calendario"),
];

fn wanted(variable: &str, name: &str) -> bool {
    std::env::var(variable).map_or(true, |only| only.split(',').any(|only| only == name))
}

fn place(name: &str, at: Rectangle<i32, Logical>) {
    eprintln!(
        "PLACE {name} {} {} {} {}",
        at.loc.x, at.loc.y, at.size.w, at.size.h
    );
}

#[test]
#[ignore]
fn pictures_of_the_icons_beside_the_text_at_its_three_sizes() {
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-icones");
    let config = runtime_dir.join("config/koema");
    pin(
        &runtime_dir,
        &[
            "org.koemaos.Arquivos.desktop",
            "org.koemaos.Navegador.desktop",
            "org.koemaos.Editor.desktop",
            "org.koemaos.Calculadora.desktop",
        ],
    );
    with_the_alternador(&runtime_dir);
    install_apps(&runtime_dir);
    island(&runtime_dir, ILHA);
    std::fs::write(
        config.join("koema-comp.toml"),
        "[keyboard]\nlayouts = [{ layout = \"br\", variant = \"abnt2\" }, { layout = \"us\" }]\n\n[workspaces]\ninitial = 3\n",
    )
    .unwrap();
    let server = Server::start(|request, _| {
        if request.target.starts_with("/v1/search") {
            return Reply::Json("{}".into());
        }
        Reply::Json(forecast_json(&Sky::default(), glib::real_time() / 1_000_000))
    });
    std::fs::write(runtime_dir.join("weather-server"), server.base()).unwrap();
    std::fs::write(config.join("weather.toml"), LISBON).unwrap();
    Machine::new().write(&runtime_dir, &usual());
    Machine::new().write_cpuinfo(&runtime_dir);
    let backlight = runtime_dir.join("backlight/intel_backlight");
    std::fs::create_dir_all(&backlight).unwrap();
    for (file, text) in [
        ("type", "raw\n"),
        ("max_brightness", "400\n"),
        ("brightness", "240\n"),
    ] {
        std::fs::write(backlight.join(file), text).unwrap();
    }

    let system = Bus::system(&runtime_dir);
    let logind = Logind::start(&system.address);
    logind.script.lock().unwrap().backlights = Some(runtime_dir.join("backlight"));
    let icons = runtime_dir.join("icons");
    std::fs::create_dir_all(&icons).unwrap();
    let uid = rustix::process::getuid().as_raw();
    let _accounts = Accounts::start(&system.address, uid, "maria", "Maria Exemplo", false, &icons);
    let _upower = Upower::start(
        &system.address,
        Some(Battery {
            kind: 2,
            state: 2,
            percentage: 73.0,
            time_to_empty: 9000,
            time_to_full: 0,
        }),
    );
    let _ppd = Ppd::start(
        &system.address,
        Daemon::Upower,
        &["power-saver", "balanced", "performance"],
        "balanced",
    );
    let networks = vec![
        ap(b"Casa", 88, true),
        ap("Café da esquina".as_bytes(), 62, false),
        ap(b"Vizinho", 45, true),
    ];
    let _nm = Nm::start(&system.address, Some(true), false, networks, &[(b"Casa", true)]);
    let _bluez = Bluez::start(
        &system.address,
        Some("on"),
        vec![
            device("Fone de ouvido", "audio-headset", true, true),
            device("Teclado", "input-keyboard", true, false),
        ],
    );
    let sound = Sound::start_with_microphones("runtime-fotos-icones", &["saida"], &["mic"])
        .expect("a private sound server");
    sound.pactl(&["set-sink-volume", "saida", "65%"]);
    let session = Bus::start("fotos-icones-sessao");
    let _player = FakePlayer::start(
        &session.address,
        "org.mpris.MediaPlayer2.fake",
        State {
            can_go_previous: false,
            ..song("Águas de Março", &["Elis Regina"], "Paused")
        },
    );
    let _tray: Vec<_> = [
        ("rede", "Rede: conectada", "network-wireless-symbolic", "Active"),
        ("mensagens", "Mensagens", "mail-unread-symbolic", "Active"),
        (
            "atualizacoes",
            "Atualizações",
            "dialog-warning-symbolic",
            "NeedsAttention",
        ),
    ]
    .map(|(id, tooltip, icon, status)| tray_app(&session.address, id, tooltip, icon, status))
    .into();

    let seen = Seen::start("fotos-icones");
    let mut koema_comp = KoemaComp::new();
    koema_comp.state.load_config(&config);
    koema_comp.add_monitor("1", MONITOR);
    let data_dirs = format!(
        "XDG_DATA_DIRS={}",
        system_data_without_apps(&runtime_dir).display()
    );
    let mut shell = started_as_the_shell(
        &runtime_dir,
        Some("cairo"),
        Some(&session),
        Some(&seen),
        &[
            &data_dirs,
            "KOEMA_CALENDAR_NOW=2026-12-17T17:17:00",
            "TZ=America/Sao_Paulo",
            "LC_ALL=pt_BR.UTF-8",
            env!("CARGO_BIN_EXE_koema-shell"),
        ],
    );
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| {
        k.wallpapers_over(s, &[MONITOR])
    });
    let _windows: Vec<_> = [
        ("org.koemaos.Arquivos", "Documentos"),
        ("org.koemaos.Navegador", "Página inicial"),
    ]
    .map(|(app, title)| TestWindow::open(&mut koema_comp, &mut shell, app, title))
    .into();
    let ilha = || island_window(&seen.screen(), "main", "headless-1");
    koema_comp.run_until(&mut shell, "the weather and the network", |_, _| {
        let ilha = ilha();
        (crate::factory_ilha::weather_text(&ilha).is_some_and(|text| text.contains('°'))
            && ilha.find("button", "Bateria").is_some()
            && ilha.find("button", "Velocidade da rede").is_some())
        .then_some(())
    });
    // one in the Histórico: the Aviso goes by itself
    let sent = notify(&session, "Teste", 400, 1);
    koema_comp.run_until(&mut shell, "the count of the Notificações", |_, _| {
        ilha().find("button", "Notificações").map(drop)
    });
    sent.join().unwrap();
    koema_comp.run_until(&mut shell, "the Aviso gone", |k, _| k.avisos_when(0));
    let widgets: Vec<String> = ilha().all("button").iter().map(|b| b.name.clone()).collect();
    eprintln!("the Ilha has {widgets:?}");

    for (tema, look) in TEMAS {
        for text in ["1.0", "1.25", "1.5"]
            .into_iter()
            .filter(|text| wanted("KOEMA_TEXT", text))
        {
            let accessibility = format!("\n[accessibility]\ntext_scale = {text}\n");
            let away = |koema_comp: &mut KoemaComp| {
                let time = koema_comp.time();
                koema_comp.state.pointer_motion((1600.0, 500.0).into(), time);
            };
            for (size, height) in [("small", 44), ("large", 64), ("medium", 52)] {
                std::fs::write(config.join("shell.toml"), format!("taskbar_size = \"{size}\"\n")).unwrap();
                // `dress` chooses the Tema in a file of its own: the size of the bar goes with it
                dress(&mut koema_comp, &mut shell, &config, look, &accessibility);
                std::fs::write(
                    config.join("shell.toml"),
                    with_scheme(look.0, &format!("taskbar_size = \"{size}\"\n")),
                )
                .unwrap();
                if !wanted("KOEMA_SCENE", "barra") && size != "medium" {
                    continue;
                }
                away(&mut koema_comp);
                koema_comp.run_until(&mut shell, "the bar of this size", |k, s| {
                    (k.bars(s).pop()??.geometry.size.h == height).then_some(())
                });
                koema_comp.idle(&mut shell);
                thread::sleep(Duration::from_millis(400));
                koema_comp.idle(&mut shell);
                if wanted("KOEMA_SCENE", "barra") {
                    let name = format!("barra-{size}-{tema}-{text}");
                    koema_comp.picture(&mut shell, &mut camera, &name, |_, _| true);
                    let bar = koema_comp.bars(&shell).pop().flatten().unwrap();
                    place(&name, bar.geometry);
                }
            }
            if wanted("KOEMA_SCENE", "ilha") {
                let name = format!("ilha-{tema}-{text}");
                koema_comp.picture(&mut shell, &mut camera, &name, |_, _| true);
                let bar = koema_comp.run_until(&mut shell, "the Ilha", |k, s| k.islands(s, 1))[0][0].geometry;
                place(&name, bar);
            }
            if wanted("KOEMA_SCENE", "menu") {
                for (scene, typed) in [("menu", ""), ("menu-busca", "ed")] {
                    koema_comp.chord(ALT_S);
                    koema_comp.run_until(&mut shell, "the Menu", |k, s| k.panel_with_the_keyboard(s));
                    koema_comp.type_text(typed);
                    let name = format!("{scene}-{tema}-{text}");
                    koema_comp.picture(&mut shell, &mut camera, &name, |_, _| true);
                    place(
                        &name,
                        koema_comp.panel_with_the_keyboard(&shell).unwrap().geometry,
                    );
                    while !koema_comp.panels(&shell).is_empty() {
                        koema_comp.type_key(1);
                        koema_comp.idle(&mut shell);
                    }
                }
            }
            for (widget, picture) in PAINEIS {
                if !wanted("KOEMA_SCENE", picture) && !wanted("KOEMA_SCENE", "paineis") {
                    continue;
                }
                let screen = ilha();
                let buttons = screen.all("button");
                let Some(button) = buttons.iter().find(|button| button.name.starts_with(widget)) else {
                    panic!("no Widget {widget} in the Ilha: {}", screen.dump());
                };
                let bar = koema_comp.run_until(&mut shell, "the Ilha", |k, s| k.islands(s, 1))[0][0].geometry;
                let (x, y, w, h) = seen.extents(button);
                koema_comp
                    .press_and_release((f64::from(bar.loc.x + x + w / 2), f64::from(bar.loc.y + y + h / 2)));
                koema_comp.run_until(&mut shell, picture, |k, s| k.panel_with_the_keyboard(s));
                away(&mut koema_comp);
                koema_comp.idle(&mut shell);
                thread::sleep(Duration::from_millis(500));
                let name = format!("{picture}-{tema}-{text}");
                koema_comp.picture(&mut shell, &mut camera, &name, |_, _| true);
                place(
                    &name,
                    koema_comp.panel_with_the_keyboard(&shell).unwrap().geometry,
                );
                while !koema_comp.panels(&shell).is_empty() {
                    koema_comp.type_key(1);
                    koema_comp.idle(&mut shell);
                }
            }
        }
    }
}

/// The Ilha that comes from the factory on the narrowest monitor, with a player, with a battery and
/// without: where the icons that grow have the least room. Each prints how wide the song's title is.
#[test]
#[ignore]
fn pictures_of_the_factory_ilha_on_1024_px_at_the_three_sizes_of_the_text() {
    use crate::factory_ilha::{Factory, SONG};
    let Some(mut camera) = Camera::new() else { return };
    let size = (1024, 768);
    let mut factory = Factory::start("fotos-icones-1024", size, None);
    factory
        .koema_comp
        .run_until(&mut factory.shell, "the wallpaper", |k, s| {
            k.wallpapers_over(s, &[size])
        });
    factory.notices_for(3, 400);
    for (tema, look) in TEMAS {
        for text in ["1.0", "1.25", "1.5"] {
            let accessibility = format!("\n[accessibility]\ntext_scale = {text}\n");
            dress(
                &mut factory.koema_comp,
                &mut factory.shell,
                &factory.config,
                look,
                &accessibility,
            );
            for (scene, battery) in [("com-bateria", true), ("sem-bateria", false)] {
                let bar = factory.state(true, battery).bar;
                let name = format!("ilha-1024-{scene}-{tema}-{text}");
                factory
                    .koema_comp
                    .picture(&mut factory.shell, &mut camera, &name, |_, _| true);
                place(&name, bar);
                let title = factory
                    .seen
                    .extents(factory.ilha().find("label", SONG).unwrap())
                    .2;
                eprintln!("TITLE {name} {title}");
            }
        }
    }
}

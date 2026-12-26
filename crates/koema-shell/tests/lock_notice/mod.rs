//! The Aviso of a lock that did not happen, from Koema Comp to the card of the Koema Shell.

use std::path::Path;

use gettextrs::{LocaleCategory, bind_textdomain_codeset, bindtextdomain, setlocale, textdomain};
use smithay::reexports::calloop::EventLoop;

use super::{
    factory_ilha::Factory,
    pictures::choose_scheme,
    widget_painels::{widget_of, window},
    *,
};

const TEXT: [(&str, &str); 3] = [
    (
        "pt",
        "A sessão não foi trancada: a tela de bloqueio não respondeu.",
    ),
    (
        "en",
        "The session was not locked: the lock screen did not respond.",
    ),
    (
        "es",
        "La sesión no se bloqueó: la pantalla de bloqueo no respondió.",
    ),
];

/// The idle time of `factory`'s session runs out, with a lock screen that cannot be started: the
/// monitors are off, and the Aviso is on its way.
fn left_alone(factory: &mut Factory) -> EventLoop<'static, koema_comp::State> {
    let event_loop = EventLoop::try_new().unwrap();
    let probe = factory.session.connect();
    factory.koema_comp.run_until(
        &mut factory.shell,
        "the shell answering Notificações",
        |_, _| owner(&probe, "org.freedesktop.Notifications").map(drop),
    );
    let address = factory.session.address.clone();
    let state = &mut factory.koema_comp.state;
    state.set_loop_handle(event_loop.handle());
    state.set_locker(Some("/nowhere/koema-lock".into()));
    state.start_lock_notice(Some(address));
    state.tick_session(Instant::now() + Duration::from_secs(3600));
    assert!(state.monitors_off() && !state.is_locked());
    event_loop
}

const SLEPT_OPEN: [(&str, &str); 3] = [
    ("pt", "O computador dormiu sem trancar: não há tela de bloqueio instalada."),
    (
        "en",
        "The computer slept without locking: no lock screen is installed.",
    ),
    (
        "es",
        "El equipo se suspendió sin bloquearse: no hay ninguna pantalla de bloqueo instalada.",
    ),
];

/// The computer of `factory`'s session sleeps and wakes, with no lock screen installed.
fn slept_open(factory: &mut Factory) -> EventLoop<'static, koema_comp::State> {
    let mut event_loop = EventLoop::try_new().unwrap();
    let address = factory.session.address.clone();
    let logind = private_logind::Logind::start(&address);
    let state = &mut factory.koema_comp.state;
    state.set_loop_handle(event_loop.handle());
    state.start_lock_notice(Some(address.clone()));
    state.start_logind(Some(address));
    for (going, held) in [(None, 1), (Some(true), 0), (Some(false), 1)] {
        if let Some(going) = going {
            logind.prepare_for_sleep(going);
        }
        let since = Instant::now();
        while logind.inhibitors_held() != held {
            assert!(since.elapsed() < Duration::from_secs(10), "{going:?}");
            let state = &mut factory.koema_comp.state;
            event_loop.dispatch(Some(Duration::from_millis(10)), state).unwrap();
        }
    }
    assert!(!factory.koema_comp.state.is_locked());
    event_loop
}

/// The user comes back long after to a session that is open: the Aviso is there, and in the
/// Histórico like any other.
#[test]
fn the_aviso_of_a_lock_that_did_not_happen_waits_for_the_user() {
    let mut factory = Factory::start("bloqueio-que-nao-houve", (1280, 800), None);
    let _loop = left_alone(&mut factory);
    // longer than an Aviso with a time stays
    factory.koema_comp.pause(&mut factory.shell, 9000);
    factory.koema_comp.state.power_on_monitors();
    factory.koema_comp.pause(&mut factory.shell, 9000);
    let avisos = factory
        .koema_comp
        .run_until(&mut factory.shell, "the Aviso", |k, _| k.avisos_when(1));
    assert_eq!(avisos.len(), 1);
    assert!(
        factory.seen.screen().says(TEXT[0].1),
        "{}",
        factory.seen.screen().dump()
    );

    let count = widget_of(&factory.seen, "Notificações").expect("the count of the Notificações");
    factory.seen.click(&count);
    let seen = &factory.seen;
    factory
        .koema_comp
        .run_until(&mut factory.shell, "it in the Histórico", |k, s| {
            k.panel_with_the_keyboard(s)?;
            window(seen, "Notificações").says(TEXT[0].1).then_some(())
        });
}

/// Pictures of it, in both Temas and the three languages: `aviso-<language>-<tema>`. Run alone (it
/// changes the language of this process), with the folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_aviso_of_a_lock_that_did_not_happen() {
    pictures("aviso", TEXT, left_alone);
}

/// The same of the Aviso at the wake with no lock screen installed: `aviso-sem-tela-<language>-<tema>`.
#[test]
#[ignore]
fn pictures_of_the_aviso_of_a_sleep_with_no_lock_screen() {
    pictures("aviso-sem-tela", SLEPT_OPEN, slept_open);
}

fn pictures(
    kind: &str,
    texts: [(&str, &str); 3],
    comes: fn(&mut Factory) -> EventLoop<'static, koema_comp::State>,
) {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let mo = Path::new(env!("CARGO_TARGET_TMPDIR")).join("bloqueio-mo");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/po.sh");
    assert!(
        std::process::Command::new(script)
            .arg("mo")
            .arg(&mo)
            .status()
            .unwrap()
            .success()
    );
    for (language, text) in texts {
        for (tema, scheme) in [("escuro", "dark"), ("claro", "light")] {
            // SAFETY: it is run alone
            unsafe {
                std::env::set_var("LANGUAGE", if language == "pt" { "pt_BR" } else { language });
                setlocale(LocaleCategory::LcAll, "C");
                assert!(setlocale(LocaleCategory::LcAll, "en_US.UTF-8").is_some());
            }
            bindtextdomain("koema-comp", &mo).unwrap();
            bind_textdomain_codeset("koema-comp", "UTF-8").unwrap();
            textdomain("koema-comp").unwrap();
            let name = format!("fotos-{kind}-{language}-{tema}");
            let mut factory = Factory::start_full(&name, (1280, 800), None, 2, |runtime_dir| {
                if language != "pt" {
                    let lines = format!("{language}\n{}\n", mo.display());
                    std::fs::write(runtime_dir.join("language"), lines).unwrap();
                }
            });
            choose_scheme(&factory.config, scheme);
            let image = format!("koema-plumagem-{tema}-3840x2160.png");
            let image = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("wallpapers")
                .join(image);
            let appearance = format!("[wallpaper]\nimage = \"{}\"\n", image.display());
            std::fs::write(factory.config.join("appearance.toml"), appearance).unwrap();
            factory.koema_comp.state.load_config(&factory.config);
            factory.koema_comp.idle(&mut factory.shell);
            let _loop = comes(&mut factory);
            factory.koema_comp.state.power_on_monitors();
            let seen = &factory.seen;
            factory
                .koema_comp
                .run_until(&mut factory.shell, "the Aviso", |_, _| {
                    seen.screen().says(text).then_some(())
                });
            factory.koema_comp.pause(&mut factory.shell, 1500);
            let output = factory.koema_comp.outputs[0].clone();
            camera.take(
                &mut factory.koema_comp.state,
                &output,
                &format!("{kind}-{language}-{tema}"),
            );
        }
    }
}

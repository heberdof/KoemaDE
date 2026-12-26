//! What the Koema Shell tells of a Suspensão das atualizações, as its card shows it: the whole text,
//! however long the Motivo, and pictures of each Notificação for a person to look at.

use std::path::{Path, PathBuf};

use super::{
    factory_ilha::Factory,
    pictures::choose_scheme,
    private_packagekit::{Package, Packagekit},
    suspension_state::{LONG, expired, released, suspended},
    *,
};

fn state_of(factory: &Factory) -> PathBuf {
    // config is <runtime>/config/koema
    factory.config.parent().and_then(Path::parent).unwrap().join("suspensao/estado")
}

/// The Shell with the folder of the state there, as the package makes it, in `language` (`en`, `es`;
/// Portuguese otherwise).
fn start(name: &str, language: &str) -> Factory {
    Factory::start_full(name, (1280, 800), None, 2, |runtime_dir| {
        std::fs::create_dir_all(runtime_dir.join("suspensao")).unwrap();
        if language != "pt" {
            let mo = Path::new(env!("CARGO_TARGET_TMPDIR")).join("suspensao-mo");
            let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/po.sh");
            assert!(std::process::Command::new(script).arg("mo").arg(&mo).status().unwrap().success());
            std::fs::write(runtime_dir.join("language"), format!("{language}\n{}\n", mo.display())).unwrap();
        }
    })
}

/// A label on the screen that starts with `text`.
fn label(factory: &Factory, text: &str) -> Option<seen::Node> {
    let screen = factory.seen.screen();
    screen.all("label").into_iter().find(|label| label.name.starts_with(text)).cloned()
}

/// The hook stops a transaction with a suspension in force; the card shows more than the four lines
/// of the others.
#[test]
fn the_notice_of_a_suspension_shows_the_whole_motivo() {
    let mut factory = start("suspensao-aviso", "pt");
    factory.koema_comp.idle(&mut factory.shell);
    let state = state_of(&factory);
    suspension_state::write(&state, suspended(LONG));
    std::fs::write(state.with_file_name("barrado"), "").unwrap();
    let mut body = None;
    let seen = &factory.seen;
    factory.koema_comp.run_until(&mut factory.shell, "the notice", |_, _| {
        let screen = seen.screen();
        body = screen.all("label").into_iter().find(|label| label.name.starts_with("Para proteger o seu computador")).cloned();
        (body.is_some() && screen.says("Atualizações do sistema suspensas por enquanto")).then_some(())
    });
    let body = body.unwrap();
    assert!(body.name.contains(&format!("\nMotivo: {}\n", LONG[0])), "{}", body.name);
    // cut at four lines a paragraph, as the others are, it is under 210 px
    let (_, _, _, height) = factory.seen.extents(&body);
    assert!(height > 230, "{height} px");
}

/// Pictures of what is told: the transaction stopped, the end by time, and the Liberação with and
/// without something to install, in both Temas and the three languages, with the longest Motivos:
/// `suspensao-shell-<what>-<language>-<tema>`. Run with the folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_notices_of_a_suspension() {
    let Some(mut camera) = camera::Camera::new() else { return };
    for (at, language) in ["pt", "en", "es"].into_iter().enumerate() {
        let stopped = ["Para proteger", "To protect", "Para proteger"][at];
        let expired_body = ["O prazo da suspensão", "The suspension", "El plazo"][at];
        let released_body = ["O problema foi resolvido", "The problem", "El problema"][at];
        let mut factory = start(&format!("fotos-suspensao-{language}"), language);
        let pk = Packagekit::start(&factory.system().address, Vec::new());
        let state = state_of(&factory);
        for (tema, scheme, image) in [
            ("escuro", "dark", "koema-plumagem-escuro-3840x2160.png"),
            ("claro", "light", "koema-plumagem-claro-3840x2160.png"),
        ] {
            choose_scheme(&factory.config, scheme);
            let image = Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers").join(image);
            std::fs::write(factory.config.join("appearance.toml"), format!("[wallpaper]\nimage = \"{}\"\n", image.display())).unwrap();
            factory.koema_comp.state.load_config(&factory.config);
            factory.koema_comp.idle(&mut factory.shell);
            for (what, text, body) in [
                ("1-barrada", suspended(LONG), stopped),
                ("2-vencida", expired(), expired_body),
                ("1-outra-vez", suspended(LONG), stopped),
                ("3-liberada", released(), released_body),
                ("1-outra-vez", suspended(LONG), stopped),
                ("4-liberada-com-atualizacoes", released(), released_body),
            ] {
                pk.script.lock().unwrap().updates = match what.starts_with('4') {
                    true => vec![Package::new("linux", "6.2.1-1", Some(120_000_000))],
                    false => Vec::new(),
                };
                suspension_state::write(&state, &text);
                if what.starts_with('1') {
                    std::fs::write(state.with_file_name("barrado"), "").unwrap();
                }
                let deadline = Instant::now() + Duration::from_secs(60);
                while label(&factory, body).is_none() {
                    assert!(Instant::now() < deadline, "{what} {language}: {}", factory.seen.screen().dump());
                    factory.koema_comp.pause(&mut factory.shell, 100);
                }
                factory.koema_comp.pause(&mut factory.shell, 900);
                if what != "1-outra-vez" {
                    let output = factory.koema_comp.outputs[0].clone();
                    camera.take(&mut factory.koema_comp.state, &output, &format!("suspensao-shell-{what}-{language}-{tema}"));
                }
            }
        }
    }
}

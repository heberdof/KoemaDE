//! Pictures of the icons beside the text at the three sizes of the Acessibilidade (1.0, 1.25 and
//! 1.5), in both Temas: the pages with the most kinds of icon, in the window the Painel opens with.
//! `#[ignore]`d and not compared; run with the folder for the PNGs in `KOEMA_PICTURES`.
use super::*;

/// The picture's name and the search that leads to the page.
const PAGES: [(&str, &str); 5] = [
    ("barra", "barra de tarefas"),
    ("ilha", "ilha"),
    ("tiling", "tiling"),
    ("usuarios", "usuarios"),
    ("acessibilidade", "acessibilidade"),
];

#[test]
#[ignore]
fn pictures_of_the_icons_beside_the_text_at_its_three_sizes() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koema_comp, mut painel, config, seen) =
        open_seen("fotos-icones-p", polish_pictures::sample_apps);
    for (tema, shell) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
        std::fs::write(config.join("shell.toml"), shell).unwrap();
        for text in ["1.0", "1.25", "1.5"] {
            std::fs::write(
                config.join("appearance.toml"),
                format!("[accessibility]\ntext_scale = {text}\n"),
            )
            .unwrap();
            koema_comp.wait(&mut painel, Duration::from_secs(2));
            for (page, search) in PAGES {
                koema_comp.search(&mut painel, &seen, search);
                let name = format!("configuracoes-{page}-{tema}-{text}");
                shoot(&mut koema_comp, &mut painel, &mut camera, &name);
            }
        }
    }
}

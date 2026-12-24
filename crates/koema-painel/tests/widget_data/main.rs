//! "Dados dos widgets": the configuration files go in, what each page of the Painel de
//! Configurações would show comes out: its options, their values, which are dimmed and why, and
//! what a search finds. No window, graphical session or D-Bus: only the models in the library.
//!
//! One module per page, and the search over all of them, next to this file, all in this one
//! test binary. Each case gets its own directory standing for `~/.config/koema/`.

#[path = "../../../koema-shell/tests/short_dir/mod.rs"]
mod short_dir;

mod acessibilidade;
mod animations;
mod animations_preview;
mod aplicativos;
mod appearance;
mod effects;
mod energia;
mod escolher_tela;
mod inventory;
mod island;
mod keyboard;
mod layout;
mod luz_noturna;
mod monitors;
mod mouse;
mod query;
mod search;
mod shortcuts;
mod sobre;
mod taskbar;
mod themes;
mod tiling;
mod tiling_live;
mod windows;

use std::path::PathBuf;

fn config_dir(name: &str) -> PathBuf {
    short_dir::folder(&format!("widget-data-{name}"))
}

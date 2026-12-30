// Portions derived from Smithay's smallvil example (MIT, Copyright (c) 2017 Victor Berger and Victoria Brekenfeld); see LICENSES/MIT-smithay.txt

//! Koema Comp, the KoemaOS Wayland compositor.

#![allow(irrefutable_let_patterns)]

#[macro_use]
mod out;

#[cfg(test)]
#[path = "../../koema-shell/tests/short_dir/mod.rs"]
mod short_dir;

pub mod activations;
pub mod animation;
pub mod arrangement;
pub mod blur;
mod clipboard;
pub mod config;
pub mod cursor;
pub mod direct;
pub mod devices;
pub mod effects;
pub mod explicit_sync;
mod ext_capture;
pub mod ext_workspace;
pub mod focus;
mod foreign_toplevel;
pub mod frame;
mod grabs;
mod handlers;
mod idle;
mod input;
pub mod journal;
mod keyboard;
mod koema_shell;
mod lock;
mod lock_notice;
pub mod locker;
mod logind;
pub mod night_light;
mod on_top;
mod painel;
mod pointer_constraints;
pub mod pointer_focus;
pub mod query;
mod reader_keys;
pub mod render;
pub mod scale;
pub mod screen_reader;
mod screen_reader_state;
mod screencopy;
mod screensaver;
pub mod recording;
pub mod screenshot;
mod session_bus;
pub mod shell;
pub mod shortcuts;
pub mod spawn;
mod state;
mod switcher;
mod thumbnail;
pub mod tiling;
mod told_to_close;
pub mod tty;
mod turns;
pub mod window;
pub mod winit;
pub mod workspaces;
mod xwayland;

pub use input::{BTN_LEFT, BTN_RIGHT};
pub use shortcuts::Modifier;
pub use state::{ClientState, State, init_wayland_listener};

/// A translated `message` with `{error}` replaced by `error`.
pub(crate) fn failed(message: String, error: impl std::fmt::Display) -> String {
    message.replace("{error}", &error.to_string())
}

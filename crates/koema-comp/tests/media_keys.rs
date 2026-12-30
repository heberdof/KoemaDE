//! "Koema Comp sem tela": the volume, microphone, brightness and media keys,
//! which Koema Comp takes as shortcuts alone and tells the Koema Shell through `koema_shell_v1`.

mod common;

use koema_protocol::client::koema_shell_v1::{KoemaShellV1, MediaKey};
use smithay::input::keyboard::Keycode;
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::Layer, zwlr_layer_surface_v1::KeyboardInteractivity::Exclusive,
};

use common::*;

// evdev codes of the keys, plus 8 for xkb
const VOLUME_UP: Keycode = Keycode::new(115 + 8);
const VOLUME_DOWN: Keycode = Keycode::new(114 + 8);
const MUTE: Keycode = Keycode::new(113 + 8);
const MIC_MUTE: Keycode = Keycode::new(248 + 8);
const BRIGHTNESS_UP: Keycode = Keycode::new(225 + 8);
const BRIGHTNESS_DOWN: Keycode = Keycode::new(224 + 8);
const PLAY_PAUSE: Keycode = Keycode::new(164 + 8);
const NEXT: Keycode = Keycode::new(163 + 8);
const PREVIOUS: Keycode = Keycode::new(165 + 8);
const STOP: Keycode = Keycode::new(166 + 8);

const KEYS: [(Keycode, MediaKey); 10] = [
    (VOLUME_UP, MediaKey::VolumeUp),
    (VOLUME_DOWN, MediaKey::VolumeDown),
    (MUTE, MediaKey::VolumeMute),
    (MIC_MUTE, MediaKey::MicrophoneMute),
    (BRIGHTNESS_UP, MediaKey::BrightnessUp),
    (BRIGHTNESS_DOWN, MediaKey::BrightnessDown),
    (PLAY_PAUSE, MediaKey::PlayPause),
    (NEXT, MediaKey::Next),
    (PREVIOUS, MediaKey::Previous),
    (STOP, MediaKey::Stop),
];

#[test]
fn each_key_tells_the_shell_what_it_asks_and_no_app_gets_the_key() {
    let mut koema_comp = Headless::new();
    koema_comp.add_output(OUTPUT_SIZE);
    let (mut shell, _) = koema_comp.connect_shell_with_outputs_at(13);
    let mut app = koema_comp.open_app(200, 100);
    for (key, _) in KEYS {
        koema_comp.chord(&[key]);
    }
    koema_comp.roundtrip(&mut shell);
    assert_eq!(
        shell.events.media_keys,
        KEYS.map(|(_, told)| told),
        "each key, once, in order"
    );
    koema_comp.sync(&mut [&mut app]);
    assert!(
        app.client.events.keys.is_empty(),
        "the focused app never got them"
    );
}

/// With the window that asks a password up every one of them still works, and none is typed in it.
#[test]
fn each_key_works_with_the_password_window_up_and_is_not_typed_in_it() {
    let mut koema_comp = Headless::new();
    let (mut shell, _) = koema_comp.connect_shell_with_outputs_at(13);
    let _prompt = open_panel(&mut koema_comp, &mut shell, Layer::Overlay, Exclusive);
    for (key, told) in KEYS {
        shell.events.media_keys.clear();
        koema_comp.chord(&[key]);
        koema_comp.roundtrip(&mut shell);
        assert_eq!(shell.events.media_keys, [told]);
    }
    koema_comp.type_key(KEY_A);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.keys, [KEY_A], "the letter alone");
}

#[test]
fn a_key_the_file_gives_another_action_or_none_tells_nothing_and_an_old_session_is_not_told() {
    let mut koema_comp = Headless::new();
    koema_comp.add_output(OUTPUT_SIZE);
    let (mut shell, _) = koema_comp.connect_shell_with_outputs_at(13);
    koema_comp.configure(
        "media-keys-changed",
        "[shortcuts]\nvolume_up = \"Mod+F9\"\nvolume_mute = \"\"\n",
    );
    koema_comp.chord(&[VOLUME_UP, MUTE]);
    koema_comp.chord(&[KEY_LEFTALT, Keycode::new(67 + 8)]);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(
        shell.events.media_keys,
        [MediaKey::VolumeUp],
        "only the one with new keys"
    );
    drop(shell);

    let mut old = koema_comp.connect_shell();
    let _: KoemaShellV1 = old.bind(12);
    let _ = old.bind_output(0);
    koema_comp.roundtrip(&mut old);
    koema_comp.chord(&[BRIGHTNESS_UP]);
    koema_comp.roundtrip(&mut old);
    assert!(
        old.events.media_keys.is_empty(),
        "an older Koema Shell is not told"
    );
    drop(old);

    let (mut shell, _) = koema_comp.connect_shell_with_outputs_at(13);
    let _lock = koema_comp.lock_session();
    koema_comp.chord(&[BRIGHTNESS_UP]);
    koema_comp.chord(&[VOLUME_DOWN]);
    koema_comp.chord(&[PLAY_PAUSE]);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(
        shell.events.media_keys,
        [MediaKey::BrightnessUp, MediaKey::VolumeDown],
        "locked: the volume and the brightness, not the player"
    );
}

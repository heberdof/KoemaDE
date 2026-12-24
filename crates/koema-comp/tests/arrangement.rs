//! "Koema Comp sem tela": the arrangement of monitors in `koema-comp.toml`, applied when the file is
//! saved and when the set of monitors plugged in changes. The real session's glue is played by
//! [`follow`], which does what `tty.rs` does with [`State::wanted_mode`].

mod common;

use std::path::{Path, PathBuf};

use koema_comp::{
    State,
    arrangement::{Connected, fastest},
};
use smithay::{
    input::keyboard::Keycode,
    output::{Mode, Output, PhysicalProperties, Subpixel},
    utils::{Logical, Point, Rectangle, Transform},
};
use wayland_client::protocol::wl_seat;
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::Layer, zwlr_layer_surface_v1::KeyboardInteractivity,
};

use common::{
    lock::{LockScreen, told},
    *,
};

// xkb keycodes are evdev codes + 8
const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
const KEY_D: Keycode = Keycode::new(32 + 8);
const NEW: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_D];
const PREVIOUS: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFT];

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

fn geometry(koema_comp: &Headless, output: &Output) -> Rectangle<i32, Logical> {
    koema_comp.state.space.output_geometry(output).unwrap()
}

fn scale(output: &Output) -> f64 {
    output.current_scale().fractional_scale()
}

fn config_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("arrangement-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Saves `text` as `dir`'s koema-comp.toml and has Koema Comp read it, as when the file is saved.
fn save(koema_comp: &mut Headless, dir: &Path, text: &str) {
    std::fs::write(dir.join("koema-comp.toml"), text).unwrap();
    koema_comp.state.load_config(dir);
}

/// One `[[arrangement.monitor]]` of a headless monitor (make Koema, model Headless).
fn headless(serial: &str, rest: &str) -> String {
    format!(
        "[[arrangement.monitor]]\nmake = \"Koema\"\nmodel = \"Headless\"\nserial = \"{serial}\"\n{rest}\n"
    )
}

/// The first monitor (1280x720) and a second one, "1" (1920x1080), side by side.
fn two_monitors() -> (Headless, Output, Output) {
    let mut koema_comp = Headless::new();
    let first = koema_comp.output.clone();
    let second = koema_comp.add_monitor("1", (1920, 1080));
    (koema_comp, first, second)
}

#[test]
fn saving_an_arrangement_moves_the_monitors_with_their_windows_and_areas() {
    let dir = config_dir("moves");
    let (mut koema_comp, first, second) = two_monitors();
    assert_eq!(geometry(&koema_comp, &second), rect(1280, 0, 1920, 1080));
    koema_comp.motion(1500.0, 100.0);
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 1380, 100);
    koema_comp.chord(&NEW);
    assert_eq!(workspaces(&koema_comp, &second), (2, 1));

    // the second above, the first under it
    let text = format!(
        "[[arrangement]]\n{}{}",
        headless("0", "x = 320\ny = 1080"),
        headless("1", "x = 0\ny = 0")
    );
    save(&mut koema_comp, &dir, &text);
    koema_comp.sync(&mut [&mut app]);

    assert_eq!(koema_comp.state.config_errors, vec![]);
    assert_eq!(geometry(&koema_comp, &second), rect(0, 0, 1920, 1080));
    assert_eq!(geometry(&koema_comp, &first), rect(320, 1080, 1280, 720));
    assert_eq!(workspaces(&koema_comp, &second), (2, 1), "its Áreas stay with it");
    assert_eq!(workspaces(&koema_comp, &first), (1, 0));
    // the window of its hidden Área comes back at its place on it
    koema_comp.motion(100.0, 100.0);
    koema_comp.chord(&PREVIOUS);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(koema_comp.geometry(&app), rect(100, 100, 400, 300));
}

#[test]
fn saving_a_scale_changes_it_and_taking_it_out_brings_back_the_automatic_one() {
    let dir = config_dir("scale");
    let (mut koema_comp, first, second) = two_monitors();
    let text = format!(
        "[[arrangement]]\n{}{}",
        headless("0", "x = 0\ny = 0"),
        headless("1", "x = 1280\ny = 0\nscale = 2")
    );
    save(&mut koema_comp, &dir, &text);
    assert_eq!((scale(&first), scale(&second)), (1.0, 2.0));
    assert_eq!(geometry(&koema_comp, &second), rect(1280, 0, 960, 540));

    let text = format!(
        "[[arrangement]]\n{}{}",
        headless("0", "x = 0\ny = 0"),
        headless("1", "x = 1280\ny = 0")
    );
    save(&mut koema_comp, &dir, &text);
    // these monitors give no size in millimetres: their automatic scale is 1
    assert_eq!(scale(&second), 1.0);
    assert_eq!(geometry(&koema_comp, &second), rect(1280, 0, 1920, 1080));
}

#[test]
fn each_set_of_monitors_has_its_own_arrangement() {
    let dir = config_dir("sets");
    let mut koema_comp = Headless::new();
    let first = koema_comp.output.clone();
    let text = format!(
        "[[arrangement]]\n{}\n[[arrangement]]\n{}{}",
        headless("0", "scale = 1.5"),
        headless("0", "x = 0\ny = 1080\nscale = 1"),
        headless("1", "x = 0\ny = 0")
    );
    save(&mut koema_comp, &dir, &text);
    assert_eq!(scale(&first), 1.5, "alone");

    let second = koema_comp.add_monitor("1", (1920, 1080));
    assert_eq!(scale(&first), 1.0, "with the second");
    assert_eq!(geometry(&koema_comp, &first), rect(0, 1080, 1280, 720));
    assert_eq!(geometry(&koema_comp, &second), rect(0, 0, 1920, 1080));

    koema_comp.state.remove_output(&second);
    assert_eq!(scale(&first), 1.5, "alone again");
    assert_eq!(geometry(&koema_comp, &first).loc, (0, 0).into());
}

#[test]
fn a_set_the_file_does_not_know_comes_side_by_side_at_the_automatic_scale() {
    let dir = config_dir("unknown");
    let (mut koema_comp, first, second) = two_monitors();
    let text = format!(
        "[[arrangement]]\n{}{}",
        headless("0", "x = 0\ny = 1080\nscale = 2"),
        headless("1", "x = 0\ny = 0")
    );
    save(&mut koema_comp, &dir, &text);
    assert_eq!(scale(&first), 2.0);

    let third = koema_comp.add_monitor("2", (1280, 720));
    assert_eq!(scale(&first), 1.0);
    assert_eq!(geometry(&koema_comp, &first), rect(0, 0, 1280, 720));
    assert_eq!(geometry(&koema_comp, &second), rect(1280, 0, 1920, 1080));
    assert_eq!(geometry(&koema_comp, &third), rect(3200, 0, 1280, 720));
}

#[test]
fn an_impossible_arrangement_is_an_error_and_the_one_in_force_stays() {
    let dir = config_dir("impossible");
    let (mut koema_comp, first, second) = two_monitors();
    let good = format!(
        "[[arrangement]]\n{}{}",
        headless("0", "x = 0\ny = 1080"),
        headless("1", "x = 0\ny = 0")
    );
    save(&mut koema_comp, &dir, &good);
    let in_force = (geometry(&koema_comp, &first), geometry(&koema_comp, &second));
    assert_eq!(in_force, (rect(0, 1080, 1280, 720), rect(0, 0, 1920, 1080)));

    let file = dir.join("koema-comp.toml");
    let error = |line, reason: &str| koema_config::FileError {
        file: file.clone(),
        line: Some(line),
        reason: format!("arrangement: {reason}"),
    };
    // the first, at scale 1.5, is 854 logical pixels wide: it reaches into the second
    let overlapping = format!(
        "[keyboard]\nrepeat_rate = 30\n\n[[arrangement]]\n{}{}",
        headless("0", "x = 0\ny = 0\nscale = 1.5"),
        headless("1", "x = 853\ny = 0")
    );
    save(&mut koema_comp, &dir, &overlapping);
    assert_eq!(
        koema_comp.state.config_errors,
        vec![error(4, "os monitores headless-1 e headless-0 se sobrepõem")]
    );
    assert_eq!(
        (geometry(&koema_comp, &first), geometry(&koema_comp, &second)),
        in_force
    );
    assert_eq!(scale(&first), 1.0);

    // touching is not overlapping
    let touching = overlapping.replace("x = 853", "x = 854");
    save(&mut koema_comp, &dir, &touching);
    assert_eq!(koema_comp.state.config_errors, vec![]);
    assert_eq!(geometry(&koema_comp, &second), rect(854, 0, 1920, 1080));

    save(&mut koema_comp, &dir, &good);
    let unoffered = format!(
        "[[arrangement]]\n{}{}",
        headless("0", "x = 0\ny = 1080\nwidth = 1024\nheight = 768"),
        headless("1", "x = 0\ny = 0")
    );
    save(&mut koema_comp, &dir, &unoffered);
    assert_eq!(
        koema_comp.state.config_errors,
        vec![error(1, "o monitor headless-0 não oferece o modo 1024x768")]
    );
    assert_eq!(
        (geometry(&koema_comp, &first), geometry(&koema_comp, &second)),
        in_force
    );

    // all off is the file's error, found before
    let all_off = format!(
        "[[arrangement]]\n{}{}",
        headless("0", "enabled = false"),
        headless("1", "enabled = false\nx = 5000")
    );
    save(&mut koema_comp, &dir, &all_off);
    assert_eq!(
        koema_comp.state.config_errors,
        vec![error(1, "todos os monitores do conjunto estão desligados")]
    );
    assert_eq!(
        (geometry(&koema_comp, &first), geometry(&koema_comp, &second)),
        in_force
    );
}

#[test]
fn the_scale_option_wins_over_the_file() {
    let dir = config_dir("option");
    let mut koema_comp = Headless::new();
    koema_comp.state.chosen_scales.insert("headless-1".into(), 2.5);
    let second = koema_comp.add_monitor("1", (1920, 1080));
    let text = format!(
        "[[arrangement]]\n{}{}",
        headless("0", "x = 0\ny = 0\nscale = 2"),
        headless("1", "x = 1280\ny = 0\nscale = 1.5")
    );
    save(&mut koema_comp, &dir, &text);
    assert_eq!((scale(&koema_comp.output), scale(&second)), (2.0, 2.5));
}

#[test]
fn an_arrangement_monitors_plugged_in_later_cannot_show_is_an_error_while_they_are_there() {
    let dir = config_dir("later");
    let mut koema_comp = Headless::new();
    let headless_0 = koema_comp.output.clone();
    koema_comp.state.remove_output(&headless_0);
    // read before any monitor is found, as Koema Comp starts
    let overlapping = format!(
        "[[arrangement]]\n{}{}",
        headless("0", "x = 0\ny = 0"),
        headless("1", "x = 100\ny = 0")
    );
    save(&mut koema_comp, &dir, &overlapping);
    assert_eq!(koema_comp.state.config_errors, vec![]);

    let first = koema_comp.add_monitor("0", OUTPUT_SIZE);
    let second = koema_comp.add_monitor("1", (1920, 1080));
    let error = |line| koema_config::FileError {
        file: dir.join("koema-comp.toml"),
        line: Some(line),
        reason: "arrangement: os monitores headless-1 e headless-0 se sobrepõem".into(),
    };
    assert_eq!(koema_comp.state.config_errors, vec![error(1)]);
    assert_eq!(
        geometry(&koema_comp, &first),
        rect(0, 0, 1280, 720),
        "side by side"
    );
    assert_eq!(geometry(&koema_comp, &second), rect(1280, 0, 1920, 1080));

    // saving another key, the error stays, once
    save(
        &mut koema_comp,
        &dir,
        &format!("[keyboard]\nrepeat_rate = 30\n\n{overlapping}"),
    );
    assert_eq!(koema_comp.state.config_errors, vec![error(4)]);
    save(
        &mut koema_comp,
        &dir,
        &format!("[keyboard]\nrepeat_rate = 40\n\n{overlapping}"),
    );
    assert_eq!(koema_comp.state.config_errors, vec![error(4)]);

    // with the second unplugged, the set is another and the error goes
    koema_comp.state.remove_output(&second);
    assert_eq!(koema_comp.state.config_errors, vec![]);
}

#[test]
fn in_the_window_mode_only_the_scale_applies() {
    let dir = config_dir("window");
    let mut koema_comp = Headless::new();
    koema_comp.state.window_mode = true;
    let first = koema_comp.output.clone();
    let second = koema_comp.add_monitor("1", (1920, 1080));
    let text = format!(
        "[[arrangement]]\n{}{}",
        headless(
            "0",
            "x = 0\ny = 1080\nwidth = 1024\nheight = 768\nenabled = false"
        ),
        headless("1", "x = 0\ny = 0\nscale = 2")
    );
    save(&mut koema_comp, &dir, &text);
    assert_eq!(
        koema_comp.state.config_errors,
        vec![],
        "the mode is not looked at"
    );
    assert_eq!(scale(&second), 2.0);
    assert_eq!(
        geometry(&koema_comp, &first),
        rect(0, 0, 1280, 720),
        "still side by side"
    );
    assert_eq!(geometry(&koema_comp, &second), rect(1280, 0, 960, 540));
}

fn mode(width: i32, height: i32, hz: i32) -> Mode {
    Mode {
        size: (width, height).into(),
        refresh: hz * 1000,
    }
}

/// A monitor on connector `name`, offering `modes`, the first preferred; `serial` empty when
/// its EDID gives none.
fn connected(name: &str, serial: &str, modes: Vec<Mode>) -> Connected {
    Connected {
        name: name.into(),
        properties: PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "Koema".into(),
            model: "Plugged".into(),
            serial_number: serial.into(),
        },
        modes,
        preferred: 0,
    }
}

/// What the real session's glue does after a scan or a change of the file: each connected
/// monitor on in the mode Koema Comp wants, or off.
fn follow(state: &mut State) {
    for connected in state.connected.clone() {
        let output = state
            .space
            .outputs()
            .find(|o| o.name() == connected.name)
            .cloned();
        match (output, state.wanted_mode(&connected.name)) {
            (None, Some(index)) => {
                state.add_output(
                    connected.name.clone(),
                    connected.properties.clone(),
                    connected.modes[index],
                    Transform::Normal,
                );
            }
            (Some(output), None) => state.remove_output(&output),
            (Some(output), Some(index)) if output.current_mode() != Some(connected.modes[index]) => {
                state.change_output_mode(&output, connected.modes[index]);
            }
            _ => {}
        }
    }
    state.arrangement_changed = false;
}

#[test]
fn a_monitor_that_offers_no_mode_stays_off() {
    let mut koema_comp = real_session();
    let mut plugged = koema_comp.state.connected.clone();
    plugged.push(connected("HDMI-A-1", "H1", vec![]));
    koema_comp.state.set_connected(plugged);
    assert_eq!(koema_comp.state.wanted_mode("HDMI-A-1"), None);
    assert_eq!(koema_comp.state.wanted_mode("DP-1"), Some(0));
}

fn output(koema_comp: &Headless, name: &str) -> Option<Output> {
    koema_comp
        .state
        .space
        .outputs()
        .find(|o| o.name() == name)
        .cloned()
}

/// Koema Comp in a simulated real session: a monitor with a serial number on DP-1, offering three
/// modes, and the laptop's screen, which gives none, on eDP-1.
fn real_session() -> Headless {
    let mut koema_comp = Headless::new();
    let headless = koema_comp.output.clone();
    koema_comp.state.remove_output(&headless);
    koema_comp.state.set_connected(vec![
        connected(
            "DP-1",
            "D1",
            vec![mode(2560, 1440, 60), mode(1920, 1080, 60), mode(1920, 1080, 75)],
        ),
        connected("eDP-1", "", vec![mode(1920, 1200, 60)]),
    ]);
    follow(&mut koema_comp.state);
    koema_comp
}

const DP_1: &str = "[[arrangement.monitor]]\nmake = \"Koema\"\nmodel = \"Plugged\"\nserial = \"D1\"\n";
const EDP_1: &str = "[[arrangement.monitor]]\nconnector = \"eDP-1\"\n";

#[test]
fn the_mode_and_refresh_rate_change_to_one_the_monitor_offers() {
    let dir = config_dir("mode");
    let mut koema_comp = real_session();
    let dp = output(&koema_comp, "DP-1").unwrap();
    assert_eq!(dp.current_mode(), Some(mode(2560, 1440, 60)), "the preferred one");

    let text = format!(
        "[[arrangement]]\n{DP_1}x = 0\ny = 0\nwidth = 1920\nheight = 1080\nrefresh = 74.973\n\
         {EDP_1}x = 1920\ny = 0\n"
    );
    save(&mut koema_comp, &dir, &text);
    assert!(koema_comp.state.arrangement_changed);
    follow(&mut koema_comp.state);
    assert_eq!(dp.current_mode(), Some(mode(1920, 1080, 75)));
    let edp = output(&koema_comp, "eDP-1").unwrap();
    assert_eq!(geometry(&koema_comp, &edp), rect(1920, 0, 1920, 1200));

    // a refresh rate it does not offer at that size
    save(&mut koema_comp, &dir, &text.replace("74.973", "120"));
    assert_eq!(
        koema_comp.state.config_errors[0].reason,
        "arrangement: o monitor DP-1 não oferece o modo 1920x1080 a 120.000 Hz"
    );
    follow(&mut koema_comp.state);
    assert_eq!(dp.current_mode(), Some(mode(1920, 1080, 75)));
}

#[test]
fn a_monitor_turned_off_by_the_file_takes_its_areas_away_and_stays_off() {
    let dir = config_dir("off");
    let mut koema_comp = real_session();
    let edp = output(&koema_comp, "eDP-1").unwrap();
    let dp = output(&koema_comp, "DP-1").unwrap();
    koema_comp.motion(2600.0, 100.0);
    koema_comp.chord(&NEW);
    assert_eq!(workspaces(&koema_comp, &edp), (2, 1));

    let off = format!("[[arrangement]]\n{DP_1}x = 0\ny = 0\n{EDP_1}enabled = false\n");
    save(&mut koema_comp, &dir, &off);
    follow(&mut koema_comp.state);
    assert_eq!(output(&koema_comp, "eDP-1"), None);
    assert_eq!(workspaces(&koema_comp, &dp), (3, 0), "as when it is unplugged");

    // a scan finds it connected, and it stays off
    let plugged = koema_comp.state.connected.clone();
    koema_comp.state.set_connected(plugged);
    follow(&mut koema_comp.state);
    assert_eq!(output(&koema_comp, "eDP-1"), None);

    // turned on again, its Áreas come back
    let on = off.replace("enabled = false", "x = 2560\ny = 0");
    save(&mut koema_comp, &dir, &on);
    follow(&mut koema_comp.state);
    let edp = output(&koema_comp, "eDP-1").unwrap();
    assert_eq!(workspaces(&koema_comp, &edp), (2, 1));
    assert_eq!(workspaces(&koema_comp, &dp), (1, 0));
    assert_eq!(geometry(&koema_comp, &edp), rect(2560, 0, 1920, 1200));
}

#[test]
fn a_monitor_is_on_in_its_fastest_mode_at_its_own_size_unless_the_gain_is_not_seen() {
    // a 200 Hz monitor that says 60 Hz is its own, as its EDID lists them
    let own_is_slow = [
        mode(2560, 1440, 60),
        mode(2560, 1440, 200),
        mode(2560, 1440, 165),
        mode(1920, 1080, 240),
    ];
    assert_eq!(fastest(&own_is_slow, 0), 1, "never a smaller size, however fast");
    let own_is_fast = [mode(1920, 1080, 60), mode(1920, 1080, 144)];
    assert_eq!(fastest(&own_is_fast, 1), 1);
    let television = [
        Mode {
            size: (3840, 2160).into(),
            refresh: 59_940,
        },
        mode(3840, 2160, 60),
    ];
    assert_eq!(fastest(&television, 0), 0);
    assert_eq!(fastest(&[], 0), 0);
}

const VIRTUAL_2: &str = "[[arrangement.monitor]]\nconnector = \"Virtual-2\"\nx = 1280\ny = 0\n";

/// Two virtual monitors in a simulated real session, side by side: "Virtual-1" at 1280x800 and,
/// right of it, "Virtual-2" at 1024x768, which offers 1920x1080 too. The folder of its file.
fn virtual_monitors(name: &str) -> (Headless, PathBuf) {
    let dir = config_dir(name);
    let mut koema_comp = Headless::new();
    let headless = koema_comp.output.clone();
    koema_comp.state.remove_output(&headless);
    koema_comp.without_tiling_room();
    koema_comp.state.set_connected(vec![
        connected("Virtual-1", "", vec![mode(1280, 800, 60)]),
        connected("Virtual-2", "", vec![mode(1024, 768, 60), mode(1920, 1080, 60)]),
    ]);
    follow(&mut koema_comp.state);
    koema_comp.motion(1400.0, 700.0);
    (koema_comp, dir)
}

/// The file saved with `rest` in the entry of the second monitor, and followed.
fn second_monitor(koema_comp: &mut Headless, dir: &Path, rest: &str) {
    let text = format!(
        "[tiling]\ngap = 0\nmargin = 0\nborder_width = 0\n\n[[arrangement]]\n[[arrangement.monitor]]\nconnector = \"Virtual-1\"\nx = 0\ny = 0\n\
         {VIRTUAL_2}{rest}\n"
    );
    save(koema_comp, dir, &text);
    assert_eq!(koema_comp.state.config_errors, []);
    follow(&mut koema_comp.state);
}

const BIG: &str = "width = 1920\nheight = 1080\n";
const SMALL: &str = "width = 1024\nheight = 768\n";
const OFF: &str = "width = 1024\nheight = 768\nenabled = false\n";

/// The second monitor from 1024x768 to 1920x1080, off, and on again at 1024x768.
fn bigger_off_and_back(koema_comp: &mut Headless, dir: &Path) {
    second_monitor(koema_comp, dir, BIG);
    second_monitor(koema_comp, dir, OFF);
    let first = output(koema_comp, "Virtual-1").unwrap();
    assert_eq!(output(koema_comp, "Virtual-2"), None);
    assert_eq!(
        workspaces(koema_comp, &first),
        (2, 0),
        "its Área went to the other"
    );
    second_monitor(koema_comp, dir, SMALL);
    let second = output(koema_comp, "Virtual-2").unwrap();
    assert_eq!(geometry(koema_comp, &second), rect(1280, 0, 1024, 768));
}

/// What the Koema Shell anchors on a monitor: a bar of the Ilha, which reserves the top 48
/// pixels, and the Barra de Tarefas, which reserves the bottom 48.
fn open_shell(koema_comp: &mut Headless, monitor: usize) -> (TestClient, Bar, Bar) {
    let mut shell = koema_comp.connect();
    let output = shell.bind_output(monitor);
    let island = open_island_bar_on(koema_comp, &mut shell, Some(&output));
    island.layer.set_exclusive_zone(40);
    island.surface.commit();
    let bar = open_bar_on(koema_comp, &mut shell, Some(&output));
    (shell, island, bar)
}

#[test]
fn a_window_is_back_in_place_after_its_monitor_changes_resolution_and_is_turned_off_and_on() {
    let (mut koema_comp, dir) = virtual_monitors("place-resolution");
    let mut app = koema_comp.open_app(697, 529);
    let place = rect(1280 + 163, 117, 697, 529);
    koema_comp.place(&app, place.loc.x, place.loc.y);
    let shell = open_shell(&mut koema_comp, 1);

    bigger_off_and_back(&mut koema_comp, &dir);
    let back = open_shell(&mut koema_comp, 1);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(koema_comp.geometry(&app), place);
    drop((shell, back));
}

#[test]
fn a_window_stays_in_place_when_its_monitor_changes_resolution_and_back_without_going() {
    let (mut koema_comp, dir) = virtual_monitors("place-stays");
    let mut app = koema_comp.open_app(697, 529);
    koema_comp.place(&app, 1280 + 163, 117);
    second_monitor(&mut koema_comp, &dir, BIG);
    second_monitor(&mut koema_comp, &dir, SMALL);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(koema_comp.geometry(&app), rect(1280 + 163, 117, 697, 529));
}

#[test]
fn a_window_does_not_creep_when_the_file_turns_its_monitor_off_and_on_many_times() {
    let (mut koema_comp, dir) = virtual_monitors("creep");
    let mut app = koema_comp.open_app(697, 529);
    let place = rect(1280 + 163, 117, 697, 529);
    koema_comp.place(&app, place.loc.x, place.loc.y);
    second_monitor(&mut koema_comp, &dir, SMALL);

    for time in 1..=4 {
        second_monitor(&mut koema_comp, &dir, OFF);
        second_monitor(&mut koema_comp, &dir, SMALL);
        koema_comp.sync(&mut [&mut app]);
        assert_eq!(koema_comp.geometry(&app), place, "time {time}");
    }
}

#[test]
fn a_window_does_not_creep_when_the_cable_of_its_monitor_is_pulled_out_many_times() {
    let (mut koema_comp, _dir) = virtual_monitors("creep-cable");
    let mut app = koema_comp.open_app(697, 529);
    let place = rect(1280 + 163, 117, 697, 529);
    koema_comp.place(&app, place.loc.x, place.loc.y);
    let both = koema_comp.state.connected.clone();
    for time in 1..=4 {
        let second = output(&koema_comp, "Virtual-2").unwrap();
        koema_comp.state.remove_output(&second);
        koema_comp.state.set_connected(both[..1].to_vec());
        follow(&mut koema_comp.state);
        koema_comp.state.set_connected(both.clone());
        follow(&mut koema_comp.state);
        koema_comp.sync(&mut [&mut app]);
        assert_eq!(koema_comp.geometry(&app), place, "time {time}");
    }
}

#[test]
fn a_window_whose_place_no_longer_fits_comes_back_whole_between_the_ilha_and_the_barra() {
    // the size, where it is on 1920x1080, and where on 1024x768, less 48 at the top and bottom
    let cases = [
        ((697, 529), (1100, 500), (1024 - 697, 768 - 48 - 529)),
        ((697, 529), (20, 48), (20, 48)),
        // taller than what is left: its title bar is in sight
        ((697, 700), (300, 300), (300, 48)),
    ];
    for (index, (size, big, small)) in cases.into_iter().enumerate() {
        let (mut koema_comp, dir) = virtual_monitors(&format!("place-smaller-{index}"));
        second_monitor(&mut koema_comp, &dir, BIG);
        let mut app = koema_comp.open_app(size.0, size.1);
        let shell = open_shell(&mut koema_comp, 1);
        koema_comp.place(&app, 1280 + big.0, big.1);

        second_monitor(&mut koema_comp, &dir, OFF);
        second_monitor(&mut koema_comp, &dir, SMALL);
        let back = open_shell(&mut koema_comp, 1);
        koema_comp.sync(&mut [&mut app]);
        assert_eq!(
            koema_comp.geometry(&app),
            rect(1280 + small.0, small.1, size.0, size.1),
            "from {big:?}"
        );
        drop((shell, back));
    }
}

#[test]
fn minimised_windows_and_the_ones_of_an_area_not_shown_are_back_in_place_too() {
    let (mut koema_comp, dir) = virtual_monitors("place-kept");
    let mut hidden = koema_comp.open_app(697, 529);
    koema_comp.place(&hidden, 1280 + 163, 117);
    koema_comp.chord(&NEW);
    let mut minimised = koema_comp.open_app(501, 333);
    koema_comp.place(&minimised, 1280 + 201, 155);
    let window = koema_comp.window(&minimised);
    koema_comp.state.minimize_window(&window);

    second_monitor(&mut koema_comp, &dir, BIG);
    second_monitor(&mut koema_comp, &dir, OFF);
    second_monitor(&mut koema_comp, &dir, SMALL);
    koema_comp.state.unminimize_window(&window);
    koema_comp.sync(&mut [&mut minimised]);
    assert_eq!(koema_comp.geometry(&minimised), rect(1280 + 201, 155, 501, 333));
    koema_comp.chord(&PREVIOUS);
    koema_comp.sync(&mut [&mut hidden]);
    assert_eq!(koema_comp.geometry(&hidden), rect(1280 + 163, 117, 697, 529));
}

#[test]
fn a_window_moved_while_its_monitor_was_off_goes_to_the_same_relative_place() {
    let (mut koema_comp, dir) = virtual_monitors("place-moved");
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 1280 + 163, 117);
    second_monitor(&mut koema_comp, &dir, SMALL);
    second_monitor(&mut koema_comp, &dir, OFF);
    koema_comp.motion(10.0, 10.0);
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_RIGHT]);
    // its centre in the middle of 1280x800
    koema_comp.place(&app, 440, 250);
    second_monitor(&mut koema_comp, &dir, SMALL);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(
        koema_comp.geometry(&app),
        rect(1280 + 512 - 200, 384 - 150, 400, 300)
    );
}

#[test]
fn a_window_the_other_monitor_pushed_when_it_shrank_is_back_in_place() {
    let (mut koema_comp, dir) = virtual_monitors("place-pushed");
    let mut app = koema_comp.open_app(400, 300);
    let place = rect(1280 + 600, 440, 400, 300);
    koema_comp.place(&app, place.loc.x, place.loc.y);
    second_monitor(&mut koema_comp, &dir, SMALL);
    second_monitor(&mut koema_comp, &dir, OFF);
    koema_comp.motion(10.0, 10.0);
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_RIGHT]);
    let first = output(&koema_comp, "Virtual-1").unwrap();
    let before = koema_comp.geometry(&app);
    koema_comp.state.set_output_scale(&first, 2.0);
    assert_ne!(koema_comp.geometry(&app), before, "pushed into view");
    koema_comp.state.set_output_scale(&first, 1.0);
    second_monitor(&mut koema_comp, &dir, SMALL);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(koema_comp.geometry(&app), place);
}

/// Where `app`'s window is once it drew the size it was asked for, if it was, as apps do.
fn redrawn(koema_comp: &mut Headless, app: &mut App) -> Rectangle<i32, Logical> {
    let heard = app.client.events.xdg_configures.len();
    koema_comp.sync(&mut [app]);
    if app.client.events.xdg_configures.len() > heard {
        koema_comp.redraw_at_configured_size(app);
    }
    koema_comp.geometry(app)
}

#[test]
fn a_window_that_fills_its_monitor_fills_it_again_and_then_floats_where_it_did() {
    let maximise: [Keycode; 2] = [KEY_LEFTALT, KEY_UP];
    for fullscreen in [false, true] {
        let (mut koema_comp, dir) = virtual_monitors(&format!("fills-{fullscreen}"));
        let mut app = koema_comp.open_app(697, 529);
        let place = rect(1280 + 163, 117, 697, 529);
        koema_comp.place(&app, place.loc.x, place.loc.y);
        let shell = open_shell(&mut koema_comp, 1);
        match fullscreen {
            true => app.toplevel.set_fullscreen(None),
            false => koema_comp.chord(&maximise),
        }
        let filled = match fullscreen {
            true => rect(1280, 0, 1024, 768),
            false => rect(1280, 48, 1024, 768 - 96),
        };
        assert_eq!(redrawn(&mut koema_comp, &mut app), filled);

        bigger_off_and_back(&mut koema_comp, &dir);
        let back = open_shell(&mut koema_comp, 1);
        assert_eq!(redrawn(&mut koema_comp, &mut app), filled);
        match fullscreen {
            true => app.toplevel.unset_fullscreen(),
            false => {
                let window = koema_comp.window(&app);
                assert!(window.is_maximized());
                app.toplevel.unset_maximized();
            }
        }
        assert_eq!(redrawn(&mut koema_comp, &mut app), place);
        drop((shell, back));
    }
}

#[test]
fn tiled_windows_are_back_in_their_rectangles_and_then_float_where_they_did() {
    let toggle_tiling: [Keycode; 2] = [KEY_LEFTALT, Keycode::new(20 + 8)];
    let (mut koema_comp, dir) = virtual_monitors("place-tiled");
    second_monitor(&mut koema_comp, &dir, SMALL);
    let mut app = koema_comp.open_app(697, 529);
    let place = rect(1280 + 163, 117, 697, 529);
    koema_comp.place(&app, place.loc.x, place.loc.y);
    koema_comp.chord(&toggle_tiling);
    let tile = redrawn(&mut koema_comp, &mut app);
    assert_eq!(tile, rect(1280, 0, 1024, 768));

    bigger_off_and_back(&mut koema_comp, &dir);
    assert_eq!(redrawn(&mut koema_comp, &mut app), tile);
    koema_comp.click(1280.0 + 300.0, 300.0);
    koema_comp.chord(&toggle_tiling);
    assert_eq!(redrawn(&mut koema_comp, &mut app), place);
}

#[test]
fn a_window_is_back_in_place_whatever_the_file_leaves_out_of_the_monitor_it_turns_off() {
    let (mut koema_comp, dir) = virtual_monitors("place-short-entry");
    let mut app = koema_comp.open_app(697, 529);
    let place = rect(1280 + 163, 117, 697, 529);
    koema_comp.place(&app, place.loc.x, place.loc.y);
    second_monitor(&mut koema_comp, &dir, BIG);
    // as someone writes it by hand: with no place
    let off = "[[arrangement]]\n[[arrangement.monitor]]\nconnector = \"Virtual-1\"\nx = 0\ny = 0\n\
               [[arrangement.monitor]]\nconnector = \"Virtual-2\"\nenabled = false\n";
    save(&mut koema_comp, &dir, off);
    follow(&mut koema_comp.state);
    assert_eq!(output(&koema_comp, "Virtual-2"), None);
    second_monitor(&mut koema_comp, &dir, SMALL);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(koema_comp.geometry(&app), place);
}

#[test]
fn a_window_is_back_in_place_after_every_monitor_went() {
    let (mut koema_comp, _dir) = virtual_monitors("place-none");
    let mut app = koema_comp.open_app(697, 529);
    let place = rect(1280 + 163, 117, 697, 529);
    koema_comp.place(&app, place.loc.x, place.loc.y);
    let both = koema_comp.state.connected.clone();
    // to the first, kept with none, and to the first again
    for name in ["Virtual-2", "Virtual-1"] {
        let gone = output(&koema_comp, name).unwrap();
        koema_comp.state.remove_output(&gone);
    }
    koema_comp.state.set_connected(vec![]);
    koema_comp.state.set_connected(both);
    follow(&mut koema_comp.state);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(koema_comp.geometry(&app), place);
}

#[test]
fn a_window_moved_since_its_monitor_came_back_is_left_where_the_user_put_it() {
    let (mut koema_comp, dir) = virtual_monitors("place-theirs");
    let mut app = koema_comp.open_app(697, 529);
    koema_comp.place(&app, 1280 + 163, 117);
    bigger_off_and_back(&mut koema_comp, &dir);
    koema_comp.place(&app, 1280 + 200, 10);
    let shell = open_shell(&mut koema_comp, 1);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(koema_comp.geometry(&app), rect(1280 + 200, 10, 697, 529));
    drop(shell);
}

#[test]
fn a_window_made_bigger_since_its_monitor_came_back_is_not_pulled_back_whole() {
    let (mut koema_comp, dir) = virtual_monitors("place-bigger");
    let mut app = koema_comp.open_app(697, 529);
    koema_comp.place(&app, 1280 + 163, 117);
    bigger_off_and_back(&mut koema_comp, &dir);
    let shell = open_shell(&mut koema_comp, 1);
    // its right and bottom edges dragged past the monitor's, and then the bar draws
    let buffer = app.client.shm_buffer(&app.shm, 900, 700);
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    koema_comp.sync(&mut [&mut app]);
    koema_comp.state.fit_maximized_windows();
    assert_eq!(koema_comp.geometry(&app), rect(1280 + 163, 117, 900, 700));
    drop(shell);
}

#[test]
fn a_window_a_bar_of_the_other_monitor_would_move_is_back_in_place_every_time() {
    let mut koema_comp = Headless::new();
    let headless = koema_comp.output.clone();
    koema_comp.state.remove_output(&headless);
    let both = vec![
        connected("Virtual-1", "", vec![mode(1280, 800, 60)]),
        connected("Virtual-2", "", vec![mode(1280, 800, 60)]),
    ];
    koema_comp.state.set_connected(both.clone());
    follow(&mut koema_comp.state);
    // the Ilha only on the first
    let shell = open_shell(&mut koema_comp, 0);
    koema_comp.motion(1400.0, 700.0);
    let mut app = koema_comp.open_app(697, 529);
    let place = rect(1280 + 163, 20, 697, 529);
    koema_comp.place(&app, place.loc.x, place.loc.y);

    for time in 1..=2 {
        let second = output(&koema_comp, "Virtual-2").unwrap();
        koema_comp.state.remove_output(&second);
        koema_comp.state.set_connected(both[..1].to_vec());
        follow(&mut koema_comp.state);
        // its Área shown on the first meanwhile
        koema_comp.motion(10.0, 700.0);
        koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_RIGHT]);
        let first = output(&koema_comp, "Virtual-1").unwrap();
        assert_eq!(workspaces(&koema_comp, &first), (2, 1));
        koema_comp.state.set_connected(both.clone());
        follow(&mut koema_comp.state);
        koema_comp.sync(&mut [&mut app]);
        assert_eq!(koema_comp.geometry(&app), place, "time {time}");
    }
    drop(shell);
}

/// What the real session's glue does when it finds `connected` plugged in: as a cable is pulled
/// out or put in, or back from another TTY.
fn scan(koema_comp: &mut Headless, connected: &[Connected]) {
    let outputs = koema_comp.state.space.outputs();
    let gone: Vec<Output> = outputs
        .filter(|output| !connected.iter().any(|c| c.name == output.name()))
        .cloned()
        .collect();
    for output in gone {
        koema_comp.state.remove_output(&output);
    }
    koema_comp.state.set_connected(connected.to_vec());
    follow(&mut koema_comp.state);
}

fn has_focus(app: &App) -> bool {
    app.client.events.keyboard_focus.as_ref() == Some(&app.surface)
}

#[test]
fn the_active_window_has_the_keyboard_again_once_the_only_monitor_is_back() {
    let (mut koema_comp, _dir) = virtual_monitors("focus-only");
    let only = koema_comp.state.connected[..1].to_vec();
    scan(&mut koema_comp, &only);
    let mut behind = koema_comp.open_app(400, 300);
    let mut active = koema_comp.open_app(400, 300);
    for time in 1..=2 {
        scan(&mut koema_comp, &[]);
        koema_comp.sync(&mut [&mut behind, &mut active]);
        assert!(!has_focus(&active), "no monitor, nothing to type in");
        scan(&mut koema_comp, &only);
        koema_comp.sync(&mut [&mut behind, &mut active]);
        assert!(has_focus(&active), "time {time}");
    }

    // one opened while there was no monitor has the keyboard, and keeps it
    scan(&mut koema_comp, &[]);
    let mut late = koema_comp.open_app(300, 200);
    assert!(has_focus(&late));
    scan(&mut koema_comp, &only);
    koema_comp.sync(&mut [&mut active, &mut late]);
    assert!(has_focus(&late) && !has_focus(&active));
}

#[test]
fn with_two_monitors_the_keyboard_stays_where_it_was_as_one_comes_back() {
    let (mut koema_comp, _dir) = virtual_monitors("focus-two");
    let both = koema_comp.state.connected.clone();
    let mut second = koema_comp.open_app(400, 300);
    koema_comp.motion(100.0, 700.0);
    let mut first = koema_comp.open_app(400, 300);
    koema_comp.click(1280.0 + 500.0, 384.0);
    koema_comp.sync(&mut [&mut first, &mut second]);
    assert!(has_focus(&second));

    scan(&mut koema_comp, &both[..1]);
    koema_comp.sync(&mut [&mut first, &mut second]);
    assert!(has_focus(&first), "the front one of the monitor that stays");
    scan(&mut koema_comp, &both);
    koema_comp.sync(&mut [&mut first, &mut second]);
    assert!(has_focus(&first) && !has_focus(&second));
}

/// Back from another TTY the glue scans the monitors again. One still there, with the modes it
/// had, is not taken out and in; one that says other modes is.
#[test]
fn the_active_window_has_the_keyboard_after_the_return_from_another_tty() {
    let (mut koema_comp, _dir) = virtual_monitors("focus-tty");
    let mut only = koema_comp.state.connected[..1].to_vec();
    scan(&mut koema_comp, &only);
    let mut app = koema_comp.open_app(400, 300);
    let lit = output(&koema_comp, "Virtual-1");

    scan(&mut koema_comp, &only);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(output(&koema_comp, "Virtual-1"), lit, "never taken out");
    assert!(has_focus(&app));

    only[0].modes.push(mode(1024, 768, 60));
    koema_comp.state.remove_output(lit.as_ref().unwrap());
    scan(&mut koema_comp, &only);
    koema_comp.sync(&mut [&mut app]);
    assert_ne!(output(&koema_comp, "Virtual-1"), lit, "taken out and in");
    assert!(has_focus(&app));
}

/// Saves an arrangement of monitors told apart by their connectors, each with the rest of its
/// entry, and has it followed.
fn arrange(koema_comp: &mut Headless, dir: &Path, monitors: &[(&str, &str)]) {
    let entries: String = (monitors.iter())
        .map(|(name, rest)| format!("[[arrangement.monitor]]\nconnector = \"{name}\"\n{rest}\n"))
        .collect();
    save(koema_comp, dir, &format!("[[arrangement]]\n{entries}"));
    assert_eq!(koema_comp.state.config_errors, []);
    follow(&mut koema_comp.state);
}

/// The monitor each window is on, by name; none for one not on screen.
fn monitors_of(koema_comp: &Headless, apps: &[&App]) -> Vec<Option<String>> {
    let on = |app: &&App| {
        let surface = koema_comp.server_surface(&app.client, &app.surface);
        let mut windows = koema_comp.state.space.elements();
        let window = windows.find(|w| w.toplevel().unwrap().wl_surface() == &surface)?;
        Some(koema_comp.state.output_of(window)?.name())
    };
    apps.iter().map(on).collect()
}

/// Two monitors with a floating window each; the file turns one off with an entry that puts it
/// over the other, `stays`. Until the glue does it both are there, and neither may take a
/// window of the other: not then, nor as the monitor comes back.
fn turned_off_over(stays: &str, off: [(&str, &str); 2]) {
    let on = [("Virtual-1", "x = 0\ny = 0"), ("Virtual-2", "x = 1280\ny = 0")];
    let (mut koema_comp, dir) = virtual_monitors(&format!("off-over-{stays}"));
    arrange(&mut koema_comp, &dir, &on);
    koema_comp.motion(100.0, 700.0);
    // an Área of its own: the one it has came from the headless monitor, and goes back to that
    koema_comp.chord(&NEW);
    // each centre within the size of the other monitor too
    let mut first = koema_comp.open_app(300, 200);
    koema_comp.place(&first, 201, 155);
    koema_comp.motion(1400.0, 700.0);
    let mut second = koema_comp.open_app(400, 300);
    koema_comp.place(&second, 1280 + 163, 117);

    arrange(&mut koema_comp, &dir, &off);
    koema_comp.sync(&mut [&mut first, &mut second]);
    let staying = |name: &str| (name == stays).then(|| name.to_owned());
    assert_eq!(
        monitors_of(&koema_comp, &[&first, &second]),
        [staying("Virtual-1"), staying("Virtual-2")],
        "in sight: only the window of the one that stays"
    );
    let (app, place) = match stays {
        "Virtual-1" => (&first, rect(201, 155, 300, 200)),
        _ => (&second, rect(163, 117, 400, 300)),
    };
    assert_eq!(koema_comp.geometry(app), place);

    arrange(&mut koema_comp, &dir, &on);
    koema_comp.sync(&mut [&mut first, &mut second]);
    assert_eq!(koema_comp.geometry(&first), rect(201, 155, 300, 200));
    assert_eq!(koema_comp.geometry(&second), rect(1280 + 163, 117, 400, 300));
}

#[test]
fn a_monitor_turned_off_with_no_place_takes_no_window_of_the_first() {
    let off = [("Virtual-1", "x = 0\ny = 0"), ("Virtual-2", "enabled = false")];
    turned_off_over("Virtual-1", off);
}

#[test]
fn a_monitor_turned_off_under_the_one_that_stays_leaves_it_no_window() {
    let off = [("Virtual-1", "enabled = false"), ("Virtual-2", "x = 0\ny = 0")];
    turned_off_over("Virtual-2", off);
}

/// The Painel de Configurações keeps the place of a monitor it turns off, and closes the gap: the
/// one right of it is written at that same place.
#[test]
fn the_middle_monitor_turned_off_leaves_no_window_to_the_one_that_takes_its_place() {
    let (mut koema_comp, dir) = virtual_monitors("off-middle");
    let mut three = koema_comp.state.connected.clone();
    three.push(connected("Virtual-3", "", vec![mode(1024, 768, 60)]));
    scan(&mut koema_comp, &three);
    let at = |x: i32, rest: &str| format!("x = {x}\ny = 0\n{rest}");
    let (zero, middle, right) = (at(0, ""), at(1280, ""), at(1280 + 1024, ""));
    let on = [
        ("Virtual-1", &*zero),
        ("Virtual-2", &*middle),
        ("Virtual-3", &*right),
    ];
    arrange(&mut koema_comp, &dir, &on);
    let mut second = koema_comp.open_app(400, 300);
    koema_comp.place(&second, 1280 + 163, 117);
    koema_comp.motion(1280.0 + 1024.0 + 100.0, 700.0);
    let mut third = koema_comp.open_app(300, 200);
    koema_comp.place(&third, 1280 + 1024 + 201, 155);

    let off = at(1280, "enabled = false");
    arrange(
        &mut koema_comp,
        &dir,
        &[on[0], ("Virtual-2", &off), ("Virtual-3", &middle)],
    );
    koema_comp.sync(&mut [&mut second, &mut third]);
    assert_eq!(
        monitors_of(&koema_comp, &[&second, &third]),
        [None, Some("Virtual-3".into())]
    );
    assert_eq!(koema_comp.geometry(&third), rect(1280 + 201, 155, 300, 200));

    arrange(&mut koema_comp, &dir, &on);
    koema_comp.sync(&mut [&mut second, &mut third]);
    assert_eq!(koema_comp.geometry(&second), rect(1280 + 163, 117, 400, 300));
    assert_eq!(
        koema_comp.geometry(&third),
        rect(1280 + 1024 + 201, 155, 300, 200)
    );
}

/// A letter, as evdev numbers it.
const TYPED: u32 = 30;
const NEXT: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_RIGHT];
const SEND_LEFT: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTSHIFT, KEY_LEFT];
const SEND_RIGHT: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTSHIFT, KEY_RIGHT];

#[test]
fn a_window_whose_monitor_went_arrives_under_the_ilha_of_the_other() {
    let (mut koema_comp, dir) = virtual_monitors("place-arrives");
    let shell = open_shell(&mut koema_comp, 0);
    let mut app = koema_comp.open_app(697, 529);
    let place = rect(1280 + 163, 117, 697, 529);
    koema_comp.place(&app, place.loc.x, place.loc.y);
    second_monitor(&mut koema_comp, &dir, BIG);
    second_monitor(&mut koema_comp, &dir, OFF);
    koema_comp.motion(10.0, 700.0);
    koema_comp.chord(&NEXT);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(koema_comp.geometry(&app), rect(0, 48, 697, 529));

    second_monitor(&mut koema_comp, &dir, SMALL);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(koema_comp.geometry(&app), place, "not the user's move");
    drop(shell);
}

/// The command `name` of the socket, which must be done.
fn command(koema_comp: &mut Headless, name: &str, arguments: &str) {
    let request = format!(r#"{{"command":"{name}"{arguments}}}"#);
    let reply = koema_comp::query::answer(&mut koema_comp.state, request.as_bytes());
    let reply = String::from_utf8(reply).unwrap();
    assert!(!reply.contains("error"), "{name}: {reply}");
}

fn tiling_of_first_area(koema_comp: &mut Headless, on: bool) {
    let second = output(koema_comp, "Virtual-2").unwrap();
    let area = koema_comp.state.workspaces[&second].list[0].id.number();
    let arguments = format!(r#","workspace":{area},"on":{on}"#);
    command(koema_comp, "set-tiling", &arguments);
}

fn minimise_focused(koema_comp: &mut Headless) {
    let focused = koema_comp.state.focused_window().unwrap();
    koema_comp.state.minimize_window(&focused);
}

/// A window at the bottom right of its monitor, taken from where it floats by `take`; then the
/// monitor goes, is back smaller, and `give` brings the window, the socket's number of which it
/// is given, back to where it floats: whole between the bars of the smaller monitor.
fn restored_on_a_smaller_monitor(
    name: &str,
    take: impl Fn(&mut Headless, u64),
    give: impl Fn(&mut Headless, u64),
) {
    let (mut koema_comp, dir) = virtual_monitors(&format!("restored-{name}"));
    second_monitor(&mut koema_comp, &dir, BIG);
    let mut app = koema_comp.open_app(697, 529);
    koema_comp.place(&app, 1280 + 1100, 500);
    let number = koema_comp.window(&app).number();
    take(&mut koema_comp, number);
    second_monitor(&mut koema_comp, &dir, OFF);
    second_monitor(&mut koema_comp, &dir, SMALL);
    let shell = open_shell(&mut koema_comp, 1);
    koema_comp.motion(1400.0, 700.0);
    give(&mut koema_comp, number);
    assert_eq!(
        redrawn(&mut koema_comp, &mut app),
        rect(1280 + 1024 - 697, 768 - 48 - 529, 697, 529),
        "{name}"
    );
    drop(shell);
}

fn window(number: u64) -> String {
    format!(r#","window":{number}"#)
}

#[test]
fn a_maximised_window_is_restored_inside_its_monitor_back_smaller() {
    restored_on_a_smaller_monitor(
        "maximised",
        |koema_comp, number| command(koema_comp, "maximize-window", &window(number)),
        |koema_comp, number| command(koema_comp, "restore-window", &window(number)),
    );
}

#[test]
fn a_maximised_and_minimised_window_is_restored_inside_its_monitor_back_smaller() {
    restored_on_a_smaller_monitor(
        "minimised",
        |koema_comp, number| {
            command(koema_comp, "maximize-window", &window(number));
            minimise_focused(koema_comp);
        },
        |koema_comp, number| {
            command(koema_comp, "restore-window", &window(number));
            command(koema_comp, "unminimize-window", "");
        },
    );
}

#[test]
fn a_window_floats_again_inside_its_monitor_back_smaller_as_tiling_goes_off() {
    restored_on_a_smaller_monitor(
        "tiling",
        |koema_comp, _| tiling_of_first_area(koema_comp, true),
        |koema_comp, _| tiling_of_first_area(koema_comp, false),
    );
}

#[test]
fn a_window_on_a_hidden_area_floats_again_inside_its_monitor_back_smaller_as_tiling_goes_off() {
    restored_on_a_smaller_monitor(
        "tiling-hidden",
        |koema_comp, _| {
            tiling_of_first_area(koema_comp, true);
            koema_comp.chord(&NEW);
        },
        |koema_comp, _| {
            tiling_of_first_area(koema_comp, false);
            koema_comp.chord(&PREVIOUS);
        },
    );
}

#[test]
fn a_window_taken_out_of_a_layout_floats_inside_its_monitor_back_smaller() {
    restored_on_a_smaller_monitor(
        "out",
        |koema_comp, _| tiling_of_first_area(koema_comp, true),
        |koema_comp, number| command(koema_comp, "toggle-floating", &window(number)),
    );
}

#[test]
fn a_window_taken_out_of_a_hidden_layout_floats_inside_its_monitor_back_smaller() {
    restored_on_a_smaller_monitor(
        "out-hidden",
        |koema_comp, _| {
            tiling_of_first_area(koema_comp, true);
            koema_comp.chord(&NEW);
        },
        |koema_comp, number| {
            command(koema_comp, "toggle-floating", &window(number));
            koema_comp.chord(&PREVIOUS);
        },
    );
}

#[test]
fn a_tiled_window_sent_to_a_floating_area_floats_inside_its_monitor_back_smaller() {
    restored_on_a_smaller_monitor(
        "sent-hidden",
        |koema_comp, _| {
            tiling_of_first_area(koema_comp, true);
            minimise_focused(koema_comp);
            koema_comp.chord(&NEW);
        },
        |koema_comp, number| {
            command(koema_comp, "move-window-to-next-workspace", &window(number));
            command(koema_comp, "unminimize-window", "");
        },
    );
}

#[test]
fn a_window_maximised_on_the_other_monitor_is_restored_inside_its_own() {
    let (mut koema_comp, dir) = virtual_monitors("restored-other");
    second_monitor(&mut koema_comp, &dir, SMALL);
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 1280 + 163, 117);
    second_monitor(&mut koema_comp, &dir, OFF);
    koema_comp.motion(10.0, 10.0);
    koema_comp.chord(&NEXT);
    // whole on 1280x800, off 1024x768
    koema_comp.place(&app, 860, 490);
    let number = window(koema_comp.window(&app).number());
    command(&mut koema_comp, "maximize-window", &number);
    redrawn(&mut koema_comp, &mut app);
    second_monitor(&mut koema_comp, &dir, SMALL);
    redrawn(&mut koema_comp, &mut app);
    command(&mut koema_comp, "restore-window", &number);
    assert_eq!(
        redrawn(&mut koema_comp, &mut app),
        rect(1280 + 1024 - 400, 768 - 300, 400, 300)
    );
}

#[test]
fn the_frame_of_a_restored_window_counts() {
    let (mut koema_comp, dir) = virtual_monitors("restored-frame");
    second_monitor(&mut koema_comp, &dir, BIG);
    let mut app = koema_comp.open_decorated_app(697, 529, None);
    let bar = koema_comp::frame::TITLE_BAR_HEIGHT;
    koema_comp.place(&app, 1280 + 1100, 500);
    assert_eq!(koema_comp.geometry(&app).size.h, 529 + bar);
    let number = window(koema_comp.window(&app).number());
    command(&mut koema_comp, "maximize-window", &number);
    redrawn(&mut koema_comp, &mut app);
    second_monitor(&mut koema_comp, &dir, SMALL);
    redrawn(&mut koema_comp, &mut app);
    command(&mut koema_comp, "restore-window", &number);
    let bottom_right = rect(1280 + 1024 - 697, 768 - 529 - bar, 697, 529 + bar);
    assert_eq!(redrawn(&mut koema_comp, &mut app), bottom_right);
}

#[test]
fn a_window_partly_out_of_its_monitor_is_restored_where_the_user_had_it() {
    let (mut koema_comp, dir) = virtual_monitors("restored-same");
    second_monitor(&mut koema_comp, &dir, SMALL);
    let shell = open_shell(&mut koema_comp, 1);
    let mut app = koema_comp.open_app(400, 300);
    let number = window(koema_comp.window(&app).number());
    // past the left edge, under the Ilha, and past the right and bottom ones
    for (x, y) in [(-50, 117), (163, 10), (900, 700)] {
        koema_comp.place(&app, 1280 + x, y);
        for (take, give) in [
            ("maximize-window", "restore-window"),
            ("toggle-tiling", "toggle-tiling"),
        ] {
            let arguments = if take == "toggle-tiling" { "" } else { &number };
            command(&mut koema_comp, take, arguments);
            redrawn(&mut koema_comp, &mut app);
            command(&mut koema_comp, give, arguments);
            let place = rect(1280 + x, y, 400, 300);
            assert_eq!(redrawn(&mut koema_comp, &mut app), place, "{take}");
        }
    }
    drop(shell);
}

/// Sent to the other monitor and back four times from each, by the shortcut or, minimised, by
/// the socket, a window that fits on both ends where it began.
fn sent_and_back(name: &str, minimised: bool, bars: bool) {
    let (mut koema_comp, dir) = virtual_monitors(&format!("sent-back-{name}"));
    second_monitor(&mut koema_comp, &dir, BIG);
    let shells = bars.then(|| [0, 1].map(|monitor| open_shell(&mut koema_comp, monitor)));
    let there_and_back = |koema_comp: &mut Headless, app: &mut App, place: Rectangle<i32, Logical>| {
        koema_comp.place(app, place.loc.x, place.loc.y);
        let element = koema_comp.window(app);
        let (left, right) = ("window-to-left-monitor", "window-to-right-monitor");
        let (away, back, keys) = match place.loc.x < 1280 {
            true => (right, left, [SEND_RIGHT, SEND_LEFT]),
            false => (left, right, [SEND_LEFT, SEND_RIGHT]),
        };
        for time in 1..=4 {
            if minimised {
                koema_comp.state.minimize_window(&element);
                command(koema_comp, away, &window(element.number()));
                command(koema_comp, back, &window(element.number()));
                koema_comp.state.unminimize_window(&element);
            } else {
                koema_comp.chord(&keys[0]);
                assert_ne!(koema_comp.geometry(app), place);
                koema_comp.chord(&keys[1]);
            }
            koema_comp.sync(&mut [app]);
            assert_eq!(koema_comp.geometry(app), place, "time {time}");
        }
    };
    let mut app = koema_comp.open_app(401, 301);
    // many places: whether one loses a pixel hangs on its fraction
    for by in 0..30 {
        there_and_back(&mut koema_comp, &mut app, rect(203 + by, 157 + by, 401, 301));
        there_and_back(
            &mut koema_comp,
            &mut app,
            rect(1280 + 603 + by, 357 + by, 401, 301),
        );
    }
    drop(shells);
}

#[test]
fn a_window_sent_to_the_other_monitor_and_back_is_where_it_was() {
    sent_and_back("shown", false, false);
    sent_and_back("shown-bars", false, true);
}

#[test]
fn a_minimised_window_sent_to_the_other_monitor_and_back_is_where_it_was() {
    sent_and_back("minimised", true, false);
    sent_and_back("minimised-bars", true, true);
}

/// Two monitors of the same size, and a window as tall as nearly all of the left one, where Koema
/// Comp opened it; its monitor goes, and the other's Ilha covers its top.
fn opened_window_under_the_others_ilha(before: bool) {
    let (mut koema_comp, _dir) = virtual_monitors(&format!("place-reopened-{before}"));
    let same = |name| connected(name, "", vec![mode(1280, 800, 60)]);
    let both = [same("Virtual-1"), same("Virtual-2")];
    scan(&mut koema_comp, &[]);
    scan(&mut koema_comp, &both);
    let mut shell = before.then(|| open_shell(&mut koema_comp, 1));
    koema_comp.motion(10.0, 700.0);
    // an Área of its own: the one it has came from the headless monitor, and goes back to that
    koema_comp.chord(&NEW);
    let mut app = koema_comp.open_app(697, 740);
    let place = koema_comp.geometry(&app);
    assert!(place.loc.y < 48, "{place:?}");

    scan(&mut koema_comp, &both[1..]);
    // its Área shown on the other
    koema_comp.motion(10.0, 700.0);
    while monitors_of(&koema_comp, &[&app]) == [None] {
        let second = output(&koema_comp, "Virtual-2").unwrap();
        let (count, shown) = workspaces(&koema_comp, &second);
        assert!(shown + 1 < count, "its Área is on the other monitor");
        koema_comp.chord(&NEXT);
    }
    shell = shell.or_else(|| Some(open_shell(&mut koema_comp, 0)));
    koema_comp.sync(&mut [&mut app]);
    assert!(koema_comp.geometry(&app).loc.y >= 48, "out from under the Ilha");
    scan(&mut koema_comp, &both);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(koema_comp.geometry(&app), place);
    drop(shell);
}

#[test]
fn a_window_opened_by_koema_comp_is_back_in_place_after_the_others_ilha_covered_it() {
    opened_window_under_the_others_ilha(true);
}

#[test]
fn a_window_opened_by_koema_comp_is_back_in_place_after_an_ilha_opened_over_it() {
    opened_window_under_the_others_ilha(false);
}

/// `first` on Virtual-1 and `second` on Virtual-2, whose plugged in monitors are also returned;
/// the pointer is on Virtual-1 and `first` has the keyboard.
fn a_window_on_each(name: &str) -> (Headless, Vec<Connected>, App, App) {
    let (mut koema_comp, _dir) = virtual_monitors(name);
    let both = koema_comp.state.connected.clone();
    let second = koema_comp.open_app(400, 300);
    koema_comp.motion(100.0, 700.0);
    koema_comp.click(100.0, 700.0);
    // its first one came from the monitor of the harness, taken out
    koema_comp.chord(&NEW);
    let first = koema_comp.open_app(400, 300);
    let on = monitors_of(&koema_comp, &[&first, &second]);
    assert_eq!(on, [Some("Virtual-1".into()), Some("Virtual-2".into())]);
    (koema_comp, both, first, second)
}

/// Locks the session, confirmed without a frame: with the monitors off there is none to wait for.
fn lock(koema_comp: &mut Headless) -> LockScreen {
    koema_comp.state.power_off_monitors().unwrap();
    let screen = koema_comp.lock_session();
    assert_eq!(told(&screen.told), ["locked"]);
    screen
}

fn close(koema_comp: &mut Headless, mut app: App) {
    app.toplevel.destroy();
    app.surface.destroy();
    koema_comp.roundtrip(&mut app.client);
}

#[test]
fn a_window_comes_back_with_the_keyboard_when_the_other_monitor_has_no_window() {
    let (mut koema_comp, _dir) = virtual_monitors("focus-empty");
    let both = koema_comp.state.connected.clone();
    let mut app = koema_comp.open_app(400, 300);
    assert_eq!(monitors_of(&koema_comp, &[&app]), [Some("Virtual-2".into())]);
    for time in 1..=2 {
        scan(&mut koema_comp, &both[..1]);
        koema_comp.sync(&mut [&mut app]);
        assert!(!has_focus(&app), "off screen");
        scan(&mut koema_comp, &both);
        koema_comp.sync(&mut [&mut app]);
        assert!(has_focus(&app), "time {time}");
    }

    // a click on the empty desktop took it from the window before the cable went
    koema_comp.click(100.0, 700.0);
    scan(&mut koema_comp, &both[..1]);
    scan(&mut koema_comp, &both);
    koema_comp.sync(&mut [&mut app]);
    assert!(!has_focus(&app));
}

/// A KVM switch takes both monitors and gives them back, in any order.
#[test]
fn the_window_that_had_the_keyboard_has_it_again_once_both_monitors_are_back() {
    for case in 0..8 {
        let (on_second, second_goes_first, second_comes_first) =
            (case & 1 != 0, case & 2 != 0, case & 4 != 0);
        let (mut koema_comp, both, mut first, mut second) = a_window_on_each(&format!("focus-kvm-{case}"));
        if on_second {
            koema_comp.click(1280.0 + 500.0, 384.0);
        }
        koema_comp.sync(&mut [&mut first, &mut second]);
        assert_eq!((has_focus(&first), has_focus(&second)), (!on_second, on_second));

        let alone = |second: bool| if second { &both[1..] } else { &both[..1] };
        scan(&mut koema_comp, alone(!second_goes_first));
        scan(&mut koema_comp, &[]);
        scan(&mut koema_comp, alone(second_comes_first));
        koema_comp.sync(&mut [&mut first, &mut second]);
        assert!(
            has_focus(&first) || has_focus(&second),
            "one in sight has it meanwhile"
        );
        scan(&mut koema_comp, &both);
        koema_comp.sync(&mut [&mut first, &mut second]);
        assert_eq!(
            (has_focus(&first), has_focus(&second)),
            (!on_second, on_second),
            "on the second: {on_second}, it goes first: {second_goes_first}, comes first: {second_comes_first}"
        );
    }
}

#[test]
fn a_window_typed_in_while_the_other_monitor_is_still_out_keeps_the_keyboard() {
    let (mut koema_comp, both, mut first, mut second) = a_window_on_each("focus-typed");
    scan(&mut koema_comp, &both[1..]);
    scan(&mut koema_comp, &[]);
    scan(&mut koema_comp, &both[1..]);
    koema_comp.type_key(TYPED);
    scan(&mut koema_comp, &both);
    koema_comp.sync(&mut [&mut first, &mut second]);
    assert!(has_focus(&second) && !has_focus(&first));
}

#[test]
fn a_window_that_closes_leaves_the_keyboard_to_one_of_its_monitor() {
    let (mut koema_comp, both, mut first, mut second) = a_window_on_each("focus-closes");
    scan(&mut koema_comp, &both[..1]);
    let notice = koema_comp.open_app(300, 200);
    // the windows of the monitor that comes back go in front of those of the other
    scan(&mut koema_comp, &both);
    close(&mut koema_comp, notice);
    koema_comp.sync(&mut [&mut first, &mut second]);
    assert!(has_focus(&first) && !has_focus(&second));

    // with none left there, one the user sees on the other
    close(&mut koema_comp, first);
    koema_comp.sync(&mut [&mut second]);
    assert!(has_focus(&second));
}

#[test]
fn a_panel_gives_the_keyboard_back_on_the_monitor_of_the_window_that_left_meanwhile() {
    for closes in [true, false] {
        let (mut koema_comp, both, mut first, mut second) =
            a_window_on_each(&format!("focus-panel-{closes}"));
        scan(&mut koema_comp, &both[..1]);
        let notice = koema_comp.open_app(300, 200);
        scan(&mut koema_comp, &both);
        let mut shell = koema_comp.connect();
        let panel = open_panel(
            &mut koema_comp,
            &mut shell,
            Layer::Top,
            KeyboardInteractivity::OnDemand,
        );
        if closes {
            close(&mut koema_comp, notice);
        } else {
            let window = koema_comp.window(&notice);
            koema_comp.state.minimize_window(&window);
        }
        panel.layer.destroy();
        panel.surface.destroy();
        koema_comp.roundtrip(&mut shell);
        koema_comp.sync(&mut [&mut first, &mut second]);
        assert!(has_focus(&first) && !has_focus(&second), "closes: {closes}");
    }
}

#[test]
fn an_area_of_a_monitor_that_went_shows_with_the_keyboard_in_its_front_window() {
    let (mut koema_comp, both, mut first, mut second) = a_window_on_each("focus-guest");
    scan(&mut koema_comp, &both[..1]);
    koema_comp.chord(&NEXT);
    koema_comp.sync(&mut [&mut first, &mut second]);
    assert_eq!(monitors_of(&koema_comp, &[&second]), [Some("Virtual-1".into())]);
    assert!(has_focus(&second));

    // left on purpose, it has no active window
    let (mut koema_comp, both, mut first, mut second) = a_window_on_each("focus-guest-empty");
    koema_comp.click(100.0, 700.0);
    scan(&mut koema_comp, &both[..1]);
    koema_comp.chord(&NEXT);
    koema_comp.sync(&mut [&mut first, &mut second]);
    assert_eq!(monitors_of(&koema_comp, &[&second]), [Some("Virtual-1".into())]);
    assert!(!has_focus(&first) && !has_focus(&second));
}

/// Any monitor goes and comes back with the session locked: no window hears a key meanwhile, and
/// the one that had the keyboard has it at the unlock.
#[test]
fn locked_a_monitor_that_goes_or_comes_leaves_the_keyboard_to_the_same_window_at_the_unlock() {
    for case in 0..8 {
        let (on_second, second_goes, all_go) = (case & 1 != 0, case & 2 != 0, case & 4 != 0);
        let (mut koema_comp, both, mut first, mut second) = a_window_on_each(&format!("focus-locked-{case}"));
        if on_second {
            koema_comp.click(1280.0 + 500.0, 384.0);
        }
        let mut screen = lock(&mut koema_comp);
        let stays = if second_goes { &both[..1] } else { &both[1..] };
        let steps = [stays, if all_go { &[] } else { stays }, stays, &both[..]];
        for step in steps {
            scan(&mut koema_comp, step);
            koema_comp.type_key(TYPED);
            koema_comp.sync(&mut [&mut first, &mut second]);
            assert!(!has_focus(&first) && !has_focus(&second), "locked");
            assert_eq!(koema_comp.state.focused_window(), None);
        }
        screen.lock.unlock_and_destroy();
        koema_comp.roundtrip(&mut screen.client);
        koema_comp.sync(&mut [&mut first, &mut second]);
        assert_eq!(
            (has_focus(&first), has_focus(&second)),
            (!on_second, on_second),
            "on the second: {on_second}, it goes: {second_goes}, both go: {all_go}"
        );
        assert!(first.client.events.keys.is_empty());
        assert!(second.client.events.keys.is_empty());
    }
}

#[test]
fn unlocked_with_the_monitor_still_out_one_in_sight_has_the_keyboard() {
    let (mut koema_comp, both, mut first, mut second) = a_window_on_each("focus-unlocked-out");
    let mut screen = lock(&mut koema_comp);
    scan(&mut koema_comp, &both[1..]);
    screen.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut screen.client);
    koema_comp.sync(&mut [&mut first, &mut second]);
    assert!(has_focus(&second) && !has_focus(&first));

    // with no window in sight, its own has it as the monitor comes back
    let (mut koema_comp, _dir) = virtual_monitors("focus-unlocked-empty");
    let both = koema_comp.state.connected.clone();
    let mut app = koema_comp.open_app(400, 300);
    let mut screen = lock(&mut koema_comp);
    scan(&mut koema_comp, &both[..1]);
    screen.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut screen.client);
    scan(&mut koema_comp, &both);
    koema_comp.sync(&mut [&mut app]);
    assert!(has_focus(&app));
}

#[test]
fn locked_with_a_panel_open_it_has_the_keyboard_at_the_unlock_or_its_window_once_it_is_gone() {
    for closes in [false, true] {
        let (mut koema_comp, both, mut first, mut second) =
            a_window_on_each(&format!("focus-locked-panel-{closes}"));
        let mut shell = koema_comp.connect();
        shell.bind::<wl_seat::WlSeat>(9).get_keyboard(&shell.qh, ());
        let panel = open_panel(
            &mut koema_comp,
            &mut shell,
            Layer::Top,
            KeyboardInteractivity::OnDemand,
        );
        assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&panel.surface));
        let mut screen = lock(&mut koema_comp);
        // the Painel is on the first monitor
        scan(&mut koema_comp, &both[..1]);
        scan(&mut koema_comp, &both);
        if closes {
            panel.layer.destroy();
            panel.surface.destroy();
        }
        koema_comp.roundtrip(&mut shell);
        screen.lock.unlock_and_destroy();
        koema_comp.roundtrip(&mut screen.client);
        koema_comp.roundtrip(&mut shell);
        koema_comp.sync(&mut [&mut first, &mut second]);
        assert_eq!(shell.events.keyboard_focus.is_some(), !closes);
        assert_eq!(has_focus(&first), closes);
        assert!(!has_focus(&second));
    }
}

/// Windows on 1920x1080 and where each is on 1024x768, less 48 at the top and at the bottom:
/// their size, their place, and that one.
const NOT_FITTING: [[(i32, i32); 3]; 5] = [
    // its right side, with the buttons, would be off
    [(697, 529), (800, 100), (1024 - 697, 100)],
    // its centre would be off
    [(697, 529), (1100, 500), (1024 - 697, 768 - 48 - 529)],
    // wider, taller, and both: the top left corner is in sight
    [(1280, 500), (320, 100), (0, 100)],
    [(697, 900), (300, 60), (300, 48)],
    [(1280, 900), (320, 60), (0, 48)],
];

#[test]
fn a_window_that_does_not_fit_a_smaller_resolution_is_brought_inside_and_goes_back_with_it() {
    for (index, [size, big, small]) in NOT_FITTING.into_iter().enumerate() {
        let (mut koema_comp, dir) = virtual_monitors(&format!("smaller-{index}"));
        second_monitor(&mut koema_comp, &dir, BIG);
        let shell = open_shell(&mut koema_comp, 1);
        let mut app = koema_comp.open_app(size.0, size.1);
        koema_comp.place(&app, 1280 + big.0, big.1);
        for time in 1..=2 {
            second_monitor(&mut koema_comp, &dir, SMALL);
            koema_comp.sync(&mut [&mut app]);
            assert_eq!(
                koema_comp.geometry(&app),
                rect(1280 + small.0, small.1, size.0, size.1),
                "from {big:?}, time {time}"
            );
            second_monitor(&mut koema_comp, &dir, BIG);
            koema_comp.sync(&mut [&mut app]);
            assert_eq!(
                koema_comp.geometry(&app),
                rect(1280 + big.0, big.1, size.0, size.1),
                "back, time {time}"
            );
        }
        drop(shell);
    }
}

#[test]
fn a_window_moved_while_the_resolution_was_smaller_stays_where_it_was_moved_to() {
    let (mut koema_comp, dir) = virtual_monitors("smaller-moved");
    second_monitor(&mut koema_comp, &dir, BIG);
    let mut app = koema_comp.open_app(697, 529);
    koema_comp.place(&app, 1280 + 1100, 500);
    second_monitor(&mut koema_comp, &dir, SMALL);
    assert_eq!(
        koema_comp.geometry(&app).loc,
        (1280 + 1024 - 697, 768 - 529).into()
    );
    koema_comp.place(&app, 1280 + 40, 30);
    second_monitor(&mut koema_comp, &dir, BIG);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(koema_comp.geometry(&app), rect(1280 + 40, 30, 697, 529));

    // partly off on purpose, it is not taken inside by a bigger one
    second_monitor(&mut koema_comp, &dir, SMALL);
    koema_comp.place(&app, 1280 + 800, 30);
    second_monitor(&mut koema_comp, &dir, BIG);
    second_monitor(&mut koema_comp, &dir, SMALL);
    second_monitor(&mut koema_comp, &dir, BIG);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(koema_comp.geometry(&app), rect(1280 + 800, 30, 697, 529));
}

/// By way of a third size, by a bigger scale, and by a turn: the place is worked out from the one
/// the user gave, and not from the last one.
#[test]
fn a_window_goes_back_to_its_place_by_way_of_other_sizes_of_the_monitor() {
    let (mut koema_comp, dir) = virtual_monitors("smaller-by-way");
    second_monitor(&mut koema_comp, &dir, BIG);
    let mut app = koema_comp.open_app(697, 529);
    let place = rect(1280 + 1200, 540, 697, 529);
    koema_comp.place(&app, place.loc.x, place.loc.y);
    let second = output(&koema_comp, "Virtual-2").unwrap();
    let scaled = |scale: &str| format!("{BIG}scale = {scale}\n");
    for (rest, whole) in [
        (scaled("1.5"), rect(1280, 0, 1280, 720)),
        (SMALL.to_owned(), rect(1280, 0, 1024, 768)),
        (format!("{BIG}rotation = 90\n"), rect(1280, 0, 1080, 1920)),
        (scaled("1.25"), rect(1280, 0, 1536, 864)),
    ] {
        second_monitor(&mut koema_comp, &dir, &rest);
        koema_comp.sync(&mut [&mut app]);
        assert_eq!(geometry(&koema_comp, &second), whole, "{rest}");
        let there = koema_comp.geometry(&app);
        assert!(whole.contains_rect(there), "{there:?} with {rest}");
    }
    second_monitor(&mut koema_comp, &dir, BIG);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(koema_comp.geometry(&app), place);
}

#[test]
fn minimised_windows_and_the_ones_of_an_area_not_shown_are_brought_inside_too() {
    let (mut koema_comp, dir) = virtual_monitors("smaller-kept");
    second_monitor(&mut koema_comp, &dir, BIG);
    let mut hidden = koema_comp.open_app(697, 529);
    koema_comp.place(&hidden, 1280 + 1100, 500);
    koema_comp.chord(&NEW);
    let mut minimised = koema_comp.open_app(501, 333);
    koema_comp.place(&minimised, 1280 + 1400, 700);
    let window = koema_comp.window(&minimised);
    koema_comp.state.minimize_window(&window);

    second_monitor(&mut koema_comp, &dir, SMALL);
    koema_comp.state.unminimize_window(&window);
    koema_comp.sync(&mut [&mut minimised]);
    let there = rect(1280 + 1024 - 501, 768 - 333, 501, 333);
    assert_eq!(koema_comp.geometry(&minimised), there);
    koema_comp.chord(&PREVIOUS);
    koema_comp.sync(&mut [&mut hidden]);
    let there = rect(1280 + 1024 - 697, 768 - 529, 697, 529);
    assert_eq!(koema_comp.geometry(&hidden), there);

    second_monitor(&mut koema_comp, &dir, BIG);
    koema_comp.sync(&mut [&mut hidden]);
    assert_eq!(koema_comp.geometry(&hidden), rect(1280 + 1100, 500, 697, 529));
    koema_comp.chord(&NEXT);
    koema_comp.sync(&mut [&mut minimised]);
    assert_eq!(koema_comp.geometry(&minimised), rect(1280 + 1400, 700, 501, 333));
}

/// Maximised, in tela cheia or in a layout, a window fills what it filled; floating again at the
/// resolution from before, it is where it was.
#[test]
fn a_maximised_or_fullscreen_window_follows_the_resolution_and_floats_again_where_it_was() {
    let maximise: [Keycode; 2] = [KEY_LEFTALT, KEY_UP];
    for fullscreen in [false, true] {
        let (mut koema_comp, dir) = virtual_monitors(&format!("smaller-fills-{fullscreen}"));
        second_monitor(&mut koema_comp, &dir, BIG);
        let mut app = koema_comp.open_app(697, 529);
        let place = rect(1280 + 1100, 500, 697, 529);
        koema_comp.place(&app, place.loc.x, place.loc.y);
        match fullscreen {
            true => app.toplevel.set_fullscreen(None),
            false => koema_comp.chord(&maximise),
        }
        redrawn(&mut koema_comp, &mut app);
        second_monitor(&mut koema_comp, &dir, SMALL);
        redrawn(&mut koema_comp, &mut app);
        assert_eq!(
            koema_comp.geometry(&app),
            rect(1280, 0, 1024, 768),
            "tela cheia: {fullscreen}"
        );
        second_monitor(&mut koema_comp, &dir, BIG);
        redrawn(&mut koema_comp, &mut app);
        assert_eq!(
            koema_comp.geometry(&app),
            rect(1280, 0, 1920, 1080),
            "tela cheia: {fullscreen}"
        );
        match fullscreen {
            true => app.toplevel.unset_fullscreen(),
            false => app.toplevel.unset_maximized(),
        }
        redrawn(&mut koema_comp, &mut app);
        assert_eq!(koema_comp.geometry(&app), place, "tela cheia: {fullscreen}");
    }
}

#[test]
fn a_fullscreen_window_floats_again_inside_its_monitor_back_smaller() {
    let (mut koema_comp, dir) = virtual_monitors("restored-fullscreen");
    second_monitor(&mut koema_comp, &dir, BIG);
    let mut app = koema_comp.open_app(697, 529);
    koema_comp.place(&app, 1280 + 1100, 500);
    app.toplevel.set_fullscreen(None);
    assert_eq!(redrawn(&mut koema_comp, &mut app), rect(1280, 0, 1920, 1080));
    second_monitor(&mut koema_comp, &dir, OFF);
    second_monitor(&mut koema_comp, &dir, SMALL);
    let shell = open_shell(&mut koema_comp, 1);
    assert_eq!(redrawn(&mut koema_comp, &mut app), rect(1280, 0, 1024, 768));
    app.toplevel.unset_fullscreen();
    let there = rect(1280 + 1024 - 697, 768 - 48 - 529, 697, 529);
    assert_eq!(redrawn(&mut koema_comp, &mut app), there);
    drop(shell);
}

/// The only monitor goes and a different one comes: a window the user had moved right under the
/// Ilha is not under the one of the new monitor, and goes back to its place with its own.
#[test]
fn a_window_makes_room_for_the_ilha_of_another_monitor_put_in_place_of_its_own() {
    let (mut koema_comp, _dir) = virtual_monitors("swapped");
    let own = koema_comp.state.connected[..1].to_vec();
    let other = [connected("Virtual-3", "", vec![mode(1024, 768, 60)])];
    scan(&mut koema_comp, &own);
    let mut app = koema_comp.open_app(697, 301);
    let place = rect(303, 48, 697, 301);
    koema_comp.place(&app, place.loc.x, place.loc.y);
    let shell = open_shell(&mut koema_comp, 0);

    scan(&mut koema_comp, &[]);
    scan(&mut koema_comp, &other);
    let another = open_shell(&mut koema_comp, 0);
    koema_comp.sync(&mut [&mut app]);
    let there = koema_comp.geometry(&app);
    assert_eq!(there.loc.y, 48, "right under the Ilha: {there:?}");

    scan(&mut koema_comp, &[]);
    scan(&mut koema_comp, &own);
    let back = open_shell(&mut koema_comp, 0);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(koema_comp.geometry(&app), place);
    drop((shell, another, back));
}

fn three_monitors(name: &str) -> (Headless, PathBuf, Vec<Connected>) {
    let (mut koema_comp, dir) = virtual_monitors(name);
    let mut three = koema_comp.state.connected.clone();
    three.push(connected("Virtual-3", "", vec![mode(1280, 800, 60)]));
    scan(&mut koema_comp, &three);
    (koema_comp, dir, three)
}

/// Its source pulled out, a mirror is a monitor of its own with no place in the file, until the
/// new set is known: it is not laid over one that has a place, whose windows would count as its.
#[test]
fn a_mirror_whose_source_went_is_not_over_another_monitor() {
    let (mut koema_comp, dir, three) = three_monitors("mirror-over");
    arrange(
        &mut koema_comp,
        &dir,
        &[
            ("Virtual-1", "mirror = { connector = \"Virtual-3\" }"),
            ("Virtual-2", "x = 0\ny = 0"),
            ("Virtual-3", "x = 1024\ny = 0"),
        ],
    );
    assert_eq!(output(&koema_comp, "Virtual-1"), None, "it mirrors");
    koema_comp.motion(100.0, 700.0);
    let mut app = koema_comp.open_app(400, 300);
    assert_eq!(monitors_of(&koema_comp, &[&app]), [Some("Virtual-2".into())]);

    let source = output(&koema_comp, "Virtual-3").unwrap();
    koema_comp.state.remove_output(&source);
    let [mirror, other] = ["Virtual-1", "Virtual-2"].map(|name| output(&koema_comp, name).unwrap());
    let (mirror, other) = (geometry(&koema_comp, &mirror), geometry(&koema_comp, &other));
    assert!(!mirror.overlaps(other), "{mirror:?} over {other:?}");
    scan(&mut koema_comp, &three[..2]);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(monitors_of(&koema_comp, &[&app]), [Some("Virtual-2".into())]);
}

#[test]
fn an_area_whose_monitor_never_came_back_follows_the_one_it_is_on() {
    let (mut koema_comp, _dir, three) = three_monitors("never-back");
    koema_comp.motion(1280.0 + 1024.0 + 100.0, 700.0);
    let mut app = koema_comp.open_app(401, 301);
    let own = rect(1280 + 1024 + 203, 157, 401, 301);
    koema_comp.place(&app, own.loc.x, own.loc.y);
    let on = |koema_comp: &Headless, app: &App| monitors_of(koema_comp, &[app])[0].clone();
    assert_eq!(on(&koema_comp, &app).as_deref(), Some("Virtual-3"));

    // it goes for good, and the user goes on with its Área on the first, where it is shown
    scan(&mut koema_comp, &three[..2]);
    koema_comp.motion(100.0, 700.0);
    while on(&koema_comp, &app).is_none() {
        let first = output(&koema_comp, "Virtual-1").unwrap();
        let (count, shown) = workspaces(&koema_comp, &first);
        assert!(shown + 1 < count, "its Área is on the first");
        koema_comp.chord(&NEXT);
    }
    let there = rect(303, 217, 401, 301);
    koema_comp.place(&app, there.loc.x, there.loc.y);
    for time in 1..=2 {
        scan(&mut koema_comp, &three[1..2]);
        scan(&mut koema_comp, &three[..2]);
        koema_comp.sync(&mut [&mut app]);
        assert_eq!(on(&koema_comp, &app).as_deref(), Some("Virtual-1"), "time {time}");
        assert_eq!(koema_comp.geometry(&app), there, "time {time}");
        assert!(has_focus(&app), "time {time}");
    }
}

/// A guest on the first monitor, which goes and comes, still goes home with its own.
#[test]
fn an_area_that_followed_another_monitor_still_goes_back_to_its_own_and_its_place() {
    let (mut koema_comp, _dir, three) = three_monitors("late-back");
    koema_comp.motion(1280.0 + 1024.0 + 100.0, 700.0);
    let mut app = koema_comp.open_app(401, 301);
    let own = rect(1280 + 1024 + 203, 157, 401, 301);
    koema_comp.place(&app, own.loc.x, own.loc.y);
    for middle in [&three[1..2], &[]] {
        scan(&mut koema_comp, &three[..2]);
        scan(&mut koema_comp, middle);
        scan(&mut koema_comp, &three[..2]);
        scan(&mut koema_comp, &three);
        koema_comp.sync(&mut [&mut app]);
        assert_eq!(monitors_of(&koema_comp, &[&app]), [Some("Virtual-3".into())]);
        assert_eq!(koema_comp.geometry(&app), own);
    }
}

/// Bigger than the monitor by so much that its centre is off it, a window still belongs to it:
/// its top left corner is in sight, and it goes back to its place.
fn by_its_corner(name: &str, size: (i32, i32), big: (i32, i32), smaller: &str, small: (i32, i32)) {
    let (mut koema_comp, dir) = virtual_monitors(name);
    second_monitor(&mut koema_comp, &dir, BIG);
    let shell = open_shell(&mut koema_comp, 1);
    let mut app = koema_comp.open_app(size.0, size.1);
    koema_comp.place(&app, 1280 + big.0, big.1);
    for time in 1..=2 {
        second_monitor(&mut koema_comp, &dir, smaller);
        koema_comp.sync(&mut [&mut app]);
        let there = koema_comp.geometry(&app).loc;
        assert_eq!(there, (1280 + small.0, small.1).into(), "{name}, time {time}");
        assert_eq!(monitors_of(&koema_comp, &[&app]), [Some("Virtual-2".into())]);
        second_monitor(&mut koema_comp, &dir, BIG);
        koema_comp.sync(&mut [&mut app]);
        let back = koema_comp.geometry(&app).loc;
        assert_eq!(back, (1280 + big.0, big.1).into(), "{name}, back, time {time}");
    }
    drop(shell);
}

#[test]
fn a_window_whose_centre_is_off_a_smaller_monitor_stays_on_it_by_its_corner() {
    by_its_corner("corner-resolution", (2100, 1000), (100, 60), SMALL, (0, 48));
}

/// As tall as the usable area at scale 1.
#[test]
fn a_window_whose_centre_is_off_its_monitor_at_a_bigger_scale_stays_on_it_by_its_corner() {
    let scaled = format!("{BIG}scale = 2.0\n");
    by_its_corner(
        "corner-scale",
        (800, 1080 - 96),
        (300, 48),
        &scaled,
        (960 - 800, 48),
    );
}

/// The second monitor off and on at 1920x1080, with a window that is too tall for what the bars
/// leave of 1024x768 and not for 768.
fn tall_window_back_with_its_monitor(name: &str) -> (Headless, PathBuf, App) {
    let (mut koema_comp, dir) = virtual_monitors(name);
    second_monitor(&mut koema_comp, &dir, BIG);
    let app = koema_comp.open_app(697, 740);
    koema_comp.place(&app, 1280 + 300, 200);
    second_monitor(&mut koema_comp, &dir, OFF);
    second_monitor(&mut koema_comp, &dir, BIG);
    koema_comp.motion(1400.0, 700.0);
    (koema_comp, dir, app)
}

#[test]
fn a_window_brought_inside_and_then_moved_by_the_ilha_still_goes_back_to_its_place() {
    let (mut koema_comp, dir, mut app) = tall_window_back_with_its_monitor("inside-ilha");
    second_monitor(&mut koema_comp, &dir, SMALL);
    assert_eq!(koema_comp.geometry(&app).loc, (1280 + 300, 28).into());
    let shell = open_shell(&mut koema_comp, 1);
    assert_eq!(koema_comp.geometry(&app).loc, (1280 + 300, 48).into());
    second_monitor(&mut koema_comp, &dir, BIG);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(koema_comp.geometry(&app).loc, (1280 + 300, 200).into());
    drop(shell);
}

#[test]
fn a_window_brought_inside_out_of_sight_makes_room_for_the_ilha_as_it_shows() {
    let (mut koema_comp, dir, mut app) = tall_window_back_with_its_monitor("inside-hidden-ilha");
    koema_comp.chord(&NEW);
    second_monitor(&mut koema_comp, &dir, SMALL);
    let shell = open_shell(&mut koema_comp, 1);
    koema_comp.chord(&PREVIOUS);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(koema_comp.geometry(&app).loc, (1280 + 300, 48).into());
    second_monitor(&mut koema_comp, &dir, BIG);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(koema_comp.geometry(&app).loc, (1280 + 300, 200).into());
    drop(shell);
}

/// A window has one place, the one the user gave it at 1920x1080, whatever happens to it and to
/// its monitor while that is smaller: `meanwhile` does, and ends at 1920x1080.
fn back_at_its_only_place(name: &str, meanwhile: impl Fn(&mut Headless, &Path, &mut App)) {
    let (mut koema_comp, dir) = virtual_monitors(&format!("only-place-{name}"));
    second_monitor(&mut koema_comp, &dir, BIG);
    let mut app = koema_comp.open_app(697, 529);
    let place = rect(1280 + 1100, 500, 697, 529);
    koema_comp.place(&app, place.loc.x, place.loc.y);
    meanwhile(&mut koema_comp, &dir, &mut app);
    let settled = |koema_comp: &mut Headless, app: &mut App| {
        // one never told a size draws its own
        match app.client.events.toplevel_sizes.last() {
            Some((0, 0)) | None => koema_comp.sync(&mut [app]),
            _ => _ = redrawn(koema_comp, app),
        }
        koema_comp.geometry(app)
    };
    assert_eq!(settled(&mut koema_comp, &mut app), place, "{name}");
    // nor does a later change take it to one from before
    for rest in [format!("{BIG}scale = 1.25\n"), BIG.to_owned()] {
        second_monitor(&mut koema_comp, &dir, &rest);
    }
    assert_eq!(settled(&mut koema_comp, &mut app), place, "{name}, later");
}

#[test]
fn a_window_is_back_at_its_place_when_its_monitor_goes_smaller_and_comes_bigger() {
    back_at_its_only_place("goes-small", |koema_comp, dir, _| {
        for rest in [SMALL, OFF, BIG] {
            second_monitor(koema_comp, dir, rest);
        }
    });
}

#[test]
fn a_window_is_back_at_its_place_when_its_monitor_comes_smaller_and_is_then_bigger() {
    back_at_its_only_place("comes-small", |koema_comp, dir, _| {
        for rest in [OFF, SMALL, BIG] {
            second_monitor(koema_comp, dir, rest);
        }
    });
}

#[test]
fn a_window_is_back_at_its_place_after_it_was_maximised_on_the_smaller_monitor() {
    back_at_its_only_place("maximised", |koema_comp, dir, app| {
        second_monitor(koema_comp, dir, SMALL);
        app.toplevel.set_maximized();
        redrawn(koema_comp, app);
        second_monitor(koema_comp, dir, BIG);
        redrawn(koema_comp, app);
        app.toplevel.unset_maximized();
    });
}

#[test]
fn a_window_is_back_at_its_place_after_it_was_in_a_layout_on_the_smaller_monitor() {
    back_at_its_only_place("tiled", |koema_comp, dir, app| {
        second_monitor(koema_comp, dir, SMALL);
        tiling_of_first_area(koema_comp, true);
        redrawn(koema_comp, app);
        second_monitor(koema_comp, dir, BIG);
        redrawn(koema_comp, app);
        tiling_of_first_area(koema_comp, false);
    });
}

#[test]
fn a_window_restored_on_the_smaller_monitor_is_back_at_its_place_on_the_bigger() {
    back_at_its_only_place("restored-small", |koema_comp, dir, app| {
        app.toplevel.set_maximized();
        redrawn(koema_comp, app);
        second_monitor(koema_comp, dir, SMALL);
        redrawn(koema_comp, app);
        app.toplevel.unset_maximized();
        redrawn(koema_comp, app);
        second_monitor(koema_comp, dir, BIG);
    });
}

#[test]
fn a_window_the_ilha_of_the_other_monitor_moved_is_back_where_it_was() {
    let (mut koema_comp, dir) = virtual_monitors("sent-under-ilha");
    second_monitor(&mut koema_comp, &dir, BIG);
    let shells = [0, 1].map(|monitor| open_shell(&mut koema_comp, monitor));
    let mut app = koema_comp.open_app(401, 301);
    let place = rect(1280 + 603, 60, 401, 301);
    koema_comp.place(&app, place.loc.x, place.loc.y);
    for time in 1..=4 {
        koema_comp.chord(&SEND_LEFT);
        assert_eq!(koema_comp.geometry(&app).loc.y, 48, "under the Ilha there");
        koema_comp.chord(&SEND_RIGHT);
        koema_comp.sync(&mut [&mut app]);
        assert_eq!(koema_comp.geometry(&app), place, "time {time}");
    }

    // moved there by the user, it goes from where it is
    koema_comp.chord(&SEND_LEFT);
    koema_comp.place(&app, 335, 100);
    koema_comp.chord(&SEND_RIGHT);
    let back = ((100.0 + 150.5) * 1080.0 / 800.0 - 150.5_f64).round() as i32;
    assert_eq!(koema_comp.geometry(&app).loc.y, back);
    drop(shells);
}

/// The place kept for the way back counts only while the other monitor has the size it was worked
/// out for.
#[test]
fn a_window_sent_to_a_monitor_that_changed_since_comes_back_from_where_it_is() {
    let (mut koema_comp, dir) = virtual_monitors("sent-changed");
    second_monitor(&mut koema_comp, &dir, BIG);
    let shell = open_shell(&mut koema_comp, 1);
    let mut app = koema_comp.open_app(200, 100);
    koema_comp.place(&app, 300, 0);
    koema_comp.chord(&SEND_RIGHT);
    assert_eq!(koema_comp.geometry(&app).loc.y, 48, "under the Ilha there");
    second_monitor(&mut koema_comp, &dir, SMALL);
    assert_eq!(koema_comp.geometry(&app).loc.y, 48);
    koema_comp.chord(&SEND_LEFT);
    koema_comp.sync(&mut [&mut app]);
    let back = ((48.0 + 50.0) * 800.0 / 768.0 - 50.0_f64).round() as i32;
    assert_eq!(koema_comp.geometry(&app).loc.y, back);
    drop(shell);
}

/// Its monitor back as big as it was, a window the user left partly out of it is only brought within
/// reach: a bar that opens after does not pull it whole into sight.
#[test]
fn a_window_partly_out_of_its_monitor_is_not_pulled_whole_by_the_ilha_once_it_is_back() {
    let (mut koema_comp, dir) = virtual_monitors("partly-out-ilha");
    second_monitor(&mut koema_comp, &dir, BIG);
    let mut app = koema_comp.open_app(600, 400);
    koema_comp.place(&app, 1280 - 100, 800);
    second_monitor(&mut koema_comp, &dir, OFF);
    second_monitor(&mut koema_comp, &dir, BIG);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(koema_comp.geometry(&app).loc, (1280, 800).into());
    let shell = open_shell(&mut koema_comp, 1);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(koema_comp.geometry(&app).loc, (1280, 800).into());
    drop(shell);
}

/// The one that holds it while its own is out has a change of its own: that is not the user's
/// place on the other.
#[test]
fn a_window_is_back_at_its_place_after_the_monitor_that_held_it_changed() {
    back_at_its_only_place("held", |koema_comp, dir, _| {
        second_monitor(koema_comp, dir, SMALL);
        second_monitor(koema_comp, dir, OFF);
        let scaled = [("Virtual-1", "scale = 1.25"), ("Virtual-2", OFF)];
        arrange(koema_comp, dir, &scaled);
        second_monitor(koema_comp, dir, OFF);
        second_monitor(koema_comp, dir, BIG);
    });
}

/// Minimised all the way, or shown on the other monitor meanwhile.
#[test]
fn a_minimised_window_the_ilha_of_the_other_monitor_would_cover_is_back_where_it_was() {
    let (mut koema_comp, dir) = virtual_monitors("minimised-under-ilha");
    second_monitor(&mut koema_comp, &dir, BIG);
    let shells = [0, 1].map(|monitor| open_shell(&mut koema_comp, monitor));
    let mut app = koema_comp.open_app(401, 301);
    let place = rect(1280 + 603, 60, 401, 301);
    koema_comp.place(&app, place.loc.x, place.loc.y);
    let element = koema_comp.window(&app);
    let number = window(element.number());
    for shown_there in [false, true, false, true] {
        koema_comp.state.minimize_window(&element);
        command(&mut koema_comp, "window-to-left-monitor", &number);
        if shown_there {
            koema_comp.state.unminimize_window(&element);
            assert_eq!(koema_comp.geometry(&app).loc.y, 48, "under the Ilha there");
            koema_comp.state.minimize_window(&element);
        }
        command(&mut koema_comp, "window-to-right-monitor", &number);
        koema_comp.state.unminimize_window(&element);
        koema_comp.sync(&mut [&mut app]);
        assert_eq!(koema_comp.geometry(&app), place, "shown there: {shown_there}");
    }
    drop(shells);
}

/// With the pointer on a monitor that has no window, a window in sight on another takes the
/// keyboard of the one that went, at once or at the unlock.
#[test]
fn a_window_on_a_third_monitor_has_the_keyboard_when_the_pointers_has_none() {
    for locked in [false, true] {
        let (mut koema_comp, _dir, three) = three_monitors(&format!("focus-third-{locked}"));
        koema_comp.motion(100.0, 700.0);
        let mut first = koema_comp.open_app(400, 300);
        koema_comp.motion(1280.0 + 1024.0 + 100.0, 700.0);
        let mut third = koema_comp.open_app(400, 300);
        let on = monitors_of(&koema_comp, &[&first, &third]);
        assert_eq!(on, [Some("Virtual-1".into()), Some("Virtual-3".into())]);
        koema_comp.motion(1280.0 + 100.0, 700.0);
        let screen = locked.then(|| lock(&mut koema_comp));
        scan(&mut koema_comp, &three[..2]);
        if let Some(mut screen) = screen {
            screen.lock.unlock_and_destroy();
            koema_comp.roundtrip(&mut screen.client);
        }
        koema_comp.sync(&mut [&mut first, &mut third]);
        assert!(has_focus(&first), "locked: {locked}");
    }
}

/// A third monitor plugged in while a Painel has the keyboard does not make the window whose
/// monitor is still out lose it for good.
#[test]
fn a_window_comes_back_with_the_keyboard_after_a_panel_and_another_monitor_opened() {
    for closes_first in [true, false] {
        let (mut koema_comp, _dir) = virtual_monitors(&format!("focus-owed-panel-{closes_first}"));
        let mut three = koema_comp.state.connected.clone();
        // never seen before: no Área goes back to it, which would take the keyboard from the Painel
        three.push(connected("Virtual-3", "", vec![mode(1280, 800, 60)]));
        let mut app = koema_comp.open_app(400, 300);
        scan(&mut koema_comp, &three[..1]);
        let mut shell = koema_comp.connect();
        let panel = open_panel(
            &mut koema_comp,
            &mut shell,
            Layer::Top,
            KeyboardInteractivity::OnDemand,
        );
        scan(&mut koema_comp, &[three[0].clone(), three[2].clone()]);
        if !closes_first {
            scan(&mut koema_comp, &three);
        }
        panel.layer.destroy();
        panel.surface.destroy();
        koema_comp.roundtrip(&mut shell);
        scan(&mut koema_comp, &three);
        koema_comp.sync(&mut [&mut app]);
        assert!(has_focus(&app), "the Painel closes first: {closes_first}");
    }
}

#[test]
fn a_panel_that_opens_and_closes_behind_the_lock_leaves_the_keyboard_to_the_window() {
    for destroyed in [true, false] {
        let (mut koema_comp, _both, mut first, mut second) =
            a_window_on_each(&format!("focus-panel-behind-{destroyed}"));
        let mut shell = koema_comp.connect();
        let mut screen = lock(&mut koema_comp);
        let panel = open_panel(
            &mut koema_comp,
            &mut shell,
            Layer::Top,
            KeyboardInteractivity::OnDemand,
        );
        if destroyed {
            panel.layer.destroy();
            panel.surface.destroy();
        } else {
            panel.surface.attach(None, 0, 0);
            panel.surface.commit();
        }
        koema_comp.roundtrip(&mut shell);
        screen.lock.unlock_and_destroy();
        koema_comp.roundtrip(&mut screen.client);
        koema_comp.sync(&mut [&mut first, &mut second]);
        assert!(has_focus(&first) && !has_focus(&second), "destroyed: {destroyed}");
    }
}

#[test]
fn a_window_clicked_while_the_other_monitor_is_still_out_keeps_the_keyboard() {
    let (mut koema_comp, both, mut first, mut second) = a_window_on_each("focus-clicked");
    scan(&mut koema_comp, &both[1..]);
    scan(&mut koema_comp, &[]);
    scan(&mut koema_comp, &both[1..]);
    let at = koema_comp.geometry(&second).loc;
    koema_comp.click(f64::from(at.x + 200), f64::from(at.y + 150));
    scan(&mut koema_comp, &both);
    koema_comp.sync(&mut [&mut first, &mut second]);
    assert!(has_focus(&second) && !has_focus(&first));
}

/// A resolution, a scale and a rotation, and the size they give the monitor.
#[derive(Clone, Copy, Debug)]
struct Shape {
    entry: &'static str,
    size: (i32, i32),
}

const WIDE: Shape = Shape {
    entry: "width = 2560\nheight = 1440\nscale = 1.0",
    size: (2560, 1440),
};
/// The other shapes it takes.
const NARROWER: [Shape; 3] = [
    Shape {
        entry: "width = 1280\nheight = 720\nscale = 1.0",
        size: (1280, 720),
    },
    Shape {
        entry: "width = 2560\nheight = 1440\nscale = 2.0",
        size: (1280, 720),
    },
    Shape {
        entry: "width = 2560\nheight = 1440\nscale = 1.0\nrotation = 90",
        size: (1440, 2560),
    },
];

/// Where a monitor whose shape changes is, seen from the other one, put against it.
#[derive(Clone, Copy, Debug)]
enum Side {
    Left,
    Above,
    Right,
    Below,
}

/// Two monitors that share an edge, `changes` in a shape of its own and `other` at 2560x1440,
/// in one save of the file, as the Painel de Configurações writes it.
fn against(koema_comp: &mut Headless, dir: &Path, side: Side, changes: &str, other: &str, shape: Shape) {
    let size = shape.size;
    let (at, others) = match side {
        Side::Left => ((0, 0), (size.0, 0)),
        Side::Above => ((0, 0), (0, size.1)),
        Side::Right => ((WIDE.size.0, 0), (0, 0)),
        Side::Below => ((0, WIDE.size.1), (0, 0)),
    };
    let entry = |shape: Shape, (x, y): (i32, i32)| format!("{}\nx = {x}\ny = {y}", shape.entry);
    arrange(
        koema_comp,
        dir,
        &[(changes, &entry(shape, at)), (other, &entry(WIDE, others))],
    );
}

/// `app` where it is on the monitor `name`, relative to it.
fn relative(koema_comp: &Headless, app: &App, name: &str) -> Point<i32, Logical> {
    let monitor = output(koema_comp, name).unwrap();
    koema_comp.geometry(app).loc - geometry(koema_comp, &monitor).loc
}

/// Either monitor may have been plugged in first, and either be the one that changes.
fn on_every_side(name: &str, check: impl Fn(&mut Headless, &Path, Side, &str, &str)) {
    for side in [Side::Left, Side::Above, Side::Right, Side::Below] {
        for (changes, other) in [("Virtual-1", "Virtual-2"), ("Virtual-2", "Virtual-1")] {
            let (mut koema_comp, dir) = virtual_monitors(&format!("against-{name}-{side:?}-{changes}"));
            let modes = || vec![mode(2560, 1440, 60), mode(1280, 720, 60)];
            let both = ["Virtual-1", "Virtual-2"].map(|name| connected(name, "", modes()));
            scan(&mut koema_comp, &[]);
            scan(&mut koema_comp, &both);
            against(&mut koema_comp, &dir, side, changes, other, WIDE);
            check(&mut koema_comp, &dir, side, changes, other);
        }
    }
}

/// Both monitors have a window whole between their bars, near the edge they share.
#[test]
fn a_window_by_the_edge_of_two_monitors_stays_on_its_own_as_one_changes() {
    on_every_side("whole", |koema_comp, dir, side, changes, other| {
        let shells = [0, 1].map(|monitor| open_shell(koema_comp, monitor));
        let mut app = koema_comp.open_app(648, 400);
        let mut another = koema_comp.open_app(600, 300);
        let (place, others): ((i32, i32), (i32, i32)) = match side {
            Side::Left => ((1896, 800), (10, 300)),
            Side::Above => ((900, 980), (300, 60)),
            Side::Right => ((16, 700), (WIDE.size.0 - 610, 300)),
            Side::Below => ((900, 60), (300, WIDE.size.1 - 360)),
        };
        let at = |koema_comp: &Headless, name: &str, place: (i32, i32)| {
            let monitor = output(koema_comp, name).unwrap();
            geometry(koema_comp, &monitor).loc + Point::from(place)
        };
        let to = at(koema_comp, changes, place);
        koema_comp.place(&app, to.x, to.y);
        let to = at(koema_comp, other, others);
        koema_comp.place(&another, to.x, to.y);
        for narrower in NARROWER {
            let case = format!("{side:?}, {changes}, {narrower:?}");
            for shape in [narrower, WIDE] {
                against(koema_comp, dir, side, changes, other, shape);
                koema_comp.sync(&mut [&mut app, &mut another]);
                assert_eq!(
                    monitors_of(koema_comp, &[&app, &another]),
                    [Some(changes.into()), Some(other.into())],
                    "{case}, {shape:?}"
                );
                assert_eq!(
                    relative(koema_comp, &another, other),
                    others.into(),
                    "{case}, {shape:?}"
                );
                let usable = koema_comp
                    .state
                    .usable_area(&output(koema_comp, changes).unwrap());
                assert_eq!(usable.size.h, shape.size.1 - 96, "{case}");
                let window = koema_comp.geometry(&app);
                assert!(usable.contains_rect(window), "{case}: {window:?} in {usable:?}");
            }
            assert_eq!(relative(koema_comp, &app, changes), place.into(), "{case}");
        }
        drop(shells);
    });
}

/// It covers more than twice what its monitor has now, until it draws at the new size.
#[test]
fn a_maximised_window_stays_on_its_monitor_as_that_shrinks_to_half_against_the_other() {
    on_every_side("maximised", |koema_comp, dir, side, changes, other| {
        let mut app = koema_comp.open_app(648, 400);
        let monitor = geometry(koema_comp, &output(koema_comp, changes).unwrap());
        koema_comp.place(&app, monitor.loc.x + 300, monitor.loc.y + 200);
        app.toplevel.set_maximized();
        redrawn(koema_comp, &mut app);
        for shape in NARROWER.into_iter().flat_map(|narrower| [narrower, WIDE]) {
            against(koema_comp, dir, side, changes, other, shape);
            let monitor = geometry(koema_comp, &output(koema_comp, changes).unwrap());
            assert_eq!(
                redrawn(koema_comp, &mut app),
                monitor,
                "{side:?}, {changes}, {shape:?}"
            );
        }
        app.toplevel.unset_maximized();
        redrawn(koema_comp, &mut app);
        assert_eq!(
            relative(koema_comp, &app, changes),
            (300, 200).into(),
            "{side:?}, {changes}"
        );
    });
}

/// Partly over the other monitor, a window belongs to the one that has its centre: to that one it
/// goes back, whole inside it meanwhile if it is the one that changes, and it does not move on the
/// other.
#[test]
fn a_window_over_two_monitors_stays_with_the_one_of_its_centre_as_one_changes() {
    on_every_side("over-both", |koema_comp, dir, side, changes, other| {
        let mut app = koema_comp.open_app(648, 400);
        let (on_changes, on_other) = match side {
            Side::Left => ((WIDE.size.0 - 400, 300), (-200, 300)),
            Side::Above => ((300, WIDE.size.1 - 250), (300, -150)),
            Side::Right => ((-200, 300), (WIDE.size.0 - 400, 300)),
            Side::Below => ((300, -150), (300, WIDE.size.1 - 250)),
        };
        for (its, place) in [(changes, on_changes), (other, on_other)] {
            for narrower in NARROWER {
                let to = geometry(koema_comp, &output(koema_comp, its).unwrap()).loc + Point::from(place);
                koema_comp.place(&app, to.x, to.y);
                let case = format!("{side:?}, of {its}, {changes} changes, {narrower:?}");
                against(koema_comp, dir, side, changes, other, narrower);
                koema_comp.sync(&mut [&mut app]);
                assert_eq!(monitors_of(koema_comp, &[&app]), [Some(its.into())], "{case}");
                if its == changes {
                    let monitor = geometry(koema_comp, &output(koema_comp, its).unwrap());
                    let window = koema_comp.geometry(&app);
                    assert!(monitor.contains_rect(window), "{case}: {window:?} in {monitor:?}");
                } else {
                    assert_eq!(relative(koema_comp, &app, its), place.into(), "{case}");
                }
                against(koema_comp, dir, side, changes, other, WIDE);
                koema_comp.sync(&mut [&mut app]);
                // a monitor that changes keeps the top left corner of its windows in sight
                let back = match its == changes {
                    true => (place.0.max(0), place.1.max(0)),
                    false => place,
                };
                assert_eq!(relative(koema_comp, &app, its), back.into(), "{case}, back");
            }
        }
    });
}

/// As a KVM switch taken back and forth: the window used in between is the one to give it to.
#[test]
fn a_window_used_while_the_other_monitor_was_out_has_the_keyboard_after_both_went_again() {
    for (clicked, locked) in [(false, false), (true, false), (false, true), (true, true)] {
        let case = format!("clicked: {clicked}, locked: {locked}");
        let (mut koema_comp, both, mut first, mut second) =
            a_window_on_each(&format!("focus-again-{clicked}-{locked}"));
        for step in [&both[1..], &[], &both[1..]] {
            scan(&mut koema_comp, step);
        }
        if clicked {
            let at = koema_comp.geometry(&second).loc;
            koema_comp.click(f64::from(at.x + 200), f64::from(at.y + 150));
        } else {
            koema_comp.type_key(TYPED);
        }
        let screen = locked.then(|| lock(&mut koema_comp));
        for step in [&[], &both[1..], &both[..]] {
            scan(&mut koema_comp, step);
        }
        if let Some(mut screen) = screen {
            screen.lock.unlock_and_destroy();
            koema_comp.roundtrip(&mut screen.client);
        }
        koema_comp.sync(&mut [&mut first, &mut second]);
        assert!(has_focus(&second) && !has_focus(&first), "{case}");
    }
}

/// On an Área not shown, it goes to the one the other monitor shows.
#[test]
fn a_hidden_window_sent_under_the_ilha_of_the_other_monitor_makes_room_and_is_back_where_it_was() {
    let (mut koema_comp, dir) = virtual_monitors("hidden-under-ilha");
    second_monitor(&mut koema_comp, &dir, BIG);
    let shells = [0, 1].map(|monitor| open_shell(&mut koema_comp, monitor));
    let mut app = koema_comp.open_app(401, 301);
    let place = rect(1280 + 603, 60, 401, 301);
    koema_comp.place(&app, place.loc.x, place.loc.y);
    let number = window(koema_comp.window(&app).number());
    koema_comp.chord(&NEW);
    assert_eq!(monitors_of(&koema_comp, &[&app]), [None], "hidden");
    command(&mut koema_comp, "window-to-left-monitor", &number);
    assert_eq!(monitors_of(&koema_comp, &[&app]), [Some("Virtual-1".into())]);
    assert_eq!(koema_comp.geometry(&app).loc.y, 48, "under the Ilha there");
    command(&mut koema_comp, "window-to-right-monitor", &number);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(koema_comp.geometry(&app), place);
    drop(shells);
}

/// The window opened, used and closed meanwhile leaves nobody with the keyboard to keep it from
/// the one whose monitor comes back.
#[test]
fn a_window_comes_back_with_the_keyboard_after_another_was_used_and_closed_meanwhile() {
    for clicked in [false, true] {
        let (mut koema_comp, _dir) = virtual_monitors(&format!("focus-used-closed-{clicked}"));
        let both = koema_comp.state.connected.clone();
        let mut app = koema_comp.open_app(400, 300);
        assert_eq!(monitors_of(&koema_comp, &[&app]), [Some("Virtual-2".into())]);
        scan(&mut koema_comp, &both[..1]);
        let meanwhile = koema_comp.open_app(300, 200);
        if clicked {
            let at = koema_comp.geometry(&meanwhile).loc;
            koema_comp.click(f64::from(at.x + 100), f64::from(at.y + 100));
        } else {
            koema_comp.type_key(TYPED);
        }
        close(&mut koema_comp, meanwhile);
        scan(&mut koema_comp, &both);
        koema_comp.sync(&mut [&mut app]);
        assert!(has_focus(&app), "clicked: {clicked}");
    }
}

/// The same with the other window already open as the first one's monitor went.
#[test]
fn a_window_comes_back_with_the_keyboard_after_the_one_given_it_closed() {
    let (mut koema_comp, both, mut first, second) = a_window_on_each("focus-given-closed");
    scan(&mut koema_comp, &both[1..]);
    assert_eq!(
        koema_comp.state.focused_window(),
        Some(koema_comp.window(&second))
    );
    close(&mut koema_comp, second);
    scan(&mut koema_comp, &both);
    koema_comp.sync(&mut [&mut first]);
    assert!(has_focus(&first));
}

/// The one given it closed behind the lock, with another one left on its monitor.
#[test]
fn a_window_comes_back_with_the_keyboard_after_the_one_given_it_closed_behind_the_lock() {
    for all_go in [false, true] {
        let (mut koema_comp, both, mut first, mut left) =
            a_window_on_each(&format!("focus-given-closed-locked-{all_go}"));
        koema_comp.motion(1280.0 + 100.0, 700.0);
        koema_comp.click(1280.0 + 100.0, 700.0);
        let given = koema_comp.open_app(400, 300);
        let on = monitors_of(&koema_comp, &[&left, &given]);
        assert_eq!(on, [Some("Virtual-2".into()), Some("Virtual-2".into())]);
        let at = koema_comp.geometry(&first).loc;
        koema_comp.click(f64::from(at.x + 200), f64::from(at.y + 150));
        if all_go {
            scan(&mut koema_comp, &[]);
        }
        scan(&mut koema_comp, &both[1..]);
        assert_eq!(koema_comp.state.focused_window(), Some(koema_comp.window(&given)));
        let mut screen = lock(&mut koema_comp);
        close(&mut koema_comp, given);
        scan(&mut koema_comp, &both);
        // the pointer is where the other one left is in front
        koema_comp.motion(1280.0 + 100.0, 700.0);
        screen.lock.unlock_and_destroy();
        koema_comp.roundtrip(&mut screen.client);
        koema_comp.sync(&mut [&mut first, &mut left]);
        assert!(has_focus(&first) && !has_focus(&left), "all go: {all_go}");
    }
}

/// The window with the keyboard closes behind the lock and its monitor goes after it: the other one
/// there is the active one of its Área, and has the keyboard once that is shown.
#[test]
fn an_area_that_changes_monitor_after_its_active_window_closed_behind_the_lock_has_its_front_one_active() {
    let (mut koema_comp, both, _first, mut left) = a_window_on_each("active-closed-locked");
    koema_comp.motion(1280.0 + 100.0, 700.0);
    koema_comp.click(1280.0 + 100.0, 700.0);
    let closes = koema_comp.open_app(400, 300);
    let on = monitors_of(&koema_comp, &[&left, &closes]);
    assert_eq!(on, [Some("Virtual-2".into()), Some("Virtual-2".into())]);
    let mut screen = lock(&mut koema_comp);
    close(&mut koema_comp, closes);
    scan(&mut koema_comp, &both[..1]);
    screen.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut screen.client);
    koema_comp.chord(&NEXT);
    koema_comp.sync(&mut [&mut left]);
    assert_eq!(monitors_of(&koema_comp, &[&left]), [Some("Virtual-1".into())]);
    assert!(has_focus(&left));
}

/// Every monitor went with the session locked, which is unlocked as only the other one is back:
/// that one's window has the keyboard until the first one's is back, unless it was used.
#[test]
fn unlocked_between_two_monitors_coming_back_the_window_from_before_the_lock_gets_the_keyboard() {
    // the first one's monitor also came back and went again before the unlock: one like any other
    for (used, back_meanwhile) in [(false, false), (true, false), (false, true)] {
        let case = format!("used: {used}, back meanwhile: {back_meanwhile}");
        let (mut koema_comp, both, mut first, mut second) =
            a_window_on_each(&format!("focus-unlocked-between-{used}-{back_meanwhile}"));
        let mut screen = lock(&mut koema_comp);
        scan(&mut koema_comp, &[]);
        if back_meanwhile {
            scan(&mut koema_comp, &both);
        }
        scan(&mut koema_comp, &both[1..]);
        screen.lock.unlock_and_destroy();
        koema_comp.roundtrip(&mut screen.client);
        assert_eq!(
            koema_comp.state.focused_window(),
            Some(koema_comp.window(&second)),
            "{case}"
        );
        if used {
            koema_comp.type_key(TYPED);
        }
        scan(&mut koema_comp, &both);
        koema_comp.sync(&mut [&mut first, &mut second]);
        let stays = used || back_meanwhile;
        assert_eq!((has_focus(&first), has_focus(&second)), (!stays, stays), "{case}");
    }
}

/// A device that points at a place and not by how much (a virtual machine's mouse, a remote
/// control) covers the rectangle around the monitors, whichever was plugged in first.
#[test]
fn an_absolute_pointer_falls_on_the_monitor_that_is_there_in_the_arrangement() {
    let (mut koema_comp, dir) = virtual_monitors("absolute");
    let both = [
        connected("Virtual-1", "", vec![mode(2560, 1440, 60)]),
        connected("Virtual-2", "", vec![mode(1920, 1080, 60)]),
    ];
    // the first one's size and scale, and the rectangle around both
    for (scale, width, around) in [("1.0", 2560, (4480, 1440)), ("2.0", 1280, (3200, 1080))] {
        let first = format!("x = 0\ny = 0\nscale = {scale}");
        let second = format!("x = {width}\ny = 0\nscale = 1.0");
        arrange(
            &mut koema_comp,
            &dir,
            &[("Virtual-1", &first), ("Virtual-2", &second)],
        );
        // either plugged in first, and either pulled out and back
        for step in [&both[..0], &both[..1], &both[..], &both[1..], &both[..]] {
            scan(&mut koema_comp, step);
            if step.len() < 2 {
                continue;
            }
            for (x, y) in [
                (0, 0),
                (100, 700),
                (width - 1, 500),
                (width, 500),
                (width + 1919, 1079),
            ] {
                // a device whose range is the rectangle: its units are the monitors'
                let at = |w: i32, h: i32| {
                    let across =
                        |at: i32, size: i32, range: i32| f64::from(at) * f64::from(size) / f64::from(range);
                    (across(x, w, around.0), across(y, h, around.1))
                };
                let point = koema_comp.state.absolute_point(at);
                assert_eq!(point, Some((f64::from(x), f64::from(y)).into()), "scale {scale}");
            }
        }
    }
    scan(&mut koema_comp, &[]);
    assert_eq!(koema_comp.state.absolute_point(|_, _| (0.0, 0.0)), None);
}

/// The rectangle such a device covers, however the monitors are laid out: Koema Comp puts its
/// corner at 0, 0 even with negative places in the file.
#[test]
fn an_absolute_pointer_covers_the_rectangle_around_the_monitors_in_any_arrangement() {
    let both = [
        connected("Virtual-1", "", vec![mode(2560, 1440, 60)]),
        connected("Virtual-2", "", vec![mode(1920, 1080, 60)]),
    ];
    let plain = "x = 0\ny = 0\nscale = 1.0";
    let turned = "x = 0\ny = 0\nscale = 1.0\nrotation = 90";
    let mirror = "mirror = { connector = \"Virtual-1\" }";
    for (case, first, second, around) in [
        (
            "turned",
            turned,
            "x = 1440\ny = 0\nscale = 1.0",
            rect(0, 0, 3360, 2560),
        ),
        (
            "a gap",
            plain,
            "x = 3000\ny = 0\nscale = 1.0",
            rect(0, 0, 4920, 1440),
        ),
        (
            "negative",
            plain,
            "x = -1920\ny = -200\nscale = 1.0",
            rect(0, 0, 4480, 1640),
        ),
        (
            "scales",
            "x = 0\ny = 0\nscale = 2.0",
            "x = 1280\ny = 360\nscale = 1.5",
            rect(0, 0, 2560, 1080),
        ),
        ("mirror", plain, mirror, rect(0, 0, 2560, 1440)),
        ("one", plain, "enabled = false", rect(0, 0, 2560, 1440)),
    ] {
        let (mut koema_comp, dir) = virtual_monitors(&format!("absolute-{}", case.replace(' ', "-")));
        scan(&mut koema_comp, &both);
        arrange(
            &mut koema_comp,
            &dir,
            &[("Virtual-1", first), ("Virtual-2", second)],
        );
        let mut told = None;
        let start = koema_comp.state.absolute_point(|w, h| {
            told = Some((w, h));
            (0.0, 0.0)
        });
        assert_eq!(told, Some((around.size.w, around.size.h)), "{case}");
        assert_eq!(start, Some(around.loc.to_f64()), "{case}");
        let end = koema_comp
            .state
            .absolute_point(|w, h| (f64::from(w), f64::from(h)));
        assert_eq!(end, Some((around.loc + around.size).to_f64()), "{case}");
    }
}

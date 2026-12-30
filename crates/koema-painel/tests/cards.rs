//! The cards every page is made of (`layout::Group`): one that is taken off the screen is freed with
//! its lines, and the hairlines follow the lines with nobody holding the `Group`. GTK needs a display:
//! the part that builds the cards is this program started again, against a headless Koema Comp of the
//! test, with an environment of its own.

#[path = "../../koema-shell/tests/die_with_parent/mod.rs"]
mod die_with_parent;
#[path = "../../koema-shell/tests/short_dir/mod.rs"]
mod short_dir;

use std::{
    os::{fd::OwnedFd, unix::net::UnixStream},
    process::{Command, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use die_with_parent::SpawnTied;
use gtk4::{self as gtk, prelude::*};
use koema_comp::{ClientState, State};
use koema_painel::layout;
use smithay::{
    output::{Mode, PhysicalProperties, Subpixel},
    reexports::wayland_server::Display,
    utils::Transform,
};

/// Generous: a cold GTK start on a loaded machine can take seconds.
const TIMEOUT: Duration = Duration::from_secs(60);
/// Set for the program started again: a run of every ignored test by hand opens nothing.
const INSIDE: &str = "KOEMA_CARDS_INSIDE";

/// Runs the ignored test `name` of this program against a headless Koema Comp; it must pass.
fn passes_with_a_display(name: &str) {
    let dir = short_dir::folder(name);
    let mut display = Display::<State>::new().unwrap();
    let mut state = State::new(&display.handle());
    let properties = PhysicalProperties {
        size: (0, 0).into(),
        subpixel: Subpixel::Unknown,
        make: "Koema".into(),
        model: "Headless".into(),
        serial_number: "1".into(),
    };
    let mode = Mode {
        size: (1280, 720).into(),
        refresh: 60_000,
    };
    let output = state.add_output("headless-1".into(), properties, mode, Transform::Normal);
    let (server_end, client_end) = UnixStream::pair().unwrap();
    let mut handle = state.display_handle.clone();
    handle
        .insert_client(server_end, Arc::new(ClientState::default()))
        .unwrap();
    let folder = dir.display();
    let log = dir.join("log");
    let to_log = std::fs::File::create(&log).unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", name, "--nocapture"])
        .env_clear()
        .env("PATH", "/usr/bin")
        .env("LC_ALL", "C.UTF-8")
        .env("HOME", folder.to_string())
        .env("TMPDIR", folder.to_string())
        .env("XDG_RUNTIME_DIR", folder.to_string())
        // no bus: never the user's, nor one that GLib would start
        .env("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={folder}/no-bus"))
        .env("DBUS_SYSTEM_BUS_ADDRESS", format!("unix:path={folder}/no-bus"))
        .env("GSETTINGS_BACKEND", "memory")
        .env("GDK_BACKEND", "wayland")
        .env("GDK_DEBUG", "no-portals")
        .env("GTK_A11Y", "none")
        .env("WAYLAND_SOCKET", "0")
        .env(INSIDE, "1")
        .stdin(Stdio::from(OwnedFd::from(client_end)))
        .stdout(to_log.try_clone().unwrap())
        .stderr(to_log)
        .spawn_tied()
        .unwrap();
    let deadline = Instant::now() + TIMEOUT;
    let ended = loop {
        state.dispatch_clients(&mut display).unwrap();
        state.after_dispatch();
        state.send_frame_callbacks(&output, true, Instant::now());
        display.flush_clients().unwrap();
        if let Some(ended) = child.try_wait().unwrap() {
            break Some(ended);
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        thread::sleep(Duration::from_millis(5)); // pacing only
    };
    let said = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(
        ended.is_some_and(|ended| ended.success()),
        "{name}: {ended:?} within {TIMEOUT:?}\n{said}"
    );
    // a name that matches no test passes too
    assert!(said.contains("1 passed"), "{said}");
}

#[test]
fn a_card_taken_off_the_screen_is_freed_with_its_lines() {
    passes_with_a_display("cards_are_freed");
}

#[test]
fn the_hairlines_follow_the_lines_with_nobody_holding_the_group() {
    passes_with_a_display("hairlines_follow");
}

/// Not a test by itself: what [`a_card_taken_off_the_screen_is_freed_with_its_lines`] starts.
#[test]
#[ignore = "started by its test, with a display"]
fn cards_are_freed() {
    if std::env::var_os(INSIDE).is_none() {
        return;
    }
    gtk::init().unwrap();
    let mut left = Vec::new();
    for _ in 0..10 {
        let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let (section, group) = layout::section("Informações");
        page.append(&section);
        for name in ["Versão", "Tamanho", "Licença"] {
            let line = layout::line(None, name, "");
            group.append(&line.root);
            left.push(line.root.upcast_ref::<gtk::Widget>().downgrade());
        }
        left.push(group.root.upcast_ref::<gtk::Widget>().downgrade());
    }
    let alive = left.iter().filter(|widget| widget.upgrade().is_some()).count();
    assert_eq!(
        alive,
        0,
        "cards and lines alive after ten pages were dropped, of {}",
        left.len()
    );
}

/// For each line shown in `card`, whether it has the hairline over it.
fn hairlines_of(card: &gtk::Box) -> Vec<bool> {
    let mut shown = Vec::new();
    let mut place = card.first_child();
    while let Some(wrapper) = place {
        if wrapper.get_visible() {
            shown.push(wrapper.first_child().unwrap().get_visible());
        }
        place = wrapper.next_sibling();
    }
    shown
}

/// Not a test by itself: what [`the_hairlines_follow_the_lines_with_nobody_holding_the_group`] starts.
#[test]
#[ignore = "started by its test, with a display"]
fn hairlines_follow() {
    if std::env::var_os(INSIDE).is_none() {
        return;
    }
    gtk::init().unwrap();
    let (section, group) = layout::section("Informações");
    let lines = ["Versão", "Tamanho", "Licença"].map(|name| layout::line(None, name, "").root);
    for line in &lines {
        group.append(line);
    }
    let card = group.root.clone();
    let hairlines = || hairlines_of(&card);
    assert_eq!(hairlines(), [false, true, true]);
    group.remove(&lines[0]);
    assert_eq!(hairlines(), [false, true], "the first line taken out");
    let late = layout::line(None, "Site", "").root;
    group.append(&late);
    assert_eq!(hairlines(), [false, true, true], "a line added late");
    drop(group);
    lines[1].set_visible(false);
    assert_eq!(hairlines(), [false, true], "the first line hidden");
    lines[1].set_visible(true);
    assert_eq!(hairlines(), [false, true, true], "and shown again");
    lines[2].set_visible(false);
    assert_eq!(hairlines(), [false, true], "the last but one hidden");
    late.set_visible(false);
    assert_eq!(hairlines(), [false], "the last hidden");
    lines[1].set_visible(false);
    assert_eq!(hairlines(), [false; 0], "all hidden");
    // last to first: each one that comes takes the place without a hairline from the one before it
    for (shown, line) in [&late, &lines[2], &lines[1]].into_iter().enumerate() {
        line.set_visible(true);
        let expected: Vec<bool> = (0..=shown).map(|place| place > 0).collect();
        assert_eq!(hairlines(), expected, "shown again, last to first");
    }
    drop(section);

    // filled while its section is not on screen yet, as the details of a network are
    let (section, group) = layout::section("Detalhes");
    section.set_visible(false);
    let card = group.root.clone();
    for name in ["Endereço", "Roteador"] {
        group.append(&layout::line(None, name, "").root);
    }
    section.set_visible(true);
    assert_eq!(hairlines_of(&card), [false, true], "filled while hidden");
}

/// Not a test by itself: what [`a_line_removed_by_its_own_click_is_freed_and_can_be_put_back`] starts.
#[test]
#[ignore = "started by its test, with a display"]
fn removed_by_its_own_click() {
    if std::env::var_os(INSIDE).is_none() {
        return;
    }
    gtk::init().unwrap();
    let (section, group) = layout::section("O que ele precisa");
    let (line, other) = (gtk::Button::with_label("Trocar"), gtk::Button::with_label("Outra"));
    group.append(&line);
    group.append(&other);
    {
        let (group, line) = (group.clone(), line.downgrade());
        line.upgrade().unwrap().connect_clicked(move |_| {
            let line = line.upgrade().unwrap();
            // a click under way holds the place the line had
            let place = line.parent().unwrap();
            group.remove(&line);
            assert!(line.parent().is_none(), "the line is still in its old place");
            group.append(&line);
            drop(place);
        });
    }
    line.emit_clicked();
    assert!(line.is_ancestor(&group.root), "the line went with its old place");
    assert_eq!(hairlines_of(&group.root), [false, true]);
    // taken out for good, nothing keeps it
    group.remove(&other);
    let gone = other.downgrade();
    drop(other);
    assert!(gone.upgrade().is_none(), "a line taken out is alive");
    drop(section);
}

/// A line taken out of its card while its own click runs can be put back, and one taken out for good is freed.
#[test]
fn a_line_removed_by_its_own_click_is_freed_and_can_be_put_back() {
    passes_with_a_display("removed_by_its_own_click");
}

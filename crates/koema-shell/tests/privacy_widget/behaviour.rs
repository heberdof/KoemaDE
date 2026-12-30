//! What the privacy Widget and its Painel do in the real Shell: the Widget that comes when a
//! program records and goes when it stops, what is not a program using a microphone, the camera
//! that PipeWire's graph says is used, the screen that Koema Comp says is captured and the sign that
//! the Barra de Tarefas then leaves to the Widget, what is said to the screen reader, and what
//! the Painel says when a source cannot be seen.

use super::*;

/// An Ilha with the Widget on the right of one bar.
const RIGHT: &str = "[[bar]]\nname = \"main\"\nright = [\"privacy\"]\n";

/// Without a Widget on the Ilha, the Widget's description is not there to read.
fn gone(seen: &Seen) -> Option<()> {
    widget(seen).is_none().then_some(())
}

/// What a screen reader reads of the Widget, on one line.
fn said(scene: &mut Scene) -> String {
    scene.says().replace('\n', " ")
}

/// The Tema's colours for a microphone and a camera in use.
const AMBER: [u8; 3] = [232, 181, 90];
const GREEN: [u8; 3] = [79, 192, 141];

/// How many pixels of the top of the monitor, where the Ilha is, have the `colour` of something in use, once the Ilha rests.
fn in_use_colour(scene: &mut Scene, colour: [u8; 3]) -> usize {
    scene.a_while(Duration::from_secs(1));
    let output = scene.koema_comp.state.space.outputs().next().unwrap().clone();
    let rgba = camera::Screen::new(&output).frame(&mut scene.koema_comp.state, true);
    let near = |pixel: &[u8]| {
        pixel
            .iter()
            .zip(colour)
            .all(|(have, want)| have.abs_diff(want) < 24)
    };
    let ilha = 48 * output.current_mode().unwrap().size.w as usize; // the wallpaper has an amber of its own
    rgba.chunks(4)
        .take(ilha)
        .filter(|pixel| near(&pixel[..3]))
        .count()
}

/// A program records: the Widget comes with its name, the Painel names it, and when the program
/// stops the Widget goes and the Painel, which stays, says that nobody uses the microphone.
#[test]
fn the_widget_comes_when_a_program_records_and_goes_when_it_stops_and_the_painel_names_it() {
    let Some(mut scene) = Scene::start("privacidade-microfone", RIGHT, true) else {
        return;
    };
    scene.a_while(Duration::from_millis(500));
    assert!(
        widget(&scene.seen).is_none(),
        "nothing is in use, so the Widget is not on the Ilha: {}",
        ilha(&scene.seen).dump()
    );

    let recorder = scene
        .sound
        .record("Gravador de aulas", "mic", &["application.icon_name=gravador"]);
    assert_eq!(said(&mut scene), "Microfone em uso por Gravador de aulas.");
    scene.open();
    scene.until("the program in the Painel", |seen| {
        painel(seen).says("Gravador de aulas").then_some(())
    });
    // the Tema, with the rules of the Widget and of its Painel, is read without an error: there is
    // no strip of configuration errors on the screen
    scene.koema_comp.idle(&mut scene.shell);
    assert!(
        scene.koema_comp.no_error_strip(),
        "an error of configuration is on the screen"
    );
    let painel_now = painel(&scene.seen);
    for title in ["Microfone", "Câmera", "Compartilhamento da tela"] {
        assert!(painel_now.says(title), "{title}: {}", painel_now.dump());
    }
    // the camera is seen, by a graph with a card in it, and nobody is on it; so is the screen
    assert!(
        painel_now.says("Nenhum aplicativo está usando a câmera."),
        "{}",
        painel_now.dump()
    );
    assert!(
        painel_now.says("A tela não está sendo compartilhada."),
        "{}",
        painel_now.dump()
    );
    assert!(painel_now.says(LIMIT), "{}", painel_now.dump());

    scene.sound.stop_player(recorder);
    scene.until("the Widget gone", gone);
    scene.until("the Painel saying nobody", |seen| {
        painel(seen)
            .says("Nenhum aplicativo está usando o microfone.")
            .then_some(())
    });
    assert!(!painel(&scene.seen).says("Gravador de aulas"));
}

/// A recorder of the sound an output plays, and a stream a meter or a visualizer marks as such,
/// are not a program using a microphone: the Widget does not come for them, and when a real
/// program records it names that one and no other.
#[test]
fn what_records_the_sound_of_an_output_or_measures_a_level_makes_no_widget_and_is_not_named() {
    let Some(mut scene) = Scene::start("privacidade-monitores", RIGHT, true) else {
        return;
    };
    let _screen = scene.sound.record("Captura do som", "a.monitor", &[]);
    let _meter = scene.sound.record("Medidor", "mic", &["stream.monitor=true"]);
    scene.a_while(Duration::from_secs(2));
    assert!(
        widget(&scene.seen).is_none(),
        "no program uses the microphone: {}",
        ilha(&scene.seen).dump()
    );

    let _real = scene.sound.record("Gravador", "mic", &[]);
    assert_eq!(said(&mut scene), "Microfone em uso por Gravador.");
    scene.open();
    let painel_now = painel(&scene.seen);
    assert!(painel_now.says("Gravador"), "{}", painel_now.dump());
    assert!(
        !painel_now.says("Captura do som") && !painel_now.says("Medidor"),
        "{}",
        painel_now.dump()
    );
}

/// A program on the camera is a link that carries pictures from a camera to the program's stream:
/// the Widget comes with the camera's drawing and the name, goes when the link only waits, comes
/// back with it, and goes with the link.
#[test]
fn a_program_on_the_camera_makes_the_widget_and_a_link_that_waits_or_ends_unmakes_it() {
    let Some(mut scene) = Scene::start("privacidade-camera", RIGHT, true) else {
        return;
    };
    scene.camera("Videochamada", "paused");
    scene.a_while(Duration::from_secs(1));
    assert!(widget(&scene.seen).is_none(), "{}", ilha(&scene.seen).dump());

    scene.camera("Videochamada", "active");
    assert_eq!(said(&mut scene), "Câmera em uso por Videochamada.");
    assert!(in_use_colour(&mut scene, GREEN) > 0);
    assert!(ilha(&scene.seen).find("label", "?").is_none());
    scene.camera("Videochamada", "paused");
    scene.until("the Widget gone", gone);
    scene.camera("Videochamada", "active");
    scene.until("the Widget back", widget);
    // the link goes, and the camera with it
    scene.graph(&[json!({ "id": 13, "info": null })]);
    scene.until("the Widget gone", gone);
    // a screen cast that is a video stream too, and no camera
    scene.graph(&[
        node(21, "Stream/Output/Video", json!({ "application.name": "Portal" })),
        node(
            22,
            "Stream/Input/Video",
            json!({ "application.name": "Navegador" }),
        ),
        link(23, 21, 22, "active"),
    ]);
    scene.a_while(Duration::from_secs(1));
    assert!(widget(&scene.seen).is_none(), "{}", ilha(&scene.seen).dump());
}

/// Many things at once: the Widget says each, in the order of the Widget, with the Painel naming
/// each program under its title.
#[test]
fn a_microphone_a_camera_and_a_screen_at_once_are_all_said_and_named() {
    let Some(mut scene) = Scene::start("privacidade-tudo", RIGHT, true) else {
        return;
    };
    scene.camera("Zoom", "active");
    let _first = scene.sound.record("Zoom", "mic", &[]);
    // the server lists the recorders in the order it got them: the first is waited for
    scene.until("the first recorder", |seen| {
        let button = widget(seen)?;
        seen.description(&button)
            .contains("Microfone em uso por Zoom.")
            .then_some(())
    });
    let _second = scene.sound.record("Anotador de voz", "mic", &[]);
    captured(&mut scene);
    // each source answers on its own: the sentence is whole only when all three have
    const ALL: &str = "Microfone em uso por Zoom e Anotador de voz. Câmera em uso por Zoom. A tela está sendo compartilhada.";
    scene.until("all three", |seen| {
        let button = widget(seen)?;
        (seen.description(&button).replace('\n', " ") == ALL).then_some(())
    });
    assert_eq!(said(&mut scene), ALL);
    scene.open();
    let painel_now = painel(&scene.seen);
    for text in [
        "Zoom",
        "Anotador de voz",
        "A tela está sendo compartilhada.",
        "Não dá para saber qual aplicativo a recebe.",
    ] {
        assert!(painel_now.says(text), "{text}: {}", painel_now.dump());
    }
}

/// Where a source cannot be read the Painel says it cannot see, which is not the same as nobody
/// using it: no program for the graph, and the one for the graph ending.
#[test]
fn a_source_that_cannot_be_read_is_said_to_be_out_of_sight_and_not_to_be_unused() {
    // no `pw-dump`: the camera cannot be seen, and the microphone, being seen, can
    let Some(mut scene) = Scene::start("privacidade-sem-grafo", RIGHT, false) else {
        return;
    };
    // nothing is in use, and the Ilha does not look as if the camera were off
    scene.until("the Widget", widget);
    scene.until("the question mark", |seen| ilha(seen).find("label", "?").cloned());
    assert_eq!(
        in_use_colour(&mut scene, GREEN),
        0,
        "the camera's colour says that it is in use"
    );
    assert_eq!(
        said(&mut scene),
        "Não dá para ver a câmera agora: o pw-dump, do PipeWire, não pôde ser iniciado."
    );
    scene.open();
    scene.until("the camera out of sight", |seen| {
        painel(seen)
            .says("Não dá para ver a câmera agora: o pw-dump, do PipeWire, não pôde ser iniciado.")
            .then_some(())
    });
    assert!(!painel(&scene.seen).says("Nenhum aplicativo está usando a câmera."));
}

/// The sound server goes, with a program on the microphone: what was known stands for a while, and then
/// the Ilha says that it cannot tell, and does not look as if the microphone were free. It comes back:
/// the Ilha has nothing to say.
#[test]
fn a_microphone_no_sound_server_answers_for_is_on_the_ilha_with_a_question_mark() {
    let Some(mut scene) = Scene::start("privacidade-sem-som", RIGHT, true) else {
        return;
    };
    let recorder = scene.sound.record("Gravador", "mic", &[]);
    scene.until("the Widget", widget);
    assert!(ilha(&scene.seen).find("label", "?").is_none());
    assert!(in_use_colour(&mut scene, AMBER) > 0);
    scene.sound.stop_pulse();
    scene.a_while(Duration::from_secs(3));
    assert_eq!(said(&mut scene), "Microfone em uso por Gravador.");
    scene.until("the question mark", |seen| ilha(seen).find("label", "?").cloned());
    assert_eq!(
        said(&mut scene),
        "Não dá para ver o microfone agora: o servidor de som não responde."
    );
    assert_eq!(
        in_use_colour(&mut scene, AMBER),
        0,
        "the microphone's colour says that it is in use"
    );
    scene.open();
    scene.until("the microphone out of sight", |seen| {
        painel(seen)
            .says("Não dá para ver o microfone agora: o servidor de som não responde.")
            .then_some(())
    });
    scene.sound.stop_player(recorder);
    assert!(scene.sound.start_pulse());
    scene.until("nothing to say", gone);
}

/// The sound server hangs without falling, with a program on the microphone: its connection stands, and
/// the amber goes within the time the manual says all the same. When it goes on, the Ilha is right by
/// itself.
#[test]
fn a_sound_server_that_hangs_puts_the_microphone_out_of_sight_until_it_goes_on() {
    let Some(mut scene) = Scene::start("privacidade-som-trava", RIGHT, true) else {
        return;
    };
    scene.sound.record("Gravador", "mic", &[]);
    assert_eq!(said(&mut scene), "Microfone em uso por Gravador.");
    // longer than the wait: a server in which nothing happens does answer
    scene.a_while(Duration::from_secs(12));
    assert_eq!(said(&mut scene), "Microfone em uso por Gravador.");
    scene.sound.freeze_pulse();
    let since = Instant::now();
    scene.until("the question mark", |seen| ilha(seen).find("label", "?").cloned());
    let took = since.elapsed();
    assert!(took < Duration::from_secs(15), "{took:?}");
    assert_eq!(
        said(&mut scene),
        "Não dá para ver o microfone agora: o servidor de som não responde."
    );
    assert_eq!(in_use_colour(&mut scene, AMBER), 0);
    scene.sound.thaw_pulse();
    scene.until("the microphone seen again", |seen| {
        let button = widget(seen)?;
        (seen.description(&button) == "Microfone em uso por Gravador.").then_some(())
    });
}

/// PipeWire hangs and the sound server, which is another program, answers from memory: a program that has
/// stopped recording is not shown as if it went on.
#[test]
fn a_pipewire_that_hangs_behind_the_sound_server_puts_the_microphone_out_of_sight() {
    let Some(mut scene) = Scene::start("privacidade-memoria", RIGHT, true) else {
        return;
    };
    let recorder = scene.sound.record("Gravador", "mic", &[]);
    assert_eq!(said(&mut scene), "Microfone em uso por Gravador.");
    scene.sound.freeze_pipewire();
    scene.sound.stop_player(recorder);
    let since = Instant::now();
    scene.until("the question mark", |seen| ilha(seen).find("label", "?").cloned());
    assert!(since.elapsed() < Duration::from_secs(15), "{:?}", since.elapsed());
    assert_eq!(
        said(&mut scene),
        "Não dá para ver o microfone agora: o servidor de som não responde."
    );
    scene.sound.thaw_pipewire();
    scene.until("nothing to say", gone);
}

/// The sound server goes and comes back within the wait, with the same program recording: nothing ended
/// and nothing began, so nothing is said again.
#[test]
fn a_sound_server_that_comes_back_soon_with_the_program_recording_is_no_news() {
    let Some(mut scene) = Scene::start("privacidade-som-volta", RIGHT, true) else {
        return;
    };
    let (heard, stop, orca) = fake_orca(scene.bus.address.clone());
    let probe = scene.bus.connect();
    scene
        .koema_comp
        .run_until(&mut scene.shell, "Orca answering", |_, _| {
            owner(&probe, ORCA_SERVICE)
        });
    let heard_now = || heard.lock().unwrap().clone();
    scene.sound.record("Gravador", "mic", &[]);
    scene.until("the first thing said", |_| {
        (!heard_now().is_empty()).then_some(())
    });
    scene.sound.stop_pulse();
    // the Shell sees it go, and is held until the program records again: it would connect before
    scene.a_while(Duration::from_millis(500));
    let pid = scene.shell.pid().expect("the shell runs").to_string();
    let signal = |name: &str| {
        let sent = std::process::Command::new("kill").args([name, &pid]).status();
        assert!(sent.unwrap().success());
    };
    signal("-STOP");
    scene.sound.come_back_recording();
    signal("-CONT");
    // a program that begins now is said once the Shell is connected again, however long that takes, and
    // what it had to say of the first one was said before
    scene.sound.record("Anotador", "mic", &[]);
    scene.until("the other program said", |_| {
        heard_now()
            .iter()
            .any(|said| said.contains("Anotador"))
            .then_some(())
    });
    let all = heard_now();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    orca.join().unwrap();
    let first = all.iter().filter(|said| said.contains("Gravador")).count();
    assert_eq!(first, 1, "{all:?}");
    assert_eq!(said(&mut scene), "Microfone em uso por Gravador e Anotador.");
}

/// The program for the graph ends and none answers again (PipeWire gone, as far as the Shell can tell):
/// after a while what was on the camera is no longer known, and the Painel says so.
#[test]
fn when_the_graph_cannot_be_read_any_more_the_camera_is_out_of_sight() {
    let Some(mut scene) = Scene::start("privacidade-grafo-cai", RIGHT, true) else {
        return;
    };
    let _recorder = scene.sound.record("Gravador", "mic", &[]);
    scene.until("the Widget", widget);
    scene.open();
    scene.until("the camera seen", |seen| {
        painel(seen)
            .says("Nenhum aplicativo está usando a câmera.")
            .then_some(())
    });
    // none answers from now on, and the program of the graph is killed, as a crash would
    executable_file::write_executable(scene.runtime_dir.join("pw-dump/pw-dump"), "#!/bin/sh\nexit 1\n");
    let pid = scene.shell.pid().expect("the shell runs");
    let children = std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children")).unwrap();
    for child in children.split_whitespace() {
        // only the program that stands for pw-dump: it is `tail` after its exec
        let name = std::fs::read_to_string(format!("/proc/{child}/comm")).unwrap_or_default();
        if name.trim() == "tail" {
            let _ = std::process::Command::new("kill").args(["-9", child]).status();
        }
    }
    // what was last known stands for a while: one that comes back soon makes nothing blink
    scene.a_while(Duration::from_secs(3));
    assert!(painel(&scene.seen).says("Nenhum aplicativo está usando a câmera."));
    scene.until("the camera out of sight", |seen| {
        painel(seen)
            .says("Não dá para ver a câmera agora: o PipeWire não responde.")
            .then_some(())
    });
}

/// The program for the graph hangs with a program on the camera, and so does each one after it, as when
/// PipeWire hangs: the green goes within the time the manual says, and the hung one is ended. When one
/// answers again the Ilha is right by itself.
#[test]
fn a_graph_that_hangs_after_it_answered_puts_the_camera_out_of_sight_until_it_answers_again() {
    let Some(mut scene) = Scene::start("privacidade-grafo-trava", RIGHT, true) else {
        return;
    };
    scene.camera("Videochamada", "active");
    assert_eq!(said(&mut scene), "Câmera em uso por Videochamada.");
    let dump = scene.runtime_dir.join("pw-dump");
    executable_file::write_executable(dump.join("pw-dump"), "#!/bin/sh\nexec sleep 300\n");
    let hung = children(scene.shell.pid().expect("the shell runs"), "tail");
    let [hung] = hung.as_slice() else {
        panic!("one program for the graph: {hung:?}")
    };
    let sent = std::process::Command::new("kill").args(["-STOP", hung]).status();
    assert!(sent.unwrap().success());
    let since = Instant::now();
    scene.until("the question mark", |seen| ilha(seen).find("label", "?").cloned());
    let took = since.elapsed();
    // 10 seconds, and some for a busy machine
    assert!(took < Duration::from_secs(15), "{took:?}");
    assert_eq!(
        said(&mut scene),
        "Não dá para ver a câmera agora: o PipeWire não responde."
    );
    assert_eq!(in_use_colour(&mut scene, GREEN), 0);
    let gone = !Path::new(&format!("/proc/{hung}")).exists();
    assert!(gone, "the hung one lives on");
    stand_in(&dump);
    scene.until("the camera seen again", |seen| {
        let button = widget(seen)?;
        (seen.description(&button) == "Câmera em uso por Videochamada.").then_some(())
    });
}

/// The real `pw-dump` and `pw-cli`, on the private PipeWire: a graph in which nothing happens for longer
/// than the wait is no silence, since the one writes of the other; and a PipeWire that hangs is.
#[test]
fn a_quiet_graph_is_not_a_hung_one_with_the_real_programs() {
    if ["pw-dump", "pw-cli"]
        .iter()
        .any(|program| !Path::new("/usr/bin").join(program).exists())
    {
        eprintln!("skipped: no pw-dump or no pw-cli");
        return;
    }
    let Some(mut scene) = Scene::start("privacidade-real", RIGHT, false) else {
        return;
    };
    scene.until("the question mark", |seen| ilha(seen).find("label", "?").cloned());
    for program in ["pw-cli", "pw-dump"] {
        let script = scene.sound.script(program);
        executable_file::write_executable(scene.runtime_dir.join("pw-dump").join(program), script);
    }
    scene.until("the camera seen", gone);
    // longer than a free camera is left alone and then waited for
    scene.a_while(Duration::from_secs(37));
    assert!(widget(&scene.seen).is_none(), "{}", ilha(&scene.seen).dump());
    scene.sound.freeze_pipewire();
    let since = Instant::now();
    scene.until("the question mark again", |seen| {
        ilha(seen).find("label", "?").cloned()
    });
    let took = since.elapsed();
    assert!(took < Duration::from_secs(45), "{took:?}");
    assert_eq!(
        said(&mut scene),
        "Não dá para ver a câmera agora: o PipeWire não responde."
    );
    scene.sound.thaw_pipewire();
    scene.until("the camera seen again", gone);
}

/// Locked, nobody looks at the bar: the graph is not knocked on, and it is as soon as the session is
/// unlocked.
#[test]
fn a_locked_session_does_not_knock_on_the_graph() {
    let Some(mut scene) = Scene::start("privacidade-trancada", RIGHT, true) else {
        return;
    };
    scene.camera("Videochamada", "active");
    let feed = scene.runtime_dir.join("pw-dump/feed");
    // what a knock leaves: an array with nothing in it (one is there from the start)
    let knocks = || std::fs::read_to_string(&feed).unwrap().matches("[\n]\n").count();
    let before = knocks();
    scene.until("a knock", |_| (knocks() > before).then_some(()));
    let mut window = TestWindow::open(
        &mut scene.koema_comp,
        &mut scene.shell,
        "org.koemaos.Tela",
        "Tela",
    );
    let lock = window.lock_session(&mut scene.koema_comp, &mut scene.shell);
    // the lock is confirmed, and may be ended, once the monitor shows nothing of the session
    let output = scene.koema_comp.state.space.outputs().next().unwrap().clone();
    let mut screen = camera::Screen::new(&output);
    for _ in 0..10 {
        screen.frame(&mut scene.koema_comp.state, true);
        scene.a_while(Duration::from_millis(100));
    }
    let before = knocks();
    scene.a_while(Duration::from_secs(12));
    assert_eq!(knocks(), before, "locked");
    window.unlock_session(lock, &mut scene.koema_comp, &mut scene.shell);
    let since = Instant::now();
    scene.until("a knock once unlocked", |_| (knocks() > before).then_some(()));
    assert!(since.elapsed() < Duration::from_secs(4), "{:?}", since.elapsed());
}

/// The same for the second connection to the sound server, made to see that PipeWire answers.
#[test]
fn a_locked_session_makes_no_second_connection_to_the_sound_server() {
    let Some(mut scene) = Scene::start("privacidade-som-trancada", RIGHT, true) else {
        return;
    };
    scene.sound.record("Gravador", "mic", &[]);
    let mut window = TestWindow::open(
        &mut scene.koema_comp,
        &mut scene.shell,
        "org.koemaos.Tela",
        "Tela",
    );
    let second = |scene: &mut Scene| {
        let since = Instant::now();
        while since.elapsed() < Duration::from_secs(12) {
            scene.a_while(Duration::from_millis(50));
            let clients = scene.sound.pactl(&["list", "clients"]);
            if clients.matches("application.name = \"Koema Shell\"").count() == 2 {
                return true;
            }
        }
        false
    };
    assert!(second(&mut scene), "with the Widget in sight");
    let lock = window.lock_session(&mut scene.koema_comp, &mut scene.shell);
    let output = scene.koema_comp.state.space.outputs().next().unwrap().clone();
    let mut screen = camera::Screen::new(&output);
    for _ in 0..20 {
        screen.frame(&mut scene.koema_comp.state, true);
        scene.a_while(Duration::from_millis(100));
    }
    assert!(!second(&mut scene), "locked");
    window.unlock_session(lock, &mut scene.koema_comp, &mut scene.shell);
    assert!(second(&mut scene), "unlocked");

    // PipeWire hangs and goes on behind the lock: the question mark goes as the session is unlocked
    // the wait for the next round of questions, 5 s apart, would show in one of the three
    for frames in [80, 97, 114] {
        // a new one each time: the server may let go of who recorded while PipeWire hung
        scene.sound.record("Chamada", "mic", &[]);
        scene.a_while(Duration::from_secs(1));
        scene.sound.freeze_pipewire();
        scene.until("the question mark", |seen| ilha(seen).find("label", "?").cloned());
        let lock = window.lock_session(&mut scene.koema_comp, &mut scene.shell);
        let mut screen = camera::Screen::new(&output);
        for _ in 0..frames {
            screen.frame(&mut scene.koema_comp.state, true);
            scene.a_while(Duration::from_millis(100));
        }
        scene.sound.thaw_pipewire();
        window.unlock_session(lock, &mut scene.koema_comp, &mut scene.shell);
        let since = Instant::now();
        scene.until("the microphone seen again", |seen| {
            ilha(seen).find("label", "?").is_none().then_some(())
        });
        assert!(
            since.elapsed() < Duration::from_secs(2),
            "{frames}: {:?}",
            since.elapsed()
        );
    }
}

/// The Shell is killed, with no chance to end anything, and a `pw-dump` that writes nothing more, which
/// would not see that nobody reads it, goes with it.
#[test]
fn a_quiet_pw_dump_does_not_outlive_a_shell_that_is_killed() {
    let Some(mut scene) = Scene::start("privacidade-orfao", RIGHT, false) else {
        return;
    };
    let dump = scene.runtime_dir.join("pw-dump");
    executable_file::write_executable(
        dump.join("pw-dump"),
        "#!/bin/sh\necho $$ > \"$(dirname \"$0\")/pid\"\nprintf '[\\n]\\n'\nexec sleep 300\n",
    );
    let pid = scene.until("the program for the graph", |_| {
        let pid = std::fs::read_to_string(dump.join("pid")).ok()?;
        (!pid.trim().is_empty()).then(|| pid.trim().to_owned())
    });
    let shell = scene.shell.pid().expect("the shell runs").to_string();
    let kill = |pid: &str| std::process::Command::new("kill").args(["-9", pid]).status();
    assert!(kill(&shell).unwrap().success());
    let deadline = Instant::now() + Duration::from_secs(5);
    let alive = || Path::new(&format!("/proc/{pid}")).exists();
    while alive() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }
    let left = alive();
    if left {
        let _ = kill(&pid);
    }
    assert!(!left, "it outlived the Shell");
}

/// The Barra de Tarefas leaves the sign of a captured screen to the Widget on the same monitor,
/// and takes it back when the Widget is not there: the Ilha without the Widget, the Widget on
/// another monitor, and an Ilha that is read again without it while the screen is captured.
#[test]
fn the_barra_leaves_the_sign_of_a_captured_screen_to_the_widget_on_its_monitor_and_only_there() {
    let two = "[[bar]]\nname = \"main\"\nmonitors = [{ connector = \"DP-1\" }]\nright = [\"privacy\"]\n";
    let Some(mut scene) = Scene::start_on("privacidade-sinal", two, false, &[("DP-1", 1), ("DP-2", 0)])
    else {
        return;
    };
    let has_widget = |seen: &Seen| {
        island_window(&seen.screen(), "main", "DP-1")
            .find("button", "Privacidade")
            .is_some()
    };
    scene.until("both bars", |seen| {
        ["DP-1", "DP-2"]
            .iter()
            .all(|monitor| {
                (seen.screen())
                    .window(&format!("Barra de Tarefas do monitor {monitor}"))
                    .find("button", "Ajustes rápidos")
                    .is_some()
            })
            .then_some(())
    });
    assert!(!sign(&scene.seen, "DP-1") && !sign(&scene.seen, "DP-2"));

    captured(&mut scene);
    // the Widget says it on the monitor that has it, and its bar has no sign; the other keeps it
    scene.until("the Widget and the other monitor's sign", |seen| {
        (has_widget(seen) && sign(seen, "DP-2")).then_some(())
    });
    scene.a_while(Duration::from_millis(500));
    assert!(!sign(&scene.seen, "DP-1"), "said once on this monitor");
    assert!(
        sign(&scene.seen, "DP-2"),
        "the monitor without the Widget keeps the sign"
    );

    // the Ilha is read again without the Widget, with the screen still captured: the sign is back
    island(&scene.runtime_dir, "bar = []\n");
    scene.until("the sign back, and no Widget", |seen| {
        (sign(seen, "DP-1") && !has_widget(seen)).then_some(())
    });
    // and the Widget returns with the Ilha, and takes it again
    island(&scene.runtime_dir, two);
    scene.until("the Widget again and the sign gone", |seen| {
        (has_widget(seen) && !sign(seen, "DP-1")).then_some(())
    });
}

/// With no Ilha at all, or an Ilha without the Widget, the Barra shows the sign as before.
#[test]
fn with_no_widget_on_the_ilha_the_barra_shows_the_sign_as_before() {
    let Some(mut scene) = Scene::start(
        "privacidade-sem-widget",
        "[[bar]]\nname = \"main\"\nright = [\"clock\"]\n",
        false,
    ) else {
        return;
    };
    captured(&mut scene);
    scene.until("the sign", |seen| sign(seen, "headless-1").then_some(()));
    released(&mut scene);
    scene.until("the sign gone", |seen| (!sign(seen, "headless-1")).then_some(()));
}

/// The programs named `name` that `pid` started.
fn children(pid: u32, name: &str) -> Vec<String> {
    let children = std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children")).unwrap_or_default();
    (children.split_whitespace())
        .filter(|child| {
            let comm = std::fs::read_to_string(format!("/proc/{child}/comm")).unwrap_or_default();
            comm.trim() == name
        })
        .map(str::to_owned)
        .collect()
}

/// How many programs the Shell has started that stand for `pw-dump` (they are `tail` after their
/// exec): the graph is being read while there is one.
fn dumps(pid: u32) -> usize {
    children(pid, "tail").len()
}

/// The graph is read only while a Widget is on an Ilha: with none the program for it is not
/// started, it ends when the Widget is taken off (the Ilha read again without it), and it is
/// started again with the Widget.
#[test]
fn the_graph_is_read_only_while_a_widget_is_on_an_ilha() {
    let Some(mut scene) = Scene::start("privacidade-grafo-vida", RIGHT, true) else {
        return;
    };
    let pid = scene.shell.pid().expect("the shell runs");
    scene.until("the graph read", |_| (dumps(pid) == 1).then_some(()));
    island(&scene.runtime_dir, "bar = []\n");
    scene.until("the graph let go of", |_| (dumps(pid) == 0).then_some(()));
    island(&scene.runtime_dir, RIGHT);
    scene.until("the graph read again", |_| (dumps(pid) == 1).then_some(()));
}

/// With no Widget on an Ilha nothing is said to the screen reader (a person who left it out asked
/// for no such word), and with it, what begins is.
#[test]
fn without_the_widget_on_an_ilha_nothing_is_said_to_orca() {
    let Some(mut scene) = Scene::start(
        "privacidade-calado",
        "[[bar]]\nname = \"main\"\nright = [\"clock\"]\n",
        true,
    ) else {
        return;
    };
    let (heard, stop, orca) = fake_orca(scene.bus.address.clone());
    let probe = scene.bus.connect();
    scene
        .koema_comp
        .run_until(&mut scene.shell, "Orca answering", |_, _| {
            owner(&probe, ORCA_SERVICE)
        });
    let _first = scene.sound.record("Gravador", "mic", &[]);
    scene.camera("Videochamada", "active");
    captured(&mut scene);
    scene.a_while(Duration::from_secs(2));
    let silent = heard.lock().unwrap().clone();
    // the Widget comes on the Ilha, and a program that begins after it is said
    island(&scene.runtime_dir, RIGHT);
    scene.until("the Widget", widget);
    let _second = scene.sound.record("Anotador", "mic", &[]);
    scene.until("the new program said", |_| {
        (heard.lock().unwrap().iter().any(|said| said.contains("Anotador"))).then_some(())
    });
    let all = heard.lock().unwrap().clone();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    orca.join().unwrap();
    assert_eq!(silent, Vec::<String>::new(), "nothing before the Widget");
    assert!(!all.iter().any(|said| said.contains("Gravador")), "{all:?}");
}

/// The screen alone is a Widget, and gone with it.
#[test]
fn a_captured_screen_alone_makes_the_widget_and_the_painel_says_it_does_not_know_which_program() {
    let Some(mut scene) = Scene::start("privacidade-tela", RIGHT, true) else {
        return;
    };
    captured(&mut scene);
    assert_eq!(said(&mut scene), "A tela está sendo compartilhada.");
    scene.open();
    scene.until("the Painel's words", |seen| {
        painel(seen)
            .says("Não dá para saber qual aplicativo a recebe.")
            .then_some(())
    });
    released(&mut scene);
    scene.until("the Widget gone", gone);
}

/// What begins is said to the screen reader, once, and what ends or goes on is not; and not while
/// the session is locked.
#[test]
fn what_begins_is_said_to_orca_once_and_not_what_ends_and_not_while_locked() {
    let Some(mut scene) = Scene::start("privacidade-orca", RIGHT, true) else {
        return;
    };
    let (heard, stop, orca) = fake_orca(scene.bus.address.clone());
    let probe = scene.bus.connect();
    scene
        .koema_comp
        .run_until(&mut scene.shell, "Orca answering", |_, _| {
            owner(&probe, ORCA_SERVICE)
        });
    let heard_now = || heard.lock().unwrap().clone();

    let first = scene.sound.record("Gravador", "mic", &[]);
    scene.until("the first thing said", |_| {
        (!heard_now().is_empty()).then_some(())
    });
    assert_eq!(heard_now(), ["Microfone em uso por Gravador."]);
    // the same program on, and a second stream of it: nothing new
    let _again = scene.sound.record("Gravador", "mic", &[]);
    let since = Instant::now();
    while scene.sound.pactl(&["list", "short", "source-outputs"]).lines().count() < 2 {
        assert!(since.elapsed() < Duration::from_secs(10), "the second stream is not listed");
        scene.a_while(Duration::from_millis(50));
    }
    scene.a_while(Duration::from_secs(1));
    assert_eq!(heard_now().len(), 1, "{:?}", heard_now());
    // a camera begins: only it is said
    scene.camera("Videochamada", "active");
    scene.until("the camera said", |_| (heard_now().len() == 2).then_some(()));
    assert_eq!(heard_now()[1], "Câmera em uso por Videochamada.");
    // what ends says nothing
    scene.sound.stop_player(first);
    scene.camera("Videochamada", "paused");
    scene.a_while(Duration::from_secs(1));
    assert_eq!(heard_now().len(), 2, "{:?}", heard_now());

    // locked, nothing of it is said, as for an Aviso
    let mut window = TestWindow::open(
        &mut scene.koema_comp,
        &mut scene.shell,
        "org.koemaos.Tela",
        "Tela",
    );
    window.lock_session(&mut scene.koema_comp, &mut scene.shell);
    scene.koema_comp.idle(&mut scene.shell);
    captured(&mut scene);
    scene.a_while(Duration::from_secs(1));
    let all = heard_now();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    orca.join().unwrap();
    assert_eq!(all.len(), 2, "{all:?}");
}

/// The Widget is a button with a name, reached and opened with the keyboard.
#[test]
fn the_widget_is_a_named_button_that_opens_its_painel_from_the_keyboard() {
    let Some(mut scene) = Scene::start("privacidade-teclado", RIGHT, true) else {
        return;
    };
    let _recorder = scene.sound.record("Gravador", "mic", &[]);
    let button = scene.until("the Widget", widget);
    assert_eq!(
        (button.role.as_str(), button.name.as_str()),
        ("button", "Privacidade")
    );
    // the Ilha does not take the keyboard by itself: the click opens it, as for the other Widgets;
    // Enter on the button does the same, and Esc closes it
    scene.seen.click(&button);
    scene
        .koema_comp
        .run_until(&mut scene.shell, "the Painel", |k, s| {
            k.panel_with_the_keyboard(s)
        });
    scene.until("the Painel's words", |seen| {
        painel(seen).says("Gravador").then_some(())
    });
    scene.koema_comp.type_key(1);
    scene
        .koema_comp
        .run_until(&mut scene.shell, "the Painel closed", |k, s| {
            k.panel_with_the_keyboard(s).is_none().then_some(())
        });
}

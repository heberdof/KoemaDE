//! The volume's real source against a private sound server that each test starts and stops
//! (`private_sound`), and against no server and a server that never answers. The source is
//! always given the private address: nothing here reads `PULSE_SERVER` or libpulse's own
//! lookup, so the sound of whoever runs the tests is never touched. Without PipeWire's programs
//! the tests that need a server are skipped, saying so.

mod short_dir;

mod private_sound;

use std::{
    cell::{Cell, RefCell},
    io::{Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    rc::Rc,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use koema_shell::{
    privacy::microphone,
    volume::{Mixer, Output, pulse::Source},
};
use libpulse_binding::{
    context::{Context, FlagSet as ContextFlags, State as ContextState},
    sample::{Format, Spec},
    stream::{FlagSet as StreamFlags, Stream as PaStream},
};
use libpulse_glib_binding::Mainloop;
use private_sound::Sound;

/// Runs `test` with its own GLib main context, so tests on parallel threads never share one.
fn in_own_context(test: impl FnOnce(&glib::MainContext)) {
    let context = glib::MainContext::new();
    context.with_thread_default(|| test(&context)).unwrap();
}

/// Runs the main context until `done` holds; fails after a few seconds.
fn until(context: &glib::MainContext, what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        while context.iteration(false) {}
        if done() {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Runs the main context for `time`, and how many times a 10 ms timer fired meanwhile.
fn ticks_during(context: &glib::MainContext, time: Duration) -> u32 {
    let ticks = Rc::new(Cell::new(0));
    let counted = ticks.clone();
    let timer = context.spawn_local(async move {
        loop {
            glib::timeout_future(Duration::from_millis(10)).await;
            counted.set(counted.get() + 1);
        }
    });
    let end = Instant::now() + time;
    while Instant::now() < end {
        context.iteration(false);
        std::thread::sleep(Duration::from_millis(1));
    }
    timer.abort();
    ticks.get()
}

fn at(percent: u32, muted: bool) -> Option<Output> {
    Some(Output { percent, muted })
}

/// The percent of each channel `pactl get-sink-volume` prints.
fn percents(sound: &Sound, sink: &str) -> Vec<u32> {
    let printed = sound.pactl(&["get-sink-volume", sink]);
    let line = printed.lines().next().unwrap();
    (line.split('/'))
        .filter_map(|part| part.trim().strip_suffix('%')?.parse().ok())
        .collect()
}

fn muted(sound: &Sound, sink: &str) -> bool {
    sound.pactl(&["get-sink-mute", sink]).contains("yes")
}

#[test]
fn another_programs_changes_show_and_the_source_sets_the_volume_and_the_mute() {
    let Some(sound) = Sound::start("set", &["a", "b"]) else {
        return;
    };
    in_own_context(|context| {
        let source = Source::start(Some(&sound.address), |_| {});
        sound.pactl(&["set-sink-volume", "a", "40%"]);
        until(context, "40%", || source.output() == at(40, false));

        // pushed by the server: the source never asks again by itself
        sound.pactl(&["set-sink-mute", "a", "1"]);
        until(context, "muted", || source.output() == at(40, true));
        sound.pactl(&["set-sink-volume", "a", "30%", "60%"]);
        until(context, "the louder channel", || source.output() == at(60, true));
        sound.pactl(&["set-sink-volume", "a", "150%"]);
        until(context, "above 100%", || source.output() == at(150, true));

        source.set_percent(45);
        assert_eq!(source.output(), at(45, true), "at once, for the next step");
        until(context, "45% on the server", || percents(&sound, "a") == [45, 45]);
        source.set_mute(false);
        until(context, "unmuted on the server", || !muted(&sound, "a"));
        source.set_mute(true);
        until(context, "muted on the server", || muted(&sound, "a"));
        assert_eq!(percents(&sound, "b"), [100, 100], "only the default output");

        // the balance kept
        sound.pactl(&["set-sink-volume", "a", "30%", "60%"]);
        until(context, "60%", || source.output() == at(60, true));
        source.set_percent(80);
        until(context, "the balance kept", || percents(&sound, "a") == [40, 80]);
        until(context, "80% read back", || source.output() == at(80, true));
    });
}

#[test]
fn when_the_default_output_changes_the_new_one_shows() {
    let Some(sound) = Sound::start("default", &["a", "b"]) else {
        return;
    };
    in_own_context(|context| {
        let source = Source::start(Some(&sound.address), |_| {});
        sound.pactl(&["set-sink-volume", "a", "40%"]);
        sound.pactl(&["set-sink-volume", "b", "70%"]);
        until(context, "a", || source.output() == at(40, false));
        sound.set_default("b");
        until(context, "b", || source.output() == at(70, false));
        source.set_percent(75);
        until(context, "b set", || percents(&sound, "b") == [75, 75]);
        assert_eq!(percents(&sound, "a"), [40, 40]);
    });
}

#[test]
fn after_the_server_restarts_the_volume_shows_again() {
    let Some(mut sound) = Sound::start("restart", &["a"]) else {
        return;
    };
    in_own_context(|context| {
        let changes = Rc::new(Cell::new(0));
        let counted = changes.clone();
        let source = Source::start(Some(&sound.address), move |_| counted.set(counted.get() + 1));
        sound.pactl(&["set-sink-volume", "a", "40%"]);
        until(context, "40%", || source.output() == at(40, false));
        assert!(changes.get() > 0, "told of the change");
        sound.stop_pulse();
        until(context, "no output", || source.output().is_none());
        assert!(sound.start_pulse());
        until(context, "40% again", || source.output() == at(40, false));
        sound.pactl(&["set-sink-volume", "a", "50%"]);
        until(context, "followed again", || source.output() == at(50, false));
    });
}

#[test]
fn without_a_real_output_there_is_none_until_one_comes() {
    let Some(sound) = Sound::start("none", &[]) else {
        return;
    };
    in_own_context(|context| {
        let source = Source::start(Some(&sound.address), |_| {});
        ticks_during(context, Duration::from_secs(1));
        assert_eq!(source.output(), None);
        source.set_percent(50);
        source.set_mute(true);
        assert_eq!(source.output(), None, "nothing to change");
        // a sink comes, and the session manager makes it the default
        sound.pactl(&["load-module", "module-null-sink", "sink_name=late"]);
        sound.set_default("late");
        until(context, "the new output", || source.output().is_some());
    });
}

#[test]
fn an_output_that_goes_leaves_none_until_it_comes_back() {
    let Some(sound) = Sound::start("gone", &[]) else {
        return;
    };
    in_own_context(|context| {
        let source = watched(&sound);
        let load = || sound.pactl(&["load-module", "module-null-sink", "sink_name=late"]);
        let marked = |source: &Source| {
            let outputs = source.mixer().outputs;
            outputs.len() == 1 && outputs[0].default
        };
        let module = load();
        sound.set_default("late");
        until(context, "the output", || {
            source.output() == at(100, false) && marked(&source)
        });
        sound.pactl(&["unload-module", module.trim()]);
        until(context, "no output", || {
            source.output().is_none() && source.mixer().outputs.is_empty()
        });
        // it comes back: the default one again, for the Ilha and on the list
        load();
        until(context, "the output again", || {
            source.output() == at(100, false) && marked(&source)
        });
    });
}

#[test]
fn with_no_server_there_is_no_output_and_the_loop_runs_on() {
    in_own_context(|context| {
        let nowhere = short_dir::base().join(format!("koema-no-sound-{}", std::process::id()));
        let source = Source::start(Some(&format!("unix:{}", nowhere.display())), |_| {});
        // through the first failure and the retries after it
        let ticks = ticks_during(context, Duration::from_millis(2500));
        assert!(ticks > 150, "{ticks} ticks of 10 ms in 2.5 s");
        assert_eq!(source.output(), None);
    });
}

#[test]
fn a_server_that_never_answers_holds_up_nothing() {
    in_own_context(|context| {
        let path = short_dir::base().join(format!("koema-mute-sound-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        // connections queue on it, and nothing ever reads them
        let _listener = UnixListener::bind(&path).unwrap();
        let source = Source::start(Some(&format!("unix:{}", path.display())), |_| {});
        let ticks = ticks_during(context, Duration::from_millis(1500));
        assert!(ticks > 90, "{ticks} ticks of 10 ms in 1.5 s");
        source.set_percent(50);
        assert_eq!(source.output(), None);
        drop(source);
        let _ = std::fs::remove_file(&path);
    });
}

/// A source that tells the test each time what the page lists changes.
fn watched(sound: &Sound) -> Source {
    let source = Source::start(Some(&sound.address), |_| {});
    source.watch(|_| {});
    source
}

fn names(devices: &[koema_shell::volume::Device]) -> Vec<&str> {
    devices.iter().map(|device| device.name.as_str()).collect()
}

/// The percent of each channel and the mute of the stream `index`, as `pactl` lists it.
fn stream(sound: &Sound, index: u32) -> Option<(Vec<u32>, bool)> {
    let listed = sound.pactl(&["list", "sink-inputs"]);
    let block = listed
        .split("Sink Input #")
        .find(|block| block.starts_with(&format!("{index}\n")))?;
    let line = |key: &str| {
        block
            .lines()
            .find_map(|line| line.trim().strip_prefix(key))
            .unwrap()
    };
    let percents = (line("Volume:").split('/'))
        .filter_map(|part| part.trim().strip_suffix('%')?.parse().ok())
        .collect();
    Some((percents, line("Mute:").trim() == "yes"))
}

#[test]
fn the_page_lists_outputs_and_microphones_and_sets_the_default_the_volume_and_the_mute() {
    let Some(mut sound) = Sound::start_with_microphones("mixer-devices", &["a", "b"], &["mic", "mic2"])
    else {
        return;
    };
    in_own_context(|context| {
        let source = Source::start(Some(&sound.address), |_| {});
        ticks_during(context, Duration::from_millis(300));
        assert_eq!(
            source.mixer(),
            Mixer {
                server: Some(true),
                ..Mixer::default()
            },
            "nothing is read until someone watches, but the server answers"
        );

        let changes = Rc::new(Cell::new(0));
        let counted = changes.clone();
        source.watch(move |_| counted.set(counted.get() + 1));
        until(context, "both lists", || {
            let mixer = source.mixer();
            mixer.outputs.len() == 2 && mixer.inputs.len() == 2
        });
        assert!(changes.get() > 0, "told of the change");
        let mixer = source.mixer();
        assert_eq!(names(&mixer.outputs), ["a", "b"]);
        assert_eq!(
            names(&mixer.inputs),
            ["mic", "mic2"],
            "no monitor of an output among them"
        );
        assert_eq!(mixer.outputs[0].description, "a");
        assert_eq!(
            mixer
                .outputs
                .iter()
                .map(|device| device.default)
                .collect::<Vec<_>>(),
            [true, false]
        );
        sound.set_default_source("mic");
        until(context, "mic the default", || source.mixer().inputs[0].default);
        assert!(!source.mixer().inputs[1].default);
        assert_eq!((mixer.outputs[1].percent, mixer.outputs[1].muted), (100, false));

        // another program's change comes as it is
        sound.pactl(&["set-sink-volume", "b", "35%"]);
        sound.pactl(&["set-source-mute", "mic", "1"]);
        until(context, "35% and the muted microphone", || {
            let mixer = source.mixer();
            mixer.outputs[1].percent == 35 && mixer.inputs[0].muted
        });
        sound.pactl(&["set-source-mute", "mic", "0"]);

        // the default
        source.set_default_output("b");
        assert!(source.mixer().outputs[1].default, "at once");
        // PipeWire keeps the choice for its session manager, which this server has none of
        until(context, "b the choice on the server", || {
            sound
                .configured("default.configured.audio.sink")
                .is_some_and(|v| v.contains("\"b\""))
        });
        // what the server says back agrees: it is not undone by a read
        sound.pactl(&["set-sink-volume", "a", "90%"]);
        until(context, "a at 90%", || source.mixer().outputs[0].percent == 90);
        assert!(source.mixer().outputs[1].default && !source.mixer().outputs[0].default);

        // an output's volume keeps the balance, and only that output changes
        sound.pactl(&["set-sink-volume", "b", "30%", "60%"]);
        until(context, "60%", || source.mixer().outputs[1].percent == 60);
        source.set_output_percent("b", 80);
        until(context, "the balance kept", || percents(&sound, "b") == [40, 80]);
        until(context, "80% read back", || {
            source.mixer().outputs[1].percent == 80
        });
        assert_eq!(percents(&sound, "a"), [90, 90]);
        source.set_output_mute("b", true);
        until(context, "b muted on the server", || muted(&sound, "b"));
        assert!(!muted(&sound, "a"));
        until(context, "b muted read back", || source.mixer().outputs[1].muted);

        // and a microphone's
        source.set_input_percent("mic", 50);
        until(context, "the microphone at 50%", || {
            sound.pactl(&["get-source-volume", "mic"]).contains(" 50%")
        });
        source.set_input_mute("mic", true);
        until(context, "the microphone muted", || {
            sound.pactl(&["get-source-mute", "mic"]).contains("yes")
        });
        until(context, "read back", || {
            let input = &source.mixer().inputs[0];
            input.percent == 50 && input.muted
        });
        source.set_default_input("mic2");
        assert!(source.mixer().inputs[1].default, "at once");
        until(context, "mic2 the choice on the server", || {
            sound
                .configured("default.configured.audio.source")
                .is_some_and(|v| v.contains("mic2"))
        });

        // a name the server does not list changes nothing
        let before = source.mixer();
        source.set_output_percent("nowhere", 10);
        source.set_app_percent(9999, 10);
        assert_eq!(source.mixer(), before);

        // a server that goes away lists nothing, and again when it is back
        sound.stop_pulse();
        let gone = Mixer {
            server: Some(false),
            ..Mixer::default()
        };
        until(context, "nothing listed, and no server", || {
            source.mixer() == gone
        });
        assert!(sound.start_pulse());
        until(context, "listed again", || source.mixer().outputs.len() == 2);
        assert_eq!(source.mixer().outputs[1].percent, 80);
    });
}

/// What the page says of a program comes from its own stream, and only from it: the program's
/// `application.name` (the name of its binary, when it gives none: libpulse's own default), else
/// the stream's `media.name`, else "Aplicativo"; the icon is `application.icon_name` or the
/// fallback. A stream that comes after another one ended, with that one's row still on the page,
/// gets neither its name nor its icon.
#[test]
fn a_stream_that_takes_the_place_of_another_has_its_own_name_and_icon() {
    let Some(mut sound) = Sound::start("mixer-replaced", &["a"]) else {
        return;
    };
    in_own_context(|context| {
        let source = watched(&sound);
        until(context, "the outputs", || source.mixer().outputs.len() == 1);
        let first = sound.play("Firefox", &["application.icon_name=firefox"]);
        until(context, "its row", || source.mixer().apps.len() == 1);
        let before = source.mixer().apps.remove(0);
        assert_eq!(
            (before.name.as_str(), before.icon.as_str()),
            ("Firefox", "firefox")
        );
        // one ends and another, that names no icon, starts: one list can hold both changes
        sound.stop_player(first);
        sound.play("paplay", &[]);
        until(
            context,
            "the other's row",
            || matches!(source.mixer().apps.as_slice(), [app] if app.name == "paplay"),
        );
        let after = source.mixer().apps.remove(0);
        assert_eq!(
            after.icon,
            koema_shell::volume::FALLBACK_ICON,
            "no icon of its own, so the fallback and not the one of {}",
            before.name
        );
    });
}

#[test]
fn the_page_lists_a_row_for_each_stream_of_sound_until_it_ends() {
    let Some(mut sound) = Sound::start("mixer-apps", &["a"]) else {
        return;
    };
    in_own_context(|context| {
        let source = watched(&sound);
        until(context, "the outputs", || source.mixer().outputs.len() == 1);
        assert!(source.mixer().apps.is_empty());

        let player = sound.play("Banda Larga", &["application.icon_name=banda-larga"]);
        until(context, "its row", || source.mixer().apps.len() == 1);
        let app = source.mixer().apps.remove(0);
        assert_eq!(
            (app.name.as_str(), app.icon.as_str()),
            ("Banda Larga", "banda-larga")
        );
        // PipeWire without a session manager starts a stream unlinked, at 0%
        assert_eq!((app.percent, app.muted), (0, false));
        assert!(app.adjustable, "a stream of PipeWire has a volume to write");

        // a short sound of an event (a notification's) gets no row, to not flash one
        sound.play("Aviso", &["media.role=event"]);
        let streams = || sound.pactl(&["list", "short", "sink-inputs"]).lines().count();
        until(context, "the event's stream on the server", || streams() == 2);
        // a program that names no icon, or one the page must not look up, gets the fallback
        sound.play("Sem Icone", &[]);
        sound.play("Caminho", &["application.icon_name=../../etc/passwd"]);
        let listed = |name: &str| source.mixer().apps.iter().any(|app| app.name == name);
        until(context, "their rows", || listed("Sem Icone") && listed("Caminho"));
        let apps = source.mixer().apps;
        assert_eq!(apps.len(), 3, "no row for the event: {apps:?}");
        let icon = |name: &str| apps.iter().find(|app| app.name == name).unwrap().icon.clone();
        assert_eq!(icon("Sem Icone"), koema_shell::volume::FALLBACK_ICON);
        assert_eq!(icon("Caminho"), koema_shell::volume::FALLBACK_ICON);

        // the volume keeps the balance, the mute, and another program's change shows
        sound.pactl(&["set-sink-input-volume", &app.index.to_string(), "100%"]);
        until(context, "100%", || {
            source
                .mixer()
                .apps
                .iter()
                .any(|a| a.index == app.index && a.percent == 100)
        });
        sound.pactl(&["set-sink-input-volume", &app.index.to_string(), "30%"]);
        until(context, "30%", || {
            source
                .mixer()
                .apps
                .iter()
                .any(|a| a.index == app.index && a.percent == 30)
        });
        source.set_app_percent(app.index, 70);
        until(context, "70% on the server", || {
            stream(&sound, app.index).is_some_and(|(volume, _)| volume.iter().all(|&p| p == 70))
        });
        source.set_app_mute(app.index, true);
        until(context, "muted on the server", || {
            stream(&sound, app.index).is_some_and(|(_, mute)| mute)
        });
        until(context, "read back", || {
            source
                .mixer()
                .apps
                .iter()
                .any(|a| a.index == app.index && a.muted && a.percent == 70)
        });

        // the row goes when its stream ends, and only that one
        sound.stop_player(player);
        until(context, "two rows", || source.mixer().apps.len() == 2);
        assert!(source.mixer().apps.iter().all(|a| a.index != app.index));
        source.set_app_percent(app.index, 10);
        assert_eq!(
            source.mixer().apps.len(),
            2,
            "a stream that has ended is not asked for"
        );
    });
}

/// A program of the test that records through libpulse as a real one does, with what `pw-cat`
/// cannot be made to do: the flag of a meter's peak detection, and a stream that starts paused. It
/// connects only to the private server's address. The private server has no session manager to
/// link a stream, so the stream never gets as far as "ready": the server lists it all the same, as
/// it lists the streams of `pw-cat`.
struct Recording {
    stream: PaStream,
    // the stream goes first, then the context it is in, then the loop they run on
    _context: Context,
    _mainloop: Mainloop,
}

impl Recording {
    fn start(
        context: &glib::MainContext,
        sound: &Sound,
        device: &str,
        app: &str,
        flags: StreamFlags,
    ) -> Self {
        let mainloop = Mainloop::new(Some(&mut context.clone())).expect("libpulse's GLib main loop");
        let mut connection = Context::new(&mainloop, app).expect("a libpulse context");
        (connection.connect(Some(&sound.address), ContextFlags::NOAUTOSPAWN, None)).expect("connecting");
        until(context, "the program connected", || {
            connection.get_state() == ContextState::Ready
        });
        let spec = Spec {
            format: Format::U8,
            rate: 8000,
            channels: 1,
        };
        let mut stream =
            PaStream::new(&mut connection, &format!("{app} stream"), &spec, None).expect("a stream");
        stream
            .connect_record(Some(device), None, flags)
            .expect("recording");
        Self {
            stream,
            _context: connection,
            _mainloop: mainloop,
        }
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        let _ = self.stream.disconnect();
    }
}

fn names_of(source: &Source) -> Vec<String> {
    microphone(&source.mixer().recorders)
        .into_iter()
        .map(|who| who.name)
        .collect()
}

/// A program that records is listed with the name and the icon its stream gives, by the rule of
/// the programs that play, until its stream ends. The icon's key may be spelled as PipeWire's own
/// programs spell it, with a hyphen, or as the PulseAudio protocol does.
#[test]
fn a_program_that_records_is_listed_with_its_name_and_icon_until_it_ends() {
    let Some(mut sound) = Sound::start_with_microphones("recorders", &["a"], &["mic"]) else {
        return;
    };
    in_own_context(|context| {
        let source = watched(&sound);
        until(context, "the server", || source.mixer().server == Some(true));
        assert_eq!(source.mixer().recorders, vec![]);

        let zoom = sound.record("Zoom", "mic", &["application.icon_name=zoom"]);
        until(context, "its stream", || source.mixer().recorders.len() == 1);
        let recorder = source.mixer().recorders.remove(0);
        assert_eq!(
            (
                recorder.name.as_str(),
                recorder.icon.as_str(),
                recorder.corked,
                recorder.monitor
            ),
            ("Zoom", "zoom", false, false)
        );
        // the hyphen, a program that names no icon, and one the Painel must not look up
        sound.record("Obs", "mic", &["application.icon-name=obs-studio"]);
        sound.record("Sem Icone", "mic", &[]);
        sound.record("Caminho", "mic", &["application.icon_name=../../etc/passwd"]);
        until(context, "the four", || source.mixer().recorders.len() == 4);
        let icon = |name: &str| {
            let recorders = source.mixer().recorders;
            recorders.iter().find(|r| r.name == name).unwrap().icon.clone()
        };
        assert_eq!(icon("Obs"), "obs-studio");
        assert_eq!(icon("Sem Icone"), koema_shell::volume::FALLBACK_ICON);
        assert_eq!(icon("Caminho"), koema_shell::volume::FALLBACK_ICON);

        // the stream that ends goes from the list, and only it
        sound.stop_player(zoom);
        until(context, "three", || source.mixer().recorders.len() == 3);
        assert!(source.mixer().recorders.iter().all(|r| r.name != "Zoom"));
    });
}

/// What records is not always a program using a microphone: a recorder of the sound an output
/// plays (the monitor of the output), a meter of levels (the peak detection of libpulse, which
/// the Painel's own meter, or any other, uses), a visualizer and a stream that is paused are the
/// system's or a tool's, or hold nothing. Each is told from a program by what its own stream says.
#[test]
fn a_recorder_of_an_outputs_sound_a_meter_and_a_paused_stream_are_not_a_program_using_the_microphone() {
    let Some(mut sound) = Sound::start_with_microphones("recorders-system", &["a"], &["mic"]) else {
        return;
    };
    in_own_context(|context| {
        let source = watched(&sound);
        until(context, "the server", || source.mixer().server == Some(true));
        sound.record("Gravador", "mic", &[]);
        // a program that records what the output plays: PipeWire marks its stream itself
        sound.record("Captura do som", "a.monitor", &[]);
        // a visualizer of a native PipeWire program marks its own
        sound.record("Visualizador", "mic", &["stream.monitor=true"]);
        let meter = Recording::start(
            context,
            &sound,
            "mic",
            "Medidor",
            StreamFlags::PEAK_DETECT | StreamFlags::ADJUST_LATENCY,
        );
        let held = Recording::start(context, &sound, "mic", "Parado", StreamFlags::START_CORKED);
        let recorder = |name: &str| source.mixer().recorders.into_iter().find(|r| r.name == name);
        until(context, "all five", || {
            ["Gravador", "Captura do som", "Visualizador", "Medidor", "Parado"]
                .iter()
                .all(|name| recorder(name).is_some())
        });
        let marked = |name: &str| recorder(name).map(|r| (r.monitor, r.corked));
        assert_eq!(marked("Gravador"), Some((false, false)));
        assert_eq!(
            marked("Captura do som"),
            Some((true, false)),
            "{:?}",
            sound.pactl(&["list", "source-outputs"])
        );
        assert_eq!(marked("Visualizador"), Some((true, false)));
        assert_eq!(
            marked("Medidor"),
            Some((true, false)),
            "{:?}",
            sound.pactl(&["list", "source-outputs"])
        );
        assert_eq!(
            marked("Parado"),
            Some((false, true)),
            "paused, it records nothing"
        );
        assert_eq!(names_of(&source), ["Gravador"]);
        drop(held);
        drop(meter);
    });
}

/// The server going away is not "nobody records": the list is emptied and the page says the server
/// does not answer, which is `Mixer::server`.
#[test]
fn when_the_server_goes_the_recorders_go_and_the_server_is_said_not_to_answer() {
    let Some(mut sound) = Sound::start_with_microphones("recorders-gone", &["a"], &["mic"]) else {
        return;
    };
    in_own_context(|context| {
        let source = watched(&sound);
        let zoom = sound.record("Zoom", "mic", &[]);
        until(context, "its stream", || names_of(&source) == ["Zoom"]);
        sound.stop_pulse();
        until(context, "no server", || {
            let mixer = source.mixer();
            mixer.server == Some(false) && mixer.recorders.is_empty()
        });
        // one that records through the server ends with it, and is not listed when it comes back
        sound.stop_player(zoom);
        assert!(sound.start_pulse());
        until(context, "the server again", || {
            source.mixer().server == Some(true)
        });
        assert_eq!(names_of(&source), Vec::<String>::new());
    });
}

/// A server that goes and comes back with a program recording: it is never said to answer while the
/// list of who records is not read, which would be "nobody".
#[test]
fn a_server_that_comes_back_does_not_say_that_nobody_records_before_it_has_the_list() {
    let Some(mut sound) = Sound::start_with_microphones("recorders-back", &["a"], &["mic"]) else {
        return;
    };
    in_own_context(|context| {
        let source = Source::start(Some(&sound.address), |_| {});
        let told = Rc::new(RefCell::new(Vec::new()));
        let sink = told.clone();
        source.watch(move |source| {
            let mixer = source.mixer();
            sink.borrow_mut()
                .push((mixer.server, microphone(&mixer.recorders).len()));
        });
        sound.record("Zoom", "mic", &[]);
        until(context, "its stream", || names_of(&source) == ["Zoom"]);
        sound.stop_pulse();
        until(context, "no server", || source.mixer().server == Some(false));
        told.borrow_mut().clear();
        // the source does not connect meanwhile: its loop is not turned
        sound.come_back_recording();
        until(context, "its stream again", || names_of(&source) == ["Zoom"]);
        assert!(!told.borrow().contains(&(Some(true), 0)), "{:?}", told.borrow());
    });
}

/// [`until`] with `time` instead of a few seconds.
fn until_in(context: &glib::MainContext, time: Duration, mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + time;
    while !done() && Instant::now() < deadline {
        while context.iteration(false) {}
        std::thread::sleep(Duration::from_millis(5));
    }
    done()
}

/// Who starts to watch once the connection is made is not told that nobody records before the list is
/// read either.
#[test]
fn who_watches_late_is_not_told_that_the_server_answers_before_the_list_is_read() {
    let Some(mut sound) = Sound::start_with_microphones("recorders-late", &["a"], &["mic"]) else {
        return;
    };
    in_own_context(|context| {
        sound.record("Zoom", "mic", &[]);
        let recording = || !sound.pactl(&["list", "short", "source-outputs"]).trim().is_empty();
        until(context, "the program that records", recording);
        let source = Source::start(Some(&sound.address), |_| {});
        until(context, "connected", || source.output().is_some());
        source.watch(|_| {});
        assert_eq!(source.mixer().server, None);
        until(context, "the list", || source.mixer().server == Some(true));
        assert_eq!(names_of(&source), ["Zoom"]);
    });
}

/// The server hangs before it gives the lists, for longer than libpulse waits for an answer (30
/// seconds): each list ends in an error, on a connection that stands. They are asked for again.
#[test]
fn a_list_that_ends_in_an_error_is_asked_for_again() {
    let Some(mut sound) = Sound::start_with_microphones("lists-error", &["a"], &["mic"]) else {
        return;
    };
    in_own_context(|context| {
        sound.play("Tocador", &[]);
        let playing = || !sound.pactl(&["list", "short", "sink-inputs"]).trim().is_empty();
        until(context, "the program that plays", playing);
        let source = Source::start(Some(&sound.address), |_| {});
        until(context, "connected", || source.output().is_some());
        sound.freeze_pulse();
        source.watch(|_| {});
        until_in(context, Duration::from_secs(32), || false);
        assert_eq!(source.mixer().server, None);
        sound.thaw_pulse();
        let whole = || {
            let mixer = source.mixer();
            mixer.server == Some(true)
                && names(&mixer.outputs) == ["a"]
                && names(&mixer.inputs) == ["mic"]
                && mixer.apps.len() == 1
        };
        let read = until_in(context, Duration::from_secs(10), whole);
        assert!(read, "{:?}", source.mixer());
    });
}

/// PipeWire hangs and pipewire-pulse, another program, goes on answering with what it knew: the program
/// that stopped recording since is still listed, and the source says that it cannot tell. It says so until
/// PipeWire goes on, without a blink.
#[test]
fn a_server_that_answers_from_memory_while_pipewire_hangs_is_silent() {
    let Some(mut sound) = Sound::start_with_microphones("recorders-memory", &["a"], &["mic"]) else {
        return;
    };
    in_own_context(|context| {
        let source = watched(&sound);
        source.prove(true);
        let zoom = sound.record("Zoom", "mic", &[]);
        until(context, "its stream", || names_of(&source) == ["Zoom"]);
        // longer than a round of questions: PipeWire does answer
        assert!(!until_in(context, Duration::from_secs(11), || source
            .mixer()
            .silent));
        sound.freeze_pipewire();
        sound.stop_player(zoom);
        // ten seconds at most on a machine with nothing else to do
        let told = until_in(context, Duration::from_secs(30), || source.mixer().silent);
        assert!(told, "{:?}", source.mixer());
        assert!(!until_in(context, Duration::from_secs(12), || !source
            .mixer()
            .silent));
        sound.thaw_pipewire();
        let back = until_in(context, Duration::from_secs(12), || !source.mixer().silent);
        assert!(back, "{:?}", source.mixer());
        until(context, "nobody records", || names_of(&source).is_empty());
    });
}

/// pipewire-pulse or PipeWire hangs with a program recording, and goes on: the source can tell at once,
/// not at its next round of questions, and never says that a program that ended meanwhile records.
#[test]
fn once_the_sound_goes_on_who_records_is_told_at_once_and_as_it_is() {
    let Some(mut sound) = Sound::start_with_microphones("recorders-at-once", &["a"], &["mic"]) else {
        return;
    };
    in_own_context(|context| {
        let source = Source::start(Some(&sound.address), |_| {});
        source.prove(true);
        let wrong = Rc::new(Cell::new(false));
        let (ended, seen) = (Rc::new(Cell::new(false)), wrong.clone());
        let stopped = ended.clone();
        source.watch(move |source| {
            let mixer = source.mixer();
            seen.set(seen.get() || stopped.get() && !mixer.silent && !mixer.recorders.is_empty());
        });
        for pipewire in [false, true] {
            let zoom = sound.record("Zoom", "mic", &[]);
            until(context, "its stream", || names_of(&source) == ["Zoom"]);
            if pipewire {
                sound.freeze_pipewire();
                sound.stop_player(zoom);
            } else {
                sound.freeze_pulse();
            }
            let told = until_in(context, Duration::from_secs(30), || source.mixer().silent);
            assert!(told, "{:?}", source.mixer());
            // the next round is four seconds from now
            ended.set(pipewire);
            if pipewire {
                sound.thaw_pipewire();
            } else {
                sound.thaw_pulse();
            }
            let back = until_in(context, Duration::from_secs(3), || !source.mixer().silent);
            assert!(back, "PipeWire: {pipewire}, {:?}", source.mixer());
            if !pipewire {
                sound.stop_player(zoom);
            }
            until(context, "nobody records", || names_of(&source).is_empty());
        }
        assert!(!wrong.get(), "said to record after it ended");
    });
}

/// Who asks for the second connection again (the session is unlocked) has it at once: what PipeWire did
/// meanwhile is told in the time that one connection takes, not after the next round of questions.
#[test]
fn who_asks_for_the_second_connection_again_does_not_wait_for_the_next_round() {
    let Some(mut sound) = Sound::start_with_microphones("second-at-once", &["a"], &["mic"]) else {
        return;
    };
    in_own_context(|context| {
        let source = watched(&sound);
        // more than once: a round may be about to begin
        for time in 1..=3 {
            source.prove(true);
            let zoom = sound.record("Zoom", "mic", &[]);
            until(context, "its stream", || names_of(&source) == ["Zoom"]);
            sound.freeze_pipewire();
            let told = until_in(context, Duration::from_secs(30), || source.mixer().silent);
            assert!(told, "{:?}", source.mixer());
            source.prove(false);
            // a round goes by, and lets go of the connection that waits
            until_in(context, Duration::from_millis(5500 + 700 * time), || false);
            sound.thaw_pipewire();
            until_in(context, Duration::from_millis(500), || false);
            assert!(source.mixer().silent, "nobody asked");
            source.prove(true);
            let back = until_in(context, Duration::from_secs(2), || !source.mixer().silent);
            assert!(back, "time {time}: {:?}", source.mixer());

            // and one that hangs meanwhile, with the program gone
            source.prove(false);
            until_in(context, Duration::from_millis(5500 + 700 * time), || false);
            sound.freeze_pipewire();
            sound.stop_player(zoom);
            source.prove(true);
            let told = until_in(context, Duration::from_secs(7), || source.mixer().silent);
            assert!(told, "time {time}: {:?}", source.mixer());
            sound.thaw_pipewire();
            until(context, "nobody records", || {
                names_of(&source).is_empty() && !source.mixer().silent
            });
        }
    });
}

/// A second connection is made only for who asks for it, and for no longer.
#[test]
fn the_second_connection_is_only_for_who_asks_for_it() {
    let Some(mut sound) = Sound::start_with_microphones("second-asked", &["a"], &["mic"]) else {
        return;
    };
    in_own_context(|context| {
        let source = watched(&sound);
        sound.record("Zoom", "mic", &[]);
        until(context, "its stream", || names_of(&source) == ["Zoom"]);
        for asked in [false, true, false] {
            source.prove(asked);
            // one made before lasts until the round ends
            until_in(context, Duration::from_secs(2), || false);
            let second = until_in(context, Duration::from_secs(10), || ours(&sound) == 2);
            assert_eq!(second, asked);
        }
    });
}

/// How many connections of the source the server has.
fn ours(sound: &Sound) -> usize {
    let clients = sound.pactl(&["list", "clients"]);
    clients.matches("application.name = \"Koema Shell\"").count()
}

/// Panics of this thread while `test` runs: GLib and libpulse's binding catch the ones of their callbacks.
fn panics_during(test: impl FnOnce()) -> Vec<String> {
    let (thread, seen) = (std::thread::current().id(), Arc::new(Mutex::new(Vec::new())));
    let (before, told) = (Arc::new(std::panic::take_hook()), seen.clone());
    let others = before.clone();
    std::panic::set_hook(Box::new(move |panic| {
        if std::thread::current().id() == thread {
            told.lock().unwrap().push(panic.to_string());
        }
        others(panic);
    }));
    test();
    std::panic::set_hook(Box::new(move |panic| before(panic)));
    seen.lock().unwrap().clone()
}

/// The connection falls, and before the source hears of it something is asked of it: by the person, or by
/// the source's own clock.
#[test]
fn nothing_is_asked_of_a_connection_that_has_just_fallen() {
    let Some(mut sound) = Sound::start_with_microphones("fallen", &["a"], &["mic"]) else {
        return;
    };
    in_own_context(|context| {
        let source = watched(&sound);
        let ready = |source: &Source| source.output().is_some() && source.mixer().outputs.len() == 1;
        until(context, "all read", || ready(&source));
        let panics = panics_during(|| {
            // the clock is due when the loop turns, and so is the news of the fall
            std::thread::sleep(Duration::from_secs(5));
            sound.stop_pulse();
            until(context, "no output", || source.output().is_none());
        });
        assert_eq!(panics, Vec::<String>::new(), "by the clock");
        assert!(sound.start_pulse());
        until(context, "all read again", || ready(&source));
        sound.stop_pulse();
        let deadline = Instant::now() + Duration::from_secs(10);
        while source.output().is_some() && Instant::now() < deadline {
            context.iteration(false);
            source.set_percent(50);
            source.set_output_percent("a", 50);
            source.set_default_output("a");
        }
        assert_eq!(source.output(), None);
    });
}

/// The same for what the source asks again because it was refused, a second later: the lists, the default
/// output and input, and the output of the Ilha.
#[test]
fn nothing_refused_is_asked_again_of_a_connection_that_has_just_fallen() {
    in_own_context(|context| {
        let server = Refusing::start("refusing-fallen");
        let source = Source::start(Some(&format!("unix:{}", server.path.display())), |_| {});
        source.watch(|_| {});
        let asked = || server.asked.lock().unwrap().len();
        until(context, "all asked", || asked() == 7);
        // the refusals are heard
        until_in(context, Duration::from_millis(300), || false);
        assert_eq!(asked(), 7);
        let panics = panics_during(|| {
            // all are due when the loop turns, and so is the news of the fall
            std::thread::sleep(Duration::from_millis(1200));
            server.hang_up();
            until(context, "the fall", || source.mixer().server == Some(false));
        });
        assert_eq!(panics, Vec::<String>::new());
    });
}

/// A sound server that lets anybody in and refuses every question, with what it was asked and when.
struct Refusing {
    path: std::path::PathBuf,
    asked: Arc<Mutex<Vec<(u32, Instant)>>>,
    clients: Arc<Mutex<Vec<UnixStream>>>,
}

impl Refusing {
    const ERROR: u32 = 0;
    const REPLY: u32 = 2;
    const AUTH: u32 = 8;
    const SET_CLIENT_NAME: u32 = 9;
    const SUBSCRIBE: u32 = 35;

    fn start(name: &str) -> Self {
        let path = short_dir::base().join(format!("koema-{name}-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let clients = Arc::new(Mutex::new(Vec::new()));
        let (seen, came) = (asked.clone(), clients.clone());
        std::thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let seen = seen.clone();
                came.lock().unwrap().push(client.try_clone().unwrap());
                std::thread::spawn(move || Self::serve(client, &seen));
            }
        });
        Self { path, asked, clients }
    }

    fn hang_up(&self) {
        for client in self.clients.lock().unwrap().drain(..) {
            client.shutdown(std::net::Shutdown::Both).unwrap();
        }
    }

    /// The PulseAudio protocol, as little of it as that takes: a packet is five numbers (the length first)
    /// and values with a letter for the type before each, "L" for a number; the first two are the command
    /// and the tag that the answer repeats.
    fn serve(mut client: UnixStream, asked: &Mutex<Vec<(u32, Instant)>>) -> Option<()> {
        loop {
            let mut head = [0; 20];
            client.read_exact(&mut head).ok()?;
            let number = |bytes: &[u8]| u32::from_be_bytes(bytes.try_into().unwrap());
            let mut body = vec![0; number(&head[..4]) as usize];
            client.read_exact(&mut body).ok()?;
            let (command, tag) = (number(&body[1..5]), number(&body[6..10]));
            let answer = match command {
                // the version of the protocol, and the client's number
                Self::AUTH => vec![Self::REPLY, tag, 13],
                Self::SET_CLIENT_NAME => vec![Self::REPLY, tag, 1],
                Self::SUBSCRIBE => vec![Self::REPLY, tag],
                _ => {
                    asked.lock().unwrap().push((command, Instant::now()));
                    vec![Self::ERROR, tag, 1] // no access
                }
            };
            let body: Vec<u8> = (answer.iter())
                .flat_map(|value| [&b"L"[..], &value.to_be_bytes()].concat())
                .collect();
            let head = [body.len() as u32, u32::MAX, 0, 0, 0]
                .map(u32::to_be_bytes)
                .concat();
            client.write_all(&[head, body].concat()).ok()?;
        }
    }
}

impl Drop for Refusing {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// A server that refuses every list is asked again 1, 2, 4 and 8 seconds later, and then each 8 seconds.
#[test]
fn a_server_that_always_refuses_is_asked_less_and_less_often() {
    in_own_context(|context| {
        let server = Refusing::start("refusing");
        let source = Source::start(Some(&format!("unix:{}", server.path.display())), |_| {});
        source.watch(|_| {});
        until_in(context, Duration::from_secs(26), || false);
        let asked = server.asked.lock().unwrap().clone();
        // the outputs, the inputs and the programs that play; then the default input, and the default
        // output, which the Ilha and the list each ask for
        for (question, askers) in [(22, 1), (24, 1), (30, 1), (23, 1), (21, 2)] {
            // two that ask do it one right after the other
            let times = asked.iter().filter(|(command, _)| *command == question);
            let times: Vec<_> = times.step_by(askers).map(|(_, at)| *at).collect();
            let waits: Vec<_> = times
                .windows(2)
                .map(|pair| (pair[1] - pair[0]).as_secs_f64())
                .collect();
            assert_eq!(waits.len(), 5, "{question}: {waits:?}");
            for (wait, right) in waits.iter().zip([1.0, 2.0, 4.0, 8.0, 8.0]) {
                assert!((right - 0.1..right + 0.9).contains(wait), "{question}: {waits:?}");
            }
        }
        assert_eq!((source.output(), source.mixer().server), (None, None));
    });
}

/// The server hangs for longer than libpulse waits for an answer, with the questions of the default output
/// and of the names of the defaults on their way. When it goes on, both are right with no other change.
#[test]
fn the_defaults_and_the_volume_come_back_after_a_long_hang() {
    let Some(sound) = Sound::start_with_microphones("defaults-hang", &["a"], &["mic"]) else {
        return;
    };
    in_own_context(|context| {
        sound.set_default_source("mic");
        let source = Source::start(Some(&sound.address), |_| {});
        until(context, "connected", || source.output() == at(100, false));
        // the news of the change is there, and what is asked because of it gets no answer
        sound.pactl(&["set-sink-volume", "a", "40%"]);
        sound.freeze_pulse();
        source.watch(|_| {});
        until_in(context, Duration::from_secs(32), || false);
        sound.thaw_pulse();
        let right = || {
            let mixer = source.mixer();
            let marked = |list: &[koema_shell::volume::Device]| list.len() == 1 && list[0].default;
            source.output() == at(40, false) && marked(&mixer.outputs) && marked(&mixer.inputs)
        };
        let read = until_in(context, Duration::from_secs(12), right);
        assert!(read, "{:?} {:?}", source.output(), source.mixer());
    });
}

/// The source goes while its second connection is open: both are closed with it, and not by what is left
/// on the loop, which would come after libpulse's own loop is freed.
#[test]
fn a_source_that_goes_closes_both_of_its_connections() {
    let Some(mut sound) = Sound::start_with_microphones("both-closed", &["a"], &["mic"]) else {
        return;
    };
    in_own_context(|context| {
        let source = watched(&sound);
        source.prove(true);
        sound.record("Zoom", "mic", &[]);
        until(context, "its stream", || names_of(&source) == ["Zoom"]);
        until(context, "the second connection", || ours(&sound) == 2);
        drop(source);
        let deadline = Instant::now() + Duration::from_secs(5);
        while ours(&sound) > 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(ours(&sound), 0, "with nobody turning the loop");
        ticks_during(context, Duration::from_millis(1500));
    });
}

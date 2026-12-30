//! A bar of the Ilha is never wider than the monitor it is on: what stretches (the song's title)
//! gives way first, and what still does not fit stays within the monitor and can be reached by
//! scrolling the bar. The real shell on a headless Koema Comp, with the Widgets that widen the Ilha
//! most; the machine, the player, the sound server and the layouts of the keyboard are the
//! test's own.
use super::*;
use crate::usage_widgets::{Machine, usual};
use fake_player::{FakePlayer, State, song};

/// The title the player shows, whole.
const SONG: &str = "Águas de Março – Elis Regina, Tom Jobim";

/// The right Zona of the factory's Ilha as it was before the network, the battery and the
/// notifications joined it, and with the four Widgets the Galeria offers beyond it.
pub const FACTORY: &str = "\"media\", \"volume\", \"keyboard_layout\"";
pub const FOUR_MORE: &str =
    "\"media\", \"cpu_memory\", \"network_speed\", \"volume\", \"keyboard_layout\", \"calendar\", \"timer\"";

/// The gap the Ilha keeps from each edge of its monitor, as from the top.
const GAP: i32 = 8;

/// What a bar of the Ilha measures once everything in it is drawn.
pub struct Measured {
    /// The bar as Koema Comp has it on its monitor.
    pub bar: Rectangle<i32, Logical>,
    /// Each button of the bar and the title of the song, by name, in the bar's own pixels.
    pub widgets: Vec<(String, (i32, i32, i32, i32))>,
}

impl Measured {
    /// The Widgets whose pixels leave the bar, by name.
    pub fn cut(&self) -> Vec<&str> {
        let width = self.bar.size.w;
        (self.widgets.iter())
            .filter(|(_, (x, _, w, _))| *x < 0 || x + w > width)
            .map(|(name, _)| name.as_str())
            .collect()
    }

    /// The names of the Widgets shown, in the bar's order, the song's title among them.
    pub fn names(&self) -> Vec<&str> {
        let mut named: Vec<_> = self
            .widgets
            .iter()
            .map(|(name, at)| (at.0, name.as_str()))
            .collect();
        named.sort();
        named.into_iter().map(|(_, name)| name).collect()
    }

    /// The title of the song.
    pub fn song(&self) -> (i32, i32, i32, i32) {
        self.widgets
            .iter()
            .find(|(name, _)| name == SONG)
            .expect("the song is shown")
            .1
    }

    /// Where the bar and its Widgets are, for a failed assertion.
    pub fn describe(&self) -> String {
        format!("{:?} with {:?}", self.bar, self.widgets)
    }

    /// Whether the bar is within a monitor of `width`, with the gap from each edge.
    pub fn within(&self, width: i32) -> bool {
        let Rectangle { loc, size } = self.bar;
        loc.x >= GAP && loc.x + size.w <= width - GAP
    }
}

/// A shell on one monitor whose Ilha has one bar, "main", and what keeps its Widgets fed.
pub struct World {
    pub koema_comp: KoemaComp,
    pub shell: ShellSupervisor,
    pub seen: Seen,
    /// The folder of the shell's files.
    pub config: PathBuf,
    pub sound: private_sound::Sound,
    _bus: Bus,
    pub player: FakePlayer,
    started: Instant,
}

impl World {
    /// The Ilha with the left Zona of the factory's and `right`, on a monitor of `monitor`, with
    /// the text at `text_scale` times.
    pub fn start(name: &str, monitor: (i32, i32), text_scale: &str, right: &str) -> Self {
        let toml = format!(
            "[[bar]]\nname = \"main\"\nleft = [\"workspaces\", \"tiling\"]\ncenter = []\nright = [{right}]\n"
        );
        Self::start_with(name, monitor, text_scale, &toml)
    }

    /// [`Self::start`] with the `island.toml` of the test: a bar named "main" with a player and a
    /// volume in it.
    pub fn start_with(name: &str, monitor: (i32, i32), text_scale: &str, toml: &str) -> Self {
        let runtime_dir = runtime_dir(name);
        pin(&runtime_dir, &[]);
        island(&runtime_dir, toml);
        let config = runtime_dir.join("config/koema");
        std::fs::write(
            config.join("koema-comp.toml"),
            "[keyboard]\nlayouts = [{ layout = \"br\", variant = \"abnt2\" }, { layout = \"us\" }]\n\n[workspaces]\ninitial = 3\n",
        )
        .unwrap();
        std::fs::write(
            config.join("appearance.toml"),
            format!("[accessibility]\ntext_scale = {text_scale}\n"),
        )
        .unwrap();
        Machine::new().write(&runtime_dir, &usual());
        let sound = private_sound::Sound::start(&format!("runtime-{name}"), &["saida"])
            .expect("a private sound server");
        sound.pactl(&["set-sink-volume", "saida", "65%"]);
        let bus = Bus::start(&format!("{name}-sessao"));
        let player = FakePlayer::start(
            &bus.address,
            "org.mpris.MediaPlayer2.fake",
            State {
                can_go_previous: false,
                ..song("Águas de Março", &["Elis Regina", "Tom Jobim"], "Playing")
            },
        );
        let seen = Seen::start(name);
        let mut koema_comp = KoemaComp::new();
        koema_comp.state.load_config(&config);
        koema_comp.add_monitor("1", monitor);
        // the Calendário says the day and the time, and is wider or narrower with them (124 px on this
        // day, 113 px on the next): the room the tests here count is the room of this day
        let mut shell = started_as_the_shell(
            &runtime_dir,
            None,
            Some(&bus),
            Some(&seen),
            &[
                "KOEMA_CALENDAR_NOW=2026-12-17T17:17:00",
                "TZ=America/Sao_Paulo",
                env!("CARGO_BIN_EXE_koema-shell"),
            ],
        );
        // the first Widget of the bar: the last ones may be hidden on a monitor that is narrow
        koema_comp.run_until(&mut shell, "the Ilha with its Widgets", |k, s| {
            let ilha = island_window(&seen.screen(), "main", "headless-1");
            ilha.find("toggle button", "Área de Trabalho 1")
                .or_else(|| ilha.find("button", "Volume"))
                .or_else(|| ilha.find("label", SONG))?;
            k.islands(s, 1).map(drop)
        });
        World {
            koema_comp,
            shell,
            seen,
            config,
            sound,
            _bus: bus,
            player,
            started: Instant::now(),
        }
    }

    /// The bar and its Widgets once the width of the bar is still: the usage Widgets draw once
    /// their first sample is in.
    pub fn measure(&mut self) -> Measured {
        let (mut last, mut still) = (0, 0);
        let deadline = Instant::now() + TIMEOUT;
        let bar = loop {
            self.koema_comp.idle(&mut self.shell);
            let bar = self
                .koema_comp
                .run_until(&mut self.shell, "the bar of the Ilha", |k, s| k.islands(s, 1))[0][0]
                .geometry;
            still = if bar.size.w == last { still + 1 } else { 0 };
            last = bar.size.w;
            // the song and the usage Widgets come a moment after the first one
            if still >= 5 && self.started.elapsed() > Duration::from_millis(2500) {
                break bar;
            }
            assert!(
                Instant::now() < deadline,
                "the width of the Ilha settled: {}",
                bar.size.w
            );
        };
        let screen = self.seen.screen();
        let ilha = island_window(&screen, "main", "headless-1");
        let mut widgets: Vec<(String, (i32, i32, i32, i32))> = ilha
            .all("button")
            .into_iter()
            .chain(ilha.all("toggle button"))
            .map(|node| (node.name.clone(), self.seen.extents(node)))
            .collect();
        // the song, unless the player has gone
        if let Some(title) = ilha.find("label", SONG) {
            widgets.push((SONG.to_owned(), self.seen.extents(title)));
        }
        Measured { bar, widgets }
    }
}

/// [`World::start`] and [`World::measure`], the shell gone after.
fn measure(name: &str, monitor: (i32, i32), text_scale: &str, right: &str) -> Measured {
    World::start(name, monitor, text_scale, right).measure()
}

/// Asserts that `measured` is inside a monitor of `width`, with no Widget cut.
fn fits(measured: &Measured, width: i32) {
    assert!(
        measured.within(width),
        "the bar is not within a monitor of {width} px: {}",
        measured.describe()
    );
    assert_eq!(
        measured.cut(),
        Vec::<&str>::new(),
        "Widgets cut: {}",
        measured.describe()
    );
}

/// Of the Ilha with `right` on a monitor of `monitor` with the text at `text_scale`: the bar is
/// within the monitor, nothing is cut, and what shows is every Widget of `all` but the `hidden`
/// ones, in the bar's order.
fn shows(name: &str, monitor: (i32, i32), text_scale: &str, right: &str, all: &[String], hidden: &[&str]) {
    let measured = measure(name, monitor, text_scale, right);
    eprintln!(
        "{monitor:?}, text {text_scale}: shows {} of {}: {}",
        measured.names().len(),
        all.len(),
        measured.describe()
    );
    fits(&measured, monitor.0);
    let left: Vec<&str> = all
        .iter()
        .map(String::as_str)
        .filter(|name| !hidden.contains(name))
        .collect();
    assert!(
        hidden.iter().all(|name| all.iter().any(|known| known == name)),
        "{hidden:?}: {all:?}"
    );
    assert_eq!(measured.names(), left, "{}", measured.describe());
}

#[test]
fn the_ilha_with_the_four_more_widgets_shows_all_of_them_on_a_monitor_of_1280_at_the_normal_size() {
    let all = everything("ilha-larga-tudo-1280");
    shows("ilha-larga-1280", (1280, 720), "1.0", FOUR_MORE, &all, &[]);
}

/// With the text larger there is no room even with the title at its floor: the title goes, the
/// buttons of the media left, and nothing else (the name of the song is a title and a button).
#[test]
fn the_ilha_with_the_four_more_widgets_hides_only_the_title_on_a_monitor_of_1280_with_the_text_larger() {
    let all = everything("ilha-larga-tudo-1280-grande");
    shows(
        "ilha-larga-1280-grande",
        (1280, 720),
        "1.5",
        FOUR_MORE,
        &all,
        &[SONG],
    );
}

#[test]
fn the_ilha_with_the_four_more_widgets_shows_all_of_them_on_a_monitor_of_1024_at_the_normal_size() {
    let all = everything("ilha-larga-tudo-1024");
    shows("ilha-larga-1024", (1024, 768), "1.0", FOUR_MORE, &all, &[]);
}

/// With the text larger the processor and the network leave no room for the rest: the title of the
/// song goes, and every Widget after them stays.
#[test]
fn the_ilha_with_the_processor_and_the_network_hides_only_the_title_on_a_monitor_of_1024_with_the_text_larger()
 {
    let right = "\"media\", \"cpu_memory\", \"network_speed\", \"volume\", \"keyboard_layout\"";
    let all = everything_of("ilha-larga-1024-grande-tudo", right);
    shows("ilha-larga-1024-grande", (1024, 768), "1.5", right, &all, &[SONG]);
}

/// The factory's Ilha of before the network, the battery and the notifications joined it is as wide
/// as it was before the rule: nothing gave way that had room.
#[test]
fn the_factory_ilha_keeps_its_width_when_it_fits() {
    // the same Ilha where nothing could be asked to give way: the widths do not depend on the
    // font or the Tema of the machine, which the room does
    let measured = measure("ilha-larga-fabrica", (1280, 720), "1.0", FACTORY);
    let wide = measure("ilha-larga-fabrica-larga", (3840, 2160), "1.0", FACTORY);
    eprintln!("factory: {}", measured.describe());
    assert!(measured.within(1280), "{}", measured.describe());
    assert_eq!(
        (measured.bar.size.w, measured.song().2),
        (wide.bar.size.w, wide.song().2),
        "the title is whole: {}",
        measured.describe()
    );
}

/// The Ilha with its first Widget alone wider than its monitor is what is left for the bar's
/// scrolling: it stays within its monitor, with what does not fit out of sight, and a turn of the
/// wheel over it brings the rest: nothing is lost.
#[test]
fn an_ilha_whose_first_widget_does_not_fit_its_monitor_scrolls_to_the_rest_of_it() {
    use smithay::{
        backend::input::{Axis, AxisSource},
        input::pointer::AxisFrame,
    };
    let toml = "[[bar]]\nname = \"main\"\nleft = [\"workspaces\"]\nright = [\"volume\"]\n";
    let mut world = World::start_with("ilha-larga-rolagem", (90, 400), "1.0", toml);
    let before = world.measure();
    eprintln!("90, scrolling: {}", before.describe());
    assert!(before.within(90), "{}", before.describe());
    assert!(
        before.cut().contains(&"Área de Trabalho 3"),
        "the last area is out of sight: {}",
        before.describe()
    );
    // the Desfoque covers the whole bar, scrolled or not
    let blurred = |world: &mut World| {
        let bars = world
            .koema_comp
            .run_until(&mut world.shell, "the bar of the Ilha", |k, s| k.islands(s, 1));
        blurred_over_the_whole(&bars)
    };
    assert!(blurred(&mut world), "blurred over the whole bar before the wheel");
    let Rectangle { loc, size } = before.bar;
    let over = (f64::from(loc.x + 20), f64::from(loc.y + size.h / 2));
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let time = world.koema_comp.time();
        world.koema_comp.state.pointer_motion(over.into(), time);
        let frame = AxisFrame::new(time)
            .source(AxisSource::Wheel)
            .value(Axis::Vertical, 15.0)
            .v120(Axis::Vertical, 120);
        world.koema_comp.state.pointer_axis(frame);
        let now = world.measure();
        if !now.cut().contains(&"Área de Trabalho 3") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the wheel brought the last area: {}",
            now.describe()
        );
    }
    assert!(blurred(&mut world), "blurred over the whole bar after the wheel");
}

/// A title of the active window that asks for 200 letters reserves more room than a monitor has:
/// the bar is still within its monitor.
#[test]
fn a_title_that_reserves_more_than_the_monitor_has_leaves_the_bar_within_it() {
    let toml = "[[bar]]\nname = \"main\"\nleft = [\"workspaces\"]\ncenter = [\"long\"]\n\
                right = [\"media\", \"volume\"]\n\n[widget.long]\ntype = \"window_title\"\nmax_length = 200\n";
    let mut world = World::start_with("ilha-larga-titulo-200", (1280, 720), "1.0", toml);
    let measured = world.measure();
    eprintln!("a title of 200 letters: {}", measured.describe());
    assert!(measured.within(1280), "{}", measured.describe());
}

/// The room a title keeps has a ceiling of about 60 letters, whatever its `max_length` says: with
/// 200 the bar fits its monitor with the media and the volume in view, where it would reserve
/// some 1700 px and take them out of sight.
#[test]
fn a_title_that_asks_for_200_letters_reserves_the_room_of_60_and_the_widgets_after_it_stay_in_view() {
    let toml = "[[bar]]\nname = \"main\"\nleft = [\"workspaces\"]\ncenter = [\"long\"]\n\
                right = [\"media\", \"volume\"]\n\n[widget.long]\ntype = \"window_title\"\nmax_length = 200\n";
    let mut world = World::start_with("ilha-larga-titulo-teto", (1280, 720), "1.0", toml);
    let measured = world.measure();
    eprintln!(
        "a title of 200 letters, with the ceiling: {}",
        measured.describe()
    );
    fits(&measured, 1280);
}

/// The wheel over a Widget that takes it, on a bar that does not fit, is the Widget's and does not
/// scroll the bar: the volume changes and every Widget stays where it was.
#[test]
fn the_wheel_over_the_volume_of_a_bar_that_does_not_fit_changes_the_volume_and_not_the_scroll() {
    use smithay::{
        backend::input::{Axis, AxisSource},
        input::pointer::AxisFrame,
    };
    // the volume alone is wider than the monitor
    let toml = "[[bar]]\nname = \"main\"\nleft = [\"volume\"]\nright = [\"weather\"]\n";
    let mut world = World::start_with("ilha-larga-roda-volume", (50, 400), "1.5", toml);
    let before = world.measure();
    eprintln!("50, volume: {}", before.describe());
    let (x, y, w, h) = before
        .widgets
        .iter()
        .find(|(name, _)| name == "Volume")
        .expect("the volume is on the bar")
        .1;
    let over = (
        f64::from(before.bar.loc.x + x.max(0) + 4),
        f64::from(before.bar.loc.y + y + h / 2),
    );
    let _ = w;
    let volume = |world: &World| world.sound.pactl(&["get-sink-volume", "saida"]);
    assert!(volume(&world).contains(" 65% "), "{}", volume(&world));
    let time = world.koema_comp.time();
    world.koema_comp.state.pointer_motion(over.into(), time);
    let frame = AxisFrame::new(time)
        .source(AxisSource::Wheel)
        .value(Axis::Vertical, -15.0)
        .v120(Axis::Vertical, -120);
    world.koema_comp.state.pointer_axis(frame);
    let deadline = Instant::now() + TIMEOUT;
    while !volume(&world).contains(" 70% ") {
        world.koema_comp.idle(&mut world.shell);
        assert!(
            Instant::now() < deadline,
            "the volume went up: {}",
            volume(&world)
        );
    }
    let after = world.measure();
    assert_eq!(
        before.widgets, after.widgets,
        "the bar did not scroll with the wheel over the volume"
    );
}

/// The Widgets of the factory's Ilha with `right` in its right Zona, on a monitor that holds them
/// all, in the bar's order.
fn everything_of(name: &str, right: &str) -> Vec<String> {
    let wide = measure(name, (3840, 2160), "1.0", right);
    wide.names().into_iter().map(str::to_owned).collect()
}

/// [`everything_of`] the four more; `name` is the test's own, for tests run side by side.
fn everything(name: &str) -> Vec<String> {
    everything_of(name, FOUR_MORE)
}

/// A bar that fits shows every Widget: the title of the song shrinks first, and nothing is hidden.
#[test]
fn a_bar_whose_widgets_fit_hides_none_of_them_even_with_the_title_shrunk() {
    let all = everything("ilha-larga-tudo-nada");
    let measured = measure("ilha-larga-nada-some", (1280, 720), "1.0", FOUR_MORE);
    eprintln!("1280, four more: {}", measured.describe());
    fits(&measured, 1280);
    assert_eq!(measured.names(), all, "{}", measured.describe());
}

/// The title of the song shrinks before any Widget is hidden, and never below its floor: the
/// width of a title of the bar that has nothing else but the song, on a monitor narrower than it.
#[test]
fn the_title_of_the_song_shrinks_before_a_widget_is_hidden_and_never_below_its_floor() {
    let count = everything("ilha-larga-tudo-piso").len();
    let whole = measure("ilha-larga-piso-inteiro", (3840, 2160), "1.0", FOUR_MORE)
        .song()
        .2;
    // the narrowest the title gets on a bar with nothing else: then it goes, the buttons left
    let alone = "[[bar]]\nname = \"main\"\nleft = [\"media\"]\n";
    let floor = {
        let mut world = World::start_with("ilha-larga-piso", (600, 400), "1.0", alone);
        let mut floor = world.measure().song().2;
        for width in (100..600).rev().step_by(10) {
            let now = narrowed(&mut world, width);
            if !now.names().contains(&SONG) {
                assert!(
                    now.names().contains(&"Pausar"),
                    "the buttons stay: {}",
                    now.describe()
                );
                break;
            }
            floor = now.song().2;
        }
        floor
    };
    eprintln!("the floor is {floor} px, the whole title {whole} px");
    assert!(
        floor * 10 < whole * 6,
        "the floor is well under the title: {floor} of {whole}"
    );
    let (mut shrunk_whole, mut hid) = (false, false);
    for width in (700..=1280).rev().step_by(60) {
        let measured = measure(
            &format!("ilha-larga-piso-{width}"),
            (width, 720),
            "1.0",
            FOUR_MORE,
        );
        let title = measured
            .widgets
            .iter()
            .find(|(name, _)| name == SONG)
            .map(|(_, at)| at.2);
        eprintln!(
            "{width}: title {title:?} of {whole}, {} Widgets",
            measured.names().len()
        );
        hid |= measured.names().len() < count;
        let Some(title) = title else { continue };
        assert!(
            title >= floor,
            "{width}: the title is {title}, under its floor of {floor}"
        );
        shrunk_whole |= measured.names().len() == count && title < whole;
    }
    assert!(shrunk_whole, "the title shrank with every Widget still shown");
    assert!(hid, "a Widget was hidden on a narrow enough monitor");
}

/// What the room hid comes back by itself once there is room, and the bar keeps still: the song's
/// player quitting leaves room for the Widget that was hidden.
#[test]
fn a_hidden_widget_comes_back_when_there_is_room_and_the_bar_does_not_flicker() {
    let mut world = World::start("ilha-larga-volta", (1024, 768), "1.5", FOUR_MORE);
    let before = world.measure();
    eprintln!("1024, text 1.5: {}", before.describe());
    assert!(
        !before.names().contains(&"Velocidade da rede"),
        "{}",
        before.describe()
    );
    // still: the check does not hide and show again
    for _ in 0..6 {
        world.koema_comp.idle(&mut world.shell);
        let now = world.measure();
        assert_eq!(now.names(), before.names(), "{}", now.describe());
    }
    world.player.quit();
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let now = world.measure();
        if now.names().contains(&"Velocidade da rede") {
            fits(&now, 1024);
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the speed of the network came back: {}",
            now.describe()
        );
    }
}

// ---- the order in which the Widgets leave ----

/// Puts the only monitor of `world` at `width` and waits for the bar to be still.
fn narrowed(world: &mut World, width: i32) -> Measured {
    let output = world.koema_comp.state.space.outputs().next().unwrap().clone();
    world.koema_comp.state.resize_output(&output, (width, 720).into());
    // longer than a few looks of the bar for room, which bring back one Widget each
    let until = Instant::now() + Duration::from_millis(900);
    while Instant::now() < until {
        world.koema_comp.idle(&mut world.shell);
    }
    world.measure()
}

/// What is missed least leaves first, wherever it stands on the bar: the Clima while the title of the
/// song is still whole, then the title by itself, the buttons of the media left, then the rest in turn;
/// and each comes back when there is room again.
#[test]
fn what_is_missed_least_leaves_the_bar_first_wherever_it_stands_and_comes_back() {
    // on the bar the other way round: the ones that stay longest are the last
    let toml = "[[bar]]\nname = \"main\"\nleft = [\"weather\", \"cpu_memory\", \"network_speed\", \"volume\"]\n\
                right = [\"media\", \"timer\", \"workspaces\"]\n";
    let mut world = World::start_with("ilha-larga-ordem", (1920, 720), "1.0", toml);
    let order = [
        "Clima",
        SONG,
        "Velocidade da rede",
        "Processador e memória",
        "Volume",
        "Pausar",
        "Timer",
    ];
    let all = narrowed(&mut world, 1920);
    let whole = all.song().2;
    for name in order {
        assert!(all.names().contains(&name), "{name}: {}", all.describe());
    }
    let mut left = 0;
    for width in (180..=900).rev().step_by(80) {
        // until the bar has answered the new width: a loaded machine takes longer than one look
        let deadline = Instant::now() + TIMEOUT;
        let (now, gone) = loop {
            let now = narrowed(&mut world, width);
            let names = now.names();
            let gone: Vec<&str> = order
                .iter()
                .copied()
                .filter(|name| !names.contains(name))
                .collect();
            // under 340 px not even what is left fits, and the bar scrolls to it
            let held = width < 340 || now.within(width) && now.cut().is_empty();
            if held && gone == order[..gone.len()] && names.contains(&"Área de Trabalho 1") {
                break (now, gone);
            }
            assert!(Instant::now() < deadline, "{width}: {gone:?}, {}", now.describe());
        };
        eprintln!("{width}: gone {gone:?}");
        if width >= 340 {
            fits(&now, width);
        }
        if gone.is_empty() {
            assert_eq!(
                now.song().2,
                whole,
                "{width}: the Clima leaves before the title is cut"
            );
        }
        left = left.max(gone.len());
    }
    assert!(
        left >= order.len() - 1,
        "the monitors were narrow enough: {left} left"
    );
    let back = narrowed(&mut world, 1920);
    let deadline = Instant::now() + TIMEOUT;
    let mut back = back;
    while back.names() != all.names() {
        assert!(Instant::now() < deadline, "all came back: {}", back.describe());
        back = narrowed(&mut world, 1920);
    }
}

/// With the lyrics in the title's place each verse changes what the title asks for: the Clima, which
/// leaves before the title is cut, is kept or not by the number of letters chosen for the lyrics, and
/// does not come and go with the verses.
#[test]
fn the_verses_in_the_title_do_not_take_the_weather_and_bring_it_back() {
    let toml = "[[bar]]\nname = \"main\"\nleft = [\"weather\"]\nright = [\"media\", \"volume\"]\n";
    let mut world = World::start_with("ilha-larga-versos", (1920, 720), "1.0", toml);
    std::fs::write(
        world.config.join("media.toml"),
        "lyrics = true\nlyrics_in_title = true\n",
    )
    .unwrap();
    let mut shown = Vec::new();
    for width in [500, 580, 660, 740, 820] {
        let [short, long] = ["sim", "um verso inventado bem mais comprido que o outro"].map(|verse| {
            sing(&mut world, verse);
            narrowed(&mut world, width).names().contains(&"Clima")
        });
        assert_eq!(
            short, long,
            "{width}: the Clima with the short verse and with the long one"
        );
        shown.push(short);
    }
    assert!(
        shown.contains(&true) && shown.contains(&false),
        "the widths reach the edge: {shown:?}"
    );
}

/// The player announces `verse` as the line sung now, and the Ilha shows it.
fn sing(world: &mut World, verse: &str) {
    announce(world, &format!("[00:00.00]{verse}"), verse);
}

/// The player announces `text` as its lyrics, and the Ilha shows `shows`.
fn announce(world: &mut World, text: &str, shows: &str) {
    use glib::variant::ToVariant;
    world.player.set(|state| {
        state
            .metadata
            .insert("mpris:length".to_owned(), 400_000_000i64.to_variant());
        state
            .metadata
            .insert("xesam:asText".to_owned(), text.to_variant());
    });
    let seen = &world.seen;
    world
        .koema_comp
        .run_until(&mut world.shell, "the words on the Ilha", |_, _| {
            island_window(&seen.screen(), "main", "headless-1")
                .says(shows)
                .then_some(())
        });
}

/// The weather and the media with the volume, and the lyrics in the title's place as `media` says.
fn verses_world(name: &str, media: &str) -> World {
    let toml = "[[bar]]\nname = \"main\"\nleft = [\"weather\"]\nright = [\"media\", \"volume\"]\n";
    let world = World::start_with(name, (1920, 720), "1.0", toml);
    std::fs::write(
        world.config.join("media.toml"),
        format!("lyrics = true\nlyrics_in_title = true\n{media}"),
    )
    .unwrap();
    world
}

/// Between two verses the song's name is back in the title: with a short limit and a long name the
/// room kept is the name's, and the Clima stays as it is.
#[test]
fn the_name_between_two_verses_does_not_take_the_weather_the_verses_leave() {
    let mut world = verses_world("ilha-larga-entre-versos", "lyrics_width = \"short\"\n");
    let mut shown = Vec::new();
    for width in [500, 540, 580, 620, 660, 700, 740, 780, 820] {
        sing(&mut world, "sim");
        let sung = narrowed(&mut world, width).names().contains(&"Clima");
        // the only line has not begun yet: the name is shown
        announce(&mut world, "[05:00.00]depois", SONG);
        let between = narrowed(&mut world, width).names().contains(&"Clima");
        assert_eq!(
            sung, between,
            "{width}: the Clima with a verse and between verses"
        );
        shown.push(sung);
    }
    assert!(
        shown.contains(&true) && shown.contains(&false),
        "the widths reach the edge: {shown:?}"
    );
}

/// The file's `[offset:]` moves the verses the player announces, both ways.
#[test]
fn the_offset_of_the_lyrics_moves_the_verse_the_ilha_shows() {
    let mut world = verses_world("ilha-larga-offset", "");
    let text = "[00:00.00]primeiro\n[05:00.00]segundo";
    announce(&mut world, &format!("[offset:+300000]\n{text}"), "segundo");
    announce(&mut world, &format!("[offset:-300000]\n{text}"), SONG);
}

/// A verse and its translation at one time: the Ilha shows the verse, the first in the file.
#[test]
fn of_a_verse_and_its_translation_the_ilha_shows_the_verse() {
    let mut world = verses_world("ilha-larga-traducao", "");
    announce(&mut world, "[00:00.00]verso\n[00:00.00]tradução", "verso");
}

/// Lyrics with no times never take the title's place, and no room is kept for them.
#[test]
fn lyrics_with_no_times_keep_no_room_in_the_title() {
    use glib::variant::ToVariant;
    let mut world = verses_world("ilha-larga-sem-tempos", "");
    world.player.set(|state| {
        state.metadata = song("Sol", &["Zé"], "Playing").metadata;
        state
            .metadata
            .insert("mpris:trackid".to_owned(), "/outra".to_variant());
    });
    let widths = [340, 380, 420, 460, 500, 540, 580, 620, 660];
    let weather = |world: &mut World| widths.map(|width| narrowed(world, width).names().contains(&"Clima"));
    let without = weather(&mut world);
    announce(&mut world, "uma letra sem tempos\noutra linha", "Sol – Zé");
    // the lyrics are read a moment after they are announced
    let until = Instant::now() + Duration::from_secs(3);
    while Instant::now() < until {
        world.koema_comp.idle(&mut world.shell);
    }
    assert_eq!(weather(&mut world), without, "at {widths:?}");
    assert!(
        without.contains(&true) && without.contains(&false),
        "the widths reach the edge: {without:?}"
    );
}

/// A title the room has hidden is tried again with the next song: a short name fits where the long one
/// did not.
#[test]
fn a_short_song_brings_back_the_title_the_long_one_lost() {
    use glib::variant::ToVariant;
    let toml = "[[bar]]\nname = \"main\"\nright = [\"media\", \"volume\"]\n";
    let mut world = World::start_with("ilha-larga-curta", (600, 400), "1.0", toml);
    let mut width = 600;
    while narrowed(&mut world, width).names().contains(&SONG) {
        width -= 10;
        assert!(width > 100, "the long title left");
    }
    world.player.set(|state| {
        state.metadata = song("Sol", &["Zé"], "Playing").metadata;
        state
            .metadata
            .insert("mpris:trackid".to_owned(), "/outra".to_variant());
    });
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let now = narrowed(&mut world, width);
        if now.names().contains(&"Sol – Zé") {
            fits(&now, width);
            break;
        }
        assert!(Instant::now() < deadline, "{width}: {}", now.describe());
    }
}

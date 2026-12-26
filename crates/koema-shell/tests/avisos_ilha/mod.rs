//! The Avisos that hang from the Ilha, against Koema Comp and the real shell: each is born from the
//! Widget of notifications (or from the middle of the Ilha), is stacked under it, goes back into
//! it, gives way to a Painel of the Ilha and keeps its time meanwhile; with no Ilha it stays in the
//! corner (the Aviso tests of `with_koema_comp.rs`, which have none, say how).
use super::*;

/// The gap between the Ilha and the Aviso, and between two Avisos.
const GAP: i32 = 8;
/// An Aviso's width, and the least it has under a narrow Ilha.
const WIDTH: i32 = 360;
const MIN_WIDTH: i32 = 280;
const KEY_ESC: u32 = 1;

/// An Aviso as Koema Comp has it, and where it hangs from.
#[derive(Debug, Clone)]
pub(crate) struct Hung {
    /// On its monitor.
    pub(crate) geometry: Rectangle<i32, Logical>,
    pub(crate) layer: Layer,
    pub(crate) keyboard: KeyboardInteractivity,
    /// Whether it asked for its Desfoque or its Vidro.
    pub(crate) glass: bool,
    /// Where the shell told Koema Comp it comes from, on the screen.
    pub(crate) origin: Option<Rectangle<i32, Logical>>,
    /// Whether it hangs from the top edge, which is how Koema Comp knows it is born from the Ilha.
    pub(crate) from_the_top: bool,
}

impl KoemaComp {
    /// The Avisos, each monitor's top to bottom.
    pub(crate) fn hung(&self) -> Vec<Hung> {
        let mut hung = Vec::new();
        for output in &self.outputs {
            let map = layer_map_for_output(output);
            let mut here: Vec<_> = map
                .layers()
                .filter(|layer| layer.namespace() == "koema-notification")
                .filter_map(|layer| {
                    Some(Hung {
                        geometry: map.layer_geometry(layer).filter(|g| !g.size.is_empty())?,
                        layer: layer.layer(),
                        keyboard: layer.cached_state().keyboard_interactivity,
                        glass: surface_blur(layer.wl_surface()).is_some()
                            || surface_glass(layer.wl_surface()).is_some(),
                        origin: self.state.panel_origin(layer.wl_surface()),
                        from_the_top: layer.cached_state().anchor.contains(Anchor::TOP),
                    })
                })
                .collect();
            here.sort_by_key(|aviso| aviso.geometry.loc.y);
            hung.extend(here);
        }
        hung
    }

    /// Once there are `count` Avisos, each with its glass and, if they hang from the top, its origin.
    pub(crate) fn hung_when(&self, count: usize) -> Option<Vec<Hung>> {
        let hung = self.hung();
        let ready = |aviso: &Hung| aviso.glass && (!aviso.from_the_top || aviso.origin.is_some());
        (hung.len() == count && hung.iter().all(ready)).then_some(hung)
    }
}

/// An app on `bus` sends a notification with `hints` besides its urgency, from a thread of its
/// own: Koema Comp's loop goes on while the shell answers. Its id comes from `join`.
pub(crate) fn notify_hinted(
    bus: &Bus,
    (replaces, summary): (u32, &'static str),
    timeout: i32,
    urgency: u8,
    transient: bool,
) -> thread::JoinHandle<u32> {
    use glib::variant::ToVariant;
    const NAME: &str = "org.freedesktop.Notifications";
    let app = bus.connect();
    thread::spawn(move || {
        let mut hints = std::collections::HashMap::from([("urgency", urgency.to_variant())]);
        if transient {
            hints.insert("transient", true.to_variant());
        }
        let no_actions: Vec<String> = Vec::new();
        let args = (
            "Teste", replaces, "", summary, "o corpo", no_actions, hints, timeout,
        );
        let answer = app.call_sync(
            Some(NAME),
            "/org/freedesktop/Notifications",
            NAME,
            "Notify",
            Some(&args.to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            10_000,
            None::<&gio::Cancellable>,
        );
        answer.unwrap().get::<(u32,)>().unwrap().0
    })
}

/// A notification with all a card shows: the app, the title, the body, its `actions` (each key,
/// then its label) and the `timeout`, from a thread of its own. Its id and its connection, which
/// it keeps while the buttons are to be there, come from `join`.
pub(crate) fn notify_card(
    bus: &Bus,
    (app, summary, body): (&'static str, &'static str, &'static str),
    actions: &'static [&'static str],
    timeout: i32,
) -> thread::JoinHandle<(u32, gio::DBusConnection)> {
    use glib::variant::ToVariant;
    const NAME: &str = "org.freedesktop.Notifications";
    let client = bus.connect();
    thread::spawn(move || {
        let hints = std::collections::HashMap::from([("urgency", 1u8.to_variant())]);
        let args = (app, 0u32, "", summary, body, actions.to_vec(), hints, timeout);
        let answer = client.call_sync(
            Some(NAME),
            "/org/freedesktop/Notifications",
            NAME,
            "Notify",
            Some(&args.to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            10_000,
            None::<&gio::Cancellable>,
        );
        // the app stays on the bus: one that left has no buttons to offer
        (answer.unwrap().get::<(u32,)>().unwrap().0, client)
    })
}

/// The app on `bus` closes its notification `id`.
pub(crate) fn close(bus: &Bus, id: u32) {
    use glib::variant::ToVariant;
    const NAME: &str = "org.freedesktop.Notifications";
    bus.connect()
        .call_sync(
            Some(NAME),
            "/org/freedesktop/Notifications",
            NAME,
            "CloseNotification",
            Some(&(id,).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            10_000,
            None::<&gio::Cancellable>,
        )
        .unwrap();
}

/// The scene of a test: Koema Comp with one monitor, the real shell with the Ilha `island_toml` says,
/// the service answering on a bus of its own, and the screen reader's eyes.
struct Scene {
    koema_comp: KoemaComp,
    shell: ShellSupervisor,
    bus: Bus,
    seen: Seen,
    runtime_dir: PathBuf,
}

impl Scene {
    fn start(name: &'static str, island_toml: &str, size: (i32, i32)) -> Self {
        Self::start_with(name, island_toml, size, 1)
    }

    /// [`Self::start`] for an Ilha with `bars` bars on the monitor.
    fn start_with(name: &'static str, island_toml: &str, size: (i32, i32), bars: usize) -> Self {
        let runtime_dir = runtime_dir(name);
        pin(&runtime_dir, &[]);
        island(&runtime_dir, island_toml);
        let bus = Bus::start(&format!("with-koema-comp-{name}"));
        let probe = bus.connect();
        let seen = Seen::start(name);
        let mut koema_comp = KoemaComp::new();
        koema_comp.add_monitor("1", size);
        let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
        koema_comp.run_until(&mut shell, "the bar, the Ilha and the service", |k, s| {
            k.bars_with_blur(s, 3)?;
            k.islands(s, bars)?;
            owner(&probe, "org.freedesktop.Notifications").map(|_| ())
        });
        Self {
            koema_comp,
            shell,
            bus,
            seen,
            runtime_dir,
        }
    }
}

/// An Aviso hangs under the Ilha, a gap below it, as wide as the least it gets under an Ilha this
/// narrow, centred under where it comes from; the next ones follow below it, the oldest nearest the
/// Ilha, none moving when another arrives; each comes from the same place, the Widget of
/// notifications once it is on the Ilha and the middle of the bar before that.
#[test]
fn an_aviso_hangs_under_the_ilha_born_from_its_widget_of_notifications_and_stacked_below() {
    let Scene {
        mut koema_comp,
        mut shell,
        bus,
        seen,
        runtime_dir: _,
    } = Scene::start(
        "avisos-ilha",
        "[[bar]]\nname = \"main\"\nleft = [\"clock\"]\nright = [\"notifications\"]\n",
        (1280, 720),
    );
    let bar = || island_window(&seen.screen(), "main", "headless-1");
    let ilha = koema_comp.islands(&shell, 1).unwrap()[0][0].geometry;
    let below = ilha.loc.y + ilha.size.h + GAP;

    // a passing one has no place in the Histórico: no Widget to be born from, the bar then
    let passing = notify_hinted(&bus, (0, "passageira"), 0, 1, true).join().unwrap();
    let hung = koema_comp.run_until(&mut shell, "the passing Aviso", |k, _| k.hung_when(1));
    let aviso = &hung[0];
    assert!(aviso.from_the_top, "{aviso:?}");
    assert_eq!(aviso.layer, Layer::Top, "behind a fullscreen window, as the bar");
    assert_eq!(
        aviso.keyboard,
        KeyboardInteractivity::None,
        "never with the keyboard"
    );
    assert_eq!(aviso.geometry.size.w, MIN_WIDTH);
    assert_eq!(aviso.geometry.loc.y, below, "a gap under the Ilha");
    assert_eq!(
        aviso.origin,
        Some(ilha),
        "it comes out of the Ilha when it has no Widget"
    );
    let middle = ilha.loc.x + ilha.size.w / 2;
    assert!(
        (aviso.geometry.loc.x + MIN_WIDTH / 2 - middle).abs() <= 1,
        "centred under the Ilha: {aviso:?} under {ilha:?}"
    );
    close(&bus, passing);
    koema_comp.run_until(&mut shell, "it goes back into the Ilha", |k, _| k.hung_when(0));

    // one that stays: the count Widget comes to the Ilha
    notify_hinted(&bus, (0, "um"), 0, 1, false).join().unwrap();
    koema_comp.run_until(&mut shell, "the first Aviso", |k, _| k.hung_when(1));
    let count = koema_comp.run_until(&mut shell, "the count on the Ilha", |_, _| {
        bar().find("button", "Notificações").cloned()
    });
    // the Painel the Widget opens tells where the Widget is
    seen.click(&count);
    let panel = koema_comp.run_until(&mut shell, "its Painel", |k, sh| {
        let panel = k.panel_with_the_keyboard(sh)?;
        panel.origin.map(|_| panel)
    });
    let widget = panel.origin.unwrap();
    koema_comp.run_until(&mut shell, "the Aviso gives way to the Painel", |k, _| {
        k.hung_when(0)
    });
    koema_comp.type_key(KEY_ESC);
    koema_comp.run_until(&mut shell, "the Painel closed", |k, sh| k.no_panel(sh, None));

    // it comes back, and a second one, born from the Widget, hangs below it
    koema_comp.run_until(&mut shell, "the first Aviso back", |k, _| k.hung_when(1));
    notify_hinted(&bus, (0, "dois"), 0, 1, false).join().unwrap();
    let hung = koema_comp.run_until(&mut shell, "two Avisos", |k, _| k.hung_when(2));
    assert_eq!(hung[0].geometry.loc.y, below);
    assert_eq!(
        hung[1].geometry.loc.y,
        hung[0].geometry.loc.y + hung[0].geometry.size.h + GAP,
        "stacked downwards, the oldest nearest the Ilha"
    );
    assert_eq!(
        hung[1].origin,
        Some(widget),
        "born from the Widget of notifications"
    );
    assert_eq!(hung[0].geometry.loc.x, hung[1].geometry.loc.x, "one column");
    // an Ilha as narrow as this one is narrower than the least an Aviso gets: it is centred under it
    assert!(
        (hung[1].geometry.loc.x + MIN_WIDTH / 2 - middle).abs() <= 1,
        "{:?} under {ilha:?}",
        hung[1]
    );

    // three at most, and the one that arrives does not move the ones there
    let (first, second) = (hung[0].geometry, hung[1].geometry);
    notify_hinted(&bus, (0, "três"), 600_000, 1, false)
        .join()
        .unwrap();
    let hung = koema_comp.run_until(&mut shell, "three Avisos", |k, _| k.hung_when(3));
    // they keep their places down the screen (across, they follow the Ilha, which may grow a pixel)
    for (now, before) in [(hung[0].geometry, first), (hung[1].geometry, second)] {
        assert_eq!((now.loc.y, now.size), (before.loc.y, before.size));
        assert!((now.loc.x - before.loc.x).abs() <= 2, "{now:?} after {before:?}");
    }
    notify_hinted(&bus, (0, "quatro"), 0, 1, false).join().unwrap();
    koema_comp.idle(&mut shell);
    assert_eq!(koema_comp.hung().len(), 3, "the fourth waits");
}

/// A Painel of the Ilha open takes the Avisos of its monitor back into the Ilha and holds their
/// time; the one that arrives meanwhile waits, and when the Painel closes they come out again with
/// the time they had left.
#[test]
fn a_painel_of_the_ilha_takes_the_avisos_in_and_holds_their_time_until_it_closes() {
    let Scene {
        mut koema_comp,
        mut shell,
        bus,
        seen,
        runtime_dir: _,
    } = Scene::start(
        "avisos-ilha-painel",
        "[[bar]]\nname = \"main\"\nleft = [\"clock\"]\nright = [\"notifications\"]\n",
        (1280, 720),
    );
    let bar = || island_window(&seen.screen(), "main", "headless-1");
    notify_hinted(&bus, (0, "base"), 0, 1, false).join().unwrap();
    koema_comp.run_until(&mut shell, "the Aviso", |k, _| k.hung_when(1));
    let count = koema_comp.run_until(&mut shell, "the count on the Ilha", |_, _| {
        bar().find("button", "Notificações").cloned()
    });
    seen.click(&count);
    koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
    koema_comp.run_until(&mut shell, "the Aviso in the Ilha", |k, _| k.hung_when(0));

    // one of 700 ms arrives with the Painel open, and the Painel stays open long past its time
    notify_hinted(&bus, (0, "curta"), 700, 1, false).join().unwrap();
    let until = Instant::now() + Duration::from_millis(2500);
    while Instant::now() < until {
        koema_comp.turn(&mut shell);
        assert_eq!(koema_comp.hung().len(), 0, "nothing shows over the Painel");
        thread::sleep(Duration::from_millis(5));
    }
    // closed: both are there, the one that waited with all its time
    koema_comp.type_key(KEY_ESC);
    koema_comp.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
    koema_comp.run_until(&mut shell, "both Avisos back", |k, _| k.hung_when(2));
    // and it goes by itself after its time, the other stays
    koema_comp.run_until(&mut shell, "the short one gone", |k, _| k.hung_when(1));
}

/// The pointer over an Aviso that hangs from the Ilha holds its time, a replaced one included, and
/// it goes after its time once the pointer leaves; it never goes back into the Ilha under the
/// pointer.
#[test]
fn the_pointer_over_an_aviso_under_the_ilha_holds_it_and_a_replaced_one_is_let_go_with_it() {
    let Scene {
        mut koema_comp,
        mut shell,
        bus,
        seen: _seen,
        runtime_dir: _,
    } = Scene::start(
        "avisos-ilha-ponteiro",
        "[[bar]]\nname = \"main\"\nleft = [\"clock\"]\nright = [\"notifications\"]\n",
        (1280, 720),
    );
    let away = (100.0, 600.0);
    let move_to = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor, (x, y): (f64, f64)| {
        let time = koema_comp.time();
        koema_comp.state.pointer_motion((x, y).into(), time);
        koema_comp.idle(shell);
    };
    let centre = |aviso: &Hung| {
        let Rectangle { loc, size } = aviso.geometry;
        (f64::from(loc.x + size.w / 2), f64::from(loc.y + size.h / 2))
    };
    move_to(&mut koema_comp, &mut shell, away);

    // held: past its time, with the pointer on it
    let id = notify_hinted(&bus, (0, "segura"), 800, 1, false).join().unwrap();
    let hung = koema_comp.run_until(&mut shell, "the Aviso", |k, _| k.hung_when(1));
    move_to(&mut koema_comp, &mut shell, centre(&hung[0]));
    koema_comp.pause(&mut shell, 2000);
    assert_eq!(
        koema_comp.hung().len(),
        1,
        "held under the pointer, past its time"
    );
    // replaced while the pointer is on it: the hold goes on, and goes with the pointer
    notify_hinted(&bus, (id, "segura, de novo"), 800, 1, false)
        .join()
        .unwrap();
    koema_comp.pause(&mut shell, 2000);
    assert_eq!(koema_comp.hung().len(), 1, "still held after the replacement");
    move_to(&mut koema_comp, &mut shell, away);
    koema_comp.run_until(&mut shell, "it goes once the pointer left", |k, _| k.hung_when(0));
}

/// The Ilha goes and comes back while an Aviso is on screen: with no bar the Aviso is in the
/// corner, as it was before the Ilha held it, and under the Ilha again when the bar is back. The
/// pointer was on its first surface: it goes after its time all the same, on the new one.
#[test]
fn the_aviso_follows_the_ilha_going_and_coming_and_still_goes_after_its_time() {
    const TOML: &str = "[[bar]]\nname = \"main\"\nleft = [\"clock\"]\nright = [\"notifications\"]\n";
    let size = (1280, 720);
    let Scene {
        mut koema_comp,
        mut shell,
        bus,
        seen: _seen,
        runtime_dir,
    } = Scene::start("avisos-ilha-vai-e-vem", TOML, size);
    let away = (100.0, 400.0);
    let time = koema_comp.time();
    koema_comp.state.pointer_motion(away.into(), time);

    // under the Ilha, held by the pointer, which is on it
    let id = notify_hinted(&bus, (0, "vai e vem"), 1500, 1, false)
        .join()
        .unwrap();
    let hung = koema_comp.run_until(&mut shell, "the Aviso", |k, _| k.hung_when(1));
    assert!(hung[0].from_the_top);
    let Rectangle { loc, size: aviso } = hung[0].geometry;
    let time = koema_comp.time();
    koema_comp.state.pointer_motion(
        (f64::from(loc.x + aviso.w / 2), f64::from(loc.y + aviso.h / 2)).into(),
        time,
    );
    koema_comp.idle(&mut shell);

    // held past the 1500 ms it asked for: the pointer is really holding it
    koema_comp.pause(&mut shell, 2200);
    assert_eq!(koema_comp.hung().len(), 1, "held under the pointer past its time");
    // no Ilha: in the corner, above the bar, and the pointer is not on it any more
    island(&runtime_dir, "bar = []\n");
    let hung = koema_comp.run_until(&mut shell, "the Aviso in the corner", |k, _| {
        k.hung_when(1).filter(|hung| !hung[0].from_the_top)
    });
    let Rectangle { loc, size: aviso } = hung[0].geometry;
    assert_eq!(
        (aviso.w, loc.x + aviso.w, loc.y + aviso.h),
        (WIDTH, size.0 - GAP, size.1 - 52 - GAP),
        "in the corner, above the Barra de Tarefas"
    );
    assert_eq!(hung[0].origin, None, "it comes from nowhere");
    // moved away from the old place the pointer is still on, and gone after its time
    koema_comp.run_until(&mut shell, "it goes after its time", |k, _| k.hung_when(0));

    // the Ilha is back: an Aviso that stays hangs from it again
    island(&runtime_dir, TOML);
    koema_comp.run_until(&mut shell, "the Ilha", |k, s| k.islands(s, 1));
    notify_hinted(&bus, (id, "fica"), 0, 1, false).join().unwrap();
    let hung = koema_comp.run_until(&mut shell, "the Aviso under the Ilha", |k, _| k.hung_when(1));
    assert!(hung[0].from_the_top);
}

/// With no bar of the Ilha that draws, the Avisos are in the corner, as before the Ilha held
/// them; the bar that has something to show again, they hang from it. A bar with nothing to show
/// is transparent: not an Ilha to hang from.
#[test]
fn a_bar_with_nothing_to_show_is_no_ilha_and_the_avisos_stay_in_the_corner_until_it_has() {
    let size = (1280, 720);
    let Scene {
        mut koema_comp,
        mut shell,
        bus,
        seen: _seen,
        runtime_dir: _,
    } = Scene::start(
        "avisos-ilha-vazia",
        "[[bar]]\nname = \"main\"\nright = [\"notifications\"]\n",
        size,
    );
    // a passing one is no entry of the Histórico: the count has nothing to show, the bar is empty
    notify_hinted(&bus, (0, "passageira"), 0, 1, true).join().unwrap();
    let hung = koema_comp.run_until(&mut shell, "the Aviso in the corner", |k, _| k.hung_when(1));
    let Rectangle { loc, size: aviso } = hung[0].geometry;
    assert!(!hung[0].from_the_top, "{:?}", hung[0]);
    assert_eq!(hung[0].origin, None);
    assert_eq!(
        (loc.x + aviso.w, loc.y + aviso.h),
        (size.0 - GAP, size.1 - 52 - GAP)
    );
    // one that stays: the count has something to show, and the Avisos go under the Ilha
    notify_hinted(&bus, (0, "fica"), 0, 1, false).join().unwrap();
    let hung = koema_comp.run_until(&mut shell, "both under the Ilha", |k, _| {
        k.hung_when(2)
            .filter(|hung| hung.iter().all(|aviso| aviso.from_the_top))
    });
    assert!(hung.iter().all(|aviso| aviso.layer == Layer::Top));
}

/// An urgent Aviso over a window in tela cheia has no Ilha to hang from, which is behind the
/// window: it is in the corner, over the window, as it always was; out of tela cheia it hangs from
/// the Ilha again.
#[test]
fn an_urgent_aviso_over_a_window_in_tela_cheia_is_in_the_corner_and_goes_back_under_the_ilha() {
    let size = (1280, 720);
    let Scene {
        mut koema_comp,
        mut shell,
        bus,
        seen: _seen,
        runtime_dir: _,
    } = Scene::start(
        "avisos-ilha-tela-cheia",
        "[[bar]]\nname = \"main\"\nleft = [\"clock\"]\nright = [\"notifications\"]\n",
        size,
    );
    let mut app = TestWindow::open(&mut koema_comp, &mut shell, "org.koemaos.Filme", "Filme");
    notify_hinted(&bus, (0, "urgente"), 0, 2, false).join().unwrap();
    let hung = koema_comp.run_until(&mut shell, "the urgent Aviso", |k, _| k.hung_when(1));
    assert!(hung[0].from_the_top, "under the Ilha: {:?}", hung[0]);
    app.toplevel.set_fullscreen(None);
    app.sync(&mut koema_comp, &mut shell);
    let hung = koema_comp.run_until(&mut shell, "the Aviso over the window", |k, _| {
        k.hung_when(1)
            .filter(|hung| hung[0].layer == Layer::Overlay && !hung[0].from_the_top)
    });
    let Rectangle { loc, size: aviso } = hung[0].geometry;
    assert_eq!(
        (loc.x + aviso.w, loc.y + aviso.h),
        (size.0 - GAP, size.1 - 52 - GAP)
    );
    app.toplevel.unset_fullscreen();
    app.sync(&mut koema_comp, &mut shell);
    koema_comp.run_until(&mut shell, "the Aviso under the Ilha again", |k, _| {
        k.hung_when(1)
            .filter(|hung| hung[0].layer == Layer::Top && hung[0].from_the_top)
    });
}

/// Under an Ilha wider than the Aviso, the Aviso is a tab of it: it hangs under the Widget of
/// notifications and never past the ends of the bar, so with that Widget at the right end the
/// Aviso ends where the Ilha ends.
#[test]
fn under_a_wide_ilha_the_aviso_stays_within_it_with_its_widget_at_the_end() {
    let Scene {
        mut koema_comp,
        mut shell,
        bus,
        seen,
        runtime_dir: _,
    } = Scene::start(
        "avisos-ilha-larga",
        "[[bar]]\nname = \"main\"\nleft = [\"workspaces\", \"clock\", \"calendar\", \"volume\"]\n\
         center = [\"quick_settings\", \"bluetooth\", \"network\"]\nright = [\"do_not_disturb\", \"notifications\"]\n",
        (1280, 720),
    );
    let bar = || island_window(&seen.screen(), "main", "headless-1");
    let ilha = koema_comp.islands(&shell, 1).unwrap()[0][0].geometry;
    notify_hinted(&bus, (0, "um"), 0, 1, false).join().unwrap();
    koema_comp.run_until(&mut shell, "the first Aviso", |k, _| k.hung_when(1));
    koema_comp.run_until(&mut shell, "the count on the Ilha", |_, _| {
        bar().find("button", "Notificações").cloned()
    });
    // the Ilha grew with the count, and is still wider than the Aviso
    let ilha_now = koema_comp.run_until(&mut shell, "the Ilha with the count", |k, s| {
        let now = k.islands(s, 1)?[0][0].geometry;
        (now != ilha).then_some(now)
    });
    assert!(ilha_now.size.w > WIDTH + 40, "{ilha:?} {ilha_now:?}");
    notify_hinted(&bus, (0, "dois"), 0, 1, false).join().unwrap();
    let hung = koema_comp.run_until(&mut shell, "two Avisos", |k, _| k.hung_when(2));
    for aviso in &hung {
        assert_eq!(
            aviso.geometry.loc.x + WIDTH,
            ilha_now.loc.x + ilha_now.size.w,
            "ends where the Ilha ends: {aviso:?} under {ilha_now:?}"
        );
        assert!(aviso.geometry.loc.x >= ilha_now.loc.x);
    }
}

/// The Ilha changes its width while an Aviso hangs from it (a Widget comes, a number gets a digit
/// more): the Aviso follows, and still ends where the Ilha ends.
#[test]
fn an_aviso_follows_the_ilha_when_it_changes_its_width() {
    const FEW: &str = "[[bar]]\nname = \"main\"\nleft = [\"workspaces\", \"clock\", \"calendar\", \"volume\"]\n\
         center = [\"quick_settings\", \"bluetooth\", \"network\"]\nright = [\"do_not_disturb\", \"notifications\"]\n";
    const MORE: &str = "[[bar]]\nname = \"main\"\nleft = [\"workspaces\", \"clock\", \"calendar\", \"volume\", \"tiling\"]\n\
         center = [\"quick_settings\", \"bluetooth\", \"network\"]\nright = [\"do_not_disturb\", \"notifications\"]\n";
    let Scene {
        mut koema_comp,
        mut shell,
        bus,
        seen: _seen,
        runtime_dir,
    } = Scene::start("avisos-ilha-muda", FEW, (1280, 720));
    notify_hinted(&bus, (0, "um"), 0, 1, false).join().unwrap();
    koema_comp.run_until(&mut shell, "the first Aviso", |k, _| k.hung_when(1));
    notify_hinted(&bus, (0, "dois"), 0, 1, false).join().unwrap();
    let ends_with_the_ilha = |k: &KoemaComp, s: &ShellSupervisor| {
        let ilha = k.islands(s, 1)?[0][0].geometry;
        let hung = k.hung_when(2)?;
        hung.iter()
            .all(|aviso| aviso.geometry.loc.x + WIDTH == ilha.loc.x + ilha.size.w)
            .then_some(ilha)
    };
    let before = koema_comp.run_until(&mut shell, "the Avisos under the Ilha", ends_with_the_ilha);
    // at rest, and away from the turn of the minute: the clock's new text would draw the bar
    // again, which hides a Widget that waits for something else to happen
    while std::time::UNIX_EPOCH.elapsed().unwrap().as_secs() % 60 > 45 {
        koema_comp.pause(&mut shell, 1000);
    }
    // the pause does not prove the Shell idle: a stray event could pass it, never fail it
    koema_comp.pause(&mut shell, 1000);
    island(&runtime_dir, MORE);
    let saved = std::time::Instant::now();
    let after = koema_comp.run_until(&mut shell, "the Ilha wider, the Avisos at its end", |k, s| {
        let ilha = ends_with_the_ilha(k, s)?;
        (ilha != before).then_some(ilha)
    });
    assert!(saved.elapsed().as_secs() < 10, "{:?}", saved.elapsed());
    assert!(after.size.w > before.size.w, "{before:?} {after:?}");
}

/// Under an Ilha narrower than the Aviso it has the Ilha's width, but never less than its minimum
/// (then it is centred on the Ilha and wider than it), all the Avisos of the stack alike; when the
/// Ilha grows while they hang, they grow with it up to their own width.
#[test]
fn under_a_narrow_ilha_the_aviso_is_as_wide_as_the_ilha_with_a_minimum_and_follows_it() {
    const NARROW: &str = "[[bar]]\nname = \"main\"\nleft = [\"clock\"]\nright = [\"notifications\"]\n";
    const MIDDLE: &str = "[[bar]]\nname = \"main\"\nleft = [\"clock\", \"calendar\", \"volume\"]\n\
         right = [\"notifications\"]\n";
    const WIDE: &str = "[[bar]]\nname = \"main\"\nleft = [\"workspaces\", \"clock\", \"calendar\", \"volume\", \"tiling\"]\n\
         center = [\"quick_settings\", \"bluetooth\", \"network\"]\nright = [\"do_not_disturb\", \"notifications\"]\n";
    let Scene {
        mut koema_comp,
        mut shell,
        bus,
        seen: _seen,
        runtime_dir,
    } = Scene::start("avisos-ilha-estreita", NARROW, (1280, 720));
    notify_hinted(&bus, (0, "um"), 0, 1, false).join().unwrap();
    notify_hinted(&bus, (0, "dois"), 0, 1, false).join().unwrap();
    // every Aviso is `width` wide: the Ilha's, between the minimum and its own width
    let as_wide_as = |k: &KoemaComp, s: &ShellSupervisor| {
        let ilha = k.islands(s, 1)?[0][0].geometry;
        let hung = k.hung_when(2)?;
        let width = ilha.size.w.clamp(MIN_WIDTH, WIDTH);
        let right = hung.iter().all(|aviso| aviso.geometry.size.w == width);
        // centred on the Ilha when it is narrower than the Aviso, as a tab of it when not
        let placed = hung.iter().all(|aviso| match ilha.size.w < width {
            true => (aviso.geometry.loc.x + width / 2 - (ilha.loc.x + ilha.size.w / 2)).abs() <= 1,
            false => {
                aviso.geometry.loc.x >= ilha.loc.x && aviso.geometry.loc.x + width <= ilha.loc.x + ilha.size.w
            }
        });
        (right && placed).then_some((ilha, width))
    };
    let (narrow, width) =
        koema_comp.run_until(&mut shell, "the Avisos as wide as the narrow Ilha", as_wide_as);
    assert!(narrow.size.w < MIN_WIDTH, "{narrow:?} is a narrow Ilha");
    assert_eq!(width, MIN_WIDTH, "the minimum wins");
    // an Ilha between the minimum and the Aviso's width: the Aviso is exactly as wide
    island(&runtime_dir, MIDDLE);
    let (middle, width) =
        koema_comp.run_until(&mut shell, "the Avisos as wide as the middle Ilha", |k, s| {
            let (ilha, width) = as_wide_as(k, s)?;
            (ilha != narrow).then_some((ilha, width))
        });
    assert!(middle.size.w > MIN_WIDTH && middle.size.w < WIDTH, "{middle:?}");
    assert_eq!(width, middle.size.w);
    // a wide Ilha: the Aviso is back at its own width
    island(&runtime_dir, WIDE);
    let (_, width) = koema_comp.run_until(&mut shell, "the Avisos at their own width", |k, s| {
        let (ilha, width) = as_wide_as(k, s)?;
        (ilha != middle).then_some((ilha, width))
    });
    assert_eq!(width, WIDTH);
}

/// The first Notificação after the session starts, with the Histórico empty: the Widget of
/// notifications comes to the Ilha with it, and the Aviso is born from the Widget where it ends
/// up, not from the whole bar, and never slides to find its place afterwards.
#[test]
fn the_first_aviso_after_login_is_born_from_the_widget_that_comes_with_it() {
    let Scene {
        mut koema_comp,
        mut shell,
        bus,
        seen,
        runtime_dir: _,
    } = Scene::start(
        "avisos-ilha-primeiro",
        "[[bar]]\nname = \"main\"\nleft = [\"clock\"]\nright = [\"notifications\"]\n",
        (1280, 720),
    );
    let bar = || island_window(&seen.screen(), "main", "headless-1");
    notify_hinted(&bus, (0, "primeira"), 0, 1, false).join().unwrap();
    let hung = koema_comp.run_until(&mut shell, "the first Aviso", |k, _| k.hung_when(1));
    let (born_from, at) = (hung[0].origin.unwrap(), hung[0].geometry);
    // it does not slide: still where it was a moment later
    koema_comp.pause(&mut shell, 800);
    assert_eq!(
        koema_comp.hung()[0].geometry,
        at,
        "the first Aviso moved after it was born"
    );
    // the Widget is where the Aviso was born from
    let count = koema_comp.run_until(&mut shell, "the count", |_, _| {
        bar().find("button", "Notificações").cloned()
    });
    seen.click(&count);
    let panel = koema_comp.run_until(&mut shell, "its Painel", |k, s| {
        let panel = k.panel_with_the_keyboard(s)?;
        panel.origin.map(|_| panel)
    });
    assert_eq!(
        panel.origin,
        Some(born_from),
        "born from the Widget, not from the bar"
    );
}

/// What a screen reader hears of the Avisos does not change with where they hang: each
/// Notificação is said once, as it comes, also when a Painel of the Ilha is open and it has no
/// surface yet, and not again when the Painel closes and the Avisos come back out of the Ilha.
#[test]
fn each_notificacao_is_said_once_whether_it_hangs_from_the_ilha_or_waits_for_a_painel() {
    let Scene {
        mut koema_comp,
        mut shell,
        bus,
        seen,
        runtime_dir: _,
    } = Scene::start(
        "avisos-ilha-fala",
        "[[bar]]\nname = \"main\"\nleft = [\"clock\"]\nright = [\"notifications\"]\n",
        (1280, 720),
    );
    let probe = bus.connect();
    let (heard, stop, orca) = crate::fake_orca(bus.address.clone());
    koema_comp.run_until(&mut shell, "Orca answering", |_, _| {
        owner(&probe, crate::ORCA_SERVICE).map(|_| ())
    });
    let said = |text: &str| {
        heard
            .lock()
            .unwrap()
            .iter()
            .filter(|line| line.contains(text))
            .count()
    };
    let bar = || island_window(&seen.screen(), "main", "headless-1");
    notify_hinted(&bus, (0, "primeira"), 0, 1, false).join().unwrap();
    koema_comp.run_until(&mut shell, "the first Aviso", |k, _| k.hung_when(1));
    koema_comp.run_until(&mut shell, "it said", |_, _| {
        (said("primeira") == 1).then_some(())
    });
    // a Painel open takes the Aviso in; the one that comes meanwhile is said all the same
    let count = koema_comp.run_until(&mut shell, "the count", |_, _| {
        bar().find("button", "Notificações").cloned()
    });
    seen.click(&count);
    koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
    koema_comp.run_until(&mut shell, "the Aviso in", |k, _| k.hung_when(0));
    notify_hinted(&bus, (0, "segunda"), 0, 1, false).join().unwrap();
    koema_comp.run_until(&mut shell, "it said, with no surface", |_, _| {
        (said("segunda") == 1).then_some(())
    });
    // the Painel closes: both come out, and nothing is said again
    koema_comp.type_key(KEY_ESC);
    koema_comp.run_until(&mut shell, "both out", |k, _| k.hung_when(2));
    koema_comp.pause(&mut shell, 500);
    let heard_all = heard.lock().unwrap().clone();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    orca.join().unwrap();
    assert_eq!(heard_all.len(), 2, "{heard_all:?}");
    assert!(
        heard_all[0].contains("primeira") && heard_all[1].contains("segunda"),
        "{heard_all:?}"
    );
}

/// An urgent Aviso gives way to a Painel of the Ilha too, like the others: it is not lost (it
/// stays until it is dismissed, and nothing of it is spent while it waits), and it comes out when
/// the Painel closes. Pinned here: the other way (the urgent one in the corner meanwhile) is the
/// owner's to choose.
#[test]
fn an_urgent_aviso_waits_for_the_painel_of_the_ilha_like_the_others_and_stays_when_it_comes() {
    let Scene {
        mut koema_comp,
        mut shell,
        bus,
        seen,
        runtime_dir: _,
    } = Scene::start(
        "avisos-ilha-urgente",
        "[[bar]]\nname = \"main\"\nleft = [\"clock\"]\nright = [\"notifications\"]\n",
        (1280, 720),
    );
    let bar = || island_window(&seen.screen(), "main", "headless-1");
    notify_hinted(&bus, (0, "base"), 0, 1, false).join().unwrap();
    koema_comp.run_until(&mut shell, "the Aviso", |k, _| k.hung_when(1));
    let count = koema_comp.run_until(&mut shell, "the count", |_, _| {
        bar().find("button", "Notificações").cloned()
    });
    seen.click(&count);
    koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
    koema_comp.run_until(&mut shell, "the Aviso in", |k, _| k.hung_when(0));
    notify_hinted(&bus, (0, "urgente"), 100, 2, false).join().unwrap();
    koema_comp.pause(&mut shell, 1500);
    assert_eq!(
        koema_comp.hung().len(),
        0,
        "nothing shows over the Painel, the urgent one neither"
    );
    koema_comp.type_key(KEY_ESC);
    koema_comp.run_until(&mut shell, "both out", |k, _| k.hung_when(2));
    // the urgent one stays past the 100 ms it asked for, as an urgent one does
    koema_comp.pause(&mut shell, 800);
    assert_eq!(koema_comp.hung().len(), 2);
}

/// Two bars of the Ilha on the monitor: the Avisos hang under the last one, so that none is
/// covered, and are born from the Widget of notifications wherever it is (here in the second
/// bar), else from the bar nearest them.
#[test]
fn with_two_bars_the_avisos_hang_under_the_last_and_come_from_the_widget_or_from_it() {
    let Scene {
        mut koema_comp,
        mut shell,
        bus,
        seen,
        runtime_dir: _,
    } = Scene::start_with(
        "avisos-ilha-duas",
        "[[bar]]\nname = \"main\"\nleft = [\"clock\"]\n\n[[bar]]\nname = \"second\"\nright = [\"notifications\", \"do_not_disturb\"]\n",
        (1280, 720),
        2,
    );
    let bars = koema_comp.islands(&shell, 2).unwrap().remove(0);
    let (first, last) = (bars[0].geometry, bars[1].geometry);
    assert!(last.loc.y > first.loc.y, "the second bar is the lower");
    // a passing one: nothing to count, so it comes from the bar nearest it, the second
    notify_hinted(&bus, (0, "passageira"), 0, 1, true).join().unwrap();
    let hung = koema_comp.run_until(&mut shell, "the passing Aviso", |k, _| k.hung_when(1));
    assert_eq!(
        hung[0].geometry.loc.y,
        last.loc.y + last.size.h + GAP,
        "under the last bar"
    );
    assert_eq!(hung[0].origin, Some(last), "from the bar nearest it");
    // one that stays: the Widget comes to the second bar, and the Avisos are born from it
    notify_hinted(&bus, (0, "um"), 0, 1, false).join().unwrap();
    let bar = || island_window(&seen.screen(), "second", "headless-1");
    let count = koema_comp.run_until(&mut shell, "the count", |_, _| {
        bar().find("button", "Notificações").cloned()
    });
    seen.click(&count);
    let panel = koema_comp.run_until(&mut shell, "its Painel", |k, s| {
        let panel = k.panel_with_the_keyboard(s)?;
        panel.origin.map(|_| panel)
    });
    let widget = panel.origin.unwrap();
    koema_comp.type_key(KEY_ESC);
    koema_comp.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
    koema_comp.run_until(&mut shell, "both Avisos", |k, _| k.hung_when(2));
    notify_hinted(&bus, (0, "dois"), 0, 1, false).join().unwrap();
    let hung = koema_comp.run_until(&mut shell, "the new Aviso", |k, _| {
        k.hung_when(3)
            .filter(|hung| hung.iter().any(|aviso| aviso.origin == Some(widget)))
    });
    assert!(
        hung.iter()
            .all(|aviso| aviso.geometry.loc.y > last.loc.y + last.size.h),
        "none over a bar of the Ilha: {hung:?}"
    );
}

/// With the Ilha on one monitor only, the Avisos of the other are in its corner, as they always
/// were, and those of the first hang from the Ilha: each follows the monitor the user is on.
#[test]
fn on_the_monitor_without_the_ilha_the_aviso_is_in_the_corner_and_on_the_other_it_hangs() {
    let runtime_dir = runtime_dir("avisos-ilha-dois-monitores");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nmonitors = [{ connector = \"headless-1\" }]\nleft = [\"clock\"]\nright = [\"notifications\"]\n",
    );
    let bus = Bus::start("with-koema-comp-avisos-ilha-dois-monitores");
    let probe = bus.connect();
    let seen = Seen::start("avisos-ilha-dois-monitores");
    let mut koema_comp = KoemaComp::new();
    let (left, right) = ((1280, 720), (1024, 768));
    // monitors that give no serial, as the file names them by their connectors
    koema_comp.add_monitor_as("headless-1", ["Koema", "Headless", ""], left);
    koema_comp.add_monitor_as("headless-2", ["Koema", "Headless", ""], right);
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    koema_comp.run_until(
        &mut shell,
        "the bars, the Ilha on the first, and the service",
        |k, s| {
            k.bars_with_blur(s, 3)?;
            let counts = [1, 0];
            k.islands_each(s, &counts)?;
            owner(&probe, "org.freedesktop.Notifications").map(|_| ())
        },
    );
    let point = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor, at: (f64, f64)| {
        let time = koema_comp.time();
        koema_comp.state.pointer_motion(at.into(), time);
        koema_comp.idle(shell);
    };
    // the pointer on the monitor without the Ilha: the corner
    point(&mut koema_comp, &mut shell, (f64::from(left.0) + 100.0, 100.0));
    let id = notify_hinted(&bus, (0, "sem Ilha"), 0, 1, false).join().unwrap();
    let hung = koema_comp.run_until(&mut shell, "the Aviso on the second monitor", |k, _| {
        k.hung_when(1)
    });
    assert!(!hung[0].from_the_top && hung[0].origin.is_none(), "{:?}", hung[0]);
    let Rectangle { loc, size } = hung[0].geometry;
    assert_eq!(
        (loc.x + size.w, loc.y + size.h),
        (right.0 - GAP, right.1 - 52 - GAP)
    );
    close(&bus, id);
    koema_comp.run_until(&mut shell, "it goes", |k, _| k.hung_when(0));
    // the pointer on the monitor with it: it hangs from the Ilha
    point(&mut koema_comp, &mut shell, (100.0, 100.0));
    notify_hinted(&bus, (0, "com Ilha"), 0, 1, false).join().unwrap();
    let hung = koema_comp.run_until(&mut shell, "the Aviso on the first monitor", |k, _| {
        k.hung_when(1)
    });
    assert!(hung[0].from_the_top, "{:?}", hung[0]);
    assert!(
        hung[0].geometry.loc.x + hung[0].geometry.size.w <= left.0,
        "{:?}",
        hung[0]
    );
}

/// An Aviso with an icon gives its text the room left of it: a body that fits there is on one line,
/// as on a card without an icon. A body with a line break of its own has two, as the printing
/// Aviso's, the job's name and then the printer's.
#[test]
fn an_aviso_with_an_icon_wraps_its_body_where_one_without_it_would() {
    use glib::variant::ToVariant;
    const NAME: &str = "org.freedesktop.Notifications";
    let Scene {
        mut koema_comp,
        mut shell,
        bus,
        seen: _seen,
        runtime_dir: _,
    } = Scene::start(
        "avisos-ilha-icone",
        "[[bar]]\nname = \"main\"\nleft = [\"clock\"]\nright = [\"notifications\"]\n",
        (1024, 768),
    );
    let mut heights = Vec::new();
    let one = "Carta de teste quebrada";
    for (icon, body) in [
        ("", one),
        ("printer", one),
        ("printer", "Carta de teste\nquebrada"),
    ] {
        let app = bus.connect();
        let sent = thread::spawn(move || {
            let args = (
                "Koema Shell",
                0u32,
                icon,
                "A impressão parou",
                body,
                Vec::<String>::new(),
                std::collections::HashMap::<String, glib::Variant>::new(),
                0i32,
            );
            app.call_sync(
                Some(NAME),
                "/org/freedesktop/Notifications",
                NAME,
                "Notify",
                Some(&args.to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                10_000,
                None::<&gio::Cancellable>,
            )
            .unwrap()
            .get::<(u32,)>()
            .unwrap()
            .0
        });
        let hung = koema_comp.run_until(&mut shell, "the Aviso", |k, _| k.hung_when(1));
        heights.push(hung[0].geometry.size.h);
        let id = sent.join().unwrap();
        close(&bus, id);
        koema_comp.run_until(&mut shell, "the Aviso gone", |k, _| k.hung_when(0));
    }
    assert_eq!(heights[0], heights[1], "without an icon, then with one");
    assert!(
        heights[2] > heights[1],
        "a second line shows in the height: {heights:?}"
    );
}

/// The calendar of the Barra de Tarefas reaches up to where the Avisos hang from the Ilha: none of
/// them is left with a part behind it, as they wait for it to close. With `KOEMA_PICTURES=<folder>` it saves what is on
/// screen, in both built-in Temas.
#[test]
fn no_aviso_is_left_partly_behind_the_bars_calendar() {
    const SIZE: (i32, i32) = (1280, 800);
    let pictures = std::env::var_os("KOEMA_PICTURES").map(PathBuf::from);
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let mut behind = Vec::new();
    for (tema, name) in [("escuro", "Koema Escuro"), ("claro", "Koema Claro")] {
        let scene = format!("avisos-calendario-{tema}");
        let runtime_dir = runtime_dir(&scene);
        pin(&runtime_dir, &[]);
        island(
            &runtime_dir,
            "[[bar]]\nname = \"main\"\nleft = [\"clock\"]\nright = [\"notifications\"]\n",
        );
        let wallpaper = wallpapers.join(format!("koema-plumagem-{tema}-3840x2160.png"));
        std::fs::write(
            runtime_dir.join("config/koema/appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpaper.display()),
        )
        .unwrap();
        std::fs::write(
            runtime_dir.join("config/koema/shell.toml"),
            format!("theme = \"{name}\"\n"),
        )
        .unwrap();
        let bus = Bus::start(&format!("with-koema-comp-{scene}"));
        let probe = bus.connect();
        let seen = Seen::start(&scene);
        let mut koema_comp = KoemaComp::new();
        koema_comp.state.quality = koema_config::koema_comp::Level::High;
        let output = koema_comp.add_monitor("1", SIZE);
        let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
        koema_comp.run_until(&mut shell, "the bar, the Ilha and the service", |k, s| {
            k.bars_with_blur(s, 3)?;
            k.islands(s, 1)?;
            owner(&probe, "org.freedesktop.Notifications").map(|_| ())
        });
        koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
        koema_comp.press_and_release((f64::from(SIZE.0) - 30.0, f64::from(SIZE.1) - 24.0));
        koema_comp.run_until(&mut shell, "the calendar", |k, s| k.panels(s).pop());
        let first = notify_card(
            &bus,
            (
                "Mensagens",
                "Ana Souza",
                "Chegando em cinco minutos, me espera na portaria.",
            ),
            &[],
            0,
        );
        koema_comp.pause(&mut shell, 500);
        let second = notify_card(
            &bus,
            (
                "Fotos",
                "Cópia concluída",
                "412 fotos copiadas para a pasta Imagens.",
            ),
            &[],
            0,
        );
        koema_comp.pause(&mut shell, 1500);
        let calendar = koema_comp
            .panels(&shell)
            .pop()
            .expect("the calendar is open")
            .geometry;
        if let Some(dir) = &pictures {
            let frame = camera::Screen::new(&output).frame(&mut koema_comp.state, false);
            camera::save(&dir.join(format!("{scene}.png")), SIZE, &frame);
        }
        behind.extend(
            koema_comp
                .hung()
                .into_iter()
                .filter(|aviso| aviso.geometry.overlaps(calendar))
                .map(|aviso| (tema, aviso.geometry, calendar)),
        );
        koema_comp.type_key(KEY_ESC);
        koema_comp.run_until(&mut shell, "both once the calendar closed", |k, _| k.hung_when(2));
        first.join().unwrap();
        second.join().unwrap();
    }
    assert!(behind.is_empty(), "(Tema, Aviso, calendar): {behind:#?}");
}

/// What waits for the calendar of the Barra de Tarefas is in its list: what the person dismisses
/// there, or clears, does not come out afterwards. An urgent Aviso does not wait for this Painel.
#[test]
fn what_was_dismissed_in_the_calendars_list_does_not_come_out_after_it() {
    const SIZE: (i32, i32) = (1280, 800);
    let Scene {
        mut koema_comp,
        mut shell,
        bus,
        seen,
        runtime_dir: _,
    } = Scene::start(
        "avisos-calendario-lista",
        "[[bar]]\nname = \"main\"\nleft = [\"clock\"]\nright = [\"notifications\"]\n",
        SIZE,
    );
    let painel = || seen.screen().window("Calendário do monitor headless-1");
    let open = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor| {
        koema_comp.press_and_release((f64::from(SIZE.0) - 30.0, f64::from(SIZE.1) - 24.0));
        koema_comp.run_until(shell, "the calendar", |k, s| k.panel_with_the_keyboard(s));
    };
    // pressed as a screen reader presses it: its button `name`, the first of the newest entry
    let press = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor, name: &str| {
        let button = koema_comp.run_until(shell, "the button", |_, _| painel().find("button", name).cloned());
        seen.click(&button);
    };
    let says = |text: &str| painel().says(text);

    open(&mut koema_comp, &mut shell);
    let kept = notify_hinted(&bus, (0, "fica"), 0, 1, false);
    koema_comp.run_until(&mut shell, "the first in the list", |_, _| {
        says("fica").then_some(())
    });
    let dismissed = notify_hinted(&bus, (0, "dispensada"), 0, 1, false);
    koema_comp.run_until(&mut shell, "both in the list", |_, _| {
        says("dispensada").then_some(())
    });
    koema_comp.pause(&mut shell, 500);
    assert_eq!(koema_comp.hung().len(), 0, "they wait");
    press(&mut koema_comp, &mut shell, "Dispensar");
    koema_comp.run_until(&mut shell, "one dismissed", |_, _| {
        (!says("dispensada")).then_some(())
    });
    koema_comp.type_key(KEY_ESC);
    let out = koema_comp.run_until(&mut shell, "the other comes out", |k, _| k.hung_when(1));
    assert_eq!(out.len(), 1);
    kept.join().unwrap();
    dismissed.join().unwrap();

    // one already out goes in too, and the whole list is cleared
    open(&mut koema_comp, &mut shell);
    koema_comp.run_until(&mut shell, "in", |k, _| k.hung_when(0));
    press(&mut koema_comp, &mut shell, "Limpar");
    koema_comp.run_until(&mut shell, "cleared", |_, _| (!says("fica")).then_some(()));
    koema_comp.type_key(KEY_ESC);
    koema_comp.run_until(&mut shell, "closed", |k, s| k.no_panel(s, None));
    koema_comp.pause(&mut shell, 1000);
    assert_eq!(koema_comp.hung().len(), 0, "nothing comes out");

    open(&mut koema_comp, &mut shell);
    let urgent = notify_hinted(&bus, (0, "urgente"), 0, 2, false);
    koema_comp.run_until(&mut shell, "the urgent one, at once", |k, _| k.hung_when(1));
    urgent.join().unwrap();
}

/// With the Menu Iniciar open the common Avisos wait for it to close, as it reaches their place
/// on a low screen; an urgent one shows. With `KOEMA_PICTURES=<folder>` it saves what is on screen,
/// in both built-in Temas.
#[test]
fn a_common_aviso_waits_for_the_menu_iniciar_to_close_and_an_urgent_one_shows() {
    const SIZE: (i32, i32) = (1280, 800);
    let pictures = std::env::var_os("KOEMA_PICTURES").map(PathBuf::from);
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let mut seen_counts = Vec::new();
    for (tema, name) in [("escuro", "Koema Escuro"), ("claro", "Koema Claro")] {
        let scene = format!("avisos-menu-{tema}");
        let runtime_dir = runtime_dir(&scene);
        pin(&runtime_dir, &[]);
        // made-up apps, as many as make the Menu as tall as a monitor like this lets it be
        pictures::menu::install_apps(&runtime_dir);
        island(
            &runtime_dir,
            "[[bar]]\nname = \"main\"\nleft = [\"clock\"]\nright = [\"notifications\"]\n",
        );
        let wallpaper = wallpapers.join(format!("koema-plumagem-{tema}-3840x2160.png"));
        std::fs::write(
            runtime_dir.join("config/koema/appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpaper.display()),
        )
        .unwrap();
        std::fs::write(
            runtime_dir.join("config/koema/shell.toml"),
            format!("theme = \"{name}\"\n"),
        )
        .unwrap();
        let bus = Bus::start(&format!("with-koema-comp-{scene}"));
        let probe = bus.connect();
        let seen = Seen::start(&scene);
        // nor an account of this machine: a made-up one, on a system bus of the test's own
        let system = Bus::system(&runtime_dir);
        let icons = runtime_dir.join("icons");
        std::fs::create_dir_all(&icons).unwrap();
        let uid = rustix::process::getuid().as_raw();
        let _accounts =
            private_accounts::Accounts::start(&system.address, uid, "maria", "Maria Exemplo", false, &icons);
        let mut koema_comp = KoemaComp::new();
        koema_comp.state.quality = koema_config::koema_comp::Level::High;
        let output = koema_comp.add_monitor("1", SIZE);
        // no app of this machine in the Menu
        let data_dirs = format!(
            "XDG_DATA_DIRS={}",
            system_data_without_apps(&runtime_dir).display()
        );
        let system_bus = format!("DBUS_SYSTEM_BUS_ADDRESS={}", system.address);
        let command = [
            data_dirs.as_str(),
            system_bus.as_str(),
            env!("CARGO_BIN_EXE_koema-shell"),
        ];
        let mut shell = started_as_the_shell(&runtime_dir, None, Some(&bus), Some(&seen), &command);
        koema_comp.run_until(&mut shell, "the bar, the Ilha and the service", |k, s| {
            k.bars_with_blur(s, 3)?;
            k.islands(s, 1)?;
            owner(&probe, "org.freedesktop.Notifications").map(|_| ())
        });
        koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));

        // one already out, then the Menu, then one more, and one its app takes back meanwhile
        let first = notify_card(
            &bus,
            (
                "Mensagens",
                "Ana Souza",
                "Chegando em cinco minutos, me espera na portaria.",
            ),
            &[],
            0,
        );
        koema_comp.run_until(&mut shell, "the first Aviso", |k, _| k.hung_when(1));
        koema_comp.press_and_release((f64::from(SIZE.0) / 2.0 - 12.0, f64::from(SIZE.1) - 24.0));
        koema_comp.run_until(&mut shell, "the Menu", |k, s| k.panel_with_the_keyboard(s));
        let second = notify_card(
            &bus,
            (
                "Fotos",
                "Cópia concluída",
                "412 fotos copiadas para a pasta Imagens.",
            ),
            &[],
            // less than the Menu stays open below: its time is held meanwhile
            2000,
        );
        let taken_back = notify_hinted(&bus, (0, "retirada"), 0, 1, false);
        koema_comp.pause(&mut shell, 1500);
        let common = koema_comp.hung().len();
        if let Some(dir) = &pictures {
            let frame = camera::Screen::new(&output).frame(&mut koema_comp.state, false);
            camera::save(&dir.join(format!("{scene}.png")), SIZE, &frame);
        }
        let taken_back = taken_back.join().unwrap();
        close(&bus, taken_back);
        let urgent = notify_hinted(&bus, (0, "urgente"), 0, 2, false);
        koema_comp.pause(&mut shell, 1500);
        let with_the_urgent = koema_comp.hung().len();
        if let Some(dir) = &pictures {
            let frame = camera::Screen::new(&output).frame(&mut koema_comp.state, false);
            camera::save(&dir.join(format!("{scene}-urgente.png")), SIZE, &frame);
        }
        seen_counts.push((tema, common, with_the_urgent));

        koema_comp.type_key(KEY_ESC);
        koema_comp.run_until(&mut shell, "the Menu closed", |k, s| k.no_panel(s, None));
        koema_comp.run_until(&mut shell, "those that waited", |k, _| k.hung_when(3));
        koema_comp.pause(&mut shell, 1000);
        assert_eq!(
            koema_comp.hung().len(),
            3,
            "each once, and not the one taken back"
        );
        first.join().unwrap();
        second.join().unwrap();
        urgent.join().unwrap();
    }
    // (Tema, Avisos with the Menu open, then with an urgent one too)
    assert_eq!(seen_counts, [("escuro", 0, 1), ("claro", 0, 1)]);
}

/// The shell for the two Painéis of the Barra de Tarefas that reach the place of the Avisos, the
/// calendar and the Menu Iniciar, with made-up apps and account.
struct Covered {
    koema_comp: KoemaComp,
    shell: ShellSupervisor,
    output: Output,
    bus: Bus,
    size: (i32, i32),
    _seen: Seen,
    _system: Bus,
    _accounts: private_accounts::Accounts,
}

impl Covered {
    fn start(scene: &'static str, tema: (&str, &str), size: (i32, i32)) -> Self {
        Self::start_with(scene, tema, size, true)
    }

    /// [`Self::start`], with no Ilha when `ilha` is false: the Avisos are then in the corner.
    fn start_with(scene: &'static str, (tema, name): (&str, &str), size: (i32, i32), ilha: bool) -> Self {
        let runtime_dir = runtime_dir(scene);
        pin(&runtime_dir, &[]);
        pictures::menu::install_apps(&runtime_dir);
        if ilha {
            island(
                &runtime_dir,
                "[[bar]]\nname = \"main\"\nleft = [\"clock\"]\nright = [\"notifications\"]\n",
            );
        }
        let wallpaper = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("wallpapers/koema-plumagem-{tema}-3840x2160.png"));
        std::fs::write(
            runtime_dir.join("config/koema/appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpaper.display()),
        )
        .unwrap();
        std::fs::write(
            runtime_dir.join("config/koema/shell.toml"),
            format!("theme = \"{name}\"\n"),
        )
        .unwrap();
        let bus = Bus::start(&format!("with-koema-comp-{scene}"));
        let probe = bus.connect();
        let seen = Seen::start(scene);
        let system = Bus::system(&runtime_dir);
        let icons = runtime_dir.join("icons");
        std::fs::create_dir_all(&icons).unwrap();
        let accounts = private_accounts::Accounts::start(
            &system.address,
            rustix::process::getuid().as_raw(),
            "maria",
            "Maria Exemplo",
            false,
            &icons,
        );
        let mut koema_comp = KoemaComp::new();
        koema_comp.state.quality = koema_config::koema_comp::Level::High;
        let output = koema_comp.add_monitor("1", size);
        let data_dirs = format!(
            "XDG_DATA_DIRS={}",
            system_data_without_apps(&runtime_dir).display()
        );
        let system_bus = format!("DBUS_SYSTEM_BUS_ADDRESS={}", system.address);
        let command = [
            data_dirs.as_str(),
            system_bus.as_str(),
            env!("CARGO_BIN_EXE_koema-shell"),
        ];
        let mut shell = started_as_the_shell(&runtime_dir, None, Some(&bus), Some(&seen), &command);
        koema_comp.run_until(&mut shell, "the bar, the Ilha and the service", |k, s| {
            k.bars_with_blur(s, 3)?;
            if ilha {
                k.islands(s, 1)?;
            }
            owner(&probe, "org.freedesktop.Notifications").map(|_| ())
        });
        koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[size]));
        Self {
            koema_comp,
            shell,
            output,
            bus,
            size,
            _seen: seen,
            _system: system,
            _accounts: accounts,
        }
    }

    /// Opens the calendar, or else the Menu Iniciar, by its button on the bar.
    fn open(&mut self, calendar: bool) {
        let x = match calendar {
            true => self.size.0 - 30,
            false => self.size.0 / 2 - 12,
        };
        self.koema_comp
            .press_and_release((f64::from(x), f64::from(self.size.1 - 24)));
        self.koema_comp
            .run_until(&mut self.shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
    }

    fn close(&mut self) {
        self.koema_comp.type_key(KEY_ESC);
        self.koema_comp
            .run_until(&mut self.shell, "the Painel closed", |k, s| k.no_panel(s, None));
    }

    fn frame(&mut self, picture: Option<String>) -> Vec<u8> {
        let frame = camera::Screen::new(&self.output).frame(&mut self.koema_comp.state, false);
        if let (Some(dir), Some(name)) = (std::env::var_os("KOEMA_PICTURES"), picture) {
            camera::save(&PathBuf::from(dir).join(name), self.size, &frame);
        }
        frame
    }
}

/// With three common Avisos waiting for the calendar or for the Menu Iniciar, urgent ones still
/// come at once; once the Painel closes those that waited come too.
#[test]
fn an_urgent_aviso_does_not_queue_behind_those_that_wait_for_a_painel() {
    let mut at_once = Vec::new();
    for (scene, calendar) in [("avisos-fila-calendario", true), ("avisos-fila-menu", false)] {
        let mut c = Covered::start(scene, ("escuro", "Koema Escuro"), (1280, 800));
        c.open(calendar);
        // each with a body of its own number of lines, which tells them apart by their height
        let common: Vec<_> = [("um", "a\nb"), ("dois", "a\nb\nc"), ("tres", "a\nb\nc\nd")]
            .into_iter()
            .map(|(summary, body)| notify_card(&c.bus, ("Teste", summary, body), &[], 0))
            .collect();
        c.koema_comp.pause(&mut c.shell, 1000);
        assert_eq!(c.koema_comp.hung().len(), 0, "they wait");
        let first = notify_hinted(&c.bus, (0, "urgente"), 0, 2, false);
        c.koema_comp.pause(&mut c.shell, 1000);
        let one = c.koema_comp.hung().len();
        let second = notify_hinted(&c.bus, (0, "outro urgente"), 0, 2, false);
        c.koema_comp.pause(&mut c.shell, 1000);
        at_once.push((scene, one, c.koema_comp.hung().len()));
        c.close();
        // how long each height was on screen, by the clock between one look and the next
        let mut shown = std::collections::BTreeMap::new();
        let closed = std::time::Instant::now();
        let mut last = closed;
        while closed.elapsed().as_secs() < 16 {
            c.koema_comp.pause(&mut c.shell, 250);
            let now = std::time::Instant::now();
            for aviso in c.koema_comp.hung() {
                *shown.entry(aviso.geometry.size.h).or_insert(0) += (now - last).as_millis();
            }
            last = now;
        }
        // the two urgent ones are of one height, the lowest; then one, dois and tres
        let times: Vec<u128> = shown.into_values().collect();
        assert!(
            times.len() == 4 && times.iter().all(|time| *time >= 4000),
            "{scene}: the milliseconds each height was on screen: {times:?}"
        );
        for sent in common {
            sent.join().unwrap();
        }
        first.join().unwrap();
        second.join().unwrap();
    }
    assert_eq!(
        at_once,
        [("avisos-fila-calendario", 1, 2), ("avisos-fila-menu", 1, 2)]
    );
}

/// An urgent Aviso is whole in front of the calendar and of the Menu Iniciar, whether it comes
/// with one open or was there already, on a low screen and on a tall one. With
/// `KOEMA_PICTURES=<folder>` it saves what is on screen.
#[test]
fn an_urgent_aviso_is_whole_in_front_of_the_calendar_and_of_the_menu_iniciar() {
    let mut behind = Vec::new();
    for (scene, calendar, tema, height, ilha) in [
        (
            "avisos-frente-menu-escuro",
            false,
            ("escuro", "Koema Escuro"),
            800,
            true,
        ),
        (
            "avisos-frente-menu-claro",
            false,
            ("claro", "Koema Claro"),
            800,
            true,
        ),
        (
            "avisos-frente-calendario-escuro",
            true,
            ("escuro", "Koema Escuro"),
            800,
            true,
        ),
        (
            "avisos-frente-calendario-claro",
            true,
            ("claro", "Koema Claro"),
            800,
            true,
        ),
        (
            "avisos-frente-menu-alta",
            false,
            ("claro", "Koema Claro"),
            1440,
            true,
        ),
        (
            "avisos-frente-calendario-alta",
            true,
            ("claro", "Koema Claro"),
            1440,
            true,
        ),
        (
            "avisos-canto-menu-claro",
            false,
            ("claro", "Koema Claro"),
            800,
            false,
        ),
        (
            "avisos-canto-menu-escuro",
            false,
            ("escuro", "Koema Escuro"),
            800,
            false,
        ),
        (
            "avisos-canto-calendario-claro",
            true,
            ("claro", "Koema Claro"),
            800,
            false,
        ),
        (
            "avisos-canto-calendario-escuro",
            true,
            ("escuro", "Koema Escuro"),
            800,
            false,
        ),
    ] {
        let mut c = Covered::start_with(scene, tema, (1280, height), ilha);
        c.open(calendar);
        let urgent = notify_hinted(&c.bus, (0, "urgente"), 0, 2, false);
        c.koema_comp
            .run_until(&mut c.shell, "the urgent one", |k, _| k.hung_when(1));
        c.koema_comp.pause(&mut c.shell, 1500);
        let place = c.koema_comp.hung()[0].geometry;
        let mut layers = vec![c.koema_comp.hung()[0].layer];
        let arrived = c.frame(Some(format!("{scene}.png")));
        c.close();
        c.koema_comp.pause(&mut c.shell, 1000);
        assert_eq!(c.koema_comp.hung()[0].geometry, place);
        layers.push(c.koema_comp.hung()[0].layer);
        let alone = c.frame(None);
        c.open(calendar);
        c.koema_comp.pause(&mut c.shell, 1500);
        let there_already = c.frame(None);
        layers.push(c.koema_comp.hung()[0].layer);
        // the part of the Aviso that does not look as it does with nothing open
        let hidden = |frame: &[u8]| {
            let mut other = 0;
            for y in place.loc.y..place.loc.y + place.size.h {
                for x in place.loc.x..place.loc.x + place.size.w {
                    let at = ((y * 1280 + x) * 4) as usize;
                    let differs = (at..at + 3).any(|i| frame[i].abs_diff(alone[i]) > 60);
                    other += i32::from(differs);
                }
            }
            f64::from(other) / f64::from(place.size.w * place.size.h)
        };
        let (arrived, there_already) = (hidden(&arrived), hidden(&there_already));
        eprintln!("{scene}: {arrived:.4} {there_already:.4}");
        if arrived.max(there_already) > 0.01 || layers != [Layer::Overlay, Layer::Top, Layer::Overlay] {
            behind.push((scene, arrived, there_already));
        }
        urgent.join().unwrap();
    }
    assert!(behind.is_empty(), "(scene, arriving, already there): {behind:#?}");
}

/// An urgent Aviso that waits behind three common ones on screen comes as soon as the calendar or
/// the Menu Iniciar covers them, in the place of the newest, which comes back after it.
#[test]
fn an_urgent_aviso_already_waiting_comes_as_soon_as_a_painel_covers_the_others() {
    for (scene, calendar) in [("avisos-espera-calendario", true), ("avisos-espera-menu", false)] {
        let mut c = Covered::start(scene, ("escuro", "Koema Escuro"), (1280, 800));
        let mut sent = Vec::new();
        for (summary, body) in [
            ("um", "curto"),
            ("dois", "curto"),
            ("tres", "uma\nlinha\na mais\nque os outros"),
        ] {
            sent.push(notify_card(&c.bus, ("Teste", summary, body), &[], 60_000));
            let count = sent.len();
            c.koema_comp
                .run_until(&mut c.shell, "one more", |k, _| k.hung_when(count));
        }
        let tallest = c.koema_comp.hung()[2].geometry.size.h;
        assert!(tallest > c.koema_comp.hung()[0].geometry.size.h);
        let urgent = notify_hinted(&c.bus, (0, "urgente"), 0, 2, false);
        c.koema_comp.pause(&mut c.shell, 1000);
        assert_eq!(c.koema_comp.hung().len(), 3, "it waits: no room");
        c.open(calendar);
        c.koema_comp
            .run_until(&mut c.shell, "the urgent one alone", |k, _| k.hung_when(1));
        c.close();
        let back = c
            .koema_comp
            .run_until(&mut c.shell, "three again", |k, _| k.hung_when(3));
        assert!(
            back.iter().all(|aviso| aviso.geometry.size.h < tallest),
            "{scene}: the newest common one gave its place: {back:?}"
        );
        for sent in sent {
            sent.join().unwrap();
        }
        urgent.join().unwrap();
    }
}

/// An Aviso that gave its place to an urgent one and waits is said once to the screen reader, when
/// it came; dismissed in the calendar's list, or taken back by its app, it does not come again.
#[test]
fn a_displaced_aviso_is_said_once_and_does_not_come_back_once_dismissed_or_closed() {
    let mut c = Covered::start("avisos-deslocado", ("escuro", "Koema Escuro"), (1280, 800));
    let (heard, stop, orca) = fake_orca(c.bus.address.clone());
    let probe = c.bus.connect();
    c.koema_comp.run_until(&mut c.shell, "Orca answering", |_, _| {
        owner(&probe, ORCA_SERVICE).map(|_| ())
    });
    let times = |text: &str| {
        heard
            .lock()
            .unwrap()
            .iter()
            .filter(|line| line.contains(text))
            .count()
    };
    let mut ids = Vec::new();
    for summary in ["primeira", "segunda", "terceira"] {
        let sent = notify_hinted(&c.bus, (0, summary), 0, 1, false);
        c.koema_comp
            .run_until(&mut c.shell, "said", |_, _| (times(summary) == 1).then_some(()));
        ids.push(sent.join().unwrap());
    }
    c.open(true);
    let mut urgent = Vec::new();
    // each takes the place of the newest common one: the third, the second, the first
    for summary in ["alfa", "beta", "gama"] {
        let sent = notify_hinted(&c.bus, (0, summary), 0, 2, false);
        c.koema_comp
            .run_until(&mut c.shell, "said", |_, _| (times(summary) == 1).then_some(()));
        urgent.push(sent.join().unwrap());
    }
    close(&c.bus, ids[1]);
    let painel = || c._seen.screen().window("Calendário do monitor headless-1");
    // the oldest entry of the list, at its end: the first
    let button = c.koema_comp.run_until(&mut c.shell, "its button", |_, _| {
        let painel = painel();
        let buttons = painel.all("button");
        buttons
            .into_iter()
            .rfind(|node| node.name == "Dispensar")
            .cloned()
    });
    c._seen.click(&button);
    c.koema_comp.run_until(&mut c.shell, "dismissed", |_, _| {
        (!painel().says("primeira")).then_some(())
    });
    c.close();
    c.koema_comp
        .run_until(&mut c.shell, "the urgent ones", |k, _| k.hung_when(3));
    close(&c.bus, urgent[0]);
    c.koema_comp.run_until(&mut c.shell, "the third back", |_, _| {
        c._seen.screen().says("terceira").then_some(())
    });
    c.koema_comp.pause(&mut c.shell, 1500);
    let screen = c._seen.screen();
    assert!(
        !screen.says("primeira") && !screen.says("segunda"),
        "{}",
        screen.dump()
    );
    assert_eq!(c.koema_comp.hung().len(), 3);
    assert_eq!(times("terceira"), 1, "{:?}", heard.lock().unwrap());
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    orca.join().unwrap();
}

/// An urgent Aviso that comes while those that waited for a Painel are being shown does not wait:
/// the newest common one gives it its place, comes back, and is not said again.
#[test]
fn an_urgent_aviso_comes_at_once_while_what_waited_is_being_shown() {
    let mut c = Covered::start("avisos-mostrados", ("escuro", "Koema Escuro"), (1280, 800));
    let (heard, stop, orca) = fake_orca(c.bus.address.clone());
    let probe = c.bus.connect();
    c.koema_comp.run_until(&mut c.shell, "Orca answering", |_, _| {
        owner(&probe, ORCA_SERVICE).map(|_| ())
    });
    c.open(false);
    // each with a body of its own number of lines, which tells them apart by their height
    let sent: Vec<_> = [("um", "a\nb"), ("dois", "a\nb\nc"), ("tres", "a\nb\nc\nd")]
        .into_iter()
        .map(|(summary, body)| {
            let sent = notify_card(&c.bus, ("Teste", summary, body), &[], 0);
            c.koema_comp.pause(&mut c.shell, 200);
            sent
        })
        .collect();
    c.close();
    let heights = |hung: Vec<Hung>| -> Vec<i32> { hung.iter().map(|aviso| aviso.geometry.size.h).collect() };
    let before = heights(
        c.koema_comp
            .run_until(&mut c.shell, "the three", |k, _| k.hung_when(3)),
    );
    let urgent = notify_hinted(&c.bus, (0, "urgente"), 0, 2, false);
    c.koema_comp.pause(&mut c.shell, 1500);
    let with_it = heights(c.koema_comp.hung());
    assert_eq!(with_it.len(), 3, "{with_it:?}");
    assert_eq!(with_it[..2], before[..2], "the newest common one gave its place");
    assert!(with_it[2] < before[0], "to the urgent one: {with_it:?}");
    c.koema_comp
        .run_until(&mut c.shell, "the displaced one back", |k, _| {
            let hung = k.hung_when(3)?;
            (heights(hung) == [before[1], with_it[2], before[2]]).then_some(())
        });
    for summary in ["um", "dois", "tres", "urgente"] {
        let times = heard
            .lock()
            .unwrap()
            .iter()
            .filter(|line| {
                line.contains(&format!("{summary}."))
                    || line.contains(&format!("{summary},"))
                    || line.ends_with(summary)
            })
            .count();
        assert_eq!(times, 1, "{summary}: {:?}", heard.lock().unwrap());
    }
    for sent in sent {
        sent.join().unwrap();
    }
    urgent.join().unwrap();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    orca.join().unwrap();
}

/// An urgent Aviso that had to wait for the one under the pointer comes when the pointer leaves it.
#[test]
fn an_urgent_aviso_that_waited_for_the_pointer_comes_when_it_leaves() {
    let mut c = Covered::start("avisos-ponteiro", ("escuro", "Koema Escuro"), (1280, 800));
    c.open(false);
    let common = notify_card(&c.bus, ("Teste", "comum", "a\nb\nc"), &[], 0);
    c.koema_comp.pause(&mut c.shell, 200);
    let mut urgent = Vec::new();
    for summary in ["alfa", "beta"] {
        urgent.push(notify_hinted(&c.bus, (0, summary), 0, 2, false));
        c.koema_comp.pause(&mut c.shell, 200);
    }
    c.close();
    let three = c
        .koema_comp
        .run_until(&mut c.shell, "the three", |k, _| k.hung_when(3));
    let tall = three
        .iter()
        .max_by_key(|aviso| aviso.geometry.size.h)
        .unwrap()
        .geometry;
    let low = three.iter().map(|aviso| aviso.geometry.size.h).min().unwrap();
    let on = (tall.loc.x + tall.size.w / 2, tall.loc.y + tall.size.h - 8);
    let time = c.koema_comp.time();
    c.koema_comp
        .state
        .pointer_motion((f64::from(on.0), f64::from(on.1)).into(), time);
    c.koema_comp.pause(&mut c.shell, 300);
    urgent.push(notify_hinted(&c.bus, (0, "gama"), 0, 2, false));
    c.koema_comp.pause(&mut c.shell, 300);
    assert!(
        c.koema_comp
            .hung()
            .iter()
            .any(|aviso| aviso.geometry.size.h > low),
        "it waits: the one under the pointer stays"
    );
    let time = c.koema_comp.time();
    c.koema_comp.state.pointer_motion((20., 400.).into(), time);
    c.koema_comp.pause(&mut c.shell, 1500);
    let heights: Vec<_> = c
        .koema_comp
        .hung()
        .iter()
        .map(|aviso| aviso.geometry.size.h)
        .collect();
    assert_eq!(heights, [low; 3], "the three urgent ones");
    common.join().unwrap();
    for sent in urgent {
        sent.join().unwrap();
    }
}

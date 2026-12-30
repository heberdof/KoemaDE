//! The screen-sharing portal's list of windows (`ext_foreign_toplevel_list_v1`) and its window
//! source (`ext_foreign_toplevel_image_capture_source_manager_v1`): offered only to the client
//! Koema Comp marked as the portal, and the list is the windows the user has, less the chooser.

use std::sync::{Arc, Mutex};

use super::*;
use crate::common::x11::*;
use smithay::{
    backend::renderer::{gles::GlesRenderer, utils::with_renderer_surface_state},
    input::pointer::CursorIcon,
    utils::Point,
    wayland::seat::WaylandFocus as _,
};
use wayland_client::{Proxy, event_created_child};
use wayland_protocols::ext::{
    foreign_toplevel_list::v1::client::{
        ext_foreign_toplevel_handle_v1::{self, ExtForeignToplevelHandleV1},
        ext_foreign_toplevel_list_v1::{self, ExtForeignToplevelListV1},
    },
    image_capture_source::v1::client::ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1,
};
use wayland_protocols::xdg::shell::client::{xdg_positioner, xdg_wm_base};
use x11rb::{
    connection::Connection as _,
    protocol::xproto::{AtomEnum, ConnectionExt as _, CreateWindowAux, PropMode, WindowClass},
    wrapper::ConnectionExt as _,
};

/// One window of the list, as the events told it.
#[derive(Default, Debug)]
struct Listed {
    identifier: String,
    title: String,
    app_id: String,
    dones: usize,
    closed: bool,
    /// The object, to make a source of it.
    proxy: Option<ExtForeignToplevelHandleV1>,
}

type Handle = Arc<Mutex<Listed>>;
type List = Arc<Mutex<Vec<Handle>>>;

impl Dispatch<ExtForeignToplevelListV1, List> for Events {
    fn event(
        _: &mut Self,
        _: &ExtForeignToplevelListV1,
        event: ext_foreign_toplevel_list_v1::Event,
        list: &List,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_foreign_toplevel_list_v1::Event::Toplevel { toplevel } = event {
            let handle = toplevel.data::<Handle>().unwrap().clone();
            handle.lock().unwrap().proxy = Some(toplevel);
            list.lock().unwrap().push(handle);
        }
    }

    event_created_child!(Events, ExtForeignToplevelListV1, [
        ext_foreign_toplevel_list_v1::EVT_TOPLEVEL_OPCODE => (ExtForeignToplevelHandleV1, Handle::default()),
    ]);
}

impl Dispatch<ExtForeignToplevelHandleV1, Handle> for Events {
    fn event(
        _: &mut Self,
        _: &ExtForeignToplevelHandleV1,
        event: ext_foreign_toplevel_handle_v1::Event,
        told: &Handle,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use ext_foreign_toplevel_handle_v1::Event;
        let mut told = told.lock().unwrap();
        match event {
            Event::Identifier { identifier } => told.identifier = identifier,
            Event::Title { title } => told.title = title,
            Event::AppId { app_id } => told.app_id = app_id,
            Event::Done => told.dones += 1,
            Event::Closed => told.closed = true,
            _ => {}
        }
    }
}

delegate_noop!(Events: ExtForeignToplevelImageCaptureSourceManagerV1);

/// A portal that bound the list.
fn listening(koema_comp: &mut Headless) -> (TestClient, List, ExtForeignToplevelListV1) {
    let mut c = portal(koema_comp);
    let list = List::default();
    let object: ExtForeignToplevelListV1 = c.bind_with(1, list.clone());
    koema_comp.roundtrip(&mut c);
    (c, list, object)
}

/// The open windows of `list` as (title, app id).
fn open(list: &List) -> Vec<(String, String)> {
    let list = list.lock().unwrap();
    list.iter()
        .map(|handle| handle.lock().unwrap())
        .filter(|handle| !handle.closed)
        .map(|handle| (handle.title.clone(), handle.app_id.clone()))
        .collect()
}

const GLOBALS: [&str; 2] = [
    "ext_foreign_toplevel_list_v1",
    "ext_foreign_toplevel_image_capture_source_manager_v1",
];

#[test]
fn only_the_client_marked_for_it_sees_the_list_and_the_window_source() {
    let mut koema_comp = Headless::new();
    let normal = koema_comp.connect();
    let shell = koema_comp.connect_shell();
    let painel = koema_comp.connect_with(ClientState {
        may_inhibit_shortcuts: true,
        ..ClientState::default()
    });
    let locker = koema_comp.connect_with(ClientState {
        is_locker: true,
        ..ClientState::default()
    });
    for c in [&normal, &shell, &painel, &locker] {
        assert!(GLOBALS.iter().all(|name| !c.global_names().contains(name)));
    }
    let marked = portal(&mut koema_comp);
    assert!(GLOBALS.iter().all(|name| marked.global_names().contains(name)));
}

#[test]
fn the_list_has_the_windows_with_title_and_app_id_and_follows_them() {
    let mut koema_comp = Headless::new();
    let mut before = koema_comp.open_app_with(300, 200, |_, t| {
        t.set_title("Editor".into());
        t.set_app_id("editor".into());
    });
    let (mut c, list, _object) = listening(&mut koema_comp);
    // the window open before the list was bound is told at the bind
    assert_eq!(open(&list), [("Editor".into(), "editor".into())]);
    let identifier = list.lock().unwrap()[0].lock().unwrap().identifier.clone();
    assert!(!identifier.is_empty() && identifier.is_ascii() && identifier.len() <= 32);

    let mut after = koema_comp.open_app_with(300, 200, |_, t| t.set_title("Notas".into()));
    koema_comp.roundtrip(&mut c);
    assert_eq!(
        open(&list),
        [
            ("Editor".into(), "editor".into()),
            ("Notas".into(), String::new())
        ]
    );

    // a new title is told, with `done`
    let dones = list.lock().unwrap()[1].lock().unwrap().dones;
    after.toplevel.set_title("Notas de hoje".into());
    koema_comp.roundtrip(&mut after.client);
    koema_comp.roundtrip(&mut c);
    assert_eq!(open(&list)[1].0, "Notas de hoje");
    assert_eq!(list.lock().unwrap()[1].lock().unwrap().dones, dones + 1);
    // the identifier stays
    assert_eq!(list.lock().unwrap()[0].lock().unwrap().identifier, identifier);

    // a closed window is told closed
    before.toplevel.destroy();
    before.xdg_surface.destroy();
    before.surface.destroy();
    koema_comp.roundtrip(&mut before.client);
    koema_comp.roundtrip(&mut c);
    assert_eq!(open(&list), [("Notas de hoje".into(), String::new())]);
    assert!(list.lock().unwrap()[0].lock().unwrap().closed);
}

#[test]
fn a_minimised_window_is_listed() {
    let mut koema_comp = Headless::new();
    let app = koema_comp.open_app_with(300, 200, |_, t| t.set_title("Guardada".into()));
    let (mut c, list, _object) = listening(&mut koema_comp);
    let window = koema_comp.window(&app);
    koema_comp.state.minimize_window(&window);
    koema_comp.roundtrip(&mut c);
    assert_eq!(open(&list), [("Guardada".into(), String::new())]);
}

#[test]
fn the_bars_and_panels_are_no_windows_and_are_not_listed() {
    let mut koema_comp = Headless::new();
    let (mut c, list, _object) = listening(&mut koema_comp);
    let mut shell = koema_comp.connect_shell();
    let _bar = open_bar(&mut koema_comp, &mut shell);
    let mut painel = koema_comp.connect_with(ClientState {
        may_inhibit_shortcuts: true,
        ..ClientState::default()
    });
    let _panel = open_panel(
        &mut koema_comp,
        &mut painel,
        wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer::Overlay,
        wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::KeyboardInteractivity::None,
    );
    koema_comp.roundtrip(&mut c);
    assert_eq!(open(&list), []);
    // a window of the same clients is a window
    let _app = koema_comp.open_app_with(300, 200, |_, t| t.set_title("Uma".into()));
    koema_comp.roundtrip(&mut c);
    assert_eq!(open(&list), [("Uma".into(), String::new())]);
}

#[test]
fn the_chooser_window_is_never_listed_and_a_program_posing_as_it_is() {
    let mut koema_comp = Headless::new();
    let (mut c, list, _object) = listening(&mut koema_comp);
    let painel = koema_comp.connect_with(ClientState {
        may_inhibit_shortcuts: true,
        ..ClientState::default()
    });
    let chooser = koema_comp.open_app_on(painel, 300, 200, |_, _, t| {
        t.set_title("Compartilhar a tela".into());
        t.set_app_id("org.koema.EscolherTela".into());
    });
    // another program of the Painel (its settings window) is an application like any
    let painel = koema_comp.connect_with(ClientState {
        may_inhibit_shortcuts: true,
        ..ClientState::default()
    });
    let _settings = koema_comp.open_app_on(painel, 300, 200, |_, _, t| {
        t.set_title("Configurações".into());
        t.set_app_id("org.koema.PainelDeConfiguracoes".into());
    });
    let impostor = koema_comp.open_app_with(300, 200, |_, t| {
        t.set_title("Impostor".into());
        t.set_app_id("org.koema.EscolherTela".into());
    });
    koema_comp.roundtrip(&mut c);
    let titles: Vec<String> = open(&list).into_iter().map(|(title, _)| title).collect();
    assert_eq!(titles, ["Configurações", "Impostor"]);
    drop((chooser, impostor));
}

// ---- the capture of one window

const GREEN: [u8; 4] = [0, 200, 0, 255];

/// A 400x300 window with a Moldura painted `colour` ([B, G, R, A]), titled `title`, at (x, y).
fn painted(koema_comp: &mut Headless, title: &str, colour: [u8; 4], (x, y): (i32, i32)) -> App {
    let mut app = koema_comp.open_decorated_app(400, 300, None);

    app.toplevel.set_title(title.into());
    koema_comp.roundtrip(&mut app.client);
    koema_comp.place(&app, x, y);
    let buffer = app
        .client
        .painted_buffer(&app.shm, 400, 300, Some(move |_, _| colour));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.damage_buffer(0, 0, 400, 300);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    app
}

/// Paints `app` again with `colour`, as an app does when it changes.
fn repaint(koema_comp: &mut Headless, app: &mut App, colour: [u8; 4], size: (i32, i32)) {
    let buffer = app
        .client
        .painted_buffer(&app.shm, size.0, size.1, Some(move |_, _| colour));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.damage_buffer(0, 0, size.0, size.1);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
}

/// A session on the window titled `title`.
fn share(
    koema_comp: &mut Headless,
    c: &mut TestClient,
    list: &List,
    title: &str,
) -> (Session, ExtImageCopyCaptureSessionV1) {
    share_with(koema_comp, c, list, title, Options::empty())
}

/// A session on the window titled `title`, with `options`.
fn share_with(
    koema_comp: &mut Headless,
    c: &mut TestClient,
    list: &List,
    title: &str,
    options: Options,
) -> (Session, ExtImageCopyCaptureSessionV1) {
    let handle = list
        .lock()
        .unwrap()
        .iter()
        .find_map(|h| {
            let h = h.lock().unwrap();
            (h.title == title && !h.closed).then(|| h.proxy.clone())
        })
        .flatten()
        .unwrap_or_else(|| panic!("no window {title}"));
    let sources: ExtForeignToplevelImageCaptureSourceManagerV1 = c.bind(1);
    let manager: ExtImageCopyCaptureManagerV1 = c.bind(1);
    let source = sources.create_source(&handle, &c.qh, ());
    let told = Session::default();
    let session = manager.create_session(&source, options, &c.qh, told.clone());
    koema_comp.roundtrip(c);
    (told, session)
}

/// What the window must look like in a frame, of `width` x `height`, in the memory of `fd`: the
/// whole of its content `colour` ((r, g, b)), and the title bar something else.
fn only_the_window(fd: &OwnedFd, width: i32, height: i32, bar: i32, colour: (u8, u8, u8)) {
    for y in (bar + 12)..(height - 12) {
        for x in 12..(width - 12) {
            assert_eq!(copied(fd, width, x, y), colour, "at ({x}, {y})");
        }
    }
    assert_ne!(copied(fd, width, width / 2, 4), colour, "the Moldura is on top");
}

const ORANGE_RGB: (u8, u8, u8) = (255, 128, 0);

/// A window shared, a frame asked for and taken: its size and the memory it was written to.
fn one_frame(
    koema_comp: &mut Headless,
    c: &mut TestClient,
    session: &(Session, ExtImageCopyCaptureSessionV1),
) -> ((u32, u32), OwnedFd, Frame) {
    let size = *session.0.lock().unwrap().sizes.last().unwrap();
    let (fd, buffer) = buffer_for(c, size.0, size.1);
    let (told, frame) = ask(koema_comp, c, &session.1, &buffer, (size.0 as i32, size.1 as i32));
    draw(koema_comp);
    koema_comp.roundtrip(c);
    // the next one may be asked
    frame.destroy();
    koema_comp.roundtrip(c);
    (size, fd, told)
}

#[test]
fn the_window_chosen_is_all_the_program_gets_covered_or_partly_off_the_monitor_with_its_moldura_and_no_shadow()
 {
    let mut koema_comp = Headless::new();
    let orange = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (100, 100));
    let window = koema_comp.window(&orange);
    let (mut c, list, _object) = listening(&mut koema_comp);
    let session = share(&mut koema_comp, &mut c, &list, "Laranja");
    let frame = window.geometry().size;
    let bar = window.title_bar_height();
    assert_eq!(
        *session.0.lock().unwrap().sizes.last().unwrap(),
        (frame.w as u32, frame.h as u32)
    );

    // another window in front of it, over the whole of it and more
    let _green = painted(&mut koema_comp, "Verde", GREEN, (60, 60));
    let (size, fd, told) = one_frame(&mut koema_comp, &mut c, &session);
    assert!(told.lock().unwrap().ready, "{:?}", told.lock().unwrap());
    // the size is the window's, Moldura included and no shadow around it
    assert_eq!(size, (frame.w as u32, frame.h as u32));
    only_the_window(&fd, size.0 as i32, size.1 as i32, bar, ORANGE_RGB);
    assert_eq!(told.lock().unwrap().transform, Some(0));

    // most of it off the monitor: the picture is the same whole
    let mut orange = orange;
    koema_comp.place(&orange, W as i32 - 60, 500);
    repaint(&mut koema_comp, &mut orange, [0, 128, 255, 255], (400, 300));
    let (size, fd, told) = one_frame(&mut koema_comp, &mut c, &session);
    assert!(told.lock().unwrap().ready, "{:?}", told.lock().unwrap());
    assert_eq!(size, (frame.w as u32, frame.h as u32));
    only_the_window(&fd, size.0 as i32, size.1 as i32, bar, ORANGE_RGB);
}

#[test]
fn at_a_fractional_scale_the_picture_is_the_window_in_pixels_of_its_monitor() {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    koema_comp.state.set_output_scale(&output, 1.5);
    let mut orange = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (100, 100));
    let window = koema_comp.window(&orange);
    let (mut c, list, _object) = listening(&mut koema_comp);
    let session = share(&mut koema_comp, &mut c, &list, "Laranja");
    let frame = window.geometry().size;
    let wanted = (
        (f64::from(frame.w) * 1.5).round() as u32,
        (f64::from(frame.h) * 1.5).round() as u32,
    );
    assert_eq!(*session.0.lock().unwrap().sizes.last().unwrap(), wanted);
    repaint(&mut koema_comp, &mut orange, [0, 128, 255, 255], (400, 300));
    let (size, fd, told) = one_frame(&mut koema_comp, &mut c, &session);
    assert!(told.lock().unwrap().ready, "{:?}", told.lock().unwrap());
    assert_eq!(size, wanted);
    let bar = (f64::from(window.title_bar_height()) * 1.5).ceil() as i32;
    only_the_window(&fd, size.0 as i32, size.1 as i32, bar + 2, ORANGE_RGB);
}

#[test]
fn the_window_is_given_when_minimised_on_a_hidden_workspace_and_at_a_fractional_scale() {
    let mut koema_comp = Headless::new();
    let mut orange = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (100, 100));
    let window = koema_comp.window(&orange);
    let (mut c, list, _object) = listening(&mut koema_comp);
    let session = share(&mut koema_comp, &mut c, &list, "Laranja");
    let bar = window.title_bar_height();

    // minimised: the last picture is what the program gets
    koema_comp.state.minimize_window(&window);
    koema_comp.sync(&mut [&mut orange]);
    koema_comp.roundtrip(&mut c);
    let (size, fd, told) = one_frame(&mut koema_comp, &mut c, &session);
    assert!(
        told.lock().unwrap().ready,
        "minimised: {:?}",
        told.lock().unwrap()
    );
    only_the_window(&fd, size.0 as i32, size.1 as i32, bar, ORANGE_RGB);

    // on a workspace not shown, and the window changing colour while it is
    let reply = koema_comp::query::answer(&mut koema_comp.state, br#"{"command":"new-workspace"}"#);
    assert!(String::from_utf8(reply).unwrap().contains("ok"));
    koema_comp.sync(&mut [&mut orange]);
    repaint(&mut koema_comp, &mut orange, GREEN, (400, 300));
    let (size, fd, told) = one_frame(&mut koema_comp, &mut c, &session);
    assert!(told.lock().unwrap().ready, "hidden: {:?}", told.lock().unwrap());
    only_the_window(&fd, size.0 as i32, size.1 as i32, bar, (0, 200, 0));
}

#[test]
fn a_full_screen_window_is_given_without_a_moldura() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_decorated_app(400, 300, None);
    app.toplevel.set_title("Jogo".into());
    app.toplevel.set_fullscreen(None);
    koema_comp.sync(&mut [&mut app]);
    let (width, height) = *app.client.events.toplevel_sizes.last().expect("a configure");
    let serial = *app.client.events.xdg_configures.last().expect("a configure");
    app.xdg_surface.ack_configure(serial);
    repaint(&mut koema_comp, &mut app, [0, 128, 255, 255], (width, height));
    let (mut c, list, _object) = listening(&mut koema_comp);
    let session = share(&mut koema_comp, &mut c, &list, "Jogo");
    let (size, fd, told) = one_frame(&mut koema_comp, &mut c, &session);
    assert!(told.lock().unwrap().ready, "{:?}", told.lock().unwrap());
    assert_eq!((size.0 as i32, size.1 as i32), (width, height));
    assert_eq!(copied(&fd, width, width / 2, 3), ORANGE_RGB, "no title bar");
    assert_eq!(copied(&fd, width, 3, height - 3), ORANGE_RGB);
}

#[test]
fn a_change_of_size_is_told_again_and_the_closing_of_the_window_ends_the_session() {
    let mut koema_comp = Headless::new();
    let mut app = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (100, 100));
    let (mut c, list, _object) = listening(&mut koema_comp);
    let session = share(&mut koema_comp, &mut c, &list, "Laranja");
    let (size, _fd, told) = one_frame(&mut koema_comp, &mut c, &session);
    assert!(told.lock().unwrap().ready);
    assert_eq!(session.0.lock().unwrap().sizes, [size]);

    // the window grows: the frame asked fails, the portal is told the new size, and a frame of it
    // is given
    let (fd, buffer) = buffer_for(&c, size.0, size.1);
    let (failed, frame) = ask(
        &mut koema_comp,
        &mut c,
        &session.1,
        &buffer,
        (size.0 as i32, size.1 as i32),
    );
    app.toplevel.set_min_size(0, 0);
    repaint(&mut koema_comp, &mut app, [0, 128, 255, 255], (500, 350));
    draw(&mut koema_comp);
    koema_comp.roundtrip(&mut c);
    assert_eq!(
        failed.lock().unwrap().failed,
        Some(FailureReason::BufferConstraints)
    );
    let sizes = session.0.lock().unwrap().sizes.clone();
    assert_eq!(sizes.len(), 2, "{sizes:?}");
    assert_eq!(sizes[1].0, 500, "the new width");
    frame.destroy();
    koema_comp.roundtrip(&mut c);
    drop(fd);
    let (size, fd, told) = one_frame(&mut koema_comp, &mut c, &session);
    assert!(told.lock().unwrap().ready, "{:?}", told.lock().unwrap());
    assert_eq!(size, sizes[1]);
    assert_eq!(copied(&fd, size.0 as i32, 250, 200), ORANGE_RGB);

    // closed: the session is over
    app.decoration.as_ref().unwrap().destroy();
    app.toplevel.destroy();
    app.xdg_surface.destroy();
    app.surface.destroy();
    koema_comp.roundtrip(&mut app.client);
    koema_comp.roundtrip(&mut c);
    assert!(session.0.lock().unwrap().stopped);
}

#[test]
fn locked_nothing_of_the_window_is_given_and_the_frame_waits_for_the_unlock() {
    let mut koema_comp = Headless::new();
    let _app = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (100, 100));
    let (mut c, list, _object) = listening(&mut koema_comp);
    let session = share(&mut koema_comp, &mut c, &list, "Laranja");
    let size = *session.0.lock().unwrap().sizes.last().unwrap();
    let (fd, buffer) = buffer_for(&c, size.0, size.1);
    let (waiting, _frame) = ask(
        &mut koema_comp,
        &mut c,
        &session.1,
        &buffer,
        (size.0 as i32, size.1 as i32),
    );
    let mut screen = koema_comp.lock_session();
    koema_comp.roundtrip(&mut c);
    draw(&mut koema_comp);
    koema_comp.roundtrip(&mut c);
    {
        let told = waiting.lock().unwrap();
        assert!(!told.ready && told.failed.is_none(), "it waits: {told:?}");
    }
    assert_eq!(
        copied(&fd, size.0 as i32, 200, 200),
        (0, 0, 0),
        "nothing was written"
    );
    screen.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut screen.client);
    draw(&mut koema_comp);
    koema_comp.roundtrip(&mut c);
    assert!(waiting.lock().unwrap().ready);
    assert_eq!(copied(&fd, size.0 as i32, 200, 200), ORANGE_RGB);
}

/// How long after its last frame a window that does not change is given another.
const AT_REST: std::time::Duration = std::time::Duration::from_secs(1);

/// Ten frames of a session while an app keeps painting, the redraw checks one after the other as
/// Koema Comp's loop makes them: none sooner than a pace of `fps` after the one before, and none
/// still waiting at a check that began that long after it. Only what is sure however long this
/// machine takes over each step is asserted; one so slow that the pace never had to hold a frame back
/// is told in the output (`--show-output`), as that run says nothing of the pace.
fn given_at(
    koema_comp: &mut Headless,
    c: &mut TestClient,
    session: &(Session, ExtImageCopyCaptureSessionV1),
    app: &mut App,
    fps: u32,
) {
    let pace = std::time::Duration::from_secs(1) / fps;
    let size = *session.0.lock().unwrap().sizes.last().unwrap();
    let (_fd, buffer) = buffer_for(c, size.0, size.1);
    let mut renderer = software_renderer();
    // the last frame's: the time the compositor put on it, and when this test had seen it
    let mut last: Option<(std::time::Duration, std::time::Instant)> = None;
    // the checks that found a frame held back, and the gaps shorter than a pace of 30 lets through
    let (mut held, mut short) = (0, 0);
    for at in 0..10 {
        let colour = if at % 2 == 0 { [0, 128, 255, 255] } else { GREEN };
        repaint(koema_comp, app, colour, (400, 300));
        let (told, frame) = ask(koema_comp, c, &session.1, &buffer, (size.0 as i32, size.1 as i32));
        loop {
            let begun = std::time::Instant::now();
            render(koema_comp, &mut BackgroundEffects::default(), &mut renderer);
            koema_comp.roundtrip(c);
            if told.lock().unwrap().ready {
                break;
            }
            let (_, seen) = last.expect("the first frame is given at once");
            assert!(
                begun - seen < pace,
                "frame {at} not given {:?} after the last, at {fps} a second",
                begun - seen
            );
            held += 1;
        }
        let time = told.lock().unwrap().time.expect("a ready frame has its time");
        if let Some((before, _)) = last {
            // a little less: the time is put on the frame just after the one the pace runs from
            let gap = time - before;
            assert!(gap >= pace.mul_f32(0.85), "frame {at} {gap:?} after the last, at {fps} a second");
            short += u32::from(gap.as_millis() < 28);
        }
        last = Some((time, std::time::Instant::now()));
        frame.destroy();
        koema_comp.roundtrip(c);
    }
    if held == 0 || (fps > 30 && short == 0) {
        println!(
            "PACE NOT JUDGED: {fps} a second, {held} checks held a frame back, {short} gaps under 28 ms"
        );
    }
}

#[test]
fn a_session_is_given_at_most_thirty_frames_a_second_or_sixty_if_the_chooser_said_so() {
    let mut koema_comp = Headless::new();
    let mut app = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (100, 100));
    let (mut c, list, _object) = listening(&mut koema_comp);
    // nobody said: 30
    let slow = share(&mut koema_comp, &mut c, &list, "Laranja");
    given_at(&mut koema_comp, &mut c, &slow, &mut app, 30);

    // the Painel's chooser says 60: the next session has it, and only that one
    let reply = koema_comp::query::answer_from(
        &mut koema_comp.state,
        br#"{"command":"screen-share-rate","fps":60}"#,
        true,
    );
    assert!(String::from_utf8(reply).unwrap().contains("ok"));
    let fast = share(&mut koema_comp, &mut c, &list, "Laranja");
    let later = share(&mut koema_comp, &mut c, &list, "Laranja");
    given_at(&mut koema_comp, &mut c, &fast, &mut app, 60);
    given_at(&mut koema_comp, &mut c, &later, &mut app, 30);
}

#[test]
fn only_the_painel_may_say_the_pace_and_only_thirty_or_sixty() {
    let mut koema_comp = Headless::new();
    let mut app = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (100, 100));
    let (mut c, list, _object) = listening(&mut koema_comp);
    let refused = koema_comp::query::answer_from(
        &mut koema_comp.state,
        br#"{"command":"screen-share-rate","fps":60}"#,
        false,
    );
    assert!(String::from_utf8(refused).unwrap().contains("error"));
    let odd = koema_comp::query::answer_from(
        &mut koema_comp.state,
        br#"{"command":"screen-share-rate","fps":144}"#,
        true,
    );
    assert!(String::from_utf8(odd).unwrap().contains("error"));
    let session = share(&mut koema_comp, &mut c, &list, "Laranja");
    given_at(&mut koema_comp, &mut c, &session, &mut app, 30);
}

/// An X11 window, through XWayland.
#[test]
fn an_x11_window_is_given_like_any_other() {
    let mut koema_comp = crate::common::x11::XHeadless::new();
    let app = koema_comp.open_x11_app("X11", true);
    let _window = koema_comp.x11_window(&app).expect("the X11 window");
    let (mut c, list, _object) = listening(&mut koema_comp);
    for _ in 0..20 {
        koema_comp.pump();
    }
    koema_comp.roundtrip(&mut c);
    assert_eq!(open(&list).iter().filter(|(title, _)| title == "X11").count(), 1);
    let session = share(&mut koema_comp, &mut c, &list, "X11");
    let (size, fd, told) = one_frame(&mut koema_comp, &mut c, &session);
    assert!(told.lock().unwrap().ready, "{:?}", told.lock().unwrap());
    // the harness paints its background red
    assert_eq!(
        copied(&fd, size.0 as i32, size.0 as i32 / 2, size.1 as i32 * 2 / 3),
        (255, 0, 0)
    );
}

/// What a frame of a window costs on the software renderer, over what a redraw check does anyway:
/// printed, to be read with `--nocapture`; only a loose limit is asserted.
#[test]
fn a_frame_of_a_window_is_quick_to_take() {
    let mut koema_comp = Headless::new();
    let mut app = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (100, 100));
    let (mut c, list, _object) = listening(&mut koema_comp);
    let session = share(&mut koema_comp, &mut c, &list, "Laranja");
    let size = *session.0.lock().unwrap().sizes.last().unwrap();
    let (_fd, buffer) = buffer_for(&c, size.0, size.1);
    let (mut with, mut without) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
    let rounds = 30;
    for round in 0..rounds {
        let colour = if round % 2 == 0 { GREEN } else { [0, 128, 255, 255] };
        repaint(&mut koema_comp, &mut app, colour, (400, 300));
        std::thread::sleep(std::time::Duration::from_millis(40));
        let started = std::time::Instant::now();
        render(
            &mut koema_comp,
            &mut BackgroundEffects::default(),
            &mut software_renderer(),
        );
        without += started.elapsed();
        let (told, frame) = ask(
            &mut koema_comp,
            &mut c,
            &session.1,
            &buffer,
            (size.0 as i32, size.1 as i32),
        );
        let started = std::time::Instant::now();
        render(
            &mut koema_comp,
            &mut BackgroundEffects::default(),
            &mut software_renderer(),
        );
        with += started.elapsed();
        koema_comp.roundtrip(&mut c);
        assert!(told.lock().unwrap().ready);
        frame.destroy();
        koema_comp.roundtrip(&mut c);
    }
    let extra = (with.saturating_sub(without)) / rounds;
    eprintln!(
        "a frame of a 400x300 window on the software renderer: a redraw check takes {:?} without it and {:?} with it ({extra:?} over)",
        without / rounds,
        with / rounds
    );
    assert!(extra.as_millis() < 100, "{extra:?}");
}

// ---- the pointer and the corners of a shared window

/// The whole of a frame of `size` in the memory of `fd`, four bytes a pixel.
fn bytes(fd: &OwnedFd, size: (u32, u32)) -> Vec<u8> {
    let mut file = std::fs::File::from(fd.try_clone().unwrap());
    let mut all = vec![0; (size.0 * size.1 * 4) as usize];
    file.seek(std::io::SeekFrom::Start(0)).unwrap();
    file.read_exact(&mut all).unwrap();
    all
}

/// Where a window's frame has something other than `ORANGE_RGB` in the box of `radius` pixels
/// around (x, y): the smallest rectangle (left, top, right, bottom), if any.
fn not_orange(
    fd: &OwnedFd,
    size: (u32, u32),
    (x, y): (i32, i32),
    radius: i32,
) -> Option<(i32, i32, i32, i32)> {
    let mut found: Option<(i32, i32, i32, i32)> = None;
    for py in (y - radius).max(0)..(y + radius).min(size.1 as i32) {
        for px in (x - radius).max(0)..(x + radius).min(size.0 as i32) {
            if copied(fd, size.0 as i32, px, py) != ORANGE_RGB {
                let (l, t, r, b) = found.unwrap_or((px, py, px, py));
                found = Some((l.min(px), t.min(py), r.max(px), b.max(py)));
            }
        }
    }
    found
}

/// A window shared by two sessions, one painting the pointer and one not, and the monitor too:
/// what each gave of the same moment.
struct Pair {
    koema_comp: Headless,
    c: TestClient,
    with: (Session, ExtImageCopyCaptureSessionV1),
    without: (Session, ExtImageCopyCaptureSessionV1),
    window: koema_comp::window::WindowElement,
    app: App,
    list: List,
    _object: ExtForeignToplevelListV1,
}

/// The orange window at (100, 100) of a monitor at `scale`, the pointer drawn by Koema Comp itself.
fn pair(scale: f64) -> Pair {
    let mut koema_comp = Headless::new();
    if scale != 1.0 {
        let output = koema_comp.output.clone();
        koema_comp.state.set_output_scale(&output, scale);
    }
    koema_comp.state.cursor.draw(Some("koema-no-such-theme"), 24);
    let mut app = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (100, 100));
    repaint(&mut koema_comp, &mut app, [0, 128, 255, 255], (400, 300));
    let window = koema_comp.window(&app);
    let (mut c, list, object) = listening(&mut koema_comp);
    let with = share_with(&mut koema_comp, &mut c, &list, "Laranja", Options::PaintCursors);
    let without = share(&mut koema_comp, &mut c, &list, "Laranja");
    Pair {
        koema_comp,
        c,
        with,
        without,
        window,
        app,
        list,
        _object: object,
    }
}

impl Pair {
    /// The window's top left corner on the monitor.
    fn corner(&self) -> (i32, i32) {
        let at = self
            .koema_comp
            .state
            .space
            .element_geometry(&self.window)
            .unwrap()
            .loc;
        (at.x, at.y)
    }

    /// The pointer at `(x, y)` from the window's top left corner.
    fn point(&mut self, (x, y): (f64, f64)) {
        let (cx, cy) = self.corner();
        self.koema_comp.motion(f64::from(cx) + x, f64::from(cy) + y);
    }

    /// A frame of a new session of each kind (a session is given a frame only when something
    /// changed since its last), and the size.
    fn frames(&mut self) -> ((u32, u32), OwnedFd, OwnedFd) {
        let with = share_with(
            &mut self.koema_comp,
            &mut self.c,
            &self.list,
            "Laranja",
            Options::PaintCursors,
        );
        let without = share(&mut self.koema_comp, &mut self.c, &self.list, "Laranja");
        let (size, with, told) = one_frame(&mut self.koema_comp, &mut self.c, &with);
        assert!(told.lock().unwrap().ready, "{:?}", told.lock().unwrap());
        let (_, without, told) = one_frame(&mut self.koema_comp, &mut self.c, &without);
        assert!(told.lock().unwrap().ready, "{:?}", told.lock().unwrap());
        (size, with, without)
    }

    /// A redraw check, a pace after the last one.
    fn check(&mut self, renderer: &mut GlesRenderer) {
        std::thread::sleep(std::time::Duration::from_millis(40));
        render(&mut self.koema_comp, &mut BackgroundEffects::default(), renderer);
        self.koema_comp.roundtrip(&mut self.c);
    }

    /// The first frame of the session with the pointer that the pair was made with: the size, and
    /// when it was given.
    fn first_frame(&mut self, renderer: &mut GlesRenderer) -> ((u32, u32), std::time::Duration) {
        let size = *self.with.0.lock().unwrap().sizes.last().unwrap();
        let (_fd, buffer) = buffer_for(&self.c, size.0, size.1);
        let shape = (size.0 as i32, size.1 as i32);
        let (told, frame) = ask(&mut self.koema_comp, &mut self.c, &self.with.1, &buffer, shape);
        self.check(renderer);
        frame.destroy();
        self.koema_comp.roundtrip(&mut self.c);
        (size, time_of(&told))
    }
}

/// When the compositor gave `told`, which is ready, by its own clock.
fn time_of(told: &Frame) -> std::time::Duration {
    let told = told.lock().unwrap();
    assert!(told.ready, "{told:?}");
    told.time.expect("a ready frame has its time")
}

/// Whether the two frames are the same pixel for pixel.
fn same(size: (u32, u32), a: &OwnedFd, b: &OwnedFd) -> bool {
    bytes(a, size) == bytes(b, size)
}

fn the_pointer_over_the_window_is_in_its_frame_in_the_right_place_and_size(scale: f64) {
    let mut p = pair(scale);
    // over the content, 200 x 150 from the window's corner; the monitor is asked in the same draw
    let monitor = session(&mut p.koema_comp, &mut p.c, Options::PaintCursors);
    p.point((200.0, 150.0));
    let (mfd, mbuffer) = buffer_for(&p.c, W, H);
    let (mtold, _mframe) = ask(
        &mut p.koema_comp,
        &mut p.c,
        &monitor.1,
        &mbuffer,
        (W as i32, H as i32),
    );
    let (size, with, without) = p.frames();
    assert!(mtold.lock().unwrap().ready);
    let (cx, cy) = p.corner();
    let (ox, oy) = (
        (f64::from(cx) * scale).round() as i32,
        (f64::from(cy) * scale).round() as i32,
    );
    let hot = ((200.0 * scale).round() as i32, (150.0 * scale).round() as i32);

    assert_eq!(
        not_orange(&without, size, hot, 60),
        None,
        "the session that did not ask has none"
    );
    let (l, t, r, b) = not_orange(&with, size, hot, 60).expect("the pointer is in the frame");
    // the pointer's picture is a few dozen logical pixels and its hotspot is inside it
    let reach = (40.0 * scale).ceil() as i32;
    assert!(
        l >= hot.0 - reach && t >= hot.1 - reach,
        "starts at ({l}, {t}) for {hot:?}"
    );
    assert!(
        r <= hot.0 + reach && b <= hot.1 + reach,
        "ends at ({r}, {b}) for {hot:?}"
    );
    assert!(
        l <= hot.0 && t <= hot.1 && r >= hot.0 && b >= hot.1,
        "the hotspot is in it: ({l}, {t}, {r}, {b})"
    );
    // exactly the pointer the monitor shows, at the same pixels
    for y in (hot.1 - 40)..(hot.1 + 40) {
        for x in (hot.0 - 40)..(hot.0 + 40) {
            assert_eq!(
                copied(&with, size.0 as i32, x, y),
                copied(&mfd, W as i32, x + ox, y + oy),
                "at ({x}, {y})"
            );
        }
    }
}

#[test]
fn the_pointer_over_the_window_is_in_its_frame_at_scale_one() {
    the_pointer_over_the_window_is_in_its_frame_in_the_right_place_and_size(1.0);
}

#[test]
fn the_pointer_over_the_window_is_in_its_frame_at_a_fractional_scale() {
    the_pointer_over_the_window_is_in_its_frame_in_the_right_place_and_size(1.5);
}

#[test]
fn the_pointer_outside_the_window_tells_nothing_not_even_by_its_picture_reaching_in() {
    let mut p = pair(1.0);
    let reference = {
        p.point((200.0, 150.0));
        let (_, _, without) = p.frames();
        without
    };
    // far from it, just off each edge (its picture would reach in from the left and the top), and
    // on the monitor's far corner
    for (x, y) in [
        (-3.0, 100.0),
        (100.0, -3.0),
        (-1.0, -1.0),
        (-300.0, 400.0),
        (900.0, 500.0),
    ] {
        p.point((x, y));
        let (size, with, without) = p.frames();
        assert!(
            same(size, &with, &without),
            "the pointer at ({x}, {y}) is in the frame"
        );
        assert!(same(size, &without, &reference));
    }
    // right of and below it, past the edge
    let (w, h) = (p.window.geometry().size.w, p.window.geometry().size.h);
    for (x, y) in [(f64::from(w) + 1.0, 100.0), (100.0, f64::from(h) + 1.0)] {
        p.point((x, y));
        let (size, with, without) = p.frames();
        assert!(
            same(size, &with, &without),
            "the pointer at ({x}, {y}) is in the frame"
        );
    }
    // and the control: inside it, it is
    p.point((200.0, 150.0));
    let (size, with, without) = p.frames();
    assert!(!same(size, &with, &without));
}

#[test]
fn the_pointer_over_a_window_that_covers_the_shared_one_is_not_in_its_frame() {
    let mut p = pair(1.0);
    // a green window in front, over a part of the orange one and beyond
    let _green = painted(&mut p.koema_comp, "Verde", GREEN, (150, 150));
    p.koema_comp.roundtrip(&mut p.c);
    // the pointer over the green one, where the orange one is under it too
    p.point((200.0, 150.0));
    let (size, with, without) = p.frames();
    assert!(
        same(size, &with, &without),
        "the pointer is over the green window"
    );
    // over the part of the orange one that nothing covers
    p.point((20.0, 150.0));
    let (size, with, without) = p.frames();
    assert!(
        !same(size, &with, &without),
        "nothing covers it there: the pointer is shown"
    );
}

#[test]
fn the_pointer_over_the_moldura_is_in_the_frame_and_a_bar_in_front_covers_it() {
    let mut p = pair(1.0);
    p.point((100.0, 4.0));
    let (size, with, without) = p.frames();
    assert!(!same(size, &with, &without), "over the title bar");
    // a panel of the shell in front of the window, over it
    let mut shell = p.koema_comp.connect_shell();
    let _bar = open_bar(&mut p.koema_comp, &mut shell);
    let (bar_x, bar_y) = (f64::from(p.corner().0) + 100.0, 700.0);
    p.koema_comp.motion(bar_x, bar_y);
    let (size, with, without) = p.frames();
    assert!(
        same(size, &with, &without),
        "nothing is shown for a pointer off the window"
    );
}

#[test]
fn the_pointer_moving_over_the_window_brings_a_frame_at_the_pace_and_leaving_it_brings_the_last() {
    let started = std::time::Instant::now();
    let mut laps = 1;
    while !the_pointer_moves_and_leaves() {
        assert!(
            started.elapsed().as_secs() < 120,
            "nothing was judged in two minutes ({laps} laps): this machine was too busy. Run it alone; \
             if it says so on an idle machine, the redraw checks have become slow"
        );
        laps += 1;
    }
    println!("THE POINTER JUDGED in lap {laps}");
}

/// Whether `told` was given because the window was at rest for [`AT_REST`] since the frame of
/// `last`, by the compositor's clock, and so says nothing of the pointer. A little less counts: the
/// time is put on a frame just after the one the second runs from.
fn given_for_rest(told: &Frame, last: std::time::Duration) -> bool {
    told.lock().unwrap().ready && time_of(told) - last >= AT_REST.mul_f32(0.9)
}

/// One lap of the test above; `false` if this machine took so long that a frame came only because
/// the window was at rest.
fn the_pointer_moves_and_leaves() -> bool {
    let mut p = pair(1.0);
    p.point((100.0, 100.0));
    let size = *p.with.0.lock().unwrap().sizes.last().unwrap();
    let shape = (size.0 as i32, size.1 as i32);
    let mut renderer = software_renderer();
    // its first check, the slow one, is before any frame is asked for
    p.check(&mut renderer);
    let (first, buffer) = buffer_for(&p.c, size.0, size.1);
    let (_other, buffer_other) = buffer_for(&p.c, size.0, size.1);
    let (told, f_with) = ask(&mut p.koema_comp, &mut p.c, &p.with.1, &buffer, shape);
    let (told_without, f_without) = ask(&mut p.koema_comp, &mut p.c, &p.without.1, &buffer_other, shape);
    p.check(&mut renderer);
    let (last, last_without) = (time_of(&told), time_of(&told_without));
    f_with.destroy();
    f_without.destroy();
    p.koema_comp.roundtrip(&mut p.c);
    let (over, buffer) = buffer_for(&p.c, size.0, size.1);
    let (still, f_with) = ask(&mut p.koema_comp, &mut p.c, &p.with.1, &buffer, shape);
    let (still_without, f_without) = ask(&mut p.koema_comp, &mut p.c, &p.without.1, &buffer_other, shape);
    p.check(&mut renderer);
    if given_for_rest(&still, last) || given_for_rest(&still_without, last_without) {
        return false;
    }
    assert!(
        !still.lock().unwrap().ready,
        "the pointer did not move: nothing to give"
    );
    // it moves over the window
    p.point((220.0, 160.0));
    p.check(&mut renderer);
    if given_for_rest(&still, last) || given_for_rest(&still_without, last_without) {
        return false;
    }
    assert!(still.lock().unwrap().ready, "a new frame for the pointer moving");
    assert!(
        !still_without.lock().unwrap().ready,
        "and none for the session that does not paint it"
    );
    let last = time_of(&still);
    f_with.destroy();
    f_without.destroy();
    p.koema_comp.roundtrip(&mut p.c);
    // it leaves the window: the next frame has no pointer
    let (off, buffer) = buffer_for(&p.c, size.0, size.1);
    let (gone, f_gone) = ask(&mut p.koema_comp, &mut p.c, &p.with.1, &buffer, shape);
    p.point((-200.0, 150.0));
    p.check(&mut renderer);
    if given_for_rest(&gone, last) {
        return false;
    }
    assert!(
        gone.lock().unwrap().ready,
        "the pointer that left is gone from the next frame"
    );
    let last = time_of(&gone);
    f_gone.destroy();
    p.koema_comp.roundtrip(&mut p.c);
    // and once gone, moving outside gives nothing more
    let (_, buffer) = buffer_for(&p.c, size.0, size.1);
    let (more, _f) = ask(&mut p.koema_comp, &mut p.c, &p.with.1, &buffer, shape);
    p.point((-250.0, 160.0));
    p.check(&mut renderer);
    if given_for_rest(&more, last) {
        return false;
    }
    assert!(
        !more.lock().unwrap().ready,
        "a pointer moving off the window is not told"
    );
    assert!(!same(size, &over, &first), "it is somewhere else");
    assert_eq!(not_orange(&off, size, (220, 160), 60), None, "no pointer in it");
    true
}

#[test]
fn locked_the_pointer_is_not_drawn_and_nothing_is_given_for_a_window() {
    let mut p = pair(1.0);
    p.point((200.0, 150.0));
    let size = *p.with.0.lock().unwrap().sizes.last().unwrap();
    let (fd, buffer) = buffer_for(&p.c, size.0, size.1);
    let (waiting, _frame) = ask(
        &mut p.koema_comp,
        &mut p.c,
        &p.with.1,
        &buffer,
        (size.0 as i32, size.1 as i32),
    );
    let mut screen = p.koema_comp.lock_session();
    p.koema_comp.roundtrip(&mut p.c);
    draw(&mut p.koema_comp);
    p.koema_comp.roundtrip(&mut p.c);
    assert!(!waiting.lock().unwrap().ready);
    assert!(
        bytes(&fd, size).iter().all(|byte| *byte == 0),
        "nothing was written"
    );
    screen.lock.unlock_and_destroy();
    p.koema_comp.roundtrip(&mut screen.client);
    draw(&mut p.koema_comp);
    p.koema_comp.roundtrip(&mut p.c);
    assert!(waiting.lock().unwrap().ready);
    let _ = (&p.list, &p.app);
}

fn corners_are_the_windows_own(scale: f64) {
    let mut p = pair(scale);
    p.point((-100.0, -100.0));
    let monitor = session(&mut p.koema_comp, &mut p.c, Options::empty());
    let (mfd, mbuffer) = buffer_for(&p.c, W, H);
    let (_mtold, _mframe) = ask(
        &mut p.koema_comp,
        &mut p.c,
        &monitor.1,
        &mbuffer,
        (W as i32, H as i32),
    );
    let (size, _, frame) = p.frames();
    let (w, h) = (size.0 as i32, size.1 as i32);
    let at = |x, y| copied(&frame, w, x, y);
    let black = (0, 0, 0);
    // each tip is what the edge it ends is, and not black: the border (or the title bar) goes to it
    for (tip, along) in [
        ((0, 0), (20, 0)),
        ((w - 1, 0), (w - 21, 0)),
        ((0, h - 1), (0, h - 21)),
        ((w - 1, h - 1), (w - 1, h - 21)),
    ] {
        assert_ne!(at(tip.0, tip.1), black, "the tip {tip:?} is black");
        assert_eq!(
            at(tip.0, tip.1),
            at(along.0, along.1),
            "the tip {tip:?} is not what its edge is"
        );
    }
    // on the screen the window keeps its rounded corners: the tip there is not the window's
    let (cx, cy) = p.corner();
    let (ox, oy) = (
        (f64::from(cx) * scale).round() as i32,
        (f64::from(cy) * scale).round() as i32,
    );
    assert_ne!(
        copied(&mfd, W as i32, ox + w - 1, oy + h - 1),
        at(w - 1, h - 1),
        "the screen shows it rounded"
    );
}

#[test]
fn the_corners_of_a_shared_window_are_square_and_not_black() {
    corners_are_the_windows_own(1.0);
}

#[test]
fn the_corners_of_a_shared_window_are_square_and_not_black_at_a_fractional_scale() {
    corners_are_the_windows_own(1.5);
}

#[test]
fn a_window_at_rest_is_given_a_frame_now_and_then_for_a_program_that_came_late() {
    let started = std::time::Instant::now();
    let mut laps = 1;
    while !the_window_stays_at_rest() {
        assert!(
            started.elapsed().as_secs() < 120,
            "nothing was judged in two minutes ({laps} laps): this machine was too busy. Run it alone; \
             if it says so on an idle machine, the redraw checks have become slow"
        );
        laps += 1;
    }
    println!("AT REST JUDGED in lap {laps}");
}

/// One lap of the test above; `false` if this machine took so long that the frame was due at the first
/// check, which does not say that one before its time gives nothing.
fn the_window_stays_at_rest() -> bool {
    let mut p = pair(1.0);
    let mut renderer = software_renderer();
    // its first check, the slow one, is before any frame is asked for
    p.check(&mut renderer);
    let (size, last) = p.first_frame(&mut renderer);
    let seen = std::time::Instant::now();
    let (_fd, buffer) = buffer_for(&p.c, size.0, size.1);
    let shape = (size.0 as i32, size.1 as i32);
    let (told, _frame) = ask(&mut p.koema_comp, &mut p.c, &p.with.1, &buffer, shape);
    // nothing changes: each redraw check gives nothing until the time comes, and then it gives,
    // whatever the time this machine takes from one to the next
    let mut gave_nothing = false;
    loop {
        let begun = std::time::Instant::now();
        p.check(&mut renderer);
        if told.lock().unwrap().ready {
            break;
        }
        gave_nothing = true;
        assert!(
            begun - seen < AT_REST,
            "a window at rest is still given a frame a second later"
        );
    }
    // a little less: the time is put on a frame just after the one the second runs from
    let gap = time_of(&told) - last;
    assert!(
        gap >= AT_REST.mul_f32(0.9),
        "nothing changed and it is early: {gap:?} after the last"
    );
    gave_nothing
}

/// A menu, or a popup of another type, of 60x30 painted `colour` (0xRRGGBB), made by the program
/// that owns `app`, at (x, y). It names `of` in `WM_TRANSIENT_FOR`, and says its type if `kind`
/// (the end of a `_NET_WM_WINDOW_TYPE_` name).
fn x11_popup(
    koema_comp: &mut XHeadless,
    app: &X11App,
    colour: u32,
    (x, y): (i32, i32),
    of: Option<u32>,
    kind: Option<&str>,
) -> u32 {
    let conn = &app.conn;
    let root = conn.setup().roots[0].root;
    let menu = conn.generate_id().unwrap();
    let aux = CreateWindowAux::new()
        .override_redirect(1)
        .background_pixel(colour);
    let class = WindowClass::INPUT_OUTPUT;
    conn.create_window(0, menu, root, x as i16, y as i16, 60, 30, 0, class, 0, &aux)
        .unwrap();
    if let Some(of) = of {
        let (property, kind) = (AtomEnum::WM_TRANSIENT_FOR, AtomEnum::WINDOW);
        conn.change_property32(PropMode::REPLACE, menu, property, kind, &[of])
            .unwrap();
    }
    if let Some(kind) = kind {
        let property = intern(conn, "_NET_WM_WINDOW_TYPE");
        let value = intern(conn, &format!("_NET_WM_WINDOW_TYPE_{kind}"));
        conn.change_property32(PropMode::REPLACE, menu, property, AtomEnum::ATOM, &[value])
            .unwrap();
    }
    conn.map_window(menu).unwrap();
    conn.flush().unwrap();
    koema_comp.pump_until("the menu to be shown", |k| {
        k.state.space.elements().any(|w| {
            w.x11_surface().is_some_and(|s| s.window_id() == menu)
                && w.wl_surface().is_some_and(|s| {
                    with_renderer_surface_state(&s, |state| state.buffer().is_some()).unwrap_or(false)
                })
        })
    });
    menu
}

/// The picture of a shared X11 window has the menus its own program opens over it, cut to the
/// window's rectangle, and nothing of another program: its menu on top, or the Barra de Tarefas.
#[test]
fn a_shared_x11_window_has_its_programs_menus_and_nothing_of_another_program() {
    let mut koema_comp = XHeadless::new();
    let app = koema_comp.open_x11_app("Compartilhada", false);
    let window = koema_comp.x11_window(&app).unwrap();
    let size = window.geometry().size;
    // its lower part behind the Barra de Tarefas
    let mut shell = koema_comp.connect();
    let _bar = open_bar(&mut koema_comp, &mut shell);
    let at = Point::from((100, OUTPUT_SIZE.1 - size.h));
    koema_comp.state.relocate_window(&window, at);
    let (mut c, list, _object) = listening(&mut koema_comp);
    let session = share(&mut koema_comp, &mut c, &list, "Compartilhada");

    let own = Some(app.window);
    let menu = x11_popup(&mut koema_comp, &app, 0x00c800, (at.x + 20, at.y + 60), own, None);
    // one of its own that sticks out of the window
    x11_popup(
        &mut koema_comp,
        &app,
        0x00c800,
        (at.x + size.w - 30, at.y + 60),
        own,
        None,
    );
    let other = koema_comp.open_x11_app("Outra", false);
    x11_popup(
        &mut koema_comp,
        &other,
        0x0000ff,
        (at.x + 60, at.y + 80),
        // it names the shared window as its own: the program alone tells that it is not
        own,
        None,
    );

    let (given, fd, told) = one_frame(&mut koema_comp, &mut c, &session);
    assert!(told.lock().unwrap().ready, "{:?}", told.lock().unwrap());
    assert_eq!(given, (size.w as u32, size.h as u32), "no bigger for a menu");
    let pixel = |x, y| copied(&fd, size.w, x, y);
    let (red, green) = ((255, 0, 0), (0, 200, 0));
    assert_eq!(pixel(30, 70), green, "its menu");
    assert_eq!(
        pixel(size.w - 5, 70),
        green,
        "the part inside of the one that sticks out"
    );
    assert_eq!(
        pixel(70, 85),
        green,
        "the other program's menu is over it: not in the picture"
    );
    assert_eq!(
        pixel(110, 100),
        red,
        "the other program's menu is over the window here"
    );
    assert_eq!(
        pixel(150, size.h - 10),
        red,
        "the Barra de Tarefas is over the window here"
    );

    // the pointer over its menu is in the picture too
    let (mut c2, list2, _object) = listening(&mut koema_comp);
    let pointed = share_with(
        &mut koema_comp,
        &mut c2,
        &list2,
        "Compartilhada",
        Options::PaintCursors,
    );
    koema_comp.motion(f64::from(at.x + 40), f64::from(at.y + 75));
    // the pointer's pictures, and Koema Comp's own shape: XWayland shows none for a program that sets none
    koema_comp.state.cursor.draw(Some("koema-no-such-theme"), 24);
    koema_comp.state.impose_cursor(Some(CursorIcon::Default));
    let (_, with_pointer, told) = one_frame(&mut koema_comp, &mut c2, &pointed);
    assert!(told.lock().unwrap().ready, "{:?}", told.lock().unwrap());
    assert!(
        (60..100).any(|y| (25..65).any(|x| copied(&with_pointer, size.w, x, y) != green)),
        "no pointer over the menu"
    );

    // closed, it leaves the picture
    app.conn.unmap_window(menu).unwrap();
    app.conn.flush().unwrap();
    koema_comp.pump_until("the menu to close", |k| {
        !k.state
            .space
            .elements()
            .any(|w| w.x11_surface().is_some_and(|s| s.window_id() == menu))
    });
    let (_, fd, _) = one_frame(&mut koema_comp, &mut c, &session);
    assert_eq!(copied(&fd, size.w, 30, 70), red);
}

/// A dialog is a window of its own, shared by itself: over its parent, it is not in the picture of
/// the parent, in Wayland and in X11.
#[test]
fn a_dialog_over_a_shared_window_is_not_in_its_picture() {
    let mut koema_comp = XHeadless::new();
    let mut parent = painted(&mut koema_comp, "Dona", GREEN, (100, 100));
    let c = &parent.client;
    let compositor: wayland_client::protocol::wl_compositor::WlCompositor = c.bind(6);
    let wm_base: xdg_wm_base::XdgWmBase = c.bind(6);
    let surface = compositor.create_surface(&c.qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &c.qh, ());
    let dialog = xdg_surface.get_toplevel(&c.qh, ());
    dialog.set_title("Filha".into());
    dialog.set_parent(Some(&parent.toplevel));
    surface.commit();
    koema_comp.roundtrip(&mut parent.client);
    xdg_surface.ack_configure(*parent.client.events.xdg_configures.last().unwrap());
    let blue = |_, _| [255, 0, 0, 255];
    let buffer = parent.client.painted_buffer(&parent.shm, 200, 100, Some(blue));
    surface.attach(Some(&buffer), 0, 0);
    surface.commit();
    koema_comp.roundtrip(&mut parent.client);

    let app = koema_comp.open_x11_app("Dona X11", false);
    let (conn, root) = (app.conn.clone(), app.conn.setup().roots[0].root);
    let child = conn.generate_id().unwrap();
    let aux = CreateWindowAux::new().background_pixel(0x0000ff);
    let class = WindowClass::INPUT_OUTPUT;
    conn.create_window(0, child, root, 0, 0, 100, 60, 0, class, 0, &aux)
        .unwrap();
    let (of, window) = (AtomEnum::WM_TRANSIENT_FOR, AtomEnum::WINDOW);
    conn.change_property32(PropMode::REPLACE, child, of, window, &[app.window])
        .unwrap();
    let (property, kind) = (AtomEnum::WM_NAME, AtomEnum::STRING);
    conn.change_property8(PropMode::REPLACE, child, property, kind, b"Filha X11")
        .unwrap();
    conn.map_window(child).unwrap();
    conn.flush().unwrap();
    let is_child = |w: &koema_comp::window::WindowElement| w.x11_surface().is_some_and(|s| s.window_id() == child);
    koema_comp.pump_until("the X11 dialog to be drawn", |k| {
        k.state.space.elements().any(|w| {
            is_child(w)
                && w.wl_surface().is_some_and(|s| {
                    with_renderer_surface_state(&s, |state| state.buffer().is_some()).unwrap_or(false)
                })
        })
    });

    let (mut c, list, _object) = listening(&mut koema_comp);
    let titled = |k: &XHeadless, title: &str| {
        let mut windows = k.state.space.elements();
        windows.find(|w| w.title() == title).unwrap().clone()
    };
    for (mother, daughter, colour) in [
        ("Dona", "Filha", (0, 200, 0)),
        ("Dona X11", "Filha X11", (255, 0, 0)),
    ] {
        let (below, above) = (titled(&koema_comp, mother), titled(&koema_comp, daughter));
        koema_comp.state.relocate_window(&below, (100, 100).into());
        koema_comp.state.relocate_window(&above, (120, 150).into());
        let session = share(&mut koema_comp, &mut c, &list, mother);
        let (size, fd, told) = one_frame(&mut koema_comp, &mut c, &session);
        assert!(told.lock().unwrap().ready, "{:?}", told.lock().unwrap());
        assert_eq!(copied(&fd, size.0 as i32, 50, 80), colour, "{daughter} over {mother}");
        // in the list, to be shared by itself, and it is what lies there
        let session = share(&mut koema_comp, &mut c, &list, daughter);
        let (size, fd, _) = one_frame(&mut koema_comp, &mut c, &session);
        assert_eq!(copied(&fd, size.0 as i32, 50, size.1 as i32 - 10), (0, 0, 255), "{daughter}");
    }
}

/// The bits of a window's id that tell its program are the X server's to say: one that takes more
/// programs gives each fewer ids, and with the usual bits two of them would pass for one.
#[cfg(debug_assertions)]
#[test]
fn the_menu_of_another_program_is_told_by_the_servers_own_mask() {
    let mut koema_comp = XHeadless::with_args(&["-maxclients", "2048"]);
    let app = koema_comp.open_x11_app("Compartilhada", false);
    let window = koema_comp.x11_window(&app).unwrap();
    koema_comp.state.relocate_window(&window, (0, 0).into());
    let other = koema_comp.open_x11_app("Outra", false);
    let usual = |id: u32| id & !0x1f_ffff;
    assert_eq!(usual(app.window), usual(other.window), "the mask is not another one");
    let (mut c, list, _object) = listening(&mut koema_comp);
    let session = share(&mut koema_comp, &mut c, &list, "Compartilhada");

    let of = Some(app.window);
    x11_popup(&mut koema_comp, &app, 0x00c800, (20, 60), of, None);
    x11_popup(&mut koema_comp, &other, 0x0000ff, (100, 60), of, None);

    let (size, fd, told) = one_frame(&mut koema_comp, &mut c, &session);
    assert!(told.lock().unwrap().ready, "{:?}", told.lock().unwrap());
    let pixel = |x, y| copied(&fd, size.0 as i32, x, y);
    assert_eq!(pixel(30, 70), (0, 200, 0), "its own menu");
    assert_eq!(pixel(110, 70), (255, 0, 0), "the other program's");
}

/// Which of a program's windows a popup is of: the one its chain of `WM_TRANSIENT_FOR` ends at,
/// submenus included, and the one with the keyboard when it ends at none. A bubble of
/// notification and what is being dragged are in no picture.
#[test]
fn a_popup_is_in_the_picture_of_the_window_it_is_of_and_of_no_other() {
    let mut koema_comp = XHeadless::new();
    let app = koema_comp.open_x11_app("Compartilhada", false);
    let first = koema_comp.x11_window(&app).unwrap();
    // a second window of the same program, which takes the keyboard
    let conn = app.conn.clone();
    let root = conn.setup().roots[0].root;
    let second = conn.generate_id().unwrap();
    let aux = CreateWindowAux::new().background_pixel(0xff0000);
    let class = WindowClass::INPUT_OUTPUT;
    conn.create_window(0, second, root, 0, 0, 300, 200, 0, class, 0, &aux)
        .unwrap();
    let (property, kind) = (AtomEnum::WM_NAME, AtomEnum::STRING);
    conn.change_property8(PropMode::REPLACE, second, property, kind, b"Segunda")
        .unwrap();
    conn.map_window(second).unwrap();
    conn.flush().unwrap();
    let shown = |k: &XHeadless| {
        let mut windows = k.state.space.elements();
        windows
            .find(|w| w.x11_surface().is_some_and(|s| s.window_id() == second) && w.wl_surface().is_some())
            .cloned()
    };
    koema_comp.pump_until("the second window", |k| {
        shown(k).is_some_and(|w| k.state.focused_window() == Some(w))
    });
    let other = shown(&koema_comp).unwrap();
    // both at one place, so that each popup lies over both
    koema_comp.state.relocate_window(&first, (0, 0).into());
    koema_comp.state.relocate_window(&other, (0, 0).into());
    let (mut c, list, _object) = listening(&mut koema_comp);
    let of_first = share(&mut koema_comp, &mut c, &list, "Compartilhada");
    let of_second = share(&mut koema_comp, &mut c, &list, "Segunda");

    let k = &mut koema_comp;
    let (green, blue) = (0x00c800, 0x0000ff);
    let menu = x11_popup(k, &app, green, (20, 40), Some(app.window), Some("POPUP_MENU"));
    x11_popup(k, &app, green, (90, 40), Some(menu), Some("POPUP_MENU"));
    let its = x11_popup(k, &app, blue, (20, 90), Some(second), Some("DROPDOWN_MENU"));
    x11_popup(k, &app, blue, (90, 90), Some(its), Some("MENU"));
    // of no window: GTK 3 names the root for a menu attached to nothing
    x11_popup(k, &app, blue, (20, 140), Some(root), Some("COMBO"));
    x11_popup(k, &app, blue, (90, 140), None, None);
    x11_popup(k, &app, blue, (180, 40), Some(app.window), Some("NOTIFICATION"));
    x11_popup(k, &app, green, (180, 90), Some(app.window), Some("TOOLTIP"));
    x11_popup(k, &app, blue, (180, 140), Some(app.window), Some("DND"));

    let mut seen = |session: &(Session, ExtImageCopyCaptureSessionV1)| {
        let (size, fd, told) = one_frame(&mut koema_comp, &mut c, session);
        assert!(told.lock().unwrap().ready, "{:?}", told.lock().unwrap());
        // menu, submenu | the second's menu and submenu | of no window, twice | bubble, tooltip, dragged
        [
            (30, 50),
            (100, 50),
            (30, 100),
            (100, 100),
            (30, 150),
            (100, 150),
            (190, 50),
            (190, 100),
            (190, 150),
        ]
        .map(|(x, y)| match copied(&fd, size.0 as i32, x, y) {
            (255, 0, 0) => '-',
            (0, 200, 0) => 'v',
            (0, 0, 255) => 'a',
            _ => '?',
        })
        .iter()
        .collect::<String>()
    };
    let both = (seen(&of_first), seen(&of_second));
    assert_eq!(both, ("vv-----v-".to_owned(), "--aaaa---".to_owned()));
}

/// A menu that would leave the window by its corner is put inside it while the window is shared,
/// and is whole in what is sent; before, after, and with only another window or the whole monitor
/// shared, it leaves the window.
#[test]
fn a_menu_of_a_window_that_is_shared_is_kept_inside_it() {
    let mut koema_comp = Headless::new();
    let mut orange = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (100, 100));
    let mut green = painted(&mut koema_comp, "Verde", GREEN, (600, 100));
    let bar = koema_comp.window(&orange).title_bar_height();
    let (mut c, list, _object) = listening(&mut koema_comp);
    let asked = |koema_comp: &mut Headless, app: &mut App| {
        let parent = app.xdg_surface.clone();
        let (menu, put) = menu(koema_comp, app, &parent, (390, 290), (150, 80), SLIDE);
        menu.destroy();
        koema_comp.roundtrip(&mut app.client);
        put
    };
    let outside = (390, 290, 150, 80);
    assert_eq!(asked(&mut koema_comp, &mut orange), outside, "nothing is shared");

    let output = koema_comp.output.clone();
    let whole = session(&mut koema_comp, &mut c, Options::empty());
    assert_eq!(
        asked(&mut koema_comp, &mut orange),
        outside,
        "{} is shared",
        output.name()
    );
    whole.1.destroy();

    // one already open is not moved by the share that begins
    let parent = orange.xdg_surface.clone();
    let (open, _) = menu(
        &mut koema_comp,
        &mut orange,
        &parent,
        (390, 290),
        (150, 80),
        SLIDE,
    );
    let shared = share(&mut koema_comp, &mut c, &list, "Laranja");
    koema_comp.roundtrip(&mut orange.client);
    assert_eq!(orange.client.events.popup_geometry, None, "it stays where it is");
    open.destroy();
    koema_comp.roundtrip(&mut orange.client);

    assert_eq!(
        asked(&mut koema_comp, &mut green),
        outside,
        "another window is shared"
    );
    let (menu, put) = menu(
        &mut koema_comp,
        &mut orange,
        &parent,
        (390, 290),
        (150, 80),
        SLIDE,
    );
    assert_eq!(put, (250, 220, 150, 80), "at the corner of the window");
    let (size, fd, told) = one_frame(&mut koema_comp, &mut c, &shared);
    assert!(told.lock().unwrap().ready);
    for (x, y) in [(251, 221), (399 - 12, 221), (251, 299 - 1), (399 - 12, 299 - 12)] {
        assert_eq!(
            copied(&fd, size.0 as i32, x, y + bar),
            (255, 0, 0),
            "at ({x}, {y})"
        );
    }
    assert_eq!(copied(&fd, size.0 as i32, 240, 250 + bar), ORANGE_RGB);
    menu.destroy();
    koema_comp.roundtrip(&mut orange.client);

    shared.1.destroy();
    koema_comp.roundtrip(&mut c);
    assert_eq!(asked(&mut koema_comp, &mut orange), outside, "no longer shared");
}

/// A menu of a menu is kept in the window too, and one an app asks to have moved.
#[test]
fn a_menu_of_a_menu_and_a_menu_moved_by_its_app_are_kept_inside_the_shared_window() {
    use xdg_positioner::ConstraintAdjustment as May;
    let mut koema_comp = Headless::new();
    let mut orange = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (100, 100));
    let (mut c, list, _object) = listening(&mut koema_comp);
    let _shared = share(&mut koema_comp, &mut c, &list, "Laranja");
    let parent = orange.xdg_surface.clone();
    let (first, put) = menu(
        &mut koema_comp,
        &mut orange,
        &parent,
        (200, 100),
        (150, 80),
        SLIDE,
    );
    assert_eq!(put, (200, 100, 150, 80), "it fits where it was asked");
    // by the right edge of the first, with 50 px of room: slid until it fits
    let (sub, put) = menu(
        &mut koema_comp,
        &mut orange,
        &first.xdg_surface,
        (149, 10),
        (120, 60),
        May::SlideX | May::SlideY,
    );
    assert_eq!(put, (80, 10, 120, 60), "its right edge is the window's");
    sub.destroy();

    let wm_base: xdg_wm_base::XdgWmBase = orange.client.bind(6);
    let positioner = wm_base.create_positioner(&orange.client.qh, ());
    positioner.set_size(150, 80);
    positioner.set_anchor_rect(390, 290, 1, 1);
    positioner.set_anchor(xdg_positioner::Anchor::TopLeft);
    positioner.set_gravity(xdg_positioner::Gravity::BottomRight);
    positioner.set_constraint_adjustment(SLIDE);
    first.popup.reposition(&positioner, 1);
    koema_comp.roundtrip(&mut orange.client);
    assert_eq!(orange.client.events.popup_geometry, Some((250, 220, 150, 80)));
}

/// A menu of a menu that is not inside the shared window goes by the item it is of, wherever that is:
/// in the window it would be away from it.
#[test]
fn a_menu_of_a_menu_outside_the_shared_window_stays_by_its_item() {
    let mut koema_comp = Headless::new();
    let mut orange = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (100, 100));
    let (mut c, list, _object) = listening(&mut koema_comp);
    let parent = orange.xdg_surface.clone();
    let item = (149, 350);
    for before in [true, false] {
        // open before the share begins, or too big for the window, which its app does not shrink
        let shared = (!before).then(|| share(&mut koema_comp, &mut c, &list, "Laranja"));
        let (big, put) = menu(&mut koema_comp, &mut orange, &parent, (100, 20), (150, 400), SLIDE);
        assert_eq!(put, (100, 20, 150, 400));
        let _shared = shared.unwrap_or_else(|| share(&mut koema_comp, &mut c, &list, "Laranja"));
        let (sub, put) = menu(&mut koema_comp, &mut orange, &big.xdg_surface, item, (120, 40), SLIDE);
        assert_eq!(put, (149, 350, 120, 40), "open before the share: {before}");
        sub.destroy();
        big.destroy();
        koema_comp.roundtrip(&mut orange.client);
    }
}

/// On the second monitor too, and of a window across the two, in the part on its own.
#[test]
fn a_menu_is_kept_inside_the_shared_window_of_the_second_monitor() {
    let mut koema_comp = Headless::new();
    koema_comp.add_monitor("1", (1920, 1080));
    let mut orange = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (1500, 100));
    let (mut c, list, _object) = listening(&mut koema_comp);
    let _shared = share(&mut koema_comp, &mut c, &list, "Laranja");
    let parent = orange.xdg_surface.clone();
    let (first, put) = menu(&mut koema_comp, &mut orange, &parent, (390, 290), (150, 80), SLIDE);
    assert_eq!(put, (250, 220, 150, 80));
    first.destroy();
    koema_comp.place(&orange, 1180, 100);
    let (_, put) = menu(&mut koema_comp, &mut orange, &parent, (10, 50), (150, 80), SLIDE);
    assert_eq!(put, (100, 50, 150, 80), "the first monitor ends 100 px into the window");
}

/// A menu too big for the window is made smaller if its app lets it be; one that cannot fit, or
/// would be left with less than half of itself, is put as when nothing is shared.
#[test]
fn a_menu_too_big_for_the_shared_window_shrinks_or_leaves_it() {
    use xdg_positioner::ConstraintAdjustment as May;
    let mut koema_comp = Headless::new();
    let mut orange = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (100, 100));
    let bar = koema_comp.window(&orange).title_bar_height();
    let (mut c, list, _object) = listening(&mut koema_comp);
    let _shared = share(&mut koema_comp, &mut c, &list, "Laranja");
    let parent = orange.xdg_surface.clone();
    let mut asked = |koema_comp: &mut Headless, size, may| {
        let (menu, put) = menu(koema_comp, &mut orange, &parent, (100, 20), size, may);
        menu.destroy();
        koema_comp.roundtrip(&mut orange.client);
        put
    };
    let shrinks = SLIDE | May::ResizeX | May::ResizeY;
    assert_eq!(
        asked(&mut koema_comp, (150, 400), shrinks),
        (100, -bar, 150, 300 + bar),
        "as high as the window"
    );
    assert_eq!(
        asked(&mut koema_comp, (150, 400), SLIDE),
        (100, 20, 150, 400),
        "its app does not let it shrink"
    );
    assert_eq!(
        asked(&mut koema_comp, (150, 400), May::empty()),
        (100, 20, 150, 400),
        "nor be moved"
    );
    let tall = 2 * (300 + bar) + 2;
    let (_, _, _, height) = asked(&mut koema_comp, (150, tall), shrinks);
    assert!(height > 300 + bar, "{height}: less than half of it would be left");

    // of a window partly off the monitor, the part the user sees
    let output = koema_comp.output.clone();
    let monitor = koema_comp.state.space.output_geometry(&output).unwrap();
    koema_comp.place(&orange, monitor.size.w - 200, 100);
    let (_, put) = menu(&mut koema_comp, &mut orange, &parent, (150, 50), (100, 80), SLIDE);
    assert_eq!(put, (100, 50, 100, 80));
}

/// A shared window that goes behind the bar: its menu is put above the bar, whole for the user and
/// whole in the picture, and so is a menu of it.
#[test]
fn a_menu_of_a_shared_window_behind_the_bar_is_above_it_and_whole_in_the_picture() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect();
    let _bar = open_bar(&mut koema_comp, &mut shell);
    let top = 440;
    let mut orange = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (100, top));
    let content = top + koema_comp.window(&orange).title_bar_height();
    let (mut c, list, _object) = listening(&mut koema_comp);
    let shared = share(&mut koema_comp, &mut c, &list, "Laranja");
    let parent = orange.xdg_surface.clone();
    let bar_top = OUTPUT_SIZE.1 - BAR_HEIGHT as i32;

    let (first, put) = menu(
        &mut koema_comp,
        &mut orange,
        &parent,
        (100, 150),
        (160, 120),
        SLIDE,
    );
    assert_eq!(
        put,
        (100, bar_top - 120 - content, 160, 120),
        "its bottom is the bar's top"
    );
    let green = (orange.client).painted_buffer(&orange.shm, 160, 120, Some(|_, _| GREEN));
    first.surface.attach(Some(&green), 0, 0);
    first.surface.damage_buffer(0, 0, 160, 120);
    first.surface.commit();
    koema_comp.roundtrip(&mut orange.client);
    let (size, fd, _frame) = one_frame(&mut koema_comp, &mut c, &shared);
    let screen = draw(&mut koema_comp);
    let green = (GREEN[2], GREEN[1], GREEN[0]);
    let is_green = |(r, g, b): (u8, u8, u8)| r < 20 && g > 180 && b < 20;
    assert!(is_green(green));
    for (x, y) in [(105, 5), (255, 5), (105, 114), (255, 114)] {
        let y = put.1 + y;
        let on_screen = drawn(&screen, 100 + x, content + y);
        assert!(is_green(on_screen), "the user, at ({x}, {y}): {on_screen:?}");
        let given = copied(&fd, size.0 as i32, x, content - top + y);
        assert!(is_green(given), "the picture, at ({x}, {y}): {given:?}");
    }

    let (_sub, put) = menu(
        &mut koema_comp,
        &mut orange,
        &first.xdg_surface,
        (100, 100),
        (120, 60),
        SLIDE,
    );
    assert_eq!((put.1, put.3), (60, 60), "its menu ends at the bar too");
}

/// Where the part of the shared window above the bar would leave a menu smaller than the whole of the
/// window does, it has the whole; one the window alone makes smaller goes above the bar.
#[test]
fn a_menu_of_a_shared_window_is_not_made_smaller_by_the_bar() {
    use xdg_positioner::ConstraintAdjustment as May;
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect();
    let _bar = open_bar(&mut koema_comp, &mut shell);
    let mut orange = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (100, 560));
    let bar = koema_comp.window(&orange).title_bar_height();
    let (mut c, list, _object) = listening(&mut koema_comp);
    let _shared = share(&mut koema_comp, &mut c, &list, "Laranja");
    let parent = orange.xdg_surface.clone();
    let shrinks = SLIDE | May::ResizeX | May::ResizeY;
    let mut asked = |size, at, may| {
        let (menu, put) = menu(&mut koema_comp, &mut orange, &parent, at, size, may);
        menu.destroy();
        koema_comp.roundtrip(&mut orange.client);
        put
    };
    // 112 px of the window are above the bar, 160 on the monitor
    let monitor_end = OUTPUT_SIZE.1 - 560 - bar;
    assert_eq!(
        asked((150, 140), (100, 40), shrinks),
        (100, monitor_end - 140, 150, 140),
        "whole, behind the bar"
    );
    assert_eq!(
        asked((500, 80), (0, 60), shrinks),
        (0, monitor_end - BAR_HEIGHT as i32 - 80, 400, 80),
        "as wide as the window either way"
    );
    assert_eq!(
        asked((150, 140), (100, 40), SLIDE),
        (100, -bar, 150, 140),
        "one that only slides is as big there: as little of it behind the bar as can be"
    );
}

/// As GTK asks for its menus: turned upwards, or made smaller, but not slid up. One that fits above
/// where it was clicked is turned; one that would only be made smaller stays as with no bar.
#[test]
fn a_menu_that_turns_or_shrinks_is_above_the_bar_only_if_it_turns() {
    use xdg_positioner::ConstraintAdjustment as May;
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect();
    let _bar = open_bar(&mut koema_comp, &mut shell);
    let mut orange = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (100, 440));
    let content = 440 + koema_comp.window(&orange).title_bar_height();
    let (mut c, list, _object) = listening(&mut koema_comp);
    let _shared = share(&mut koema_comp, &mut c, &list, "Laranja");
    let parent = orange.xdg_surface.clone();
    let as_gtk = May::SlideX | May::FlipY | May::ResizeY;
    let end = OUTPUT_SIZE.1 - BAR_HEIGHT as i32 - content;
    for (at, size, what) in [
        (end - 40, 70, "turned"),
        (end / 2, end / 2 + 40, "as with no bar"),
    ] {
        let (menu, put) = menu(
            &mut koema_comp,
            &mut orange,
            &parent,
            (100, at),
            (150, size),
            as_gtk,
        );
        assert_eq!(put.3, size, "{what}: {put:?}");
        match what {
            "turned" => assert!(put.1 + put.3 <= at + 1, "{what}: {put:?}, clicked at {at}"),
            _ => assert_eq!(put.1, at, "{what}"),
        }
        menu.destroy();
        koema_comp.roundtrip(&mut orange.client);
    }
}

/// The bar is the one of the window's own monitor, and is kept clear at a scale that rounds too.
#[test]
fn a_menu_of_a_shared_window_goes_by_its_own_monitors_bar_and_scale() {
    for (second, scale) in [(true, 1.0), (false, 1.5)] {
        let mut koema_comp = Headless::new();
        let mut shell = koema_comp.connect();
        let mut left = 100;
        let mut bars = Vec::new();
        if second {
            koema_comp.add_monitor("1", OUTPUT_SIZE);
            koema_comp.roundtrip(&mut shell);
            left += OUTPUT_SIZE.0;
        } else {
            let output = koema_comp.output.clone();
            // 481 and a third at 1.5
            (koema_comp.state).resize_output(&output, (OUTPUT_SIZE.0, 722).into());
            koema_comp.state.set_output_scale(&output, scale);
            bars.push(open_bar(&mut koema_comp, &mut shell));
        }
        let monitor = koema_comp
            .state
            .space
            .output_geometry(&koema_comp.output)
            .unwrap();
        let top = monitor.size.h - 280;
        let mut orange = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (left, top));
        let content = top + koema_comp.window(&orange).title_bar_height();
        let (mut c, list, _object) = listening(&mut koema_comp);
        let _shared = share(&mut koema_comp, &mut c, &list, "Laranja");
        let parent = orange.xdg_surface.clone();
        let mut bottom = |koema_comp: &mut Headless| {
            let (menu, put) = menu(koema_comp, &mut orange, &parent, (100, 150), (160, 120), SLIDE);
            menu.destroy();
            koema_comp.roundtrip(&mut orange.client);
            content + put.1 + put.3
        };
        if second {
            assert_eq!(bottom(&mut koema_comp), monitor.size.h, "no bar there");
            let there = shell.bind_output(1);
            koema_comp.roundtrip(&mut shell);
            bars.push(open_bar_on(&mut koema_comp, &mut shell, Some(&there)));
        }
        // 433 is where the bar begins: a third of a pixel of the monitor's height is rounded away
        let free = if second {
            monitor.size.h - BAR_HEIGHT as i32
        } else {
            433
        };
        assert_eq!(
            bottom(&mut koema_comp),
            free,
            "second monitor: {second}, scale {scale}"
        );
    }
}

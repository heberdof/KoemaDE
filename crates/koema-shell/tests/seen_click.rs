//! What the tests do through the accessibility bus ([`seen::Seen::click`] and the like), on a stand-in for
//! an app that waits for Koema Comp. In the tests Koema Comp runs on the thread that clicks, so while a
//! click waits for the app nothing the app waits for comes: GTK waits so for the first answer to a
//! surface it shows (a tooltip, a list).

#[allow(dead_code)]
#[path = "../../koema-painel/tests/seen/mod.rs"]
mod seen;

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    },
    thread,
    time::{Duration, Instant},
};

use gio::prelude::*;
use glib::variant::ObjectPath;
use seen::{Node, Seen};

const ROOT: &str = "/org/a11y/atspi/accessible/root";
const XML: &str = r#"<node>
  <interface name="org.a11y.atspi.Accessible">
    <method name="GetRoleName"><arg type="s" direction="out"/></method>
    <method name="GetState"><arg type="au" direction="out"/></method>
    <method name="GetChildren"><arg type="a(so)" direction="out"/></method>
    <property name="Name" type="s" access="read"/>
  </interface>
  <interface name="org.a11y.atspi.Action">
    <method name="GetName"><arg type="i" direction="in"/><arg type="s" direction="out"/></method>
    <method name="DoAction"><arg type="i" direction="in"/><arg type="b" direction="out"/></method>
  </interface>
  <interface name="org.a11y.atspi.EditableText">
    <method name="InsertText">
      <arg type="i" direction="in"/><arg type="s" direction="in"/><arg type="i" direction="in"/>
      <arg type="b" direction="out"/>
    </method>
  </interface>
  <interface name="org.a11y.atspi.Selection">
    <method name="SelectChild"><arg type="i" direction="in"/><arg type="b" direction="out"/></method>
  </interface>
  <interface name="org.a11y.atspi.Value">
    <property name="CurrentValue" type="d" access="write"/>
  </interface>
</node>"#;

/// An app with a button and a label, whose loop stands still while `waits`. The button takes a text, a
/// choice and a value too; `clicks` counts them all.
struct App {
    waits: Arc<AtomicBool>,
    clicks: Arc<AtomicUsize>,
    ends: Arc<AtomicBool>,
    runs: Option<thread::JoinHandle<()>>,
}

impl App {
    fn start(seen: &Seen) -> Self {
        let (waits, clicks, ends) = <(Arc<AtomicBool>, Arc<AtomicUsize>, Arc<AtomicBool>)>::default();
        let (up, is_up) = std::sync::mpsc::channel();
        let address = seen.address().to_owned();
        let runs = thread::spawn({
            let (waits, clicks, ends) = (waits.clone(), clicks.clone(), ends.clone());
            move || {
                let context = glib::MainContext::new();
                let app = context.with_thread_default(|| serve(&address, &clicks)).unwrap();
                up.send(()).unwrap();
                while !ends.load(SeqCst) {
                    if !waits.load(SeqCst) {
                        while context.iteration(false) {}
                    }
                    thread::sleep(Duration::from_millis(1));
                }
                drop(app);
            }
        });
        is_up.recv().unwrap();
        Self {
            waits,
            clicks,
            ends,
            runs: Some(runs),
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.ends.store(true, SeqCst);
        let _ = self.runs.take().unwrap().join();
    }
}

/// The app's objects on the bus at `address`, and its place in the registry, as GTK takes it.
fn serve(address: &str, clicks: &Arc<AtomicUsize>) -> gio::DBusConnection {
    let conn = gio::DBusConnection::for_address_sync(
        address,
        gio::DBusConnectionFlags::AUTHENTICATION_CLIENT | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
        None,
        gio::Cancellable::NONE,
    )
    .unwrap();
    let interfaces = gio::DBusNodeInfo::for_xml(XML).unwrap();
    for (path, role, name) in [
        (ROOT, "application", "app"),
        ("/button", "button", "Abrir"),
        ("/label", "label", "Texto"),
    ] {
        let own = conn.unique_name().unwrap().to_string();
        let (clicks, done) = (clicks.clone(), clicks.clone());
        conn.register_object(path, &interfaces.lookup_interface("org.a11y.atspi.Accessible").unwrap())
            .method_call(move |_, _, _, _, method, _, invocation| {
                let child = |path: &str| (own.clone(), ObjectPath::try_from(path.to_owned()).unwrap());
                let children = match path == ROOT {
                    true => vec![child("/button"), child("/label")],
                    false => vec![],
                };
                invocation.return_value(Some(&match method {
                    "GetRoleName" => (role,).to_variant(),
                    // showing and sensitive
                    "GetState" => (vec![1u32 << 25 | 1 << 24, 0],).to_variant(),
                    _ => (children,).to_variant(),
                }));
            })
            .property(move |_, _, _, _, _| name.to_variant())
            .build()
            .unwrap();
        conn.register_object(path, &interfaces.lookup_interface("org.a11y.atspi.Action").unwrap())
            .method_call(move |_, _, _, _, method, args, invocation| {
                match (role, method, args.get::<(i32,)>().unwrap()) {
                    ("button", "GetName", (0,)) => invocation.return_value(Some(&("click",).to_variant())),
                    ("button", "DoAction", (0,)) => {
                        clicks.fetch_add(1, SeqCst);
                        invocation.return_value(Some(&(true,).to_variant()));
                    }
                    _ => invocation.return_gerror(glib::Error::new(gio::IOErrorEnum::InvalidArgument, "none")),
                }
            })
            .build()
            .unwrap();
        if role != "button" {
            continue;
        }
        for interface in ["org.a11y.atspi.EditableText", "org.a11y.atspi.Selection"] {
            let done = done.clone();
            conn.register_object(path, &interfaces.lookup_interface(interface).unwrap())
                .method_call(move |_, _, _, _, _, _, invocation| {
                    done.fetch_add(1, SeqCst);
                    invocation.return_value(Some(&(true,).to_variant()));
                })
                .build()
                .unwrap();
        }
        let done = done.clone();
        conn.register_object(path, &interfaces.lookup_interface("org.a11y.atspi.Value").unwrap())
            .set_property(move |_, _, _, _, _, _| {
                done.fetch_add(1, SeqCst);
                true
            })
            .build()
            .unwrap();
    }
    let plug = (conn.unique_name().unwrap().to_string(), ObjectPath::try_from(ROOT.to_owned()).unwrap());
    conn.call_sync(
        Some("org.a11y.atspi.Registry"),
        ROOT,
        "org.a11y.atspi.Socket",
        "Embed",
        Some(&(plug,).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        5000,
        gio::Cancellable::NONE,
    )
    .unwrap();
    conn
}

fn node(seen: &Seen, role: &str, name: &str) -> Node {
    let screen = seen.screen();
    screen.find(role, name).unwrap_or_else(|| panic!("{}", screen.dump())).clone()
}

/// What the test that ran as `result` failed with.
fn failed(result: thread::Result<()>) -> String {
    *result.expect_err("it fails").downcast::<String>().unwrap()
}

#[test]
fn a_click_on_an_app_that_waits_for_koema_comp_lands_once_koema_comp_runs() {
    let seen = Seen::start("seen-click-waits");
    let app = App::start(&seen);
    let button = node(&seen, "button", "Abrir");
    app.waits.store(true, SeqCst);
    let since = Instant::now();
    seen.click(&button);
    assert!(since.elapsed() < Duration::from_secs(4), "it gives the thread back: {:?}", since.elapsed());
    assert_eq!(app.clicks.load(SeqCst), 0);
    // Koema Comp runs again and answers: what is read next is read after the click
    app.waits.store(false, SeqCst);
    node(&seen, "button", "Abrir");
    assert_eq!(app.clicks.load(SeqCst), 1);
}

#[test]
fn a_click_on_an_app_that_answers_has_landed_as_it_returns() {
    let seen = Seen::start("seen-click-lands");
    let app = App::start(&seen);
    let button = node(&seen, "button", "Abrir");
    for clicks in 1..=20 {
        seen.click(&button);
        assert_eq!(app.clicks.load(SeqCst), clicks);
    }
}

/// What cannot be clicked still fails the test, at the click or, had the app been waiting, at what is
/// asked of it next.
#[test]
fn a_click_that_cannot_land_fails_the_test() {
    let seen = Seen::start("seen-click-fails");
    let app = App::start(&seen);
    let label = node(&seen, "label", "Texto");
    let said = failed(catch_unwind(AssertUnwindSafe(|| seen.click(&label))));
    assert!(said.contains("cannot be clicked, its actions are []"), "{said}");

    app.waits.store(true, SeqCst);
    seen.click(&label);
    app.waits.store(false, SeqCst);
    let said = failed(catch_unwind(AssertUnwindSafe(|| drop(seen.screen()))));
    assert!(said.contains("cannot be clicked, its actions are []"), "{said}");
}

/// So does a text put, a choice made and a value set, as a screen reader does them.
#[test]
fn a_text_a_choice_and_a_value_for_an_app_that_waits_land_once_koema_comp_runs() {
    let seen = Seen::start("seen-click-others");
    let app = App::start(&seen);
    let button = node(&seen, "button", "Abrir");
    let acts: [(&str, &dyn Fn()); 3] = [
        ("set_value", &|| seen.set_value(&button, 33.0)),
        ("put", &|| seen.put(&button, "texto")),
        ("choose", &|| seen.choose(&button, 0)),
    ];
    for (done, (act, does)) in acts.into_iter().enumerate() {
        app.waits.store(true, SeqCst);
        let since = Instant::now();
        does();
        assert!(since.elapsed() < Duration::from_secs(4), "{act}: {:?}", since.elapsed());
        assert_eq!(app.clicks.load(SeqCst), done, "{act}");
        app.waits.store(false, SeqCst);
        node(&seen, "button", "Abrir");
        assert_eq!(app.clicks.load(SeqCst), done + 1, "{act}");
    }
}

/// The last thing a test does, with nothing asked after it: one that never landed fails the test too.
#[test]
fn a_last_click_that_never_lands_fails_the_test_as_it_ends() {
    let seen = Seen::start("seen-click-last");
    let app = App::start(&seen);
    let button = node(&seen, "button", "Abrir");
    app.waits.store(true, SeqCst);
    seen.click(&button);
    let said = failed(catch_unwind(AssertUnwindSafe(|| drop(seen))));
    assert!(said.contains("the click on") && said.contains("has not landed"), "{said}");
}

/// Read on the thread that clicked, while the app waits for the Koema Comp of that thread: it fails, and
/// says why. What was shown before the click would pass for what is shown after it.
#[test]
fn a_screen_read_before_the_click_landed_is_never_the_one_from_before_it() {
    let seen = Seen::start("seen-click-stale");
    let app = App::start(&seen);
    let button = node(&seen, "button", "Abrir");
    app.waits.store(true, SeqCst);
    seen.click(&button);
    let said = failed(catch_unwind(AssertUnwindSafe(|| drop(seen.screen()))));
    assert!(said.contains("the click on") && said.contains("has not landed"), "{said}");
    // read by another thread, with Koema Comp running on this one, it is read after the click
    thread::scope(|scope| {
        let reading = scope.spawn(|| seen.screen());
        thread::sleep(Duration::from_secs(6));
        assert!(!reading.is_finished(), "it waits for the click");
        app.waits.store(false, SeqCst);
        reading.join().unwrap();
    });
    assert_eq!(app.clicks.load(SeqCst), 1);
}

/// Asked in the closure of a loop of Koema Comp's, with no reading of the screen in it: the closure is given
/// back to the loop, which waits for the click with Koema Comp running.
#[test]
fn what_a_loop_asks_before_the_click_landed_is_asked_again_by_the_loop() {
    let seen = Seen::start("seen-click-loop");
    let app = App::start(&seen);
    let button = node(&seen, "button", "Abrir");
    app.waits.store(true, SeqCst);
    seen.click(&button);
    let since = Instant::now();
    let Err(wanted) = seen::asking(|| seen.text(&button)) else {
        panic!("it was asked before the click landed");
    };
    assert!(since.elapsed() < Duration::from_secs(1), "at once: {:?}", since.elapsed());
    app.waits.store(false, SeqCst);
    let wanted = wanted.seen();
    let screen = thread::scope(|scope| scope.spawn(|| wanted.screen()).join().unwrap());
    assert_eq!(app.clicks.load(SeqCst), 1);
    seen::answering(wanted, screen, || seen.text(&button));
    // with nothing left to land, it is asked at once
    assert!(seen::asking(|| seen.text(&button)).is_ok());
}

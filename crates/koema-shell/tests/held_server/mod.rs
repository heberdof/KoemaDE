//! A server of Notificações that answers only when the test says so, on a private session bus: what
//! an app of the session does before the answer is there.

use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

use glib::variant::ToVariant;

const NAME: &str = "org.freedesktop.Notifications";
const XML: &str = "<node><interface name='org.freedesktop.Notifications'><method name='Notify'>\
    <arg type='s' direction='in'/><arg type='u' direction='in'/><arg type='s' direction='in'/>\
    <arg type='s' direction='in'/><arg type='s' direction='in'/><arg type='as' direction='in'/>\
    <arg type='a{sv}' direction='in'/><arg type='i' direction='in'/><arg type='u' direction='out'/>\
    </method></interface></node>";

/// Each `Notify` heard, in order: the id it replaces, its title, and the call still to answer.
type Calls = Rc<RefCell<Vec<(u32, String, gio::DBusMethodInvocation)>>>;

pub struct Held {
    pub connection: gio::DBusConnection,
    calls: Calls,
}

impl Held {
    /// Owns the name through `connection`, on a private session bus, served by the thread's default context, `context`.
    pub fn start(context: &glib::MainContext, connection: gio::DBusConnection) -> Self {
        let calls = Calls::default();
        let interface = gio::DBusNodeInfo::for_xml(XML)
            .unwrap()
            .lookup_interface(NAME)
            .unwrap();
        let heard = calls.clone();
        connection
            .register_object("/org/freedesktop/Notifications", &interface)
            .method_call(move |_, _, _, _, _, args, invocation| {
                let call = (args.child_get::<u32>(1), args.child_get::<String>(3), invocation);
                heard.borrow_mut().push(call);
            })
            .build()
            .unwrap();
        // the name lasts as long as the connection
        gio::bus_own_name_on_connection(
            &connection,
            NAME,
            gio::BusNameOwnerFlags::NONE,
            |_, _| {},
            |_, _| {},
        );
        let held = Self { connection, calls };
        held.a_while(context);
        held
    }

    /// Runs the context for a while, for what must not happen.
    pub fn a_while(&self, context: &glib::MainContext) {
        let end = Instant::now() + Duration::from_millis(250);
        while Instant::now() < end {
            while context.iteration(false) {}
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// How many calls were heard.
    pub fn heard(&self) -> usize {
        self.calls.borrow().len()
    }

    /// The id the call `at` replaces, and its title.
    pub fn said(&self, at: usize) -> (u32, String) {
        let calls = self.calls.borrow();
        (calls[at].0, calls[at].1.clone())
    }

    /// Once `count` calls were heard: what the last one said.
    pub fn call(&self, context: &glib::MainContext, count: usize) -> (u32, String) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while self.heard() < count {
            assert!(Instant::now() < deadline, "timed out waiting: a Notify");
            while context.iteration(false) {}
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(self.heard(), count);
        self.said(count - 1)
    }

    pub fn answer(&self, at: usize, id: u32) {
        self.calls.borrow()[at]
            .2
            .clone()
            .return_value(Some(&(id,).to_variant()));
    }

    pub fn refuse(&self, at: usize) {
        self.calls.borrow()[at]
            .2
            .clone()
            .return_dbus_error("org.freedesktop.DBus.Error.Failed", "no");
    }
}

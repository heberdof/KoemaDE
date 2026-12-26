//! `org.freedesktop.ScreenSaver` on the session bus: what Firefox, Chromium-based browsers and
//! video players ask over D-Bus to keep the screen on (`Inhibit(app, reason) -> cookie`,
//! `UnInhibit(cookie)`, at `/org/freedesktop/ScreenSaver` and `/ScreenSaver`). While any
//! inhibition is held the `[idle]` times do not run (see [`crate::idle`]). An inhibition ends
//! with `UnInhibit` or when the bus name of its caller leaves the bus.
//!
//! Koema Comp owns the name, not the Koema Shell (as an earlier design had it): Koema Comp
//! counts the times, so no Protocolo Koema request, no version to negotiate and no Shell that
//! must be up; the GIO thread is the pattern of `logind.rs`.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

use gettextrs::gettext;
use gio::glib::variant::ToVariant;
use smithay::reexports::calloop::channel;

use koema_config::noop;

use crate::{
    State,
    session_bus::{link, on_leave, own_name},
};

const NAME: &str = "org.freedesktop.ScreenSaver";
const PATHS: [&str; 2] = ["/org/freedesktop/ScreenSaver", "/ScreenSaver"];
const XML: &str = r#"<node>
  <interface name="org.freedesktop.ScreenSaver">
    <method name="Inhibit">
      <arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="u" direction="out"/>
    </method>
    <method name="UnInhibit"><arg type="u" direction="in"/></method>
  </interface>
</node>"#;

impl State {
    /// Offers the name on the session bus, or on the bus at `address`. Needs the event loop
    /// (see [`set_loop_handle`](Self::set_loop_handle)).
    pub fn start_screensaver(&mut self, address: Option<String>) {
        let Some(handle) = self.loop_handle.clone() else {
            return;
        };
        let (held, incoming) = channel::channel::<bool>();
        let source = handle.insert_source(incoming, |event, _, state| {
            if let (channel::Event::Msg(held), Some(idle)) = (event, &mut state.idle) {
                idle.dbus_inhibited = held;
            }
        });
        if source.is_err() {
            return;
        }
        let gone = held.clone();
        let link = link(
            address,
            noop(
                "Koema Comp: sem o barramento da sessão: o pedido de tela ligada dos programas não funciona ({error}).",
            ),
            move |connection| serve(connection, held.clone()),
            // the callers of the dead bus are gone with it
            move || _ = gone.send(false),
        );
        if let Some(idle) = &mut self.idle {
            idle.screensaver = Some(link);
        }
    }
}

/// Who holds the screen on: cookie to (bus name of the caller, app).
#[derive(Default)]
struct Holds {
    by_cookie: RefCell<HashMap<u32, (String, String)>>,
    last: Cell<u32>,
}

/// Offers the objects and the name on `connection`, for as long as what it returns lives.
fn serve(connection: &gio::DBusConnection, held: channel::Sender<bool>) -> gio::SignalSubscription {
    let holds = Rc::new(Holds::default());
    // tells the loop only when "any hold" changes
    let tell = {
        let (holds, was) = (holds.clone(), Cell::new(false));
        Rc::new(move || {
            let now = !holds.by_cookie.borrow().is_empty();
            if was.replace(now) != now {
                let _ = held.send(now);
            }
        })
    };
    let info = gio::DBusNodeInfo::for_xml(XML)
        .expect("the interface is valid")
        .lookup_interface(NAME)
        .expect("the interface is there");
    // the objects before the name: a call that comes with the name finds them
    for path in PATHS {
        let (holds, tell) = (holds.clone(), tell.clone());
        let registered = connection
            .register_object(path, &info)
            .method_call(move |_, sender, _, _, method, args, invocation| {
                let sender = sender.unwrap_or_default().to_owned();
                match method {
                    "Inhibit" => {
                        let (app, reason) = args.get::<(String, String)>().unwrap_or_default();
                        // not 0: callers take it for a failure
                        let cookie = holds.last.get().wrapping_add(1).max(1);
                        holds.last.set(cookie);
                        eprintln!(
                            "{}",
                            gettext("Koema Comp: {app} mantém a tela ligada: {reason}")
                                .replace("{app}", &app)
                                .replace("{reason}", &reason)
                        );
                        holds.by_cookie.borrow_mut().insert(cookie, (sender, app));
                        tell();
                        invocation.return_value(Some(&(cookie,).to_variant()));
                    }
                    "UnInhibit" => {
                        let (cookie,) = args.get::<(u32,)>().unwrap_or_default();
                        if holds.by_cookie.borrow_mut().remove(&cookie).is_some() {
                            tell();
                            invocation.return_value(None);
                        } else {
                            invocation.return_dbus_error(
                                "org.freedesktop.DBus.Error.InvalidArgs",
                                "no such cookie",
                            );
                        }
                    }
                    _ => invocation
                        .return_dbus_error("org.freedesktop.DBus.Error.UnknownMethod", "no such method"),
                }
            })
            .build();
        if let Err(error) = registered {
            crate::logind::say(noop("Koema Comp: {error}"), &error);
        }
    }
    // a caller that leaves the bus (a browser that crashed) holds nothing any more
    let watch = {
        let (holds, tell) = (holds.clone(), tell.clone());
        on_leave(connection, move |name| {
            holds
                .by_cookie
                .borrow_mut()
                .retain(|_, (sender, _)| *sender != name);
            tell();
        })
    };
    if !own_name(connection, NAME) {
        eprintln!(
            "{}",
            gettext(
                "Koema Comp: outro programa responde por org.freedesktop.ScreenSaver; os pedidos de tela ligada vão a ele."
            )
        );
    }
    watch
}

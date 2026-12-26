//! The aviso de atualizações, against a fake PackageKit on a private system bus and the
//! notification service on a private session bus (`private_bus`, `private_packagekit`). Nothing
//! here reads `DBUS_*_BUS_ADDRESS`: no PackageKit and no notification service of the machine that
//! runs the tests is ever asked, and nothing is ever updated.

mod short_dir;

#[allow(dead_code)]
mod held_server;
#[allow(dead_code)]
mod private_bus;
#[allow(dead_code)]
mod private_objects;
#[allow(dead_code)]
mod private_packagekit;
#[allow(dead_code)]
mod suspension_state;

use std::{
    cell::Cell,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use held_server::Held;
use koema_shell::{
    notifications::{
        Timeout,
        dbus::{Owner, Service},
    },
    updates::{
        notice::{ICON, Notice, Timing},
        suspension::barred_path,
    },
};
use private_bus::Bus;
use private_packagekit::{Package, Packagekit};
use suspension_state::{LONG, REASON, ended, expired, released, suspended};

/// Runs `test` with its own GLib main context, so tests on parallel threads never share one.
fn in_own_context(test: impl FnOnce(&glib::MainContext)) {
    let context = glib::MainContext::new();
    context.with_thread_default(|| test(&context)).unwrap();
}

/// Runs the main context until `done` holds; fails after a few seconds.
fn until(context: &glib::MainContext, what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        while context.iteration(false) {}
        if done() {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Runs the main context for a while, for what must not happen.
fn a_while(context: &glib::MainContext) {
    let end = Instant::now() + Duration::from_millis(150);
    while Instant::now() < end {
        while context.iteration(false) {}
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Seconds.
const DAY: i64 = 24 * 60 * 60;

/// Waits for two more checks to be made and heard.
fn two_checks(context: &glib::MainContext, pk: &Packagekit) {
    let before = pk.asked_of("GetUpdates").len();
    until(context, "two more checks", || {
        pk.asked_of("GetUpdates").len() >= before + 2
    });
    a_while(context);
}

/// Never the state of the machine that runs the tests.
const NO_STATE: &str = "/nonexistent/estado";

/// The checks come each 200 ms, the first after 100 ms.
const TIMING: Timing = Timing {
    first: Duration::from_millis(100),
    every: Duration::from_millis(200),
};

/// The notification service and the watch on updates, each on a bus of its own, and how many times
/// the click on the Notificação opened the Painel.
struct Setup {
    // the buses last: they outlive what is on them
    service: Service,
    notice: Notice,
    opened: Rc<Cell<u32>>,
    _session: Bus,
}

/// Starts the service on a private session bus (`session`) and the watch on `system`'s bus, if any.
fn start(context: &glib::MainContext, session: &str, system: Option<&Bus>) -> Setup {
    start_with(context, session, system, None)
}

/// [`start`], keeping what was told of in the file `memory`.
fn start_with(
    context: &glib::MainContext,
    session: &str,
    system: Option<&Bus>,
    memory: Option<PathBuf>,
) -> Setup {
    start_at(context, session, system, memory, Path::new(NO_STATE))
}

/// [`start_with`], with the state of the Suspensão das atualizações in the file `state`.
fn start_at(
    context: &glib::MainContext,
    session: &str,
    system: Option<&Bus>,
    memory: Option<PathBuf>,
    state: &Path,
) -> Setup {
    let session = Bus::start(session);
    let connection = session.connect();
    let service = Service::start(&connection, |_| {}).expect("the service starts");
    until(context, "the Koema Shell owns the name", || {
        service.owner() == Owner::Ours
    });
    let opened = Rc::new(Cell::new(0));
    let count = opened.clone();
    // the same connection for both, as the shell has one
    let notice = Notice::start(
        &connection,
        system.map(Bus::connect).as_ref(),
        TIMING,
        memory,
        state,
        move || count.set(count.get() + 1),
    );
    Setup {
        service,
        notice,
        opened,
        _session: session,
    }
}

fn two() -> Vec<Package> {
    vec![
        Package::new("linux", "6.2.1-1", Some(120_000_000)),
        Package::new("koema-a", "2.0-1", Some(1_500)),
    ]
}

/// What the fake was asked, without the `SetHints` before each.
fn methods(pk: &Packagekit) -> Vec<String> {
    (pk.asked().into_iter())
        .map(|asked| asked.method)
        .filter(|method| method != "SetHints")
        .collect()
}

#[test]
fn the_first_check_comes_after_the_delay_and_tells_the_count_once_and_again_for_new_updates() {
    in_own_context(|context| {
        let system = Bus::start("updates-notice-system-count");
        let pk = Packagekit::start(&system.address, two());
        let setup = start(context, "updates-notice-session-count", Some(&system));
        // nothing is asked before the delay (the context has not run yet)
        assert!(pk.asked().is_empty());
        until(context, "the notice", || setup.service.count() == 1);

        let asked = methods(&pk);
        assert_eq!(
            &asked[..3],
            ["RefreshCache", "GetUpdates", "GetDetails"],
            "{asked:?}"
        );
        let refresh = pk.asked_of("RefreshCache");
        assert!(!refresh[0].force, "the database of PackageKit, not forced");
        assert!(
            !refresh[0].interactive,
            "no password is asked for a check nobody asked for"
        );
        let hints = &pk.asked_of("SetHints")[0].hints;
        assert!(hints.contains(&"interactive=false".to_owned()), "{hints:?}");
        assert!(hints.contains(&"background=true".to_owned()), "{hints:?}");

        let notice = setup.service.history().remove(0);
        assert_eq!(notice.app_name, "Koema Shell");
        assert_eq!(notice.summary, "Atualizações disponíveis");
        assert_eq!(notice.body, "2 atualizações");
        assert_eq!(
            notice.image,
            Some(koema_shell::notifications::Image::Named(ICON.to_owned()))
        );
        assert_eq!(notice.actions.len(), 1);
        assert_eq!(notice.actions[0].key, "default");
        assert_eq!(setup.service.on_screen().len(), 1, "it is shown");

        // the same updates at the checks that follow: no new notice
        until(context, "two more checks", || {
            pk.asked_of("RefreshCache").len() >= 3
        });
        a_while(context);
        assert_eq!(setup.service.count(), 1);
        assert_eq!(setup.service.history()[0].body, "2 atualizações");

        // a new update: told again, in the place of the old one
        let shown = setup.service.history()[0].id;
        pk.script
            .lock()
            .unwrap()
            .updates
            .push(Package::new("koema-b", "3-1", Some(7)));
        until(context, "the new notice", || {
            setup.service.history()[0].body == "3 atualizações"
        });
        assert_eq!(setup.service.count(), 1);
        assert_eq!(setup.service.history()[0].id, shown);
    });
}

#[test]
fn one_update_is_told_in_the_singular() {
    in_own_context(|context| {
        let system = Bus::start("updates-notice-system-one");
        let _pk = Packagekit::start(&system.address, vec![Package::new("linux", "6-1", None)]);
        let setup = start(context, "updates-notice-session-one", Some(&system));
        until(context, "the notice", || setup.service.count() == 1);
        assert_eq!(setup.service.history()[0].body, "1 atualização");
    });
}

#[test]
fn no_updates_is_no_notice() {
    in_own_context(|context| {
        let system = Bus::start("updates-notice-system-zero");
        let pk = Packagekit::start(&system.address, Vec::new());
        let setup = start(context, "updates-notice-session-zero", Some(&system));
        until(context, "two checks", || pk.asked_of("GetUpdates").len() >= 2);
        a_while(context);
        assert_eq!(setup.service.count(), 0);
    });
}

#[test]
fn without_packagekit_there_is_nothing() {
    in_own_context(|context| {
        // a bus with no PackageKit on it, and a watch on no system bus at all
        let system = Bus::start("updates-notice-system-absent");
        let setup = start(context, "updates-notice-session-absent", Some(&system));
        a_while(context);
        a_while(context);
        assert_eq!(setup.service.count(), 0);
        let setup = start(context, "updates-notice-session-nobus", None);
        a_while(context);
        a_while(context);
        assert_eq!(setup.service.count(), 0);
    });
}

/// `shell.toml`'s `updates_notice = false` (what the installation image writes for its live
/// user): PackageKit is never asked, not even to refresh, and nothing is told. Without the key, or
/// without the file, the watch is on.
#[test]
fn with_the_key_off_in_shell_toml_packagekit_is_never_asked() {
    in_own_context(|context| {
        let dir = short_dir::base().join(format!("koema-aviso-chave-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let system = Bus::start("updates-notice-system-off");
        let pk = Packagekit::start(&system.address, two());
        let session = Bus::start("updates-notice-session-off");
        let connection = session.connect();
        let service = Service::start(&connection, |_| {}).expect("the service starts");
        until(context, "the Koema Shell owns the name", || {
            service.owner() == Owner::Ours
        });
        let start = || {
            Notice::start_if_wanted(&dir, &connection, Some(&system.connect()), TIMING, None, Path::new(NO_STATE), || {})
        };

        std::fs::write(dir.join("shell.toml"), "updates_notice = false\n").unwrap();
        assert!(start().is_none());
        a_while(context);
        a_while(context);
        assert_eq!(methods(&pk), Vec::<String>::new(), "nothing is asked of PackageKit");
        assert_eq!(service.count(), 0);

        // a key that is not a boolean is an error of the file, and the watch stays on
        for text in ["updates_notice = \"no\"\n", "theme = \"Koema Claro\"\n"] {
            std::fs::write(dir.join("shell.toml"), text).unwrap();
            assert!(start().is_some(), "{text}");
        }
        std::fs::remove_file(dir.join("shell.toml")).unwrap();
        let notice = start().expect("on without the file");
        until(context, "the notice", || service.count() == 1);
        drop(notice);
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn a_refusal_is_no_notice_and_no_list_is_asked() {
    in_own_context(|context| {
        let system = Bus::start("updates-notice-system-refused");
        let pk = Packagekit::start(&system.address, two());
        pk.script.lock().unwrap().refused = Some("org.freedesktop.PackageKit.Transaction.RefusedByPolicy");
        let setup = start(context, "updates-notice-session-refused", Some(&system));
        until(context, "two checks", || pk.asked_of("RefreshCache").len() >= 2);
        a_while(context);
        assert_eq!(setup.service.count(), 0);
        assert!(pk.asked_of("GetUpdates").is_empty());
    });
}

#[test]
fn with_nao_perturbe_on_the_notice_goes_to_the_historico_without_an_aviso() {
    in_own_context(|context| {
        let system = Bus::start("updates-notice-system-quiet");
        let _pk = Packagekit::start(&system.address, two());
        let setup = {
            // on before the first check is made
            let session = Bus::start("updates-notice-session-quiet");
            let connection = session.connect();
            let service = Service::start(&connection, |_| {}).expect("the service starts");
            until(context, "the Koema Shell owns the name", || {
                service.owner() == Owner::Ours
            });
            service.set_do_not_disturb(true);
            let notice = Notice::start(&connection, Some(&system.connect()), TIMING, None, Path::new(NO_STATE), || {});
            (service, notice, session)
        };
        until(context, "the notice", || setup.0.count() == 1);
        assert_eq!(setup.0.history()[0].summary, "Atualizações disponíveis");
        assert!(setup.0.on_screen().is_empty(), "no Aviso");
    });
}

#[test]
fn the_click_on_the_notice_opens_the_painel_on_the_page() {
    in_own_context(|context| {
        let system = Bus::start("updates-notice-system-click");
        let _pk = Packagekit::start(&system.address, two());
        let setup = start(context, "updates-notice-session-click", Some(&system));
        // the click is known to the watch once the server's answer to its Notify came back
        until(context, "the notice", || setup.notice.shown() != 0);
        assert_eq!(setup.opened.get(), 0);
        setup
            .service
            .invoke(setup.service.history()[0].id, "default", None);
        until(context, "the opener", || setup.opened.get() == 1);
        a_while(context);
        assert_eq!(setup.opened.get(), 1);
    });
}

/// What was told of is kept across logins: the same updates at the next start are not told of
/// again, a new one is; and what was installed is forgotten.
#[test]
fn what_was_told_of_is_not_told_again_after_a_new_login() {
    in_own_context(|context| {
        let dir = short_dir::base().join(format!("koema-aviso-memoria-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let memory = dir.join("koema/atualizacoes-avisadas");
        let system = Bus::start("updates-notice-system-memory");
        let pk = Packagekit::start(&system.address, two());

        // each login keeps its bus to the end: a bus that goes while the context still runs
        // takes its name from the notification service, which gio cannot take
        let first = start_with(
            context,
            "updates-notice-session-memory-1",
            Some(&system),
            Some(memory.clone()),
        );
        until(context, "the notice", || first.service.count() == 1);
        let told = std::fs::read_to_string(&memory).unwrap();
        assert_eq!(told.lines().count(), 2, "{told}");

        // a new login, the same updates: nothing
        let checks = pk.asked_of("GetUpdates").len();
        let second = start_with(
            context,
            "updates-notice-session-memory-2",
            Some(&system),
            Some(memory.clone()),
        );
        until(context, "a check", || pk.asked_of("GetUpdates").len() > checks);
        a_while(context);
        assert_eq!(second.service.count(), 0);

        // linux installed, koema-b new: told, and linux forgotten
        pk.script.lock().unwrap().updates = vec![
            Package::new("koema-a", "2.0-1", Some(1_500)),
            Package::new("koema-b", "3-1", Some(7)),
        ];
        let third = start_with(
            context,
            "updates-notice-session-memory-3",
            Some(&system),
            Some(memory.clone()),
        );
        until(context, "the new notice", || third.service.count() == 1);
        assert_eq!(third.service.history()[0].body, "2 atualizações");
        let told = std::fs::read_to_string(&memory).unwrap();
        assert!(told.contains("koema-b") && !told.contains("linux"), "{told}");
        std::fs::remove_dir_all(&dir).unwrap();
    });
}

/// A folder of the test's own, with the state of the suspension as the package keeps it and what the
/// Koema Shell keeps of a login to the next. Gone with the test.
struct Files(PathBuf);

impl Files {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("koema-aviso-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("suspensao")).unwrap();
        Self(dir)
    }

    fn state(&self) -> PathBuf {
        self.0.join("suspensao/estado")
    }

    fn put(&self, text: &str) {
        suspension_state::write(&self.state(), text);
    }

    /// What the hook does when it stops a transaction.
    fn bar(&self) {
        std::fs::write(barred_path(&self.state()), "").unwrap();
    }

    fn memory(&self) -> Option<PathBuf> {
        Some(self.0.join("koema/atualizacoes-avisadas"))
    }

    fn start(&self, context: &glib::MainContext, session: &str, system: Option<&Bus>) -> Setup {
        start_at(context, session, system, self.memory(), &self.state())
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const SUSPENDED: &str = "Atualizações do sistema suspensas por enquanto";
const RELEASED: &str = "Atualizações liberadas";
const EXPIRED: &str = "A suspensão das atualizações terminou";

/// The hook stopped a transaction: the approved sentences and the Motivo, whatever it has of markup,
/// once for each time, and not again at the next login.
#[test]
fn a_transaction_the_hook_stopped_is_told_with_the_motivo() {
    in_own_context(|context| {
        let files = Files::new("barrado");
        files.put(&suspended(["Um <b>kernel</b> & o /boot"; 3]));
        let first = files.start(context, "updates-notice-session-barred-1", None);
        a_while(context);
        assert_eq!(first.service.count(), 0, "a suspension alone tells nothing");
        files.bar();
        until(context, "the notice", || first.service.count() == 1);
        let notice = first.service.history().remove(0);
        assert_eq!((notice.app_name.as_str(), notice.summary.as_str()), ("Koema Shell", SUSPENDED));
        assert_eq!(
            notice.body,
            "Para proteger o seu computador, o KoemaOS suspendeu as atualizações do sistema.\n\n\
             Motivo: Um &lt;b&gt;kernel&lt;/b&gt; &amp; o /boot\n\n\
             Já estamos resolvendo. Assim que estiver resolvido, as atualizações serão liberadas e você receberá um \
             aviso. Enquanto isso, pode continuar usando o computador normalmente."
        );
        assert!(notice.actions.is_empty(), "there is nothing to do about it");

        first.service.dismiss(notice.id);
        a_while(context);
        assert_eq!(first.service.count(), 0, "once for each time");
        files.bar();
        until(context, "the second time", || first.service.count() == 1);

        let second = files.start(context, "updates-notice-session-barred-2", None);
        a_while(context);
        assert_eq!(second.service.count(), 0, "told at the login before");
    });
}

/// The daily invitation is quiet while the suspension holds, and comes back by itself when nothing
/// says that there is one.
#[test]
fn the_daily_notice_is_quiet_during_a_suspension() {
    in_own_context(|context| {
        let files = Files::new("calado");
        files.put(&suspended([REASON; 3]));
        let system = Bus::start("updates-notice-system-hush");
        let pk = Packagekit::start(&system.address, two());
        let setup = files.start(context, "updates-notice-session-hush", Some(&system));
        until(context, "two checks", || pk.asked_of("GetDetails").len() >= 2);
        a_while(context);
        assert_eq!(setup.service.count(), 0);
        std::fs::remove_file(files.state()).unwrap();
        until(context, "the invitation", || setup.service.count() == 1);
        assert_eq!(setup.service.history()[0].summary, "Atualizações disponíveis");
    });
}

/// The Liberação, at the next login of a session that knew of the suspension: with what there is to
/// install and the way to it, once, and with no invitation for the same updates after it.
#[test]
fn a_liberacao_is_told_once_to_the_session_that_knew_of_the_suspension() {
    in_own_context(|context| {
        let files = Files::new("liberado");
        let system = Bus::start("updates-notice-system-released");
        let pk = Packagekit::start(&system.address, two());
        files.put(&suspended([REASON; 3]));
        let first = files.start(context, "updates-notice-session-released-1", Some(&system));
        a_while(context);
        assert_eq!(first.service.count(), 0);
        drop(first.notice);

        files.put(&released());
        let second = files.start(context, "updates-notice-session-released-2", Some(&system));
        until(context, "the Liberação", || second.notice.shown() != 0);
        let notice = second.service.history().remove(0);
        assert_eq!(notice.summary, RELEASED);
        assert_eq!(notice.body, "O problema foi resolvido. Há atualizações para instalar, e já é seguro atualizar.");
        assert_eq!(notice.actions.len(), 1);
        assert_eq!((notice.actions[0].key.as_str(), notice.actions[0].label.as_str()), ("default", "Ver atualizações"));
        second.service.invoke(notice.id, "default", None);
        until(context, "the page", || second.opened.get() == 1);

        second.service.dismiss(notice.id);
        let checks = pk.asked_of("GetDetails").len();
        until(context, "two more checks", || pk.asked_of("GetDetails").len() >= checks + 2);
        a_while(context);
        assert_eq!(second.service.count(), 0, "neither again nor as the invitation");
    });
}

/// With nothing to install, or no PackageKit to say, the Liberação says only that it is safe.
#[test]
fn a_liberacao_with_nothing_to_install_says_so() {
    in_own_context(|context| {
        for (name, packagekit) in [("empty", true), ("absent", false)] {
            let files = Files::new(&format!("liberado-{name}"));
            let system = Bus::start(&format!("updates-notice-system-{name}"));
            let _pk = packagekit.then(|| Packagekit::start(&system.address, Vec::new()));
            files.put(&suspended([REASON; 3]));
            let setup = files.start(context, &format!("updates-notice-session-{name}"), Some(&system));
            files.put(&released());
            until(context, name, || setup.service.count() == 1);
            let notice = setup.service.history().remove(0);
            assert_eq!((notice.summary.as_str(), notice.body.as_str()), (RELEASED, "O problema foi resolvido e já é seguro atualizar."));
        }
        // nor without a system bus
        let files = Files::new("liberado-sem-barramento");
        files.put(&suspended([REASON; 3]));
        let setup = files.start(context, "updates-notice-session-released-nobus", None);
        files.put(&released());
        until(context, "without a bus", || setup.service.count() == 1);
    });
}

#[test]
fn a_session_that_knew_of_no_suspension_is_told_of_no_end() {
    in_own_context(|context| {
        let files = Files::new("sem-saber");
        files.put(&released());
        let setup = files.start(context, "updates-notice-session-unknown", None);
        a_while(context);
        files.put(&expired());
        a_while(context);
        files.put(&released());
        a_while(context);
        assert_eq!(setup.service.count(), 0);
    });
}

/// The end by time is told in its own words, once, and the Liberação that comes after it is still
/// told. A state that cannot be relied on in between tells nothing and forgets nothing.
#[test]
fn a_suspension_that_expired_is_told_once_and_its_liberacao_after() {
    in_own_context(|context| {
        let files = Files::new("vencido");
        files.put(&suspended(LONG));
        let first = files.start(context, "updates-notice-session-expired-1", None);
        files.put("<html>");
        a_while(context);
        assert_eq!(first.service.count(), 0);
        files.put(&expired());
        until(context, "the end", || first.service.count() == 1);
        let notice = first.service.history().remove(0);
        assert_eq!(notice.summary, EXPIRED);
        assert_eq!(
            notice.body,
            "O prazo da suspensão acabou e as atualizações voltaram a funcionar, mas ainda não confirmamos que o problema \
             foi resolvido. Antes de atualizar, veja os avisos em koemaos.com.br."
        );

        let second = files.start(context, "updates-notice-session-expired-2", None);
        a_while(context);
        assert_eq!(second.service.count(), 0, "told at the login before");
        files.put(&released());
        until(context, "the Liberação", || second.service.count() == 1);
        assert_eq!(second.service.history()[0].summary, RELEASED);
    });
}

/// The updates pile up during a suspension: a day after its end by time the invitation to install them
/// comes beside the warning that the problem may still be there, never in its place. The Liberação
/// takes the warning's.
#[test]
fn the_invitation_does_not_take_the_place_of_the_warning_of_the_end_by_time() {
    in_own_context(|context| {
        let files = Files::new("vencido-convite");
        let system = Bus::start("updates-notice-system-expired");
        let pk = Packagekit::start(&system.address, two());
        files.put(&suspended([REASON; 3]));
        let setup = files.start(context, "updates-notice-session-expired-list", Some(&system));
        until(context, "a check", || !pk.asked_of("GetUpdates").is_empty());
        // a few seconds short of a day
        files.put(&ended(DAY - 4));
        let titles = || -> Vec<String> {
            setup
                .service
                .history()
                .iter()
                .map(|notice| notice.summary.clone())
                .collect()
        };
        until(context, "the warning", || titles() == [EXPIRED]);
        two_checks(context, &pk);
        assert_eq!(titles(), [EXPIRED], "quiet for the day");
        until(context, "the invitation", || {
            titles().iter().any(|title| title == "Atualizações disponíveis")
        });
        a_while(context);
        let mut both = titles();
        both.sort();
        assert_eq!(both, [EXPIRED, "Atualizações disponíveis"]);

        files.put(&released());
        until(context, "the Liberação", || titles().iter().any(|title| title == RELEASED));
        a_while(context);
        assert!(!titles().iter().any(|title| title == EXPIRED), "{:?}", titles());
        // both are in the Histórico, and each opens the page
        let notices = setup.service.history();
        assert_eq!(notices.len(), 2);
        for (clicks, notice) in notices.iter().enumerate() {
            setup.service.invoke(notice.id, "default", None);
            until(context, &notice.summary, || setup.opened.get() == clicks as u32 + 1);
        }
    });
}

/// For a day after the end by time the warning is alone, and a Liberação in that day brings things
/// back at once: it says itself that there are updates.
#[test]
fn a_liberacao_within_the_day_after_the_end_by_time_says_there_are_updates() {
    in_own_context(|context| {
        let files = Files::new("vencido-liberado");
        let system = Bus::start("updates-notice-system-day");
        let pk = Packagekit::start(&system.address, two());
        files.put(&suspended([REASON; 3]));
        let setup = files.start(context, "updates-notice-session-day", Some(&system));
        until(context, "a check", || !pk.asked_of("GetUpdates").is_empty());
        files.put(&ended(60));
        let titles = || -> Vec<String> {
            setup
                .service
                .history()
                .iter()
                .map(|notice| notice.summary.clone())
                .collect()
        };
        until(context, "the warning", || titles() == [EXPIRED]);
        two_checks(context, &pk);
        assert_eq!(titles(), [EXPIRED]);
        assert!(
            !files.memory().unwrap().exists(),
            "nothing was told of the updates"
        );

        files.put(&released());
        until(context, "the Liberação", || titles() == [RELEASED]);
        two_checks(context, &pk);
        assert_eq!(titles(), [RELEASED]);
        assert!(setup.service.history()[0].body.contains("Há atualizações"));
    });
}

/// A login within that day is quiet, and keeps nothing as told; a Liberação then brings the
/// invitation at the next check.
#[test]
fn a_login_within_the_day_after_the_end_by_time_is_not_invited() {
    in_own_context(|context| {
        let files = Files::new("vencido-entrada");
        let system = Bus::start("updates-notice-system-login");
        let pk = Packagekit::start(&system.address, two());
        files.put(&ended(DAY - 60));
        let setup = files.start(context, "updates-notice-session-login", Some(&system));
        two_checks(context, &pk);
        assert_eq!(setup.service.count(), 0);
        assert!(
            !files.memory().unwrap().exists(),
            "nothing was told of the updates"
        );
        files.put(&released());
        until(context, "the invitation", || setup.service.count() == 1);
        assert_eq!(setup.service.history()[0].summary, "Atualizações disponíveis");
    });
}

#[test]
fn a_login_after_that_day_is_invited() {
    in_own_context(|context| {
        let files = Files::new("vencido-depois");
        let system = Bus::start("updates-notice-system-later");
        let _pk = Packagekit::start(&system.address, two());
        files.put(&ended(DAY + 60));
        let setup = files.start(context, "updates-notice-session-later", Some(&system));
        until(context, "the invitation", || setup.service.count() == 1);
        assert_eq!(setup.service.history()[0].summary, "Atualizações disponíveis");
    });
}

/// About ninety words are not read in five seconds.
#[test]
fn a_stopped_update_and_the_end_by_time_stay_until_closed_and_the_liberacao_leaves() {
    in_own_context(|context| {
        let files = Files::new("tempo");
        files.put(&suspended(LONG));
        files.bar();
        let setup = files.start(context, "updates-notice-session-stay", None);
        for (state, title, timeout) in [
            (None, SUSPENDED, Timeout::Never),
            (Some(expired()), EXPIRED, Timeout::Never),
            (Some(released()), RELEASED, Timeout::Default),
        ] {
            if let Some(state) = state {
                files.put(&state);
            }
            until(context, title, || setup.service.history().first().is_some_and(|notice| notice.summary == title));
            assert_eq!(setup.service.count(), 1, "each in the place of the one before");
            assert_eq!(setup.service.history()[0].timeout, timeout, "{title}");
        }
    });
}

/// What the suspension says next may come before the server answered for what is on screen: it
/// waits, takes its place and keeps its order, and the last one stands.
#[test]
fn what_comes_before_the_server_answered_takes_the_place_of_what_is_on_screen_in_order() {
    in_own_context(|context| {
        let files = Files::new("sem-resposta");
        files.put(&suspended([REASON; 3]));
        files.bar();
        let session = Bus::start("updates-notice-session-unanswered");
        let server = Held::start(context, session.connect());
        let _notice = Notice::start(
            &server.connection,
            None,
            TIMING,
            files.memory(),
            &files.state(),
            || {},
        );
        assert_eq!(server.call(context, 1), (0, SUSPENDED.to_owned()));
        files.put(&expired());
        a_while(context);
        files.put(&released());
        a_while(context);
        assert_eq!(server.heard(), 1, "one at a time");
        server.answer(0, 7);
        assert_eq!(server.call(context, 2), (7, EXPIRED.to_owned()));
        server.answer(1, 7);
        assert_eq!(server.call(context, 3), (7, RELEASED.to_owned()));
        server.answer(2, 7);
        a_while(context);
        assert_eq!(server.heard(), 3);
    });
}

/// The next one waits no longer than the bus call does: a `Notify` never answered does not hold it.
#[test]
fn a_notify_never_answered_does_not_hold_the_next_one() {
    in_own_context(|context| {
        let files = Files::new("nunca");
        files.put(&suspended([REASON; 3]));
        files.bar();
        let session = Bus::start("updates-notice-session-never");
        let server = Held::start(context, session.connect());
        let _notice = Notice::start(
            &server.connection,
            None,
            TIMING,
            files.memory(),
            &files.state(),
            || {},
        );
        server.call(context, 1);
        files.put(&released());
        assert_eq!(
            server.call(context, 2),
            (0, RELEASED.to_owned()),
            "there is no id to replace"
        );
    });
}

/// A `Notify` refused leaves on screen what was there: the next one still takes its place.
#[test]
fn after_a_refused_notify_the_next_one_replaces_what_is_still_there() {
    in_own_context(|context| {
        let files = Files::new("recusa");
        files.put(&suspended([REASON; 3]));
        files.bar();
        let session = Bus::start("updates-notice-session-refusing");
        let server = Held::start(context, session.connect());
        let _notice = Notice::start(
            &server.connection,
            None,
            TIMING,
            files.memory(),
            &files.state(),
            || {},
        );
        server.call(context, 1);
        server.answer(0, 7);
        files.put(&expired());
        assert_eq!(server.call(context, 2).0, 7);
        server.refuse(1);
        files.put(&released());
        assert_eq!(server.call(context, 3), (7, RELEASED.to_owned()));
    });
}

/// The one on screen may be closed by the person before the next: the id it had brings nothing back.
#[test]
fn what_comes_after_a_closed_warning_is_one_notice_of_its_own() {
    in_own_context(|context| {
        let files = Files::new("fechado");
        files.put(&suspended([REASON; 3]));
        files.bar();
        let setup = files.start(context, "updates-notice-session-closed", None);
        until(context, "the warning", || setup.notice.shown() != 0);
        setup.service.dismiss(setup.notice.shown());
        assert_eq!(setup.service.count(), 0);
        files.put(&released());
        until(context, "the Liberação", || setup.service.count() == 1);
        a_while(context);
        assert_eq!(setup.service.count(), 1);
        assert_eq!(setup.service.history()[0].summary, RELEASED);
    });
}

/// A server that takes no Notificação has told nobody: it is told at a later look.
#[test]
fn what_no_server_took_is_told_later() {
    in_own_context(|context| {
        let files = Files::new("sem-servidor");
        files.put(&suspended([REASON; 3]));
        files.bar();
        let session = Bus::start("updates-notice-session-noserver");
        let connection = session.connect();
        let _notice = Notice::start(&connection, None, TIMING, files.memory(), &files.state(), || {});
        a_while(context);
        let service = Service::start(&connection, |_| {}).expect("the service starts");
        until(context, "the notice", || service.count() == 1);
        assert_eq!(service.history()[0].summary, SUSPENDED);
    });
}

//! The password window of the Koema's polkit agent, with the real shell, a
//! fake polkitd on the test's own system bus (`private_polkit`) and the shell's scripted helper
//! (`KOEMA_POLKIT_HELPER`, which the harness always sets): no test reaches this machine's polkit
//! or PAM, and no password is ever checked by anything but the script's first line.

mod keyring;

use super::*;
use crate::seen::{Node, Screen};
use crate::{
    camera::Camera,
    private_polkit::{Polkitd, Reply, answered},
};
use koema_shell::polkit::{account, own_uid};

const KEY_TAB: u32 = 15;
const KEY_SPACE: u32 = 57;
const KEY_ENTER: u32 = 28;
const TITLE: &str = "Autenticação necessária";
const MESSAGE: &str = "Autenticação é necessária para executar o programa como administrador";
const WRONG: &str = "A senha não está certa. Tente de novo.";
const ANOTHER: &str = "Há outro pedido de senha esperando.";
const CANCELLED: &str = "org.freedesktop.PolicyKit1.Error.Cancelled";

/// The shell in the Koema's session (or, `in_window_mode`, in another desktop's), its stderr in
/// a file, with a fake polkitd on its system bus, taking the password `password`.
struct Session {
    runtime_dir: PathBuf,
    _system: Bus,
    polkitd: Polkitd,
    seen: Seen,
    koema_comp: KoemaComp,
    shell: ShellSupervisor,
}

impl KoemaComp {
    /// The popups the window has open, as the compositor has them.
    fn password_popups(&self, shell: &ShellSupervisor) -> Vec<Rectangle<i32, Logical>> {
        let client = shell.client().map(|c| c.id());
        let mut found = Vec::new();
        for output in &self.outputs {
            let map = layer_map_for_output(output);
            for layer in map.layers().filter(|l| {
                l.namespace() == "koema-password" && l.wl_surface().client().map(|c| c.id()) == client
            }) {
                for (popup, place) in PopupManager::popups_for_surface(layer.wl_surface()) {
                    found.push(Rectangle::new(place, popup.geometry().size));
                }
            }
        }
        found
    }
}

impl Session {
    fn start(name: &str, password: &str, in_window_mode: bool) -> Self {
        Self::start_in(runtime_dir(name), name, password, in_window_mode)
    }

    fn start_in(runtime_dir: PathBuf, name: &str, password: &str, in_window_mode: bool) -> Self {
        pin(&runtime_dir, &[]);
        std::fs::write(runtime_dir.join("polkit-helper"), format!("{password}\n")).unwrap();
        let system = Bus::system(&runtime_dir);
        let polkitd = Polkitd::start(&system.address);
        let seen = Seen::start(&format!("senha-{name}"));
        let mut koema_comp = KoemaComp::new();
        koema_comp.add_monitor("1", (1280, 720));
        // the shell's stderr in a file, to look for what it must never say
        let log = runtime_dir.join("shell.log");
        let desktop = if in_window_mode {
            "XDG_CURRENT_DESKTOP=KDE"
        } else {
            "XDG_CURRENT_DESKTOP=Koema"
        };
        // an assignment of `env`, as the desktop's
        let cancelled_answers = match runtime_dir.join("cancelled-answers").exists() {
            true => "KOEMA_TEST_CANCELLED_ANSWERS=1",
            false => "KOEMA_TEST_NOTHING=",
        };
        // the tests' asker taken for the keyring's ssh agent
        let ssh_agent = match runtime_dir.join("asker-is-ssh-agent").exists() {
            true => format!("KOEMA_TEST_SSH_AGENT={}", std::env::current_exe().unwrap().display()),
            false => "KOEMA_TEST_NOTHING=".to_owned(),
        };
        let command = [
            desktop,
            &ssh_agent,
            cancelled_answers,
            "sh",
            "-c",
            "exec \"$0\" 2>>\"$1\"",
            env!("CARGO_BIN_EXE_koema-shell"),
            log.to_str().unwrap(),
        ];
        let shell = started_as_the_shell(&runtime_dir, Some("cairo"), None, Some(&seen), &command);
        let mut session = Self {
            runtime_dir,
            _system: system,
            polkitd,
            seen,
            koema_comp,
            shell,
        };
        let Session {
            koema_comp,
            shell,
            polkitd,
            ..
        } = &mut session;
        koema_comp.run_until(
            shell,
            "the bar, and the agent registered in the Koema's session",
            |k, s| {
                let ready = k.bars(s)[0].is_some() && (in_window_mode || polkitd.registered());
                ready.then_some(())
            },
        );
        session
    }

    /// A moment for the shell to draw, then the monitor's picture, if pictures are wanted.
    fn shoot(&mut self, camera: &mut Camera, name: &str) {
        self.koema_comp.idle(&mut self.shell);
        let output = self.koema_comp.outputs[0].clone();
        camera.take(&mut self.koema_comp.state, &output, name);
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.runtime_dir.join("shell.log")).unwrap_or_default()
    }

    /// What the window shows.
    fn window(&self) -> Screen {
        self.seen.screen().window(TITLE)
    }

    /// The password entry, named by what PAM asks.
    fn entry(&self) -> Option<Node> {
        let window = self.window();
        (window.nodes().iter())
            .find(|node| node.name == "Senha" && node.role != "label")
            .cloned()
    }

    fn says(&self, text: &str) -> bool {
        self.window().says(text)
    }

    /// Where the window's surface is on the first monitor.
    fn geometry(&self) -> Option<Rectangle<i32, Logical>> {
        let map = layer_map_for_output(&self.koema_comp.outputs[0]);
        let layer = map.layers().find(|layer| layer.namespace() == "koema-password")?;
        map.layer_geometry(layer)
    }

    fn open(&self) -> bool {
        self.koema_comp
            .layers()
            .iter()
            .flatten()
            .any(|layer| layer == "koema-password")
    }

    /// Runs Koema Comp until `done` holds of the window.
    fn wait<T>(&mut self, what: &str, mut done: impl FnMut(&Screen, &Seen) -> Option<T>) -> T {
        let Self {
            koema_comp,
            shell,
            seen,
            ..
        } = self;
        koema_comp.run_until(shell, what, |_, _| done(&seen.screen().window(TITLE), seen))
    }

    /// Runs Koema Comp until the window is there, or gone.
    fn wait_open(&mut self, what: &str, open: bool) {
        let Self {
            koema_comp, shell, ..
        } = self;
        koema_comp.run_until(shell, what, |k, _| {
            let there = k.layers().iter().flatten().any(|layer| layer == "koema-password");
            (there == open).then_some(())
        });
    }

    /// Waits until polkitd has the answer to `reply`.
    fn answer_of(&mut self, what: &str, reply: &Reply) -> Result<(), String> {
        let Self {
            koema_comp, shell, ..
        } = self;
        koema_comp.run_until(shell, what, |_, _| answered(reply))
    }

    /// The uids the helper was started for, in order.
    fn asked(&self) -> Vec<String> {
        let tries = std::fs::read_to_string(self.runtime_dir.join("polkit-helper.tries"));
        tries.unwrap_or_default().lines().map(str::to_owned).collect()
    }

    /// Waits for the entry to have the keyboard, as a person would before typing.
    fn until_the_entry_has_the_keyboard(&mut self) -> Node {
        let Self {
            koema_comp,
            shell,
            seen,
            ..
        } = self;
        koema_comp.run_until(shell, "the entry, with the keyboard", |_, _| {
            let window = seen.screen().window(TITLE);
            (window.nodes().iter())
                .find(|node| node.name == "Senha" && node.role != "label" && node.focused && node.sensitive)
                .cloned()
        })
    }

    /// The first of two requests withdrawn by polkitd, its window saying so.
    fn withdrawn_with_another_waiting(&mut self) -> (Reply, Reply) {
        let uid = own_uid();
        let first = self.polkitd.begin("cookie-1", "Primeiro pedido", "", &[uid]);
        self.until_the_entry_has_the_keyboard();
        let second = self.polkitd.begin("cookie-2", "Segundo pedido", "", &[uid]);
        let _ = self.polkitd.cancel("cookie-1");
        self.answer_of("the first withdrawn", &first).unwrap_err();
        self.wait("the end said", |window, _| window.says("Foi cancelado.").then_some(()));
        (first, second)
    }

    /// Waits for Cancelar to have the keyboard.
    fn on_cancelar(&mut self) {
        self.wait("Cancelar, with the keyboard", |window, _| {
            window.find("button", "Cancelar").filter(|button| button.focused).map(|_| ())
        });
    }

    /// Locks the session with `locker`; a frame without the session is what confirms it.
    fn lock(&mut self, locker: &mut TestWindow) -> ext_session_lock_v1::ExtSessionLockV1 {
        let lock = locker.lock_session(&mut self.koema_comp, &mut self.shell);
        let output = self.koema_comp.outputs[0].clone();
        crate::camera::Screen::new(&output).frame(&mut self.koema_comp.state, false);
        lock
    }

    /// Presses `keys` 0.15 s apart, as fingers in a hurry do.
    fn hurried(&mut self, keys: &[u32]) {
        for key in keys {
            self.koema_comp.type_key(*key);
            let until = Instant::now() + Duration::from_millis(150);
            while Instant::now() < until {
                self.koema_comp.turn(&mut self.shell);
                thread::sleep(Duration::from_millis(5));
            }
        }
    }

    /// Holds `key` down for `millis`: the shell repeats it, as it does a real keyboard's.
    fn hold(&mut self, key: u32, millis: u64) {
        for state in [KeyState::Pressed, KeyState::Released] {
            let time = self.koema_comp.time();
            self.koema_comp.state.key(Keycode::new(key + 8), state, time);
            if state == KeyState::Pressed {
                self.koema_comp.pause(&mut self.shell, millis);
            }
        }
        self.koema_comp.idle(&mut self.shell);
    }

    /// Nothing a screen reader is told, or the shell's log, says `word`.
    fn never_said(&self, word: &str) {
        let screen = self.seen.screen();
        assert!(!screen.dump().contains(word), "{}", screen.dump());
        for node in screen.nodes() {
            assert!(!self.seen.description(node).contains(word), "{node:?}");
        }
        assert!(!self.log().contains(word), "{}", self.log());
    }
}

#[test]
fn the_window_asks_the_password_and_passes_it_to_the_helper_only() {
    let mut s = Session::start("janela", "segredo", false);
    let uid = own_uid();
    assert!(!s.open(), "nothing asked, no window");
    let reply = s.polkitd.begin("cookie-1", MESSAGE, "", &[uid]);
    let entry = s.until_the_entry_has_the_keyboard();
    assert!(
        s.open() && s.says(MESSAGE) && s.says(&account(uid).shown()),
        "{}",
        s.window().dump()
    );
    assert!(
        s.window()
            .find("button", "Autenticar")
            .is_some_and(|button| button.sensitive),
        "{}",
        s.window().dump()
    );
    assert_eq!(s.asked(), [uid.to_string()]);
    // over the whole monitor, on the Overlay layer
    assert_eq!(
        s.geometry().map(|geometry| (geometry.size.w, geometry.size.h)),
        Some((1280, 720))
    );

    // typed: a screen reader, the tooltips and the log are told nothing of it
    s.koema_comp.type_text("errada");
    s.wait("six letters typed, hidden", |_, seen| {
        (seen.text(&entry).chars().count() == 6).then_some(())
    });
    assert_ne!(s.seen.text(&entry), "errada");
    s.never_said("errada");
    // a wrong one: said in the window's words, which stays open with the keyboard on the entry
    s.koema_comp.type_key(28);
    s.wait("the wrong password said", |window, _| {
        window.says(WRONG).then_some(())
    });
    let entry = s.until_the_entry_has_the_keyboard();
    assert_eq!(s.seen.text(&entry), "", "what was typed is gone");
    assert_eq!(answered(&reply), None);
    s.never_said("errada");
    // the right one, by the button's key
    s.koema_comp.type_text("segredo");
    s.wait("seven letters typed", |_, seen| {
        (seen.text(&entry).chars().count() == 7).then_some(())
    });
    s.never_said("segredo");
    s.koema_comp.type_key(28);
    assert_eq!(s.answer_of("polkitd's answer", &reply), Ok(()));
    s.wait_open("the window gone", false);
    s.never_said("segredo");
    assert_eq!(s.asked().len(), 2, "one try for each password: {:?}", s.asked());
}

const ENGLISH_PARENTAL: &str = "Authentication is required to change another user\u{2019}s app filter.";
const PARENTAL: &str = "É preciso a senha de administrador para mudar os limites de outra conta.";

#[test]
fn the_painels_own_actions_are_worded_by_their_action_id_and_every_other_keeps_polkitds_words() {
    let mut s = Session::start("palavras", "segredo", false);
    let uid = own_uid();
    // malcontent's file has `pt-BR`, polkitd looks for `pt_BR`: polkitd sends English; the id decides, not the words
    let first = s.polkitd.begin_action("com.endlessm.ParentalControls.AppFilter.ChangeAny", "um", ENGLISH_PARENTAL, "", &[uid]);
    s.until_the_entry_has_the_keyboard();
    assert!(s.says(PARENTAL) && !s.says("Authentication"), "{}", s.window().dump());
    s.koema_comp.type_key(1);
    s.answer_of("cancelled", &first).unwrap_err();
    s.wait_open("the window gone", false);
    // the same words under another id (and an id of an action we do not word) stay as polkitd sent them
    let second = s.polkitd.begin_action("org.freedesktop.NetworkManager.reload", "dois", ENGLISH_PARENTAL, "", &[uid]);
    s.until_the_entry_has_the_keyboard();
    assert!(s.says(ENGLISH_PARENTAL) && !s.says(PARENTAL), "{}", s.window().dump());
    s.koema_comp.type_key(1);
    s.answer_of("cancelled", &second).unwrap_err();
    s.wait_open("the window gone", false);
    // an action polkitd words well already (login1 has Portuguese) keeps polkitd's words
    let third = s.polkitd.begin_action("org.freedesktop.login1.power-off", "tres", "Autenticação é necessária para desligar o sistema.", "", &[uid]);
    s.until_the_entry_has_the_keyboard();
    assert!(s.says("Autenticação é necessária para desligar o sistema."), "{}", s.window().dump());
    s.koema_comp.type_key(1);
    s.answer_of("cancelled", &third).unwrap_err();
    s.wait_open("the window gone", false);
}

#[test]
fn escape_and_cancelar_give_up_and_the_next_request_is_shown() {
    let mut s = Session::start("cancelar", "segredo", false);
    let uid = own_uid();
    let first = s.polkitd.begin("cookie-1", "Primeiro pedido", "", &[uid]);
    let second = s.polkitd.begin("cookie-2", "Segundo pedido", "", &[uid]);
    s.until_the_entry_has_the_keyboard();
    assert!(
        s.says("Primeiro pedido") && !s.says("Segundo pedido"),
        "one at a time"
    );
    s.koema_comp.type_key(1); // Esc
    assert_eq!(
        s.answer_of("the first cancelled", &first),
        Err(CANCELLED.to_owned())
    );
    s.wait("the second request", |window, _| {
        window.says("Segundo pedido").then_some(())
    });
    s.until_the_entry_has_the_keyboard();
    assert_eq!(answered(&second), None);
    let cancel = s.window().find("button", "Cancelar").cloned().expect("Cancelar");
    s.seen.click(&cancel);
    assert_eq!(
        s.answer_of("the second cancelled", &second),
        Err(CANCELLED.to_owned())
    );
    s.wait_open("the window gone", false);
    // one polkitd withdraws says so, and Esc closes it
    let third = s.polkitd.begin("cookie-3", "Terceiro pedido", "", &[uid]);
    s.until_the_entry_has_the_keyboard();
    let _ = s.polkitd.cancel("cookie-3");
    assert_eq!(
        s.answer_of("the third withdrawn", &third),
        Err(CANCELLED.to_owned())
    );
    s.wait("the end said", |window, _| window.says("Foi cancelado.").then_some(()));
    s.koema_comp.type_key(1);
    s.wait_open("the window gone", false);
}

/// polkitd withdraws the request while the password is typed: the window stays, says so, and takes
/// the rest of it, however long the person stops before typing on, the Enter that ends it too. Only
/// Esc or Cancelar leaves it; the next request then shows at once.
#[test]
fn a_request_withdrawn_while_typing_keeps_the_window_until_the_person_leaves_it() {
    let mut s = Session::start("retirado", "segredo", false);
    let mut under = TestWindow::open(&mut s.koema_comp, &mut s.shell, "sob", "Sob a senha");
    let uid = own_uid();
    for leaves_by in ["escape", "cancelar"] {
        let first = s.polkitd.begin("cookie-1", "Primeiro pedido", "", &[uid]);
        s.until_the_entry_has_the_keyboard();
        let tries = s.asked().len();
        s.koema_comp.type_text("meta");
        let second = s.polkitd.begin("cookie-2", "Segundo pedido", "", &[uid]);
        let _ = s.polkitd.cancel("cookie-1");
        s.answer_of("the first withdrawn", &first).unwrap_err();
        s.wait("the end said", |window, _| window.says("Foi cancelado.").then_some(()));
        s.koema_comp.pause(&mut s.shell, 5000);
        s.koema_comp.type_text("de");
        s.koema_comp.type_key(28);
        s.koema_comp.type_key(KEY_SPACE);
        s.koema_comp.idle(&mut s.shell);
        assert!(s.open() && s.says("Foi cancelado.") && s.says("Primeiro pedido"), "{leaves_by}");
        assert!(!s.says("Segundo pedido"), "{leaves_by}");
        // a screen reader is still on a password entry, with nothing in it, and is told no letter
        let entry = s.entry().expect("the entry");
        assert!(entry.focused && entry.sensitive, "{leaves_by}: {entry:?}");
        assert_eq!(s.seen.text(&entry), "", "{leaves_by}");
        assert_eq!(answered(&second), None, "{leaves_by}");
        let left = Instant::now();
        if leaves_by == "escape" {
            s.koema_comp.type_key(1);
        } else {
            let cancel = s.window().find("button", "Cancelar").cloned().expect("Cancelar");
            s.seen.click(&cancel);
        }
        s.wait("the second request", |window, _| window.says("Segundo pedido").then_some(()));
        assert!(left.elapsed() < Duration::from_secs(2), "at once: {:?}", left.elapsed());
        let entry = s.until_the_entry_has_the_keyboard();
        assert_eq!(s.seen.text(&entry), "", "nothing of the first");
        assert_eq!(answered(&second), None, "{leaves_by}");
        assert_eq!(s.asked().len(), tries + 1, "nothing was sent to it: {leaves_by}");
        s.koema_comp.type_key(1);
        s.answer_of("the second given up", &second).unwrap_err();
        s.wait_open("the window gone", false);
    }
    assert!(under.sync(&mut s.koema_comp, &mut s.shell).keys.is_empty());
    // with nothing more asked the window under it has the keyboard again
    s.koema_comp.type_text("d");
    assert_eq!(under.sync(&mut s.koema_comp, &mut s.shell).keys.len(), 1);
}

/// The monitors change with the cancelled window up: it is made again, still says so, and no key
/// reaches the window underneath.
#[test]
fn a_cancelled_window_is_still_there_after_the_monitors_change() {
    let mut s = Session::start("cancelada-monitor", "segredo", false);
    let mut under = TestWindow::open(&mut s.koema_comp, &mut s.shell, "sob", "Sob a senha");
    let reply = s.polkitd.begin("cookie-1", MESSAGE, "", &[own_uid()]);
    s.until_the_entry_has_the_keyboard();
    let _ = s.polkitd.cancel("cookie-1");
    s.answer_of("withdrawn", &reply).unwrap_err();
    s.wait("the end said", |window, _| window.says("Foi cancelado.").then_some(()));
    let first = s.koema_comp.outputs[0].clone();
    for change in ["one comes", "its own goes"] {
        match change {
            "one comes" => _ = s.koema_comp.add_monitor("2", (1920, 1080)),
            _ => s.koema_comp.remove_monitor(&first),
        }
        let changed = Instant::now();
        while changed.elapsed() < ANSWER {
            s.koema_comp.type_text("d");
            s.koema_comp.pause(&mut s.shell, 5);
        }
        s.wait_open("the window made again", true);
        assert!(s.says("Foi cancelado."), "{change}");
        let entry = s.until_the_entry_has_the_keyboard();
        assert_eq!(s.seen.text(&entry), "", "{change}");
    }
    assert!(under.sync(&mut s.koema_comp, &mut s.shell).keys.is_empty());
    s.koema_comp.type_key(1);
    s.wait_open("the window gone", false);
}

/// The shell killed with the window up, asking or cancelled, while the password is typed: it does not
/// come back, no letter reaches the window underneath, and that one has the keyboard a second after
/// the last.
#[test]
fn the_shell_killed_while_typing_gives_no_letter_to_the_window_underneath() {
    for cancelled in [false, true] {
        let mut s = Session::start(&format!("morta-{cancelled}"), "segredo", false);
        let mut under = TestWindow::open(&mut s.koema_comp, &mut s.shell, "sob", "Sob a senha");
        let reply = s.polkitd.begin("cookie-1", MESSAGE, "", &[own_uid()]);
        s.until_the_entry_has_the_keyboard();
        if cancelled {
            let _ = s.polkitd.cancel("cookie-1");
            s.answer_of("withdrawn", &reply).unwrap_err();
            s.wait("the end said", |window, _| window.says("Foi cancelado.").then_some(()));
        }
        s.koema_comp.type_text("se");
        let old = s.shell.pid().unwrap();
        kill_process(Pid::from_raw(old as i32).unwrap(), Signal::KILL).unwrap();
        let killed = Instant::now();
        while killed.elapsed() < Duration::from_secs(3) {
            s.koema_comp.type_text("d");
            s.koema_comp.pause(&mut s.shell, 100);
        }
        assert!(under.sync(&mut s.koema_comp, &mut s.shell).keys.is_empty(), "{cancelled}");
        assert!(!s.open() && s.shell.pid().is_some_and(|pid| pid != old), "{cancelled}");
        s.koema_comp.pause(&mut s.shell, 1300);
        s.koema_comp.type_text("d");
        assert_eq!(under.sync(&mut s.koema_comp, &mut s.shell).keys.len(), 1, "{cancelled}");
    }
}

/// By the keyboard alone: Tab reaches Cancelar in the cancelled window, and Space or Enter presses it
/// there; on the entry they do nothing, and Tab goes back to it.
#[test]
fn tab_reaches_cancelar_in_the_cancelled_window_and_space_or_enter_press_it() {
    let mut s = Session::start("cancelada-tab", "segredo", false);
    for (press, back) in [(KEY_SPACE, false), (28, true)] {
        let (_first, second) = s.withdrawn_with_another_waiting();
        s.koema_comp.type_key(press);
        s.koema_comp.type_key(KEY_TAB);
        s.on_cancelar();
        if back {
            s.koema_comp.type_key(KEY_TAB);
            s.until_the_entry_has_the_keyboard();
            s.koema_comp.type_key(press);
            s.koema_comp.idle(&mut s.shell);
            assert!(s.says("Foi cancelado."), "Enter on the entry");
            s.koema_comp.type_key(KEY_TAB);
            s.on_cancelar();
        }
        s.koema_comp.type_text("d");
        s.koema_comp.idle(&mut s.shell);
        assert!(s.says("Foi cancelado."), "a letter");
        s.koema_comp.type_key(press);
        s.wait("the second request", |window, _| window.says("Segundo pedido").then_some(()));
        let entry = s.until_the_entry_has_the_keyboard();
        assert_eq!((s.seen.text(&entry).as_str(), answered(&second)), ("", None));
        s.koema_comp.type_key(1);
        s.answer_of("the second given up", &second).unwrap_err();
        s.wait_open("the window gone", false);
    }
}

/// Withdrawn with the keyboard on Cancelar: it goes back to the entry, so that the Space of a password
/// does not press it. And the Enter that ends the password sends nothing to the request that waits,
/// which already asks for its own.
#[test]
fn withdrawn_with_the_focus_elsewhere_the_entry_has_it_and_its_enter_answers_nothing() {
    let mut s = Session::start("cancelada-foco", "segredo", false);
    let uid = own_uid();
    let first = s.polkitd.begin("cookie-1", "Primeiro pedido", "", &[uid]);
    s.until_the_entry_has_the_keyboard();
    s.koema_comp.type_key(KEY_TAB);
    s.on_cancelar();
    let second = s.polkitd.begin("cookie-2", "Segundo pedido", "", &[uid]);
    let _ = s.polkitd.cancel("cookie-1");
    s.answer_of("the first withdrawn", &first).unwrap_err();
    s.wait("the end said", |window, _| window.says("Foi cancelado.").then_some(()));
    s.until_the_entry_has_the_keyboard();
    let Session { runtime_dir, koema_comp, shell, .. } = &mut s;
    let tries = runtime_dir.join("polkit-helper.tries");
    koema_comp.run_until(shell, "the second request's helper", |_, _| {
        (std::fs::read_to_string(&tries).unwrap_or_default().lines().count() == 2).then_some(())
    });
    s.koema_comp.idle(&mut s.shell);
    s.koema_comp.type_key(KEY_ENTER);
    s.koema_comp.idle(&mut s.shell);
    assert_eq!((s.asked().len(), answered(&second)), (2, None));
    s.koema_comp.type_key(1);
    s.wait("the second request", |window, _| window.says("Segundo pedido").then_some(()));
    s.until_the_entry_has_the_keyboard();
    assert!(!s.says(WRONG), "no empty answer was sent to it");
    s.koema_comp.type_key(1);
    s.answer_of("the second given up", &second).unwrap_err();
}

/// The case a person meets: half the password typed, the monitors change, the other half typed. The
/// window is made again with what was typed in it, and the password is accepted.
#[test]
fn half_typed_as_the_monitors_change_the_password_is_accepted() {
    let mut s = Session::start("metade", "segredo", false);
    let reply = s.polkitd.begin("cookie-1", MESSAGE, "", &[own_uid()]);
    let mut entry = s.until_the_entry_has_the_keyboard();
    let first = s.koema_comp.outputs[0].clone();
    let surface = |k: &KoemaComp| {
        let on = |output| {
            let map = layer_map_for_output(output);
            let layer = map.layers().find(|layer| layer.namespace() == "koema-password")?;
            Some(layer.wl_surface().clone())
        };
        k.outputs.iter().find_map(on)
    };
    let mut typed = 0;
    for (change, letters) in [("none", "se"), ("one comes", "gr"), ("its own goes", "edo")] {
        let before = surface(&s.koema_comp).expect("the window");
        match change {
            "none" => {}
            "one comes" => _ = s.koema_comp.add_monitor("2", (1920, 1080)),
            _ => s.koema_comp.remove_monitor(&first),
        }
        if change != "none" {
            let Session { koema_comp, shell, .. } = &mut s;
            koema_comp.run_until(shell, "the window made again, with the keyboard", |k, _| {
                let now = surface(k).filter(|now| *now != before)?;
                let focus = k.state.seat.get_keyboard().unwrap().current_focus();
                (focus == Some(KeyboardFocusTarget::Surface(now))).then_some(())
            });
            entry = s.until_the_entry_has_the_keyboard();
            assert_eq!(s.seen.text(&entry).chars().count(), typed, "{change}: what was typed is kept");
        }
        s.koema_comp.type_text(letters);
        typed += letters.len();
        s.wait("the letters, hidden", |_, seen| {
            (seen.text(&entry).chars().count() == typed).then_some(())
        });
    }
    s.koema_comp.type_key(28);
    assert_eq!(s.answer_of("polkitd's answer", &reply), Ok(()));
    assert_eq!(s.asked().len(), 1, "accepted at the first try");
    s.wait_open("the window gone", false);
}

/// Enter held down as polkitd withdraws the request: neither the held key nor its release does
/// anything, there or in the window underneath; Cancelar then leaves for the next request at once.
#[test]
fn enter_held_as_the_request_is_withdrawn_answers_nothing_and_cancelar_leaves() {
    let mut s = Session::start("segurado", "segredo", false);
    let mut under = TestWindow::open(&mut s.koema_comp, &mut s.shell, "sob", "Sob a senha");
    let uid = own_uid();
    let first = s.polkitd.begin("cookie-1", "Primeiro pedido", "", &[uid]);
    s.until_the_entry_has_the_keyboard();
    let second = s.polkitd.begin("cookie-2", "Segundo pedido", "", &[uid]);
    let _ = s.polkitd.cancel("cookie-1");
    s.answer_of("the first withdrawn", &first).unwrap_err();
    s.wait("the end said", |window, _| window.says("Foi cancelado.").then_some(()));
    let enter = Keycode::new(28 + 8);
    let time = s.koema_comp.time();
    s.koema_comp.state.key(enter, KeyState::Pressed, time);
    s.koema_comp.idle(&mut s.shell);
    assert!(s.open() && s.says("Foi cancelado."));
    let cancel = s.window().find("button", "Cancelar").cloned().expect("Cancelar");
    assert!(cancel.sensitive);
    let clicked = Instant::now();
    s.seen.click(&cancel);
    s.wait("the second request", |window, _| window.says("Segundo pedido").then_some(()));
    assert!(clicked.elapsed() < Duration::from_secs(3), "at once, not after the pause");
    s.until_the_entry_has_the_keyboard();
    let time = s.koema_comp.time();
    s.koema_comp.state.key(enter, KeyState::Released, time);
    s.koema_comp.idle(&mut s.shell);
    assert_eq!(answered(&second), None);
    assert_eq!(s.asked().len(), 2, "one try started for each, none by Enter");
    s.koema_comp.type_key(1);
    s.answer_of("the second given up", &second).unwrap_err();
    s.wait_open("the window gone", false);
    let heard = &under.sync(&mut s.koema_comp, &mut s.shell).keys;
    assert!(heard.is_empty(), "{heard:?}");
}

/// Keys pressed while the password is checked press no button: Enter twice with a wrong one does not
/// give the request up, and the field has the keyboard again after the refusal. Esc still gives it up.
#[test]
fn keys_pressed_while_the_password_is_checked_do_not_give_the_request_up() {
    let mut s = Session::start("dois-enter", "segredo", false);
    std::fs::write(s.runtime_dir.join("polkit-helper.slow"), "").unwrap();
    let reply = s.polkitd.begin("cookie-1", MESSAGE, "", &[own_uid()]);
    let entry = s.until_the_entry_has_the_keyboard();
    s.koema_comp.type_text("errada");
    s.wait("six letters typed", |_, seen| {
        (seen.text(&entry).chars().count() == 6).then_some(())
    });
    s.hurried(&[KEY_ENTER, KEY_ENTER, KEY_SPACE]);
    let window = s.window();
    let on_a_button = window.nodes().iter().any(|n| n.focused && n.role == "button");
    assert!(!on_a_button, "{}", window.dump());
    s.wait("the wrong password said", |window, _| {
        window.says(WRONG).then_some(())
    });
    let entry = s.until_the_entry_has_the_keyboard();
    assert_eq!(answered(&reply), None, "still asked");
    s.koema_comp.type_text("errada");
    s.wait("six letters typed again", |_, seen| {
        (seen.text(&entry).chars().count() == 6).then_some(())
    });
    s.hurried(&[KEY_ENTER, 1]);
    assert_eq!(s.answer_of("given up with Esc", &reply).unwrap_err(), CANCELLED);
}

/// Enter held down after a wrong password is one attempt: an empty one is no answer, PAM would count it,
/// and three lock the account.
#[test]
fn an_enter_held_down_sends_no_empty_password() {
    let mut s = Session::start("enter-segurado", "segredo", false);
    std::fs::write(s.runtime_dir.join("polkit-helper.slow"), "").unwrap();
    let reply = s.polkitd.begin("cookie-1", MESSAGE, "", &[own_uid()]);
    let entry = s.until_the_entry_has_the_keyboard();
    s.koema_comp.type_text("errada");
    s.wait("six letters typed", |_, seen| {
        (seen.text(&entry).chars().count() == 6).then_some(())
    });
    s.hold(KEY_ENTER, 8000);
    s.wait("the wrong password said", |window, _| {
        window.says(WRONG).then_some(())
    });
    s.until_the_entry_has_the_keyboard();
    // the try of the wrong password, and the one that asks now
    assert_eq!(s.asked().len(), 2, "one attempt");
    // nor does the button send it: the keyboard goes back to the entry
    let yes = s.window().find("button", "Autenticar").cloned().expect("Autenticar");
    s.koema_comp.type_key(KEY_TAB);
    s.on_cancelar();
    s.seen.click(&yes);
    let entry = s.until_the_entry_has_the_keyboard();
    // the keys of this test do repeat: a letter held is many
    s.hold(30, 2000);
    assert!(s.seen.text(&entry).chars().count() > 1, "the letter repeated");
    assert_eq!((s.asked().len(), answered(&reply)), (2, None), "still asked, still one attempt");
}

/// The password sent and the request withdrawn at the same moment: polkitd has one answer, whichever
/// came first, and the window does not stay for a request that was answered.
#[test]
fn sent_as_the_request_is_withdrawn_it_has_one_answer() {
    let mut s = Session::start("empate", "segredo", false);
    for (n, sent_first) in [true, false, true, false].into_iter().enumerate() {
        let cookie = format!("cookie-{n}");
        let reply = s.polkitd.begin(&cookie, MESSAGE, "", &[own_uid()]);
        let entry = s.until_the_entry_has_the_keyboard();
        s.koema_comp.type_text("segredo");
        s.wait("seven letters typed", |_, seen| {
            (seen.text(&entry).chars().count() == 7).then_some(())
        });
        if sent_first {
            s.koema_comp.type_key(28);
            s.koema_comp.turn(&mut s.shell);
        }
        let _ = s.polkitd.cancel(&cookie);
        if !sent_first {
            s.koema_comp.type_key(28);
        }
        let answer = s.answer_of("one answer", &reply);
        s.koema_comp.idle(&mut s.shell);
        match answer {
            Ok(()) => assert!(!s.says("Foi cancelado."), "{n}: it was answered"),
            Err(error) => {
                assert_eq!(error, CANCELLED, "{n}");
                s.wait("the end said", |window, _| window.says("Foi cancelado.").then_some(()));
                s.koema_comp.type_key(1);
            }
        }
        s.wait_open("the window gone", false);
    }
}

/// The session locked with the cancelled window up: the lock covers it, what is typed there is the
/// lock's, and the window is still there at the unlock, with the next request behind it.
#[test]
fn locked_with_the_cancelled_window_up_it_is_there_at_the_unlock() {
    let mut s = Session::start("trancado", "segredo", false);
    let mut locker = TestWindow::open(&mut s.koema_comp, &mut s.shell, "sob", "Sob a senha");
    let (first, second) = s.withdrawn_with_another_waiting();
    let lock = s.lock(&mut locker);
    s.koema_comp.type_text("meta");
    s.koema_comp.type_key(1);
    s.koema_comp.pause(&mut s.shell, 4000);
    locker.unlock_session(lock, &mut s.koema_comp, &mut s.shell);
    s.until_the_entry_has_the_keyboard();
    assert!(s.says("Foi cancelado.") && !s.says("Segundo pedido"), "the Esc was the lock's");
    s.koema_comp.type_key(1);
    s.wait("the second request", |window, _| window.says("Segundo pedido").then_some(()));
    let entry = s.until_the_entry_has_the_keyboard();
    assert_eq!(s.seen.text(&entry), "");
    assert_eq!((answered(&first).is_some(), answered(&second)), (true, None));
    assert!(locker.sync(&mut s.koema_comp, &mut s.shell).keys.is_empty());
}

/// The session locked with half the password typed: what is typed at the lock is the lock's, and at
/// the unlock the window is there with its half, takes the other and is answered.
#[test]
fn half_typed_as_the_session_is_locked_the_password_is_accepted_after_the_unlock() {
    let mut s = Session::start("trancado-metade", "segredo", false);
    let mut locker = TestWindow::open(&mut s.koema_comp, &mut s.shell, "sob", "Sob a senha");
    let reply = s.polkitd.begin("cookie-1", MESSAGE, "", &[own_uid()]);
    let entry = s.until_the_entry_has_the_keyboard();
    let letters = |s: &mut Session, count: usize| {
        s.wait("the letters, hidden", |_, seen| {
            (seen.text(&entry).chars().count() == count).then_some(())
        });
    };
    s.koema_comp.type_text("se");
    letters(&mut s, 2);
    let lock = s.lock(&mut locker);
    s.koema_comp.type_text("meta");
    s.koema_comp.type_key(KEY_ENTER);
    s.koema_comp.pause(&mut s.shell, 1000);
    assert_eq!(answered(&reply), None, "the Enter was the lock's");
    locker.unlock_session(lock, &mut s.koema_comp, &mut s.shell);
    s.until_the_entry_has_the_keyboard();
    letters(&mut s, 2);
    s.koema_comp.type_text("gredo");
    letters(&mut s, 7);
    s.koema_comp.type_key(KEY_ENTER);
    assert_eq!(s.answer_of("polkitd's answer", &reply), Ok(()));
    assert_eq!(s.asked().len(), 1, "accepted at the first try");
    s.wait_open("the window gone", false);
}

/// The program asking gives up while the session is locked, with half the password typed: at the unlock
/// the window says it was cancelled, with nothing left of what was typed, and Esc leaves it.
#[test]
fn given_up_during_the_lock_it_says_so_at_the_unlock_and_keeps_nothing_typed() {
    let mut s = Session::start("trancado-desiste", "segredo", false);
    let mut locker = TestWindow::open(&mut s.koema_comp, &mut s.shell, "sob", "Sob a senha");
    let reply = s.polkitd.begin("cookie-1", MESSAGE, "", &[own_uid()]);
    let entry = s.until_the_entry_has_the_keyboard();
    s.koema_comp.type_text("se");
    s.wait("two letters typed", |_, seen| {
        (seen.text(&entry).chars().count() == 2).then_some(())
    });
    let lock = s.lock(&mut locker);
    let _ = s.polkitd.cancel("cookie-1");
    assert_eq!(s.answer_of("the request withdrawn", &reply).unwrap_err(), CANCELLED);
    s.koema_comp.type_key(1);
    s.koema_comp.pause(&mut s.shell, 1000);
    locker.unlock_session(lock, &mut s.koema_comp, &mut s.shell);
    let entry = s.until_the_entry_has_the_keyboard();
    assert!(s.says("Foi cancelado."), "the Esc was the lock's");
    assert_eq!(s.seen.text(&entry), "");
    s.koema_comp.type_key(1);
    s.wait_open("the window gone", false);
}

/// The session locked as the person leaves the cancelled window: it goes behind the lock, though the
/// next request's window cannot have the keyboard there, and that one has it at the unlock.
#[test]
fn locked_as_the_next_request_shows_only_that_one_is_there_at_the_unlock() {
    let mut s = Session::start("trancado-troca", "segredo", false);
    let mut locker = TestWindow::open(&mut s.koema_comp, &mut s.shell, "sob", "Sob a senha");
    let (_first, second) = s.withdrawn_with_another_waiting();
    s.koema_comp.type_key(1);
    let lock = s.lock(&mut locker);
    s.koema_comp.type_text("meta");
    let Session { koema_comp, shell, seen, .. } = &mut s;
    koema_comp.run_until(shell, "the second request, the old window gone", |k, _| {
        let layers = k.layers();
        let windows = layers.iter().flatten().filter(|layer| *layer == "koema-password").count();
        (windows == 1 && seen.screen().window(TITLE).says("Segundo pedido")).then_some(())
    });
    locker.unlock_session(lock, &mut s.koema_comp, &mut s.shell);
    let entry = s.until_the_entry_has_the_keyboard();
    assert_eq!(s.seen.text(&entry), "", "nothing typed at the lock");
    assert_eq!(answered(&second), None);
    s.koema_comp.type_key(1);
    s.answer_of("the second given up", &second).unwrap_err();
    s.wait_open("the window gone", false);
    let heard = &locker.sync(&mut s.koema_comp, &mut s.shell).keys;
    assert!(heard.is_empty(), "{heard:?}");
}

/// The monitor it is on unplugged: it is on the other one, whole, with the keyboard, and the
/// request goes on.
#[test]
fn its_monitor_unplugged_the_window_is_on_the_other_one() {
    let mut s = Session::start("monitor", "segredo", false);
    s.koema_comp.add_monitor("2", (1920, 1080));
    s.koema_comp.idle(&mut s.shell);
    let reply = s.polkitd.begin("cookie-1", MESSAGE, "", &[own_uid()]);
    s.until_the_entry_has_the_keyboard();
    let first = s.koema_comp.outputs[0].clone();
    s.koema_comp.remove_monitor(&first);
    s.koema_comp.idle(&mut s.shell);
    s.wait_open("the window on the other monitor", true);
    s.until_the_entry_has_the_keyboard();
    let place = s.geometry().map(|geometry| (geometry.size.w, geometry.size.h));
    assert_eq!(place, Some((1920, 1080)));
    s.koema_comp.type_text("segredo");
    s.koema_comp.type_key(28);
    assert_eq!(s.answer_of("polkitd's answer", &reply), Ok(()));
    s.wait_open("the window gone", false);
}

/// Monitors come and go while the password is typed, with nothing waited for: every key goes to the
/// window or to nobody, never to the one underneath, though the window is made again each time.
#[test]
fn monitors_coming_and_going_while_typing_give_no_key_to_the_window_underneath() {
    let mut s = Session::start("monitores", "segredo", false);
    let mut under = TestWindow::open(&mut s.koema_comp, &mut s.shell, "sob", "Sob a senha");
    let reply = s.polkitd.begin("cookie-1", MESSAGE, "", &[own_uid()]);
    s.until_the_entry_has_the_keyboard();
    let first = s.koema_comp.outputs[0].clone();
    for change in ["one comes", "it goes", "one comes again", "its own goes"] {
        let gone = s.koema_comp.outputs.last().unwrap().clone();
        match change {
            "it goes" => s.koema_comp.remove_monitor(&gone),
            "its own goes" => s.koema_comp.remove_monitor(&first),
            _ => _ = s.koema_comp.add_monitor("2", (1920, 1080)),
        }
        let changed = Instant::now();
        let mut away = None;
        let mut turn = 0;
        while changed.elapsed() < ANSWER {
            s.koema_comp.turn(&mut s.shell);
            let focus = s.koema_comp.state.seat.get_keyboard().unwrap().current_focus();
            match (matches!(focus, Some(KeyboardFocusTarget::Surface(_))), away) {
                (false, None) => away = Some(Instant::now()),
                (true, Some(since)) => {
                    eprintln!("{change}: away from the window for {:?}", since.elapsed());
                    away = None;
                }
                _ => {}
            }
            assert!(
                !matches!(focus, Some(KeyboardFocusTarget::Window(_))),
                "{change}: the window underneath has the keyboard, after {:?}",
                changed.elapsed()
            );
            turn += 1;
            if turn % 4 == 0 {
                s.koema_comp.type_text("d");
            }
            thread::sleep(Duration::from_millis(1));
        }
        s.until_the_entry_has_the_keyboard();
        assert_eq!(answered(&reply), None, "{change}: still asked");
    }
    let heard = &under.sync(&mut s.koema_comp, &mut s.shell).keys;
    assert!(heard.is_empty(), "{heard:?}");
}

#[test]
fn a_locked_account_is_said_in_portuguese_with_nothing_to_type() {
    let mut s = Session::start("travada", "travar", false);
    let reply = s.polkitd.begin("cookie-1", MESSAGE, "", &[own_uid()]);
    s.wait("the locked account said", |window, _| {
        let locked = (window.nodes().iter()).find(|node| node.role == "label" && node.name.contains("travada"));
        let said = locked.is_some_and(|label| {
            label.name == "A conta foi travada depois de 3 tentativas de entrada erradas.\n(10 minutos para destravar)"
        });
        said.then_some(())
    });
    let window = s.window();
    assert!(
        window
            .find("button", "Autenticar")
            .is_some_and(|button| !button.sensitive),
        "{}",
        window.dump()
    );
    assert!(
        s.entry().is_none_or(|entry| !entry.sensitive),
        "{}",
        window.dump()
    );
    assert_eq!(
        answered(&reply),
        None,
        "nothing decided: only the user can give up"
    );
    let cancel = window.find("button", "Cancelar").cloned().expect("Cancelar");
    s.seen.click(&cancel);
    assert_eq!(s.answer_of("cancelled", &reply), Err(CANCELLED.to_owned()));
}

#[test]
fn with_two_administrators_the_user_chooses_who_types() {
    let mut s = Session::start("dois", "segredo", false);
    let own = own_uid();
    let other = if own == 0 { 1 } else { 0 };
    let reply = s
        .polkitd
        .begin("cookie-1", MESSAGE, "dialog-password", &[own, other]);
    s.until_the_entry_has_the_keyboard();
    let names = [account(own).shown(), account(other).shown()];
    let combo = s.window().find("combo box", &names[0]).cloned();
    assert!(combo.is_some(), "the choice: {}", s.window().dump());
    assert_eq!(
        s.asked(),
        [own.to_string()],
        "the first asked is this session's user"
    );
    // the choice: the dropdown opens its list, a popup of the window, and Down, Enter pick the
    // other. Only the compositor is asked while it opens: the reader's tree, walked meanwhile,
    // has been seen to stall the shell then.
    let toggle = s
        .window()
        .find("toggle button", &names[0])
        .cloned()
        .expect("the dropdown's button");
    s.seen.click(&toggle);
    {
        let Session {
            koema_comp, shell, ..
        } = &mut s;
        koema_comp.run_until(shell, "the list open", |k, sh| {
            (!k.password_popups(sh).is_empty()).then_some(())
        });
    }
    s.koema_comp.type_key(108); // Down
    s.koema_comp.type_key(28); // Enter
    s.wait("the other one chosen", |window, _| {
        window.find("toggle button", &names[1]).map(|_| ())
    });
    let Session {
        koema_comp,
        shell,
        runtime_dir,
        ..
    } = &mut s;
    koema_comp.run_until(shell, "a new try for the other one", |_, _| {
        let tries = std::fs::read_to_string(runtime_dir.join("polkit-helper.tries")).unwrap_or_default();
        (tries.lines().count() == 2).then_some(())
    });
    assert_eq!(s.asked(), [own.to_string(), other.to_string()]);
    let _ = reply;
}

#[test]
fn in_window_mode_the_shell_is_no_agent_and_shows_no_window() {
    let mut s = Session::start("modo-janela", "segredo", true);
    s.koema_comp.idle(&mut s.shell);
    assert_eq!(s.polkitd.attempts(), 0, "no registration with polkitd");
    assert!(!s.polkitd.registered() && !s.open());
}

/// The sentence of another request waiting is there only while one is.
#[test]
fn the_cancelled_window_says_that_another_request_waits_while_it_does() {
    let mut s = Session::start("outro-espera", "segredo", false);
    let uid = own_uid();
    let first = s.polkitd.begin("cookie-1", "Primeiro pedido", "", &[uid]);
    s.until_the_entry_has_the_keyboard();
    let _ = s.polkitd.cancel("cookie-1");
    s.answer_of("the first withdrawn", &first).unwrap_err();
    s.wait("the end said", |window, _| window.says("Foi cancelado.").then_some(()));
    assert!(!s.says(ANOTHER), "nobody waits: {}", s.window().dump());
    let second = s.polkitd.begin("cookie-2", "Segundo pedido", "", &[uid]);
    s.wait("another waits", |window, _| window.says(ANOTHER).then_some(()));
    assert!(s.says("Foi cancelado."));
    let _ = s.polkitd.cancel("cookie-2");
    s.answer_of("the second withdrawn", &second).unwrap_err();
    s.wait("nobody waits any more", |window, _| {
        (window.says("Foi cancelado.") && !window.says(ANOTHER)).then_some(())
    });
    s.koema_comp.type_key(1);
    s.wait_open("the window gone, and none for the second", false);
}

/// The entry of a cancelled window activated all the same (`emit_activate`, as no key reaches it):
/// it does not answer the request that waits.
#[test]
fn the_cancelled_entry_activated_answers_nothing() {
    let runtime_dir = runtime_dir("ativada");
    std::fs::write(runtime_dir.join("cancelled-answers"), "").unwrap();
    let mut s = Session::start_in(runtime_dir, "ativada", "segredo", false);
    let (_, second) = s.withdrawn_with_another_waiting();
    s.koema_comp.pause(&mut s.shell, 1000);
    assert_eq!(s.asked().len(), 2, "each asked once: nothing was answered to the second");
    assert_eq!(answered(&second), None);
    s.koema_comp.type_key(1);
    s.wait("the second request", |window, _| window.says("Segundo pedido").then_some(()));
    s.until_the_entry_has_the_keyboard();
    assert!(!s.says(WRONG), "{}", s.window().dump());
}

/// Pictures of the cancelled window while another request waits, in both Temas and the three
/// languages.
#[test]
#[ignore]
fn pictures_of_the_cancelled_window_with_another_waiting() {
    let Some(mut camera) = Camera::new() else { return };
    let mo = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("password-window-mo");
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/po.sh");
    assert!(std::process::Command::new(script).arg("mo").arg(&mo).status().unwrap().success());
    for (language, message) in [
        ("pt", MESSAGE),
        ("en", "Authentication is needed to run the program as the administrator"),
        ("es", "Se necesita autenticación para ejecutar el programa como administrador"),
    ] {
        let name = format!("fotos-outro-espera-{language}");
        let runtime_dir = runtime_dir(&name);
        if language != "pt" {
            std::fs::write(runtime_dir.join("language"), format!("{language}\n{}\n", mo.display())).unwrap();
        }
        let mut s = Session::start_in(runtime_dir, &name, "segredo", false);
        let config = s.runtime_dir.join("config/koema");
        for (tema, name) in [("escuro", "Koema Escuro"), ("claro", "Koema Claro")] {
            std::fs::write(config.join("shell.toml"), format!("theme = \"{name}\"\n")).unwrap();
            s.koema_comp.state.load_config(&config);
            let uid = own_uid();
            let first = s.polkitd.begin("cookie-1", message, "", &[uid]);
            s.wait_open("the window", true);
            let second = s.polkitd.begin("cookie-2", message, "", &[uid]);
            let _ = s.polkitd.cancel("cookie-1");
            s.answer_of("the first withdrawn", &first).unwrap_err();
            // its texts are not in the language of the other tests: time to draw them
            s.koema_comp.pause(&mut s.shell, 1500);
            s.shoot(&mut camera, &format!("outro-pedido-espera-{language}-{tema}"));
            s.koema_comp.type_key(1);
            s.koema_comp.pause(&mut s.shell, 1500);
            s.koema_comp.type_key(1);
            s.answer_of("the second given up", &second).unwrap_err();
            s.wait_open("the window gone", false);
        }
    }
}

/// Pictures of the window, in both Temas: one user, the failure text, two administrators.
#[test]
#[ignore]
fn pictures_of_the_password_window() {
    let Some(mut camera) = Camera::new() else { return };
    let mut s = Session::start("fotos-senha", "segredo", false);
    let config = s.runtime_dir.join("config/koema");
    let own = own_uid();
    for (tema, name) in [("escuro", "Koema Escuro"), ("claro", "Koema Claro")] {
        std::fs::write(config.join("shell.toml"), format!("theme = \"{name}\"\n")).unwrap();
        s.koema_comp.state.load_config(&config);
        s.koema_comp.idle(&mut s.shell);
        let one = s.polkitd.begin("um", MESSAGE, "", &[own]);
        s.until_the_entry_has_the_keyboard();
        s.shoot(&mut camera, &format!("senha-um-usuario-{tema}"));
        s.koema_comp.type_text("errada");
        s.koema_comp.type_key(28);
        s.wait("the failure said", |window, _| window.says(WRONG).then_some(()));
        s.until_the_entry_has_the_keyboard();
        s.shoot(&mut camera, &format!("senha-erro-{tema}"));
        s.koema_comp.type_key(1);
        s.answer_of("cancelled", &one).unwrap_err();
        s.wait_open("the window gone", false);
        let parental = s.polkitd.begin_action("com.endlessm.ParentalControls.AppFilter.ChangeAny", "tres", ENGLISH_PARENTAL, "", &[own]);
        s.until_the_entry_has_the_keyboard();
        s.shoot(&mut camera, &format!("senha-controle-parental-{tema}"));
        s.koema_comp.type_key(1);
        s.answer_of("cancelled", &parental).unwrap_err();
        s.wait_open("the window gone", false);
        let others = [own, if own == 0 { 1 } else { 0 }];
        let two = s.polkitd.begin("dois", MESSAGE, "dialog-password", &others);
        s.until_the_entry_has_the_keyboard();
        s.shoot(&mut camera, &format!("senha-dropdown-{tema}"));
        s.koema_comp.type_key(1);
        s.answer_of("cancelled", &two).unwrap_err();
        s.wait_open("the window gone", false);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("the shell said:\n{}", self.log());
        }
    }
}

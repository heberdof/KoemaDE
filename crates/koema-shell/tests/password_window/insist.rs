//! The way out of a program that asks for a password over and over: the button that stops the
//! requests for a while, what the askers hear meanwhile, and the Aviso that ends it.

use super::*;


const STOP: &str = "Parar os pedidos por 5 minutos";
const WHAT_STOPS: &str = "Nenhum programa poderá pedir uma senha nesse tempo. Os pedidos de administrador continuam.";
const AGAIN: &str = "Voltar a receber";
const KEY_SPACE: u32 = 57;
const NO: &str = "None 0 false";

impl Session {
    /// `asker`, whose turn it is, asks and is told no by Esc, `times` over; whether each window had
    /// the way out.
    fn refused(&mut self, asker: &mut Asker, times: usize) -> Vec<bool> {
        let each = |_| {
            asker.does(&["password"]);
            self.typing_in(UNLOCK, "Senha");
            let offered = self.offers_to_stop();
            self.koema_comp.type_key(1);
            assert_eq!(self.told("a no", asker), NO);
            self.wait_open("the window gone", false);
            offered
        };
        (0..times).map(each).collect()
    }

    fn offers_to_stop(&self) -> bool {
        let window = self.seen.screen().window(UNLOCK);
        let offers = window.find("button", STOP).is_some();
        assert_eq!(offers, window.says(WHAT_STOPS), "{}", window.dump());
        offers
    }

    /// `asker` asks once more and hears no by itself, with no window.
    fn has_a_no_without_a_window(&mut self, asker: &mut Asker) {
        asker.does(&["password"]);
        let Self {
            koema_comp,
            shell,
            seen,
            ..
        } = self;
        let no = koema_comp.run_until(shell, "a no with no window", |_, _| {
            assert!(!seen.screen().dump().contains(UNLOCK), "{}", seen.screen().dump());
            asker.said.try_recv().ok()
        });
        assert_eq!(no, NO);
    }

    /// The fourth window of an asker refused three times, with the keyboard on its entry.
    fn worn_out(&mut self, bus: &Bus) -> Asker {
        let mut asker = self.asker(bus);
        self.told("its turn", &asker);
        asker.does(&["cancel-label _Cancelar"]);
        assert_eq!(self.refused(&mut asker, 3), [false; 3]);
        asker.does(&["password"]);
        self.typing_in(UNLOCK, "Senha");
        assert!(self.offers_to_stop());
        asker
    }

    fn stop(&mut self) {
        let button = self.seen.screen().window(UNLOCK).find("button", STOP).cloned().unwrap();
        self.seen.click(&button);
    }

    /// The button of the Aviso, once it is there.
    fn way_back(&mut self) -> Node {
        let Self {
            koema_comp,
            shell,
            seen,
            ..
        } = self;
        koema_comp.run_until(shell, "the Aviso", |_, _| seen.screen().find("button", AGAIN).cloned())
    }
}

#[test]
fn after_three_left_without_a_password_the_window_offers_to_stop_them_and_no_typing_does() {
    let (mut s, bus) = Session::with_a_keyring("insiste-oferece");
    let (heard, stop, orca) = fake_orca(bus.address.clone());
    let probe = bus.connect();
    s.koema_comp.run_until(&mut s.shell, "Orca answering", |_, _| {
        owned(&probe, ORCA_SERVICE).then_some(())
    });
    let mut asker = s.worn_out(&bus);
    // its name first: a screen reader goes to the entry
    let way_out = format!("{STOP}. {WHAT_STOPS}");
    s.koema_comp.run_until(&mut s.shell, "the line said", |_, _| {
        (!heard.lock().unwrap().is_empty()).then_some(())
    });
    // what was being typed as it came: letters, a space, and Enter
    s.koema_comp.type_text("a");
    s.koema_comp.type_key(KEY_SPACE);
    s.koema_comp.type_key(KEY_ENTER);
    assert_eq!(s.told("the answer", &asker), "Some(\"a \") 0 false");
    // the wrong one: the same window, as it was
    asker.does(&["warning Errada", "password"]);
    s.typing_in(UNLOCK, "Senha");
    assert!(s.offers_to_stop());
    s.koema_comp.type_key(1);
    assert_eq!(s.told("a no", &asker), NO);
    s.wait_open("the window gone", false);
    assert_eq!(*heard.lock().unwrap(), [way_out.as_str(), "Errada"], "the line once");
    // one was answered: counted anew, with the no after it
    asker.does(&["warning "]);
    assert_eq!(s.refused(&mut asker, 3), [false, false, true]);
    stop.store(true, Ordering::Relaxed);
    orca.join().unwrap();
}

#[test]
fn stopped_every_asker_hears_no_and_the_administrator_still_asks_until_the_aviso_is_answered() {
    let (mut s, bus) = Session::with_a_keyring("insiste-parado");
    let mut locker = TestWindow::open(&mut s.koema_comp, &mut s.shell, "sob", "Sob a senha");
    let mut asker = s.worn_out(&bus);
    let mut waiting = s.asker(&bus);
    s.stop();
    assert_eq!(s.told("a no, as by Cancelar", &asker), NO);
    s.wait_open("the window gone", false);
    s.has_a_no_without_a_window(&mut asker);
    // the next in line has its turn, and the same no
    asker.does(&["close"]);
    assert_eq!(s.told("closed", &asker), "closed");
    assert_eq!(s.told("its turn", &waiting), "open");
    s.has_a_no_without_a_window(&mut waiting);

    let way_back = s.way_back();
    let screen = s.seen.screen();
    let said = screen.nodes().iter().find(|node| node.name.starts_with("Pedidos de senha parados até as "));
    let time = said.expect("the Aviso says until when").name.rsplit(' ').next().unwrap().to_owned();
    let now = glib::DateTime::now_local().unwrap();
    let times = [4, 5].map(|minutes| now.add_minutes(minutes).unwrap().format("%H:%M").unwrap());
    assert!(times.iter().any(|at| *at == time), "{time}, {times:?}");

    let admin = s.polkitd.begin("cookie-1", MESSAGE, "", &[own_uid()]);
    s.until_the_entry_has_the_keyboard();
    assert!(s.says(MESSAGE));
    s.koema_comp.type_text("segredo");
    s.koema_comp.type_key(KEY_ENTER);
    assert_eq!(s.answer_of("polkitd's answer", &admin), Ok(()));
    s.wait_open("the window gone", false);
    // locking changes nothing
    let lock = s.lock(&mut locker);
    s.has_a_no_without_a_window(&mut waiting);
    locker.unlock_session(lock, &mut s.koema_comp, &mut s.shell);
    s.has_a_no_without_a_window(&mut waiting);
    // nor does a program that says the button was pressed
    let liar = bus.connect();
    for id in 1..20u32 {
        let args = (id, "voltar").to_variant();
        let path = "/org/freedesktop/Notifications";
        (liar.emit_signal(None, path, "org.freedesktop.Notifications", "ActionInvoked", Some(&args))).unwrap();
    }
    liar.flush_sync(gio::Cancellable::NONE).unwrap();
    s.koema_comp.pause(&mut s.shell, 300);
    s.has_a_no_without_a_window(&mut waiting);

    s.seen.click(&way_back);
    s.koema_comp.run_until(&mut s.shell, "the Aviso answered", {
        let seen = &s.seen;
        move |_, _| seen.screen().find("button", AGAIN).is_none().then_some(())
    });
    waiting.does(&["password"]);
    s.typing_in(UNLOCK, "Senha");
    assert!(!s.offers_to_stop(), "counted anew");
}

#[test]
fn the_button_works_by_the_keyboard_in_a_window_whose_request_was_withdrawn() {
    let (mut s, bus) = Session::with_a_keyring("insiste-retira");
    let mut asker = s.worn_out(&bus);
    let mut waiting = s.asker(&bus);
    asker.kill();
    s.wait_in(UNLOCK, "over", |window, _| window.says("Foi cancelado.").then_some(()));
    // the rest of a password presses nothing
    s.koema_comp.type_text("a");
    s.koema_comp.type_key(KEY_SPACE);
    s.koema_comp.type_key(KEY_ENTER);
    s.koema_comp.idle(&mut s.shell);
    assert!(s.offers_to_stop());
    for name in ["Cancelar", STOP] {
        s.koema_comp.type_key(15);
        s.wait_in(UNLOCK, name, |window, _| {
            window.find("button", name).filter(|button| button.focused).map(|_| ())
        });
    }
    s.koema_comp.type_key(KEY_ENTER);
    s.wait_open("the window gone", false);
    assert_eq!(s.told("its turn", &waiting), "open");
    s.has_a_no_without_a_window(&mut waiting);
}

#[test]
fn the_shell_started_again_shows_the_requests() {
    let (mut s, bus) = Session::with_a_keyring("insiste-recomeca");
    let mut asker = s.worn_out(&bus);
    s.stop();
    assert_eq!(s.told("a no", &asker), NO);
    s.has_a_no_without_a_window(&mut asker);
    asker.does(&["close"]);
    assert_eq!(s.told("closed", &asker), "closed");
    let first = s.shell.pid().unwrap();
    rustix::process::kill_process(
        rustix::process::Pid::from_raw(first as i32).unwrap(),
        rustix::process::Signal::KILL,
    )
    .unwrap();
    let probe = bus.connect();
    s.koema_comp.run_until(&mut s.shell, "another Shell, with the name", |_, shell| {
        (shell.pid().is_some_and(|pid| pid != first) && owned(&probe, PROMPTER)).then_some(())
    });
    let mut asker = s.asker(&bus);
    assert_eq!(s.told("its turn", &asker), "open");
    asker.does(&["password"]);
    s.typing_in(UNLOCK, "Senha");
}

/// With the way out under the buttons, the longest texts still leave it, the entry and the rest on
/// a small screen.
#[test]
fn the_way_out_stays_on_a_small_screen() {
    for scale in ["1", "1.5"] {
        let (mut s, bus) = Session::with_a_keyring(&format!("insiste-largo-{scale}"));
        s.configure("Koema Escuro", scale);
        let output = s.koema_comp.outputs[0].clone();
        s.koema_comp.state.set_output_scale(&output, 1.25);
        let mut asker = s.worn_out(&bus);
        s.koema_comp.type_key(1);
        s.told("a no", &asker);
        s.wait_open("the window gone", false);
        let long = "Administrador ".repeat(400);
        asker.does(&[
            &format!("message {long}"),
            &format!("description {long}"),
            &format!("warning {long}"),
            &format!("choice-label {long}"),
            &format!("continue-label {long}"),
            &format!("cancel-label {long}"),
            "password-new true",
            "password",
        ]);
        let entry = s.typing_in(UNLOCK, "Senha");
        s.koema_comp.pause(&mut s.shell, 500);
        assert!(s.offers_to_stop());
        let screen = s.seen.screen();
        let window = screen.window(UNLOCK);
        let mut below = 0;
        let texts = [NOT_ADMIN, WHAT_STOPS].map(|text| window.find("label", text).unwrap());
        for node in [&entry, texts[0], window.find("button", STOP).unwrap(), texts[1]] {
            let (x, y, w, h) = s.on_the_monitor(node);
            let inside = x >= 0 && y >= below && x + w <= 1024 && y + h <= 576 && h > 0;
            assert!(inside, "text at {scale}: {:?} at {:?}, below {below}", node.name, (x, y, w, h));
            below = y + h;
        }
    }
}

impl Session {
    fn configure(&mut self, tema: &str, text_scale: &str) {
        let config = self.runtime_dir.join("config/koema");
        std::fs::write(config.join("shell.toml"), format!("theme = \"{tema}\"\n")).unwrap();
        let text = format!("[accessibility]\ntext_scale = {text_scale}\n");
        std::fs::write(config.join("appearance.toml"), text).unwrap();
        self.koema_comp.state.load_config(&config);
        self.koema_comp.pause(&mut self.shell, 1000);
    }
}

/// Each with what the keyring sends in it: the language, the title, the message, the two buttons, the
/// name of the entry and the new button.
type Words = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);
const LANGUAGES: [Words; 3] = [
    ("pt", UNLOCK, WHY, "_Desbloquear", "_Cancelar", "Senha", STOP),
    (
        "en",
        "Unlock Keyring",
        "An application wants access to the keyring “Login”, but it is locked",
        "_Unlock",
        "_Cancel",
        "Password",
        "Stop requests for 5 minutes",
    ),
    (
        "es",
        "Desbloquear depósito de claves",
        "Una aplicación quiere acceder al depósito de claves «Inicio de sesión», pero está bloqueado",
        "_Desbloquear",
        "_Cancelar",
        "Contraseña",
        "Detener las solicitudes durante 5 minutos",
    ),
];

fn translations() -> std::path::PathBuf {
    let mo = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("password-window-mo");
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/po.sh");
    let made = std::process::Command::new(script).arg("mo").arg(&mo).status();
    assert!(made.unwrap().success());
    mo
}

/// Pictures of the four windows of an asker that insists, and of the Aviso, in the three languages,
/// both Temas and two sizes of the text.
#[test]
#[ignore]
fn pictures_of_the_way_out() {
    let Some(mut camera) = Camera::new() else { return };
    let mo = translations();
    for (language, title, message, yes, no, entry, stop) in LANGUAGES {
        for (tema, name) in [("escuro", "Koema Escuro"), ("claro", "Koema Claro")] {
            for scale in ["1", "1.5"] {
                let scene = format!("insiste-{language}-{tema}-{scale}");
                let dir = runtime_dir(&scene);
                if language != "pt" {
                    std::fs::write(dir.join("language"), format!("{language}\n{}\n", mo.display())).unwrap();
                }
                let (mut s, bus) = Session::with_a_keyring_in(dir, &scene, "segredo");
                s.configure(name, scale);
                let mut asker = Asker::new(&bus);
                asker.does(&[
                    &format!("title {title}"),
                    &format!("message {message}"),
                    &format!("continue-label {yes}"),
                    &format!("cancel-label {no}"),
                ]);
                for n in 1..=4 {
                    asker.does(&["password"]);
                    s.typing_in(title, entry);
                    s.shoot(&mut camera, &format!("{scene}-{n}"));
                    if n < 4 {
                        s.koema_comp.type_key(1);
                        s.wait_open("the window gone", false);
                    }
                }
                let button = s.seen.screen().window(title).find("button", stop).cloned().unwrap();
                s.seen.click(&button);
                s.wait_open("the window gone", false);
                s.koema_comp.pause(&mut s.shell, 1000);
                s.shoot(&mut camera, &format!("{scene}-aviso"));
            }
        }
    }
}

/// Whoever presses Cancelar over and over without looking must not press the new button, which would
/// come under the pointer if the taller card were centred like the others.
#[test]
fn cancelar_is_where_it_was_when_the_way_out_comes() {
    let mo = translations();
    for (language, title, message, yes, no, entry, stop) in LANGUAGES {
        for scale in ["1", "1.5"] {
            let name = format!("insiste-no-lugar-{language}-{scale}");
            let dir = runtime_dir(&name);
            if language != "pt" {
                std::fs::write(dir.join("language"), format!("{language}\n{}\n", mo.display())).unwrap();
            }
            let (mut s, bus) = Session::with_a_keyring_in(dir, &name, "segredo");
            s.configure("Koema Escuro", scale);
            // room for it at the larger text too
            let output = s.koema_comp.outputs[0].clone();
            s.koema_comp.state.set_output_scale(&output, 0.75);
            let mut asker = Asker::new(&bus);
            asker.does(&[
                &format!("title {title}"),
                &format!("message {message}"),
                &format!("continue-label {yes}"),
                &format!("cancel-label {no}"),
            ]);
            let at = [false, false, false, true].map(|offered| {
                asker.does(&["password"]);
                s.typing_in(title, entry);
                s.koema_comp.pause(&mut s.shell, 300);
                let window = s.seen.screen().window(title);
                assert_eq!(window.find("button", stop).is_some(), offered, "{name}");
                let cancel = window.find("button", &no[1..]).cloned().unwrap();
                let (_, y, _, height) = s.on_the_monitor(&cancel);
                s.koema_comp.type_key(1);
                s.wait_open("the window gone", false);
                (y, height)
            });
            assert!(at.iter().all(|one| *one == at[0]), "{name}: {at:?}");
        }
    }
}

/// A press as the fourth window comes stops nothing, on the new button itself or where Cancelar was.
#[test]
fn a_blind_press_as_the_window_comes_does_not_stop_the_requests() {
    let (mut s, bus) = Session::with_a_keyring("insiste-as-cegas");
    s.configure("Koema Escuro", "1");
    let mut asker = s.asker(&bus);
    s.told("its turn", &asker);
    asker.does(&["cancel-label _Cancelar"]);
    assert_eq!(s.refused(&mut asker, 2), [false; 2]);
    let middle = |s: &Session, name: &str| {
        let button = s.seen.screen().window(UNLOCK).find("button", name).cloned().unwrap();
        let (x, y, width, height) = s.on_the_monitor(&button);
        (f64::from(x + width / 2), f64::from(y + height / 2))
    };
    asker.does(&["password"]);
    s.typing_in(UNLOCK, "Senha");
    let (x, y) = middle(&s, "Cancelar");
    s.koema_comp.click(&mut s.shell, (x, y));
    s.told("a no", &asker);
    s.wait_open("the window gone", false);
    asker.does(&["password"]);
    s.typing_in(UNLOCK, "Senha");
    assert!(s.offers_to_stop());
    s.koema_comp.click(&mut s.shell, (x, y));
    assert_eq!(s.told("a no", &asker), NO);
    s.wait_open("the window gone", false);
    // the button itself, as fast as this machine sees the window
    let on_it = (0..10).any(|_| {
        let asked = std::time::Instant::now();
        asker.does(&["password"]);
        s.typing_in(UNLOCK, "Senha");
        assert!(s.offers_to_stop(), "a press before stopped the requests");
        let (x, y) = middle(&s, STOP);
        s.koema_comp.press_and_release((x, y));
        s.koema_comp.pause(&mut s.shell, 100);
        let in_time = asked.elapsed().as_millis() < 900;
        if in_time {
            assert!(s.offers_to_stop(), "pressed as it came");
            s.koema_comp.pause(&mut s.shell, 1200);
            s.koema_comp.click(&mut s.shell, (x, y));
        } else {
            s.koema_comp.type_key(1);
        }
        s.told("a no", &asker);
        s.wait_open("the window gone", false);
        in_time
    });
    assert!(on_it, "never in time");
    // looked at, it is pressed
    s.has_a_no_without_a_window(&mut asker);
}

/// Where the taller card does not fit below, Cancelar goes up and the new button may come under the
/// pointer: only the second in which it takes no press is there then.
#[test]
fn a_blind_press_where_the_card_does_not_fit_does_not_stop_the_requests() {
    let mo = translations();
    let (_, title, message, yes, no, entry, stop) = LANGUAGES[2];
    let dir = runtime_dir("insiste-sem-lugar");
    std::fs::write(dir.join("language"), format!("es\n{}\n", mo.display())).unwrap();
    let (mut s, bus) = Session::with_a_keyring_in(dir, "insiste-sem-lugar", "segredo");
    s.configure("Koema Escuro", "1.5");
    let mut asker = Asker::new(&bus);
    s.told("its turn", &asker);
    asker.does(&[
        &format!("title {title}"),
        "message Autenticación necesaria",
        &format!("description {message}. {message}. {message}"),
        &format!("continue-label {yes}"),
        &format!("cancel-label {no}"),
    ]);
    let place = |s: &Session, name: &str| {
        let button = s.seen.screen().window(title).find("button", name).cloned().unwrap();
        s.on_the_monitor(&button)
    };
    let mut cancel = Default::default();
    for _ in 0..3 {
        asker.does(&["password"]);
        s.typing_in(title, entry);
        s.koema_comp.pause(&mut s.shell, 300);
        cancel = place(&s, &no[1..]);
        s.koema_comp.type_key(1);
        s.told("a no", &asker);
        s.wait_open("the window gone", false);
    }
    let (x, y, width, height) = cancel;
    let old = (f64::from(x + width / 2), f64::from(y + height / 2));
    let in_time = (0..10).any(|_| {
        let asked = std::time::Instant::now();
        asker.does(&["password"]);
        s.typing_in(title, entry);
        let (x, y, width, height) = place(&s, stop);
        let (left, top) = (f64::from(x), f64::from(y));
        let under = old.0 > left && old.0 < left + f64::from(width) && old.1 > top && old.1 < top + f64::from(height);
        assert!(under, "the case this is about: {old:?}, {:?}", (x, y, width, height));
        s.koema_comp.press_and_release(old);
        s.koema_comp.pause(&mut s.shell, 100);
        let in_time = asked.elapsed().as_millis() < 900;
        if in_time {
            let window = s.seen.screen().window(title);
            assert!(window.find("button", stop).is_some(), "stopped by a blind press");
        }
        s.koema_comp.type_key(1);
        s.told("a no", &asker);
        s.wait_open("the window gone", false);
        in_time
    });
    assert!(in_time, "never in time");
    asker.does(&["password"]);
    s.typing_in(title, entry);
}

/// The second in which the button takes no press is of a window that is seen.
#[test]
fn a_blind_press_at_the_unlock_does_not_stop_the_requests() {
    let (mut s, bus) = Session::with_a_keyring("insiste-trancado");
    s.configure("Koema Escuro", "1");
    let mut locker = TestWindow::open(&mut s.koema_comp, &mut s.shell, "sob", "Sob a senha");
    let mut asker = s.worn_out(&bus);
    let button = s.seen.screen().window(UNLOCK).find("button", STOP).cloned().unwrap();
    let (x, y, width, height) = s.on_the_monitor(&button);
    s.koema_comp.type_key(1);
    s.told("a no", &asker);
    s.wait_open("the window gone", false);
    let in_time = (0..10).any(|_| {
        let lock = s.lock(&mut locker);
        asker.does(&["password"]);
        s.koema_comp.pause(&mut s.shell, 2000);
        assert!(s.offers_to_stop(), "behind the lock screen");
        let unlocked = std::time::Instant::now();
        locker.unlock_session(lock, &mut s.koema_comp, &mut s.shell);
        s.koema_comp.pause(&mut s.shell, 50);
        s.koema_comp.press_and_release((f64::from(x + width / 2), f64::from(y + height / 2)));
        s.koema_comp.pause(&mut s.shell, 100);
        let in_time = unlocked.elapsed().as_millis() < 900;
        if in_time {
            assert!(s.offers_to_stop(), "pressed as it was seen");
            s.koema_comp.pause(&mut s.shell, 1200);
            s.stop();
        } else {
            s.koema_comp.type_key(1);
        }
        s.told("a no", &asker);
        s.wait_open("the window gone", false);
        in_time
    });
    assert!(in_time, "never in time");
}

/// Stopped, a program that asks in a loop is answered a few times a second, and nobody waits for it.
#[test]
fn stopped_a_program_that_asks_in_a_loop_is_not_answered_at_once_and_holds_nobody() {
    let (mut s, bus) = Session::with_a_keyring("insiste-em-laco");
    let mut asker = s.worn_out(&bus);
    s.stop();
    s.told("a no", &asker);
    s.wait_open("the window gone", false);
    let again = |s: &mut Session, asker: &mut Asker| {
        asker.does(&["close", "open", "password"]);
        assert_eq!(s.told("closed", asker), "closed");
        assert_eq!(s.told("its turn", asker), "open");
        assert_eq!(s.told("a no", asker), NO);
    };
    let started = std::time::Instant::now();
    for _ in 0..5 {
        again(&mut s, &mut asker);
    }
    // the first of these is at once
    assert!(started.elapsed().as_millis() >= 4 * 250, "{:?}", started.elapsed());
    // while it waits for its next no, the first one of another comes at once
    let quick = (0..10).any(|_| {
        asker.does(&["close"]);
        s.told("closed", &asker);
        let mut other = Asker::new(&bus);
        assert_eq!(s.told("its turn", &other), "open");
        other.does(&["close"]);
        s.told("closed", &other);
        asker.does(&["open"]);
        s.told("its turn", &asker);
        again(&mut s, &mut asker);
        asker.does(&["close", "open", "password"]);
        assert_eq!(s.told("closed", &asker), "closed");
        let started = std::time::Instant::now();
        other.does(&["open", "password"]);
        assert_eq!(s.told("its turn", &other), "open");
        assert_eq!(s.told("a no", &other), NO);
        let took = started.elapsed();
        other.does(&["close"]);
        s.told("its turn", &asker);
        s.told("a no", &asker);
        took.as_millis() < 150
    });
    assert!(quick);
}

//! A question that comes by itself, under a hand that hits Enter twice: the second Enter is no answer to
//! it, since nobody has read it yet.

use super::*;

const ASKED: &str = "Confirme que o código 123456 aparece em Celular";

/// Long enough for the question to hear Enter: it is deaf to it for the first 0.7 s.
pub(super) const READ: Duration = Duration::from_millis(900);

/// The Bluetooth page with a phone found, whose pairing asks to compare a code, and the keyboard on its
/// Parear.
fn on_parear(name: &str) -> (KoemaComp, Painel, PathBuf, Seen, FakeBluetooth) {
    let found = vec![(4, private_bluez::device("Celular", "phone", false, false))];
    let (mut koema_comp, mut painel, config, seen, fake) = open_pairing(name, found);
    (fake.bluez).pairing(4, private_bluez::Pairing::Confirm(123_456));
    koema_comp.bluetooth(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "found", |page| {
        page.find("button", "Parear Celular").is_some()
    });
    koema_comp.tab_until(&mut painel, &seen, &[TAB], "button", "Parear Celular");
    (koema_comp, painel, config, seen, fake)
}

/// The question, with the keyboard on Cancelar, which says to a screen reader what is asked.
fn asked(koema_comp: &mut KoemaComp, painel: &mut Painel, seen: &Seen) {
    let page = koema_comp.until(painel, seen, "the question, on Cancelar", |page| {
        page.says(ASKED) && page.find("button", "Cancelar").is_some_and(|b| b.focused)
    });
    let cancel = page.find("button", "Cancelar").unwrap();
    assert_eq!(seen.description(cancel), ASKED);
}

fn trusted(fake: &FakeBluetooth) -> bool {
    (fake.bluez.events().iter()).any(|event| event.starts_with("Trusted"))
}

/// BlueZ asks whether the code is the same on both sides a moment after Parear: the second Enter, or a
/// Space, does not say yes to a code nobody compared.
#[test]
fn a_second_enter_on_parear_does_not_confirm_a_code_nobody_read() {
    for (key, name) in [(ENTER, "enter"), (SPACE, "espaco")] {
        let (mut koema_comp, mut painel, _, seen, fake) = on_parear(&format!("bluetooth-dois-{name}"));
        koema_comp.type_key(&mut painel, ENTER);
        koema_comp.until(&mut painel, &seen, "the question", |page| page.says(ASKED));
        koema_comp.type_key(&mut painel, key);
        koema_comp.wait(&mut painel, Duration::from_millis(1500));
        let answers = fake.bluez.answers();
        assert!(
            !answers.contains(&"RequestConfirmation ok".to_owned()),
            "the second key, {name}, said yes: {answers:?}"
        );
    }
}

/// One press on Parear, held on into the question and past the time it takes to be read: no answer.
#[test]
fn an_enter_held_from_parear_into_the_question_says_nothing() {
    let (mut koema_comp, mut painel, _, seen, fake) = on_parear("bluetooth-enter-segurado");
    for (state, then) in [(KeyState::Pressed, 3000), (KeyState::Released, 500)] {
        let time = koema_comp.time();
        (koema_comp.state).key(Keycode::new(ENTER + 8), state, time);
        koema_comp.wait(&mut painel, Duration::from_millis(then));
        let answers = fake.bluez.answers();
        assert!(answers.is_empty(), "{state:?}, it answered: {answers:?}");
    }
    asked(&mut koema_comp, &mut painel, &seen);
}

/// Once there was time to read it, an Enter where the keyboard is refuses.
#[test]
fn an_enter_once_the_question_was_there_to_read_refuses_the_pairing() {
    let (mut koema_comp, mut painel, _, seen, fake) = on_parear("bluetooth-enter-recusa");
    koema_comp.type_key(&mut painel, ENTER);
    asked(&mut koema_comp, &mut painel, &seen);
    koema_comp.wait(&mut painel, READ);
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "refused", |page| {
        page.says("O pareamento foi cancelado.") && page.find("button", "Cancelar").is_none()
    });
    assert_eq!(
        fake.bluez.answers(),
        ["RequestConfirmation org.bluez.Error.Rejected"]
    );
    assert!(!trusted(&fake) && !fake.bluez.connected(4));
}

/// Whoever compared the code says so with Tab and Enter.
#[test]
fn tab_to_parear_and_enter_pair_once_the_code_was_read() {
    let (mut koema_comp, mut painel, _, seen, fake) = on_parear("bluetooth-tab-parear");
    koema_comp.type_key(&mut painel, ENTER);
    asked(&mut koema_comp, &mut painel, &seen);
    koema_comp.tab_until(&mut painel, &seen, &[TAB], "button", "Parear");
    koema_comp.wait(&mut painel, READ);
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "paired", |page| {
        page.find("button", "Desconectar Celular").is_some()
    });
    assert_eq!(fake.bluez.answers(), ["RequestConfirmation ok"]);
    assert!(trusted(&fake) && fake.bluez.connected(4));
}

/// The Bluetooth page with a mouse found, which asks to pair by itself; the question there to read.
fn a_device_asks(name: &str) -> (KoemaComp, Painel, PathBuf, Seen, FakeBluetooth) {
    let found = vec![(5, private_bluez::device("Mouse", "input-mouse", false, false))];
    let (mut koema_comp, mut painel, config, seen, fake) = open_pairing(name, found);
    koema_comp.bluetooth(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "found", |page| {
        page.find("button", "Parear Mouse").is_some()
    });
    fake.bluez.incoming_authorization(5);
    koema_comp.until(&mut painel, &seen, "asked, on Cancelar", |page| {
        page.says("Mouse quer parear com este computador")
            && page.find("button", "Cancelar").is_some_and(|b| b.focused)
    });
    koema_comp.wait(&mut painel, READ);
    (koema_comp, painel, config, seen, fake)
}

/// The question went and nobody asked to pair, whatever was pressed: the keyboard is on the line whose
/// name starts with `line`, and Bluetooth is on.
fn nothing_asked(koema_comp: &mut KoemaComp, painel: &mut Painel, seen: &Seen, fake: &FakeBluetooth, line: &str) {
    koema_comp.wait(painel, Duration::from_millis(1500));
    let events = fake.bluez.events();
    assert!(!events.iter().any(|event| event.starts_with("Pair ")), "{events:?}");
    assert!(fake.bluez.powered(), "Bluetooth went off");
    let page = koema_comp.read(painel, seen);
    assert!(page.find("button", "Cancelar").is_none(), "{}", page.dump());
    let on: Vec<_> = page.nodes().iter().filter(|node| node.focused).collect();
    assert!(
        matches!(on[..], [node] if node.role == "group" && node.name.starts_with(line)),
        "{}",
        page.dump()
    );
}

/// The Enter that refuses a device, hit twice: the second asks nothing of the device just refused.
#[test]
fn a_second_enter_after_refusing_a_device_does_not_ask_to_pair_with_it() {
    let (mut koema_comp, mut painel, _, seen, fake) = a_device_asks("bluetooth-recusa-dois");
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "refused", |page| {
        page.find("button", "Cancelar").is_none()
    });
    koema_comp.type_key(&mut painel, ENTER);
    nothing_asked(&mut koema_comp, &mut painel, &seen, &fake, "Mouse");
}

/// The Enter that refuses a device, held on.
#[test]
fn an_enter_held_on_a_refusal_does_not_ask_to_pair() {
    let (mut koema_comp, mut painel, _, seen, fake) = a_device_asks("bluetooth-recusa-presa");
    for (state, then) in [(KeyState::Pressed, 2000), (KeyState::Released, 300)] {
        let time = koema_comp.time();
        (koema_comp.state).key(Keycode::new(ENTER + 8), state, time);
        koema_comp.wait(&mut painel, Duration::from_millis(then));
    }
    assert_eq!(
        fake.bluez.answers(),
        ["RequestAuthorization org.bluez.Error.Rejected"]
    );
    nothing_asked(&mut koema_comp, &mut painel, &seen, &fake, "Mouse");
}

/// The device takes its question back under the hand that was refusing it.
#[test]
fn an_enter_after_a_question_is_taken_back_does_not_ask_to_pair() {
    let (mut koema_comp, mut painel, _, seen, fake) = a_device_asks("bluetooth-desistiu");
    fake.bluez.tell_agent("Cancel");
    koema_comp.until(&mut painel, &seen, "taken back", |page| {
        page.find("button", "Cancelar").is_none()
    });
    koema_comp.type_key(&mut painel, ENTER);
    nothing_asked(&mut koema_comp, &mut painel, &seen, &fake, "Mouse");
}

/// The device goes out of range, before the refusal or after it: Enter does not turn Bluetooth off.
#[test]
fn an_enter_after_the_refused_device_went_leaves_bluetooth_on() {
    for gone_first in [true, false] {
        let name = format!("bluetooth-recusa-sumiu-{gone_first}");
        let (mut koema_comp, mut painel, _, seen, fake) = a_device_asks(&name);
        let gone = |koema_comp: &mut KoemaComp, painel: &mut Painel| {
            fake.bluez.gone(5);
            koema_comp.until(painel, &seen, "the device gone", |page| {
                page.find("button", "Parear Mouse").is_none()
            });
        };
        if gone_first {
            gone(&mut koema_comp, &mut painel);
        }
        koema_comp.type_key(&mut painel, ENTER);
        koema_comp.until(&mut painel, &seen, "refused", |page| {
            page.find("button", "Cancelar").is_none()
        });
        if !gone_first {
            gone(&mut koema_comp, &mut painel);
        }
        koema_comp.type_key(&mut painel, ENTER);
        nothing_asked(&mut koema_comp, &mut painel, &seen, &fake, "Bluetooth");
    }
}

/// The window comes up under the hands of someone who is writing: the Enter that ends what they write, and
/// the spaces in it, share nothing, however long the window has been there.
#[test]
fn the_enter_of_someone_writing_shares_nothing() {
    let (mut koema_comp, mut painel, runtime_dir, _seen) = chooser("escolher-tela-escrevendo", TWO_MONITORS);
    koema_comp.wait(&mut painel, READ);
    for key in [T, SPACE, A, ENTER] {
        koema_comp.type_key(&mut painel, key);
    }
    koema_comp.wait(&mut painel, Duration::from_millis(1500));
    let printed = std::fs::read_to_string(runtime_dir.join("escolha")).unwrap();
    assert_eq!(printed, "", "the Enter shared a monitor");
    assert_eq!(painel.ended, None, "it still asks");

    // who stopped writing is heard, and an arrow is not writing: Enter right after it
    koema_comp.type_key(&mut painel, DOWN);
    koema_comp.type_key(&mut painel, ENTER);
    let (status, printed) = chooser_ended(&mut koema_comp, &mut painel, &runtime_dir);
    assert!(status.success(), "{status:?}");
    assert!(printed.starts_with("Monitor: HDMI-A-1"), "{printed}");
}

/// The chooser there to read, then each of `keys` and a wait of so many ms after it: what was shared.
fn shared_after(name: &str, keys: &[(u32, u64)]) -> String {
    let (mut koema_comp, mut painel, runtime_dir, _seen) = chooser(name, TWO_MONITORS);
    koema_comp.wait(&mut painel, READ);
    for (key, then) in keys {
        koema_comp.type_key(&mut painel, *key);
        koema_comp.wait(&mut painel, Duration::from_millis(*then));
    }
    std::fs::read_to_string(runtime_dir.join("escolha")).unwrap()
}

/// A Space of someone writing, not heard, is writing too: the Enter 0.4 s after it shares nothing, though
/// the last letter was 0.85 s before.
#[test]
fn a_space_not_heard_keeps_the_screen_chooser_deaf() {
    let printed = shared_after("escolher-tela-espaco", &[(T, 450), (SPACE, 400), (ENTER, 1500)]);
    assert_eq!(printed, "", "the Enter shared a monitor");
}

/// The same with an Enter not heard, and a Space after it.
#[test]
fn an_enter_not_heard_keeps_the_screen_chooser_deaf() {
    let printed = shared_after("escolher-tela-paragrafo", &[(T, 450), (ENTER, 400), (SPACE, 1500)]);
    assert_eq!(printed, "", "the Space shared a monitor");
}

/// Whoever hits Enter again and again is answered at the first one 0.7 s after the key before it.
#[test]
fn the_screen_chooser_answers_the_first_key_after_a_pause() {
    let hammered = [vec![(T, 300)], vec![(ENTER, 300); 8]].concat();
    assert_eq!(shared_after("escolher-tela-martelo", &hammered), "");
    let paused = [hammered, vec![(DOWN, 900), (ENTER, 1500)]].concat();
    let printed = shared_after("escolher-tela-pausa", &paused);
    assert!(printed.starts_with("Monitor: HDMI-A-1"), "{printed:?}");
}

/// Whoever wrote nothing is answered at their first Enter or Space.
#[test]
fn a_lone_enter_or_space_shares_the_chosen_monitor() {
    for (key, name) in [(ENTER, "enter"), (SPACE, "espaco")] {
        let printed = shared_after(&format!("escolher-tela-so-{name}"), &[(key, 1500)]);
        assert!(printed.starts_with("Monitor: DP-1"), "{name}: {printed:?}");
    }
}

/// The device on whose Parear the keyboard was goes from the list: the Enter on its way asks nothing of
/// the one next to it, after or before, which nobody chose.
#[test]
fn an_enter_as_the_chosen_device_goes_does_not_ask_to_pair_with_the_next() {
    for (goes, chosen, next) in [(5, "Mouse", "Teclado"), (6, "Teclado", "Mouse")] {
        let found = vec![
            (5, private_bluez::device("Mouse", "input-mouse", false, false)),
            (6, private_bluez::device("Teclado", "input-keyboard", false, false)),
        ];
        let name = format!("bluetooth-vizinho-{goes}");
        let (mut koema_comp, mut painel, _, seen, fake) = open_pairing(&name, found);
        koema_comp.bluetooth(&mut painel, &seen);
        koema_comp.until(&mut painel, &seen, "found", |page| {
            page.find("button", "Parear Mouse").is_some() && page.find("button", "Parear Teclado").is_some()
        });
        let button = format!("Parear {chosen}");
        koema_comp.tab_until(&mut painel, &seen, &[TAB], "button", &button);
        fake.bluez.gone(goes);
        koema_comp.until(&mut painel, &seen, "the chosen one gone", |page| {
            page.find("button", &button).is_none()
        });
        koema_comp.type_key(&mut painel, ENTER);
        nothing_asked(&mut koema_comp, &mut painel, &seen, &fake, next);
    }
}

/// Not compared: the line of a device just refused, in the four looks. Run with the folder for the PNGs
/// in `KOEMA_PICTURES`.
#[test]
#[ignore = "takes pictures"]
fn pictures_of_the_line_of_a_refused_device() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koema_comp, mut painel, config, seen, _fake) = a_device_asks("fotos-recusado");
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "refused", |page| {
        page.find("button", "Cancelar").is_none()
    });
    for look in LOOKS {
        polish_pictures::put_on(&mut koema_comp, &mut painel, &config, look, "");
        shoot(
            &mut koema_comp,
            &mut painel,
            &mut camera,
            &format!("recusado-{}", look.0),
        );
    }
}

/// The window that asks what to share comes up over the application that asked, with the keyboard: the
/// second Enter of whoever pressed the application's own button shares no monitor, nor does a Space.
#[test]
fn an_enter_as_the_screen_chooser_comes_up_shares_nothing() {
    let (mut koema_comp, mut painel, runtime_dir, _seen) = chooser("escolher-tela-dois-enter", TWO_MONITORS);
    for key in [ENTER, SPACE] {
        koema_comp.type_key(&mut painel, key);
    }
    koema_comp.wait(&mut painel, Duration::from_millis(1500));
    let printed = std::fs::read_to_string(runtime_dir.join("escolha")).unwrap();
    assert_eq!(printed, "", "the Enter shared a monitor");
    assert_eq!(painel.ended, None, "it still asks");
}

/// Once there was time to read it, Enter alone shares the first monitor, where the keyboard starts.
#[test]
fn an_enter_once_the_screen_chooser_was_there_to_read_shares_the_first_monitor() {
    let (mut koema_comp, mut painel, runtime_dir, _seen) = chooser("escolher-tela-lida", TWO_MONITORS);
    koema_comp.wait(&mut painel, READ);
    koema_comp.type_key(&mut painel, ENTER);
    let (status, printed) = chooser_ended(&mut koema_comp, &mut painel, &runtime_dir);
    assert!(status.success(), "{status:?}");
    assert_eq!(printed, "Monitor: DP-1 Dell Inc. U2720Q (DP-1)\n");
}

/// Not compared: the question with the keyboard on Cancelar, in the four looks. Run with the folder for
/// the PNGs in `KOEMA_PICTURES`; where the question is in each is printed.
#[test]
#[ignore = "takes pictures"]
fn pictures_of_the_code_to_compare() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koema_comp, mut painel, config, seen, _fake) = on_parear("fotos-parear-cancelar");
    koema_comp.type_key(&mut painel, ENTER);
    for look in LOOKS {
        polish_pictures::put_on(&mut koema_comp, &mut painel, &config, look, "");
        asked(&mut koema_comp, &mut painel, &seen);
        shoot(
            &mut koema_comp,
            &mut painel,
            &mut camera,
            &format!("parear-{}", look.0),
        );
        let page = koema_comp.read(&mut painel, &seen);
        let cancel = seen.extents(page.find("button", "Cancelar").unwrap());
        let at = koema_comp.on_screen((cancel.0, cancel.1));
        println!("AT parear-{} {} {} {} {}", look.0, at.0, at.1, cancel.2, cancel.3);
    }
}

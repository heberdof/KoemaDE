//! A GTK 4 field keeps the keyboard in a widget inside it: the pages that ask whether the person
//! is in a field ask about what is inside too.

use super::*;

#[test]
fn a_name_being_typed_survives_the_account_changing_elsewhere() {
    let (mut koema_comp, mut painel, _, seen, fake) = open_accounts("usuarios-digitando", true);
    let accounts = fake.accounts.as_ref().unwrap();
    koema_comp.usuarios(&mut painel, &seen);
    let name_is = |page: &seen::Screen, wanted: &str| {
        text_box(page, "Nome").is_some_and(|name| seen_text(&seen, &name) == wanted)
    };
    koema_comp.until(&mut painel, &seen, "the account", |page| {
        name_is(page, "Maria Souza")
    });
    koema_comp.tab_to(&mut painel, &seen, "text box", "Nome");
    koema_comp.chord(&mut painel, &[CTRL, A]);
    koema_comp.type_text(&mut painel, "ana lima");
    koema_comp.until(&mut painel, &seen, "typed", |page| name_is(page, "ana lima"));

    accounts.rename_elsewhere("Maria Silva");
    accounts.promote_elsewhere(true);
    koema_comp.until(&mut painel, &seen, "the change read", |page| {
        page.says("Administrador")
    });
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let page = koema_comp.read(&mut painel, &seen);
    assert!(name_is(&page, "ana lima"), "{}", page.dump());
    assert_eq!(accounts.real_name(), "Maria Silva", "nothing sent");

    // sent and refused, it is no longer being typed: the service's name is back
    accounts.script.lock().unwrap().refused = Some("org.freedesktop.DBus.Error.AccessDenied");
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "the name the service has", |page| {
        page.says("Não foi possível mudar a conta: o sistema não autorizou.") && name_is(page, "Maria Silva")
    });
}

#[test]
fn a_search_is_edited_in_the_middle() {
    let (mut koema_comp, mut painel, _, seen) = open_seen("busca-no-meio", |_| {});
    koema_comp.chord(&mut painel, &[CTRL, F]);
    let typed = |screen: &seen::Screen| {
        (screen.all("search box").into_iter())
            .find(|node| node.focused)
            .map(|node| seen.text(node))
    };
    koema_comp.until(&mut painel, &seen, "the search", |screen| typed(screen).is_some());
    koema_comp.type_text(&mut painel, "ab");
    koema_comp.until(&mut painel, &seen, "typed", |screen| {
        typed(screen).as_deref() == Some("ab")
    });
    koema_comp.type_key(&mut painel, LEFT);
    koema_comp.type_text(&mut painel, "cd");
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let screen = koema_comp.read(&mut painel, &seen);
    assert_eq!(typed(&screen).as_deref(), Some("acdb"));
}

/// Text not sent yet goes to the service as the keyboard leaves the field.
#[test]
fn tab_out_of_the_name_sends_what_was_typed() {
    let (mut koema_comp, mut painel, _, seen, fake) = open_accounts("usuarios-tab", true);
    let accounts = fake.accounts.as_ref().unwrap();
    koema_comp.usuarios(&mut painel, &seen);
    koema_comp.tab_to(&mut painel, &seen, "text box", "Nome");
    koema_comp.chord(&mut painel, &[CTRL, A]);
    koema_comp.type_text(&mut painel, "ana lima");
    koema_comp.type_key(&mut painel, TAB);
    koema_comp.until(&mut painel, &seen, "the name sent", |_| {
        accounts.real_name() == "ana lima"
    });
}

/// The one node with the keyboard is the device's line, which says its name.
fn on_the_device(screen: &seen::Screen) -> bool {
    (screen.nodes().iter()).any(|node| node.focused && node.name.starts_with("Fone antigo, "))
}

fn has_the_keyboard(screen: &seen::Screen, name: &str) -> bool {
    (screen.nodes().iter()).any(|node| node.focused && node.name == name)
}

/// The Painel pairing "Fone antigo", at the question, two digits typed in it.
fn asked_the_pin(name: &str) -> (KoemaComp, Painel, PathBuf, Seen, FakeBluetooth) {
    let found = vec![(
        4,
        private_bluez::device("Fone antigo", "audio-headset", false, false),
    )];
    let (mut koema_comp, mut painel, config, seen, fake) = open_pairing(name, found);
    fake.bluez.pairing(4, private_bluez::Pairing::PinThenWaits);
    koema_comp.bluetooth(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "found", |page| {
        page.find("button", "Parear Fone antigo").is_some()
    });
    seen.click(page.find("button", "Parear Fone antigo").unwrap());
    koema_comp.until(&mut painel, &seen, "the question, on the field", |page| {
        text_box(page, PIN_QUESTION).is_some_and(|field| field.focused)
    });
    koema_comp.type_digits(&mut painel, "12");
    (koema_comp, painel, config, seen, fake)
}

const PIN_QUESTION: &str = "Digite o PIN de Fone antigo";

#[test]
fn a_second_enter_after_the_pin_does_not_turn_bluetooth_off() {
    let (mut koema_comp, mut painel, _, seen, fake) = asked_the_pin("bluetooth-pin-enter");
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(
        &mut painel,
        &seen,
        "answered, the keyboard on the device",
        |page| text_box(page, PIN_QUESTION).is_none() && on_the_device(page),
    );
    for key in [ENTER, SPACE] {
        koema_comp.type_key(&mut painel, key);
    }
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    assert!(fake.bluez.powered(), "Bluetooth stays on");

    // paired, its line goes: neither does that hand the next Enter to the switch
    fake.bluez.finish_display(4);
    koema_comp.until(&mut painel, &seen, "paired, the keyboard on its line", |page| {
        page.find("button", "Desconectar Fone antigo").is_some() && on_the_device(page)
    });
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    assert!(fake.bluez.powered(), "Bluetooth stays on");
}

#[test]
fn the_keyboard_goes_back_to_the_device_when_a_pin_being_typed_is_taken_back() {
    let (mut koema_comp, mut painel, _, seen, fake) = asked_the_pin("bluetooth-pin-retirado");
    fake.bluez.tell_agent("Cancel");
    koema_comp.until(
        &mut painel,
        &seen,
        "taken back, the keyboard on the device",
        |page| text_box(page, PIN_QUESTION).is_none() && on_the_device(page),
    );
    for key in [ENTER, SPACE] {
        koema_comp.type_key(&mut painel, key);
    }
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    assert!(fake.bluez.powered(), "Bluetooth stays on");
}

#[test]
fn the_keyboard_goes_to_the_switch_when_the_device_held_goes() {
    let (mut koema_comp, mut painel, _, seen, fake) = asked_the_pin("bluetooth-pin-sumiu");
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "on the device", on_the_device);
    fake.bluez.gone(4);
    koema_comp.until(&mut painel, &seen, "gone, the keyboard on the switch", |page| {
        has_the_keyboard(page, "Bluetooth")
    });
}

#[test]
fn the_keyboard_goes_to_the_switch_when_the_adapter_is_turned_off() {
    let (mut koema_comp, mut painel, _, seen, fake) = asked_the_pin("bluetooth-pin-desligado");
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "on the device", on_the_device);
    fake.bluez.set_power_state("off");
    koema_comp.until(&mut painel, &seen, "off, the keyboard on the switch", |page| {
        has_the_keyboard(page, "Bluetooth")
    });
}

/// Another device paired or forgotten makes the list anew: the keyboard stays on its device.
#[test]
fn a_button_keeps_the_keyboard_when_the_paired_list_is_made_anew() {
    let devices = vec![
        paired("Fone", "audio-headset", false, 1),
        paired("Mouse", "input-mouse", false, 2),
    ];
    let (mut koema_comp, mut painel, _, seen, fake) =
        open_bluetooth("bluetooth-refeita", Some("on"), devices);
    koema_comp.bluetooth(&mut painel, &seen);
    koema_comp.tab_to(&mut painel, &seen, "button", "Esquecer Fone");
    fake.bluez.arrives(5, paired("Abajur", "audio-card", false, 5));
    koema_comp.until(
        &mut painel,
        &seen,
        "listed, the keyboard on the same button",
        |page| page.find("button", "Conectar Abajur").is_some() && has_the_keyboard(page, "Esquecer Fone"),
    );
    // its own device goes: the next one's line, and with none after, the one before
    fake.bluez.gone(1);
    koema_comp.until(&mut painel, &seen, "gone, the keyboard on the next", |page| {
        page.find("button", "Conectar Fone").is_none()
            && (page.nodes().iter()).any(|node| node.focused && node.name.starts_with("Mouse, "))
    });
    fake.bluez.gone(2);
    fake.bluez.gone(5);
    koema_comp.until(
        &mut painel,
        &seen,
        "none left, the keyboard on the line that says so",
        |page| has_the_keyboard(page, "Nenhum aparelho pareado"),
    );
}

#[test]
fn a_paired_line_keeps_the_keyboard_when_the_paired_list_is_made_anew() {
    let (mut koema_comp, mut painel, _, seen, fake) = asked_the_pin("bluetooth-linha-refeita");
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "on the device", on_the_device);
    fake.bluez.finish_display(4);
    koema_comp.until(&mut painel, &seen, "paired, on its line", |page| {
        page.find("button", "Desconectar Fone antigo").is_some() && on_the_device(page)
    });
    fake.bluez.arrives(5, paired("Abajur", "audio-card", false, 5));
    koema_comp.until(&mut painel, &seen, "listed, still on its line", |page| {
        page.find("button", "Conectar Abajur").is_some() && on_the_device(page)
    });
}

/// "Fone" and "Mouse" paired, the keyboard on `button` of the first.
fn on_a_paired_button(name: &str, button: &str) -> (KoemaComp, Painel, PathBuf, Seen, FakeBluetooth) {
    let devices = vec![
        paired("Fone", "audio-headset", false, 1),
        paired("Mouse", "input-mouse", false, 2),
    ];
    let (mut koema_comp, mut painel, config, seen, fake) = open_bluetooth(name, Some("on"), devices);
    koema_comp.bluetooth(&mut painel, &seen);
    koema_comp.tab_to(&mut painel, &seen, "button", button);
    (koema_comp, painel, config, seen, fake)
}

#[test]
fn the_keyboard_goes_to_the_switch_when_bluetooth_goes_off_under_a_paired_row() {
    let (mut koema_comp, mut painel, _, seen, fake) = on_a_paired_button("bluetooth-fora", "Esquecer Fone");
    // onto a row itself: its device is forgotten, and the other's line takes the keyboard
    fake.bluez.gone(1);
    koema_comp.until(&mut painel, &seen, "on the line of the other", |page| {
        (page.nodes().iter()).any(|node| node.focused && node.name.starts_with("Mouse, "))
    });
    fake.bluez.set_power_state("off");
    koema_comp.until(&mut painel, &seen, "off, the keyboard on the switch", |page| {
        has_the_keyboard(page, "Bluetooth")
    });
    koema_comp.type_key(&mut painel, SPACE);
    koema_comp.until(&mut painel, &seen, "the switch takes the key", |_| {
        fake.bluez.powered()
    });
}

#[test]
fn the_keyboard_keeps_its_place_when_the_device_asked_about_is_forgotten_elsewhere() {
    let (mut koema_comp, mut painel, _, seen, fake) =
        on_a_paired_button("bluetooth-esquecido", "Esquecer Fone");
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "asked", |page| {
        has_the_keyboard(page, "Cancelar")
    });
    fake.bluez.gone(1);
    koema_comp.until(&mut painel, &seen, "gone, the keyboard on the next", |page| {
        (page.nodes().iter()).any(|node| node.focused && node.name.starts_with("Mouse, "))
    });
}

/// A greyed «Conectar» does not lose the device either.
#[test]
fn a_greyed_connect_keeps_the_device_when_the_paired_list_is_made_anew() {
    let (mut koema_comp, mut painel, _, seen, fake) = on_a_paired_button("bluetooth-cinza", "Conectar Fone");
    fake.bluez.script.lock().unwrap().connect = private_bluez::Connect::Waits;
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "greyed", |page| {
        page.find("button", "Conectar Fone").is_none()
    });
    koema_comp.until(&mut painel, &seen, "greyed, the keyboard on the line", |page| {
        (page.nodes().iter()).any(|node| node.focused && node.name.starts_with("Fone, "))
    });
    fake.bluez.arrives(5, paired("Abajur", "audio-card", false, 5));
    koema_comp.until(&mut painel, &seen, "listed, the keyboard on the device", |page| {
        page.find("button", "Conectar Abajur").is_some()
            && (page.nodes().iter()).any(|node| node.focused && node.name.starts_with("Fone, "))
    });
}

/// «Esquecer» answered with Enter twice: the second does not turn Bluetooth off, with the mouse and
/// the keyboard that may be on it. The keyboard is on the next device's line, or on the one that
/// says that none is left.
#[test]
fn a_second_enter_after_forgetting_a_device_does_not_turn_bluetooth_off() {
    for (others, line) in [(true, "Mouse, "), (false, "Nenhum aparelho pareado")] {
        for at_once in [true, false] {
            let mut devices = vec![paired("Fone", "audio-headset", false, 1)];
            if others {
                devices.push(paired("Mouse", "input-mouse", false, 2));
            }
            let name = format!("bluetooth-esquecer-{others}-{at_once}");
            let (mut koema_comp, mut painel, _, seen, fake) = open_bluetooth(&name, Some("on"), devices);
            koema_comp.bluetooth(&mut painel, &seen);
            koema_comp.tab_to(&mut painel, &seen, "button", "Esquecer Fone");
            koema_comp.type_key(&mut painel, ENTER);
            koema_comp.until(&mut painel, &seen, "asked", |page| {
                has_the_keyboard(page, "Cancelar")
            });
            koema_comp.tab_to(&mut painel, &seen, "button", "Esquecer");
            let gone = |page: &seen::Screen| page.find("button", "Conectar Fone").is_none();
            koema_comp.type_key(&mut painel, ENTER);
            if !at_once {
                koema_comp.until(&mut painel, &seen, "forgotten", gone);
            }
            for key in [ENTER, SPACE] {
                koema_comp.type_key(&mut painel, key);
            }
            koema_comp.wait(&mut painel, Duration::from_secs(1));
            assert!(fake.bluez.powered(), "others: {others}, at once: {at_once}");
            let page = koema_comp.until(&mut painel, &seen, "forgotten", gone);
            let on = |node: &seen::Node| node.focused && node.name.starts_with(line);
            assert!(page.nodes().iter().any(on), "{}", page.dump());
        }
    }
}

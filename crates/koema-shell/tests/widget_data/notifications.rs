//! The Notificações: the life of each one, decided without a bus, what the Histórico holds, and
//! what an app's body and picture become.

use std::{path::PathBuf, time::Duration};

use gtk4::pango;
use koema_shell::notifications::{
    Action, Avisos, Closed, DEFAULT_LIFE, Image, MAX_HISTORY, MAX_ON_SCREEN, MAX_PIXELS, Notification, Notifications,
    Pixels, Reason, Timeout, Urgency, markup,
};

fn from(sender: &str, summary: &str) -> Notification {
    Notification {
        sender: sender.to_owned(),
        summary: summary.to_owned(),
        ..Default::default()
    }
}

fn passing(sender: &str, summary: &str) -> Notification {
    Notification {
        transient: true,
        ..from(sender, summary)
    }
}

fn history(notifications: &Notifications) -> Vec<&str> {
    notifications.history().map(|n| n.summary.as_str()).collect()
}

#[test]
fn a_notification_is_in_the_history_from_when_it_comes_newest_first_and_a_passing_one_never() {
    let mut all = Notifications::default();
    let (first, closed) = all.notify(from(":1.1", "um"), 0);
    assert!(first != 0 && closed.is_empty());
    let (second, _) = all.notify(passing(":1.1", "de passagem"), 0);
    let (third, _) = all.notify(from(":1.2", "três"), 0);
    assert!(second != first && third != second && third != first);
    assert_eq!(history(&all), ["três", "um"]);
    assert_eq!(
        all.get(second).unwrap().summary,
        "de passagem",
        "it exists, out of the Histórico"
    );
}

#[test]
fn one_that_replaces_another_takes_its_id_and_its_place_and_an_unknown_id_makes_a_new_one() {
    let mut all = Notifications::default();
    let (first, _) = all.notify(from(":1.1", "um"), 0);
    let (second, _) = all.notify(from(":1.1", "dois"), 0);
    assert_eq!(all.notify(from(":1.1", "um, de novo"), first), (first, vec![]));
    assert_eq!(history(&all), ["dois", "um, de novo"]);
    let (new, closed) = all.notify(from(":1.1", "três"), 9999);
    assert!(new != 9999 && new != first && new != second && new != 0 && closed.is_empty());
    assert_eq!(history(&all), ["três", "dois", "um, de novo"]);
}

#[test]
fn an_aviso_that_leaves_by_itself_ends_only_a_passing_notification() {
    let mut all = Notifications::default();
    let (kept, _) = all.notify(from(":1.1", "fica"), 0);
    let (gone, _) = all.notify(passing(":1.2", "passa"), 0);
    assert_eq!(all.left_screen(kept), None, "the app is told nothing");
    assert_eq!(history(&all), ["fica"]);
    assert_eq!(
        all.left_screen(gone),
        Some(Closed {
            to: ":1.2".to_owned(),
            id: gone,
            reason: Reason::Expired
        })
    );
    assert!(all.get(gone).is_none());
    assert_eq!(all.left_screen(gone), None);
}

#[test]
fn the_user_and_the_app_end_a_notification_each_with_its_reason_and_only_once() {
    let mut all = Notifications::default();
    let (a, _) = all.notify(from(":1.1", "a"), 0);
    let (b, _) = all.notify(from(":1.2", "b"), 0);
    let (c, _) = all.notify(passing(":1.3", "c"), 0);
    assert_eq!(
        all.dismiss(a),
        Some(Closed {
            to: ":1.1".to_owned(),
            id: a,
            reason: Reason::Dismissed
        })
    );
    assert_eq!(all.dismiss(a), None);
    assert_eq!(
        all.close(b),
        Some(Closed {
            to: ":1.2".to_owned(),
            id: b,
            reason: Reason::Closed
        })
    );
    assert_eq!(all.close(b), None);
    assert_eq!(history(&all), [""; 0]);

    let (d, _) = all.notify(from(":1.1", "d"), 0);
    let mut closed = all.dismiss_all();
    closed.sort_by_key(|closed| closed.id);
    assert_eq!(
        closed,
        [
            Closed {
                to: ":1.3".to_owned(),
                id: c,
                reason: Reason::Dismissed
            },
            Closed {
                to: ":1.1".to_owned(),
                id: d,
                reason: Reason::Dismissed
            },
        ]
    );
    assert!(all.get(c).is_none() && all.get(d).is_none());
}

#[test]
fn past_its_limit_the_history_drops_the_oldest_and_its_app_is_told() {
    let mut all = Notifications::default();
    let (oldest, _) = all.notify(from(":1.7", "a mais antiga"), 0);
    // the passing ones do not count
    all.notify(passing(":1.8", "de passagem"), 0);
    for n in 1..MAX_HISTORY {
        assert_eq!(all.notify(from(":1.1", &n.to_string()), 0).1, []);
    }
    assert_eq!(all.history().count(), MAX_HISTORY);
    let (_, closed) = all.notify(from(":1.1", "a que não cabe"), 0);
    assert_eq!(
        closed,
        [Closed {
            to: ":1.7".to_owned(),
            id: oldest,
            reason: Reason::Undefined
        }]
    );
    assert_eq!(all.history().count(), MAX_HISTORY);
    assert_eq!(history(&all)[0], "a que não cabe");
    assert_eq!(history(&all)[MAX_HISTORY - 1], "1");
}

#[test]
fn the_body_keeps_bold_italic_and_underline_and_always_parses() {
    assert_eq!(
        markup("<b>um</b> <i>dois</i> <u>três</u>"),
        "<b>um</b> <i>dois</i> <u>três</u>"
    );
    // a link is text, an image nothing, an unknown tag only its text
    assert_eq!(
        markup(r#"veja <a href="https://example.org/?a=1&amp;b=2">aqui</a>"#),
        "veja aqui"
    );
    assert_eq!(markup(r#"foto <img src="/tmp/a.png" alt="x"/> fim"#), "foto  fim");
    assert_eq!(markup("<span foreground='red'>x</span><script>y</script>"), "xy");
    assert_eq!(markup("<B>caixa</B>"), "<b>caixa</b>");
    // what starts nothing is shown as it is
    assert_eq!(markup("a < b && c > d"), "a &lt; b &amp;&amp; c &gt; d");
    assert_eq!(
        markup("&lt;b&gt; &amp; &#233; &#xE9; &quot;"),
        "&lt;b&gt; &amp; &#233; &#xE9; &quot;"
    );
    assert_eq!(
        markup("&nbsp; &#0; &#+5; &#xD800; &semfim"),
        "&amp;nbsp; &amp;#0; &amp;#+5; &amp;#xD800; &amp;semfim"
    );
    // closed in the order they opened, and closed at the end
    assert_eq!(markup("<b><i>x</b></i> y"), "<b><i>x</i></b> y");
    assert_eq!(markup("<b>sem fim"), "<b>sem fim</b>");
    assert_eq!(markup("</i>só fecha"), "só fecha");
    assert_eq!(markup("<b attr='1'>com atributo</b>"), "com atributo");
    assert_eq!(markup("<"), "&lt;");
    assert_eq!(markup("x <b"), "x &lt;b");

    for hostile in [
        "<b>um</b> <i>dois</i>",
        "<b><i><u>x",
        "</b></b></b>",
        "<<b>>",
        "<b <i> x",
        "& &; &#; &#x; &#xFFFFFFFFFF; &#1114112; &amp",
        "<a href='x'><b>y</a></b>",
        "<!-- c --> <?pi?> <![CDATA[x]]>",
        "<b/> <i /> <u></u>",
        "\u{1}\u{7f} é ü 🙂 <b>\u{0}</b>",
        "<img src=\"a>b\"/> <b>ok</b>",
    ] {
        let safe = markup(hostile);
        // Pango refuses a NUL: the label shows the text up to it, and the markup is what matters here
        let safe = safe.replace('\0', "");
        assert!(
            pango::parse_markup(&safe, '\0').is_ok(),
            "{hostile:?} became {safe:?}"
        );
    }
}

#[test]
fn pixels_are_kept_only_when_their_numbers_agree_with_their_bytes() {
    let ok = |w, h, stride, alpha, bits, channels, len: usize| {
        Pixels::checked(w, h, stride, alpha, bits, channels, vec![0; len]).is_some()
    };
    assert!(ok(2, 2, 8, true, 8, 4, 16));
    assert!(
        ok(2, 2, 8, false, 8, 3, 14),
        "the last row may stop at its last pixel"
    );
    assert!(ok(2, 2, 6, false, 8, 3, 12));
    assert!(!ok(2, 2, 8, true, 8, 4, 15), "too few bytes");
    assert!(!ok(2, 2, 4, true, 8, 4, 16), "a row does not fit its stride");
    assert!(!ok(2, 2, 8, true, 8, 3, 16), "alpha with three channels");
    assert!(!ok(2, 2, 8, true, 16, 4, 16));
    assert!(!ok(0, 2, 8, true, 8, 4, 16));
    assert!(!ok(2, -2, 8, true, 8, 4, 16));
    assert!(!ok(i32::MAX, i32::MAX, i32::MAX, true, 8, 4, 16));
    assert!(ok(1024, 1024, 4096, true, 8, 4, MAX_PIXELS));
    assert!(!ok(1025, 1024, 4100, true, 8, 4, 4100 * 1024), "past the cap");
}

#[test]
fn a_picture_is_named_by_address_path_or_icon() {
    assert_eq!(Image::named(""), None);
    assert_eq!(
        Image::named("dialog-information"),
        Some(Image::Named("dialog-information".to_owned()))
    );
    assert_eq!(
        Image::named("/usr/share/a b.png"),
        Some(Image::File(PathBuf::from("/usr/share/a b.png")))
    );
    assert_eq!(
        Image::named("file:///tmp/a%20b%C3%A9.png"),
        Some(Image::File(PathBuf::from("/tmp/a bé.png")))
    );
    assert_eq!(
        Image::named("file:///tmp/100%.png"),
        Some(Image::File(PathBuf::from("/tmp/100%.png")))
    );
}

fn numbered(id: u32, timeout: Timeout) -> Notification {
    Notification {
        id,
        timeout,
        ..Default::default()
    }
}

fn urgent(id: u32) -> Notification {
    // an urgent one stays whatever time its app asks for
    Notification {
        urgency: Urgency::Critical,
        ..numbered(id, Timeout::Millis(10))
    }
}

const fn ms(millis: u64) -> Duration {
    Duration::from_millis(millis)
}

#[test]
fn an_aviso_stays_its_time_and_the_ones_past_three_wait_for_room_with_their_time_whole() {
    let mut avisos = Avisos::default();
    assert_eq!((avisos.on_screen(), avisos.next()), (vec![], None));
    avisos.arrived(&numbered(1, Timeout::Millis(1000)), ms(0));
    avisos.arrived(&numbered(2, Timeout::Default), ms(100));
    avisos.arrived(&numbered(3, Timeout::Never), ms(200));
    avisos.arrived(&numbered(4, Timeout::Millis(300)), ms(300));
    avisos.arrived(&numbered(5, Timeout::Millis(300)), ms(300));
    assert_eq!(MAX_ON_SCREEN, 3);
    assert_eq!(avisos.on_screen(), [1, 2, 3], "from the bottom one up");
    assert_eq!(avisos.next(), Some(ms(1000)));

    assert_eq!(avisos.expired(ms(999)), [0; 0]);
    assert_eq!(avisos.expired(ms(1000)), [1]);
    // the one that waited comes in, its time counted from now
    assert_eq!(avisos.on_screen(), [2, 3, 4]);
    assert_eq!(avisos.next(), Some(ms(1300)));
    assert_eq!(avisos.expired(ms(1300)), [4]);
    assert_eq!(avisos.on_screen(), [2, 3, 5]);
    assert_eq!(
        avisos.expired(ms(100) + DEFAULT_LIFE),
        [5, 2].iter().rev().copied().collect::<Vec<_>>()
    );
    // the one that never leaves is the only one left
    assert_eq!((avisos.on_screen(), avisos.next()), (vec![3], None));
    assert_eq!(avisos.expired(ms(10_000_000)), [0; 0]);
}

#[test]
fn three_urgent_avisos_hold_the_screen_until_the_user_dismisses_one() {
    let mut avisos = Avisos::default();
    for id in 1..=3 {
        avisos.arrived(&urgent(id), ms(0));
    }
    avisos.arrived(&numbered(4, Timeout::Millis(50)), ms(0));
    assert_eq!((avisos.on_screen(), avisos.next()), (vec![1, 2, 3], None));
    assert_eq!(avisos.expired(ms(60_000)), [0; 0]);
    avisos.ended(2, ms(60_000));
    assert_eq!(avisos.on_screen(), [1, 3, 4]);
    assert_eq!(avisos.next(), Some(ms(60_050)));
    // one that ends while it waits never shows
    avisos.arrived(&numbered(5, Timeout::Default), ms(60_001));
    avisos.ended(5, ms(60_002));
    assert_eq!(avisos.expired(ms(60_050)), [4]);
    assert_eq!(avisos.on_screen(), [1, 3]);
}

#[test]
fn one_that_is_replaced_keeps_its_place_or_its_turn_and_its_time_counts_again() {
    let mut avisos = Avisos::default();
    avisos.arrived(&numbered(1, Timeout::Millis(1000)), ms(0));
    avisos.arrived(&numbered(2, Timeout::Millis(1000)), ms(0));
    avisos.arrived(&numbered(3, Timeout::Millis(1000)), ms(0));
    avisos.arrived(&numbered(4, Timeout::Millis(1000)), ms(0));
    avisos.arrived(&numbered(5, Timeout::Millis(1000)), ms(0));

    avisos.arrived(&numbered(1, Timeout::Millis(1000)), ms(900));
    assert_eq!(avisos.on_screen(), [1, 2, 3], "in place, not at the end");
    // one that waits keeps its turn, with the time of what replaced it
    avisos.arrived(&numbered(4, Timeout::Millis(5000)), ms(900));
    assert_eq!(avisos.expired(ms(1000)), [2, 3]);
    assert_eq!(avisos.on_screen(), [1, 4, 5]);
    assert_eq!(avisos.expired(ms(1900)), [1]);
    assert_eq!(avisos.expired(ms(2000)), [5]);
    assert_eq!(avisos.next(), Some(ms(6000)));
    // one whose Aviso had left gets another
    avisos.arrived(&numbered(2, Timeout::Millis(100)), ms(2000));
    assert_eq!(avisos.on_screen(), [4, 2]);
    // replaced by an urgent one, it stays
    avisos.arrived(&urgent(2), ms(2050));
    assert_eq!(avisos.expired(ms(9000)), [4]);
    assert_eq!((avisos.on_screen(), avisos.next()), (vec![2], None));
}

#[test]
fn the_pointer_over_an_aviso_holds_its_time() {
    let mut avisos = Avisos::default();
    avisos.arrived(&numbered(1, Timeout::Millis(1000)), ms(0));
    avisos.arrived(&urgent(2), ms(0));
    avisos.hover(1, true, ms(400));
    avisos.hover(1, true, ms(500));
    assert_eq!(avisos.next(), None);
    assert_eq!(avisos.expired(ms(5000)), [0; 0]);
    avisos.hover(1, false, ms(5000));
    assert_eq!(
        avisos.next(),
        Some(ms(5600)),
        "what was left when the pointer came"
    );
    avisos.hover(1, false, ms(5100));
    assert_eq!(avisos.next(), Some(ms(5600)));
    // replaced under the pointer: the new time starts when the pointer leaves
    avisos.hover(1, true, ms(5200));
    avisos.arrived(&numbered(1, Timeout::Millis(300)), ms(5300));
    assert_eq!(avisos.next(), None);
    avisos.hover(1, false, ms(7000));
    assert_eq!(avisos.expired(ms(7300)), [1]);
    // one that stays, and one that is not there
    avisos.hover(2, true, ms(8000));
    avisos.hover(2, false, ms(9000));
    avisos.hover(77, true, ms(9000));
    assert_eq!((avisos.on_screen(), avisos.next()), (vec![2], None));
}

/// A time of twenty seconds, which an app asks of its Aviso, is twenty seconds of the Aviso being
/// on screen and not under the pointer: a hold takes away exactly the time it lasted, however
/// many times it comes, and a replacement counts the twenty again. (An Aviso seen once to stay
/// past a minute in a machine with no pointer in it was no hold: only a replacement or a pointer
/// keeps one longer.)
#[test]
fn an_aviso_of_twenty_seconds_leaves_after_twenty_seconds_less_what_the_pointer_held() {
    let twenty = Timeout::Millis(20_000);
    let mut avisos = Avisos::default();
    avisos.arrived(&numbered(1, twenty), ms(1000));
    assert_eq!(avisos.next(), Some(ms(21_000)));
    assert_eq!(avisos.expired(ms(20_999)), [0; 0]);
    // the pointer comes and goes, three times, and what it held is given back
    avisos.hover(1, true, ms(5000));
    avisos.hover(1, false, ms(8000));
    assert_eq!(avisos.next(), Some(ms(24_000)));
    avisos.hover(1, true, ms(9000));
    avisos.hover(1, false, ms(9500));
    avisos.hover(1, true, ms(10_000));
    avisos.hover(1, false, ms(30_000));
    // on screen from 1 s, held for 3 s, 0.5 s and 20 s: 20 s and 23.5 s of holds after it came
    assert_eq!(avisos.next(), Some(ms(44_500)));
    assert_eq!(avisos.expired(ms(44_499)), [0; 0]);
    assert_eq!(avisos.expired(ms(44_500)), [1]);
    // replaced, it counts its twenty seconds again from then
    avisos.arrived(&numbered(2, twenty), ms(50_000));
    avisos.arrived(&numbered(2, twenty), ms(60_000));
    assert_eq!(avisos.next(), Some(ms(80_000)));
    assert_eq!(avisos.expired(ms(80_000)), [2]);
}

/// A hold lets go of the room it kept. Three Avisos that stay, all held, and a fourth that waits:
/// when the holds go, the oldest leaves for the fourth, as it would have with none.
#[test]
fn when_the_holds_go_the_oldest_aviso_that_stays_leaves_for_the_one_that_waited() {
    let mut avisos = Avisos::default();
    for id in 1..=3 {
        avisos.arrived(&numbered(id, Timeout::Never), ms(0));
    }
    for id in 1..=3 {
        avisos.hover(id, true, ms(100));
    }
    avisos.arrived(&numbered(4, Timeout::Default), ms(200));
    assert_eq!(avisos.on_screen(), [1, 2, 3], "held, none leaves for the fourth");
    assert_eq!(avisos.next(), None);
    avisos.hover(1, false, ms(1000));
    assert_eq!(avisos.next(), Some(ms(5000)), "the oldest, now free, goes once it was seen");
    assert_eq!(avisos.expired(ms(4999)), [0; 0]);
    assert_eq!(avisos.expired(ms(5000)), [1]);
    assert_eq!(avisos.on_screen(), [2, 3, 4]);
}

#[test]
fn one_that_takes_anothers_place_keeps_its_time_and_an_emptied_historico_ends_the_passing_ones_too() {
    let mut notifications = Notifications::default();
    let (first, _) = notifications.notify(
        Notification {
            at: 100,
            ..Default::default()
        },
        0,
    );
    let (second, _) = notifications.notify(
        Notification {
            at: 200,
            ..Default::default()
        },
        0,
    );
    notifications.notify(
        Notification {
            at: 300,
            summary: "de novo".into(),
            ..Default::default()
        },
        first,
    );
    let listed: Vec<_> = notifications
        .history()
        .map(|n| (n.id, n.at, n.summary.as_str()))
        .collect();
    assert_eq!(
        listed,
        [(second, 200, ""), (first, 100, "de novo")],
        "its place and its time"
    );

    let (passing, _) = notifications.notify(
        Notification {
            transient: true,
            ..Default::default()
        },
        0,
    );
    let ended: Vec<_> = notifications
        .dismiss_all()
        .into_iter()
        .map(|closed| (closed.id, closed.reason))
        .collect();
    assert_eq!(
        ended,
        [
            (first, Reason::Dismissed),
            (second, Reason::Dismissed),
            (passing, Reason::Dismissed)
        ]
    );
    assert_eq!(notifications.history().count(), 0);
    assert!(notifications.get(passing).is_none());
}

#[test]
fn while_quiet_only_an_urgent_one_that_arrives_gets_an_aviso_and_those_on_screen_stay() {
    // each combination: quiet or not, urgent or not
    for (quiet, critical, shown) in [
        (false, false, true),
        (false, true, true),
        (true, false, false),
        (true, true, true),
    ] {
        let mut avisos = Avisos::default();
        avisos.set_quiet(quiet);
        let arrives = if critical {
            urgent(1)
        } else {
            numbered(1, Timeout::Never)
        };
        assert_eq!(
            avisos.arrived(&arrives, ms(0)),
            shown,
            "quiet {quiet}, urgent {critical}"
        );
        assert_eq!(avisos.on_screen(), if shown { vec![1] } else { vec![] });
    }

    let mut avisos = Avisos::default();
    for id in 1..=4 {
        avisos.arrived(&numbered(id, Timeout::Millis(1000)), ms(0));
    }
    avisos.set_quiet(true);
    // on screen or waiting, it is still there, also when replaced; a new one gets none, and
    // none later either
    assert!(avisos.arrived(&numbered(1, Timeout::Millis(1000)), ms(500)));
    assert!(avisos.arrived(&numbered(4, Timeout::Millis(1000)), ms(500)));
    assert!(!avisos.arrived(&numbered(5, Timeout::Never), ms(500)));
    assert_eq!(avisos.on_screen(), [1, 2, 3]);
    assert_eq!(avisos.expired(ms(1000)), [2, 3]);
    assert_eq!(avisos.on_screen(), [1, 4]);
    avisos.set_quiet(false);
    assert_eq!(avisos.expired(ms(5000)), [1, 4]);
    assert_eq!(avisos.on_screen(), [0; 0], "the one kept off does not come back");
    assert!(avisos.arrived(&numbered(6, Timeout::Never), ms(5000)));
}

#[test]
fn the_nao_perturbe_turned_on_takes_the_avisos_that_are_not_urgent_and_those_that_wait() {
    let mut avisos = Avisos::default();
    avisos.arrived(&numbered(1, Timeout::Never), ms(0));
    avisos.arrived(&urgent(2), ms(0));
    avisos.arrived(&numbered(3, Timeout::Never), ms(0));
    avisos.arrived(&numbered(4, Timeout::Never), ms(0));
    avisos.arrived(&urgent(5), ms(0));
    // replaced by an urgent one, it is urgent
    avisos.arrived(&urgent(3), ms(0));
    assert_eq!(avisos.silence(ms(0)), [1, 4]);
    assert_eq!(
        avisos.on_screen(),
        [2, 5, 3],
        "what waited and is urgent now has their room"
    );
    avisos.ended(2, ms(10));
    assert_eq!(avisos.on_screen(), [5, 3]);
    assert_eq!(avisos.silence(ms(0)), [0; 0]);
}

/// A Lembrete of the calendar: it stays until it is dismissed, and is not urgent.
fn reminder(id: u32) -> Notification {
    Notification {
        category: Some(koema_shell::notifications::REMINDER.to_owned()),
        ..numbered(id, Timeout::Never)
    }
}

#[test]
fn with_the_screen_full_of_avisos_that_stay_the_oldest_leaves_for_one_that_arrives() {
    let mut avisos = Avisos::default();
    for id in 1..=3 {
        avisos.arrived(&reminder(id), ms(0));
    }
    assert_eq!((avisos.on_screen(), avisos.next()), (vec![1, 2, 3], None));
    // none would leave by itself: the oldest goes once it was 5 s there, and the one that came
    // takes the room
    avisos.arrived(&numbered(4, Timeout::Millis(50)), ms(1000));
    assert_eq!(avisos.next(), Some(ms(5000)));
    assert_eq!(avisos.expired(ms(5000)), [1]);
    assert_eq!(avisos.on_screen(), [2, 3, 4]);
    // with one on the screen that leaves by itself, the next waits for it, as always
    avisos.arrived(&reminder(5), ms(5001));
    assert_eq!(avisos.on_screen(), [2, 3, 4]);
    assert_eq!(avisos.expired(ms(5050)), [4]);
    assert_eq!(avisos.on_screen(), [2, 3, 5]);
    // two that arrive together take the room of the two oldest, one after the other
    avisos.arrived(&reminder(6), ms(6000));
    avisos.arrived(&reminder(7), ms(6000));
    assert_eq!(avisos.expired(ms(6000)), [2]);
    assert_eq!(avisos.expired(ms(6000)), [3]);
    assert_eq!(avisos.on_screen(), [5, 6, 7]);
    // the one under the pointer is not the one that leaves
    avisos.hover(5, true, ms(7000));
    avisos.arrived(&reminder(8), ms(7000));
    assert_eq!(avisos.expired(ms(11_000)), [6]);
    assert_eq!(avisos.on_screen(), [5, 7, 8]);
    // an urgent one never leaves for another: with the three of them, a Lembrete waits
    let mut avisos = Avisos::default();
    for id in 1..=3 {
        avisos.arrived(&urgent(id), ms(0));
    }
    avisos.arrived(&reminder(4), ms(0));
    assert_eq!((avisos.on_screen(), avisos.next()), (vec![1, 2, 3], None));
    // and with two urgent ones and a Lembrete, it is the Lembrete that leaves
    let mut avisos = Avisos::default();
    avisos.arrived(&urgent(1), ms(0));
    avisos.arrived(&reminder(2), ms(0));
    avisos.arrived(&urgent(3), ms(0));
    avisos.arrived(&reminder(4), ms(10));
    assert_eq!(avisos.expired(ms(5000)), [2]);
    assert_eq!(avisos.on_screen(), [1, 3, 4]);
    // a passing one that stays would end with its Aviso: it is the next that leaves
    let mut avisos = Avisos::default();
    avisos.arrived(
        &Notification {
            transient: true,
            ..numbered(1, Timeout::Never)
        },
        ms(0),
    );
    avisos.arrived(&reminder(2), ms(0));
    avisos.arrived(&reminder(3), ms(0));
    avisos.arrived(&reminder(4), ms(10));
    assert_eq!(avisos.expired(ms(5000)), [2]);
    assert_eq!(avisos.on_screen(), [1, 3, 4]);
}

#[test]
fn a_lembrete_comes_through_the_nao_perturbe_and_stays_when_it_is_turned_on() {
    let mut avisos = Avisos::default();
    avisos.arrived(&reminder(1), ms(0));
    avisos.arrived(&numbered(2, Timeout::Default), ms(0));
    avisos.set_quiet(true);
    assert_eq!(avisos.silence(ms(0)), [2]);
    assert!(avisos.arrived(&reminder(3), ms(10)));
    assert!(!avisos.arrived(&numbered(4, Timeout::Default), ms(10)));
    assert_eq!(avisos.on_screen(), [1, 3]);
}

#[test]
fn the_ilhas_count_and_nao_perturbe_show_the_historico_the_state_and_who_else_answers() {
    use koema_shell::notifications::{CountShown, QuietShown, count_shown, quiet_shown};
    let shown = |text: &str, tooltip: &str| {
        Some(CountShown {
            text: text.into(),
            tooltip: tooltip.into(),
            ours: true,
        })
    };
    assert_eq!(count_shown(0, None), None, "nothing to count, nothing shown");
    assert_eq!(count_shown(1, None), shown("1", "1 notificação"));
    assert_eq!(count_shown(99, None), shown("99", "99 notificações"));
    assert_eq!(count_shown(100, None), shown("99+", "100 notificações"));
    // another program answers: that alone, dimmed, whatever the count
    let other = "As notificações são mostradas por outro programa.";
    let dimmed = Some(CountShown {
        text: String::new(),
        tooltip: other.into(),
        ours: false,
    });
    assert_eq!(count_shown(0, Some(other)), dimmed);
    assert_eq!(count_shown(7, Some(other)), dimmed);

    let quiet = |on, tooltip: &str, ours| QuietShown {
        on,
        tooltip: tooltip.into(),
        ours,
    };
    assert_eq!(
        quiet_shown(false, None),
        quiet(false, "Não perturbe: desligado", true)
    );
    assert_eq!(quiet_shown(true, None), quiet(true, "Não perturbe: ligado", true));
    assert_eq!(quiet_shown(true, Some(other)), quiet(true, other, false));
}

/// What a Painel covers has no surface and holds its place: an urgent one does not wait behind it.
/// The newest common one set aside gives it its place and goes back to the head of the line, with
/// the time it had left.
#[test]
fn an_urgent_aviso_takes_the_place_of_one_set_aside_and_passes_those_that_wait() {
    let mut avisos = Avisos::default();
    avisos.arrived(&numbered(1, Timeout::Never), ms(0));
    avisos.arrived(&numbered(2, Timeout::Never), ms(0));
    avisos.arrived(&numbered(3, Timeout::Millis(5000)), ms(0));
    avisos.arrived(&numbered(4, Timeout::Never), ms(0));
    for id in 1..=3 {
        avisos.set_aside(id, true, ms(100));
    }
    avisos.arrived(&urgent(10), ms(200));
    assert_eq!(avisos.on_screen(), [1, 2, 10], "at once, and three still");
    avisos.arrived(&urgent(11), ms(300));
    assert_eq!(avisos.on_screen(), [1, 10, 11]);
    avisos.arrived(&urgent(12), ms(300));
    assert_eq!(avisos.on_screen(), [10, 11, 12]);
    avisos.arrived(&urgent(13), ms(300));
    assert_eq!(
        avisos.on_screen(),
        [10, 11, 12],
        "an urgent one gives its place to none"
    );
    // those that wait come back in the order they came, after the urgent one that waits
    for (gone, back) in [(10, 13), (11, 1), (12, 2), (13, 3)] {
        avisos.ended(gone, ms(1000));
        assert_eq!(avisos.on_screen().last(), Some(&back));
    }
    assert_eq!(avisos.on_screen(), [1, 2, 3]);
    // one of them was told to leave for one that still waited, and is shown first
    assert_eq!(avisos.expired(ms(1000)), [0; 0]);
    assert_eq!(avisos.next(), Some(ms(5900)), "4900 of its 5000 were left");
}

/// The surfaces are told after the arrivals: an urgent one that had to wait takes its place then.
#[test]
fn an_urgent_aviso_that_waited_comes_as_soon_as_one_is_set_aside() {
    let mut avisos = Avisos::default();
    for id in 1..=3 {
        avisos.arrived(&numbered(id, Timeout::Never), ms(0));
    }
    avisos.hover(1, true, ms(0));
    avisos.hover(2, true, ms(0));
    avisos.hover(3, true, ms(0));
    avisos.arrived(&urgent(10), ms(0));
    assert_eq!(
        avisos.on_screen(),
        [1, 2, 3],
        "the pointer's hold gives no place away"
    );
    avisos.set_aside(3, true, ms(10));
    assert_eq!(avisos.on_screen(), [1, 2, 10]);
}

/// One that waited for a Painel is shown before it gives way: at least as long as an Aviso with a
/// time of its own, also with no deadline.
#[test]
fn what_waited_for_a_painel_is_shown_before_it_gives_its_place() {
    let mut avisos = Avisos::default();
    for id in 1..=3 {
        avisos.arrived(&numbered(id, Timeout::Never), ms(0));
        avisos.set_aside(id, true, ms(0));
    }
    avisos.arrived(&urgent(10), ms(100));
    avisos.arrived(&urgent(11), ms(100));
    assert_eq!(avisos.on_screen(), [1, 10, 11]);
    let closed = 60_000;
    avisos.set_aside(1, false, ms(closed));
    assert_eq!(avisos.expired(ms(closed + 4999)), [0; 0]);
    assert_eq!(avisos.expired(ms(closed + 5000)), [1]);
    assert_eq!(avisos.on_screen(), [10, 11, 2]);
    assert_eq!(avisos.expired(ms(closed + 9999)), [0; 0]);
    assert_eq!(avisos.expired(ms(closed + 10_000)), [2]);
    assert_eq!((avisos.on_screen(), avisos.next()), (vec![10, 11, 3], None));
}

/// Covered again while it was on its way out, it has its place and its time again.
#[test]
fn one_covered_again_before_it_left_is_shown_again() {
    let mut avisos = Avisos::default();
    for id in 1..=4 {
        avisos.arrived(&numbered(id, Timeout::Never), ms(0));
    }
    assert_eq!(avisos.next(), Some(ms(5000)), "1 is on its way out");
    for id in 1..=3 {
        avisos.set_aside(id, true, ms(0));
    }
    for id in 1..=3 {
        avisos.set_aside(id, false, ms(1000));
    }
    assert_eq!(avisos.expired(ms(5999)), [0; 0]);
    assert_eq!(avisos.expired(ms(6000)), [1]);
}

/// The Não perturbe takes the common ones off the screen: what comes through it and waited has
/// their room at once.
#[test]
fn the_nao_perturbe_gives_the_room_to_what_comes_through_it() {
    let mut avisos = Avisos::default();
    for id in 1..=3 {
        avisos.arrived(&numbered(id, Timeout::Never), ms(0));
    }
    avisos.hover(1, true, ms(0));
    avisos.hover(2, true, ms(0));
    avisos.hover(3, true, ms(0));
    avisos.arrived(&urgent(10), ms(0));
    let reminder = Notification {
        category: Some(koema_shell::notifications::REMINDER.to_owned()),
        ..numbered(11, Timeout::Never)
    };
    avisos.arrived(&reminder, ms(0));
    assert_eq!(avisos.silence(ms(10)), [1, 2, 3]);
    assert_eq!(avisos.on_screen(), [10, 11]);
}

/// With no Painel at all, an urgent one passes the ordinary one that already waits and is on
/// screen at once. The newest one that gave it its place comes back, ahead of those that wait,
/// and has its whole 5 s again.
#[test]
fn an_urgent_aviso_passes_those_that_wait_with_no_painel() {
    let mut avisos = Avisos::default();
    for id in 1..=4 {
        avisos.arrived(&numbered(id, Timeout::Never), ms(0));
    }
    avisos.arrived(&urgent(10), ms(0));
    assert_eq!(avisos.expired(ms(0)), [0; 0], "nobody leaves unseen for it");
    assert_eq!(avisos.on_screen(), [1, 2, 10], "3 left for it");
    avisos.ended(10, ms(2000));
    assert_eq!(avisos.on_screen(), [1, 2, 3], "3 comes back, before 4");
    for id in [5, 6] {
        avisos.arrived(&numbered(id, Timeout::Never), ms(2000));
    }
    assert_eq!(due(&mut avisos, 5000), [1, 2]);
    assert_eq!(due(&mut avisos, 6999), [0; 0], "3 counts its 5 s from when it came back");
    assert_eq!(due(&mut avisos, 7000), [3]);
}

/// Everything that is due at `at`, one leaving after another as the Shell's timer has them.
fn due(avisos: &mut Avisos, at: u64) -> Vec<u32> {
    std::iter::from_fn(|| Some(avisos.expired(ms(at))).filter(|gone| !gone.is_empty()))
        .flatten()
        .collect()
}

/// More than fit, none with a time limit, arriving together with no Painel: each is on screen 5 s
/// before it gives its place, so the last of 20 comes after 30 s.
#[test]
fn each_of_a_burst_is_on_screen_5_seconds_before_it_gives_its_place() {
    let mut avisos = Avisos::default();
    for id in 1..=20 {
        avisos.arrived(&numbered(id, Timeout::Never), ms(0));
    }
    assert_eq!(due(&mut avisos, 4999), [0; 0]);
    assert_eq!(avisos.on_screen(), [1, 2, 3]);
    assert_eq!(due(&mut avisos, 5000), [1, 2, 3]);
    assert_eq!(avisos.on_screen(), [4, 5, 6]);
    for batch in 2..=5 {
        assert_eq!(due(&mut avisos, batch * 5000 - 1), [0; 0]);
        assert_eq!(due(&mut avisos, batch * 5000).len(), 3);
    }
    assert!(!avisos.on_screen().contains(&20), "{:?}", avisos.on_screen());
    assert_eq!(due(&mut avisos, 30_000), [16, 17]);
    // nothing waits any more: these stay until dismissed
    assert_eq!((avisos.on_screen(), avisos.next()), (vec![18, 19, 20], None));
}

#[test]
fn an_ordinary_one_behind_three_urgent_ones_is_on_screen_5_seconds_before_it_gives_its_place() {
    let mut avisos = Avisos::default();
    for id in 1..=3 {
        avisos.arrived(&urgent(id), ms(0));
    }
    avisos.arrived(&numbered(4, Timeout::Never), ms(0));
    avisos.arrived(&numbered(5, Timeout::Never), ms(0));
    avisos.ended(1, ms(10_000));
    assert_eq!(due(&mut avisos, 14_999), [0; 0]);
    assert_eq!(avisos.on_screen(), [2, 3, 4]);
    assert_eq!(due(&mut avisos, 15_000), [4]);
    assert_eq!(avisos.on_screen(), [2, 3, 5]);
}

/// Three with no deadline, covered and shown again at 0, and `waiting` more in line.
fn after_a_painel(waiting: u32) -> Avisos {
    let mut avisos = Avisos::default();
    for id in 1..=3 {
        avisos.arrived(&numbered(id, Timeout::Never), ms(0));
        avisos.set_aside(id, true, ms(0));
    }
    for id in 4..4 + waiting {
        avisos.arrived(&numbered(id, Timeout::Never), ms(0));
    }
    for id in 1..=3 {
        avisos.set_aside(id, false, ms(0));
    }
    avisos
}

/// Told to leave for one that waited, it stays again when there is room for all.
#[test]
fn nothing_leaves_once_the_line_empties_within_the_5_seconds() {
    let mut avisos = after_a_painel(1);
    avisos.ended(2, ms(2000));
    assert_eq!(avisos.on_screen(), [1, 3, 4]);
    assert_eq!(avisos.next(), None);
    assert_eq!(avisos.expired(ms(5000)), [0; 0]);
}

#[test]
fn a_replaced_one_on_its_way_out_still_lets_the_next_one_in() {
    let mut avisos = after_a_painel(1);
    avisos.arrived(&numbered(1, Timeout::Never), ms(2000));
    assert_eq!(avisos.expired(ms(5000)), [1]);
    assert_eq!(avisos.on_screen(), [2, 3, 4]);
}

/// An urgent one never waits for the 5 seconds of an ordinary one.
#[test]
fn an_urgent_aviso_does_not_wait_for_what_is_being_shown_after_a_painel() {
    for waiting in [0, 1] {
        let mut avisos = after_a_painel(waiting);
        avisos.arrived(&urgent(10), ms(1000));
        assert_eq!(avisos.on_screen(), [1, 2, 10], "at once, {waiting} waiting");
        // the one that gave its place is the next to come back
        assert_eq!(avisos.expired(ms(5000)), [1]);
        assert_eq!(avisos.on_screen(), [2, 10, 3]);
    }
}

/// The pointer coming to rest on the one on its way out passes its turn at once.
#[test]
fn the_pointer_on_the_one_on_its_way_out_passes_its_turn_to_the_next() {
    let mut avisos = after_a_painel(1);
    avisos.hover(1, true, ms(2000));
    assert_eq!(avisos.expired(ms(5000)), [2]);
    assert_eq!(avisos.on_screen(), [1, 3, 4]);
}

#[test]
fn of_an_app_that_left_only_the_default_action_that_opens_a_program_stays() {
    let mut all = Notifications::default();
    let of = |entry: Option<&str>, keys: &[&str]| Notification {
        desktop_entry: entry.map(str::to_owned),
        actions: keys
            .iter()
            .map(|key| Action {
                key: key.to_string(),
                label: String::new(),
            })
            .collect(),
        ..from(":1.1", "")
    };
    let ids = [
        of(Some("editor"), &["default", "apagar"]),
        of(Some("editor"), &["apagar"]),
        of(Some("editor"), &[]),
        of(Some("sumido"), &["default"]),
        of(None, &["default"]),
    ]
    .map(|notification| all.notify(notification, 0).0);
    assert!(all.sender_left(":1.1", |entry| entry == "editor"));
    let kept = ids.map(|id| {
        let notification = all.get(id).unwrap();
        let keys: Vec<&str> = notification
            .actions
            .iter()
            .map(|action| action.key.as_str())
            .collect();
        (keys.join(" "), notification.sender.clone())
    });
    assert_eq!(
        kept[0],
        ("default".into(), String::new()),
        "no sender left to tell"
    );
    assert!(kept[1..].iter().all(|(keys, _)| keys.is_empty()), "{kept:?}");
    // the same name again, which a bus never gives: nothing of the old ones is its own
    assert!(!all.sender_left(":1.1", |_| true));
    // chosen in the Histórico: it goes from there, with nobody to tell
    let in_history = |all: &Notifications| all.history().any(|n| n.id == ids[0]);
    assert!(in_history(&all));
    let (to, closed) = all.invoked(ids[0], "default").unwrap();
    assert!(to.is_empty() && closed.is_some_and(|closed| closed.to.is_empty()));
    assert!(!in_history(&all));
}

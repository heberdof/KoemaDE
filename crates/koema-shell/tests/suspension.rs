//! The state of the Suspensão das atualizações as the programs read it.

#[allow(dead_code)]
mod suspension_state;

use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

use koema_shell::updates::suspension::{LONGEST, MAX_REASON, State, follow};
use suspension_state::{LONG, suspended_at};

/// 2026-12-24T20:30:00Z.
const SIGNED: i64 = 1_798_144_200;
const DAY: i64 = 24 * 60 * 60;

fn good() -> String {
    suspended_at(SIGNED, SIGNED + 7 * DAY, ["não inicia", "does not start", "no arranca"])
}

#[test]
fn a_suspension_holds_until_its_time_and_then_is_expired() {
    assert!(good().contains("assinado=2026-12-24T20:30:00Z"), "{}", good());
    let State::Suspended(suspension) = State::parse(&good(), SIGNED + 1) else {
        panic!("in force");
    };
    assert_eq!(suspension.reason_in(["pt_BR.UTF-8", "pt", "C"]), "não inicia");
    assert_eq!(suspension.reason_in(["en_US", "C"]), "does not start");
    assert_eq!(suspension.reason_in(["es_419", "es", "C"]), "no arranca");
    // a language without texts shows the English ones, which the programs add to the list
    assert_eq!(suspension.reason_in(["fr_FR", "fr", "en", "C"]), "does not start");
    assert_eq!(suspension.reason_in(["C"]), "não inicia");
    let early = suspended_at(SIGNED, SIGNED + DAY, ["a"; 3]);
    assert!(matches!(State::parse(&early, SIGNED + DAY - 1), State::Suspended(_)));
    assert_eq!(State::parse(&early, SIGNED + DAY), State::Expired(SIGNED + DAY));
}

/// Every case of `rule` in [`suspension_state::cases`], by the reader of the screens: a suspension only
/// where the hook of the package stops a transaction.
fn as_the_hook(rule: &str) {
    let now = glib::real_time() / 1_000_000;
    let cases: Vec<_> = suspension_state::cases(now).into_iter().filter(|case| case.rule == rule).collect();
    assert!(!cases.is_empty(), "{rule}");
    for case in cases {
        let state = State::parse(&case.text, now);
        assert_eq!(matches!(state, State::Suspended(_)), case.in_force, "{rule}: {}: {state:?}", case.what);
    }
}

#[test]
fn a_state_signed_more_than_a_day_ahead_is_no_suspension() {
    as_the_hook("future");
    // a doubt, not the end of one: the clock may be the one that is wrong
    assert_eq!(State::parse(&good(), SIGNED - DAY - 1), State::Unknown);
    assert!(matches!(State::parse(&good(), SIGNED - DAY), State::Suspended(_)));
}

#[test]
fn a_suspension_holds_until_its_time_by_the_clock_of_the_machine() {
    as_the_hook("time");
}

#[test]
fn a_time_more_than_seven_days_after_the_signing_is_a_doubt() {
    as_the_hook("seven days");
    let more = suspended_at(SIGNED, SIGNED + LONGEST + 1, ["a"; 3]);
    assert_eq!(State::parse(&more, SIGNED), State::Unknown);
}

#[test]
fn a_time_that_is_not_after_the_signing_is_a_doubt() {
    as_the_hook("order");
    assert_eq!(State::parse(&suspended_at(SIGNED, SIGNED, ["a"; 3]), SIGNED), State::Unknown);
}

#[test]
fn only_the_format_and_the_states_it_knows_count() {
    as_the_hook("format");
    as_the_hook("state");
}

#[test]
fn the_keys_are_exactly_the_ones_of_the_format_each_once() {
    as_the_hook("keys");
    let released = "formato=1\nestado=liberado\nassinado=2026-12-24T20:30:00Z\n";
    assert_eq!(State::parse(&format!("{released}vale-ate=2026-12-25T20:30:00Z\n"), SIGNED), State::Unknown);
}

#[test]
fn a_date_is_written_one_way_only() {
    as_the_hook("dates");
}

#[test]
fn a_control_character_anywhere_is_a_doubt() {
    as_the_hook("controls");
}

#[test]
fn a_motivo_is_there_and_has_at_most_three_hundred_letters() {
    as_the_hook("empty Motivo");
    as_the_hook("long Motivo");
    for reason in LONG {
        assert!((280..=MAX_REASON).contains(&reason.chars().count()), "{}", reason.chars().count());
    }
}

#[test]
fn a_motivo_with_a_letter_that_plays_with_the_screen_is_a_doubt() {
    as_the_hook("letters of the Motivo");
}

#[test]
fn a_liberacao_is_told_apart_from_a_doubt() {
    let text = "formato=1\nestado=liberado\nassinado=2026-12-24T20:30:00Z\n";
    assert_eq!(State::parse(text, SIGNED), State::Released);
}

#[test]
fn a_file_that_cannot_be_read_is_no_suspension() {
    let dir = std::env::temp_dir().join(format!("koema-suspensao-leitura-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    assert_eq!(State::read(&dir.join("estado")), State::Unknown, "missing");
    assert_eq!(State::read(&dir), State::Unknown, "a folder");
    std::fs::write(dir.join("estado"), b"formato=1\n\xff\xfe").unwrap();
    assert_eq!(State::read(&dir.join("estado")), State::Unknown, "not text");
    suspension_state::write(&dir.join("estado"), suspension_state::suspended(LONG));
    assert!(matches!(State::read(&dir.join("estado")), State::Suspended(_)));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The package never writes on `estado`: it puts another folder behind the link `atual`.
#[test]
fn a_state_the_package_changed_is_seen_at_once() {
    let dir = std::env::temp_dir().join(format!("koema-suspensao-segue-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let state = dir.join("estado");
    suspension_state::write(&state, suspension_state::suspended(LONG));
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| {
            let seen = Rc::new(RefCell::new(Vec::new()));
            let _follow = follow(&state, {
                let (seen, state) = (seen.clone(), state.clone());
                move || seen.borrow_mut().push(State::read(&state))
            });
            // more than once: each time the folder behind the link is another
            for (text, now) in [
                (suspension_state::released(), State::Released),
                (suspension_state::expired(), State::Expired(0)),
                (suspension_state::released(), State::Released),
            ] {
                suspension_state::write(&state, &text);
                let start = Instant::now();
                while seen.borrow().last().map(std::mem::discriminant) != Some(std::mem::discriminant(&now)) {
                    assert!(start.elapsed() < Duration::from_secs(3), "not seen: {now:?}");
                    while context.iteration(false) {}
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        })
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The day is counted from the end the state says, so no clock set by hand keeps it quiet for good.
#[test]
fn the_invitation_is_quiet_for_a_day_after_the_end_by_time() {
    let text = suspension_state::suspended_at(SIGNED, SIGNED + DAY, ["a"; 3]);
    let quiet = |now| State::parse(&text, now).quiet_at(now);
    let end = SIGNED + DAY;
    assert!(quiet(end - 1), "in force");
    assert!(quiet(end));
    assert!(quiet(end + DAY - 1));
    assert!(!quiet(end + DAY));
    assert!(!quiet(end + 365 * DAY), "a clock far ahead");
    assert!(quiet(SIGNED - DAY / 2), "a clock behind: in force again");
}

/// No file changes when a suspension ends by its time: the clock is asked at that moment.
#[test]
fn the_end_by_time_is_seen_at_its_moment() {
    let dir = std::env::temp_dir().join(format!("koema-suspensao-prazo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let state = dir.join("estado");
    suspension_state::write(&state, suspension_state::released());
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| {
            let seen = Rc::new(RefCell::new(Vec::new()));
            let _follow = follow(&state, {
                let (seen, state) = (seen.clone(), state.clone());
                move || seen.borrow_mut().push(State::read(&state))
            });
            // one that comes while it is followed
            let now = glib::real_time() / 1_000_000;
            suspension_state::write(&state, suspended_at(now - 60, now + 3, ["a"; 3]));
            let start = Instant::now();
            while !matches!(seen.borrow().last(), Some(State::Expired(_))) {
                assert!(start.elapsed() < Duration::from_secs(5), "not seen: {:?}", seen.borrow());
                while context.iteration(false) {}
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(seen.borrow().iter().any(|state| matches!(state, State::Suspended(_))));
        })
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
}

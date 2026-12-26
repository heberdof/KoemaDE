//! The fetch of the state of the Suspensão das atualizações that a session asks for, through a
//! stand-in `pkexec` first in the `PATH`.

#[allow(dead_code)]
mod private_pkexec;

use std::{
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};

use koema_shell::updates::suspension::fetch;
use private_pkexec::{Fetch, Pkexec};

/// The `PATH` is of the whole process: one test at a time.
static PATH: Mutex<()> = Mutex::new(());

/// How long [`fetch`] took with a `pkexec` that does `stand_in` (none: there is none), and what it was
/// asked.
fn fetched(name: &str, stand_in: Option<Fetch>) -> (Duration, Vec<Vec<String>>) {
    let _alone = PATH.lock().unwrap_or_else(|error| error.into_inner());
    let bin: PathBuf = std::env::temp_dir().join(format!("koema-suspensao-pkexec-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&bin);
    std::fs::create_dir_all(&bin).unwrap();
    let path = if stand_in.is_some() { format!("{}:/usr/bin", bin.display()) } else { bin.display().to_string() };
    let pkexec = stand_in.map(|fetch| Pkexec::start(&bin, fetch));
    // SAFETY: the lock keeps the other tests of this process from reading or writing the environment
    unsafe { std::env::set_var("PATH", path) };
    let context = glib::MainContext::new();
    let start = Instant::now();
    context.with_thread_default(|| context.block_on(fetch())).unwrap();
    let took = start.elapsed();
    let asked = pkexec.as_ref().map(Pkexec::asked).unwrap_or_default();
    drop(pkexec);
    std::fs::remove_dir_all(&bin).unwrap();
    (took, asked)
}

/// Exactly these words: no argument for the helper, and no password asked for in a terminal.
fn the_helper() -> Vec<Vec<String>> {
    vec![vec!["--disable-internal-agent".to_owned(), "/usr/lib/koema-suspensao/pedir".to_owned()]]
}

#[test]
fn the_fetch_asks_the_helper_with_no_argument_and_waits_for_its_end() {
    let late = Fetch::Ends(Box::new(|| std::thread::sleep(Duration::from_millis(400))));
    let (took, asked) = fetched("ends", Some(late));
    assert!((400..4000).contains(&took.as_millis()), "{took:?}");
    assert_eq!(asked, the_helper());
}

#[test]
fn a_helper_that_hangs_is_waited_for_six_seconds() {
    let (took, asked) = fetched("hangs", Some(Fetch::Hangs));
    assert!((5900..8000).contains(&took.as_millis()), "{took:?}");
    assert_eq!(asked, the_helper());
}

#[test]
fn a_refusal_or_a_missing_pkexec_ends_the_fetch_at_once() {
    let (took, asked) = fetched("refused", Some(Fetch::Refused));
    assert!(took < Duration::from_secs(3), "{took:?}");
    assert_eq!(asked, the_helper());
    let (took, _) = fetched("missing", None);
    assert!(took < Duration::from_secs(3), "{took:?}");
}

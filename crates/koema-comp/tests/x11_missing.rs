//! Koema Comp where XWayland cannot be started, or ends before it is ready, and with another
//! `Xwayland` first in the `PATH`. A test binary of its own: it changes `PATH` and a limit for the
//! whole process, which no other test may see.

#[path = "../../koema-shell/tests/short_dir/mod.rs"]
mod short_dir;

mod common;

#[allow(dead_code)]
#[path = "../../koema-shell/tests/executable_file/mod.rs"]
mod executable_file;

use std::fs;

use common::{x11::*, *};
use smithay::reexports::calloop::EventLoop;

fn started() -> XHeadless {
    let mut koema_comp = XHeadless {
        headless: Headless::new(),
        event_loop: EventLoop::try_new().unwrap(),
    };
    let handle = koema_comp.event_loop.handle();
    koema_comp.state.start_xwayland(handle);
    koema_comp
}

/// The processes this one started, each with its program.
fn children() -> Vec<(i32, std::path::PathBuf)> {
    let me = std::process::id();
    fs::read_dir("/proc")
        .unwrap()
        .filter_map(|entry| entry.unwrap().file_name().to_str()?.parse::<i32>().ok())
        .filter(|pid| {
            let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
            status.lines().any(|line| line == format!("PPid:\t{me}"))
        })
        .filter_map(|pid| Some((pid, fs::read_link(format!("/proc/{pid}/exe")).ok()?)))
        .collect()
}

#[test]
fn without_xwayland_or_with_one_that_ends_at_once_koema_comp_goes_on_with_wayland_only() {
    assert_xwayland_installed();
    let dir = short_dir::base().join(format!("koema-comp-x11-missing-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    // what removes that folder at the end
    let own = children();
    let children = || {
        let mut now = children();
        now.retain(|child| !own.contains(child));
        now
    };
    let mark = dir.join("ran");
    executable_file::write_executable(
        dir.join("Xwayland"),
        format!("#!/bin/sh\n: > '{}'\nexec sleep 60\n", mark.display()),
    );
    // SAFETY: the only test in this process, and nothing else runs yet
    unsafe { std::env::set_var("PATH", format!("{}:/usr/bin", dir.display())) };

    // it cannot be started: no file can be opened, as with no Xwayland program the start fails
    let mut koema_comp = XHeadless {
        headless: Headless::new(),
        event_loop: EventLoop::try_new().unwrap(),
    };
    let handle = koema_comp.event_loop.handle();
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: plain calls on a local value
    unsafe {
        assert_eq!(libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit), 0);
        let none = libc::rlimit { rlim_cur: 0, ..limit };
        assert_eq!(libc::setrlimit(libc::RLIMIT_NOFILE, &none), 0);
        koema_comp.state.start_xwayland(handle);
        assert_eq!(libc::setrlimit(libc::RLIMIT_NOFILE, &limit), 0);
    }
    assert_eq!(koema_comp.state.x_display(), None);
    assert_eq!(children(), []);
    koema_comp.open_app(100, 100);

    // the installed one, and not the first of the `PATH`; it ends before it is ready
    let mut koema_comp = started();
    assert!(koema_comp.state.x_display().is_some(), "it started");
    let [(pid, program)] = &children()[..] else {
        panic!("one Xwayland: {:?}", children());
    };
    assert_eq!(*program, fs::canonicalize("/usr/bin/Xwayland").unwrap());
    assert!(!mark.exists(), "the one of the PATH ran");
    // SAFETY: a child of this test, not waited for yet
    assert_eq!(unsafe { libc::kill(*pid, libc::SIGKILL) }, 0);
    koema_comp.pump_until("Koema Comp to see XWayland fail", |k| {
        k.state.x_display().is_none()
    });
    assert!(koema_comp.state.xwm.is_none());
    koema_comp.open_app(100, 100);
    assert_eq!(koema_comp.stacking().len(), 1);

    fs::remove_dir_all(&dir).unwrap();
}

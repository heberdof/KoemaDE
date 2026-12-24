//! Which count of memory kills a failed step is blamed on. The count is read from a file of the
//! test's own, named in the environment of the whole process: hence one test, in its own binary.

mod common;

use common::{Server, aur, cancel, recipe, scratch, srcinfo};
use koema_aur::{Error, Options, Progress};

#[test]
#[cfg_attr(
    arch_container,
    ignore = "needs user namespaces and the user's systemd, which the Arch container has not"
)]
fn only_a_kill_in_the_builds_own_group_is_blamed_on_memory() {
    let (server, dir) = (Server::start(), scratch("oom-count"));
    let aur = aur(&server, &dir);
    let events = dir.join("memory.events");
    // SAFETY: the only test of this binary, before it starts any thread of its own
    unsafe { std::env::set_var("KOEMA_OOM_EVENTS", &events) };
    let pkgbuild = "pkgname=toy\npkgver=1\npkgrel=1\npkgdesc=\"a test\"\narch=(any)\nlicense=(MIT)\nbuild() { false; }\npackage() { :; }\n";
    let accepted = aur
        .accept(
            &recipe(
                "toy",
                &[("PKGBUILD", pkgbuild), (".SRCINFO", &srcinfo("toy", "1-1", ""))],
            ),
            None,
            1,
        )
        .unwrap();
    let fail = || {
        aur.build(&accepted, &Options::default(), &mut |_: Progress| {}, &cancel())
            .err()
            .expect("the build fails")
    };

    // the group lost nothing: whatever the machine lost meanwhile, the step failed on its own
    std::fs::write(&events, "oom 0\noom_kill 0\n").unwrap();
    let e = fail();
    assert!(
        matches!(e, Error::BuildFailed(_) | Error::BuildFailedOffline(_)),
        "{e:?}"
    );
    // where there is no counter, only the kill of the step itself says memory
    std::fs::remove_file(&events).unwrap();
    let e = fail();
    assert!(
        matches!(e, Error::BuildFailed(_) | Error::BuildFailedOffline(_)),
        "{e:?}"
    );
    // the group lost a process, and the step ended with an ordinary code
    std::fs::write(&events, "oom 1\noom_kill 1\n").unwrap();
    let e = fail();
    assert!(matches!(e, Error::OutOfMemory), "{e:?}");
}

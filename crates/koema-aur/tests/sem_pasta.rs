//! A machine without `pasta`: the build, whose first step has the network, does not start and says
//! what is missing. In a file of its own because it sets the environment of the whole process.
mod common;

use common::*;
use koema_aur::{Error, Options};

#[test]
fn without_pasta_the_build_does_not_start_and_leaves_nothing_behind() {
    let (server, dir) = (Server::start(), scratch("sem-pasta"));
    // SAFETY: the only test of this process, set before anything runs
    unsafe { std::env::set_var("KOEMA_PASTA", dir.join("no-such-pasta")) };
    let aur = aur(&server, &dir);
    let info = srcinfo("toy", "1-1", "");
    let pkgbuild = "pkgname=toy\npkgver=1\npkgrel=1\narch=(any)\nprepare() { :; }\n";
    let r = recipe("toy", &[("PKGBUILD", pkgbuild), (".SRCINFO", &info)]);
    let accepted = aur.accept(&r, None, 1).unwrap();
    let e = aur
        .build(&accepted, &Options::default(), &mut |_| {}, &cancel())
        .err()
        .expect("nothing starts");
    assert!(matches!(e, Error::NoTool("pasta")), "{e:?}");
    assert_eq!(
        std::fs::read_dir(dir.join("work"))
            .map(|d| d.count())
            .unwrap_or(0),
        0,
        "a folder was left"
    );
    // the sandbox's processes name the build's folder in their arguments
    let folder = dir.join("work").display().to_string();
    let left = std::fs::read_dir("/proc").unwrap().flatten().any(|e| {
        std::fs::read(e.path().join("cmdline")).is_ok_and(|c| String::from_utf8_lossy(&c).contains(&folder))
    });
    assert!(!left, "a process was left");
}

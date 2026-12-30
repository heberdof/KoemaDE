//! The limit of open files: Koema Comp's own is raised, and no program it starts gets that one. A
//! program of its own, as the limit is of the whole process.

mod common;

use std::{
    process::Command,
    sync::Barrier,
    thread,
    time::{Duration, Instant},
};

use common::Headless;
use koema_comp::{
    shell::{RestartPolicy, ShellSupervisor},
    spawn,
};

/// The soft and the hard limit in a `limits` file of `/proc`.
fn limits_of(process: &str) -> (u64, u64) {
    let text = std::fs::read_to_string(format!("/proc/{process}/limits")).unwrap();
    let line = text
        .lines()
        .find(|line| line.starts_with("Max open files"))
        .unwrap();
    let mut values = line
        .split_whitespace()
        .skip(3)
        .map(|value| value.parse().unwrap());
    (values.next().unwrap(), values.next().unwrap())
}

/// What `command` says its soft limit is.
fn told(command: &mut Command) -> String {
    let output = command.args(["-c", "ulimit -Sn"]).output().unwrap();
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[test]
fn koema_comp_opens_up_to_the_hard_limit_and_what_it_starts_gets_the_limit_it_was_started_with() {
    let hard = limits_of("self").1;
    assert!(
        hard > 1024,
        "this machine's hard limit is {hard}: nothing to raise"
    );
    // as an installed system starts it
    let limit = libc::rlimit {
        rlim_cur: 1024,
        rlim_max: hard,
    };
    assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limit) }, 0);

    // asked for by many at once, as the tests that share a process do: what is given back is still
    // the first, not one already raised
    let together = Barrier::new(32);
    thread::scope(|scope| {
        for _ in 0..32 {
            scope.spawn(|| {
                together.wait();
                spawn::raise_open_files();
            });
        }
    });
    assert_eq!(limits_of("self"), (hard, hard));

    assert_eq!(
        told(&mut Command::new("sh")),
        hard.to_string(),
        "a child inherits it"
    );
    assert_eq!(told(spawn::own_open_files(&mut Command::new("sh"))), "1024");
    assert_eq!(told(spawn::unblock_signals(&mut Command::new("sh"))), "1024");

    let koema_comp = Headless::new();
    let policy = RestartPolicy {
        delay: Duration::from_secs(1),
        max_failures: 3,
        window: Duration::from_secs(30),
    };
    let mut shell = ShellSupervisor::new("sleep".into(), vec!["30".into()], policy);
    shell.poll(Instant::now(), &mut koema_comp.state.display_handle.clone());
    let pid = shell.pid().expect("the shell started");
    assert_eq!(limits_of(&pid.to_string()), (1024, hard), "the Koema Shell");
}

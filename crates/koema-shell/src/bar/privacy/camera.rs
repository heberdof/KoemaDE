//! The camera's source: `pw-dump -m`, PipeWire's own dump of its graph that goes on writing what
//! changes, read as [`koema_shell::privacy::graph`] says. It is started only once a Widget that
//! shows it is on screen, and again a few seconds after it ends.
//!
//! A graph in which nothing changes and a `pw-dump` that hangs are both silent. So a quiet one is
//! knocked on: `pw-cli`, a client of PipeWire's that comes and goes, is in the graph for a moment, and a
//! `pw-dump` that lives, of a PipeWire that lives, writes of it. That is a program started each time: it is
//! often only while a camera is in use ([`Cameras::quiet`]), and never while the session is locked.
//!
//! "Cannot tell" neither flashes nor blinks: it is told after [`PATIENCE`] with no answer, from the
//! start, from the end of a `pw-dump` that answered or, with a camera in use, from its last word (with
//! none in use the knock comes later, and so does this), and what was last known stands until then. Once told, it goes at once when a program is on the camera, and otherwise after a
//! `pw-dump` has gone on answering for as long. A mute one is ended then, and the next one starts after
//! a [`rest`].
//!
//! Which program that is, [`graph::program`] says.

use std::{
    cell::{Cell, RefCell},
    ffi::{OsStr, OsString},
    path::PathBuf,
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

use gettextrs::gettext;
use gtk4::{gio, glib, prelude::*};
use koema_shell::privacy::{
    Lost, Who,
    graph::{self, Arrays, Graph},
};
use rustix::process::{Signal, getpid, getppid, kill_process, set_parent_process_death_signal};

use super::countdown;

/// How long after `pw-dump` ended, or could not start, the next one starts.
const RETRY: Duration = Duration::from_secs(5);

/// How long `pw-dump` has to go on answering for its end to be news: one that answers and dies, again
/// and again, is one outage.
const STEADY: Duration = Duration::from_secs(60);

/// How long the camera may go unseen before that is told, and seen before it is told no more: longer
/// than [`RETRY`] and the start of a session.
pub(super) const PATIENCE: Duration = Duration::from_secs(10);

/// How long after the last of `mute` ones in a row was ended the next one starts, with `retry` for one that
/// ended by itself: twice as long each time, up to six times.
fn rest(retry: Duration, mute: u32) -> Duration {
    retry * 2_u32.saturating_pow(mute).min(6)
}

/// What the camera's source tells: the programs on the camera, or `None` while it cannot be read, and
/// why, if it is not that it was stopped.
type Changed = Box<dyn Fn(Option<Vec<Who>>, Option<Lost>)>;

struct Inner {
    program: OsString,
    /// `pw-cli`, which PipeWire puts beside `pw-dump`: as little looked for in the `PATH`.
    cli: PathBuf,
    changed: Changed,
    /// Whether anyone wants the graph read: set by [`Cameras::start`], cleared by [`Cameras::stop`].
    wanted: Cell<bool>,
    /// Bumped by each process and by each stop: what an older one says is let go.
    generation: Cell<u64>,
    process: RefCell<Option<gio::Subprocess>>,
    /// Why the graph cannot be read, as the log last had it.
    logged: RefCell<Option<String>>,
    /// The `pw-cli` that knocks, until `pw-dump` answers.
    knocking: RefCell<Option<gio::Subprocess>>,
    /// The next knock, while `pw-dump` is quiet.
    knock: RefCell<Option<glib::SourceId>>,
    /// Why the last knock could not be made, in the system's words.
    no_knock: RefCell<Option<String>>,
    /// Whether the session is locked.
    locked: Cell<bool>,
    /// Since when the running `pw-dump` answers.
    answering: Cell<Option<Instant>>,
    /// How many were ended for being mute since one last went on answering for as long as the patience: one
    /// that answers once and hangs is as mute as the others.
    mute: Cell<u32>,
    /// Why the graph is not read, as of the last try, and as it was told.
    why: Cell<Lost>,
    lost: Cell<Option<Lost>>,
    /// The end of [`PATIENCE`] with no answer, while one is waited for.
    silence: RefCell<Option<glib::SourceId>>,
    retry: Duration,
    patience: Cell<Duration>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        for process in [&mut self.process, &mut self.knocking] {
            if let Some(process) = process.get_mut().take() {
                process.force_exit();
            }
        }
        for timer in [&mut self.silence, &mut self.knock] {
            if let Some(timer) = timer.get_mut().take() {
                timer.remove();
            }
        }
    }
}

/// The camera's source. Cloning gives the same source.
#[derive(Clone)]
pub struct Cameras(Rc<Inner>);

impl Cameras {
    /// A source, not started: `changed` is called with what the camera is used by, each time it
    /// changes, and with `None` when the graph cannot be read.
    pub fn new(changed: impl Fn(Option<Vec<Who>>, Option<Lost>) + 'static) -> Self {
        Self::with(graph::program(), RETRY, PATIENCE, changed)
    }

    fn with(
        program: OsString,
        retry: Duration,
        patience: Duration,
        changed: impl Fn(Option<Vec<Who>>, Option<Lost>) + 'static,
    ) -> Self {
        Self(Rc::new(Inner {
            cli: PathBuf::from(&program).with_file_name("pw-cli"),
            program,
            changed: Box::new(changed),
            wanted: Cell::new(false),
            generation: Cell::new(0),
            process: RefCell::default(),
            logged: RefCell::default(),
            knocking: RefCell::default(),
            knock: RefCell::default(),
            no_knock: RefCell::default(),
            locked: Cell::new(false),
            answering: Cell::new(None),
            mute: Cell::new(0),
            why: Cell::new(Lost::NoAnswer),
            lost: Cell::new(None),
            silence: RefCell::default(),
            retry,
            patience: Cell::new(patience),
        }))
    }

    /// Starts reading the graph, if it is not being read.
    pub fn start(&self) {
        if !self.0.wanted.replace(true) {
            // out of sight before the stop: it still is, until a `pw-dump` answers
            if let Some(why) = self.0.lost.get() {
                (self.0.changed)(None, Some(why));
            }
            self.spawn();
        }
    }

    /// Stops reading it: the process ends, and the camera cannot be seen.
    pub fn stop(&self) {
        if self.0.wanted.replace(false) {
            self.0.generation.set(self.0.generation.get() + 1);
            if let Some(process) = self.0.process.borrow_mut().take() {
                process.force_exit();
            }
            // the next start is another watch for the log; `lost` stays, for the start to tell
            self.0.answering.set(None);
            self.0.mute.set(0);
            self.0.logged.take();
            self.heard();
            (self.0.changed)(None, None);
        }
    }

    /// The session is locked, or no longer: the graph is not knocked on while nobody can see the bar, and is
    /// at once when somebody can.
    pub fn lock(&self, locked: bool) {
        if self.0.locked.replace(locked) && !locked && self.0.answering.get().is_some() {
            self.knock();
        }
    }

    /// Nothing is heard of the camera from now on: that ends in [`Cameras::unanswered`] if it lasts for
    /// `patience`, unless it was so already.
    fn silence(&self, patience: Duration) {
        if self.0.silence.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(&self.0);
        let end = countdown(patience, move || {
            let Some(inner) = weak.upgrade() else { return };
            inner.silence.take();
            Cameras(inner).unanswered();
        });
        *self.0.silence.borrow_mut() = Some(end);
    }

    /// The patience is over: a `pw-dump` that runs is mute, and is ended for another to be tried.
    fn unanswered(&self) {
        // none runs: the last one ended or did not start, which is in the log, and the next is on its way
        if let Some(process) = self.0.process.take() {
            process.force_exit();
            // with no knock nothing was asked of it
            let reason = self.0.no_knock.take();
            self.heard();
            let generation = self.0.generation.get() + 1;
            self.0.generation.set(generation);
            let answered = self.0.answering.take().map(|since| since.elapsed());
            self.log(
                answered,
                &reason.unwrap_or_else(|| gettext("o pw-dump não respondeu")),
            );
            self.spawn_after(rest(self.0.retry, self.0.mute.get()), generation);
            self.0.mute.set(self.0.mute.get() + 1);
        }
        self.lose();
    }

    /// Something was heard, or is not waited for any more: the silence is over.
    fn heard(&self) {
        self.0.no_knock.take();
        for timer in [&self.0.silence, &self.0.knock] {
            if let Some(timer) = timer.take() {
                timer.remove();
            }
        }
        if let Some(knocking) = self.0.knocking.take() {
            knocking.force_exit();
        }
    }

    /// How long `pw-dump` may write nothing before it is knocked on: half of the patience while a camera is
    /// `in_use`, or was lost and is about to be seen again, and three times the patience otherwise.
    fn quiet(&self, in_use: bool) -> Duration {
        let patience = self.0.patience.get();
        match in_use || self.0.lost.get().is_some() {
            true => patience / 2,
            false => patience * 3,
        }
    }

    /// `pw-dump` wrote something: it is knocked on if it writes nothing more for a while.
    fn wrote(&self, in_use: bool) {
        self.heard();
        let weak = Rc::downgrade(&self.0);
        let knock = glib::timeout_add_local_once(self.quiet(in_use), move || {
            let Some(inner) = weak.upgrade() else { return };
            inner.knock.take();
            // the end of the lock knocks
            if !inner.locked.get() {
                Cameras(inner).knock();
            }
        });
        *self.0.knock.borrow_mut() = Some(knock);
    }

    /// Knocks on `pw-dump`, which has half of the patience to answer once `pw-cli` came and went: on a slow
    /// machine that takes long too. `pw-cli` has as long to do it, since with a PipeWire that hangs it never
    /// goes.
    fn knock(&self) {
        self.heard();
        let half = self.0.patience.get() / 2;
        self.silence(half);
        let flags = gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_SILENCE;
        let knocking = match start_tied(&[self.0.cli.as_os_str(), "info".as_ref(), "0".as_ref()], flags) {
            Ok(knocking) => knocking,
            Err(error) => {
                *self.0.no_knock.borrow_mut() = Some(error.message().to_owned());
                return;
            }
        };
        *self.0.knocking.borrow_mut() = Some(knocking.clone());
        let weak = Rc::downgrade(&self.0);
        glib::MainContext::default().spawn_local(async move {
            let _ = knocking.wait_future().await;
            let Some(inner) = weak.upgrade() else { return };
            // not one that was let go of, as when the answer came first
            if inner.knocking.borrow().as_ref() == Some(&knocking) {
                let source = Cameras(inner);
                source.heard();
                source.silence(half);
            }
        });
    }

    /// Tells that the camera cannot be seen, and why, if that is not what was last told.
    fn lose(&self) {
        let why = Some(self.0.why.get());
        if self.0.lost.replace(why) != why {
            (self.0.changed)(None, why);
        }
    }

    /// Whether the running `pw-dump` has gone on answering for as long as the patience.
    fn steady(&self) -> bool {
        (self.0.answering.get()).is_some_and(|since| since.elapsed() >= self.0.patience.get())
    }

    /// `pw-dump` answers: `cameras` are the programs on the camera.
    fn answered(&self, cameras: Vec<Who>) {
        // nobody on it: "cannot tell" stays while this one may be about to end as well
        if self.0.lost.get().is_none() || !cameras.is_empty() || self.steady() {
            self.0.lost.set(None);
            (self.0.changed)(Some(cameras), None);
        }
    }

    fn log(&self, answered: Option<Duration>, why: &str) {
        if let Some(line) = to_log(&self.0.logged, answered, why) {
            eprintln!("{line}");
        }
    }

    fn spawn(&self) {
        let generation = self.0.generation.get() + 1;
        self.0.generation.set(generation);
        let arguments = [self.0.program.as_os_str(), "-m".as_ref(), "-N".as_ref()];
        let flags = gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE;
        let process = match start_tied(&arguments, flags) {
            Ok(process) => process,
            Err(error) => return self.failed(generation, Lost::NoProgram, error.message()),
        };
        self.0.why.set(Lost::NoAnswer);
        // always there: it is asked for above
        let stdout = process.stdout_pipe().expect("the output of pw-dump");
        *self.0.process.borrow_mut() = Some(process);
        self.silence(self.0.patience.get());
        let weak = Rc::downgrade(&self.0);
        glib::MainContext::default().spawn_local(async move {
            let lines = gio::DataInputStream::new(&stdout);
            let (mut arrays, mut graph) = (Arrays::default(), Graph::default());
            let mut told = None;
            while let Ok(Some(line)) = lines.read_line_utf8_future(glib::Priority::DEFAULT).await {
                let Some(inner) = upgrade(&weak, generation) else {
                    return;
                };
                if let Some(array) = arrays.line(&line) {
                    if told.is_none() {
                        inner.0.answering.set(Some(Instant::now()));
                    }
                    if inner.steady() {
                        inner.0.mute.set(0);
                    }
                    graph.apply(&array);
                    let cameras = graph.cameras();
                    let in_use = !cameras.is_empty();
                    if told.as_ref() != Some(&cameras) || inner.0.lost.get().is_some() {
                        told = Some(cameras.clone());
                        inner.answered(cameras);
                    }
                    inner.wrote(in_use);
                }
            }
            // it ended, or cannot be read: not the same as nobody using the camera
            if let Some(inner) = upgrade(&weak, generation) {
                inner.failed(generation, Lost::NoAnswer, &gettext("o pw-dump terminou"));
            }
        });
    }

    /// `pw-dump` is not there or ended, as `why` says, and `reason` in the system's words: the camera
    /// cannot be seen until the next one answers.
    fn failed(&self, generation: u64, why: Lost, reason: &str) {
        if generation != self.0.generation.get() {
            return;
        }
        self.0.generation.set(generation + 1);
        if let Some(process) = self.0.process.borrow_mut().take() {
            process.force_exit();
        }
        let answered = self.0.answering.take().map(|since| since.elapsed());
        self.log(answered, reason);
        self.0.why.set(why);
        // the patience goes on through the ones that never answered
        if answered.is_some() || self.0.lost.get().is_some() {
            self.heard();
        }
        if self.0.lost.get().is_some() {
            self.lose();
        } else {
            self.silence(self.0.patience.get());
        }
        self.spawn_after(self.0.retry, generation + 1);
    }

    /// Starts the next `pw-dump` after `time`, if none was started nor the source stopped since
    /// `generation`.
    fn spawn_after(&self, time: Duration, generation: u64) {
        let weak = Rc::downgrade(&self.0);
        glib::timeout_add_local_once(time, move || {
            if let Some(inner) = upgrade(&weak, generation) {
                inner.spawn();
            }
        });
    }
}

/// Starts `arguments`, which the kernel ends if the Shell dies without ending it: a quiet `pw-dump` does
/// not notice that nobody reads it.
fn start_tied(arguments: &[&OsStr], flags: gio::SubprocessFlags) -> Result<gio::Subprocess, glib::Error> {
    let launcher = gio::SubprocessLauncher::new(flags);
    let shell = getpid();
    // between the fork and the exec: system calls only
    launcher.set_child_setup(move || {
        let _ = set_parent_process_death_signal(Some(Signal::KILL));
        // the Shell died before that
        if getppid() != Some(shell) {
            let _ = kill_process(getpid(), Signal::KILL);
        }
    });
    launcher.spawn(arguments)
}

/// What the log is told of a `pw-dump` that failed after it `answered` for so long, if it did: one line
/// for each change, however many tries follow. The same reason is news again only after a [`STEADY`]
/// one.
fn to_log(logged: &RefCell<Option<String>>, answered: Option<Duration>, why: &str) -> Option<String> {
    let before = logged.replace(Some(why.to_owned()));
    if before.as_deref() == Some(why) && answered.is_none_or(|time| time < STEADY) {
        return None;
    }
    // TRANSLATORS: {why} is the system's own words, or "o pw-dump terminou"
    Some(gettext("Koema Shell: não dá para ver quem usa a câmera: {why}").replace("{why}", why))
}

/// The source of `weak` if it still reads the graph the process of `generation` is of.
fn upgrade(weak: &Weak<Inner>, generation: u64) -> Option<Cameras> {
    let inner = weak.upgrade()?;
    (inner.wanted.get() && inner.generation.get() == generation).then_some(Cameras(inner))
}

#[cfg(test)]
#[path = "../../../tests/executable_file/mod.rs"]
mod executable_file;

#[cfg(test)]
mod tests {
    use super::*;

    /// Here, where the program is handed over, and not only in [`graph::program`]. Nothing is run.
    #[test]
    fn the_pw_dump_of_the_camera_is_the_systems() {
        let cameras = Cameras::new(|_, _| {}).0;
        assert_eq!(cameras.program, "/usr/bin/pw-dump");
        assert_eq!(cameras.cli.as_os_str(), "/usr/bin/pw-cli");
    }

    #[test]
    fn the_rest_after_a_mute_pw_dump_grows_and_stops_growing() {
        let rests = [0, 1, 2, 3, 4, u32::MAX].map(|mute| rest(RETRY, mute).as_secs());
        assert_eq!(rests, [5, 10, 20, 30, 30, 30]);
    }

    #[test]
    fn a_pw_dump_that_fails_is_logged_once_for_each_change() {
        let logged = RefCell::default();
        let line = to_log(&logged, None, "não está lá").unwrap();
        assert_eq!(
            line,
            "Koema Shell: não dá para ver quem usa a câmera: não está lá"
        );
        assert_eq!(to_log(&logged, None, "não está lá"), None, "the next tries");
        assert!(
            to_log(&logged, None, "o pw-dump terminou").is_some(),
            "another reason"
        );
        for _ in 0..3 {
            let brief = Some(Duration::from_secs(1));
            assert_eq!(
                to_log(&logged, brief, "o pw-dump terminou"),
                None,
                "it answers and dies"
            );
        }
        assert!(
            to_log(&logged, Some(STEADY), "o pw-dump terminou").is_some(),
            "it had come back"
        );
    }

    /// A source with a stand-in of `pw-dump`, and what it told, one word each.
    struct Watch {
        source: Cameras,
        words: Rc<RefCell<Vec<String>>>,
        dir: std::path::PathBuf,
    }

    impl Watch {
        /// Started, with a stand-in `script` (none: not there), tried again after 100 ms.
        fn new(name: &str, script: Option<&str>, patience: Duration) -> Self {
            let dir = crate::short_dir::base().join(format!("koema-camera-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let program = dir.join("pw-dump");
            if let Some(script) = script {
                executable_file::write_executable(
                    &program,
                    format!("#!/bin/sh\ncd '{}'\n{script}\n", dir.display()),
                );
            }
            let words = Rc::new(RefCell::new(Vec::new()));
            let sink = words.clone();
            let source = Cameras::with(
                program.into(),
                Duration::from_millis(100),
                patience,
                move |cameras, lost| {
                    sink.borrow_mut().push(match (cameras, lost) {
                        (Some(who), _) => format!("{} on it", who.len()),
                        (None, lost) => format!("{lost:?}"),
                    });
                },
            );
            source.start();
            Self { source, words, dir }
        }

        /// What was told once there are `count` words, however slow the machine, and some time more for
        /// one too many.
        fn told(&self, count: usize) -> Vec<String> {
            Self::turn(Duration::from_secs(30), || self.words.borrow().len() >= count);
            Self::turn(Duration::from_millis(500), || false);
            self.words.borrow().clone()
        }

        /// Turns the main loop until `done`, for `time` at most.
        fn turn(time: Duration, done: impl Fn() -> bool) {
            let end = Instant::now() + time;
            while Instant::now() < end && !done() {
                glib::MainContext::default().iteration(false);
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    impl Drop for Watch {
        fn drop(&mut self) {
            self.source.stop();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// One test: the timers are of the main context, which stays with one thread.
    #[test]
    fn the_camera_out_of_sight_is_told_with_its_reason_and_neither_flashes_nor_blinks() {
        const ANSWER: &str = "echo '['; echo ']'";
        // one that is waited for to end, and one no case gets to the end of
        let (brief, endless) = (Duration::from_secs(1), Duration::from_secs(3600));
        let context = glib::MainContext::default();
        let _ours = context.acquire().unwrap();
        a_pw_dump_that_hangs_after_its_answer_is_told_ended_and_tried_again();
        time_in_which_the_shell_does_not_run_is_not_waited();
        a_quiet_graph_is_knocked_on_often_only_with_a_camera_in_use_and_never_while_locked();
        a_knock_that_cannot_start_is_logged_as_that();
        the_rest_grows_with_ones_that_answer_once_and_hang();
        a_slow_knock_leaves_pw_dump_its_time_to_answer();

        let missing = Watch::new("missing", None, brief);
        assert_eq!(missing.told(1), ["Some(NoProgram)"]);
        // the last Widget goes and comes back: at once, not after another patience
        missing.source.stop();
        missing.source.start();
        assert_eq!(
            *missing.words.borrow(),
            ["Some(NoProgram)", "None", "Some(NoProgram)"]
        );

        assert_eq!(
            Watch::new("mute", Some("exec sleep 60"), brief).told(1),
            ["Some(NoAnswer)"]
        );
        let slow = format!("sleep 0.3; {ANSWER}; exec sleep 60");
        assert_eq!(Watch::new("slow", Some(&slow), endless).told(1), ["0 on it"]);
        // each one answers and ends: what was last known stands
        let flapping = Watch::new("flapping", Some(ANSWER), endless).told(3);
        assert!(
            flapping.len() > 2 && flapping.iter().all(|word| word == "0 on it"),
            "{flapping:?}"
        );
        // mute until that was told; then two that answer and end, and one that stays: gone once. Each step
        // waits for the one before, and the patience is endless while the two come and go
        let script = format!(
            "n=$(cat n 2>/dev/null || echo 0); echo $((n + 1)) > n\n\
             wait_for() {{ until [ -e $1 ]; do sleep 0.05; done; }}\n\
             case $n in 0) wait_for told ;; 1|2) {ANSWER} ;; *) wait_for stay; while :; do {ANSWER}; sleep 0.1; done ;; esac"
        );
        let back = Watch::new("back", Some(&script), brief);
        assert_eq!(back.told(1), ["Some(NoAnswer)"]);
        back.source.0.patience.set(endless);
        std::fs::write(back.dir.join("told"), "").unwrap();
        let started = || std::fs::read_to_string(back.dir.join("n")).unwrap_or_default();
        Watch::turn(Duration::from_secs(30), || started().trim() == "4");
        assert_eq!(started().trim(), "4");
        assert_eq!(
            *back.words.borrow(),
            ["Some(NoAnswer)"],
            "two answered, and ended"
        );
        back.source.0.patience.set(brief);
        std::fs::write(back.dir.join("stay"), "").unwrap();
        assert_eq!(back.told(2), ["Some(NoAnswer)", "0 on it"]);
    }

    /// The first answers and hangs, and those after it are mute until the test says so: each is ended,
    /// with one at most alive, and the camera is seen again with nobody asking.
    fn a_pw_dump_that_hangs_after_its_answer_is_told_ended_and_tried_again() {
        let script = "echo $$ >> pids\n\
             [ -e first ] || { touch first; echo '['; echo ']'; exec sleep 60; }\n\
             [ -e well ] || exec sleep 60\n\
             while :; do echo '['; echo ']'; sleep 0.1; done";
        let watch = Watch::new("hung", Some(script), Duration::from_secs(1));
        assert_eq!(watch.told(2), ["0 on it", "Some(NoAnswer)"]);
        let pids = || -> Vec<String> {
            let all = std::fs::read_to_string(watch.dir.join("pids")).unwrap_or_default();
            all.lines().map(str::to_owned).collect()
        };
        let alive = || {
            (pids().iter())
                .filter(|pid| std::path::Path::new(&format!("/proc/{pid}")).exists())
                .count()
        };
        Watch::turn(Duration::from_secs(30), || pids().len() >= 4);
        assert!(pids().len() >= 4, "the mute ones are tried again: {:?}", pids());
        assert!(alive() <= 1, "{} of {:?} live on", alive(), pids());
        std::fs::write(watch.dir.join("well"), "").unwrap();
        assert_eq!(watch.told(3), ["0 on it", "Some(NoAnswer)", "0 on it"]);
        watch.source.stop();
        Watch::turn(Duration::from_secs(10), || alive() == 0);
        assert_eq!(alive(), 0, "stopped");
    }

    /// A `pw-dump` that writes what is in `feed`, which starts with `graph`, and a `pw-cli` that writes a
    /// line to `knocks` and then runs `answer`.
    fn quiet(name: &str, graph: &str, answer: &str, patience: Duration) -> Watch {
        let dir = crate::short_dir::base().join(format!("koema-camera-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("feed"), format!("[\n{graph}\n]\n")).unwrap();
        executable_file::write_executable(
            dir.join("pw-cli"),
            format!("#!/bin/sh\ncd '{}'\necho >> knocks\n{answer}\n", dir.display()),
        );
        Watch::new(
            name,
            Some("exec tail -n +1 -F -s 0.05 feed 2>/dev/null"),
            patience,
        )
    }

    const ON_CAMERA: &str = r#"
        { "id": 1, "type": "PipeWire:Interface:Node", "info": { "props": { "media.class": "Video/Source", "media.role": "Camera" } } },
        { "id": 2, "type": "PipeWire:Interface:Node", "info": { "props": { "media.class": "Stream/Input/Video", "application.name": "A" } } },
        { "id": 3, "type": "PipeWire:Interface:Link", "info": { "output-node-id": 1, "input-node-id": 2, "state": "active" } }"#;
    const ANSWERED: &str = "printf '[\\n]\\n' >> feed";

    impl Watch {
        fn knocks(&self) -> usize {
            std::fs::read_to_string(self.dir.join("knocks")).map_or(0, |all| all.lines().count())
        }
    }

    /// The real times are half of the patience (5 s) with a camera in use, and three times it (30 s) with
    /// none: here 1 s and 6 s.
    fn a_quiet_graph_is_knocked_on_often_only_with_a_camera_in_use_and_never_while_locked() {
        let patience = Duration::from_secs(2);
        let seconds = Duration::from_secs;
        let busy = quiet("busy", ON_CAMERA, ANSWERED, patience);
        let since = Instant::now();
        Watch::turn(seconds(30), || busy.knocks() >= 3);
        assert!(
            busy.knocks() >= 3 && since.elapsed() < seconds(12),
            "in use: {:?}",
            since.elapsed()
        );
        // locked: not one more, after the one that may be on its way
        busy.source.lock(true);
        Watch::turn(seconds(1), || false);
        let before = busy.knocks();
        Watch::turn(seconds(8), || false);
        assert_eq!(busy.knocks(), before, "locked");
        // unlocked: at once, for what is on the bar may be old
        busy.source.lock(false);
        let since = Instant::now();
        Watch::turn(seconds(30), || busy.knocks() > before);
        assert!(
            busy.knocks() > before && since.elapsed() < seconds(4),
            "unlocked: {:?}",
            since.elapsed()
        );
        assert_eq!(*busy.words.borrow(), ["1 on it"]);
        drop(busy);

        let free = quiet("free", "", ANSWERED, patience);
        assert_eq!(free.told(1), ["0 on it"]);
        Watch::turn(seconds(4), || false);
        assert_eq!(free.knocks(), 0, "free: not so soon");
        Watch::turn(seconds(30), || free.knocks() > 0);
        assert_eq!(free.knocks(), 1, "free");
        Watch::turn(seconds(3), || false);
        assert_eq!(*free.words.borrow(), ["0 on it"]);
    }

    /// The system's own words for the program that is not there, and not that `pw-dump` is mute.
    fn a_knock_that_cannot_start_is_logged_as_that() {
        let watch = quiet("no-cli", "", ANSWERED, Duration::from_secs(1));
        std::fs::remove_file(watch.dir.join("pw-cli")).unwrap();
        assert_eq!(watch.told(2), ["0 on it", "Some(NoAnswer)"]);
        let logged = watch.source.0.logged.borrow().clone().unwrap_or_default();
        assert!(logged.contains("pw-cli"), "{logged}");
    }

    fn the_rest_grows_with_ones_that_answer_once_and_hang() {
        let script = "echo >> starts; echo '['; echo ']'; exec sleep 60";
        let watch = Watch::new("once", Some(script), Duration::from_secs(1));
        let starts =
            || std::fs::read_to_string(watch.dir.join("starts")).map_or(0, |all| all.lines().count());
        Watch::turn(Duration::from_secs(60), || starts() >= 4);
        assert!(starts() >= 4);
        assert_eq!(
            watch.source.0.mute.get(),
            3,
            "ended for being mute, one after the other"
        );
    }

    /// A machine that is slow to start programs: the knock takes most of the time there is, and `pw-dump`
    /// as long again. It is well, and is not ended.
    fn a_slow_knock_leaves_pw_dump_its_time_to_answer() {
        let answer = "sleep 1.4; (sleep 1.2; printf '[\\n]\\n' >> feed) >/dev/null 2>&1 &";
        let watch = quiet("slow-knock", ON_CAMERA, answer, Duration::from_secs(4));
        Watch::turn(Duration::from_secs(12), || false);
        assert!(watch.knocks() >= 2);
        assert_eq!(*watch.words.borrow(), ["1 on it"]);
    }

    /// The Shell is held for longer than the whole wait: what it waits for has most of it still.
    fn time_in_which_the_shell_does_not_run_is_not_waited() {
        let ended = Rc::new(Cell::new(false));
        let end = ended.clone();
        countdown(Duration::from_millis(1000), move || end.set(true));
        std::thread::sleep(Duration::from_millis(1500));
        Watch::turn(Duration::from_millis(300), || ended.get());
        assert!(!ended.get());
        Watch::turn(Duration::from_secs(30), || ended.get());
        assert!(ended.get());
    }
}

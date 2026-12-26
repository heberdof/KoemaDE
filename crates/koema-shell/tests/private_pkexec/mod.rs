//! A stand-in `pkexec`, put first in the `PATH` of the program under test: it notes what it was
//! asked and ends as the test wants. No test runs the machine's own.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};

#[path = "../executable_file/mod.rs"]
mod executable_file;

/// What becomes of the fetch.
pub enum Fetch {
    /// Runs this and ends well.
    Ends(Box<dyn Fn() + Send>),
    /// Runs this and ends with an error.
    Fails(Box<dyn Fn() + Send>),
    /// Never ends.
    Hangs,
    /// Ends with an error at once, as when polkit says no.
    Refused,
}

pub struct Pkexec {
    notes: PathBuf,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

/// The `PATH` that finds the stand-in of the folder `bin` first.
pub fn path(bin: &Path) -> String {
    format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default())
}

/// One that refuses in the folder `bin`, unless the test put its own there.
pub fn install(bin: &Path) {
    if !bin.join("pkexec").exists() {
        std::fs::create_dir_all(bin).unwrap();
        executable_file::write_executable(bin.join("pkexec"), "#!/bin/sh\nexit 126\n");
    }
}

impl Pkexec {
    pub fn start(bin: &Path, fetch: Fetch) -> Self {
        let notes = bin.join("pkexec-notes");
        std::fs::create_dir_all(&notes).unwrap();
        // a test that is over leaves none waiting: ten seconds at most
        let wait = r#"n=0; while [ ! -e "$D/done.$$" ] && [ $n -lt 500 ]; do sleep 0.02; n=$((n + 1)); done"#;
        let (end, run) = match fetch {
            Fetch::Ends(run) => (format!("{wait}\nexit 0"), Some(run)),
            Fetch::Fails(run) => (format!("{wait}\nexit 1"), Some(run)),
            Fetch::Hangs => ("exec sleep 30".to_owned(), None),
            Fetch::Refused => ("exit 126".to_owned(), None),
        };
        let note = r#"printf '%s\n' "$@" > "$D/new.$$"; mv "$D/new.$$" "$D/asked.$$""#;
        let script = format!("#!/bin/sh\nD='{}'\n{note}\n{end}\n", notes.display());
        executable_file::write_executable(bin.join("pkexec"), script);
        let stop = Arc::new(AtomicBool::new(false));
        let thread = run.map(|run| {
            let (stop, notes) = (stop.clone(), notes.clone());
            std::thread::spawn(move || {
                let mut seen = BTreeSet::new();
                while !stop.load(Ordering::SeqCst) {
                    for asked in asked_files(&notes) {
                        if seen.insert(asked.clone()) {
                            run();
                            std::fs::write(asked.with_file_name(format!("done.{}", process(&asked))), "").unwrap();
                        }
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            })
        });
        Self { notes, stop, thread }
    }

    /// The arguments of each call.
    pub fn asked(&self) -> Vec<Vec<String>> {
        asked_files(&self.notes)
            .iter()
            .map(|file| std::fs::read_to_string(file).unwrap().lines().map(str::to_owned).collect())
            .collect()
    }
}

impl Drop for Pkexec {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn process(asked: &Path) -> &str {
    asked.extension().unwrap().to_str().unwrap()
}

fn asked_files(notes: &Path) -> Vec<PathBuf> {
    let Ok(files) = std::fs::read_dir(notes) else { return Vec::new() };
    files.flatten().map(|file| file.path()).filter(|file| file.file_stem().is_some_and(|name| name == "asked")).collect()
}

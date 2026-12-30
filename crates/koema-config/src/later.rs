//! The changes of a program that does not wait for the disk: a save waits for it, seconds on a busy
//! one, and the window of the Painel de Configurações must not wait with it. They are made one at a
//! time, in order, in a thread the program gives; until then, everything it reads through this crate
//! has them already. What waits is the change, not the file it gives, so that one made by another
//! program meanwhile stays.

use std::{
    collections::VecDeque,
    ffi::CString,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

use crate::{FileError, disk_text, refused, write};

/// Gives the file's text changed, or `None` when there is nothing to change.
type Change = dyn Fn(&str) -> Result<Option<String>, FileError> + Send + Sync;

struct Waiting {
    number: u64,
    file: PathBuf,
    change: Arc<Change>,
    /// The file with it, from just before it is put in place: a reader that finds this on disk does
    /// not make the change again.
    made: Option<String>,
}

static WAITING: Mutex<VecDeque<Waiting>> = Mutex::new(VecDeque::new());
static ASK: OnceLock<fn()> = OnceLock::new();
/// How many have waited.
static CHANGES: AtomicU64 = AtomicU64::new(0);

/// How it went with a change that waited.
pub struct Written {
    /// Its number (see [`changes`]) and, when it was refused, those of the ones dropped with it.
    pub changes: Vec<u64>,
    pub result: Result<(), FileError>,
}

/// The number of the last change that was made to wait: they are counted from 1.
pub fn changes() -> u64 {
    CHANGES.load(Ordering::Relaxed)
}

fn waiting() -> MutexGuard<'static, VecDeque<Waiting>> {
    WAITING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// From now on this program's changes wait: `ask` is called at each, and has [`write_next`] called,
/// out of the thread that draws, while there is [`anything_to_write`].
pub fn write_later(ask: fn()) {
    let _ = ASK.set(ask);
}

pub fn anything_to_write() -> bool {
    !waiting().is_empty()
}

/// The names of the files whose changes wait, each once, in the order they are to be written.
pub fn files_to_write() -> Vec<String> {
    let mut names = Vec::new();
    for change in waiting().iter() {
        let name = change.file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// Makes the change that waits first, which waits no more even if it is refused; those after it in the
/// same file were chosen on what it would leave, so they are dropped with it. Called in two threads, the
/// second waits for the first: both would make the same change, and take two off.
pub fn write_next() -> Written {
    static WRITING: Mutex<()> = Mutex::new(());
    let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    let first = waiting()
        .front()
        .map(|first| (first.file.clone(), first.change.clone()));
    let Some((file, change)) = first else {
        return Written {
            changes: Vec::new(),
            result: Ok(()),
        };
    };
    let result = disk_text(&file)
        .and_then(|text| change(&text.unwrap_or_default()))
        .and_then(|new| {
            let Some(new) = new else { return Ok(()) };
            if let Some(first) = waiting().front_mut() {
                first.made = Some(new.clone());
            }
            write(&file, &new)
        });
    let mut waiting = waiting();
    let mut changes: Vec<u64> = waiting
        .pop_front()
        .map(|first| first.number)
        .into_iter()
        .collect();
    if result.is_err() {
        waiting.retain(|change| {
            let dropped = change.file == file;
            if dropped {
                changes.push(change.number);
            }
            !dropped
        });
    }
    Written { changes, result }
}

/// `file` as this program is to see it: as it is on disk, with the changes that wait.
pub(crate) fn text(file: &Path) -> Result<Option<String>, FileError> {
    match ASK.get() {
        Some(_) => with(&waiting(), file),
        None => disk_text(file),
    }
}

fn with(waiting: &VecDeque<Waiting>, file: &Path) -> Result<Option<String>, FileError> {
    let mut text = disk_text(file)?;
    if waiting.is_empty() {
        return Ok(text);
    }
    let file = linked(file);
    for change in waiting.iter().filter(|change| change.file == file) {
        if change.made.is_some() && change.made == text {
            continue;
        }
        // refused, the file changed by hand meanwhile: it will not be made
        if let Ok(Some(new)) = (change.change)(text.as_deref().unwrap_or_default()) {
            text = Some(new);
        }
    }
    Ok(text)
}

/// A linked file stays linked: the file it points to is the one written. One not made yet has the
/// name it will have then.
fn linked(file: &Path) -> PathBuf {
    let new = || {
        Some(
            std::fs::canonicalize(file.parent()?)
                .ok()?
                .join(file.file_name()?),
        )
    };
    (std::fs::canonicalize(file).ok())
        .or_else(new)
        .unwrap_or_else(|| file.to_owned())
}

/// Makes `change` in `file`, now or, after [`write_later`], when its turn comes; its error, now.
pub(crate) fn change(
    file: &Path,
    change: impl Fn(&str) -> Result<Option<String>, FileError> + Send + Sync + 'static,
) -> Result<(), FileError> {
    let file = linked(file);
    let Some(ask) = ASK.get() else {
        // held from the reading to the writing: of two threads changing the same file, none writes
        // over what the other did
        static CHANGING: Mutex<()> = Mutex::new(());
        let _one = CHANGING.lock().unwrap_or_else(PoisonError::into_inner);
        return match change(&disk_text(&file)?.unwrap_or_default())? {
            Some(new) => write(&file, &new),
            None => Ok(()),
        };
    };
    let mut waiting = waiting();
    if change(&with(&waiting, &file)?.unwrap_or_default())?.is_none() {
        return Ok(());
    }
    can_write(&file)?;
    waiting.push_back(Waiting {
        number: CHANGES.fetch_add(1, Ordering::Relaxed) + 1,
        // its folder is there now
        file: linked(&file),
        change: Arc::new(change),
        made: None,
    });
    drop(waiting);
    ask();
    Ok(())
}

/// Whether the folder of `file` takes one, told while whoever asked can still show why; a full disk is
/// only known when it is written.
fn can_write(file: &Path) -> Result<(), FileError> {
    const W_OK: i32 = 2;
    let folder = file.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(folder)
        .and_then(|()| {
            let path = CString::new(folder.as_os_str().as_bytes())?;
            // SAFETY: a NUL-ended path, alive through the call
            match unsafe { glib::ffi::g_access(path.as_ptr(), W_OK) } {
                0 => Ok(()),
                _ => Err(std::io::Error::last_os_error()),
            }
        })
        .map_err(|error| refused(file, &error))
}

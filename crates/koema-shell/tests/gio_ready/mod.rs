//! For every test server of the workspace that a GIO or libsoup client asks: see [`set_gio_up`].

use std::{
    sync::{LazyLock, mpsc},
    thread,
    time::Duration,
};

/// GIO's files set up before anyone asks the network, once for the whole program. GIO's first request holds
/// the lock of its modules while its proxy settings ask for a file; a first file in another thread, at that
/// moment, holds the files and waits for that lock: neither ever ends. With the files set up there is
/// nothing left for the request to wait for.
///
/// A program with a window has them set up by GTK, before it has a second thread.
pub fn set_gio_up() {
    const LIMIT: Duration = Duration::from_secs(60);
    static UP: LazyLock<bool> = LazyLock::new(|| {
        let (up, done) = mpsc::channel();
        thread::spawn(move || {
            gio::File::for_path("/");
            let _ = up.send(());
        });
        done.recv_timeout(LIMIT).is_ok()
    });
    assert!(*UP, "GIO did not set up its files in {LIMIT:?}: something asked the network before `set_gio_up`");
}

//! `println!` and `eprintln!` that never panic: std's do when the write fails, and both outputs of a
//! session can be dead (the terminal hung up, no journal). A panic while unwinding from another,
//! or inside a GTK callback, aborts the program. Declared first in each crate root of the session's
//! programs, so they stand for std's everywhere after.

#[allow(unused_macros)] // not every root prints to stdout
macro_rules! println {
    ($($said:tt)*) => {{
        use ::std::io::Write as _;
        let _ = ::std::writeln!(::std::io::stdout(), $($said)*);
    }};
}

macro_rules! eprintln {
    ($($said:tt)*) => {{
        use ::std::io::Write as _;
        let _ = ::std::writeln!(::std::io::stderr(), $($said)*);
    }};
}

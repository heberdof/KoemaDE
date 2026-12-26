//! Both outputs dead (every write to `/dev/full` fails). A configuration that cannot be read is
//! said from GTK's `activate`, a callback: a panic there cannot unwind and aborts the shell.

use super::*;

#[test]
fn a_shell_that_cannot_write_still_puts_up_its_bar() {
    let runtime_dir = runtime_dir("sem-saida");
    std::fs::write(runtime_dir.join("config/koema/shell.toml"), "[").unwrap();
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", (1920, 1080));
    let command = [
        "sh",
        "-c",
        "exec \"$0\" >/dev/full 2>/dev/full",
        env!("CARGO_BIN_EXE_koema-shell"),
    ];
    let mut shell = started_as_the_shell(&runtime_dir, Some("cairo"), None, None, &command);
    koema_comp.run_until(&mut shell, "the bar", |k, s| {
        k.bars(s).into_iter().collect::<Option<Vec<_>>>()
    });
}

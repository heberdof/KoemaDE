//! The changes of a program that does not wait for the disk, as the Painel de Configurações: what it
//! reads has them at once, and the files in the end. In a test program of its own, as from
//! `write_later` on they are the whole program's; so its tests go one at a time.

use std::{
    path::PathBuf,
    sync::{Mutex, MutexGuard, PoisonError},
};

use koema_config::{
    anything_to_write, island,
    koema_comp::{RuleChange, change_rules},
    read_text, set,
    toml_edit::value,
    write_later, write_next,
};

fn start(name: &str) -> (MutexGuard<'static, ()>, PathBuf) {
    static ONE: Mutex<()> = Mutex::new(());
    let one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("later-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_later(|| {});
    (one, dir)
}

fn write_all() {
    while anything_to_write() {
        write_next().result.unwrap();
    }
}

const RULES: &str = "[[tiling.rules]]\napp_id = \"a\"\nfloat = true\n\n[[tiling.rules]]\napp_id = \"b\"\n\
                     float = true\n\n[[tiling.rules]]\napp_id = \"c\"\nfloat = true\n";

/// Two rules taken out by their place in the list, the second as the list is after the first.
#[test]
fn what_waits_is_read_at_once_and_written_in_order() {
    let (_one, dir) = start("order");
    let file = dir.join("koema-comp.toml");
    std::fs::write(&file, RULES).unwrap();
    change_rules(&file, RuleChange::Remove(0)).unwrap();
    change_rules(&file, RuleChange::Remove(0)).unwrap();
    let left = |text: &str| ["\"a\"", "\"b\"", "\"c\""].map(|rule| text.contains(rule));
    assert_eq!(left(&read_text(&file).unwrap().unwrap()), [false, false, true]);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), RULES, "the disk waits");
    write_next().result.unwrap();
    assert_eq!(
        left(&std::fs::read_to_string(&file).unwrap()),
        [false, true, true]
    );
    assert_eq!(left(&read_text(&file).unwrap().unwrap()), [false, false, true]);
    write_all();
    assert_eq!(
        left(&std::fs::read_to_string(&file).unwrap()),
        [false, false, true]
    );
    // no rule at that place any more: told at once
    assert!(change_rules(&file, RuleChange::Remove(1)).is_err());
    assert!(!anything_to_write());
}

/// Another program's change made while one waits stays.
#[test]
fn what_another_program_writes_meanwhile_stays() {
    let (_one, dir) = start("another");
    let file = dir.join("shell.toml");
    set(&file, &["mine"], Some(value(1))).unwrap();
    std::fs::write(&file, "# by hand\ntheirs = 2\n").unwrap();
    let both = "# by hand\ntheirs = 2\nmine = 1\n";
    assert_eq!(read_text(&file).unwrap().unwrap(), both);
    write_all();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), both);
}

/// The file made only now, in a folder reached through a link: it is the same file before and after.
#[test]
fn a_new_file_in_a_linked_folder_is_one_file() {
    let (_one, dir) = start("linked");
    std::fs::create_dir(dir.join("real")).unwrap();
    std::os::unix::fs::symlink(dir.join("real"), dir.join("link")).unwrap();
    let file = dir.join("link/koema/shell.toml");
    set(&file, &["mine"], Some(value(1))).unwrap();
    std::fs::write(&file, "theirs = 2\n").unwrap();
    assert_eq!(read_text(&file).unwrap().unwrap(), "theirs = 2\nmine = 1\n");
    write_all();
}

/// The Ilha put back to its default and changed at once: the change is made on the default one.
#[test]
fn the_ilha_goes_by_the_same_line_as_the_rest() {
    let (_one, dir) = start("ilha");
    let file = dir.join("island.toml");
    let bars = |names: &[&str]| {
        names
            .iter()
            .map(|name| island::Bar::new(name))
            .collect::<Vec<_>>()
    };
    std::fs::write(&file, "[[bar]]\nname = \"old\"\n").unwrap();
    set(&file, &["bar"], None).unwrap();
    island::set_bars(&file, &bars(&["one"])).unwrap();
    island::rename_bar(&file, "one", "two").unwrap();
    // refused at once, as when nothing waits
    assert!(island::rename_bar(&file, "one", "three").is_err());
    write_all();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("\"two\"") && !text.contains("\"old\"") && !text.contains("\"one\""),
        "{text}"
    );
}

/// Read at any moment of the writing, each change is there once: a rule taken out twice would take
/// another with it.
#[test]
fn read_while_it_is_written_each_change_counts_once() {
    let (_one, dir) = start("race");
    let file = dir.join("koema-comp.toml");
    let rules: String = (0..40)
        .map(|i| format!("[[tiling.rules]]\napp_id = \"r{i}\"\nfloat = true\n\n"))
        .collect();
    std::fs::write(&file, rules).unwrap();
    let done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(std::sync::atomic::Ordering::Relaxed) || anything_to_write() {
                write_next().result.unwrap();
            }
        });
        for left in (0..40).rev() {
            change_rules(&file, RuleChange::Remove(0)).unwrap();
            for _ in 0..20 {
                let text = read_text(&file).unwrap().unwrap_or_default();
                let seen = text.matches("[[tiling.rules]]").count();
                if seen != left {
                    done.store(true, std::sync::atomic::Ordering::Relaxed);
                    panic!("{seen} rules and not {left}");
                }
            }
        }
        done.store(true, std::sync::atomic::Ordering::Relaxed);
    });
}

/// A folder that takes no file is told at once, for the page to say why.
#[test]
fn a_folder_that_cannot_be_written_is_told_at_once() {
    use std::os::unix::fs::PermissionsExt;
    let (_one, dir) = start("refused");
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).unwrap();
    // root writes anywhere
    if std::fs::write(dir.join("probe"), "").is_ok() {
        return;
    }
    let file = dir.join("shell.toml");
    let error = set(&file, &["mine"], Some(value(1))).unwrap_err();
    let said = "Não foi possível gravar: a pasta das configurações está protegida contra gravação.";
    assert_eq!(error.reason, said);
    assert!(!anything_to_write());
    assert_eq!(read_text(&file).unwrap(), None);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
}

/// A file only its owner reads stays so when it is saved, and a new one is as any other. What a save cut
/// short left beside it is written over.
#[test]
fn a_file_keeps_who_may_read_it() {
    use std::os::unix::fs::PermissionsExt;
    let (_one, dir) = start("mode");
    let mode = |file: &std::path::Path| file.metadata().unwrap().permissions().mode() & 0o777;
    let (file, any) = (dir.join("shell.toml"), dir.join("any"));
    std::fs::write(&any, "").unwrap();
    std::fs::write(dir.join("shell.toml.new"), "left by a save cut short, and longer").unwrap();
    set(&file, &["mine"], Some(value(1))).unwrap();
    write_all();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine = 1\n");
    assert_eq!(mode(&file), mode(&any));
    for kept in [0o600, 0o664] {
        std::fs::set_permissions(&file, PermissionsExt::from_mode(kept)).unwrap();
        set(&file, &["mine"], Some(value(kept as i64))).unwrap();
        write_all();
        assert_eq!(mode(&file), kept);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), format!("mine = {kept}\n"));
    }
}

/// The next save of `file` finds the disk full.
fn fill_the_disk(file: &std::path::Path) {
    let new = file.with_file_name(format!("{}.new", file.file_name().unwrap().display()));
    std::os::unix::fs::symlink("/dev/full", new).unwrap();
}

#[test]
fn a_full_disk_leaves_the_file_as_it_was_and_the_change_is_not_read_any_more() {
    let (_one, dir) = start("full");
    let file = dir.join("koema-comp.toml");
    std::fs::write(&file, RULES).unwrap();
    fill_the_disk(&file);
    change_rules(&file, RuleChange::Remove(0)).unwrap();
    assert!(!read_text(&file).unwrap().unwrap().contains("\"a\""));
    let error = write_next().result.unwrap_err();
    assert!(error.reason.contains("o disco está cheio"), "{error}");
    assert!(!anything_to_write());
    assert_eq!(read_text(&file).unwrap().unwrap(), RULES);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), RULES);
    // room again: the next one is saved
    change_rules(&file, RuleChange::Remove(0)).unwrap();
    write_all();
    assert!(!std::fs::read_to_string(&file).unwrap().contains("\"a\""));
}

/// The second of three refused: the third was chosen on what the second would leave, and would take
/// out another rule. Another file's change goes on.
#[test]
fn a_change_refused_takes_with_it_those_made_after_it_in_the_same_file() {
    let (_one, dir) = start("middle");
    let (file, other) = (dir.join("koema-comp.toml"), dir.join("shell.toml"));
    std::fs::write(&file, RULES).unwrap();
    change_rules(&file, RuleChange::Remove(2)).unwrap(); // c
    change_rules(&file, RuleChange::Remove(0)).unwrap(); // a
    change_rules(&file, RuleChange::Remove(0)).unwrap(); // b
    set(&other, &["theme"], Some(value("Koema Claro"))).unwrap();
    write_next().result.unwrap();
    fill_the_disk(&file);
    write_next().result.unwrap_err();
    write_all();
    let left = std::fs::read_to_string(&file).unwrap();
    assert_eq!(
        ["\"a\"", "\"b\"", "\"c\""].map(|rule| left.contains(rule)),
        [true, true, false],
        "{left}"
    );
    assert_eq!(read_text(&file).unwrap().unwrap(), left);
    assert!(std::fs::read_to_string(&other).unwrap().contains("Koema Claro"));
}

/// The Painel as the session ends writes what waits while its other thread is still at it.
#[test]
fn two_threads_writing_lose_none_and_make_none_twice() {
    let (_one, dir) = start("two");
    let file = dir.join("koema-comp.toml");
    for number in 0..60_i64 {
        set(&file, &["a", &format!("k{number}")], Some(value(number))).unwrap();
    }
    let made = std::thread::scope(|scope| {
        let writers = [(); 2].map(|_| {
            scope.spawn(|| {
                let mut made = 0;
                while anything_to_write() {
                    made += write_next().changes.len();
                }
                made
            })
        });
        writers.map(|writer| writer.join().unwrap())
    });
    assert_eq!(made[0] + made[1], 60);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!((0..60_i64).all(|number| text.contains(&format!("k{number} = {number}\n"))), "{text}");
}

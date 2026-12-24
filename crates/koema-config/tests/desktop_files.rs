//! The `.desktop` files that ship, and the file that says what greetd starts, name the programs of the KoemaDE and of the KoemaOS by their full
//! path: the Menu Iniciar looks for a bare name in the `PATH`, where another program with it could be
//! put first, and the Painel asks for passwords; greetd reads the person's `~/.profile` before. The entries the Loja writes for the AppImages have
//! their own test, beside what writes them.

use std::path::Path;

/// The words of `text`'s `Exec` and `TryExec` (`command` for greetd) that are a program of ours with no full path.
fn bare(text: &str) -> Vec<&str> {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .filter(|(key, _)| ["Exec", "TryExec", "command"].contains(&key.trim()))
        .flat_map(|(_, command)| command.split_whitespace())
        .map(|word| word.trim_matches('"'))
        .filter(|word| word.starts_with("koema"))
        .collect()
}

#[test]
fn the_desktop_files_name_our_programs_by_their_full_path() {
    assert_eq!(
        bare("Name=koema\nTryExec=koema-loja\nExec=foot -e \"koema-painel\" %U"),
        ["koema-loja", "koema-painel"]
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // the public repositories have only some of these folders
    let mut folders: Vec<_> = ["crates", "packaging", "iso"].map(|name| root.join(name)).into();
    let mut read = 0;
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|extension| extension == "desktop")
                || path.ends_with("greetd-koemaos.toml")
            {
                let text = std::fs::read_to_string(&path).unwrap();
                assert_eq!(bare(&text), Vec::<&str>::new(), "{}", path.display());
                read += 1;
            }
        }
    }
    assert!(read >= 2, "the Painel's and the Loja's at least");
}

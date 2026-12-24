//! The path in a file's error phrase: the home folder as `~`, the rest as it is.

use std::path::{Path, PathBuf};

use koema_config::{FileError, shown_path_in};

const HOME: &str = "/home/maria";

fn shown(path: &str) -> String {
    shown_path_in(Path::new(path), Some(Path::new(HOME)))
}

#[test]
fn a_path_inside_home_shows_the_home_as_a_tilde() {
    assert_eq!(shown("/home/maria/.config/koema/island.toml"), "~/.config/koema/island.toml");
    assert_eq!(shown("/home/maria"), "~");
}

#[test]
fn a_path_outside_home_is_shown_whole() {
    assert_eq!(shown("/etc/koema/island.toml"), "/etc/koema/island.toml");
}

#[test]
fn a_home_that_is_a_prefix_of_another_folders_name_is_not_home() {
    assert_eq!(shown("/home/maria2/.config/koema/a.toml"), "/home/maria2/.config/koema/a.toml");
}

#[test]
fn no_home_or_a_home_that_is_the_root_changes_nothing() {
    assert_eq!(shown_path_in(Path::new("/home/maria/a.toml"), None), "/home/maria/a.toml");
    assert_eq!(shown_path_in(Path::new("/etc/a.toml"), Some(Path::new("/"))), "/etc/a.toml");
}

#[test]
fn the_error_says_the_same_with_the_full_path_for_the_logs() {
    let error = FileError {
        file: PathBuf::from(format!("{HOME}/.config/koema/island.toml")),
        line: Some(1),
        reason: "expected a key".to_owned(),
    };
    assert_eq!(error.to_string(), "/home/maria/.config/koema/island.toml:1: expected a key");
}

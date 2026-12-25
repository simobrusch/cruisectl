use std::fs;
use std::os::unix::fs::symlink;

use tempfile::TempDir;

use super::*;

const STRICT: &str = "[loop]\nagents = 1\nhours = 1\ndollars = 2\n";

fn read(folder: &TempDir, were_there: bool) -> ReadSettings {
    let file = folder.path().join("work.toml");
    settings_in(file, " --profile work".into(), were_there)
}

fn assert_gone(result: Result<Config, String>) {
    let why = result.expect_err("they are gone");
    assert!(why.contains("work.toml is gone"), "{why}");
    assert!(
        why.ends_with("run: cruisectl setup --profile work"),
        "{why}"
    );
}

#[test]
fn a_user_without_settings_has_the_usual_ones() {
    let folder = TempDir::new().expect("temp dir");
    assert_eq!(read(&folder, false)(), Ok(Config::default()));
}

/// The usual limits are looser than those of the user can be.
#[test]
fn settings_that_were_there_once_are_never_taken_for_none() {
    let folder = TempDir::new().expect("temp dir");
    let file = folder.path().join("work.toml");
    fs::write(&file, STRICT).expect("write");
    let read = read(&folder, false);
    assert_eq!(read().expect("loads").of_loop.agents, 1);

    fs::remove_file(&file).expect("remove");
    assert_gone(read());

    fs::write(&file, STRICT).expect("write");
    assert_eq!(read().expect("loads").of_loop.agents, 1);
}

/// They were there when the works began.
#[test]
fn with_open_works_missing_settings_are_never_taken_for_none() {
    let folder = TempDir::new().expect("temp dir");
    assert_gone(read(&folder, true)());
}

/// As with a disk that isn't there for now.
#[test]
fn a_link_that_leads_nowhere_is_no_missing_file() {
    let folder = TempDir::new().expect("temp dir");
    let file = folder.path().join("work.toml");
    symlink(folder.path().join("disk/work.toml"), &file).expect("link");
    let why = read(&folder, false)().expect_err("it leads nowhere");
    assert!(why.starts_with("Could not read "), "{why}");
}

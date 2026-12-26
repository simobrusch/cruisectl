use std::path::PathBuf;

use crate::config::Config;
use crate::config::tests::{home, one, problems, repo};

/// Relative to the home folder, as far as they are in it.
fn tools(rest: &str) -> Vec<PathBuf> {
    let home = home();
    let config = Config::parse(&repo(rest), Some(home.path())).expect("should load");
    let tools = config.repos[0].tools.iter();
    let short = |path: &PathBuf| path.strip_prefix(home.path()).unwrap_or(path).into();
    tools.map(short).collect()
}

#[test]
fn folders_with_programs_can_be_named() {
    assert!(tools("").is_empty());
    let named = tools(
        "tools = [\"~/.cargo/bin\", \"~/.rustup/\", \"/opt/node//bin\", \"~/.config/nvm/versions\"]",
    );
    let expected = [
        ".cargo/bin",
        ".rustup",
        "/opt/node/bin",
        ".config/nvm/versions",
    ];
    assert_eq!(named, expected.map(PathBuf::from));
}

#[test]
fn a_folder_that_is_no_full_path_is_explained() {
    for wrong in [
        "",
        "cargo/bin",
        "./bin",
        "~sam/bin",
        "~/../sam/bin",
        "/opt/../etc",
    ] {
        let found = problems(&repo(&format!("tools = [\"{wrong}\"]")));
        let message =
            format!("\"{wrong}\" is not the full path of a folder. Write it like ~/.cargo/bin.");
        assert_eq!(found, one(3, &message));
    }
}

#[test]
fn a_folder_with_logins_is_refused() {
    for wrong in [
        "~",
        "~/",
        "~/.cargo",
        "~/.config",
        "~/.config/gh",
        "~/.local/share",
        "~/.ssh",
        "~/.ssh/keys/old",
        "~/.claude",
        "~/.aws/cli",
    ] {
        let found = problems(&repo(&format!("tools = [\"{wrong}\"]")));
        let message = format!(
            "\"{wrong}\" can hold logins or other secrets, and agents could read them. Name only \
             the folder with the programs, like ~/.cargo/bin."
        );
        assert_eq!(found, one(3, &message));
    }
}

#[test]
fn a_folder_of_the_system_is_refused() {
    for wrong in [
        "/",
        "/home",
        "/etc",
        "/etc/ssl",
        "/proc/1",
        "/run/user",
        "/var/lib",
        "/root",
    ] {
        let found = problems(&repo(&format!("tools = [\"{wrong}\"]")));
        let message = format!(
            "\"{wrong}\" belongs to the system, and agents can't get it. Name only the folder \
             with the programs, like ~/.cargo/bin."
        );
        assert_eq!(found, one(3, &message));
    }
}

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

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
        "tools = [\"~/.cargo/bin\", \"~/.rustup/\", \"/opt/node//bin\", \"~/.config/nvm/versions\", \
         \"~/.composer/vendor/bin\", \"~/.config/composer/vendor/bin\"]",
    );
    let expected = [
        ".cargo/bin",
        ".rustup",
        "/opt/node/bin",
        ".config/nvm/versions",
        ".composer/vendor/bin",
        ".config/composer/vendor/bin",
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
        "~/.composer",
        "~/.composer/auth.json",
        "~/.config/composer",
        "~/.config/chromium",
        "~/.config/containers",
        "~/.config/github-copilot",
        "~/.config/glab-cli",
        "~/.config/google-chrome",
        "~/.config/pip",
        "~/.config/rclone",
        "~/.oci",
        "~/.thunderbird",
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

/// A home folder with these folders in it, and a link that leads to it.
fn home_behind_a_link(folders: &[&str]) -> (tempfile::TempDir, tempfile::TempDir, PathBuf) {
    let (real, outer) = (home(), home());
    for folder in folders {
        fs::create_dir_all(real.path().join(folder)).expect("folder");
    }
    let link = outer.path().join("alex");
    symlink(real.path(), &link).expect("link");
    (real, outer, link)
}

/// Why the settings refuse it.
fn refusal(tool: &Path, home: &Path) -> Option<String> {
    let text = repo(&format!("tools = [\"{}\"]", tool.display()));
    let problems = Config::parse(&text, Some(home)).err()?;
    problems.into_iter().next().map(|problem| problem.message)
}

fn is_for_logins(tool: &Path, home: &Path) -> bool {
    refusal(tool, home).is_some_and(|why| why.contains("can hold logins"))
}

/// On some systems, `/home` is a link.
#[test]
fn behind_a_link_the_home_folder_has_the_same_rules() {
    let (real, _outer, link) = home_behind_a_link(&[".cargo/bin", ".ssh"]);
    for base in [&*link, real.path()] {
        assert_eq!(refusal(&base.join(".cargo/bin"), &link), None, "{base:?}");
        for wrong in ["", ".ssh", ".cargo", ".config"] {
            let wrong = base.join(wrong);
            assert!(is_for_logins(&wrong, &link), "{wrong:?}");
        }
    }
}

#[test]
fn a_folder_that_holds_the_real_home_is_refused() {
    let (real, _outer, link) = home_behind_a_link(&[]);
    let above = real.path().parent().expect("a folder");
    let why = refusal(above, &link).expect("too high");
    assert!(why.contains("belongs to the system"), "{why}");
}

#[test]
fn logins_that_are_kept_elsewhere_are_found_there() {
    let (home, other) = (home(), home());
    let keys = other.path().join("vault/keys");
    fs::create_dir_all(&keys).expect("folder");
    symlink(&keys, home.path().join(".ssh")).expect("link");
    for wrong in [&*keys, &keys.join("old"), other.path()] {
        assert!(is_for_logins(wrong, home.path()), "{wrong:?}");
    }
    assert!(!is_for_logins(&other.path().join("vault/bin"), home.path()));
}

//! The folders with programs that agents and tests get besides those of the system.

use std::path::{Component, Path, PathBuf};

use toml::de::DeTable;

use super::Checker;
use crate::config::expand_home;

/// Where programs keep logins and other secrets, below the home folder. It can't be
/// complete. It is there for those who name a folder that is one too high.
const SECRETS: [&str; 52] = [
    ".aws",
    ".azure",
    ".cargo/config.toml",
    ".cargo/credentials",
    ".cargo/credentials.toml",
    ".claude",
    ".composer/auth.json",
    ".composer/config.json",
    ".config/BraveSoftware",
    ".config/chromium",
    ".config/composer/auth.json",
    ".config/composer/config.json",
    ".config/containers",
    ".config/cruisectl",
    ".config/gcloud",
    ".config/gh",
    ".config/git",
    ".config/github-copilot",
    ".config/glab-cli",
    ".config/google-chrome",
    ".config/microsoft-edge",
    ".config/op",
    ".config/opencode",
    ".config/opera",
    ".config/pip",
    ".config/rclone",
    ".config/vivaldi",
    ".copilot",
    ".docker",
    ".gem/credentials",
    ".gemini",
    ".git-credentials",
    ".gnupg",
    ".gradle/gradle.properties",
    ".kube",
    ".librewolf",
    ".local/share/cruisectl",
    ".local/share/keyrings",
    ".local/share/opencode",
    ".local/state/cruisectl",
    ".m2/settings.xml",
    ".mozilla",
    ".netrc",
    ".npmrc",
    ".oci",
    ".password-store",
    ".pki",
    ".pypirc",
    ".ssh",
    ".terraform.d",
    ".thunderbird",
    ".var/app",
];
/// Nobody installs programs of their own there.
const SYSTEM: [&str; 9] = [
    "/boot", "/dev", "/etc", "/proc", "/root", "/run", "/sys", "/tmp", "/var",
];

pub const HOLDS_LOGINS: &str = "can hold logins or other secrets, and agents could read them. \
    Name only the folder with the programs, like ~/.cargo/bin.";
const OF_THE_SYSTEM: &str = "belongs to the system, and agents can't get it. Name only the \
    folder with the programs, like ~/.cargo/bin.";

impl Checker<'_> {
    pub(super) fn tools(&mut self, repo: &DeTable<'_>) -> Vec<PathBuf> {
        let mut tools = Vec::new();
        for (written, at) in self.texts(repo, "tools") {
            match self.tool(&written) {
                Ok(folder) => tools.push(folder),
                Err(why) => self.report(at, format!("\"{written}\" {why}")),
            }
        }
        tools
    }

    fn tool(&self, written: &str) -> Result<PathBuf, &'static str> {
        let path = expand_home(written, self.home);
        let is_plain = |part| matches!(part, Component::RootDir | Component::Normal(_));
        if !path.is_absolute() || !path.components().all(is_plain) {
            return Err("is not the full path of a folder. Write it like ~/.cargo/bin.");
        }
        let path: PathBuf = path.components().collect();
        let homes = self.home.map(homes).unwrap_or_default();
        let is_above = |home: &Path| home != path && home.starts_with(&path);
        if homes.iter().any(|home| is_above(home)) || Path::new("/home").starts_with(&path) {
            return Err(OF_THE_SYSTEM);
        }
        if self.home.is_some_and(|home| holds_logins(&path, home)) {
            return Err(HOLDS_LOGINS);
        }
        let is_in_home = homes.iter().any(|home| path.starts_with(home));
        if !is_in_home
            && SYSTEM
                .iter()
                .any(|folder| overlap(&path, Path::new(folder)))
        {
            return Err(OF_THE_SYSTEM);
        }
        Ok(path)
    }
}

/// As it is written, and where it really is: its path can lead through a link.
fn homes(home: &Path) -> Vec<PathBuf> {
    let real = home.canonicalize().ok().filter(|real| real != home);
    [home.to_path_buf()].into_iter().chain(real).collect()
}

fn overlap(one: &Path, other: &Path) -> bool {
    one.starts_with(other) || other.starts_with(one)
}

/// Whether an agent that can read this folder could read known logins of the user. Any of
/// the places can be a link to another one.
pub fn holds_logins(folder: &Path, home: &Path) -> bool {
    let homes = homes(home);
    let is_in_place = |place: &str| {
        let real = home.join(place).canonicalize().ok();
        let known = homes.iter().map(|home| home.join(place)).chain(real);
        known.into_iter().any(|place| overlap(folder, &place))
    };
    homes.iter().any(|home| home.starts_with(folder)) || SECRETS.into_iter().any(is_in_place)
}

#[cfg(test)]
#[path = "tools_tests.rs"]
mod tests;

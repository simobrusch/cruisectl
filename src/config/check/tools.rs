//! The folders with programs that agents and tests get besides those of the system.

use std::path::{Component, Path, PathBuf};

use toml::de::DeTable;

use super::Checker;
use crate::config::expand_home;

/// Where programs keep logins and other secrets, below the home folder. It can't be
/// complete. It is there for those who name a folder that is one too high.
const SECRETS: [&str; 32] = [
    ".aws",
    ".azure",
    ".cargo/credentials",
    ".cargo/credentials.toml",
    ".claude",
    ".config/cruisectl",
    ".config/gcloud",
    ".config/gh",
    ".config/git",
    ".config/op",
    ".config/opencode",
    ".copilot",
    ".docker",
    ".gem/credentials",
    ".gemini",
    ".git-credentials",
    ".gnupg",
    ".gradle/gradle.properties",
    ".kube",
    ".local/share/cruisectl",
    ".local/share/keyrings",
    ".local/share/opencode",
    ".local/state/cruisectl",
    ".m2/settings.xml",
    ".mozilla",
    ".netrc",
    ".npmrc",
    ".password-store",
    ".pki",
    ".pypirc",
    ".ssh",
    ".terraform.d",
];
/// Nobody installs programs of their own there.
const SYSTEM: [&str; 9] = [
    "/boot", "/dev", "/etc", "/proc", "/root", "/run", "/sys", "/tmp", "/var",
];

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
        let overlaps = |other: &Path| path.starts_with(other) || other.starts_with(&path);
        if let Some(home) = self.home {
            let is_below = path != home && path.starts_with(home);
            if path == home || is_below && SECRETS.iter().any(|one| overlaps(&home.join(one))) {
                return Err(
                    "can hold logins or other secrets, and agents could read them. Name only the \
                     folder with the programs, like ~/.cargo/bin.",
                );
            }
            if is_below {
                return Ok(path);
            }
        }
        let homes = self.home.into_iter().chain([Path::new("/home")]);
        let holds_homes = homes.into_iter().any(|home| home.starts_with(&path));
        if holds_homes || SYSTEM.iter().any(|folder| overlaps(Path::new(folder))) {
            return Err(
                "belongs to the system, and agents can't get it. Name only the folder with the \
                 programs, like ~/.cargo/bin.",
            );
        }
        Ok(path)
    }
}

#[cfg(test)]
#[path = "tools_tests.rs"]
mod tests;

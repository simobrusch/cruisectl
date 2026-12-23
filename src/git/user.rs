//! The settings of the user, for calls that need the user's login.

use std::ffi::OsString;
use std::path::Path;

use super::call::{Call, Settings};
use super::error::GitError;
use super::program::Git;

/// Everything from the user's and the system's files, as Git would see it in
/// the user's own repo: which file counts can depend on where the repo is and
/// on its address.
pub(super) struct UserSettings(Vec<(String, String)>);

impl UserSettings {
    /// `repo` is the Git folder of the user's repo, `store` ours.
    pub async fn read(git: &Git, repo: &Path, store: &Path) -> Result<Self, GitError> {
        let words = ["config", "--list", "--show-scope", "-z"];
        // Only reads. With the store in the place of the shared folder, no
        // setting of the repo itself is in it.
        let call = Call::new(Settings::Users, words)
            .with("GIT_DIR", repo)
            .with("GIT_COMMON_DIR", store);
        let text = git.ask(&call).await?;
        let mut parts = text.split(|byte| *byte == 0);
        let mut settings = Vec::new();
        while let (Some(scope), Some(entry)) = (parts.next(), parts.next()) {
            let entry = String::from_utf8_lossy(entry);
            // A name without a value means yes.
            let (name, value) = entry.split_once('\n').unwrap_or((&entry, "true"));
            // Files that are included were read already.
            let includes = name == "include.path" || name.starts_with("includeif.");
            if [&b"global"[..], b"system"].contains(&scope) && !includes {
                settings.push((name.to_string(), value.to_string()));
            }
        }
        Ok(Self(settings))
    }

    /// The last one counts, as in Git.
    pub fn get(&self, name: &str) -> Option<&str> {
        let mut settings = self.0.iter().rev();
        let setting = settings.find(|(known, _)| known == name);
        setting.map(|(_, value)| value.as_str())
    }

    /// The call with these settings, and with nobody who could be asked.
    pub fn add_to(&self, mut call: Call, has_own_ssh: bool) -> Call {
        if !has_own_ssh && self.get("core.sshcommand").is_none() {
            call = call.with("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
        }
        call = call.with("GIT_CONFIG_COUNT", self.0.len().to_string());
        for (index, (name, value)) in self.0.iter().enumerate() {
            call = call
                .with(format!("GIT_CONFIG_KEY_{index}"), OsString::from(name))
                .with(format!("GIT_CONFIG_VALUE_{index}"), OsString::from(value));
        }
        call
    }
}

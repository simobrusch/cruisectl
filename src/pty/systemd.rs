//! Talks to the systemd of the user about the groups in which agents run.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use uuid::Uuid;

use super::environment::Variables;
use super::helper;

/// A `PATH` could lead to another program.
const RUN: [&str; 2] = ["/usr/bin/systemd-run", "/bin/systemd-run"];
const CONTROL: [&str; 2] = ["/usr/bin/systemctl", "/bin/systemctl"];
/// Where the system shows its groups.
const GROUPS: &str = "/sys/fs/cgroup";

pub(super) struct Systemd {
    pub run: PathBuf,
    pub control: PathBuf,
    /// The way to it.
    pub bus: Variables,
    /// What the names of our groups begin with.
    pub name: String,
    pub groups: PathBuf,
}

impl Systemd {
    pub fn find(bus: &[(String, String)], name: &str) -> Option<Self> {
        let first = |places: [&str; 2]| {
            let mut places = places.into_iter().map(PathBuf::from);
            places.find(|place| place.is_file())
        };
        Some(Self {
            run: first(RUN)?,
            control: first(CONTROL)?,
            bus: bus.to_vec(),
            name: name.into(),
            groups: GROUPS.into(),
        })
    }

    /// The one around the groups of all agents.
    pub fn slice(&self) -> String {
        format!("{}.slice", self.name)
    }

    /// A name for the group of one agent.
    pub fn scope(&self) -> String {
        format!("{}-{}.scope", self.name, Uuid::new_v4())
    }

    /// Says what this wrote, if it worked.
    pub fn ask(
        &self,
        program: &Path,
        arguments: impl IntoIterator<Item = impl Into<OsString>>,
        deadline: Instant,
    ) -> Option<String> {
        let mut command = Command::new(program);
        command.args(arguments.into_iter().map(Into::into));
        command.env_clear().env("PATH", "/usr/bin:/bin");
        command.envs(self.bus.iter().cloned());
        let said = helper::run(command, deadline).ok()?;
        let [text, _] = said.text;
        said.status.success().then_some(text)
    }

    /// Limits the memory of all agents together, in bytes, until the computer is
    /// shut down. It doesn't matter whether any of them runs.
    pub fn limit_all(&self, most: u64, deadline: Instant) -> bool {
        let slice = self.slice();
        let most = format!("MemoryMax={most}");
        let order = ["--user", "--runtime", "set-property", &slice, &most];
        let order = order.into_iter().chain(["MemorySwapMax=0"]);
        self.ask(&self.control, order, deadline).is_some()
    }

    /// Removes groups in which nothing runs. systemd does that itself, but not if
    /// the program ended while its group was made.
    pub fn tidy(&self, deadline: Instant) {
        let pattern = format!("{}-*.scope", self.name);
        let order = [
            "--user",
            "show",
            &pattern,
            "-p",
            "Id,ActiveState,ControlGroup",
        ];
        let Some(text) = self.ask(&self.control, order, deadline) else {
            return;
        };
        let empty = self.empty(&text);
        if !empty.is_empty() {
            let order = ["--user", "stop", "--"].map(String::from);
            self.ask(&self.control, order.into_iter().chain(empty), deadline);
        }
    }

    /// Those of these groups that are surely empty. A program is in its group
    /// before that counts as active, so none of these just begins.
    fn empty(&self, text: &str) -> Vec<String> {
        let is_empty = |block: &&str| {
            let get = |name: &str| block.lines().find_map(|line| line.strip_prefix(name));
            let group = get("ControlGroup=/").filter(|group| !group.is_empty());
            let is_active = get("ActiveState=") == Some("active");
            let events = group.filter(|_| is_active).and_then(|group| {
                let folder = self.groups.join(group);
                fs::read_to_string(folder.join("cgroup.events")).ok()
            });
            events.is_some_and(|events| events.lines().any(|line| line == "populated 0"))
        };
        let blocks = text.split("\n\n").filter(is_empty);
        let ours = |name: &&str| name.starts_with(&self.name);
        blocks
            .filter_map(|block| block.lines().find_map(|line| line.strip_prefix("Id=")))
            .filter(ours)
            .map(Into::into)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::pty::tests::fake::{script, temp_dir, write};

    /// Whatever isn't known for sure stays, since the end of a group ends all
    /// that runs in it.
    #[test]
    fn only_empty_groups_are_removed() {
        let folder = temp_dir();
        let control = folder.path().join("systemctl");
        let systemd = Systemd {
            run: "/missing".into(),
            control: control.clone(),
            bus: Vec::new(),
            name: "ours".into(),
            groups: folder.path().join("groups"),
        };
        for (name, state) in [
            ("ours-empty", "populated 0"),
            ("ours-full", "populated 1"),
            ("ours-begins", "populated 0"),
            ("other", "populated 0"),
        ] {
            let file = systemd.groups.join(name).join("cgroup.events");
            write(&file, &format!("{state}\nfrozen 0\n"));
        }
        let said = folder.path().join("said");
        let block = |name: &str, state: &str, group: &str| {
            format!("Id={name}.scope\nActiveState={state}\nControlGroup={group}\n")
        };
        let blocks = [
            block("ours-empty", "active", "/ours-empty"),
            block("ours-full", "active", "/ours-full"),
            block("ours-begins", "activating", "/ours-begins"),
            block("ours-unknown", "active", "/ours-unknown"),
            block("ours-none", "active", ""),
            block("other", "active", "/other"),
        ];
        let body = format!(
            "#!/bin/sh\n[ \"$2\" = show ] && cat <<'END' && exit\n{}END\necho \"$*\" >>'{}'\n",
            blocks.join("\n"),
            said.display()
        );
        script(&control, &body);
        systemd.tidy(Instant::now() + Duration::from_secs(20));
        let said = fs::read_to_string(said).unwrap_or_default();
        assert_eq!(said, "--user stop -- ours-empty.scope\n");
    }
}

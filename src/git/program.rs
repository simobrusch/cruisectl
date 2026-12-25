//! The installed Git and what it is told on every call.

use std::env;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::process::Command;
use tokio::time::sleep;

use super::call::{Call, Settings};
use super::error::GitError;
use super::files::read_small;
use super::inside::{Bubblewrap, Inside, View};
use super::run::{Limits, Output, Talk, run, talk};

const OLDEST: (u32, u32) = (2, 34);
const LOCK_TIME: Duration = Duration::from_secs(5);
const LOCK_PAUSE: Duration = Duration::from_millis(100);
const LONGEST_OUTPUT: usize = 64 * 1024 * 1024;
/// For the new commits of one push, which go to a file.
const LARGEST_PACK: usize = 1024 * 1024 * 1024;

/// What counts on every call, whatever the user's settings say.
const SETTINGS: [&str; 23] = [
    "core.hooksPath=/dev/null",
    "core.fsmonitor=false",
    "core.attributesFile=/dev/null",
    // Files that the repo keeps to save time, and that could tell lies.
    "core.untrackedCache=false",
    "core.commitGraph=false",
    // Nobody is there to answer.
    "core.askPass=",
    "credential.interactive=false",
    "core.pager=cat",
    "gc.auto=0",
    "maintenance.auto=false",
    "push.gpgSign=false",
    "push.followTags=false",
    "push.recurseSubmodules=no",
    "fetch.recurseSubmodules=false",
    "submodule.recurse=false",
    // Stay with the kinds of addresses that run no program of their own.
    "protocol.allow=never",
    "protocol.ext.allow=never",
    "protocol.file.allow=always",
    "protocol.http.allow=always",
    "protocol.https.allow=always",
    "protocol.ssh.allow=always",
    "protocol.git+ssh.allow=always",
    "protocol.ssh+git.allow=always",
];

const ENVIRONMENT: [(&str, &str); 12] = [
    ("GIT_TERMINAL_PROMPT", "0"),
    // Empty also turns off `SSH_ASKPASS`.
    ("GIT_ASKPASS", ""),
    ("GCM_INTERACTIVE", "never"),
    ("GIT_EDITOR", ":"),
    ("GIT_SEQUENCE_EDITOR", ":"),
    ("GIT_PAGER", "cat"),
    ("GIT_OPTIONAL_LOCKS", "0"),
    // Commits as they are, without the replacements that a repo can name.
    ("GIT_NO_REPLACE_OBJECTS", "1"),
    ("GIT_NO_LAZY_FETCH", "1"),
    ("GIT_ATTR_NOSYSTEM", "1"),
    // The repos that we write have this format.
    ("GIT_DEFAULT_REF_FORMAT", "files"),
    // The messages are read, so they have to be in English.
    ("LC_ALL", "C"),
];

/// Variables of Git that belong to the user's login. Others, such as `GIT_DIR`,
/// would change what a call does.
const LOGIN: [&str; 10] = [
    "GIT_EXEC_PATH",
    "GIT_PROXY_SSL_CAINFO",
    "GIT_PROXY_SSL_CERT",
    "GIT_PROXY_SSL_KEY",
    "GIT_SSH",
    "GIT_SSH_COMMAND",
    "GIT_SSH_VARIANT",
    "GIT_SSL_CAINFO",
    "GIT_SSL_CERT",
    "GIT_SSL_KEY",
];
/// All that a call without the user's settings gets from the environment.
const BASICS: [&str; 5] = ["GIT_EXEC_PATH", "HOME", "PATH", "TMPDIR", "XDG_CONFIG_HOME"];
/// Where the settings of the user and of the system are.
const FILES: [&str; 3] = [
    "GIT_CONFIG_GLOBAL",
    "GIT_CONFIG_NOSYSTEM",
    "GIT_CONFIG_SYSTEM",
];

#[derive(Clone, Copy, Debug)]
pub(crate) struct Times {
    pub quick: Duration,
    /// For a checkout, for loading a whole repo, and to wait for others who do.
    pub long: Duration,
    /// For our own steps of an import or push together. Nobody else can work on
    /// the story meanwhile.
    pub story: Duration,
    /// To load what is new, or to ask the remote something.
    pub remote: Duration,
    /// To send commits.
    pub upload: Duration,
    /// How many bytes Git may say about all files of a repo.
    pub list: usize,
}

impl Default for Times {
    fn default() -> Self {
        Self {
            quick: Duration::from_secs(60),
            long: Duration::from_secs(600),
            story: Duration::from_secs(120),
            remote: Duration::from_secs(120),
            upload: Duration::from_secs(600),
            list: 512 * 1024 * 1024,
        }
    }
}

/// The installed Git, found and checked once.
#[derive(Clone, Debug)]
pub struct Git {
    program: PathBuf,
    environment: Vec<(OsString, OsString)>,
    /// The user's own list of files to ignore.
    ignored: Option<PathBuf>,
    /// `None` if there is no sandbox that works.
    inside: Option<Arc<dyn Inside>>,
    pub(super) times: Times,
}

impl Git {
    pub async fn find() -> Result<Self, GitError> {
        Self::with_environment(env::vars_os().collect(), Times::default()).await
    }

    pub(super) async fn with_environment(
        mut environment: Vec<(OsString, OsString)>,
        times: Times,
    ) -> Result<Self, GitError> {
        for (_, folders) in environment.iter_mut().filter(|(name, _)| name == "PATH") {
            *folders = whole_paths(folders);
        }
        let folders = environment.iter().find(|(name, _)| name == "PATH");
        let program = folders.and_then(|(_, folders)| {
            let mut files = env::split_paths(folders).map(|folder| folder.join("git"));
            files.find(|file| file.is_file())
        });
        let mut git = Self {
            program: program.ok_or(GitError::NotInstalled)?,
            environment,
            ignored: None,
            inside: None,
            times,
        };
        git.check_version().await?;
        git.ignored = git.find_ignored().await?;
        git.look_for_sandbox().await
    }

    /// The same Git with a sandbox, if there is one that works now.
    pub async fn look_for_sandbox(mut self) -> Result<Self, GitError> {
        self.inside = self.find_sandbox().await?;
        Ok(self)
    }

    /// Whether agents can get a Git folder of their own. If not, one that runs
    /// all the same uses that of the user, who should know that.
    pub fn has_sandbox(&self) -> bool {
        self.inside.is_some()
    }

    #[cfg(test)]
    pub(crate) fn without_sandbox(mut self) -> Self {
        self.inside = None;
        self
    }

    /// Tries it, since it can be installed and still not work.
    async fn find_sandbox(&self) -> Result<Option<Arc<dyn Inside>>, GitError> {
        let programs = self
            .ask(&Call::new(Settings::Ours, ["--exec-path"]))
            .await?;
        let programs = String::from_utf8_lossy(&programs).trim_end().to_string();
        let program = self.program.canonicalize().ok();
        let parts = program
            .into_iter()
            .chain([self.program.clone(), programs.into()]);
        let Some(sandbox) = Bubblewrap::find(parts.collect()) else {
            return Ok(None);
        };
        let mut git = self.clone();
        git.inside = Some(Arc::new(sandbox));
        let view = View {
            folder: PathBuf::from("/usr"),
            others: Vec::new(),
        };
        let call = Call::new(Settings::Ours, ["--version"]).inside(view);
        if let Err(error) = git.ask(&call).await {
            tracing::warn!("Git can't run in the sandbox: {error}");
            return Ok(None);
        }
        Ok(git.inside)
    }

    async fn check_version(&self) -> Result<(), GitError> {
        let call = Call::new(Settings::Ours, ["--version"]);
        let answer = self.ask(&call).await?;
        let answer = String::from_utf8_lossy(&answer);
        let found = answer.trim().trim_start_matches("git version ");
        let mut numbers = found.split('.').map_while(|number| number.parse().ok());
        let version = (numbers.next().unwrap_or(0), numbers.next().unwrap_or(0));
        if version < OLDEST {
            return Err(GitError::TooOld {
                found: found.chars().take(40).collect(),
            });
        }
        Ok(())
    }

    async fn find_ignored(&self) -> Result<Option<PathBuf>, GitError> {
        let words = ["config", "--type=path", "--get", "core.excludesFile"];
        let answer = self.answer(&Call::new(Settings::Users, words)).await?;
        let mut path = answer.text;
        path.pop_if(|end| *end == b'\n');
        if answer.code == Some(0) {
            return Ok(Some(PathBuf::from(OsString::from_vec(path))));
        }
        let folder = |name: &str| self.variable(name).map(PathBuf::from);
        let settings = folder("XDG_CONFIG_HOME").filter(|path| path.is_absolute());
        let settings = settings.or_else(|| Some(folder("HOME")?.join(".config")));
        Ok(settings.map(|settings| settings.join("git/ignore")))
    }

    /// What is in the user's list now. Without it, more files count as new.
    pub(super) fn ignored_by_user(&self) -> Vec<u8> {
        let list = self.ignored.as_ref().and_then(|file| read_small(file).ok());
        list.flatten().unwrap_or_default()
    }

    fn variable(&self, name: &str) -> Option<&OsString> {
        let mut all = self.environment.iter();
        all.find(|(known, _)| known == name).map(|(_, value)| value)
    }

    /// Whether ssh runs as it comes, so that we may tell it not to ask.
    pub(super) fn has_own_ssh(&self) -> bool {
        let names = ["GIT_SSH", "GIT_SSH_COMMAND"];
        names.iter().any(|name| self.variable(name).is_some())
    }

    /// The output of a call that has to succeed.
    pub(super) async fn ask(&self, call: &Call) -> Result<Vec<u8>, GitError> {
        let answer = self.answer(call).await?;
        if answer.code == Some(0) {
            return Ok(answer.text);
        }
        Err(failure(&answer))
    }

    /// Waits a while for a lock of another Git command.
    pub(super) async fn answer(&self, call: &Call) -> Result<Output, GitError> {
        let start = Instant::now();
        loop {
            #[cfg(test)]
            super::stops::here().await;
            let limits = Limits {
                time: call.time.unwrap_or(if call.is_long {
                    self.times.long
                } else {
                    self.times.quick
                }),
                output: if call.is_wide {
                    self.times.list
                } else if call.output.is_some() {
                    LARGEST_PACK
                } else {
                    LONGEST_OUTPUT
                },
            };
            let answer = run(&mut self.command(call)?, limits, call.pipes()?).await;
            let answer = match answer {
                Err(GitError::TooMuchOutput) if call.is_wide => Err(GitError::TooManyFiles),
                answer => answer,
            }?;
            if answer.code != Some(0) && answer.errors.contains("bwrap: ") {
                return Err(failure(&answer));
            }
            let lock = lock_in(&answer.errors).filter(|_| answer.code != Some(0));
            let Some(lock) = lock else { return Ok(answer) };
            if call.is_hasty || start.elapsed() + LOCK_PAUSE > LOCK_TIME {
                return Err(GitError::InUse(lock));
            }
            sleep(LOCK_PAUSE).await;
        }
    }

    /// Starts a command that answers as long as it is asked. The caller has to
    /// limit the time.
    pub(super) fn talk(&self, call: &Call) -> Result<Talk, GitError> {
        talk(&mut self.command(call)?, call.pipes()?.keep)
    }

    /// Another program of the user, such as the one that signs commits. It has
    /// nobody to ask.
    pub(super) fn helper(&self, program: &str) -> Command {
        let mut command = Command::new(self.whole(program));
        command.current_dir("/").env_clear();
        for (name, value) in &self.environment {
            if !name.as_bytes().starts_with(b"GIT_") {
                command.env(name, value);
            }
        }
        command.env("SSH_ASKPASS", "false");
        command.env("SSH_ASKPASS_REQUIRE", "force");
        command
    }

    /// A path in the settings, which can begin with `~/`.
    pub(super) fn whole(&self, path: &str) -> PathBuf {
        match (path.strip_prefix("~/"), self.variable("HOME")) {
            (Some(rest), Some(home)) => Path::new(home).join(rest),
            _ => PathBuf::from(path),
        }
    }

    fn command(&self, call: &Call) -> Result<Command, GitError> {
        let mut command = match &call.view {
            Some(view) => {
                let inside = self.inside.as_ref().ok_or(GitError::NoSandbox)?;
                inside.command(&self.program, view)
            }
            None => {
                let mut command = Command::new(&self.program);
                command.current_dir("/");
                command
            }
        };
        command.env_clear();
        for (name, value) in &self.environment {
            if call.settings.lets_through(name) {
                command.env(name, value);
            }
        }
        command.envs(ENVIRONMENT);
        if call.settings != Settings::Users {
            command.env("GIT_CONFIG_GLOBAL", "/dev/null");
            command.env("GIT_CONFIG_NOSYSTEM", "1");
        }
        command.envs(call.environment.iter().map(|(name, value)| (name, value)));
        command.arg("--no-pager");
        for setting in SETTINGS {
            command.args(["-c", setting]);
        }
        command.args(&call.words);
        Ok(command)
    }
}

impl Settings {
    fn lets_through(self, name: &OsStr) -> bool {
        let is_in = |names: &[&str]| names.iter().any(|known| name == *known);
        match self {
            Self::Ours => is_in(&BASICS),
            Self::Login => is_in(&LOGIN) || !name.as_bytes().starts_with(b"GIT_"),
            Self::Users => is_in(&BASICS) || is_in(&FILES),
        }
    }
}

pub(super) fn failure(answer: &Output) -> GitError {
    let lines = answer.errors.lines();
    let reason = lines.clone().find_map(|line| {
        let line = line.strip_prefix("fatal: ");
        line.or_else(|| lines.clone().find_map(|line| line.strip_prefix("error: ")))
    });
    let reason = reason.or_else(|| answer.errors.lines().last());
    GitError::Failed(reason.unwrap_or("it gave no reason").to_string())
}

/// The lock file that a command ran into.
fn lock_in(errors: &str) -> Option<String> {
    let line = errors
        .lines()
        .find(|line| line.contains(".lock': File exists") || line.contains("data is locked"))?;
    let name = line.split('\'').find(|part| part.contains(".lock"));
    Some(name.unwrap_or("its list of branches").to_string())
}

/// Without folders such as `.`, where a repo could put its own `git`.
fn whole_paths(paths: &OsStr) -> OsString {
    let whole = env::split_paths(paths).filter(|folder| folder.is_absolute());
    env::join_paths(whole).unwrap_or_default()
}

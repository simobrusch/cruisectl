//! The folder in which Claude Code finds its login and nothing of the user's. Those of
//! other programs are beside it.
//!
//! The user logs in once for all agents, in a folder that no agent ever sees:
//! the command for that runs outside of the sandbox, so nothing that an agent
//! left may reach it. The login moves from there to a place that no agent sees
//! either, and each step gets a copy, see [`StepCopy`]. What an agent writes besides
//! stays with its conversation, or is gone at the end of the step.

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use uuid::Uuid;

use super::about;
use super::account;
use super::copy::StepCopy;
use super::opencode;
use super::plain::{self, is_file_with_text};
use crate::ai::Program;
use crate::domain::work::WorkId;
use crate::files;
use crate::paths::create_private_dir;
use crate::pty::AgentHome;

pub(super) const LOGIN: &str = ".credentials.json";
/// Says whose login it is. The program also keeps settings in it.
pub(super) const ACCOUNT: &str = ".claude.json";

/// Folders that belong to one conversation.
const OWN: [&str; 20] = [
    "backups",
    "cache",
    "daemon",
    "debug",
    "feedback",
    "feedback-bundles",
    "file-history",
    "image-cache",
    "jobs",
    "logs",
    "paste-cache",
    "plans",
    "projects",
    "session-env",
    "sessions",
    "shell-snapshots",
    "tasks",
    "todos",
    "uploads",
    "usage-data",
];
/// The same as a file.
const HISTORY: &str = "history.jsonl";

/// Folders that tell the program what to do. They stay empty.
const EMPTY: [&str; 11] = [
    "agent-memory",
    "agents",
    "commands",
    "dev-mods",
    "hooks",
    "output-styles",
    "plugins",
    "rules",
    "skills",
    "themes",
    "workflows",
];
/// The same as files, and what they hold. The last two are the copies of what a
/// company sets on its server, which the program fetches at each start.
const FIXED: [(&str, &str); 6] = [
    ("CLAUDE.md", ""),
    ("keybindings.json", "{}"),
    ("settings.json", "{}"),
    ("settings.local.json", "{}"),
    ("remote-settings.json", "{}"),
    ("policy-limits.json", "{}"),
];

/// Where a company says what Claude Code may do on this computer. That counts
/// for an agent as well. It can read all of it, like each user of the computer, so
/// a key in there is no secret.
const COMPANY: &str = "/etc/claude-code";

#[derive(Debug, PartialEq, Eq)]
pub(super) enum HomeError {
    /// The user has to log in first.
    NoLogin,
    /// Nobody knows whose login it is, or it is another one than the user logged in
    /// with. So the user has to log in again.
    OtherAccount,
    /// The user is logged in, but has no key for this service, and only that works.
    NoKey(&'static str),
    /// There is nothing left of the conversation to go on with.
    Lost,
    /// Why there is no home, as a sentence.
    Unusable(String),
}

impl From<io::Error> for HomeError {
    fn from(error: io::Error) -> Self {
        let kind = error.kind();
        Self::Unusable(format!("The home of the agents can't be prepared: {kind}."))
    }
}

/// How the user logs in for all agents, to be run in a terminal. It doesn't
/// matter in which folder: the command goes to its own one, so that no
/// settings of a repo count.
pub fn login_command(data_dir: &Path, program: Program) -> String {
    let folder = Folders::new(data_dir, program).sign_in;
    let folder = folder.display().to_string().replace('\'', r"'\''");
    if program == Program::OpenCode {
        return opencode::login_command(&folder);
    }
    let command = program.login_command();
    format!("cd '{folder}' && CLAUDE_CONFIG_DIR='{folder}' {command}")
}

#[derive(Clone)]
pub(super) struct Folders {
    pub all: PathBuf,
    /// Has only the login that counts. No agent ever sees it.
    pub login: PathBuf,
    /// Only for the user.
    pub sign_in: PathBuf,
    /// The file that says whose login it is, as it was when the user logged in.
    pub account: PathBuf,
    /// Has a folder for each step that runs.
    pub steps: PathBuf,
    fixed: PathBuf,
}

impl Folders {
    pub fn new(data_dir: &Path, program: Program) -> Self {
        let all = data_dir.join("agent-homes").join(program.command());
        Self {
            login: all.join("login"),
            sign_in: all.join("sign-in"),
            account: all.join("account.json"),
            steps: all.join("steps"),
            fixed: all.join("fixed"),
            all,
        }
    }

    pub fn own(&self, work: &WorkId, conversation: Uuid) -> PathBuf {
        let works = self.all.join("works");
        works
            .join(work.0.to_string())
            .join(conversation.to_string())
    }

    /// Whoever has this may change the login that counts, and look for steps that
    /// have ended. It is only held for a moment, so this waits for it.
    pub fn lock(&self) -> io::Result<File> {
        let mut options = OpenOptions::new();
        let options = options.write(true).create(true).truncate(false);
        let lock = options.open(self.all.join("lock"))?;
        lock.lock()?;
        Ok(lock)
    }
}

/// Makes the folders for the logins, if they are missing.
pub(super) fn prepare(data_dir: &Path, program: Program) -> Result<Folders, HomeError> {
    if program == Program::Copilot {
        let name = program.name();
        return Err(HomeError::Unusable(format!("{name} has no home yet.")));
    }
    // The sandbox takes no path with a link in it.
    let folders = Folders::new(&data_dir.canonicalize()?, program);
    create_private_dir(&data_dir.join("agent-homes"))?;
    for folder in [
        &folders.login,
        &folders.sign_in,
        &folders.steps,
        &folders.fixed,
    ] {
        create_private_dir(folder)?;
    }
    Ok(folders)
}

/// Prepares a home for one step of this conversation, with a copy of the login. This
/// reads and writes files, and it can wait a moment for another one.
pub(super) fn open(
    folders: &Folders,
    work: &WorkId,
    conversation: Uuid,
) -> Result<(AgentHome, StepCopy), HomeError> {
    let own = folders.own(work, conversation);
    create_private_dir(&own)?;
    let copy = StepCopy::new(folders, *work)?;
    let home = copy.home();
    let own_folders = OWN.map(|name| (name, own.join(name)));
    for (name, folder) in &own_folders {
        make_folder(folder)?;
        make_folder(&home.join(name))?;
    }
    let history = own.join(HISTORY);
    make_file(&history)?;
    make_file(&home.join(HISTORY))?;
    for name in EMPTY {
        make_folder(&home.join(name))?;
    }
    let fixed = FIXED.map(|(name, text)| (name, folders.fixed.join(name), text));
    for (name, file, text) in &fixed {
        if fs::read_to_string(file).ok().as_deref() != Some(text) {
            files::replace(file, text)?;
        }
        make_file(&home.join(name))?;
    }
    let home = AgentHome {
        own: own_folders
            .into_iter()
            .chain([(HISTORY, history)])
            .collect(),
        empty: EMPTY.into(),
        fixed: fixed.map(|(name, file, _)| (name, file)).into(),
        reads: vec![COMPANY.into()],
        lock: Some(copy.lock()),
        ..AgentHome::new(home)
    };
    Ok((home, copy))
}

/// Deletes what [`open`] has made for a conversation, unless there is something in it.
pub(super) fn delete_unused(folders: &Folders, work: &WorkId, conversation: Uuid) {
    let own = folders.own(work, conversation);
    let history = own.join(HISTORY);
    let is_empty = |file: fs::Metadata| file.is_file() && file.len() == 0;
    if history.symlink_metadata().is_ok_and(is_empty) {
        let _ = fs::remove_file(history);
    }
    // These fail for a folder with something in it.
    for name in OWN {
        let _ = fs::remove_dir(own.join(name));
    }
    let _ = fs::remove_dir(&own);
    let _ = own.parent().map(fs::remove_dir);
}

/// Whether the program surely has nothing of this conversation any more. An agent
/// can delete its own, but it can't hide it.
pub(super) fn is_conversation_gone(
    data_dir: &Path,
    program: Program,
    work: &WorkId,
    conversation: Uuid,
) -> bool {
    let own = Folders::new(data_dir, program).own(work, conversation);
    let name = format!("{conversation}.jsonl");
    // The program names a folder in there after the one that it works in.
    let Ok(mut folders) = own.join("projects").read_dir() else {
        return false;
    };
    folders.all(|folder| {
        let file = folder.map(|folder| folder.path().join(&name));
        let data = file.and_then(|file| file.symlink_metadata());
        let gone = [ErrorKind::NotFound, ErrorKind::NotADirectory];
        data.is_err_and(|error| gone.contains(&error.kind()))
    })
}

/// Moves a new login of the user to its place, and says whether there was one. The
/// lock has to be held.
pub(super) fn take_new_login(folders: &Folders) -> io::Result<bool> {
    let Some((new, account)) = new_login(folders) else {
        return Ok(false);
    };
    files::replace(&folders.account, &account)?;
    fs::rename(new, folders.login.join(LOGIN))?;
    // It names the login that it is about, so it does no harm if it stays.
    if let Err(error) = about::forget(folders) {
        let kind = error.kind();
        tracing::warn!("could not delete what was known of the last login: {kind}");
    }
    Ok(true)
}

/// The file of a login that waits for the next step, and whose it is.
pub(super) fn new_login(folders: &Folders) -> Option<(PathBuf, Vec<u8>)> {
    let new = folders.sign_in.join(LOGIN);
    if !is_file_with_text(&new) {
        return None;
    }
    let account = plain::read(&folders.sign_in.join(ACCOUNT));
    // The program may still be writing whose login it is.
    let account = account.ok().filter(|file| account::is_named(file))?;
    Some((new, account))
}

/// Something else in this place is found out before the start.
pub(super) fn make_folder(path: &Path) -> io::Result<()> {
    unless_there(fs::create_dir(path))
}

/// Follows no link.
pub(super) fn make_file(path: &Path) -> io::Result<()> {
    unless_there(files::create(path, ""))
}

fn unless_there(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(()),
        result => result,
    }
}

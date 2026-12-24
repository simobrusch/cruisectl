//! The folder in which Claude Code finds its login and nothing of the user's.
//!
//! The user logs in once for all agents, in a folder that no agent ever sees:
//! the command for that runs outside of the sandbox, so nothing that an agent
//! left may reach it. The login moves from there into the folder that all
//! agents share, since the program has to be able to renew it. What an agent
//! writes besides stays with its conversation, or is gone before the next one.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use uuid::Uuid;

use super::account;
use super::plain::{self, is_file_with_text};
use crate::ai::Program;
use crate::domain::work::WorkId;
use crate::files;
use crate::git::delete_folder;
use crate::paths::create_private_dir;
use crate::pty::{AgentHome, HomeLock};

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
    /// The login isn't the one that the user logged in with, or nobody knows. So
    /// the user has to log in again.
    OtherAccount,
    /// Why there is none now, as a sentence. It helps to try again.
    Busy(String),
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
    let command = program.login_command();
    format!("cd '{folder}' && CLAUDE_CONFIG_DIR='{folder}' {command}")
}

pub(super) struct Folders {
    all: PathBuf,
    /// Shared by all agents.
    pub login: PathBuf,
    /// Only for the user.
    pub sign_in: PathBuf,
    /// The file that says whose login it is, as it was when the user logged in.
    /// No agent can change it.
    pub account: PathBuf,
    fixed: PathBuf,
    /// What an agent left and nobody could delete yet.
    aside: PathBuf,
}

impl Folders {
    pub fn new(data_dir: &Path, program: Program) -> Self {
        let all = data_dir.join("agent-homes").join(program.command());
        Self {
            login: all.join("login"),
            sign_in: all.join("sign-in"),
            account: all.join("account.json"),
            fixed: all.join("fixed"),
            aside: all.join("aside"),
            all,
        }
    }

    fn own(&self, work: &WorkId, conversation: Uuid) -> PathBuf {
        let works = self.all.join("works");
        works
            .join(work.0.to_string())
            .join(conversation.to_string())
    }
}

/// Prepares the home for a conversation of this work. As long as the result is
/// there, nobody tidies up the shared part. This reads and writes files, and it
/// can wait a moment for another one.
pub(super) fn open(
    data_dir: &Path,
    program: Program,
    work: &WorkId,
    conversation: Uuid,
) -> Result<AgentHome, HomeError> {
    if program != Program::Claude {
        let name = program.name();
        return Err(HomeError::Unusable(format!("{name} has no home yet.")));
    }
    // The sandbox takes no path with a link in it.
    let folders = Folders::new(&data_dir.canonicalize()?, program);
    let own = folders.own(work, conversation);
    create_private_dir(&data_dir.join("agent-homes"))?;
    for folder in [&folders.login, &folders.sign_in, &folders.fixed, &own] {
        create_private_dir(folder)?;
    }
    let lock = lock(&folders)?;
    take_new_login(&folders)?;
    account::check(&folders)?;
    check_names(&folders)?;
    let own_folders = OWN.map(|name| (name, own.join(name)));
    for (name, folder) in &own_folders {
        make_folder(folder)?;
        make_folder(&folders.login.join(name))?;
    }
    let history = own.join(HISTORY);
    make_file(&history)?;
    make_file(&folders.login.join(HISTORY))?;
    for name in EMPTY {
        make_folder(&folders.login.join(name))?;
    }
    let fixed = FIXED.map(|(name, text)| (name, folders.fixed.join(name), text));
    for (name, file, text) in &fixed {
        if fs::read_to_string(file).ok().as_deref() != Some(text) {
            files::replace(file, text)?;
        }
        make_file(&folders.login.join(name))?;
    }
    Ok(AgentHome {
        own: own_folders
            .into_iter()
            .chain([(HISTORY, history)])
            .collect(),
        empty: EMPTY.into(),
        fixed: fixed.map(|(name, file, _)| (name, file)).into(),
        reads: vec![COMPANY.into()],
        lock: Some(HomeLock::new(lock)),
        ..AgentHome::new(folders.login)
    })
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

/// A lock that others can share. Whoever is alone tidies up before.
fn lock(folders: &Folders) -> Result<File, HomeError> {
    let mut options = OpenOptions::new();
    let options = options.write(true).create(true).truncate(false);
    let lock = options.open(folders.all.join("lock"))?;
    match lock.try_lock() {
        Ok(()) => {
            take_new_login(folders)?;
            let checked = account::check(folders);
            if checked == Err(HomeError::OtherAccount) {
                // Tidying up puts the right account beside it again, so nobody
                // could tell later.
                fs::remove_file(folders.login.join(LOGIN))?;
            }
            tidy(folders, delete_folder)?;
            checked?;
            lock.unlock()?;
        }
        Err(TryLockError::WouldBlock) => {}
        Err(TryLockError::Error(error)) => return Err(error.into()),
    }
    // Only waits for somebody who tidies up.
    lock.lock_shared()?;
    Ok(lock)
}

/// Leaves only the login. All else could be from an agent, and the program
/// makes anew what it needs.
///
/// No agent may run meanwhile: when a file or folder is deleted, what the sandbox
/// has put on top of it is gone as well, and the agent could then change the
/// settings of all others. The lock sees to that.
pub(super) fn tidy(folders: &Folders, delete: fn(&Path) -> io::Result<()>) -> io::Result<()> {
    create_private_dir(&folders.aside)?;
    for entry in folders.aside.read_dir()? {
        // It has waited here since the last time, and can go on waiting.
        let _ = remove(&entry?.path(), delete);
    }
    for entry in folders.login.read_dir()? {
        let entry = entry?;
        if entry.file_type()?.is_file() && entry.file_name() == LOGIN {
            continue;
        }
        if let Err(error) = remove(&entry.path(), delete) {
            tracing::warn!("could not delete what an agent left: {}", error.kind());
            // If that doesn't work either, its name is refused before the start.
            let aside = folders.aside.join(Uuid::new_v4().to_string());
            let _ = fs::rename(entry.path(), aside);
        }
    }
    if is_file_with_text(&folders.account) {
        files::replace(&folders.login.join(ACCOUNT), plain::read(&folders.account)?)?;
    }
    Ok(())
}

/// Whatever is there, but nothing that a link leads to.
fn remove(path: &Path, delete: fn(&Path) -> io::Result<()>) -> io::Result<()> {
    match path.symlink_metadata() {
        Ok(data) if data.is_dir() => delete(path),
        Ok(_) => fs::remove_file(path),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// While another agent runs, nobody tidies up, and what it wrote beside the login
/// could tell the program something that we don't know of.
fn check_names(folders: &Folders) -> Result<(), HomeError> {
    let fixed = FIXED.iter().map(|(name, _)| name);
    let known: Vec<_> = [LOGIN, ACCOUNT, HISTORY]
        .iter()
        .chain(&OWN)
        .chain(&EMPTY)
        .chain(fixed)
        .collect();
    for entry in folders.login.read_dir()? {
        let name = entry?.file_name();
        if !known.iter().any(|known| name == **known) {
            return Err(HomeError::Busy(format!(
                "Another agent that still runs has put {} beside the login. Try again when it \
                 has ended.",
                name.display()
            )));
        }
    }
    Ok(())
}

/// There is only one copy of a login. With two, renewing one of them could
/// make the other one invalid.
fn take_new_login(folders: &Folders) -> io::Result<()> {
    let new = folders.sign_in.join(LOGIN);
    if !is_file_with_text(&new) {
        return Ok(());
    }
    let account = plain::read(&folders.sign_in.join(ACCOUNT));
    // The program may still be writing whose login it is.
    let Some(account) = account.ok().filter(|file| account::is_named(file)) else {
        return Ok(());
    };
    for name in [LOGIN, ACCOUNT] {
        let place = folders.login.join(name);
        // No file can take the place of a folder that an agent made there.
        if place.symlink_metadata().is_ok_and(|data| data.is_dir()) {
            delete_folder(&place)?;
        }
    }
    files::replace(&folders.account, &account)?;
    files::replace(&folders.login.join(ACCOUNT), &account)?;
    match fs::rename(new, folders.login.join(LOGIN)) {
        // Somebody else did it at the same time.
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// Something else in this place is found out before the start.
fn make_folder(path: &Path) -> io::Result<()> {
    unless_there(fs::create_dir(path))
}

/// Follows no link.
fn make_file(path: &Path) -> io::Result<()> {
    unless_there(files::create(path, ""))
}

fn unless_there(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(()),
        result => result,
    }
}

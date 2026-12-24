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

use crate::ai::Program;
use crate::domain::work::WorkId;
use crate::files;
use crate::git::delete_folder;
use crate::paths::create_private_dir;
use crate::pty::{AgentHome, HomeLock};

const LOGIN: &str = ".credentials.json";
/// Says whose login it is. The program also keeps settings in it.
const ACCOUNT: &str = ".claude.json";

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
/// The same as files, and what they hold.
const FIXED: [(&str, &str); 4] = [
    ("CLAUDE.md", ""),
    ("keybindings.json", "{}"),
    ("settings.json", "{}"),
    ("settings.local.json", "{}"),
];

/// Where a company says what Claude Code may do on this computer. That counts
/// for an agent as well.
const COMPANY: &str = "/etc/claude-code";

#[derive(Debug, PartialEq, Eq)]
pub(super) enum HomeError {
    /// The user has to log in first.
    NoLogin,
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

struct Folders {
    all: PathBuf,
    /// Shared by all agents.
    login: PathBuf,
    /// Only for the user.
    sign_in: PathBuf,
    fixed: PathBuf,
}

impl Folders {
    fn new(data_dir: &Path, program: Program) -> Self {
        let all = data_dir.join("agent-homes").join(program.command());
        Self {
            login: all.join("login"),
            sign_in: all.join("sign-in"),
            fixed: all.join("fixed"),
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
    if !is_file_with_text(&folders.login.join(LOGIN)) {
        return Err(HomeError::NoLogin);
    }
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

/// A lock that others can share. Whoever is alone tidies up before.
fn lock(folders: &Folders) -> io::Result<File> {
    let mut options = OpenOptions::new();
    let options = options.write(true).create(true).truncate(false);
    let lock = options.open(folders.all.join("lock"))?;
    match lock.try_lock() {
        Ok(()) => {
            tidy(folders)?;
            lock.unlock()?;
        }
        Err(TryLockError::WouldBlock) => {}
        Err(TryLockError::Error(error)) => return Err(error),
    }
    // Only waits for somebody who tidies up.
    lock.lock_shared()?;
    Ok(lock)
}

/// Leaves only the login. All else could be from an agent, and the program
/// makes anew what it needs.
fn tidy(folders: &Folders) -> io::Result<()> {
    for entry in folders.login.read_dir()? {
        let entry = entry?;
        let (kind, path) = (entry.file_type()?, entry.path());
        if kind.is_dir() {
            delete_folder(&path)?;
        } else if !(kind.is_file() && entry.file_name() == LOGIN) {
            fs::remove_file(path)?;
        }
    }
    let account = folders.sign_in.join(ACCOUNT);
    if is_file_with_text(&account) {
        files::create(&folders.login.join(ACCOUNT), fs::read(account)?)?;
    }
    Ok(())
}

/// There is only one copy of a login. With two, renewing one of them could
/// make the other one invalid.
fn take_new_login(folders: &Folders) -> io::Result<()> {
    let new = folders.sign_in.join(LOGIN);
    if is_file_with_text(&new) {
        fs::rename(new, folders.login.join(LOGIN))?;
        let account = folders.sign_in.join(ACCOUNT);
        if is_file_with_text(&account) {
            files::replace(&folders.login.join(ACCOUNT), fs::read(account)?)?;
        }
    }
    Ok(())
}

/// Not through a link.
fn is_file_with_text(path: &Path) -> bool {
    let data = path.symlink_metadata();
    data.is_ok_and(|data| data.is_file() && data.len() > 0)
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

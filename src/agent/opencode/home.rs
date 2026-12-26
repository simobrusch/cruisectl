//! The folder in which `OpenCode` finds a key and nothing of the user's.
//!
//! It keeps all logins in the same file as the conversations. So an agent gets no login
//! at all, only the key for the one service that it uses, as a file that it can't change.
//! There is nothing to take back from it: a key is never renewed.

use std::fs::{self, TryLockError};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use uuid::Uuid;

use super::key;
use crate::agent::copy::{delete, digest, lock_file};
use crate::agent::home::{Folders, HomeError, LOGIN, make_file, make_folder, prepare};
use crate::agent::leak::{self, Values};
use crate::agent::plain::{self, is_file_with_text};
use crate::ai::Program;
use crate::domain::work::{Conversation, WorkId};
use crate::files;
use crate::git::delete_folder;
use crate::paths::create_private_dir;
use crate::pty::{AgentHome, HomeLock};

/// The file with the key, in the home and beside it.
pub(in crate::agent) const KEY: &str = "key";
/// All that is left of a step for the next one in its conversation.
pub(super) const CONVERSATION: &str = "conversation";
/// The file in there.
pub(super) const DATABASE: &str = "opencode.db";
/// Where it looks for settings, agents, plugins and skills. It looks there again whenever
/// something changes, so that must not be possible.
const SETTINGS: &str = "opencode";
/// Gone after the step.
const FRESH: [&str; 3] = ["cache", "data", "state"];
/// Where a company says what `OpenCode` may do on this computer. That counts for an agent
/// as well.
pub(in crate::agent) const COMPANY: &str = "/etc/opencode";

/// The user picks a service and gives its key. `OpenCode` would keep it in its database,
/// which nothing else can read, so it has to write it down for us. Without a data folder
/// of its own, it would take over the logins that the user already has.
pub(in crate::agent) fn login_command(folder: &str) -> String {
    let command = Program::OpenCode.login_command();
    let own = format!(r#"XDG_DATA_HOME="$PWD" OPENCODE_DB="$PWD/{DATABASE}""#);
    format!(
        "cd '{folder}' && {own} {command} --standalone && {own} opencode auth export --standalone \
         >{LOGIN}"
    )
}

/// The folder of one step. As long as somebody has its lock, nobody else touches it.
pub(in crate::agent) struct StepHome {
    folders: Folders,
    folder: PathBuf,
    _lock: HomeLock,
    service: &'static str,
    /// Tells the key from another one.
    used: String,
}

impl StepHome {
    /// Nothing of the step may run any more. Says whether the user has given another key
    /// meanwhile, so that one that didn't work was only an old one.
    pub fn close(self) -> bool {
        delete(&self.folder);
        let logins = plain::read(&self.folders.login.join(LOGIN));
        let now = logins
            .ok()
            .and_then(|logins| key::find(&logins, self.service));
        now.is_some_and(|key| digest(key.as_bytes()) != self.used)
    }
}

/// Prepares a home for one step of this conversation, with the key. This reads and writes
/// files, and it can wait a moment for another one. The values are those that no result
/// may hold.
pub(super) fn open(
    data_dir: &Path,
    work: &WorkId,
    conversation: Conversation,
    service: &'static str,
    company: PathBuf,
) -> Result<(AgentHome, StepHome, Values), HomeError> {
    let folders = prepare(data_dir, Program::OpenCode)?;
    let all = folders.lock()?;
    tidy(&folders)?;
    take_new_login(&folders)?;
    let logins = plain::read(&folders.login.join(LOGIN));
    let logins = logins.map_err(|_| HomeError::NoLogin)?;
    let key = key::find(&logins, service).ok_or(HomeError::NoKey(service))?;
    // One that doesn't look like a key could not be found in a result later.
    let values = leak::one(&key).ok_or(HomeError::NoKey(service))?;
    let own = folders.own(work, conversation.id);
    begin_or_go_on(&own, conversation)?;

    let folder = folders.steps.join(Uuid::new_v4().to_string());
    let home = folder.join("home");
    if home.to_string_lossy().contains('}') {
        let why = "OpenCode can't use a key in a folder with a } in its name.";
        return Err(HomeError::Unusable(why.into()));
    }
    create_private_dir(&home)?;
    let lock = lock_file(&folder)?;
    lock.try_lock()
        .map_err(|_| io::Error::other("a new folder is locked"))?;
    let lock = HomeLock::new(lock);
    drop(all);
    let step = StepHome {
        folders,
        folder,
        _lock: lock.clone(),
        service,
        used: digest(key.as_bytes()),
    };
    match fill(&step.folder, &key, own) {
        Ok(home) => {
            let home = AgentHome {
                lock: Some(lock),
                reads: vec![company],
                ..home
            };
            Ok((home, step, values))
        }
        Err(error) => {
            delete(&step.folder);
            Err(error.into())
        }
    }
}

fn fill(folder: &Path, key: &str, own: PathBuf) -> io::Result<AgentHome> {
    let home = folder.join("home");
    files::create(&folder.join(KEY), key)?;
    make_file(&home.join(KEY))?;
    for name in FRESH.into_iter().chain([CONVERSATION, SETTINGS]) {
        make_folder(&home.join(name))?;
    }
    Ok(AgentHome {
        own: vec![(CONVERSATION, own)],
        empty: vec![SETTINGS],
        fixed: vec![(KEY, folder.join(KEY))],
        ..AgentHome::new(home)
    })
}

/// `OpenCode` would begin a conversation anew without a word if it is gone, and go on
/// with one of which we think that it hasn't begun.
fn begin_or_go_on(own: &Path, conversation: Conversation) -> Result<(), HomeError> {
    let missing = |path: &Path| match path.symlink_metadata() {
        Ok(_) => Ok(false),
        Err(error) => match error.kind() {
            ErrorKind::NotFound | ErrorKind::NotADirectory => Ok(true),
            _ => Err(error),
        },
    };
    if conversation.is_started {
        if missing(&own.join(DATABASE))? {
            return Err(HomeError::Lost);
        }
        return Ok(());
    }
    if !missing(own)? {
        delete_folder(own)?;
    }
    create_private_dir(own)?;
    Ok(())
}

/// Moves a new login of the user to its place. The lock has to be held.
fn take_new_login(folders: &Folders) -> io::Result<()> {
    let new = folders.sign_in.join(LOGIN);
    // The program may still be writing it.
    let is_there = is_file_with_text(&new);
    if is_there && plain::read(&new).is_ok_and(|logins| key::is_complete(&logins)) {
        fs::rename(new, folders.login.join(LOGIN))?;
    }
    Ok(())
}

/// Deletes the homes of steps that nobody ended, such as after a crash. They have a key.
pub(in crate::agent) fn tidy_up(folders: &Folders) -> io::Result<()> {
    let _all = folders.lock()?;
    tidy(folders)
}

/// The lock has to be held. What can't be deleted holds nobody up, and is tried again.
fn tidy(folders: &Folders) -> io::Result<()> {
    for entry in folders.steps.read_dir()? {
        let folder = entry?.path();
        match is_running(&folder) {
            Ok(true) => {}
            Ok(false) => delete(&folder),
            Err(error) => {
                tracing::warn!("could not look at the home of a step: {}", error.kind());
            }
        }
    }
    Ok(())
}

fn is_running(folder: &Path) -> io::Result<bool> {
    if !folder.symlink_metadata()?.is_dir() {
        return Ok(false);
    }
    match lock_file(folder)?.try_lock() {
        Ok(()) => Ok(false),
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

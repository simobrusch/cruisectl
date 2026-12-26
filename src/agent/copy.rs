//! The copy of the login that one step gets.
//!
//! A program renews its login by itself, and the service then no longer takes the old
//! one. So the new one has to come back. But an agent can put anything there, such as
//! the login of somebody who would then get all that later agents send. So nothing
//! comes back before the service has said whose it is, see [`super::keeper`].

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::about::{self, About};
use super::account::{self, Account};
use super::home::{ACCOUNT, Folders, HomeError, LOGIN, take_new_login};
use super::login::renewed;
use super::plain;
use crate::domain::work::WorkId;
use crate::files;
use crate::git::delete_folder;
use crate::paths::create_private_dir;
use crate::pty::HomeLock;

/// The files beside the home of a step. The agent doesn't see them.
const LOCK: &str = "lock";
/// Names the work of the step.
const WORK: &str = "work";
/// Tells with which login the step began, without holding it. It is written last, so
/// without it the step has never begun.
const BEGAN: &str = "began";
/// The same for each login that the step renewed, in lines. If the engine ends, the next
/// one knows by it that the login that counts is from this step.
const RENEWED: &str = "renewed";

/// The folder of one step. As long as somebody has its lock, nobody else touches it.
#[derive(Clone)]
pub(super) struct StepCopy {
    folders: Folders,
    folder: PathBuf,
    lock: HomeLock,
    pub work: WorkId,
    /// Whose login it has to be.
    pub account: Account,
    /// The login that the step has, as far as we know.
    pub login: Vec<u8>,
    /// Whether that is one that the step renewed.
    pub is_renewed: bool,
    /// Whether the user has logged in anew right before this step.
    pub is_new: bool,
}

/// What came of a renewed login.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Taken {
    /// It is the one that counts now.
    Yes,
    /// Another step or the user was faster.
    TooLate,
}

impl StepCopy {
    /// Makes a home that has only the login.
    pub fn new(folders: &Folders, work: WorkId) -> Result<Self, HomeError> {
        let _all = folders.lock()?;
        let is_new = take_new_login(folders)?;
        let account = account::check(folders)?;
        let login = plain::read(&folders.login.join(LOGIN))?;
        let folder = folders.steps.join(Uuid::new_v4().to_string());
        create_private_dir(&folder.join("home"))?;
        let lock = lock_file(&folder)?;
        lock.try_lock()
            .map_err(|_| io::Error::other("a new folder is locked"))?;
        let copy = Self {
            folders: folders.clone(),
            folder,
            lock: HomeLock::new(lock),
            work,
            account,
            login,
            is_renewed: false,
            is_new,
        };
        let named = plain::read(&folders.account)?;
        let named = account::only_account(&named).ok_or(HomeError::OtherAccount)?;
        files::create(&copy.home().join(ACCOUNT), named)?;
        files::create(&copy.home().join(LOGIN), &copy.login)?;
        files::create(&copy.folder.join(WORK), work.0.to_string())?;
        files::create(&copy.folder.join(BEGAN), digest(&copy.login))?;
        Ok(copy)
    }

    /// Those of steps that nobody ended, such as after a crash, if there can be
    /// something new in them. All others are deleted, but only if that is sure: the
    /// step may still run, and the copy may hold the only login that works.
    pub fn left(folders: &Folders) -> Result<Vec<Self>, HomeError> {
        let _all = folders.lock()?;
        let mut left = Vec::new();
        for entry in folders.steps.read_dir()? {
            let folder = entry?.path();
            match Self::find(folders, &folder) {
                Ok(copy) => left.extend(copy),
                Err(error) => {
                    tracing::warn!("could not look at the home of a step: {}", error.kind());
                }
            }
        }
        Ok(left)
    }

    fn find(folders: &Folders, folder: &Path) -> io::Result<Option<Self>> {
        if !folder.symlink_metadata()?.is_dir() {
            delete(folder);
            return Ok(None);
        }
        let lock = lock_file(folder)?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Error(error)) => return Err(error),
        }
        let work = if_there(fs::read_to_string(folder.join(WORK)))?;
        let work = work.and_then(|work| Uuid::parse_str(&work).ok());
        let began = if_there(fs::read_to_string(folder.join(BEGAN)))?;
        let renewed = if_there(fs::read_to_string(folder.join(RENEWED)))?;
        let login = if_there(plain::read(&folders.login.join(LOGIN)))?;
        let (Some(work), Some(login)) = (work, login) else {
            delete(folder);
            return Ok(None);
        };
        let counts = digest(&login);
        let is_renewed = renewed.is_some_and(|all| all.lines().any(|one| one == counts));
        if !is_renewed && began != Some(counts) {
            // The user or another step has a newer one.
            delete(folder);
            return Ok(None);
        }
        // Otherwise the user has to log in again, and then this one is an old one.
        let account = account::check(folders).ok();
        Ok(account.map(|account| Self {
            folders: folders.clone(),
            folder: folder.into(),
            lock: HomeLock::new(lock),
            work: WorkId(work),
            account,
            login,
            is_renewed,
            is_new: false,
        }))
    }

    pub fn home(&self) -> PathBuf {
        self.folder.join("home")
    }

    pub fn lock(&self) -> HomeLock {
        self.lock.clone()
    }

    /// The login as the step has it now.
    pub fn now(&self) -> io::Result<Vec<u8>> {
        plain::read(&self.home().join(LOGIN))
    }

    /// Puts what may come back from this file in the place of the login that counts,
    /// unless that is another one meanwhile. The service has to have confirmed it.
    pub fn take_back(&self, new: &[u8]) -> io::Result<(Taken, Vec<u8>)> {
        let _all = self.folders.lock()?;
        let place = self.folders.login.join(LOGIN);
        let counts = plain::read(&place)?;
        let result = renewed(&self.login, new).ok_or(io::ErrorKind::InvalidData)?;
        if counts == result {
            return Ok((Taken::Yes, result));
        }
        if counts != self.login {
            return Ok((Taken::TooLate, result));
        }
        self.will_count(&result);
        files::replace(&place, &result)?;
        Ok((Taken::Yes, result))
    }

    /// Notes a renewed login before it takes the place of the one that counts, so there
    /// is no moment in which nobody would know where it is from.
    pub(super) fn will_count(&self, login: &[u8]) {
        let file = self.folder.join(RENEWED);
        let noted = if_there(fs::read_to_string(&file)).and_then(|before| {
            let before = before.unwrap_or_default();
            files::replace(&file, format!("{before}{}\n", digest(login)))
        });
        // The login is worth more than the note.
        if let Err(error) = noted {
            tracing::warn!("could not note a renewed login: {}", error.kind());
        }
    }

    /// Notes what the user should know about the login that counts, unless that is
    /// another one than the step knows of.
    pub fn note(&self, about: About) -> io::Result<()> {
        let _all = self.folders.lock()?;
        if self.is_outdated() {
            return Ok(());
        }
        about::note(&self.folders, about)
    }

    /// Whether the login that counts is another one than the step knows of.
    pub fn is_outdated(&self) -> bool {
        plain::read(&self.folders.login.join(LOGIN)).is_ok_and(|counts| counts != self.login)
    }

    /// Nothing of the step may run any more.
    pub fn delete(self) {
        delete(&self.folder);
    }
}

/// `None` if it is missing. Any other error says nothing about it.
fn if_there<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        result => result.map(Some),
    }
}

pub(super) fn lock_file(folder: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    let options = options.write(true).create(true).truncate(false);
    options.open(folder.join(LOCK))
}

/// What stays is tried again at the next start.
pub(super) fn delete(folder: &Path) {
    let result = match folder.symlink_metadata() {
        Ok(data) if data.is_dir() => delete_folder(folder),
        Ok(_) => fs::remove_file(folder),
        Err(error) => Err(error),
    };
    if let Err(error) = result {
        tracing::warn!("could not delete the home of a step: {}", error.kind());
    }
}

/// Tells one login from another, without holding it.
pub(super) fn digest(login: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut text = String::new();
    for byte in Sha256::digest(login) {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

//! The copy of the login that one step gets.
//!
//! A program renews its login by itself, and the service then no longer takes the old
//! one. So the new one has to come back. But an agent can put anything there, such as
//! the login of somebody who would then get all that later agents send. So nothing
//! comes back before the service has said whose it is, see [`super::keeper`].

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::account::{self, Account};
use super::home::{ACCOUNT, Folders, HomeError, LOGIN, take_new_login};
use super::login::renewed;
use super::plain;
use crate::files;
use crate::git::delete_folder;
use crate::paths::create_private_dir;
use crate::pty::HomeLock;

/// The files beside the home of a step. The agent doesn't see them.
const LOCK: &str = "lock";
/// Tells with which login the step began, without holding it.
const BEGAN: &str = "began";

/// The folder of one step. As long as somebody has its lock, nobody else touches it.
#[derive(Clone)]
pub(super) struct StepCopy {
    folders: Folders,
    folder: PathBuf,
    lock: HomeLock,
    /// Whose login it has to be.
    pub account: Account,
    /// The login that the step has, as far as we know.
    pub login: Vec<u8>,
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
    pub fn new(folders: &Folders) -> Result<Self, HomeError> {
        let _all = folders.lock()?;
        take_new_login(folders)?;
        let account = account::check(folders)?;
        let login = plain::read(&folders.login.join(LOGIN))?;
        let folder = folders.steps.join(Uuid::new_v4().to_string());
        create_private_dir(&folder.join("home"))?;
        let lock = lock_file(&folder)?;
        lock.try_lock()
            .map_err(|_| io::Error::other("a new folder is locked"))?;
        files::create(&folder.join(BEGAN), digest(&login))?;
        let copy = Self {
            folders: folders.clone(),
            folder,
            lock: HomeLock::new(lock),
            account,
            login,
        };
        let named = plain::read(&folders.account)?;
        let named = account::only_account(&named).ok_or(HomeError::OtherAccount)?;
        files::create(&copy.home().join(ACCOUNT), named)?;
        files::create(&copy.home().join(LOGIN), &copy.login)?;
        Ok(copy)
    }

    /// Those of steps that nobody ended, such as after a crash, if there can be
    /// something new in them. All others are deleted.
    pub fn left(folders: &Folders) -> Result<Vec<Self>, HomeError> {
        let _all = folders.lock()?;
        let mut left = Vec::new();
        for entry in folders.steps.read_dir()? {
            let folder = entry?.path();
            let Ok(lock) = lock_file(&folder) else {
                delete(&folder);
                continue;
            };
            match lock.try_lock() {
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => continue,
                Err(TryLockError::Error(error)) => return Err(error.into()),
            }
            let login = plain::read(&folders.login.join(LOGIN)).unwrap_or_default();
            let began = fs::read_to_string(folder.join(BEGAN)).unwrap_or_default();
            match account::check(folders) {
                Ok(account) if began == digest(&login) => left.push(Self {
                    folders: folders.clone(),
                    folder,
                    lock: HomeLock::new(lock),
                    account,
                    login,
                }),
                // The user or another step has a newer one.
                _ => delete(&folder),
            }
        }
        Ok(left)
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

    /// Puts what is renewed in this file in the place of the login that counts, unless
    /// that is another one meanwhile. The service has to have confirmed it.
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
        files::replace(&self.folder.join(BEGAN), digest(&result))?;
        files::replace(&place, &result)?;
        Ok((Taken::Yes, result))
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

fn lock_file(folder: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    let options = options.write(true).create(true).truncate(false);
    options.open(folder.join(LOCK))
}

/// What stays is tried again at the next start.
fn delete(folder: &Path) {
    let result = match folder.symlink_metadata() {
        Ok(data) if data.is_dir() => delete_folder(folder),
        Ok(_) => fs::remove_file(folder),
        Err(error) => Err(error),
    };
    if let Err(error) = result {
        tracing::warn!("could not delete the home of a step: {}", error.kind());
    }
}

fn digest(login: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut text = String::new();
    for byte in Sha256::digest(login) {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

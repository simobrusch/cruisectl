//! What the user should know about the login that counts, in a file beside it. A step
//! that nobody ended leaves only its copy, and that is deleted once it's looked at. So
//! this has to survive the end of the engine.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::PathBuf;

use super::copy::digest;
use super::home::{Folders, LOGIN, new_login};
use super::plain;
use crate::files;

/// What is known about the login that counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum About {
    /// Only its first half was renewed, so it surely ends some hours later.
    Renewed,
    /// An agent was cut off and may have renewed it. So it only may not work.
    CutOff,
}

impl About {
    pub fn text(self) -> &'static str {
        match self {
            Self::Renewed => {
                "The agent renewed its login. Only a part of that can be checked, so the rest \
                 was thrown away. It works for some hours, then log in for agents again."
            }
            Self::CutOff => {
                "An agent was cut off earlier, and its login could not be taken over. If \
                 agents can't log in any more, log in for them again."
            }
        }
    }

    /// Which one to tell, if there is room for only one.
    pub fn or_more_urgent(self, other: Option<Self>) -> Self {
        match other {
            Some(Self::Renewed) => Self::Renewed,
            _ => self,
        }
    }

    /// How it stands in the file.
    fn word(self) -> &'static str {
        match self {
            Self::Renewed => "renewed",
            Self::CutOff => "cut off",
        }
    }
}

fn file(folders: &Folders) -> PathBuf {
    folders.all.join("about-login")
}

/// Notes this about the login that counts, unless something more urgent is known of
/// it. The lock has to be held.
pub(super) fn note(folders: &Folders, about: About) -> io::Result<()> {
    let counts = plain::read(&folders.login.join(LOGIN))?;
    let digest = digest(&counts);
    // What can't be read is replaced.
    let about = about.or_more_urgent(noted(folders, &digest).unwrap_or_default());
    files::replace(&file(folders), format!("{digest}\n{}\n", about.word()))
}

/// What is known about the login that the next step gets. The lock has to be held.
pub(super) fn read(folders: &Folders) -> io::Result<Option<About>> {
    if new_login(folders).is_some() {
        return Ok(None);
    }
    match plain::read(&folders.login.join(LOGIN)) {
        Ok(counts) => noted(folders, &digest(&counts)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// A step did its work with the login that counts, so there is no doubt about it. The
/// lock has to be held.
pub(super) fn works(folders: &Folders) -> io::Result<()> {
    match read(folders)? {
        Some(About::CutOff) => forget(folders),
        Some(About::Renewed) | None => Ok(()),
    }
}

/// Another login counts from now on. The lock has to be held.
pub(super) fn forget(folders: &Folders) -> io::Result<()> {
    match fs::remove_file(file(folders)) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// Only if it is about the login with this digest.
fn noted(folders: &Folders, login: &str) -> io::Result<Option<About>> {
    let text = match fs::read_to_string(file(folders)) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        text => text?,
    };
    let mut lines = text.lines();
    let (Some(digest), Some(word)) = (lines.next(), lines.next()) else {
        return Err(ErrorKind::InvalidData.into());
    };
    if digest != login {
        return Ok(None);
    }
    let all = [About::Renewed, About::CutOff];
    let about = all.into_iter().find(|about| about.word() == word);
    about.map(Some).ok_or(ErrorKind::InvalidData.into())
}

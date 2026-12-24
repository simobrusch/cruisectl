//! Looks whether something holds the login of the agents. Each of them can read
//! it, so one that was tricked could put it into a result.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fmt;
use std::io::{self, ErrorKind, Read};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::home::{Folders, LOGIN};
use super::plain;
use crate::ai::Program;
use crate::domain::work::WorkId;

/// The parts of the names under which a login keeps what is confidential.
const NAMES: [&str; 3] = ["token", "key", "secret"];
/// No real value is shorter, in bytes, or has fewer different characters. An agent
/// could put a word or a line of dashes there, and then every harmless text would
/// seem to hold the login.
const SHORTEST: usize = 20;
const FEWEST_KINDS: usize = 8;
/// A real login has far less, in bytes and in values. Each value is searched for
/// alone, so many of them would hold up the search.
const MOST_TEXT: usize = 64 * 1024;
const MOST_VALUES: usize = 20;
/// How much of a file is read at once, in bytes.
const PIECE: usize = 1024 * 1024;

/// Whether one of these texts or files holds one of the values. Folders are
/// searched with all that is in them, also the names.
pub(super) fn holds(values: &Values, texts: &[&str], files: &[PathBuf]) -> io::Result<bool> {
    if texts.iter().any(|text| values.are_in(text.as_bytes())) {
        return Ok(true);
    }
    let mut open = files.to_vec();
    while let Some(path) = open.pop() {
        let name = path.file_name().map(OsStr::as_bytes);
        if name.is_some_and(|name| values.are_in(name)) {
            return Ok(true);
        }
        let kind = path.symlink_metadata()?.file_type();
        let is_found = if kind.is_symlink() {
            values.are_in(path.read_link()?.as_os_str().as_bytes())
        } else if kind.is_dir() {
            for entry in path.read_dir()? {
                open.push(entry?.path());
            }
            false
        } else {
            values.are_in_file(plain::open(&path)?)?
        };
        if is_found {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The confidential parts of logins. Nothing may write them down.
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Values(HashSet<Vec<u8>>);

impl fmt::Debug for Values {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Values(..)")
    }
}

impl Values {
    pub fn and(self, others: Self) -> Self {
        Self(self.0.into_iter().chain(others.0).collect())
    }

    fn are_in(&self, text: &[u8]) -> bool {
        let is_in = |value: &Vec<u8>| text.windows(value.len()).any(|part| part == value);
        self.0.iter().any(is_in)
    }

    fn are_in_file(&self, mut file: impl Read) -> io::Result<bool> {
        let longest = self.0.iter().map(Vec::len).max().unwrap_or_default();
        let mut text = Vec::new();
        loop {
            // The start of a value may be at the end of the last piece.
            text.drain(..text.len().saturating_sub(longest));
            let most = u64::try_from(PIECE).unwrap_or(u64::MAX);
            if file.by_ref().take(most).read_to_end(&mut text)? == 0 {
                return Ok(false);
            }
            if self.are_in(&text) {
                return Ok(true);
            }
        }
    }
}

/// What no result may hold.
#[derive(Default)]
pub(super) struct Seen {
    all: Values,
    /// Nobody has confirmed these. They can be harmless words that an agent planted,
    /// so they only count for the work in which they turned up.
    of_works: HashMap<WorkId, Values>,
}

impl Seen {
    pub fn add(&mut self, values: Values) {
        add(&mut self.all, values);
    }

    pub fn add_for(&mut self, work: WorkId, values: Values) {
        add(self.of_works.entry(work).or_default(), values);
    }

    /// Those that count for the results of this work.
    pub fn of(&self, work: &WorkId) -> Values {
        let own = self.of_works.get(work).cloned().unwrap_or_default();
        self.all.clone().and(own)
    }
}

fn add(all: &mut Values, more: Values) {
    *all = std::mem::take(all).and(more);
}

/// This token alone. `None` if it doesn't look like a real one.
pub(super) fn one(token: &str) -> Option<Values> {
    is_real(token).then(|| Values(HashSet::from([token.as_bytes().to_vec()])))
}

/// Those of the login that counts. It is an error if there are none.
pub(super) fn in_use(data_dir: &Path, program: Program) -> io::Result<Values> {
    let login = Folders::new(data_dir, program).login.join(LOGIN);
    in_use_of(&plain::read(&login)?)
}

/// Those of the login in this file. It is an error if there are none.
pub(super) fn in_use_of(login: &[u8]) -> io::Result<Values> {
    let values = values(login)?;
    if values.0.is_empty() {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(values)
}

/// Those of a new login that waits to be taken over, if there is one.
pub(super) fn waiting(data_dir: &Path, program: Program) -> io::Result<Values> {
    match read(&Folders::new(data_dir, program).sign_in) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Values::default()),
        result => result,
    }
}

/// Whether far too much is in the login in use.
pub(super) fn is_too_large(folders: &Folders) -> bool {
    read(&folders.login).is_err_and(|error| error.kind() == ErrorKind::FileTooLarge)
}

fn read(folder: &Path) -> io::Result<Values> {
    values(&plain::read(&folder.join(LOGIN))?)
}

/// Those of the login in this file.
fn values(login: &[u8]) -> io::Result<Values> {
    let mut all = HashSet::new();
    if login.len() <= MOST_TEXT {
        collect(&serde_json::from_slice(login)?, "", &mut all);
        if all.len() <= MOST_VALUES {
            return Ok(Values(all));
        }
    }
    Err(ErrorKind::FileTooLarge.into())
}

fn collect(value: &Value, name: &str, all: &mut HashSet<Vec<u8>>) {
    match value {
        Value::String(text) if is_confidential(name, text) => {
            all.insert(text.as_bytes().into());
        }
        Value::Array(parts) => parts.iter().for_each(|part| collect(part, name, all)),
        Value::Object(parts) => {
            let parts = parts.iter();
            parts.for_each(|(name, part)| collect(part, name, all));
        }
        _ => {}
    }
}

fn is_confidential(name: &str, text: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let is_named = NAMES.iter().any(|part| name.contains(part));
    is_named && is_real(text)
}

fn is_real(text: &str) -> bool {
    let kinds: HashSet<_> = text.chars().collect();
    text.len() >= SHORTEST && kinds.len() >= FEWEST_KINDS && !text.contains(char::is_whitespace)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_never_show_up_in_a_log() {
        let value = "made-up-value-0123456789";
        let values = Values(HashSet::from([value.as_bytes().to_vec()]));
        for shown in [format!("{values:?}"), format!("{values:#?}")] {
            assert_eq!(shown, "Values(..)");
        }
    }
}

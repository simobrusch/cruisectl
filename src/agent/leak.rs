//! Looks whether something holds the login of the agents. Each of them can read
//! it, so one that was tricked could put it into a result.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fmt;
use std::io::{self, ErrorKind, Read};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use serde_json::Value;
use uuid::Uuid;

use super::home::{Folders, LOGIN};
use super::plain;
use crate::ai::Program;

/// Names of plans and rights are shorter, in bytes.
const SHORTEST: usize = 32;
/// The same if its name says that it is confidential.
const SHORTEST_NAMED: usize = 8;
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

/// Those of the login in use. It is an error if there are none.
pub(super) fn in_use(data_dir: &Path, program: Program) -> io::Result<Values> {
    let folders = Folders::new(data_dir, program);
    let values = read(&folders.login)?;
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

fn read(folder: &Path) -> io::Result<Values> {
    let mut all = HashSet::new();
    let login = plain::read(&folder.join(LOGIN))?;
    collect(&serde_json::from_slice(&login)?, "", &mut all);
    Ok(Values(all))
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

/// New versions of the program can add others, so not only known names count.
fn is_confidential(name: &str, text: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let is_named = ["token", "key", "secret"]
        .iter()
        .any(|part| name.contains(part));
    // The number of an account is no secret, and neither is the name of a right.
    let is_other = Uuid::parse_str(text).is_ok() || text.contains([':', ' ']);
    text.len() >= SHORTEST_NAMED && is_named || text.len() >= SHORTEST && !is_other
}

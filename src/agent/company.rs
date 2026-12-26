//! What a company says about the programs of agents on this computer. It counts more than
//! our settings, so it can allow what we forbid, or start programs beside the agent.
//!
//! The files are read here, because the programs already do much of what they say when
//! they are only asked about them. So all that isn't known to be harmless stops the
//! agent.

use std::ffi::OsString;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use serde_json::Value;
use tokio::task::spawn_blocking;

use super::{Runner, claude, opencode, plain};
use crate::ai::Program;
use crate::clean::clean;

/// Where all of them have their folders.
pub(super) const PLACE: &str = "/etc";

/// Where one of the programs has its settings of a company, and what of it is harmless.
pub(super) struct Company {
    pub folder: &'static str,
    /// The files with settings.
    pub files: &'static [&'static str],
    /// A folder with more files of settings.
    pub more_files: Option<&'static str>,
    /// Other files that can't allow or start anything.
    pub harmless_files: &'static [&'static str],
    /// Files that keep our agents from working at all.
    pub unfit_files: &'static [&'static str],
    /// The program puts something else in the place of what begins with these.
    pub placeholders: &'static [&'static str],
    /// Why this setting stops an agent, if it does.
    pub stop: fn(&str, &Value) -> Option<Stop>,
}

/// A setting that stops an agent, with its whole name.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Stop {
    /// It can allow or start more than ours do.
    More(String),
    /// Our agents don't work with it.
    Unfit(String),
}

impl Runner {
    pub(super) fn company_folder(&self, program: Program) -> PathBuf {
        let company = company_of(program);
        self.company
            .join(company.map_or("", |company| company.folder))
    }

    /// Why no agent may start with what a company has set for this program.
    pub(super) async fn why_company_stops(&self, program: Program) -> Option<String> {
        let company = company_of(program)?;
        let folder = self.company_folder(program);
        let looked = folder.clone();
        let looking = spawn_blocking(move || look(company, program, &looked)).await;
        looking.unwrap_or_else(|_| Some(unread(program, &folder)))
    }
}

/// No agent starts with Copilot CLI yet.
fn company_of(program: Program) -> Option<&'static Company> {
    match program {
        Program::Claude => Some(&claude::COMPANY),
        Program::OpenCode => Some(&opencode::COMPANY),
        Program::Copilot => None,
    }
}

fn look(company: &Company, program: Program, folder: &Path) -> Option<String> {
    let names = match names(folder) {
        Ok(names) => names,
        Err(error) if error.kind() == ErrorKind::NotFound => return None,
        Err(_) => return Some(unread(program, folder)),
    };
    names.into_iter().find_map(|name| {
        let path = folder.join(&name);
        let is_one_of = |files: &[&str]| files.iter().any(|file| name == *file);
        if is_one_of(company.files) {
            look_into(company, program, &path)
        } else if company.more_files.is_some_and(|folder| name == folder) {
            look_into_all(company, program, &path)
        } else if is_one_of(company.harmless_files) {
            None
        } else if is_one_of(company.unfit_files) {
            Some(unfit(program, None, &path))
        } else {
            Some(more(program, None, &path))
        }
    })
}

/// All files in this folder that the program reads.
fn look_into_all(company: &Company, program: Program, folder: &Path) -> Option<String> {
    // Our look would follow a link here, but the agent often can't.
    let names = match names(folder) {
        Ok(names) if !folder.is_symlink() => names,
        _ => return Some(unread(program, folder)),
    };
    let is_read = |name: &OsString| {
        let name = name.as_encoded_bytes();
        name.ends_with(b".json") && !name.starts_with(b".")
    };
    let mut paths = names.into_iter().filter(is_read);
    paths.find_map(|name| look_into(company, program, &folder.join(name)))
}

fn names(folder: &Path) -> io::Result<Vec<OsString>> {
    let entries = fs::read_dir(folder)?;
    let names = entries.map(|entry| entry.map(|entry| entry.file_name()));
    let mut names = names.collect::<io::Result<Vec<_>>>()?;
    names.sort_unstable();
    Ok(names)
}

fn look_into(company: &Company, program: Program, path: &Path) -> Option<String> {
    let text = plain::read(path).ok().map(String::from_utf8);
    let Some(Ok(text)) = text else {
        return Some(unread(program, path));
    };
    let mut placeholders = company.placeholders.iter();
    if let Some(found) = placeholders.find(|placeholder| text.contains(*placeholder)) {
        return Some(more(program, Some(found), path));
    }
    // Comments aren't understood here, so a file with them isn't read either.
    let Ok(Value::Object(settings)) = serde_json::from_str(&text) else {
        return Some(unread(program, path));
    };
    let mut settings = settings.iter();
    match settings.find_map(|(key, value)| (company.stop)(key, value))? {
        Stop::More(name) => Some(more(program, Some(&name), path)),
        Stop::Unfit(name) => Some(unfit(program, Some(&name), path)),
    }
}

/// All that helps, since the user often can't change these files.
const ADVICE: &str = "Choose another AI program, or ask whoever manages this computer.";

fn more(program: Program, setting: Option<&str>, path: &Path) -> String {
    let (program, what) = (program.name(), what(setting, path));
    format!(
        "Your company has settings for {program} on this computer, and {what} can allow more than \
         cruisectl does. So no agent starts with it. {ADVICE}"
    )
}

fn unfit(program: Program, setting: Option<&str>, path: &Path) -> String {
    let (program, what) = (program.name(), what(setting, path));
    format!(
        "Your company has settings for {program} on this computer, and agents of cruisectl can't \
         work with {what}. So none starts. {ADVICE}"
    )
}

fn unread(program: Program, path: &Path) -> String {
    let why = if path.is_symlink() {
        "is a link, which an agent often can't follow. So no agent starts with it."
    } else {
        "can't be read. Nobody knows what it allows, so no agent starts with it."
    };
    let (program, path) = (program.name(), what(None, path));
    format!("Your company has settings for {program} on this computer, but {path} {why} {ADVICE}")
}

fn what(setting: Option<&str>, path: &Path) -> String {
    let path = clean(&path.display().to_string());
    setting.map_or_else(
        || path.to_string(),
        |name| format!("{:?} in {path}", clean(name)),
    )
}

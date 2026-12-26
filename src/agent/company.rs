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
    /// The program puts something else in the place of what begins with these.
    pub placeholders: &'static [&'static str],
    /// Whether this setting allows and starts nothing that ours don't.
    pub is_harmless: fn(&str, &Value) -> bool,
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
            let Ok(names) = self::names(&path) else {
                return Some(unread(program, &path));
            };
            let mut paths = names.into_iter().map(|name| path.join(name));
            paths.find_map(|path| look_into(company, program, &path))
        } else if is_one_of(company.harmless_files) {
            None
        } else {
            Some(more(program, &path, None))
        }
    })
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
        return Some(more(program, path, Some(found)));
    }
    // Comments aren't understood here, so a file with them isn't read either.
    let Ok(Value::Object(settings)) = serde_json::from_str(&text) else {
        return Some(unread(program, path));
    };
    let mut settings = settings.iter();
    let (key, _) = settings.find(|(key, value)| !(company.is_harmless)(key, value))?;
    Some(more(program, path, Some(key)))
}

fn more(program: Program, path: &Path, what: Option<&str>) -> String {
    let path = clean(&path.display().to_string());
    let what = what.map_or_else(String::new, |what| format!("{:?} in ", clean(what)));
    format!(
        "Your company has settings for {} on this computer, and {what}{path} can allow more than \
         cruisectl does. So no agent starts with it. Choose another AI program.",
        program.name()
    )
}

fn unread(program: Program, path: &Path) -> String {
    let path = clean(&path.display().to_string());
    format!(
        "Your company has settings for {} on this computer, but cruisectl can't read {path}. \
         Nobody knows what they allow, so no agent starts with it. Choose another AI program.",
        program.name()
    )
}

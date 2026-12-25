//! Adds the Jira account to existing settings, and leaves all the rest as it is.

use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};

use toml::de::DeTable;

use super::{Config, JiraConfig, setup::render_jira};
use crate::files;

/// Names the lines too, so that the user can add them.
#[derive(Debug, thiserror::Error)]
#[error("Could not change {}: {why}. Add this to it yourself:\n{lines}", file.display())]
pub struct EditError {
    file: PathBuf,
    why: String,
    lines: String,
}

/// Adds what the file lacks of the account. Fails if the file says something
/// else about it, for example because it was edited a moment ago.
pub fn complete(file: &Path, home: Option<&Path>, jira: &JiraConfig) -> Result<(), EditError> {
    try_complete(file, home, jira).map_err(|why| EditError {
        file: file.to_path_buf(),
        why,
        lines: render_jira(jira).trim_end().to_string(),
    })
}

fn try_complete(file: &Path, home: Option<&Path>, jira: &JiraConfig) -> Result<(), String> {
    let kind = |error: io::Error| error.kind().to_string();
    // A link has to stay one.
    let file = file.canonicalize().map_err(kind)?;
    let text = fs::read_to_string(&file).map_err(kind)?;
    let old = Config::parse(&text, home).map_err(|_| "it has a mistake")?;
    // There are several ways to write a table. Only what reads as wanted counts.
    let is_right = |new: &String| {
        Config::parse(new, home)
            .is_ok_and(|new| new.jira.as_ref() == Some(jira) && is_same_besides_jira(&new, &old))
    };
    let new = candidates(&text, jira).into_iter().find(is_right);
    let new = new.ok_or("it was edited in the meantime, or is written in an unusual way")?;
    if file.metadata().map_err(kind)?.permissions().readonly() {
        return Err("it is read-only".into());
    }
    files::replace(&file, &new).map_err(kind)
}

fn is_same_besides_jira(new: &Config, old: &Config) -> bool {
    let others = |config: &Config| {
        let leave = config.leave_terminal.clone();
        let (repos, keys) = (config.repos.clone(), config.keys.clone());
        let missing = config.missing_repos.clone();
        let (ai, of_loop) = (config.ai.clone(), config.of_loop);
        let github = config.github.clone();
        (
            (repos, missing),
            github,
            ai,
            of_loop,
            config.mouse,
            leave,
            keys,
        )
    };
    others(new) == others(old)
}

/// The text with the account in different places.
fn candidates(text: &str, jira: &JiraConfig) -> Vec<String> {
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let Some(email) = place_of_email(text) else {
        let gap = match text {
            "" => String::new(),
            text if text.ends_with('\n') => end.into(),
            _ => end.repeat(2),
        };
        return vec![format!(
            "{text}{gap}{}",
            render_jira(jira).replace('\n', end)
        )];
    };
    let Some(board) = jira.board else {
        return Vec::new();
    };
    let line_start = text[..email.start].rfind('\n').map_or(0, |at| at + 1);
    let line = &text[line_start..];
    let indent = &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
    let in_a_line = |setting: &str| {
        let setting = format!("{indent}{setting} = {board}");
        match text[email.end..].find('\n') {
            Some(at) => inserted(text, email.end + at + 1, &(setting + end)),
            None => format!("{text}{end}{setting}"),
        }
    };
    vec![
        in_a_line("board"),
        in_a_line("jira.board"),
        inserted(text, email.end, &format!(", board = {board}")),
    ]
}

fn place_of_email(text: &str) -> Option<Range<usize>> {
    let document = DeTable::parse(text).ok()?;
    let jira = document.get_ref().get("jira")?.get_ref().as_table()?;
    Some(jira.get("email")?.span())
}

fn inserted(text: &str, at: usize, new: &str) -> String {
    [&text[..at], new, &text[at..]].concat()
}

#[cfg(test)]
#[path = "edit_tests.rs"]
mod tests;

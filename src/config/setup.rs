//! The first start: a few questions, then a settings file.

mod find;
mod talk;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub use find::{FoundRepo, find_repos, github_remote};
pub use talk::Talk;

use super::{JiraConfig, cloud_site, expand_home, is_email};
use crate::files;

const SEARCH_DEPTH: usize = 3;

#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    #[error("Settings already exist at {0}, so nothing was changed. Edit that file instead.")]
    Exists(PathBuf),
    #[error("Setup was cancelled. Nothing was written.")]
    Cancelled,
    #[error("Setup failed: {0}. Check the folder of the settings file and try again.")]
    Io(#[from] io::Error),
}

/// Where the settings go.
pub struct Target<'a> {
    pub file: &'a Path,
    pub home: Option<&'a Path>,
}

/// Asks for the repos and writes the settings. Never replaces a file.
pub fn run(target: &Target, jira: &JiraConfig, talk: &mut Talk) -> Result<(), SetupError> {
    if target.file.symlink_metadata().is_ok() {
        return Err(SetupError::Exists(target.file.to_path_buf()));
    }
    let found = ask_repos(talk, target.home)?;
    let mut text = render_jira(jira);
    for repo in &found {
        let path = shorten(&repo.path, target.home);
        let projects = talk.ask(&format!(
            "Jira projects for {path}, such as PAY, OPS (Enter for none)"
        ))?;
        text.push_str(&render_repo(&path, &projects));
    }
    write_new(target.file, &text)?;
    Ok(finish(talk, target, !found.is_empty())?)
}

/// Asks for the site and the email. Enter takes the one from `before`.
pub fn ask_account(talk: &mut Talk, before: Option<&JiraConfig>) -> Result<JiraConfig, SetupError> {
    let site = loop {
        let question = "Your Jira site, such as example.atlassian.net";
        let site = talk.ask_again(question, before.map(|jira| &*jira.site))?;
        if let Some(site) = cloud_site(&site) {
            break site;
        }
        // Not what was typed: it could be a token.
        talk.say(
            "Type the address of your site in Jira Cloud, like example.atlassian.net. \
             It's what your browser shows after https:// when Jira is open.",
        )?;
    };
    let email = loop {
        let email = talk.ask_again("Your Jira email", before.map(|jira| &*jira.email))?;
        if is_email(&email) {
            break email;
        }
        talk.say("Please type your email, like alex@example.com.")?;
    };
    Ok(JiraConfig {
        site,
        email,
        board: None,
    })
}

fn ask_repos(talk: &mut Talk, home: Option<&Path>) -> Result<Vec<FoundRepo>, SetupError> {
    let folder = loop {
        let answer = talk.ask("Folder to search for your repos, such as ~/work (Enter to skip)")?;
        if answer.is_empty() {
            talk.say("You can add [[repos]] to the file later.")?;
            return Ok(Vec::new());
        }
        let folder = expand_home(&answer, home);
        if !folder.is_dir() {
            talk.say("That is not a folder. Try another one.")?;
        } else if fs::read_dir(&folder).is_err() {
            talk.say("Could not read that folder. Check its permissions or try another one.")?;
        } else {
            break std::path::absolute(folder)?;
        }
    };
    let found = find_repos(&folder, SEARCH_DEPTH);
    if found.is_empty() {
        talk.say("No GitHub repos found there. You can add [[repos]] to the file later.")?;
    }
    Ok(found)
}

fn shorten(path: &Path, home: Option<&Path>) -> String {
    let inside = home.and_then(|home| path.strip_prefix(home).ok());
    match inside {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

fn quoted(text: &str) -> String {
    toml::Value::String(text.to_string()).to_string()
}

pub(super) fn render_jira(jira: &JiraConfig) -> String {
    let (site, email) = (quoted(&jira.site), quoted(&jira.email));
    let board = jira.board.map(|board| format!("board = {board}\n"));
    let board = board.unwrap_or_default();
    format!("[jira]\nsite = {site}\nemail = {email}\n{board}")
}

fn render_repo(path: &str, projects: &str) -> String {
    let projects: Vec<String> = projects
        .split([',', ' '])
        .filter(|project| !project.is_empty())
        .map(quoted)
        .collect();
    format!(
        "\n[[repos]]\npath = {}\njira_projects = [{}]\n\
         agents = []   # empty: no agent may see this code\n\
         # AI programs may still write stories, after you agreed. They never see your code.\n\
         # programs = [] under [ai] turns this off.\n",
        quoted(path),
        projects.join(", ")
    )
}

fn write_new(file: &Path, text: &str) -> Result<(), SetupError> {
    if let Some(folder) = file.parent() {
        crate::paths::create_private_dir(folder)?;
    }
    files::create(file, text).map_err(|error| match error.kind() {
        io::ErrorKind::AlreadyExists => SetupError::Exists(file.to_path_buf()),
        _ => SetupError::Io(error),
    })
}

fn finish(talk: &mut Talk, target: &Target, has_repos: bool) -> io::Result<()> {
    talk.say(&format!(
        "\nSaved your settings to {}",
        target.file.display()
    ))?;
    if has_repos {
        talk.say("No agent may see your code yet. List agents for a repo to allow them.")?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "setup_tests.rs"]
mod tests;

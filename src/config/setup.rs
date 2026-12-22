//! The first start: a few questions, then a settings file.

mod find;

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

pub use find::{FoundRepo, find_repos};

use super::{JiraConfig, expand_home, is_host_name};
use crate::clean::clean_lines;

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

struct Talk<'a> {
    input: &'a mut dyn BufRead,
    output: &'a mut dyn Write,
}

/// Paths may hold anything, so all that is shown gets cleaned.
impl Talk<'_> {
    fn say(&mut self, text: &str) -> io::Result<()> {
        writeln!(self.output, "{}", clean_lines(text))
    }

    fn ask(&mut self, question: &str) -> Result<String, SetupError> {
        write!(self.output, "{}: ", clean_lines(question))?;
        self.output.flush()?;
        let mut answer = String::new();
        if self.input.read_line(&mut answer)? == 0 {
            return Err(SetupError::Cancelled);
        }
        Ok(answer.trim().to_string())
    }
}

/// Asks for what is needed and writes the settings. Never replaces a file.
pub fn run(
    target: &Target,
    input: &mut dyn BufRead,
    output: &mut dyn Write,
) -> Result<(), SetupError> {
    if target.file.symlink_metadata().is_ok() {
        return Err(SetupError::Exists(target.file.to_path_buf()));
    }
    let mut talk = Talk { input, output };
    talk.say("Jira and GitHub are not connected yet, so there is no login for now.")?;
    talk.say("This only saves your settings. To look around: cruisectl --demo\n")?;
    let jira = ask_jira(&mut talk)?;
    let found = ask_repos(&mut talk, target.home)?;
    let mut text = render_jira(&jira);
    for repo in &found {
        let path = shorten(&repo.path, target.home);
        let projects = talk.ask(&format!(
            "Jira projects for {path}, such as PAY, OPS (Enter for none)"
        ))?;
        text.push_str(&render_repo(&path, &projects));
    }
    write_new(target.file, &text)?;
    Ok(finish(&mut talk, target, !found.is_empty())?)
}

fn ask_jira(talk: &mut Talk) -> Result<JiraConfig, SetupError> {
    let site = loop {
        let site = talk.ask("Your Jira site, such as example.atlassian.net")?;
        if is_host_name(&site) {
            break site;
        }
        talk.say("Type the site without https://, like example.atlassian.net.")?;
    };
    let email = loop {
        let email = talk.ask("Your Jira email")?;
        if !email.is_empty() {
            break email;
        }
        talk.say("Please type your email.")?;
    };
    Ok(JiraConfig { site, email })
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

fn render_jira(jira: &JiraConfig) -> String {
    let (site, email) = (quoted(&jira.site), quoted(&jira.email));
    format!("[jira]\nsite = {site}\nemail = {email}\n")
}

fn render_repo(path: &str, projects: &str) -> String {
    let projects: Vec<String> = projects
        .split([',', ' '])
        .filter(|project| !project.is_empty())
        .map(quoted)
        .collect();
    format!(
        "\n[[repos]]\npath = {}\njira_projects = [{}]\nagents = []   # empty: no agent may see this code\n",
        quoted(path),
        projects.join(", ")
    )
}

fn write_new(file: &Path, text: &str) -> Result<(), SetupError> {
    if let Some(folder) = file.parent() {
        crate::paths::create_private_dir(folder)?;
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true).mode(0o600);
    let mut created: File = options.open(file).map_err(|error| match error.kind() {
        io::ErrorKind::AlreadyExists => SetupError::Exists(file.to_path_buf()),
        _ => SetupError::Io(error),
    })?;
    // The umask may have taken away the owner's rights too.
    created.set_permissions(fs::Permissions::from_mode(0o600))?;
    if let Err(error) = created.write_all(text.as_bytes()) {
        // Half a file would stop the next setup, so take it away again.
        let _ = fs::remove_file(file);
        return Err(error.into());
    }
    Ok(())
}

fn finish(talk: &mut Talk, target: &Target, has_repos: bool) -> io::Result<()> {
    talk.say(&format!(
        "\nSaved your settings to {}",
        target.file.display()
    ))?;
    if has_repos {
        talk.say("No agent may see your code yet. List agents for a repo to allow them.")?;
    }
    talk.say("Look around with sample data: cruisectl --demo")
}

#[cfg(test)]
#[path = "setup_tests.rs"]
mod tests;

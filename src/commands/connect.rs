//! Connects the accounts of the user. A token is tested before anything is
//! saved.

mod board;
mod github;
mod token;

use std::io;

use tokio::runtime::Runtime;

use super::background::{Told, ask, runtime, tell_of_login};
use super::{Context, say};
use crate::cli::Service;
use crate::config::edit::complete;
use crate::config::setup::{self, SetupError, Target, ask_account};
use crate::config::{Config, JiraConfig, TokenFrom, explain};
use crate::domain::Person;
use crate::engine::github_account::repos_on_github;
use crate::files;
use crate::files::is_missing;
use crate::jira::{Client, connect_over};
use crate::paths::{Paths, create_private_dir};
use crate::ports::{LoginProblem, PortError};
use crate::secrets::jira::entry;
use crate::secrets::{Secret, variable};
use board::pick_board;
use token::{Source, Token};

/// Too many wrong logins block an account.
const MOST_TRIES: usize = 3;
const INTRO: &str = "This connects your Jira account. To look around first: cruisectl --demo\n\
    You need an API token from https://id.atlassian.com/manage-profile/security/api-tokens\n";

/// This file beside the data says that the user doesn't want to be asked.
const NOT_NOW: &str = "jira-not-now";

/// A token that Jira accepted.
struct Accepted {
    jira: JiraConfig,
    client: Client,
    token: Token,
}

pub(super) fn set_up(context: &mut Context) -> Result<(), String> {
    if has_board(context)? {
        let flags = &context.flags;
        let jira = "Your settings have a Jira board already. For a new token, run:";
        say(context, &format!("{jira} cruisectl login jira{flags}"))?;
        return github::set_up(context);
    }
    add_missing(context)?;
    github::set_up(context)?;
    let flags = &context.flags;
    let next = format!("Jira is connected. To see your board, run: cruisectl{flags}");
    say(context, &next)
}

/// Whether Jira is there already, and something is left to do for GitHub.
fn has_board(context: &Context) -> Result<bool, String> {
    if is_missing(&context.paths.config_file) {
        return Ok(false);
    }
    let config = load(context)?;
    let has_board = config
        .jira
        .as_ref()
        .is_some_and(|jira| jira.board.is_some());
    Ok(has_board && !repos_on_github(&config).is_empty())
}

/// Asks for all that is missing in the settings, and tests it.
fn add_missing(context: &mut Context) -> Result<(), String> {
    let file = &context.paths.config_file;
    let settings = if is_missing(file) {
        None
    } else {
        Some(load(context)?)
    };
    let known = settings.as_ref().and_then(|settings| settings.jira.clone());
    if known.as_ref().is_some_and(|jira| jira.board.is_some()) {
        let exists = SetupError::Exists(file.clone());
        let flags = &context.flags;
        return Err(format!(
            "{exists} For a new token, run: cruisectl login jira{flags}"
        ));
    }
    if !context.interactive {
        return Err(needs_terminal(context, known.is_some()));
    }
    if settings.is_none() {
        say(context, INTRO)?;
    }
    let runtime = runtime()?;
    let accepted = connect(context, &runtime, known.as_ref())?;
    let board = pick_board(context, &runtime, &accepted.client)?;
    let jira = JiraConfig {
        board: Some(board),
        ..accepted.jira
    };
    save_settings(context, &jira, settings.is_none())?;
    let Token { secret, source } = accepted.token;
    if source == Source::Typed {
        token::save(context, Service::Jira, &entry(&jira, &secret))?;
    }
    let told = tell_of_login(context, Service::Jira)?;
    if source == Source::Variable && matches!(told, Told::Engine(_)) {
        // It has the environment of its own start.
        let (variable, flags) = (variable(Service::Jira), &context.flags);
        let note = format!(
            "The running engine only has {variable} if it was started with it. \
             If not, run: cruisectl stop{flags}"
        );
        say(context, &note)?;
    }
    Ok(())
}

fn load(context: &Context) -> Result<Config, String> {
    let file = &context.paths.config_file;
    Config::load(file).map_err(|problems| explain(file, &problems, &context.flags))
}

fn needs_terminal(context: &Context, has_account: bool) -> String {
    let missing = if has_account {
        "your Jira board"
    } else {
        "your Jira site, email, token and board"
    };
    let flags = &context.flags;
    format!("Setup has to ask for {missing}. In a terminal, run: cruisectl setup{flags}")
}

fn save_settings(context: &mut Context, jira: &JiraConfig, is_new: bool) -> Result<(), String> {
    let (file, home) = (&context.paths.config_file, context.home);
    if is_new {
        let target = Target { file, home };
        let written = setup::run(&target, jira, &mut context.talk());
        return written.map_err(|error| error.to_string());
    }
    complete(file, home, jira).map_err(|error| error.to_string())?;
    say(context, &format!("Added it to {}", file.display()))
}

/// Logs in with what is known, and asks for the rest. A typing mistake can be
/// corrected.
fn connect(
    context: &mut Context,
    runtime: &Runtime,
    known: Option<&JiraConfig>,
) -> Result<Accepted, String> {
    let mut before = None;
    for tries in 1..=MOST_TRIES {
        let jira = match known {
            Some(jira) => jira.clone(),
            None => ask_account(&mut context.talk(), before.as_ref())
                .map_err(|error| error.to_string())?,
        };
        let found = if tries == 1 {
            token::find(context, runtime, &jira, known.is_some())?
        } else {
            None
        };
        let Token { secret, source } = match found {
            Some(token) => token,
            None => token::insist(context)?,
        };
        let error = match log_in(context, runtime, &jira, &secret) {
            Ok((client, me)) => {
                say(context, &format!("Logged in as {}.", me.name))?;
                return Ok(Accepted {
                    jira,
                    client,
                    token: Token { secret, source },
                });
            }
            Err(error) => error,
        };
        if tries == MOST_TRIES || !may_be_a_mistake(&error, known.is_some()) {
            return Err(nothing_saved(error, &context.flags));
        }
        let error = error.in_profile(&context.flags);
        say(context, &format!("{error}\n\nYou can try again here.\n"))?;
        before = Some(jira);
    }
    Err(token::NONE.to_string())
}

/// Whether other answers could help.
fn may_be_a_mistake(error: &PortError, has_account: bool) -> bool {
    match error {
        PortError::Login { problem, .. } => {
            matches!(problem, LoginProblem::Rejected | LoginProblem::MissingScope)
        }
        // Such as a site that doesn't exist.
        PortError::Refused(_) => !has_account,
        _ => false,
    }
}

/// The text comes last, as it can end with a command.
fn nothing_saved(error: PortError, flags: &str) -> String {
    format!("Nothing was saved. {}", error.in_profile(flags))
}

fn log_in(
    context: &mut Context,
    runtime: &Runtime,
    jira: &JiraConfig,
    token: &Secret,
) -> Result<(Client, Person), PortError> {
    // It only informs, so a failure does not matter.
    let _ = say(context, "Asking Jira...");
    let web = (context.web)()?;
    runtime.block_on(connect_over(web, &jira.site, &jira.email, token))
}

/// Replaces the token of a service, but only by one that works.
pub(super) fn login(
    context: &mut Context,
    service: Service,
    from_pipe: bool,
) -> Result<(), String> {
    match service {
        Service::Jira => login_to_jira(context, from_pipe),
        Service::Github => github::login(context, from_pipe),
    }
}

/// Whether the settings let cruisectl use the login of gh. Unreadable ones don't
/// say that they don't.
pub(super) fn uses_gh(context: &Context) -> bool {
    load(context).map_or(true, |config| config.github.token != TokenFrom::Own)
}

fn login_to_jira(context: &mut Context, from_pipe: bool) -> Result<(), String> {
    let jira = account(context)?;
    let token = token::new(context, Service::Jira, from_pipe)?;
    let runtime = runtime()?;
    let accepted = log_in(context, &runtime, &jira, &token);
    let (_, me) = accepted.map_err(|error| nothing_saved(error, &context.flags))?;
    say(context, &format!("Logged in as {}.", me.name))?;
    token::save(context, Service::Jira, &entry(&jira, &token))?;
    tell_of_login(context, Service::Jira)?;
    if jira.board.is_none() {
        let flags = &context.flags;
        let next = format!("To choose your board, run: cruisectl setup{flags}");
        say(context, &next)?;
    }
    Ok(())
}

fn account(context: &Context) -> Result<JiraConfig, String> {
    let file = &context.paths.config_file;
    let jira = if is_missing(file) {
        None
    } else {
        load(context)?.jira
    };
    let flags = &context.flags;
    jira.ok_or_else(|| {
        format!("Your settings have no Jira account yet. To add it, run: cruisectl setup{flags}")
    })
}

/// Offers to add what the settings lack, before the UI opens. After a no, the
/// Jira screens say how to do it. A missing token is none of it: only the engine
/// asks the keyring at a start.
pub(super) fn offer(context: &mut Context, config: &Config) -> Result<(), String> {
    let question = match &config.jira {
        None => "Jira isn't connected yet. Connect it now? [Y/n] ",
        Some(jira) if jira.board.is_none() => {
            "Your settings have no Jira board yet. Choose it now? [Y/n] "
        }
        Some(_) => return Ok(()),
    };
    if context.paths.data_dir.join(NOT_NOW).exists() {
        return Ok(());
    }
    let answer = ask(context, question)
        .map_err(|error| format!("Could not read the answer: {}. Try again.", error.kind()))?;
    // Without a line end, the input is over.
    let is_yes = ["", "y", "yes"].contains(&answer.trim().to_lowercase().as_str());
    if !answer.is_empty() && is_yes {
        return add_missing(context);
    }
    if let Err(error) = remember_no(context.paths) {
        let note = "Could not remember that, so the next start asks again";
        say(context, &format!("{note}: {}.", error.kind()))?;
    }
    Ok(())
}

fn remember_no(paths: &Paths) -> io::Result<()> {
    create_private_dir(&paths.data_dir)?;
    files::replace(&paths.data_dir.join(NOT_NOW), "")
}

#[cfg(test)]
mod tests;

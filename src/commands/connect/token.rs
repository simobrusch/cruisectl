//! Where a token comes from, and where it is kept.

use std::io::{self, BufRead, Read};

use tokio::runtime::Runtime;
use zeroize::Zeroizing;

use super::super::background::ask;
use super::super::{Context, name_of, say};
use super::MOST_TRIES;
use crate::cli::Service;
use crate::config::JiraConfig;
use crate::secrets::jira::{JiraToken, token_for};
use crate::secrets::{Reading, Secret, from_env, or_variable, variable, within};

pub(super) const NONE: &str = "No token was given. Nothing was saved.";
const NEEDS_PIPE: &str = "--token-stdin needs a pipe, such as from a password manager. \
    To type the token, leave it out.";
const TOO_LONG: &str = "The first line of the input is too long for a token.";
/// Far more than any token has, in bytes.
const LONGEST_LINE: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Source {
    Typed,
    Keyring,
    Variable,
}

pub(super) struct Token {
    pub secret: Secret,
    pub source: Source,
}

/// The token that the engine would use for this account, if there is one.
/// `is_saved` if the account is in the settings already.
pub(super) fn find(
    context: &mut Context,
    runtime: &Runtime,
    jira: &JiraConfig,
    is_saved: bool,
) -> Result<Option<Token>, String> {
    let service = Service::Jira;
    let reading = Reading::start(context.store.clone(), service);
    let stored = runtime.block_on(reading.answer());
    let found = match token_for(jira, stored, context.env) {
        Ok(found) => found,
        Err(error) if is_saved => return Err(or_variable(error, service)),
        // Saving the token says so again, and by then the settings are there.
        Err(_) => JiraToken::Missing,
    };
    let variable = variable(service);
    Ok(match found {
        JiraToken::Stored(secret) => {
            let has_both = from_env(service, context.env).is_some();
            let other = format!(", not the one in {variable}");
            let other = if has_both { &*other } else { "" };
            say(context, &format!("Using the token in your keyring{other}."))?;
            let source = Source::Keyring;
            Some(Token { secret, source })
        }
        JiraToken::Variable(secret) => {
            if !(is_saved || may_use_variable(context, jira)?) {
                return Ok(None);
            }
            say(context, &format!("Using the token in {variable}."))?;
            let source = Source::Variable;
            Some(Token { secret, source })
        }
        JiraToken::Foreign => {
            say(
                context,
                "The token in your keyring belongs to another account.",
            )?;
            None
        }
        JiraToken::Missing => None,
    })
}

/// The variable names no account, and what was typed may be a mistake.
fn may_use_variable(context: &mut Context, jira: &JiraConfig) -> Result<bool, String> {
    let JiraConfig { site, email, .. } = jira;
    let variable = variable(Service::Jira);
    let question = format!("Use the token in {variable} for {email} at {site}? [Y/n] ");
    let answer = ask(context, &question).map_err(|error| cannot_read(&error))?;
    let is_yes = ["", "y", "yes"].contains(&&*answer.trim().to_lowercase());
    // Without a line end, the input is over.
    Ok(!answer.is_empty() && is_yes)
}

fn cannot_read(error: &io::Error) -> String {
    format!("Could not read the token: {}. Try again.", error.kind())
}

/// Asks for a token without showing it. `None` if nothing was typed.
fn typed(context: &mut Context, service: Service) -> Result<Option<Secret>, String> {
    let name = name_of(service);
    let question = format!("{name} API token (it is not shown): ");
    write!(context.output, "{question}")
        .and_then(|()| context.output.flush())
        .map_err(|error| cannot_read(&error))?;
    let token = (context.hidden)().map_err(|error| cannot_read(&error))?;
    let token = Zeroizing::new(token);
    let token = token.trim();
    Ok((!token.is_empty()).then(|| Secret::new(token)))
}

/// Asks for the token for Jira until there is one, but not forever.
pub(super) fn insist(context: &mut Context) -> Result<Token, String> {
    for tries in 1..=MOST_TRIES {
        if let Some(secret) = typed(context, Service::Jira)? {
            let source = Source::Typed;
            return Ok(Token { secret, source });
        }
        if tries < MOST_TRIES {
            say(context, "Please type or paste the token.")?;
        }
    }
    Err(NONE.to_string())
}

/// The first line of the input, such as from a password manager.
fn from_pipe(context: &mut Context) -> Result<Secret, String> {
    if context.interactive {
        return Err(NEEDS_PIPE.to_string());
    }
    // It never has to grow, which would leave copies behind.
    let mut line = Zeroizing::new(String::with_capacity(LONGEST_LINE));
    let mut input = (&mut *context.input).take(LONGEST_LINE as u64);
    let read = input.read_line(&mut line);
    if read.map_err(|error| cannot_read(&error))? == LONGEST_LINE {
        return Err(TOO_LONG.to_string());
    }
    let token = line.trim();
    if token.is_empty() {
        return Err(NONE.to_string());
    }
    Ok(Secret::new(token))
}

/// Without a terminal, a token comes from the environment, or from a pipe if
/// that was asked for.
pub(super) fn new(
    context: &mut Context,
    service: Service,
    is_piped: bool,
) -> Result<Secret, String> {
    if is_piped {
        return from_pipe(context);
    }
    if context.interactive {
        return typed(context, service)?.ok_or_else(|| NONE.to_string());
    }
    let (name, variable) = (name_of(service), variable(service));
    from_env(service, context.env).ok_or_else(|| {
        format!(
            "There is no terminal to type the {name} token. Log in from a terminal, \
             pipe the token into this with --token-stdin, or set {variable}."
        )
    })
}

/// `entry` is what the keyring keeps for this service.
pub(super) fn save(context: &mut Context, service: Service, entry: &Secret) -> Result<(), String> {
    let (store, entry) = (context.store.clone(), entry.clone());
    let saved = within(context.keyring_limit, move || store.set(service, &entry));
    saved.map_err(|error| or_variable(error, service))?;
    let name = name_of(service);
    say(context, &format!("Saved your {name} token in the keyring."))
}

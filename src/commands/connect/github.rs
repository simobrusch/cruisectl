//! Connects GitHub, with the login of gh or with a token of the user.

use std::fs;
use std::path::Path;

use serde::de::IgnoredAny;
use tokio::runtime::Runtime;

use super::super::background::{runtime, tell_of_login};
use super::super::{Context, is_missing, say};
use super::{load, nothing_saved, token};
use crate::cli::Service;
use crate::config::{GitHubConfig, TokenFrom};
use crate::engine::github_account::{Ways, repos_on_github};
use crate::engine::log::Hidden;
use crate::github::{Connected, Failed, Reader, Source, Wanted};
use crate::ports::PortError;
use crate::secrets::github::entry;
use crate::secrets::{Reading, Secret};

/// Saves a token, but only one that works and belongs to the right person.
pub(super) fn login(context: &mut Context, from_pipe: bool) -> Result<(), String> {
    let github = if is_missing(&context.paths.config_file) {
        GitHubConfig::default()
    } else {
        load(context)?.github
    };
    let token = token::new(context, Service::Github, from_pipe)?;
    let runtime = runtime()?;
    let accepted = log_in(
        context,
        &runtime,
        &github,
        TokenFrom::Own,
        Some(token.clone()),
    );
    let accepted = accepted.map_err(|error| nothing_saved(error.into(), &context.flags))?;
    say(context, &format!("Logged in as {}.", accepted.me.name))?;
    warn(context, &accepted)?;
    token::save(context, Service::Github, &entry(&github.host, &token))?;
    tell_of_login(context, Service::Github)?;
    if github.token == TokenFrom::Own {
        return Ok(());
    }
    // The engine does the same, so the user learns now what it will use.
    let first = log_in(context, &runtime, &github, github.token, Some(token));
    let why = match first {
        Ok(first) if first.source == Source::Own => return Ok(()),
        Ok(first) => format!(
            "gh is logged in as {}, and cruisectl uses that first.",
            first.me.name
        ),
        Err(error) => format!("cruisectl asks gh first, and that doesn't work: {error}"),
    };
    let file = &context.paths.config_file;
    let how = if has_table(file) {
        format!("set login = \"own\" below [github] in {}", file.display())
    } else {
        let file = file.display();
        format!("add this to {file}:\n[github]\nlogin = \"own\"")
    };
    let next = format!(
        "{why}\nTo use your token instead, {how}\n\
         If cruisectl is running, sync once with :sync after that."
    );
    say(context, &next)
}

/// Whether the settings have a table for GitHub. A second one would be a mistake.
fn has_table(settings: &Path) -> bool {
    let text = fs::read_to_string(settings).unwrap_or_default();
    let table = text.parse::<toml::Table>();
    table.is_ok_and(|table| table.contains_key("github"))
}

/// Shows as whom GitHub is used and which repos can't be read. Jira works without
/// it, so nothing here is a failure.
pub(super) fn set_up(context: &mut Context) -> Result<(), String> {
    let config = load(context)?;
    let repos = repos_on_github(&config);
    if repos.is_empty() {
        return Ok(());
    }
    let runtime = runtime()?;
    say(context, "Asking GitHub...")?;
    let connected = match connect(context, &runtime, &config.github) {
        Ok(connected) => connected,
        Err(error) => {
            let why = match error.in_profile(&context.flags) {
                PortError::NotConnected { next, .. } => next,
                other => other.to_string(),
            };
            return say(context, &format!("GitHub is not connected yet. {why}"));
        }
    };
    let how = match connected.source {
        Source::Gh => "the login of gh",
        Source::Own => "your own token",
    };
    let name = &connected.me.name;
    say(
        context,
        &format!("GitHub is connected as {name}, with {how}."),
    )?;
    warn(context, &connected)?;
    let reader = Reader::new(connected.client);
    for repo in repos {
        if let Err(error) = runtime.block_on(try_to_read(&reader, &repo)) {
            say(context, &format!("{repo} can't be read: {error}"))?;
        }
    }
    Ok(())
}

async fn try_to_read(reader: &Reader, repo: &str) -> Result<(), Failed> {
    let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
    let path = ["repos", owner, name];
    reader.get::<IgnoredAny>(&path, &[]).await.map(drop)
}

/// The same login as the engine's, with the same texts if it fails.
fn connect(
    context: &Context,
    runtime: &Runtime,
    github: &GitHubConfig,
) -> Result<Connected, PortError> {
    let stored = (github.token != TokenFrom::Gh).then(|| {
        let reading = Reading::start(context.store.clone(), Service::Github);
        runtime.block_on(reading.answer())
    });
    let ways = Ways::new(github, stored, context.env, &context.flags)?;
    let connected = runtime.block_on((context.github)(ways.wanted));
    connected.map_err(|error| Ways::explained(ways.why_not_own, error))
}

fn warn(context: &mut Context, connected: &Connected) -> Result<(), String> {
    let warning = connected.abilities.warning();
    warning.map_or(Ok(()), |warning| say(context, warning))
}

fn log_in(
    context: &Context,
    runtime: &Runtime,
    github: &GitHubConfig,
    from: TokenFrom,
    own: Option<Secret>,
) -> Result<Connected, Failed> {
    let wanted = Wanted {
        host: github.host.clone(),
        user: github.user.clone(),
        from,
        own,
        hidden: Hidden::default(),
        old: None,
    };
    runtime.block_on((context.github)(wanted))
}

//! Connects GitHub, with the login of gh or with a token of the user.

use serde::de::IgnoredAny;
use tokio::runtime::Runtime;

use super::super::background::{runtime, tell_of_login};
use super::super::{Context, is_missing, say};
use super::{load, nothing_saved, token};
use crate::cli::Service;
use crate::config::{Config, GitHubConfig, TokenFrom};
use crate::engine::github_account::repos_on_github;
use crate::github::{Connected, Failed, Reader, Source, Wanted};
use crate::ports::PortError;
use crate::secrets::{Reading, Secret, choose};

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
    token::save(context, Service::Github, &token)?;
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
    let file = context.paths.config_file.display();
    let next = format!(
        "{why}\nTo use your token instead, write this into {file}:\n[github]\nlogin = \"own\""
    );
    say(context, &next)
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
    let own = own_token(context, &runtime, &config);
    say(context, "Asking GitHub...")?;
    let from = config.github.token;
    let connected = match log_in(context, &runtime, &config.github, from, own) {
        Ok(connected) => connected,
        Err(error) => {
            let error = PortError::from(error).in_profile(&context.flags);
            return say(context, &format!("GitHub is not connected yet: {error}"));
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

/// A keyring that fails is no reason to stop, as gh may have a login.
fn own_token(context: &Context, runtime: &Runtime, config: &Config) -> Option<Secret> {
    if config.github.token == TokenFrom::Gh {
        return None;
    }
    let service = Service::Github;
    let reading = Reading::start(context.store.clone(), service);
    let stored = runtime.block_on(reading.answer());
    choose(stored, service, context.env).ok().flatten()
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
    };
    runtime.block_on((context.github)(wanted))
}

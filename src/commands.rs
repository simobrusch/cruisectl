//! What each command does.

mod background;
mod connect;
mod start;
mod typing;

use std::io::{self, BufRead, IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use crate::clean::clean_lines;
use crate::cli::{Cli, Command, Service};
use crate::config::setup::Talk;
use crate::github::{Connecting, Wanted, connect as connect_to_github};
use crate::jira::Web;
use crate::paths::{PathError, Paths, Profile};
use crate::ports::PortError;
use crate::secrets::{
    KEYRING_LIMIT, Keyring, SecretError, SecretStore, from_env, variable, within,
};
use background::Told;

const DEMO_NEEDS_NOTHING: &str = "Demo mode needs no setup or login. Run: cruisectl --demo";

/// Everything a command reaches outside the program.
struct Context<'a> {
    paths: &'a Paths,
    /// The profile as an option for the commands in messages, or empty.
    flags: String,
    home: Option<&'a Path>,
    /// Whether the standard input is a terminal.
    interactive: bool,
    /// Whether the standard output is a terminal.
    has_screen: bool,
    input: &'a mut dyn BufRead,
    output: &'a mut dyn Write,
    /// Reads a line from the terminal without showing it.
    hidden: &'a dyn Fn() -> io::Result<String>,
    store: Arc<dyn SecretStore>,
    /// How long the keyring may take to save or to delete a token.
    keyring_limit: Duration,
    /// How long a running engine may take to hear of a new login.
    tell_limit: Duration,
    /// How long an engine that says goodbye may take to end.
    leave_limit: Duration,
    env: &'a dyn Fn(&str) -> Option<String>,
    /// The way to Jira.
    web: &'a dyn Fn() -> Result<Web, PortError>,
    /// The way to GitHub.
    github: &'a dyn Fn(Wanted) -> Connecting,
}

impl Context<'_> {
    fn talk(&mut self) -> Talk<'_> {
        Talk {
            input: self.input,
            output: self.output,
        }
    }
}

/// Runs the command with the real terminal, folders and keyring.
pub fn run(cli: &Cli) -> ExitCode {
    // It runs in a sandbox, where none of the folders below exist.
    if let Some(Command::OpenNetwork { ports }) = &cli.command {
        return open_network(ports);
    }
    let result = profile_of(cli)
        .and_then(|profile| Ok((Paths::for_profile(&profile)?, profile)))
        .map_err(|error| error.to_string())
        .and_then(|(paths, profile)| {
            let stdin = io::stdin();
            let home = std::env::home_dir();
            let mut context = Context {
                paths: &paths,
                flags: profile_flags(&profile),
                home: home.as_deref(),
                interactive: stdin.is_terminal(),
                has_screen: io::stdout().is_terminal(),
                input: &mut stdin.lock(),
                output: &mut io::stdout(),
                hidden: &typing::read_hidden,
                store: Arc::new(Keyring::new(profile.name())),
                keyring_limit: KEYRING_LIMIT,
                tell_limit: background::TELL_LIMIT,
                leave_limit: background::LEAVE_LIMIT,
                env: &|name| std::env::var(name).ok(),
                web: &Web::new,
                github: &|wanted| Box::pin(connect_to_github(wanted)),
            };
            dispatch(cli, &mut context)
        });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{}", clean_lines(&message));
            ExitCode::FAILURE
        }
    }
}

fn open_network(ports: &[u16]) -> ExitCode {
    match crate::pty::open_network(ports) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Only the engine can use this command: {}.", error.kind());
            ExitCode::FAILURE
        }
    }
}

fn profile_of(cli: &Cli) -> Result<Profile, PathError> {
    match &cli.profile {
        Some(name) => Profile::parse(name),
        None if cli.demo => Ok(Profile::demo()),
        None => Ok(Profile::default()),
    }
}

fn dispatch(cli: &Cli, context: &mut Context) -> Result<(), String> {
    match cli.command {
        Some(Command::OpenNetwork { .. }) => Ok(()),
        Some(Command::Setup | Command::Login { .. } | Command::Logout { .. }) if cli.demo => {
            Err(DEMO_NEEDS_NOTHING.to_string())
        }
        Some(Command::Setup) => connect::set_up(context),
        Some(Command::Login {
            service,
            token_stdin,
        }) => connect::login(context, service, token_stdin),
        Some(Command::Logout { service }) => logout(context, service),
        Some(Command::Engine) => background::engine(context, cli.demo),
        Some(Command::Stop { force }) => background::stop(context, force, cli.demo),
        None if !(cli.demo || context.interactive) && is_missing(&context.paths.config_file) => {
            let flags = &context.flags;
            Err(format!(
                "No settings yet. In a terminal, run: cruisectl setup{flags}"
            ))
        }
        None => start::start(context, cli.demo),
    }
}

fn profile_flags(profile: &Profile) -> String {
    if *profile == Profile::default() {
        return String::new();
    }
    // Its name is reserved, so no command takes it.
    if *profile == Profile::demo() {
        return " --demo".into();
    }
    format!(" --profile {}", profile.name())
}

fn is_missing(file: &Path) -> bool {
    matches!(file.symlink_metadata(), Err(error) if error.kind() == io::ErrorKind::NotFound)
}

fn name_of(service: Service) -> &'static str {
    match service {
        Service::Jira => "Jira",
        Service::Github => "GitHub",
    }
}

fn cannot_write(error: &io::Error) -> String {
    format!("Could not write to the terminal: {}.", error.kind())
}

/// Paths and errors may hold anything, so all that is shown gets cleaned.
fn say(context: &mut Context, text: &str) -> Result<(), String> {
    writeln!(context.output, "{}", clean_lines(text)).map_err(|error| cannot_write(&error))
}

fn logout(context: &mut Context, service: Service) -> Result<(), String> {
    let store = context.store.clone();
    let deleted = within(context.keyring_limit, move || store.delete(service));
    // Even if there was no token: the engine may know one from before.
    let told = background::tell_of_logout(context, service)?;
    let left = if told == Told::Nobody {
        background::forget(context, service)
    } else {
        Ok(())
    };
    let result = match left {
        _ if told == Told::Stranger => Err(still_logged_in(deleted, service, &context.flags)),
        Ok(()) => say_logged_out(context, service, deleted, told),
        Err(left) => Err(data_are_left(deleted, &left)),
    };
    if service == Service::Github && result.is_ok() && connect::uses_gh(context) {
        let note =
            "If gh is logged in, cruisectl still uses that. To end it too, run: gh auth logout";
        say(context, note)?;
    }
    // The variable matters even if the keyring failed: it is used then.
    if from_env(service, context.env).is_some() {
        let variable = variable(service);
        // After a failure the keyring may still hold a token, so unsetting is not enough.
        let advice = if result.is_ok() {
            " Unset it to log out."
        } else {
            ""
        };
        let note = format!("{variable} is still set and will be used.{advice}");
        say(context, &note)?;
    }
    result
}

/// `deleted` is whether there was a token.
fn say_logged_out(
    context: &mut Context,
    service: Service,
    deleted: Result<bool, SecretError>,
    told: Told,
) -> Result<(), String> {
    let name = name_of(service);
    let go_on = match told {
        Told::Engine(1) => " 1 session goes on.",
        Told::Engine(count @ 2..) => &format!(" {count} sessions go on."),
        _ => "",
    };
    match deleted {
        Ok(true) => say(context, &format!("Logged out of {name}.{go_on}")),
        Ok(false) => say(
            context,
            &format!("You were not logged in to {name}.{go_on}"),
        ),
        // Even a slow keyring may still delete it.
        Err(error) => Err(format!("{error} Your token may still be in the keyring.")),
    }
}

/// `left` says where the data still are.
fn data_are_left(deleted: Result<bool, SecretError>, left: &str) -> String {
    match deleted {
        Ok(true) => format!("The token is removed from the keyring, but {left}"),
        Ok(false) => format!("There was no token in the keyring, but {left}"),
        Err(error) => {
            format!("{error} Your token may still be in the keyring, and {left}")
        }
    }
}

/// The engine can't be told, so only its end is a logout.
fn still_logged_in(deleted: Result<bool, SecretError>, service: Service, flags: &str) -> String {
    let name = name_of(service).to_lowercase();
    let why = match deleted {
        Ok(true) => {
            "The token is removed from the keyring, but the running engine is still logged in."
        }
        Ok(false) => {
            "There was no token in the keyring, but the running engine may still be logged in."
        }
        Err(error) => &format!(
            "{error} Your token may still be in the keyring, and the running engine may still \
             be logged in."
        ),
    };
    format!("{why} Run: cruisectl stop{flags}, then: cruisectl logout {name}{flags}")
}

#[cfg(test)]
mod tests;

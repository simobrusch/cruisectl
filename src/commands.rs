//! What each command does.

mod background;
mod start;

use std::io::{self, BufRead, IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;

use crate::clean::clean_lines;
use crate::cli::{Cli, Command, Service};
use crate::config::setup::{self, Target};
use crate::paths::{Paths, Profile};
use crate::secrets::{Keyring, Secret, SecretStore, from_env, variable};

const DEMO_NEEDS_NOTHING: &str = "Demo mode needs no setup or login. Run: cruisectl --demo";

/// Everything a command reaches outside the program.
struct Context<'a> {
    paths: &'a Paths,
    home: Option<&'a Path>,
    /// Whether the standard input is a terminal.
    interactive: bool,
    /// Whether the standard output is a terminal.
    has_screen: bool,
    input: &'a mut dyn BufRead,
    output: &'a mut dyn Write,
    /// Reads a line from the terminal without showing it.
    hidden: &'a dyn Fn() -> io::Result<String>,
    store: &'a dyn SecretStore,
    env: &'a dyn Fn(&str) -> Option<String>,
}

/// Runs the command with the real terminal, folders and keyring.
pub fn run(cli: &Cli) -> ExitCode {
    let profile = match &cli.profile {
        Some(name) => Profile::parse(name),
        None if cli.demo => Ok(Profile::demo()),
        None => Ok(Profile::default()),
    };
    let result = profile
        .and_then(|profile| Ok((Paths::for_profile(&profile)?, profile)))
        .map_err(|error| error.to_string())
        .and_then(|(paths, profile)| {
            let stdin = io::stdin();
            let home = std::env::home_dir();
            let mut context = Context {
                paths: &paths,
                home: home.as_deref(),
                interactive: stdin.is_terminal(),
                has_screen: io::stdout().is_terminal(),
                input: &mut stdin.lock(),
                output: &mut io::stdout(),
                hidden: &rpassword::read_password,
                store: &Keyring::new(profile.name()),
                env: &|name| std::env::var(name).ok(),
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

fn dispatch(cli: &Cli, context: &mut Context) -> Result<(), String> {
    let flags = profile_flags(cli.profile.as_deref());
    match cli.command {
        Some(Command::Setup | Command::Login { .. } | Command::Logout { .. }) if cli.demo => {
            Err(DEMO_NEEDS_NOTHING.to_string())
        }
        Some(Command::Setup) => set_up(context),
        Some(Command::Login { service }) => login(context, service),
        Some(Command::Logout { service }) => logout(context, service),
        Some(Command::Engine) => background::engine(context, cli.demo),
        Some(Command::Stop { force }) => {
            // The agents of a demo are made up, so nothing is lost.
            background::stop(context, force || cli.demo, &flags)
        }
        None if !cli.demo && is_missing(&context.paths.config_file) => {
            if !context.interactive {
                return Err(format!(
                    "No settings yet. In a terminal, run: cruisectl setup{flags}"
                ));
            }
            set_up(context)
        }
        None => start::start(context, cli.demo),
    }
}

fn profile_flags(profile: Option<&str>) -> String {
    profile.map_or_else(String::new, |name| format!(" --profile {name}"))
}

fn is_missing(file: &Path) -> bool {
    matches!(file.symlink_metadata(), Err(error) if error.kind() == io::ErrorKind::NotFound)
}

fn set_up(context: &mut Context) -> Result<(), String> {
    let target = Target {
        file: &context.paths.config_file,
        home: context.home,
    };
    setup::run(&target, context.input, context.output).map_err(|error| error.to_string())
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

fn read_token(context: &mut Context, service: Service) -> io::Result<String> {
    if !context.interactive {
        let mut line = String::new();
        context.input.read_line(&mut line)?;
        return Ok(line);
    }
    let name = name_of(service);
    write!(context.output, "{name} API token (it is not shown): ")?;
    context.output.flush()?;
    (context.hidden)()
}

fn login(context: &mut Context, service: Service) -> Result<(), String> {
    let token = read_token(context, service)
        .map_err(|error| format!("Could not read the token: {}. Try again.", error.kind()))?;
    let token = token.trim();
    if token.is_empty() {
        return Err("No token was given. Nothing was saved.".to_string());
    }
    let (name, variable) = (name_of(service), variable(service));
    context
        .store
        .set(service, &Secret::new(token))
        .map_err(|error| format!("{error} Without a keyring, set {variable} instead."))?;
    say(context, &format!("Saved your {name} token in the keyring."))
}

fn logout(context: &mut Context, service: Service) -> Result<(), String> {
    let name = name_of(service);
    let result = match context.store.delete(service) {
        Ok(true) => say(context, &format!("Logged out of {name}.")),
        Ok(false) => say(context, &format!("You were not logged in to {name}.")),
        Err(error) => Err(format!("{error} Nothing was removed.")),
    };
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

#[cfg(test)]
mod tests;

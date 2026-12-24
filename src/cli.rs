//! Command line arguments.

use std::ffi::OsString;

use clap::{CommandFactory, Parser, Subcommand, ValueEnum, error::ErrorKind};
use serde::{Deserialize, Serialize};

/// Jira stories, GitHub pull requests, pipelines and coding agents in one place.
#[derive(Debug, Parser)]
#[command(version)]
pub struct Cli {
    /// Show sample data instead of connecting to Jira and GitHub
    #[arg(long, global = true, conflicts_with = "profile")]
    pub demo: bool,

    /// Use this profile
    #[arg(long, global = true, value_name = "NAME")]
    pub profile: Option<String>,

    #[command(subcommand)]
    pub command: Option<Command>,
}

impl Cli {
    /// Parses the arguments, including the program name.
    ///
    /// Clap misses the conflict between `--demo` and `--profile` when a command
    /// separates them, so it is checked again here.
    pub fn try_parse_checked<I, T>(args: I) -> Result<Self, clap::Error>
    where
        I: IntoIterator<Item = T>,
        T: Into<OsString> + Clone,
    {
        let cli = Self::try_parse_from(args)?;
        if cli.demo && cli.profile.is_some() {
            return Err(Self::command().error(
                ErrorKind::ArgumentConflict,
                "the argument '--demo' cannot be used with '--profile <NAME>'",
            ));
        }
        Ok(cli)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum Command {
    /// Run the background engine
    #[command(hide = true)]
    Engine,
    /// Open the network of a sandbox for the engine, from inside
    #[command(hide = true)]
    OpenNetwork {
        #[arg(required = true)]
        ports: Vec<u16>,
    },
    /// Stop the background process
    Stop {
        /// Stop even if agents or shells are running
        #[arg(long)]
        force: bool,
    },
    /// Set up a profile
    Setup,
    /// Log in to a service
    Login {
        service: Service,
        /// Read the token from a pipe, such as from a password manager
        #[arg(long)]
        token_stdin: bool,
    },
    /// Log out of a service
    Logout { service: Service },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
pub enum Service {
    Jira,
    Github,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_checked(std::iter::once("cruisectl").chain(args.iter().copied()))
    }

    #[test]
    fn definition_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn no_arguments_open_the_ui_without_a_profile() {
        let cli = parse(&[]).expect("should parse");

        assert!(!cli.demo);
        assert_eq!(cli.profile, None);
        assert_eq!(cli.command, None);
    }

    #[test]
    fn profile_takes_a_name() {
        let cli = parse(&["--profile", "work"]).expect("should parse");

        assert_eq!(cli.profile.as_deref(), Some("work"));
    }

    #[test]
    fn every_command_is_parsed() {
        let cases: [(&[&str], Command); 9] = [
            (&["engine"], Command::Engine),
            (
                &["open-network", "61217", "5432"],
                Command::OpenNetwork {
                    ports: vec![61217, 5432],
                },
            ),
            (&["stop"], Command::Stop { force: false }),
            (&["stop", "--force"], Command::Stop { force: true }),
            (&["setup"], Command::Setup),
            (
                &["login", "jira"],
                Command::Login {
                    service: Service::Jira,
                    token_stdin: false,
                },
            ),
            (
                &["login", "github", "--token-stdin"],
                Command::Login {
                    service: Service::Github,
                    token_stdin: true,
                },
            ),
            (
                &["logout", "jira"],
                Command::Logout {
                    service: Service::Jira,
                },
            ),
            (
                &["logout", "github"],
                Command::Logout {
                    service: Service::Github,
                },
            ),
        ];

        for (args, expected) in cases {
            let cli = parse(args).expect("should parse");

            assert_eq!(cli.command, Some(expected), "{args:?}");
        }
    }

    #[test]
    fn login_needs_a_known_service() {
        let missing = parse(&["login"]).expect_err("should fail");
        let unknown = parse(&["login", "gitlab"]).expect_err("should fail");

        assert_eq!(missing.kind(), ErrorKind::MissingRequiredArgument);
        assert_eq!(unknown.kind(), ErrorKind::InvalidValue);
    }

    #[test]
    fn flags_are_accepted_after_a_command() {
        let demo = parse(&["stop", "--demo"]).expect("should parse");
        let profile = parse(&["login", "jira", "--profile", "work"]).expect("should parse");

        assert!(demo.demo);
        assert_eq!(demo.command, Some(Command::Stop { force: false }));
        assert_eq!(profile.profile.as_deref(), Some("work"));
    }

    #[test]
    fn demo_and_profile_conflict_in_any_position() {
        let cases: [&[&str]; 4] = [
            &["--demo", "--profile", "work", "stop"],
            &["stop", "--demo", "--profile", "work"],
            &["--demo", "stop", "--profile", "work"],
            &["--profile", "work", "stop", "--demo"],
        ];

        for args in cases {
            let error = parse(args).expect_err("should fail");

            assert_eq!(error.kind(), ErrorKind::ArgumentConflict, "{args:?}");
        }
    }
}

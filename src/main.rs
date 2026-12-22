use std::process::ExitCode;

use cruisectl::cli::Cli;

fn main() -> ExitCode {
    // Parsing handles --help, --version and invalid arguments, and exits.
    match Cli::try_parse_checked(std::env::args_os()) {
        Ok(cli) => cruisectl::commands::run(&cli),
        Err(error) => error.exit(),
    }
}

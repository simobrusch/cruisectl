//! All the starts of a program that belong together.

use std::ffi::OsString;
use std::path::PathBuf;

use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::environment::may_pass;
use super::process::{End, Start, start};
use super::services::{check, in_environment};
use super::{AiError, Choice, Host, Launch, Output, Program, Writer};

pub(super) struct Talk<'a> {
    host: &'a Host,
    program: Program,
    file: PathBuf,
    /// Those of the user that the program gets.
    variables: Vec<(OsString, OsString)>,
    end: End<'a>,
}

impl<'a> Talk<'a> {
    pub fn new(
        host: &'a Host,
        program: Program,
        cancel: &'a CancellationToken,
    ) -> Result<Self, AiError> {
        let file = host.environment.find(program);
        Ok(Self {
            host,
            program,
            file: file.ok_or(AiError::NotInstalled(program))?,
            variables: host.environment.passed(program, &[]),
            end: End {
                cancel,
                deadline: Instant::now() + host.limits.answer,
            },
        })
    }

    pub fn program(&self) -> Program {
        self.program
    }

    /// From now on, the program also gets what the user agreed to.
    pub fn pass(&mut self, names: &[String]) {
        self.variables = self.host.environment.passed(self.program, names);
    }

    /// A question about the program itself, which has less time.
    pub async fn ask(&self, launch: &Launch) -> Result<Output, AiError> {
        let deadline = Instant::now() + self.host.limits.status;
        let deadline = deadline.min(self.end.deadline);
        self.start_until(launch, deadline).await
    }

    pub async fn start(&self, launch: &Launch) -> Result<Output, AiError> {
        self.start_until(launch, self.end.deadline).await
    }

    async fn start_until(&self, launch: &Launch, deadline: Instant) -> Result<Output, AiError> {
        let what = Start {
            host: self.host,
            program: self.program,
            file: &self.file,
            variables: &self.variables,
        };
        start(
            what,
            launch,
            End {
                deadline,
                ..self.end
            },
        )
        .await
    }
}

/// The names of all variables that the user agreed to pass on. Fails if there
/// is another service that the user hasn't agreed to.
pub(super) fn agreed(
    host: &Host,
    choice: &Choice,
    writer: &dyn Writer,
) -> Result<Vec<String>, AiError> {
    if let Some(name) = choice.variables.iter().find(|name| !may_pass(name)) {
        return Err(AiError::BadVariable(name.clone()));
    }
    let named = in_environment(&host.environment, choice)?;
    let all = [named.clone(), writer.services()?].concat();
    check(&all, choice)?;
    let services = named.into_iter().map(|service| service.setting);
    Ok(services.chain(choice.variables.iter().cloned()).collect())
}

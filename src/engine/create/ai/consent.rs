//! Which program writes, and whether the user agreed that it gets their texts.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::rules::Rules;
use super::{Account, AiDesk};
use crate::ai::{AiError, Choice, Login, Program, Service, Status};
use crate::domain::AiTarget;
use crate::engine::create::desk::on_disk;
use crate::files;

/// A program names its other services in up to this many steps.
const ROUNDS: usize = 4;

/// What the user said yes to. It counts for one account of Jira, since another
/// one can belong to another company.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Consent {
    account: Account,
    target: AiTarget,
    /// Before there were others, a yes was only about writing.
    #[serde(default, skip_serializing_if = "Purpose::is_write")]
    purpose: Purpose,
}

/// What a program gets the texts for. Each one shows it something else.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Purpose {
    #[default]
    Write,
    /// Whether a story can be started.
    Check,
}

impl Purpose {
    #[expect(clippy::trivially_copy_pass_by_ref, reason = "Serde calls it so")]
    fn is_write(&self) -> bool {
        *self == Self::Write
    }

    /// The start of the question, for a program and a project.
    fn question(self, name: &str, project: &str) -> String {
        match self {
            Self::Write => format!(
                "May {name} write stories for {project}? It gets your note, your template, and \
                 titles and texts of stories from Jira."
            ),
            Self::Check => format!(
                "May {name} check whether stories of {project} are ready? It gets each story that \
                 you check from Jira: its text, its comments, and the names of its files and \
                 linked stories. Each check counts towards your usage."
            ),
        }
    }
}

pub(super) enum Chosen {
    Go(Choice),
    /// The user has to say yes first.
    Ask(String, AiTarget),
}

impl AiDesk {
    /// Sends no text to any program. The first one that works is asked, but only
    /// the user's first choice without a question.
    pub(super) async fn choose(
        &self,
        account: &Account,
        (project, purpose): (&str, Purpose),
        rules: &Rules,
        agreed: Option<&AiTarget>,
    ) -> Result<Chosen, String> {
        let allowed: Vec<Program> = rules.programs.iter().map(|(program, _)| *program).collect();
        let mut problems: Vec<String> = Vec::new();
        for (at, (program, model)) in rules.programs.iter().enumerate() {
            if agreed.is_some_and(|agreed| agreed.program != program.command()) {
                continue;
            }
            let choice = Choice {
                program: *program,
                model: model.clone(),
                allowed: allowed.clone(),
                services: Vec::new(),
                variables: rules.variables.clone(),
            };
            let (choice, status) = self.with_services(choice).await;
            if let Some(problem) = problem(&status) {
                problems.push(problem);
                continue;
            }
            let target = target(&choice);
            let consent = Consent {
                account: account.clone(),
                target: target.clone(),
                purpose,
            };
            if agreed == Some(&target) {
                self.remember(consent).await;
                return Ok(Chosen::Go(choice));
            }
            if at == 0 && self.has(consent).await {
                return Ok(Chosen::Go(choice));
            }
            let question = question(
                &choice,
                &status,
                &purpose.question(program.name(), project),
                &problems,
            );
            return Ok(Chosen::Ask(question, target));
        }
        if problems.is_empty() {
            return Err(format!(
                "Your settings allow no AI program for {project}. Look at \"programs\" under \
                 [ai], and at \"agents\" of its repos."
            ));
        }
        Err(problems.join(" "))
    }

    /// With every service that the program would use. Nothing goes there before
    /// the user has agreed.
    async fn with_services(&self, mut choice: Choice) -> (Choice, Status) {
        let mut status = self.programs.status(&choice).await;
        for _ in 0..ROUNDS {
            let Some(AiError::OtherService { services, .. }) = &status.problem else {
                break;
            };
            choice.services.extend(services.iter().cloned());
            status = self.programs.status(&choice).await;
        }
        (choice, status)
    }

    async fn has(&self, consent: Consent) -> bool {
        let file = self.consents.clone();
        let known = on_disk(move || read(&file)).await;
        known.is_ok_and(|known| known.contains(&consent))
    }

    /// If this fails, the user is only asked again.
    async fn remember(&self, consent: Consent) {
        let _turn = self.files.lock().await;
        let file = self.consents.clone();
        let saved = on_disk(move || {
            let mut all = read(&file);
            if all.contains(&consent) {
                return Ok(());
            }
            all.push(consent);
            files::replace(&file, serde_json::to_vec_pretty(&all)?)
        });
        match saved.await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => tracing::warn!("could not save a consent: {}", error.kind()),
            Err(why) => tracing::warn!("could not save a consent: {why}"),
        }
    }
}

/// What can't be read is no consent.
fn read(file: &Path) -> Vec<Consent> {
    let bytes = fs::read(file).unwrap_or_default();
    serde_json::from_slice(&bytes).unwrap_or_default()
}

fn problem(status: &Status) -> Option<String> {
    let program = status.program.name();
    if let Some(problem) = &status.problem {
        return Some(problem.to_string());
    }
    let command = &status.login_command;
    (status.login == Login::No)
        .then(|| format!("{program} isn't logged in. Run this in a terminal: {command}"))
}

fn target(choice: &Choice) -> AiTarget {
    let mut services: Vec<String> = choice.services.iter().map(shown).collect();
    services.sort();
    AiTarget {
        program: choice.program.command().into(),
        provider: provider(choice).map(String::from),
        services,
    }
}

fn shown(service: &Service) -> String {
    match &service.address {
        Some(address) => format!("{address} (from {})", service.setting),
        None => format!("the service of {}", service.setting),
    }
}

/// Only the model tells where the texts for `OpenCode` go.
fn provider(choice: &Choice) -> Option<&str> {
    let model = choice.model.as_deref()?;
    let provider = model.split('/').next()?;
    (choice.program == Program::OpenCode).then_some(provider)
}

fn question(choice: &Choice, status: &Status, ask: &str, problems: &[String]) -> String {
    let own = match choice.program {
        Program::Claude => "Anthropic, or the service you logged in to",
        Program::Copilot => "GitHub",
        Program::OpenCode => "the provider of its model",
    };
    let mut places: Vec<String> = choice.services.iter().map(shown).collect();
    if let Some(provider) = provider(choice) {
        places.insert(0, format!("the provider {provider}"));
    }
    let place = if places.is_empty() {
        own.to_string()
    } else {
        places.join(", ")
    };
    let ask = format!("{ask} They go to: {place}.");
    let mut lines = problems.to_vec();
    lines.push(ask);
    lines.extend(status.notes.iter().cloned());
    lines.join("\n")
}

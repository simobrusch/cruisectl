//! One answer: the questions before it, the run, the check and a second try.

use std::sync::Arc;

use tokio::task::spawn_blocking;
use tokio_util::sync::CancellationToken;

use super::claude::Claude;
use super::copilot::{self, Copilot};
use super::open_code::OpenCode;
use super::prompt::{draft, judge};
use super::talk::{Talk, agreed};
use super::{AiError, Answer, Choice, Host, Job, Program, Reply, Writer};

/// Asks the chosen program, and never another one.
pub async fn run(
    host: &Host,
    choice: &Choice,
    job: &Job,
    cancel: &CancellationToken,
) -> Result<Reply, AiError> {
    let program = choice.program;
    let writer = writer(host, choice)?;
    let mut talk = Talk::new(host, program, cancel)?;
    let names = agreed(host, choice, writer.as_ref())?;
    talk.pass(&names);
    let left_out = host.environment.left_out(program, &names);
    match answer(&writer, &talk, job).await {
        Ok(answer) => Ok(Reply { answer, left_out }),
        Err(AiError::NotLoggedIn { .. }) => Err(not_logged_in(host, program, left_out)),
        Err(error) => Err(error),
    }
}

fn not_logged_in(host: &Host, program: Program, left_out: Vec<&'static str>) -> AiError {
    match program {
        Program::Copilot => AiError::LogInOnce {
            program,
            command: copilot::login_command(host),
            left_out,
        },
        _ => AiError::NotLoggedIn { program, left_out },
    }
}

async fn answer(writer: &Arc<dyn Writer>, talk: &Talk<'_>, job: &Job) -> Result<Answer, AiError> {
    let mut answers = vec![talk.ask(&writer.version()).await?];
    while let Some(question) = writer.question(&answers)? {
        answers.push(talk.ask(&question).await?);
    }
    let mut problem = None;
    let mut text = None;
    for _ in 0..2 {
        let launch = writer.command(job, &answers, problem.as_deref())?;
        let output = talk.start(&launch).await?;
        let (writer, shape) = (Arc::clone(writer), job.shape.clone());
        // A long or hostile answer takes a moment, and the engine goes on.
        let reading = spawn_blocking(move || {
            let candidate = writer.read(&output)?;
            Ok((judge(&candidate, &shape), draft(&candidate.text)))
        });
        let read = reading
            .await
            .map_err(|_| AiError::Unusable(talk.program()))?;
        let (result, words) = read?;
        match result {
            Ok(value) => return Ok(Answer::Checked(value)),
            Err(reason) => problem = Some(reason),
        }
        text = words.or(text);
    }
    text.map(Answer::Raw)
        .ok_or_else(|| AiError::Unusable(talk.program()))
}

pub(super) fn writer(host: &Host, choice: &Choice) -> Result<Arc<dyn Writer>, AiError> {
    if !choice.allowed.contains(&choice.program) {
        return Err(AiError::NotAllowed(choice.program));
    }
    let model = choice.model.clone();
    if let Some(name) = model.as_ref().filter(|name| !is_model(name)) {
        return Err(AiError::BadModel(name.clone()));
    }
    Ok(match choice.program {
        Program::Claude => Arc::new(Claude { model }),
        Program::Copilot => Arc::new(Copilot::new(host, model)?),
        Program::OpenCode => Arc::new(OpenCode::new(host, choice)?),
    })
}

/// The name becomes a part of an argument and of a configuration.
pub(crate) fn is_model(name: &str) -> bool {
    let is_allowed = |c: char| c.is_ascii_alphanumeric() || "._:/@#+-[]".contains(c);
    name.starts_with(|c: char| c.is_ascii_alphanumeric()) && name.chars().all(is_allowed)
}

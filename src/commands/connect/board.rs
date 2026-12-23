//! Finds the board of the user.

use tokio::runtime::Runtime;

use super::{Context, nothing_saved};
use crate::config::setup::{SetupError, Talk};
use crate::jira::{BoardChoice, Client, boards, rights};

/// Asks for a project until it has a board, and then which one it is.
pub(super) fn pick_board(
    context: &mut Context,
    runtime: &Runtime,
    client: &Client,
) -> Result<u64, String> {
    let flags = context.flags.clone();
    let talk = &mut context.talk();
    let failed = |error: SetupError| error.to_string();
    loop {
        let question = "Key of your Jira project, such as PAY";
        let project = talk.ask(question).map_err(failed)?.to_uppercase();
        let choices = if project.is_empty() {
            Err("Please type a project.".to_string())
        } else {
            runtime.block_on(find(client, &project, &flags))?
        };
        match choices {
            Ok(choices) => return choose(talk, &choices).map_err(failed),
            Err(why) => talk.say(&why).map_err(|error| failed(error.into()))?,
        }
    }
}

/// The boards of a project, or why another one is needed.
async fn find(
    client: &Client,
    project: &str,
    flags: &str,
) -> Result<Result<Vec<BoardChoice>, String>, String> {
    let failed = |error| nothing_saved(error, flags);
    if !rights(client, project).await.map_err(failed)?.can_see {
        return Ok(Err(format!(
            "You can't see the project {project}. Check its key, or ask a Jira \
             administrator for access."
        )));
    }
    let found = boards(client, project).await.map_err(failed)?;
    if found.is_empty() {
        return Ok(Err(format!(
            "{project} has no board that you can see. Create one in Jira, or type \
             another project."
        )));
    }
    Ok(Ok(found))
}

fn choose(talk: &mut Talk, boards: &[BoardChoice]) -> Result<u64, SetupError> {
    if let [board] = boards {
        talk.say(&format!("Using the board \"{}\".", board.name))?;
        return Ok(board.id);
    }
    for (at, board) in boards.iter().enumerate() {
        let note = if board.has_sprints {
            ""
        } else {
            " (without sprints)"
        };
        talk.say(&format!("{}. {}{note}", at + 1, board.name))?;
    }
    loop {
        let answer = talk.ask("Number of your board")?;
        let number = answer.parse::<usize>().ok();
        let board = number.and_then(|number| boards.get(number.checked_sub(1)?));
        match board {
            Some(board) => return Ok(board.id),
            None => talk.say(&format!("Type a number from 1 to {}.", boards.len()))?,
        }
    }
}

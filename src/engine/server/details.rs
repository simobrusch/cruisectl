//! What a client reads: one story at a time, apart from its actions.

use tokio::io::AsyncWrite;
use tokio::sync::mpsc;
use tokio::task::JoinSet;

use super::Engine;
use crate::domain::{StoryKey, Unread};
use crate::protocol::{FrameError, ToUi, write_frame};

const TOO_LARGE: &str = "This story is too large to show here. Open it in Jira.";

/// The last question of a client about a story. A new one ends it, and so does
/// the end of this value.
pub(super) struct Asking {
    engine: Engine,
    running: JoinSet<()>,
    answers: mpsc::Sender<ToUi>,
}

impl Asking {
    pub fn new(engine: Engine, answers: mpsc::Sender<ToUi>) -> Self {
        Self {
            engine,
            running: JoinSet::new(),
            answers,
        }
    }

    pub fn ask(&mut self, ask: u64, key: StoryKey, known_comments: Option<u64>) {
        self.running = JoinSet::new();
        let (engine, answers) = (self.engine.clone(), self.answers.clone());
        self.running.spawn(async move {
            let answer = engine.details(key.clone(), known_comments).await;
            // Without a receiver the client has left.
            let _ = answers.send(ToUi::Details { ask, key, answer }).await;
        });
    }
}

/// Sends the answer. One that is too long becomes a failure, because the client
/// can live without it.
pub(super) async fn write_details(
    writer: &mut (impl AsyncWrite + Unpin),
    message: ToUi,
) -> Result<(), FrameError> {
    let written = write_frame(writer, &message).await;
    match (written, message) {
        // Nothing was written, so the connection is still fine.
        (Err(FrameError::TooLong(_)), ToUi::Details { ask, key, .. }) => {
            let answer = Err(Unread::for_now(TOO_LARGE));
            write_frame(writer, &ToUi::Details { ask, key, answer }).await
        }
        (written, _) => written,
    }
}

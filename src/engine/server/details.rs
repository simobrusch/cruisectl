//! What a client reads, apart from its actions: one story at a time, and one
//! thing on GitHub.

use tokio::io::AsyncWrite;
use tokio::sync::mpsc;
use tokio::task::JoinSet;

use super::Engine;
use crate::domain::{StoryKey, Subject, Unread};
use crate::protocol::{FrameError, ToUi, write_frame};

const TOO_LARGE: &str = "This story is too large to show here. Open it in Jira.";
const TOO_LARGE_TO_LOOK: &str = "This is too large to show here. Open it on GitHub.";

/// The last questions of a client. A new one ends the one before of the same
/// kind, and the end of this value ends both.
pub(super) struct Asking {
    engine: Engine,
    story: JoinSet<()>,
    look: JoinSet<()>,
    answers: mpsc::Sender<ToUi>,
}

impl Asking {
    pub fn new(engine: Engine, answers: mpsc::Sender<ToUi>) -> Self {
        Self {
            engine,
            story: JoinSet::new(),
            look: JoinSet::new(),
            answers,
        }
    }

    pub fn ask(&mut self, ask: u64, key: StoryKey, known_comments: Option<u64>) {
        self.story = JoinSet::new();
        let (engine, answers) = (self.engine.clone(), self.answers.clone());
        self.story.spawn(async move {
            let answer = engine.details(key.clone(), known_comments).await;
            // Without a receiver the client has left.
            let _ = answers.send(ToUi::Details { ask, key, answer }).await;
        });
    }

    pub fn look(&mut self, ask: u64, at: Subject) {
        self.look = JoinSet::new();
        let (engine, answers) = (self.engine.clone(), self.answers.clone());
        self.look.spawn(async move {
            let answer = engine.look_at(at.clone()).await;
            let _ = answers.send(ToUi::Look { ask, at, answer }).await;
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
        (Err(FrameError::TooLong(_)), ToUi::Look { ask, at, .. }) => {
            let answer = Err(TOO_LARGE_TO_LOOK.into());
            write_frame(writer, &ToUi::Look { ask, at, answer }).await
        }
        (written, _) => written,
    }
}

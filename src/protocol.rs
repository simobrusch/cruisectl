//! The messages between the UI and the background engine.
//!
//! `Hello`, `Welcome`, `Shutdown` and `Bye` never change shape, so that
//! different versions can always talk that far.

mod frame;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

pub use frame::{FrameError, MAX_FRAME, read_frame, write_frame};

use crate::domain::{
    Action, Choice, FieldAsk, JiraAccount, Snapshot, StoryDetails, StoryKey, Unread,
};

/// Grows whenever another message changes shape, which a stored sample checks.
pub const PROTOCOL: u32 = 7;

/// What became of an action, in words for the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActionOutcome {
    /// An empty text means that there is nothing to tell: a newer action took
    /// the place of this one before it was sent, or another one says it all.
    Done(String),
    NeedsConfirmation(String),
    /// Nothing was changed: there are several ways, and the user has to pick one.
    Choose {
        question: String,
        options: Vec<Choice>,
    },
    /// Nothing was changed: the move needs these fields.
    NeedsFields(Vec<FieldAsk>),
    /// Nothing was changed, but the same can work in a moment: another change of
    /// the story is on its way, or Jira couldn't be asked. If this was an answer,
    /// its question is still open.
    Busy(String),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ToEngine {
    Hello {
        protocol: u32,
    },
    Act {
        id: u64,
        /// Whose data the user saw, as in the last [`Snapshot`]. If the engine has
        /// another account by now, it does nothing.
        account: Option<JiraAccount>,
        action: Action,
        confirmed: bool,
    },
    /// Asks for everything about a story. The answer has the same number. Only
    /// the last question of a client is sure to get one.
    Details {
        ask: u64,
        key: StoryKey,
        /// The `comment_total` of the comments that the client has. As long as
        /// it is the same, the answer may have only the newest ones.
        known_comments: Option<u64>,
    },
    Sync,
    /// The login or the account has changed. The engine reads both anew, so that
    /// no message ever holds a token.
    LoginChanged,
    /// The user logged out, so nothing of the account may stay.
    LoggedOut,
    Shutdown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ToUi {
    Welcome {
        protocol: u32,
        version: String,
        busy: usize,
    },
    Snapshot(Box<Snapshot>),
    /// Jira answered at this time, and nothing changed since the last snapshot.
    Synced {
        at: Timestamp,
    },
    Outcome {
        id: u64,
        outcome: ActionOutcome,
    },
    Details {
        ask: u64,
        key: StoryKey,
        answer: Result<Box<StoryDetails>, Unread>,
    },
    Bye,
}

#[cfg(test)]
mod sample_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn json<T: Serialize>(message: &T) -> String {
        serde_json::to_string(message).expect("serialize")
    }

    #[test]
    fn the_messages_every_version_must_understand_keep_their_shape() {
        let welcome = ToUi::Welcome {
            protocol: 1,
            version: "0.1.0".into(),
            busy: 2,
        };

        assert_eq!(
            json(&ToEngine::Hello { protocol: 1 }),
            r#"{"Hello":{"protocol":1}}"#
        );
        assert_eq!(json(&ToEngine::Shutdown), r#""Shutdown""#);
        assert_eq!(
            json(&welcome),
            r#"{"Welcome":{"protocol":1,"version":"0.1.0","busy":2}}"#
        );
        assert_eq!(json(&ToUi::Bye), r#""Bye""#);
    }
}

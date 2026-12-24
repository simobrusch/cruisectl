//! What is known about the login of a step, and what the user has to know of it.

/// What is known about the login that a step has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Verdict {
    /// It is the one that the step got, or another one that isn't needed.
    Ours,
    /// It was renewed, and what the service confirmed of it counts now.
    Renewed,
    /// It was changed, and nobody confirmed that it is ours.
    Unclear,
    /// Nobody could be asked. It can help to ask again later.
    NoAnswer,
    /// It is gone, broken or only half there.
    Broken,
    /// It belongs to another account.
    Foreign,
    /// It was changed more often than any program does it.
    Restless,
}

impl Verdict {
    /// What the user should know after a step.
    pub fn text(self) -> Option<&'static str> {
        match self {
            Self::Ours => None,
            Self::Renewed => Some(
                "The agent renewed its login. Only a part of that can be checked, so the rest \
                 was thrown away. It works for some hours, then log in for agents again.",
            ),
            Self::Unclear | Self::NoAnswer => Some(
                "The agent changed its login, and nobody could confirm that it is still yours, \
                 so the old one was kept. If agents can't log in any more, log in for them \
                 again.",
            ),
            Self::Broken => Some(
                "The agent left a login that can't be read, so the old one was kept. If agents \
                 can't log in any more, log in for them again.",
            ),
            Self::Foreign => Some(
                "The agent changed its login to that of another account. The old one was kept.",
            ),
            Self::Restless => Some(
                "The agent changed its login again and again, so the old one was kept. If \
                 agents can't log in any more, log in for them again.",
            ),
        }
    }

    /// The same for a step that nobody ended. A later one tells it.
    pub fn text_of_left(self) -> Option<&'static str> {
        match self {
            // The next one that starts asks again.
            Self::Ours | Self::NoAnswer => None,
            Self::Renewed => self.text(),
            Self::Unclear | Self::Broken | Self::Foreign | Self::Restless => Some(
                "An agent was cut off earlier, and its login could not be taken over. If \
                 agents can't log in any more, log in for them again.",
            ),
        }
    }

    /// Why the step had to end because of it, if it had to.
    pub fn failure(self) -> Option<&'static str> {
        match self {
            Self::Foreign => Some("The agent had the login of another account, so it was stopped"),
            Self::Restless => {
                Some("The agent changed its login again and again, so it was stopped")
            }
            _ => None,
        }
    }
}

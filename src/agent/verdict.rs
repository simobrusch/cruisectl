//! What is known about the login of a step, and what the user has to know of it.

use super::about::About;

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
    /// What the user should know after a step, also about a login that was renewed
    /// earlier in it, since that one counts then.
    pub fn text(self, was_renewed: bool) -> Option<String> {
        let what = match self {
            Self::Ours => return None,
            Self::Renewed => return Some(About::Renewed.text().into()),
            Self::Unclear | Self::NoAnswer => {
                "The agent changed its login, and nobody could confirm that it is still yours."
            }
            Self::Broken => "The agent left a login that can't be read.",
            Self::Foreign => "The agent changed its login to that of another account.",
            Self::Restless => "The agent changed its login again and again.",
        };
        let then = if was_renewed {
            "Before that it had renewed its login, and that one was kept. It works for some \
             hours, then log in for agents again."
        } else {
            "The old one was kept. If agents can't log in any more, log in for them again."
        };
        Some(format!("{what} {then}"))
    }

    /// What stays to be known after a step.
    pub fn about(self, was_renewed: bool) -> Option<About> {
        (self == Self::Renewed || was_renewed).then_some(About::Renewed)
    }

    /// The same for a step that nobody ended.
    pub fn about_left(self, was_renewed: bool) -> Option<About> {
        match self {
            // The next one that starts asks again.
            Self::Ours | Self::NoAnswer => None,
            Self::Renewed => Some(About::Renewed),
            // The second token never comes back, so what is left always differs from the
            // login that counts. That is no reason to call it lost.
            _ if was_renewed => Some(About::Renewed),
            Self::Unclear | Self::Broken | Self::Foreign | Self::Restless => Some(About::CutOff),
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

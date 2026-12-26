//! What the board shows of an answer, and whether it is still true.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{ReadyAnswer, ReadyBy, ReadyRecord};
use crate::domain::{Readiness, Story};

/// Whether an answer is still about the story as it is on the board. The board has no
/// comments and no description, so only the time of the last change can tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Holds {
    Yes,
    /// Something in the story has changed, perhaps only its status.
    Changed,
    /// One of the two times is missing.
    Unsure,
}

/// The last answer about a story, for as long as the user looks at the board.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoryMark {
    pub answer: ReadyAnswer,
    pub by: ReadyBy,
    pub at: Timestamp,
    pub holds: Holds,
}

impl ReadyRecord {
    /// Whether it still holds for a story that was changed at this time for the last time.
    pub fn holds(&self, updated: Option<Timestamp>) -> Holds {
        match (self.updated, updated) {
            // The board can be older than what was read for the answer.
            (Some(then), Some(now)) if now <= then => Holds::Yes,
            (Some(_), Some(_)) => Holds::Changed,
            _ => Holds::Unsure,
        }
    }
}

impl Story {
    /// Says on the board what is known. Only an answer that still holds counts there.
    pub fn show_mark(&mut self, record: &ReadyRecord, holds: Holds) {
        if record.answer.readiness == Readiness::Unknown {
            return;
        }
        self.readiness = match holds {
            Holds::Yes => record.answer.readiness.clone(),
            Holds::Changed | Holds::Unsure => Readiness::Unknown,
        };
        self.mark = Some(Box::new(StoryMark {
            answer: record.answer.clone(),
            by: record.by.clone(),
            at: record.at,
            holds,
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::fixtures::{at, story};
    use crate::domain::samples::details;
    use crate::domain::{Fingerprint, StoryKey};

    fn ready(updated: Option<Timestamp>) -> ReadyRecord {
        let print = Fingerprint::of_details(&details());
        ReadyRecord::by_me(print, Readiness::Ready, at(50)).with_updated(updated)
    }

    #[test]
    fn an_answer_holds_until_the_story_changes() {
        let record = ready(Some(at(10)));

        assert_eq!(record.holds(Some(at(10))), Holds::Yes);
        assert_eq!(record.holds(Some(at(9))), Holds::Yes);
        assert_eq!(record.holds(Some(at(11))), Holds::Changed);
    }

    #[test]
    fn without_a_time_nobody_knows_whether_it_holds() {
        assert_eq!(ready(None).holds(Some(at(10))), Holds::Unsure);
        assert_eq!(ready(Some(at(10))).holds(None), Holds::Unsure);
        assert_eq!(ready(None).holds(None), Holds::Unsure);
    }

    #[test]
    fn only_an_answer_that_holds_counts_on_the_board() {
        for (holds, readiness) in [
            (Holds::Yes, Readiness::Ready),
            (Holds::Changed, Readiness::Unknown),
            (Holds::Unsure, Readiness::Unknown),
        ] {
            let mut shown = story("PAY-1");
            shown.readiness = Readiness::Ready;

            shown.show_mark(&ready(None), holds);

            assert_eq!(shown.readiness, readiness, "{holds:?}");
            let mark = shown.mark.expect("a mark");
            assert_eq!((mark.holds, mark.by), (holds, ReadyBy::Me));
        }
    }

    #[test]
    fn an_answer_that_says_nothing_is_no_mark() {
        let print = Fingerprint::of_details(&details());
        let taken_back = ReadyRecord::by_me(print, Readiness::Unknown, at(50));
        let mut shown = story("PAY-1");

        shown.show_mark(&taken_back, Holds::Yes);

        assert_eq!(shown.key, StoryKey("PAY-1".into()));
        assert_eq!(shown.mark, None);
    }
}

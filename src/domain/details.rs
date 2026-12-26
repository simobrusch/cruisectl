//! Everything there is to read about one story. It is asked for while somebody
//! reads the story, and is neither saved nor part of the snapshot.

use std::collections::HashSet;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{
    Audience, Block, Closed, Entries, Person, StoryKey, criteria, pieces, valid_line, valid_row,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoryDetails {
    pub key: StoryKey,
    pub title: String,
    pub description: Vec<Block>,
    /// Also those that are part of the description.
    pub criteria: Vec<String>,
    /// Oldest first.
    pub comments: Vec<RichComment>,
    /// How many older ones there are that are not in `comments`.
    pub older_comments: u64,
    /// The number of comments as the source counts them. Any other one means
    /// that some were added or deleted.
    pub comment_total: u64,
    /// Why some or all of the comments are missing, if they could not be read.
    pub comments_problem: Option<String>,
    pub subtasks: Vec<Linked>,
    pub links: Vec<Linked>,
    pub attachments: Vec<Attachment>,
    /// The page of the story. Check it before you open it.
    pub url: String,
    pub closed: Closed,
    /// When something in the story changed for the last time, if its source tells.
    pub updated: Option<Timestamp>,
}

impl StoryDetails {
    /// Whether the description has all criteria, so that nobody has to read them
    /// twice.
    pub fn has_criteria_in_description(&self) -> bool {
        let mut lines = Entries::default();
        add_lines(&self.description, &mut lines);
        let lines: HashSet<_> = lines.into_texts().collect();
        // Both can be long, so no search for each of them.
        self.criteria.iter().all(|text| lines.contains(text.trim()))
            // The lines of a scenario can be anywhere in it.
            || criteria(&self.description) == self.criteria
    }

    /// These are only the newest comments. The older ones come from `old`.
    #[must_use]
    pub fn with_older_of(self, old: &Self) -> Self {
        let count = |details: &Self| u64::try_from(details.comments.len()).unwrap_or(u64::MAX);
        let all = |details: &Self| count(details).saturating_add(details.older_comments);
        let is_known = !self.comments.is_empty();
        let total = all(if is_known { &self } else { old });
        let first = self.comments.first().map(|comment| comment.at);
        let new: HashSet<&str> = self.comments.iter().map(|x| x.id.as_str()).collect();
        // A newer one that is not in `self` was deleted.
        let is_older = |comment: &&RichComment| {
            first.is_none_or(|first| comment.at <= first) && !new.contains(comment.id.as_str())
        };
        let mut comments: Vec<_> = old.comments.iter().filter(is_older).cloned().collect();
        comments.extend(self.comments);
        let read = u64::try_from(comments.len()).unwrap_or(u64::MAX);
        Self {
            older_comments: total.saturating_sub(read),
            comment_total: if is_known {
                self.comment_total
            } else {
                old.comment_total
            },
            comments,
            ..self
        }
    }
}

fn add_lines(blocks: &[Block], lines: &mut Entries) {
    for block in blocks {
        match block {
            Block::Item {
                depth,
                marker,
                spans,
            } => lines.add_item(*depth, marker, spans),
            Block::Paragraph(spans) => {
                lines.add(&valid_line(spans));
                for piece in pieces(spans) {
                    lines.add(&valid_line(&piece.spans));
                }
            }
            Block::Table(rows) => rows.iter().for_each(|row| lines.add(&valid_row(row))),
            Block::Code { text, .. } => lines.add(text),
            Block::Quote(inner)
            | Block::Panel { blocks: inner, .. }
            | Block::Expand { blocks: inner, .. } => add_lines(inner, lines),
            _ => {}
        }
    }
}

/// Why a story could not be read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unread {
    /// For the user.
    pub why: String,
    /// Nothing gets better before the user does something, so don't ask again
    /// without them.
    pub is_final: bool,
}

impl Unread {
    /// The next try may work.
    pub fn for_now(why: impl Into<String>) -> Self {
        let (why, is_final) = (why.into(), false);
        Self { why, is_final }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RichComment {
    /// As the source names it. Empty if it doesn't.
    pub id: String,
    pub author: Person,
    pub at: Timestamp,
    pub text: Vec<Block>,
    /// `None` if everybody who sees the story sees it.
    pub audience: Option<Audience>,
}

/// Another story that has to do with this one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Linked {
    /// Such as `blocks` or `is blocked by`. Empty for a subtask.
    pub relation: String,
    pub key: StoryKey,
    pub title: String,
    /// The name of its status.
    pub status: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub name: String,
    /// In bytes.
    pub size: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::Span;
    use crate::domain::samples::{alex, details};

    fn thread(seconds: &[i64], older: u64, problem: Option<&str>) -> StoryDetails {
        let comment = |second: &i64| RichComment {
            id: second.to_string(),
            author: alex(),
            at: Timestamp::from_second(*second).expect("a time"),
            text: Vec::new(),
            audience: None,
        };
        StoryDetails {
            comments: seconds.iter().map(comment).collect(),
            older_comments: older,
            comment_total: seconds.len() as u64 + older,
            comments_problem: problem.map(Into::into),
            ..details()
        }
    }

    #[test]
    fn comments_of_the_same_time_are_told_apart_by_their_id() {
        let same_time = |numbers: &[i64], older| {
            let mut details = thread(numbers, older, None);
            for comment in &mut details.comments {
                comment.at = Timestamp::UNIX_EPOCH;
            }
            details
        };

        let read = same_time(&[3, 4], 2).with_older_of(&same_time(&[1, 2, 3], 0));

        assert_eq!(read, same_time(&[1, 2, 3, 4], 0));
    }

    /// The rest of the page is newer, so the source would have told it.
    #[test]
    fn a_comment_that_was_deleted_from_the_newest_ones_goes_away() {
        let old = thread(&[1, 2, 3, 4, 5], 0, None);

        let read = thread(&[3, 5, 6], 2, None).with_older_of(&old);

        assert_eq!(read, thread(&[1, 2, 3, 5, 6], 0, None));
    }

    #[test]
    fn criteria_of_every_form_are_not_shown_twice() {
        let text = |text: &str, strike| Span {
            text: text.into(),
            strike,
            ..Span::default()
        };
        let description = [
            Block::Paragraph(vec![text("Visa ", false), text("and Amex", true)]),
            Block::Table(vec![vec![
                vec![text("1", false)],
                vec![text("Fast", false)],
            ]]),
        ];
        let criteria = ["Visa ~~and Amex~~", "1 | Fast"].map(String::from);

        let with = |criteria: Vec<String>| StoryDetails {
            description: description.to_vec(),
            criteria,
            ..details()
        };
        assert!(with(criteria.to_vec()).has_criteria_in_description());
        assert!(!with(vec!["Slow".into()]).has_criteria_in_description());
    }

    #[test]
    fn older_comments_come_from_the_reading_before() {
        let old = thread(&[1, 2, 3, 4, 5], 7, None);
        let why = Some("Too slow.");
        let failed = StoryDetails {
            comment_total: 0,
            ..thread(&[], 0, why)
        };
        for (new, expected) in [
            (thread(&[4, 5], 10, None), thread(&[1, 2, 3, 4, 5], 7, None)),
            // One was added and another one was deleted.
            (
                thread(&[5, 6], 10, None),
                thread(&[1, 2, 3, 4, 5, 6], 6, None),
            ),
            (
                thread(&[6, 7], 12, why),
                thread(&[1, 2, 3, 4, 5, 6, 7], 7, why),
            ),
            (failed, thread(&[1, 2, 3, 4, 5], 7, why)),
        ] {
            assert_eq!(new.with_older_of(&old), expected);
        }
    }
}

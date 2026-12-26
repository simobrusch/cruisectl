//! The questions about what is on GitHub, or not yet.

use crossterm::event::KeyEvent;
use jiff::Timestamp;

use super::Asked;
use crate::domain::{Doubt, Errand, Person};
use crate::ui::app::dialogs::UNCHANGED;
use crate::ui::app::keys::is_plain;
use crate::ui::app::questions::{Answer, Question};
use crate::ui::text::clean;

impl Question {
    /// About something on GitHub.
    pub fn deed(text: &str, asked: Asked) -> Self {
        let paragraphs = text.trim().lines().map(clean).collect();
        Self::new(paragraphs, Answer::Deed(Box::new(asked))).after_no(UNCHANGED)
    }

    /// The form was opened for somebody else.
    pub fn other_login(now: Person, errand: Errand) -> Self {
        let text = format!(
            "You are logged in to GitHub as {} now. Go on with this login?",
            clean(&now.name)
        );
        let yes = Answer::OtherLogin(Box::new((now, errand)));
        Self::new(vec![text], yes).after_no(UNCHANGED)
    }

    pub fn drop_text() -> Self {
        let text = "Throw your text away? If not, it is there again when you come back.";
        Self::new(vec![text.into()], Answer::DropText)
    }

    /// Only the open form has this one.
    pub fn drop_answer() -> Self {
        Self::new(vec!["Throw your answer away?".into()], Answer::DropWords)
    }

    /// What the user saw on GitHub.
    pub fn seen(doubt: Doubt) -> Self {
        let what = clean(doubt.what.trim_start_matches("GitHub: "));
        let paragraphs = vec![
            format!(
                "Look at it on GitHub first: {what}, {}.",
                clean(&doubt.target)
            ),
            "If it isn't there, you can send it again. Is it there?".into(),
        ];
        Self::new(paragraphs, Answer::Seen(Box::new(doubt)))
    }

    /// The deed that isn't there, if this key says that and may do so now.
    pub fn is_not_there(&self, event: KeyEvent, now: Timestamp) -> Option<Doubt> {
        match &self.yes {
            Answer::Seen(doubt) if is_plain(event, 'n') && self.takes_answers(now) => {
                Some((**doubt).clone())
            }
            _ => None,
        }
    }
}

//! Looks for stories that say the same as a new one. With many long titles this
//! takes a moment, so it happens beside the engine, and only what is new by then
//! is compared in the last moment.

use uuid::Uuid;

use super::{Account, in_background};
use crate::domain::{Likeness, StoryKey, quoted};
use crate::engine::state::State;
use crate::engine::text::one_line;

/// A story on the board, or one that is written or on its way.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct Other {
    key: Option<StoryKey>,
    title: String,
}

impl Other {
    /// Such as `PAY-12 “Pay by card”`.
    pub fn name(&self) -> String {
        let key = self.key.as_ref().map(|key| format!("{key} "));
        let title = one_line(&self.title);
        format!("{}“{title}”", key.unwrap_or_default())
    }

    /// Why it stands in the way of a new story. Its title is behind a bar.
    pub fn is_the_same(&self) -> String {
        let key = self.key.as_ref().map(|key| format!(", {key}"));
        let title = quoted(&one_line(&self.title));
        format!(
            "There is a very similar story{}.\n{title}",
            key.unwrap_or_default()
        )
    }

    /// Such as `PAY-12 Pay by card`.
    pub fn plain(&self) -> String {
        let key = self.key.as_ref().map(|key| format!("{key} "));
        format!("{}{}", key.unwrap_or_default(), self.title)
    }
}

/// What stands beside a title.
#[derive(Clone, Default)]
pub(super) struct Beside {
    /// Most likely the same story.
    pub same: Option<Other>,
    /// The one that is most like it otherwise.
    pub close: Option<Other>,
}

impl Beside {
    pub fn of(title: &str, others: &[Other]) -> Self {
        let title = title.trim();
        let mut close: Option<(f64, &Other)> = None;
        for other in others {
            let likeness = Likeness::of(title, &other.title);
            if likeness.is_same() {
                return Self {
                    same: Some(other.clone()),
                    close: None,
                };
            }
            let score = likeness.score();
            if likeness.is_similar() && close.is_none_or(|(best, _)| score > best) {
                close = Some((score, other));
            }
        }
        Self {
            same: None,
            close: close.map(|(_, other)| other.clone()),
        }
    }
}

/// A finished comparison, and what it was with.
#[derive(Default)]
pub(super) struct Compared {
    others: Vec<Other>,
    beside: Beside,
}

impl Compared {
    /// Takes a while. If the computer can't do it, everything is new later.
    pub async fn with(title: &str, others: Vec<Other>) -> Self {
        let title = title.to_string();
        let compared = in_background(move || Self {
            beside: Beside::of(&title, &others),
            others,
        });
        compared.await.unwrap_or_default()
    }

    /// The same for the stories of now.
    pub fn up_to(self, title: &str, now: &[Other]) -> Beside {
        let known: std::collections::HashSet<&Other> = self.others.iter().collect();
        let new: Vec<_> = now.iter().filter(|x| !known.contains(x)).cloned().collect();
        let news = Beside::of(title, &new);
        let still = |other: &Other| now.contains(other);
        Beside {
            same: news.same.or(self.beside.same.filter(still)),
            close: news.close.or(self.beside.close.filter(still)),
        }
    }
}

impl State {
    /// All stories of this account except for the draft with this ID.
    pub(super) fn others(&self, id: Uuid, account: &Account) -> Vec<Other> {
        let known = self.board.stories.iter().map(|story| Other {
            key: Some(story.key.clone()),
            title: story.title.clone(),
        });
        let titles = self.new_stories.titles_beside(id, account.as_ref());
        let beside = titles.into_iter().map(|title| Other { key: None, title });
        known.chain(beside).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn other(key: &str, title: &str) -> Other {
        Other {
            key: Some(StoryKey(key.into())),
            title: title.into(),
        }
    }

    fn name(other: Option<Other>) -> Option<String> {
        other.map(|other| other.name())
    }

    #[tokio::test]
    async fn what_is_new_in_the_last_moment_counts_too() {
        let title = "Pay by invoice";
        let known = other("PAY-1", "Pay by invoice with a fee");
        let compared = async || Compared::with(title, vec![known.clone()]).await;

        let beside = compared().await.up_to(title, std::slice::from_ref(&known));
        assert_eq!(name(beside.same), None);
        assert_eq!(
            name(beside.close).as_deref(),
            Some("PAY-1 “Pay by invoice with a fee”")
        );

        let now = [known.clone(), other("PAY-2", "Pay with an invoice")];
        let beside = compared().await.up_to(title, &now);
        assert_eq!(
            name(beside.same).as_deref(),
            Some("PAY-2 “Pay with an invoice”")
        );

        // One that is gone since doesn't count any more.
        let beside = compared().await.up_to(title, &[]);
        assert!(beside.same.is_none() && beside.close.is_none());
        let same = Compared::with(title, vec![other("PAY-3", title)]).await;
        assert!(same.up_to(title, &[]).same.is_none());
    }
}

//! Another title for a pull request whose title a check has refused.
//!
//! GitHub doesn't say what a check wants, so this only knows the two usual rules: a
//! Conventional Commit, and the key of the story in it.

use super::keyless::title_without_key;
use super::title::{TitleStory, title as written};

const WITHOUT_KEY: &str = "{type}: {title}";
const WITH_KEY: &str = "{type}: {title} ({key})";

/// `None` if there is nothing else to try. `key` is the one of the story, where people may
/// read it, and `kind` the name of its work type.
pub fn stricter(title: &str, key: Option<&str>, kind: &str) -> Option<String> {
    let key = key.unwrap_or_default();
    let bare = title_without_key(title, key);
    if !bare.contains(char::is_alphanumeric) || bare.ends_with(':') {
        return None;
    }
    let with = |pattern| {
        let story = TitleStory {
            key,
            title: &bare,
            kind,
        };
        written(story, Some(pattern), &[])
    };
    let has_key = bare != title_without_key(title, "");
    let first = (!has_key).then_some(WITHOUT_KEY);
    let second = (!key.is_empty()).then_some(WITH_KEY);
    let mut others = first.into_iter().chain(second).map(with);
    others.find(|other| other != title)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: Option<&str> = Some("PAY-1");

    #[test]
    fn a_title_becomes_a_conventional_commit() {
        for (title, kind, expected) in [
            ("Pay by card", "Story", "feat: pay by card"),
            ("Pay by card.", "Bug", "fix: pay by card"),
            ("API returns 500", "Bug", "fix: api returns 500"),
            ("Change by an agent", "", "feat: change by an agent"),
        ] {
            assert_eq!(stricter(title, None, kind).as_deref(), Some(expected));
        }
    }

    /// Colleagues look for it there, and a check can want both.
    #[test]
    fn the_key_stays_in_the_title() {
        for title in [
            "PAY-1 Pay by card",
            "Pay by card (PAY-1)",
            "[PAY-1] Pay by card",
        ] {
            let new = stricter(title, KEY, "Story");
            assert_eq!(new.as_deref(), Some("feat: pay by card (PAY-1)"), "{title}");
        }
    }

    #[test]
    fn a_conventional_title_is_written_more_strictly() {
        for (title, expected) in [
            ("Feat: Pay by card", "feat: pay by card"),
            ("fix(form): Round totals.", "fix(form): round totals"),
        ] {
            assert_eq!(stricter(title, None, "Story").as_deref(), Some(expected));
        }
    }

    #[test]
    fn a_title_in_order_gets_the_key_or_nothing() {
        let title = "feat: pay by card";
        let with_key = "feat: pay by card (PAY-1)";
        assert_eq!(stricter(title, KEY, "Story").as_deref(), Some(with_key));
        assert_eq!(stricter(with_key, KEY, "Story"), None);
        // In a public repo, nobody may read it.
        assert_eq!(stricter(title, None, "Story"), None);
    }

    #[test]
    fn a_long_title_still_fits() {
        let long = format!("PAY-1 {}", "word ".repeat(40));
        let new = stricter(&long, KEY, "Story").expect("another title");
        assert!(
            new.starts_with("feat: word") && new.ends_with("(PAY-1)"),
            "{new}"
        );
        assert!(new.chars().count() <= 100, "{new}");
        assert_eq!(stricter(&new, KEY, "Story"), None);
    }

    #[test]
    fn nothing_comes_of_nothing() {
        for title in ["", " ", "PAY-1"] {
            assert_eq!(stricter(title, KEY, "Story"), None, "{title}");
        }
    }
}

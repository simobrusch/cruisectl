//! Keeps text of others from closing an issue.
//!
//! GitHub closes the issue that comes after a word such as "fixes" as soon as the commit
//! with that message is on the main branch. The text of a pull request can become such a
//! message too.

const WORDS: [&str; 9] = [
    "close", "closes", "closed", "fix", "fixes", "fixed", "resolve", "resolves", "resolved",
];
/// What comes before the number of an issue, also at the end of an address.
const SIGNS: [&str; 5] = ["#", "gh-", "/issues/", "/pull/", "/discussions/"];

/// The text with a space before each number that comes after a closing word.
pub fn closes_nothing(text: &str) -> String {
    let small = text.to_ascii_lowercase();
    let mut safe = String::with_capacity(text.len());
    let mut done = 0;
    let mut before = Before::default();
    for (at, _) in small.match_indices(|c: char| c.is_ascii_digit()) {
        let is_number = SIGNS.iter().any(|sign| small[..at].ends_with(sign));
        if is_number && before.has_closing_word(&small, at) {
            safe.push_str(&text[done..at]);
            safe.push(' ');
            done = at;
        }
    }
    safe.push_str(&text[done..]);
    safe
}

/// What stands before a number. It goes on where it has stopped, because a long word can have
/// very many numbers.
#[derive(Default)]
struct Before {
    read: usize,
    /// Whether the word before the last one closes.
    is_after: bool,
    /// Whether there is one in the last word itself, as in `fixes:#`.
    is_inside: bool,
}

impl Before {
    /// `end` comes after one of the signs, so no word goes on there.
    fn has_closing_word(&mut self, text: &str, end: usize) -> bool {
        let is_closing = |word: &str| WORDS.contains(&word);
        let mut new = &text[self.read..end];
        if let Some(start) = new.rfind(char::is_whitespace) {
            let start = self.read + start;
            let before = text[..start].trim_end_matches(|c: char| !c.is_alphanumeric());
            let before = before.rsplit(|c: char| !c.is_alphanumeric()).next();
            self.is_after = before.is_some_and(is_closing);
            self.is_inside = false;
            new = &text[start..end];
        }
        let mut words = new.split(|c: char| !c.is_alphanumeric());
        self.is_inside = self.is_inside || words.any(is_closing);
        self.read = end;
        self.is_after || self.is_inside
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_number_after_a_closing_word_is_one_of_an_issue() {
        for (text, expected) in [
            ("Fixes #12", "Fixes # 12"),
            ("RESOLVED: #12", "RESOLVED: # 12"),
            ("closes : #7, #8", "closes : # 7, #8"),
            ("Pay by card (fix #12)", "Pay by card (fix # 12)"),
            ("feat:fixes:#12", "feat:fixes:# 12"),
            ("fixes:#1 and #2", "fixes:# 1 and #2"),
            ("bug-fix #12", "bug-fix # 12"),
            ("Closes shop/pay#12", "Closes shop/pay# 12"),
            ("fixed GH-3", "fixed GH- 3"),
            (
                "fix https://github.com/shop/pay/issues/1 and close #2",
                "fix https://github.com/shop/pay/issues/ 1 and close # 2",
            ),
            ("Fixes\n#12", "Fixes\n# 12"),
            ("Schließen fixes #1", "Schließen fixes # 1"),
        ] {
            assert_eq!(closes_nothing(text), expected, "{text}");
        }
    }

    /// Reading it again for each number would take minutes.
    #[test]
    fn a_long_word_is_read_once() {
        let text = "#1".repeat(200_000);
        assert_eq!(closes_nothing(&text), text);
        let safe = closes_nothing(&format!("fix{text}"));
        assert_eq!(safe.matches("# 1").count(), 200_000);
    }

    #[test]
    fn everything_else_stays_as_it_is() {
        for text in [
            "",
            "Fixes",
            "Pay by card #12",
            "prefixes #12",
            "fixes the color #12",
            "Fix 2024-12 for shop/2024",
            "Fix the color #a12",
        ] {
            assert_eq!(closes_nothing(text), text);
        }
    }
}

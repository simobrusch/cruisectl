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
    for (at, _) in small.match_indices(|c: char| c.is_ascii_digit()) {
        let before = &small[..at];
        if SIGNS.iter().any(|sign| before.ends_with(sign)) && follows_word(before) {
            safe.push_str(&text[done..at]);
            safe.push(' ');
            done = at;
        }
    }
    safe.push_str(&text[done..]);
    safe
}

/// Whether there is a closing word in front of the last word here, or in that one, as in
/// `fixes:#`.
fn follows_word(text: &str) -> bool {
    let start = text.rfind(char::is_whitespace).unwrap_or_default();
    let (before, last) = text.split_at(start);
    let is_closing = |word: &str| WORDS.contains(&word);
    let before = before.trim_end_matches(|c: char| !c.is_alphanumeric());
    let before = before.rsplit(|c: char| !c.is_alphanumeric()).next();
    before.is_some_and(is_closing) || last.split(|c: char| !c.is_alphanumeric()).any(is_closing)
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

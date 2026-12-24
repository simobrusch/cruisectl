//! Whether two titles may mean the same story.

use strsim::normalized_damerau_levenshtein;

/// A shorter title says too little.
const LEAST_CHARACTERS: usize = 5;
/// Jira takes no longer title. This also limits the time that a comparison takes.
const MOST_CHARACTERS: usize = 255;
/// How much of the words or of the letters has to be the same, from 0 to 1.
const SIMILAR_WORDS: f64 = 0.5;
const SIMILAR_LETTERS: f64 = 0.75;
/// The least characters that two forms of a word have in common.
const STEM: usize = 3;
/// What a word may end with without another meaning, in English and German.
const ENDINGS: [&str; 9] = ["", "s", "es", "d", "ed", "ing", "e", "n", "en"];
/// Words that don't tell one story from another. `without` and `not` do.
const SMALL: [&str; 44] = [
    "a", "an", "the", "of", "in", "on", "at", "by", "for", "with", "as", "and", "is", "are", "be",
    "our", "their", "all", "der", "die", "das", "den", "dem", "des", "ein", "eine", "einen",
    "einem", "einer", "eines", "und", "mit", "im", "am", "für", "als", "per", "auf", "bei", "la",
    "le", "les", "de", "et",
];
/// Words that say what the next one is for. They tell two stories apart.
const ROLES: [&str; 10] = [
    "from", "to", "into", "von", "vom", "nach", "zu", "zum", "zur", "aus",
];

/// How much two titles have in common.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Likeness {
    /// From 0 to 1.
    by_words: f64,
    by_letters: f64,
    is_same: bool,
}

impl Likeness {
    pub fn of(one: &str, other: &str) -> Self {
        let (one, other) = (tidy(one), tidy(other));
        let is_equal = !one.is_empty() && one == other;
        if one.chars().count() < LEAST_CHARACTERS {
            return Self {
                by_words: 0.0,
                by_letters: if is_equal { 1.0 } else { 0.0 },
                is_same: is_equal,
            };
        }
        let words = (words(&one), words(&other));
        Self {
            by_words: shared_words(&words.0, &words.1),
            by_letters: normalized_damerau_levenshtein(&one, &other),
            is_same: is_equal || has_same_words(&words.0, &words.1),
        }
    }

    pub fn is_similar(self) -> bool {
        self.is_same || self.by_words >= SIMILAR_WORDS || self.by_letters >= SIMILAR_LETTERS
    }

    /// Whether the titles differ only in small words, in the order and in the
    /// endings. With another word, such as `import` for `export`, it's another
    /// story.
    pub fn is_same(self) -> bool {
        self.is_same
    }

    pub fn score(self) -> f64 {
        self.by_words.max(self.by_letters)
    }
}

fn tidy(title: &str) -> String {
    let title: String = title.trim().chars().take(MOST_CHARACTERS).collect();
    title.to_lowercase()
}

/// A word of a title, and what it is there for: `to CSV` isn't `from CSV`.
#[derive(Clone, Copy, PartialEq)]
struct Word<'a> {
    role: Option<&'a str>,
    text: &'a str,
}

fn words(title: &str) -> Vec<Word<'_>> {
    let mut found = Vec::new();
    let mut role = None;
    let plain = |text| Word { role: None, text };
    for text in pieces(title) {
        if ROLES.contains(&text) {
            // Two in a row are no roles, such as in `switch from on to off`.
            found.extend(role.replace(text).map(plain));
        } else if !SMALL.contains(&text) {
            let role = role.take();
            found.push(Word { role, text });
        }
    }
    found.extend(role.map(plain));
    found
}

/// Splits at everything that is no part of a word. `1.1`, `C++`, `C#` and `.NET`
/// are whole.
fn pieces(title: &str) -> impl Iterator<Item = &str> {
    let signs: Vec<(usize, char)> = title.char_indices().collect();
    let at = |index: Option<usize>| index.and_then(|x| signs.get(x)).map(|(_, sign)| *sign);
    let mut cuts = Vec::new();
    for (index, (start, sign)) in signs.iter().enumerate() {
        if !is_part(at(index.checked_sub(1)), *sign, at(Some(index + 1))) {
            cuts.push((*start, start + sign.len_utf8()));
        }
    }
    let ends = cuts.iter().map(|(start, _)| *start).chain([title.len()]);
    let starts = [0].into_iter().chain(cuts.iter().map(|(_, end)| *end));
    let found: Vec<&str> = starts
        .zip(ends)
        .map(|(from, to)| &title[from..to])
        .collect();
    found.into_iter().filter(|piece| !piece.is_empty())
}

fn is_part(before: Option<char>, sign: char, after: Option<char>) -> bool {
    let is_letter = |other: Option<char>| other.is_some_and(char::is_alphanumeric);
    let is_digit = |other: Option<char>| other.is_some_and(char::is_numeric);
    match sign {
        '+' | '#' => {
            let is_end = is_letter(before) || before == Some(sign);
            is_end && !is_letter(after)
        }
        '.' if is_letter(before) => is_letter(after),
        '.' => before.is_none_or(char::is_whitespace) && is_letter(after),
        ',' => is_digit(before) && is_digit(after),
        _ => sign.is_alphanumeric(),
    }
}

/// `Column 1, row 2` isn't `Column 2, row 1`.
fn numbers<'a>(words: &'a [Word]) -> impl Iterator<Item = &'a str> {
    let texts = words.iter().map(|word| word.text);
    texts.filter(|text| text.contains(char::is_numeric))
}

fn has_same_words(one: &[Word], other: &[Word]) -> bool {
    let is_same = |one: Word, other: Word| one.role == other.role && is_same_word(one, other);
    !one.is_empty()
        && one.len() == other.len()
        && numbers(one).eq(numbers(other))
        && pairs(one, other, is_same) == one.len()
}

fn shared_words(one: &[Word], other: &[Word]) -> f64 {
    let shared = pairs(one, other, is_related);
    // A single word is in many titles.
    if shared < 2 {
        return 0.0;
    }
    let all = one.len() + other.len();
    #[expect(clippy::cast_precision_loss, reason = "titles are short")]
    let share = 2.0 * shared as f64 / all as f64;
    share
}

/// How many words of the one have a partner of their own in the other.
fn pairs(one: &[Word], other: &[Word], fits: impl Fn(Word, Word) -> bool) -> usize {
    let mut free = other.to_vec();
    let has_partner = |word: &&Word| {
        let equal = free.iter().position(|x| x == *word);
        let partner = equal.or_else(|| free.iter().position(|x| fits(**word, *x)));
        partner.map(|at| free.swap_remove(at)).is_some()
    };
    one.iter().filter(has_partner).count()
}

/// Such as `invoice` and `invoices`. Numbers have no endings.
fn is_same_word(one: Word, other: Word) -> bool {
    let (one, other) = (one.text, other.text);
    let shared = one.chars().zip(other.chars()).take_while(|(a, b)| a == b);
    let shared: Vec<char> = shared.map(|(a, _)| a).collect();
    let length: usize = shared.iter().map(|c| c.len_utf8()).sum();
    let has_stem = shared.len() >= STEM && shared.iter().all(|c| c.is_alphabetic());
    let is_ending = |word: &str| ENDINGS.contains(&&word[length..]);
    one == other || (has_stem && is_ending(one) && is_ending(other))
}

/// Also such as `pay` and `payment`.
fn is_related(one: Word, other: Word) -> bool {
    let starts = |long: &str, short: &str| short.chars().count() >= STEM && long.starts_with(short);
    is_same_word(one, other) || starts(one.text, other.text) || starts(other.text, one.text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_compared_by_words_and_letters() {
        let same = |one, other| Likeness::of(one, other).is_same();
        let similar = |one, other| Likeness::of(one, other).is_similar();
        assert!(same("Pay by invoice", " pay by INVOICE "));
        assert!(same("Export invoices as PDF", "Export invoices as a PDF"));
        assert!(similar(
            "Export invoices as PDF",
            "Export all open invoices"
        ));
        assert!(!same("Export invoices as PDF", "Export all open invoices"));
        assert!(!similar("Pay by invoice", "Show the weather"));
        assert!(!similar("Export users", "Export the monthly report"));
        assert!(!same("", ""));
        assert!(similar("Pay by invoice", "Allow payment by invoice"));
        assert!(!similar("Pay", "Pan"));
    }

    #[test]
    fn small_words_order_and_endings_make_no_other_story() {
        let same = |one, other| Likeness::of(one, other).is_same();
        for (one, other) in [
            ("Pay by invoice", "Pay with an invoice"),
            ("Export invoices as PDF", "PDF export of the invoice"),
            ("Mit Rechnung bezahlen", "Bezahlen mit der Rechnung"),
            ("Testing the login", "Test the logins"),
            ("Fix the UI", "Fix UI"),
            ("Support version 1.1", "Support for version 1.1."),
            ("Export the list to CSV", "Export lists to a CSV"),
            ("Kosten: Export, Import", "Import, Export (Kosten)"),
        ] {
            assert!(same(one, other), "{one} / {other}");
            assert!(same(other, one), "{other} / {one}");
        }
    }

    #[test]
    fn a_whole_word_that_differs_makes_another_story() {
        for (one, other) in [
            ("Import users as CSV", "Export users as CSV"),
            ("Enable the dark mode", "Disable the dark mode"),
            (
                "Support version 1 of the API",
                "Support version 2 of the API",
            ),
            ("Pay by invoice", "Allow payment by invoice"),
            ("Pay by invoice", "Pay by invoice without a login"),
            ("Fix the UI", "Fix the DB"),
            ("The user list", "Use the list"),
            ("Export to CSV", "Export from CSV"),
            ("Migrate from Jira to GitHub", "Migrate from GitHub to Jira"),
            ("Support version 1.1", "Support version 1"),
            ("Support version 1.2", "Support version 2.1"),
            ("Move column 1 to row 2", "Move column 2 to row 1"),
            ("Swap the rows 1 and 2", "Swap the rows 2 and 1"),
            ("Fees of 1,5 percent", "Fees of 5,1 percent"),
            ("Support for C", "Support for C++"),
            ("Support for C#", "Support for C"),
            ("Clients for .NET", "Clients for net"),
            ("Licht im Flur an", "Licht im Flur aus"),
        ] {
            let same = |one, other| Likeness::of(one, other).is_same();
            assert!(!same(one, other), "{one} / {other}");
            assert!(!same(other, one), "{other} / {one}");
        }
    }
}

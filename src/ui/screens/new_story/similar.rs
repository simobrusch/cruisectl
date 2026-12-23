//! Stories that may say the same as the new one.

use std::collections::BTreeSet;

use strsim::normalized_damerau_levenshtein;

use crate::domain::{Snapshot, Story};
use crate::ui::text::clean;
use crate::ui::unsaved::is_unsaved;

const MOST: usize = 3;
/// A shorter title says too little.
const LEAST_CHARACTERS: usize = 5;
/// How much of the words or of the letters has to be the same, from 0 to 1.
const SAME_WORDS: f64 = 0.5;
const SAME_LETTERS: f64 = 0.75;

/// Such as `PAY-12 Pay by invoice (To Do)`, the most similar one first.
pub(super) fn similar(title: &str, s: &Snapshot) -> Vec<String> {
    let title = title.trim().to_lowercase();
    if title.chars().count() < LEAST_CHARACTERS {
        return Vec::new();
    }
    let words = words(&title);
    let stories = s.stories.iter().filter(|story| !is_unsaved(&story.key));
    let mut found: Vec<(f64, &Story)> = stories
        .filter_map(|story| Some((likeness(&title, &words, &story.title)?, story)))
        .collect();
    found.sort_by(|(a, _), (b, _)| b.total_cmp(a));
    let found = found.into_iter().take(MOST).map(|(_, story)| {
        let (key, status) = (&story.key.0, &story.status.name);
        clean(&format!("{key} {} ({status})", story.title))
    });
    found.collect()
}

/// `None` if they have little in common.
fn likeness(title: &str, words_of_title: &BTreeSet<String>, other: &str) -> Option<f64> {
    let other = other.trim().to_lowercase();
    let words = words(&other);
    let shared = words_of_title.intersection(&words).count();
    let all = words_of_title.len() + words.len();
    #[expect(clippy::cast_precision_loss, reason = "titles are short")]
    let by_words = if shared > 1 {
        2.0 * shared as f64 / all as f64
    } else {
        0.0
    };
    let by_letters = normalized_damerau_levenshtein(title, &other);
    let is_similar = by_words >= SAME_WORDS || by_letters >= SAME_LETTERS;
    is_similar.then(|| by_words.max(by_letters))
}

/// Without short ones such as `by`, which are in every title.
fn words(title: &str) -> BTreeSet<String> {
    let words = title.split(|c: char| !c.is_alphanumeric());
    let words = words.filter(|word| word.chars().count() > 2);
    words.map(String::from).collect()
}

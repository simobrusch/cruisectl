//! What the text after `/` finds here: words of any column, in any order, and
//! people.

use super::Row;
use crate::ui::text::clean;

/// Before the name of a person, or before `me`.
const PERSON: char = '@';
const ME: &str = "me";

/// Whether the run has every word and belongs to one of the people, if any are
/// named. `wanted` is in lowercase.
pub fn matches(row: &Row, texts: &[&str], wanted: &str) -> bool {
    let words = wanted.split_whitespace();
    let (people, words): (Vec<&str>, Vec<&str>) = words.partition(|word| word.starts_with(PERSON));
    let people = people.iter().filter_map(|word| word.strip_prefix(PERSON));
    // Behind a lone sign, the name is not typed yet.
    let people: Vec<&str> = people.filter(|name| !name.is_empty()).collect();
    let texts: Vec<String> = texts.iter().map(|text| lowercase(text)).collect();
    let has = |word: &&str| texts.iter().any(|text| text.contains(word));
    words.iter().all(has) && (people.is_empty() || people.iter().any(|name| is_of(row, name)))
}

/// A run belongs to the author of its pull request. Those of a branch belong to
/// nobody, since GitHub's answer has no names that the engine keeps.
fn is_of(row: &Row, name: &str) -> bool {
    let author = row.pr.map(|pr| &pr.author);
    if name == ME {
        return author.is_some_and(|author| Some(&author.id) == row.me);
    }
    author.is_some_and(|author| lowercase(&author.name).contains(name))
}

fn lowercase(text: &str) -> String {
    clean(text).to_lowercase()
}

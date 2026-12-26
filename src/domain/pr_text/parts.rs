//! The parts of a line of a story that say as much as the whole.
//!
//! People write labels, numbers and the words of scenarios in front of a criterion, and notes
//! behind it. Whoever quotes it leaves those out. Nobody can know all of them, so this
//! doesn't look for labels: it takes every part between two signs, also without its first
//! words. It rather takes too many, since what is public stays public.

use std::collections::HashSet;
use std::sync::LazyLock;

use super::private::{Word, words};

/// The longest label without a sign behind it, such as "Acceptance criterion no 1".
const LABEL: usize = 4;
/// Words that say nothing about a story, in the languages that many teams write in. In
/// another one, more parts count.
static USUAL: LazyLock<HashSet<&str>> = LazyLock::new(|| {
    "a about after all also an and any are as at be because been before being but by can could do \
    does each else every for from get gets given has have he her here him his how if in into is \
    it its just may me might more must my new no nor not now of off on one only or other our out \
    over own per shall she should so some such than that the their them then there these they \
    this those to too two until up us use very via was we were what when where which while who \
    whose will with without would yes yet you your \
    ab aber alle als am angenommen auch auf aus bei beim bis da damit dann das dass dem den denn \
    der des die dies diese diesem diesen dieser dieses doch drei du durch ein eine einem einen \
    einer eines er es für gegeben gibt hat ich ihr ihre im immer ist ja jede jeder jedes kann kein \
    keine können man mehr mit möchte muss müssen nach neu neue nicht noch nur ob oder ohne sein \
    seine sich sie sind sobald soll sollen sollte sollten sowie über um und uns unter vom von vor \
    war was wenn wer werden wie wieder wir wird wo wurde zu zum zur zwei zwischen \
    alors après au avec ce dans de donc donné du elle en est et étant il ils je la le les leur \
    lorsque mais ne nous ou par pas peut plus pour quand que qui sa sans se ses si soit son sont \
    sous sur te tu un une vous \
    al como con cuando dada dado del dos el ella entonces esta este las lo los más mi nos para \
    pero por puede sea ser sin sobre su sus tras una y ya yo \
    ai allora che come dalla dalle dato della delle deve di e è ed gli ha ho li loro ma nel nella \
    non più può quando quindi solo sono ti \
    dan er heeft het kan maar met moet naar niet om ook op voor wanneer worden ze \
    ao em então eu mas na não o os pela pelo são sem um uma"
        .split_whitespace()
        .collect()
});
/// Another half of a sentence often starts with one of these, also without a comma.
static HALVES: LazyLock<HashSet<&str>> = LazyLock::new(|| {
    "and because can if may must or shall should so that then to when will \
    dann dass falls kann können möchte muss müssen oder soll sollen und weil wenn zu \
    alors doit et peut que quand si \
    cuando debe entonces puede y \
    allora che deve e può quando se \
    als dan en kan moet \
    então"
        .split_whitespace()
        .collect()
});

/// Quotes, amounts and the signs of Markdown.
const IN_SENTENCES: &str = "\"'`*_%#@\u{b0}\u{a7}\u{20ac}$\u{a3}\u{201c}\u{201d}\u{201e}\u{ab}\u{bb}\
    \u{2018}\u{2019}\u{201a}";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Between {
    /// Only space, or signs that can be inside of a sentence or a word.
    Nothing,
    /// Another half of the same sentence starts.
    Half,
    Sign,
}

/// Which parts count.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Which {
    /// Those that aren't in another text by chance.
    Telling,
    /// Also two usual words, such as "export users". A title that says no more than them
    /// comes from the story.
    ForTitles,
}

/// Whether a short line has a label and something behind it, for example.
pub fn has_parts(text: &str) -> bool {
    !parts(text, Which::Telling).is_empty()
}

/// Without the whole text itself.
pub(super) fn parts(text: &str, which: Which) -> Vec<&str> {
    let words = words(text);
    let count = words.len();
    let before = |at: usize| match at {
        0 => Between::Sign,
        _ => between(text, &words[at - 1], &words[at]),
    };
    let signs: Vec<Between> = (0..count).map(before).collect();
    let mut parts = Vec::new();

    // After a short label with a sign, the rest is as good as the whole.
    let mut start = 0;
    let label = |start: usize| start + 1..count.min(start + LABEL + 1);
    while let Some(rest) = label(start).find(|at| signs[*at] == Between::Sign) {
        parts.push(rest..count);
        start = rest;
    }

    let is_start = |at: &usize| signs[*at] != Between::Nothing;
    let mut starts: Vec<usize> = (0..count).filter(is_start).collect();
    starts.push(count);
    for ends in starts.windows(2) {
        let (start, end) = (ends[0], ends[1]);
        for from in start..end.min(start + LABEL + 1) {
            for to in [end, count] {
                let is_all = which == Which::ForTitles;
                if is_telling(text, &words[start..from], &words[from..to], is_all) {
                    parts.push(from..to);
                }
            }
        }
    }
    parts.dedup();
    let parts = parts.into_iter().filter_map(|part| {
        // Signs at the end belong to it, such as a bracket.
        let after = words.get(part.end);
        let end = after.map_or(text.len(), |_| words[part.end - 1].at.end);
        let own = text[words[part.start].at.start..end].trim_end();
        // A path is one word, and the agent can name the same one.
        let is_long = part.len() > 1 && own.contains(char::is_whitespace);
        (part.len() < count && (is_long || is_phrase(own))).then_some(own)
    });
    parts.collect()
}

/// Whether these words say more than a single one would, and aren't together by chance.
/// `left_out` are the ones before them.
fn is_telling(text: &str, left_out: &[Word], part: &[Word], is_all: bool) -> bool {
    let source = |word: &Word| &text[word.at.clone()];
    let weight = part.iter().filter(|word| has_weight(source(word))).count();
    if weight < 2 {
        return false;
    }
    let is_label = |word: &Word| is_label(text, word);
    let is_left_out = |word: &Word| !has_weight(source(word)) || is_label(word);
    // As in "Criterion 1 visa works".
    let has_label = left_out.last().is_some_and(is_label);
    let is_name = |word: &Word| source(word).starts_with(char::is_uppercase);
    is_all
        || part.len() > 2
        || has_label
        || left_out.iter().all(is_left_out)
        || part.iter().any(is_name)
}

fn has_weight(word: &str) -> bool {
    let is_word = word.contains(char::is_alphabetic) && word.chars().count() > 1;
    is_word && !USUAL.contains(&*word.to_lowercase())
}

/// Such as `AC1`, `MUST` or `@smoke`.
fn is_label(text: &str, word: &Word) -> bool {
    let source = &text[word.at.clone()];
    source.contains(char::is_numeric)
        || !source.contains(char::is_lowercase)
        || text[..word.at.start].ends_with(['@', '#'])
}

/// Whether it can be a whole sentence, in a language without spaces between its words.
pub(super) fn is_phrase(word: &str) -> bool {
    let is_dense = |c: char| matches!(c, '\u{e00}'..='\u{eff}' | '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}');
    word.chars().filter(|c| is_dense(*c)).count() > 3
}

fn between(text: &str, last: &Word, next: &Word) -> Between {
    let gap = &text[last.at.end..next.at.start];
    let after = &text[next.at.end..];
    let next = &text[next.at.clone()];
    if ["-", ".", "/", "&", "@"].contains(&gap) {
        return Between::Nothing;
    }
    let is_tag = gap.ends_with(['#', '@']);
    // Many write the key of another story behind their words.
    let number = after.strip_prefix('-').unwrap_or_default();
    let is_large = next.len() > 1 && next.chars().all(char::is_uppercase);
    let is_key = is_large && number.starts_with(char::is_numeric);
    let is_of_sentence = |c: char| {
        let is_space = c.is_whitespace() && !['\n', '\t'].contains(&c);
        is_space || IN_SENTENCES.contains(c)
    };
    let signs: String = gap.chars().filter(|c| !is_of_sentence(*c)).collect();
    if is_tag || is_key || !signs.trim_matches(',').is_empty() {
        Between::Sign
    } else if !signs.is_empty() || gap.contains("**") || HALVES.contains(&*next.to_lowercase()) {
        Between::Half
    } else {
        Between::Nothing
    }
}

#[cfg(test)]
#[path = "parts_tests.rs"]
mod tests;

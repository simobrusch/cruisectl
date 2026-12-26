//! Checks that refuse the title of the pull request.
//!
//! No change of the files helps against them. So they start no round of the agent: the title
//! is changed once, and after that the user is asked.

use super::points::failed_checks;
use super::{Attempt, Counts, Facts, FirstError, Phase, Work};
use crate::domain::Check;

/// With one of these, a title is the one of a pull request.
const OF_PR: [&str; 8] = [
    "pr",
    "prs",
    "pull",
    "semantic",
    "conventional",
    "commit",
    "commits",
    "commitlint",
];
/// Next to these alone, a title can't be the one of something else.
const GENERIC: [&str; 14] = [
    "title",
    "check",
    "checks",
    "checker",
    "lint",
    "linter",
    "lints",
    "validate",
    "validation",
    "validator",
    "verify",
    "enforce",
    "format",
    "the",
];
const QUOTES: [(char, char); 7] = [
    ('"', '"'),
    ('\'', '\''),
    ('`', '`'),
    ('“', '”'),
    ('‘', '’'),
    ('«', '»'),
    ('[', ']'),
];

/// Whether another title may help and nobody has tried one yet. Once the team has the pull
/// request, its title doesn't change without the user.
pub(super) fn may_repair(work: &Work, facts: &Facts) -> bool {
    let is_ours = matches!(work.phase, Phase::Checking | Phase::Clean);
    is_ours && facts.can_retitle && !work.counts.is_retitled && !refusing_title(facts).is_empty()
}

/// The work once its only try is used up. It counts before anything is sent, so that there
/// is no second one after a crash.
pub(super) fn with_try(work: Work, facts: &Facts) -> Work {
    let attempts = refusing_title(facts).into_iter().filter_map(attempt_of);
    Work {
        refused: attempts.collect(),
        counts: Counts {
            is_retitled: true,
            ..work.counts
        },
        ..work
    }
}

/// The runs that have only seen the title before ours. GitHub doesn't start all of them
/// again by itself when a title changes.
pub(super) fn stale_runs(work: &Work, facts: &Facts) -> Vec<u64> {
    let attempts = refusing_title(facts).into_iter().filter_map(attempt_of);
    let stale = attempts.filter(|attempt| work.refused.contains(attempt));
    let mut runs: Vec<u64> = stale.map(|attempt| attempt.run).collect();
    runs.dedup();
    runs
}

fn attempt_of(check: Check) -> Option<Attempt> {
    Some(Attempt {
        run: check.run?,
        attempt: check.attempt?,
    })
}

/// The failed checks that are about the title.
pub fn refusing_title(facts: &Facts) -> Vec<Check> {
    let mut checks = failed_checks(&facts.evidence);
    checks.retain(|check| {
        let names = [Some(&check.name), check.workflow.as_ref()];
        let mut errors = facts.errors.iter().filter(|e| e.check == check.name);
        names.into_iter().flatten().any(|name| names_title(name))
            || errors.any(|error| quotes_title(error, &facts.title))
    });
    checks
}

/// Whether a check with this name is about the title of a pull request.
fn names_title(name: &str) -> bool {
    let words = words(name);
    let has = |word: &str| words.iter().any(|other| other == word);
    let is_of_pr = OF_PR.into_iter().any(has);
    let is_semantic = has("semantic") && ["pr", "prs", "pull"].into_iter().any(has);
    let is_alone = || words.iter().all(|word| GENERIC.contains(&word.as_str()));
    is_semantic || (has("titles") && is_of_pr) || (has("title") && (is_of_pr || is_alone()))
}

/// The words in small letters, also those of `PRTitle` and `prTitle`.
fn words(name: &str) -> Vec<String> {
    let signs: Vec<char> = name.chars().collect();
    let mut words = vec![String::new()];
    for (at, sign) in signs.iter().enumerate() {
        let before = at.checked_sub(1).map(|before| signs[before]);
        let is_next_small = signs.get(at + 1).is_some_and(|next| next.is_lowercase());
        let begins = sign.is_uppercase()
            && before.is_some_and(|c| c.is_lowercase() || (c.is_uppercase() && is_next_small));
        if begins || !sign.is_alphanumeric() {
            words.push(String::new());
        }
        if sign.is_alphanumeric()
            && let Some(word) = words.last_mut()
        {
            word.extend(sign.to_lowercase());
        }
    }
    words.retain(|word| !word.is_empty());
    words
}

/// Whether an error speaks of a title and has all of ours, and not as a part of a longer
/// one. Such words can be in the output of any test.
fn quotes_title(error: &FirstError, title: &str) -> bool {
    let title = one_line(title);
    if title.is_empty() {
        return false;
    }
    let lines: Vec<String> = error.text.lines().map(one_line).collect();
    let is_quoted = lines.iter().any(|line| {
        let mut places = line.match_indices(&title);
        places.any(|(at, _)| is_whole(&line[..at], &line[at + title.len()..]))
    });
    // The title itself can have this word.
    let others = lines.join(" ").replace(&title, " ");
    is_quoted && words(&others).iter().any(|word| word == "title")
}

/// Whether nothing of a longer title is around it: it has quotes, or it ends its line after
/// a colon or alone.
fn is_whole(before: &str, after: &str) -> bool {
    let is_in = |(opening, closing)| before.ends_with(opening) && after.starts_with(closing);
    let is_last = after.is_empty() && (before.is_empty() || before.ends_with(": "));
    is_last || QUOTES.into_iter().any(is_in)
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

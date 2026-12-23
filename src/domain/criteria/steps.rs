//! The words of scenarios, as in Gherkin, in English and German.

/// What a line of a scenario starts with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Word {
    Step(Step),
    Scenario,
    /// The rows with values for a scenario.
    Examples,
    /// Steps that come before each scenario.
    Background,
    /// A group of scenarios.
    Rule,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Step {
    /// One more of the same.
    And,
    Given,
    When,
    Then,
}

const STEPS: [(&str, Step); 11] = [
    ("given", Step::Given),
    ("when", Step::When),
    ("then", Step::Then),
    ("and", Step::And),
    ("but", Step::And),
    ("angenommen", Step::Given),
    ("gegeben", Step::Given),
    ("wenn", Step::When),
    ("dann", Step::Then),
    ("und", Step::And),
    ("aber", Step::And),
];
/// They can go on without a colon, as in `Scenario 1`.
const SCENARIOS: [&str; 3] = ["scenario", "szenario", "szenariogrundriss"];
const EXAMPLE: [&str; 2] = ["example", "beispiel"];
const NAMES: [(Word, &[&str]); 3] = [
    (Word::Examples, &["examples", "beispiele"]),
    (
        Word::Background,
        &["background", "hintergrund", "grundlage"],
    ),
    (Word::Rule, &["rule", "regel"]),
];
const FEATURES: [&str; 2] = ["feature", "funktionalität"];
/// What can belong to `Gegeben`.
const VERBS: [&str; 4] = ["sei", "seien", "ist", "sind"];

/// Signs and numbers before the word don't matter.
pub(super) fn word(text: &str) -> Option<Word> {
    word_at_start(bare(text))
}

/// The text from its first word on, or from the step after a number such as
/// `AC1:`.
fn bare(text: &str) -> &str {
    let text = text.trim_start_matches(|c: char| !c.is_alphabetic());
    let rest = after_number(text).filter(|rest| step(&first_word(rest)).is_some());
    rest.unwrap_or(text)
}

/// What comes after a word with a number and a sign.
fn after_number(text: &str) -> Option<&str> {
    let number = text.trim_start_matches(char::is_alphabetic);
    let number = number.trim_start_matches([' ', '-', '_']);
    let rest = number.trim_start_matches(|c: char| !c.is_alphabetic());
    let label = number[..number.len() - rest.len()].trim_end();
    let has_sign = label.contains([':', ')', ']', '-', '–']) || label.ends_with('.');
    let is_one = label.starts_with(|c: char| c.is_ascii_digit()) && has_sign;
    (is_one && !names_scenario(text)).then_some(rest)
}

fn step(word: &str) -> Option<Step> {
    let mut steps = STEPS.iter();
    steps.find(|(name, _)| *name == word).map(|(_, step)| *step)
}

fn names_scenario(text: &str) -> bool {
    let first = first_word(text);
    SCENARIOS.contains(&&*first) || EXAMPLE.contains(&&*first)
}

/// In code, only a `*` can stand before the word, or instead of it.
pub(super) fn word_in_code(text: &str) -> Option<Word> {
    if text.trim_start().starts_with("* ") {
        return Some(Word::Step(Step::And));
    }
    word_at_start(text.trim_start())
}

fn word_at_start(text: &str) -> Option<Word> {
    if let Some(step) = step(&first_word(text)) {
        return Some(Word::Step(step));
    }
    if names_scenario(text) {
        return Some(Word::Scenario);
    }
    let name = text.split(':').next().unwrap_or_default();
    let name = name.trim().to_lowercase();
    let mut names = NAMES.iter();
    let (word, _) = names.find(|(_, names)| names.contains(&&*name))?;
    Some(*word)
}

/// Whether this is the title of a scenario, whatever comes below it.
pub(super) fn is_scenario(title: &str) -> bool {
    let title = title.trim_start_matches(|c: char| !c.is_alphabetic());
    SCENARIOS.contains(&&*first_word(title))
}

/// Whether code is written in this form. Tags and comments can be above it.
pub(super) fn is_scenario_code(text: &str) -> bool {
    let mut lines = text.lines().map(str::trim);
    let first = lines.find(|line| !is_skipped(line));
    first.is_some_and(|line| word_in_code(line).is_some() || FEATURES.contains(&&*first_word(line)))
}

/// Whether a line of code says nothing about the scenario.
pub(super) fn is_skipped(line: &str) -> bool {
    line.trim().is_empty() || line.trim_start().starts_with(['@', '#'])
}

/// Whether there is only the word of the step, so that its text comes below.
pub(super) fn is_alone(text: &str) -> bool {
    words(bare(text))
        .skip(1)
        .all(|word| VERBS.contains(&&*word))
}

/// Whether a step says itself what comes then.
pub(super) fn is_whole(text: &str) -> bool {
    let text = bare(text).to_lowercase();
    let has = |names: [&str; 2]| words(&text).skip(1).any(|word| names.contains(&&*word));
    let is_after_comma = [", then ", ", dann "]
        .iter()
        .any(|then| text.contains(then));
    is_after_comma || (has(["when", "wenn"]) && has(["then", "dann"]))
}

/// Whether the sentence goes on after a comma, as in `Given a card, it works`.
/// A German one has a comma right after its first word too.
pub(super) fn has_two_parts(text: &str) -> bool {
    let rest = bare(text).split_once(char::is_whitespace);
    rest.is_some_and(|(_, rest)| rest.contains(", "))
}

fn first_word(text: &str) -> String {
    words(text).next().unwrap_or_default()
}

fn words(text: &str) -> impl Iterator<Item = String> {
    let words = text.split(|c: char| !c.is_alphanumeric());
    words.filter(|word| !word.is_empty()).map(str::to_lowercase)
}

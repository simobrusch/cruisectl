//! Sentences that only say that something failed, or that it was stopped.

/// GitHub's closing words, which follow on every failure.
pub(super) fn is_end(text: &str) -> bool {
    is_exit(text) || is_cancelled(text)
}

pub(super) fn is_exit(text: &str) -> bool {
    starts(without_error(text), "process completed with exit code")
}

pub(super) fn is_cancelled(text: &str) -> bool {
    let text = text.trim();
    let subjects = [
        "the operation",
        "the run",
        "the job",
        "the strategy configuration",
    ];
    let is_past =
        |subject: &&str| starts(text, subject) && starts(&text[subject.len()..], " was canceled");
    subjects.iter().any(is_past) || starts(text, "canceling since")
}

pub(super) fn is_timeout(text: &str) -> bool {
    starts(text, "the action ") && text.contains(" has timed out after ")
}

/// Whether the text at most names a command and the number it ended with, such
/// as `The process '/usr/bin/git' failed with exit code 128`.
pub(super) fn is_only_exit(text: &str) -> bool {
    let text = without_error(text);
    let lower = text.to_ascii_lowercase();
    lower.contains("elifecycle")
        || lower.contains("did not complete successfully: exit code")
        || is_make(&lower)
        || is_npm(&lower)
        || is_exit_sentence(&lower)
}

/// Whether the text says with which number a command ended. If it has a reason
/// too, that can still be the one of another program.
pub(super) fn names_exit(text: &str) -> bool {
    at_exit(&text.to_ascii_lowercase()).is_some()
}

/// The text before and after `exit code 1`.
fn at_exit(lower: &str) -> Option<(&str, &str)> {
    let phrases = [
        "exit code",
        "exit status",
        "exited with code",
        "exited with status",
        "exited with",
    ];
    let phrase = phrases
        .iter()
        .find_map(|phrase| Some((lower.find(phrase)?, phrase.len())));
    let (start, size) = phrase?;
    let number = lower[start + size..].trim_start_matches([':', ' ', '#', '-']);
    let rest = number.trim_start_matches(|c: char| c.is_ascii_digit());
    (rest.len() < number.len()).then_some((lower[..start].trim(), rest))
}

fn is_exit_sentence(lower: &str) -> bool {
    let Some((before, rest)) = at_exit(lower) else {
        return false;
    };
    let is_over = !rest.contains(char::is_alphanumeric);
    let words = [
        "process",
        "command",
        "script",
        "recipe",
        "failed",
        "exited",
        "ended",
        "terminated",
    ];
    let is_quoted = before.len() > 1 && before.starts_with('"') && before.ends_with('"');
    let names_command =
        before.is_empty() || is_quoted || words.iter().any(|word| before.contains(word));
    // A colon or a bracket parts the sentence from a real message before it.
    let is_whole = !before.contains(": ") && !before.contains('(');
    (is_over && names_command && is_whole) || before.contains("command failed")
}

/// `make: *** [Makefile:3: test] Error 2`
fn is_make(lower: &str) -> bool {
    let (_, code) = lower.rsplit_once(" error ").unwrap_or_default();
    lower.starts_with("make")
        && lower.contains(": *** [")
        && code.starts_with(|c: char| c.is_ascii_digit())
}

/// What npm writes after a script failed. It names the script, not the reason.
fn is_npm(lower: &str) -> bool {
    let Some(rest) = after_npm(lower) else {
        return false;
    };
    let is_number = |text: &str| text.starts_with(|c: char| c.is_ascii_digit());
    let labels = [
        "errno",
        "path ",
        "workspace ",
        "location ",
        "command ",
        "signal ",
        "lifecycle script",
    ];
    rest.is_empty()
        || rest.strip_prefix("code ").is_some_and(is_number)
        || rest.starts_with("a complete log of this run")
        || labels.iter().any(|label| rest.starts_with(label))
}

/// The text behind `npm error` or, in older versions, `npm ERR!`.
pub(super) fn after_npm(text: &str) -> Option<&str> {
    let start = ["npm error", "npm err!"]
        .iter()
        .find(|start| starts(text, start))?;
    Some(text[start.len()..].trim())
}

pub(super) fn without_error(text: &str) -> &str {
    let text = text.trim();
    let start = ["error: ", "error "]
        .iter()
        .find(|start| starts(text, start));
    start.map_or(text, |start| text[start.len()..].trim_start())
}

/// Ignores case. `start` is in lower case.
pub(super) fn starts(text: &str, start: &str) -> bool {
    let head = text.as_bytes().get(..start.len());
    head.is_some_and(|head| head.eq_ignore_ascii_case(start.as_bytes()))
}

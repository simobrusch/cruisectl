//! Reads programs that write one event as JSON per line, and finds the answer
//! in what a model wrote.

use serde_json::{Deserializer, Error, Value};

use super::Candidate;

/// In bytes. A longer answer is not one we asked for.
const MOST_TEXT: usize = 256 * 1024;
/// How often a text may be read. A hostile one could open an object many times
/// and never close it, and then each start would be read to the end.
const MOST_READING: usize = 8;

/// Lines of another kind, such as a notice, are left out.
pub(super) fn events(text: &str) -> impl Iterator<Item = Value> {
    text.lines()
        .filter_map(|line| serde_json::from_str(line).ok())
}

/// All that the model wrote. If it wrote too much, the end is searched for the
/// answer, and the beginning is kept as a draft.
pub(super) fn candidate(messages: &[String]) -> Candidate {
    let messages = messages.iter().filter(|message| !message.is_empty());
    let text = &messages.map(String::as_str).collect::<Vec<_>>().join("\n");
    let mut start = text.len().saturating_sub(MOST_TEXT);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    let mut end = text.len().min(MOST_TEXT);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    Candidate {
        values: objects(&text[start..]),
        text: text[..end].into(),
    }
}

/// Every JSON object in what a model wrote, the last one last.
pub(crate) fn objects_in(message: &str) -> Vec<Value> {
    candidate(&[message.into()]).values
}

/// The JSON objects in a text, which may have words or a fence around them.
fn objects(text: &str) -> Vec<Value> {
    let mut found = Vec::new();
    let mut budget = text.len().saturating_mul(MOST_READING);
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        rest = &rest[start..];
        let mut values = Deserializer::from_str(rest).into_iter::<Value>();
        let (read, used) = match values.next() {
            Some(Ok(value)) => {
                found.push(value);
                (values.byte_offset(), values.byte_offset())
            }
            Some(Err(error)) => (offset(rest, &error), 1),
            None => break,
        };
        let Some(left) = budget.checked_sub(read) else {
            break;
        };
        budget = left;
        rest = &rest[used..];
    }
    found
}

/// How far a text was read until this error.
fn offset(text: &str, error: &Error) -> usize {
    let lines = text.split_inclusive('\n').take(error.line() - 1);
    lines.map(str::len).sum::<usize>() + error.column()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use serde_json::json;

    use super::*;

    #[test]
    fn all_objects_are_found_among_words() {
        let object = json!({"title": "a } b"});
        let cases = [
            (r#"{"title": "a } b"}"#, vec![object.clone()]),
            (
                "Here {it} is:\n```json\n{\"title\": \"a } b\"}\n```\nDone {}",
                vec![object, json!({})],
            ),
            (r#"{"a": {"b": 1}, "#, vec![json!({"b": 1})]),
            ("", vec![]),
            ("no", vec![]),
            ("[1]", vec![]),
            (r#"{"title": "#, vec![]),
        ];
        for (text, expected) in cases {
            assert_eq!(objects(text), expected, "{text}");
        }
    }

    #[test]
    fn a_hostile_text_is_given_up_soon() {
        let list = format!("{}[{}", r#"{"a":"#.repeat(50), "1,".repeat(490_000));
        let lines = format!("{}[{}", "{\"a\":\n".repeat(50), "1,\n".repeat(300_000));
        for text in [
            list,
            lines,
            r#"{"a":"#.repeat(190_000),
            "{".repeat(1_000_000),
        ] {
            let start = Instant::now();

            assert!(candidate(&[text]).values.is_empty());

            assert!(start.elapsed() < Duration::from_secs(3));
        }
    }

    #[test]
    fn of_a_long_text_the_last_object_and_the_first_words_count() {
        let text = format!("First {} {{\"a\": 1}}", "ä".repeat(MOST_TEXT));

        let candidate = candidate(&[text]);

        assert_eq!(candidate.values, [json!({"a": 1})]);
        assert!(candidate.text.starts_with("First ä"));
        assert!(candidate.text.len() <= MOST_TEXT);
    }

    #[test]
    fn other_lines_are_no_events() {
        let text = "Warning: {old}\n{\"type\": \"a\"}\n\n{\"type\": \"b\"}\r\n{\"type\":";

        let events: Vec<_> = events(text).collect();

        assert_eq!(events, [json!({"type": "a"}), json!({"type": "b"})]);
    }
}

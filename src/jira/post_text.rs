//! The text of a comment, from Markdown to a document of Jira.
//!
//! Nothing gets lost on the way: what the converter can't take is refused. Only
//! people that the user picked become mentions. An `@` in any other text, such
//! as one that was pasted, stays text and notifies nobody.

use serde_json::{Value, json};

use super::adf::{Placeholder, open};
use crate::domain::Person;
use crate::ports::OpenedComment;

/// A text that is ready to be sent.
#[derive(Clone, Debug, PartialEq)]
pub struct PostText {
    pub body: Value,
    /// Who gets notified, each name once.
    pub mentions: Vec<String>,
    /// What the user took out of the comment, although Markdown can't express it.
    pub gone: Vec<String>,
}

/// Why the comment can't be edited here, or its text.
pub fn opened(body: &Value) -> Result<OpenedComment, String> {
    let editable = open(body).map_err(|why| format!("{why} Edit it in your browser instead."))?;
    Ok(OpenedComment {
        text: editable.text().trim_end().into(),
        body: body.clone(),
    })
}

/// `before` is the comment as it was opened, `None` for a new one.
pub fn post_text(
    typed: &str,
    people: &[Person],
    before: Option<&Value>,
) -> Result<PostText, String> {
    let empty = json!({"type": "doc", "version": 1, "content": []});
    let editable = open(before.unwrap_or(&empty)).map_err(|why| why.to_string())?;
    let (mut body, gone) = match editable.close(typed) {
        Ok(body) => (body, Vec::new()),
        Err(problem) if problem.can_be_confirmed() => {
            let body = editable.close_without(typed, &problem.missing);
            (body.map_err(|why| why.to_string())?, problem.missing)
        }
        Err(problem) => return Err(problem.to_string()),
    };
    let mut people: Vec<&Person> = people.iter().filter(|x| !x.name.is_empty()).collect();
    // `@Anna Lee` is not `@Anna`.
    people.sort_by_key(|person| std::cmp::Reverse(person.name.len()));
    let mut mentions = Vec::new();
    mention(&mut body, &people, &mut mentions);
    Ok(PostText {
        body,
        mentions,
        gone: gone.iter().map(Placeholder::to_string).collect(),
    })
}

/// Code and links keep their text.
fn mention(node: &mut Value, people: &[&Person], found: &mut Vec<String>) {
    if node["type"] == "codeBlock" {
        return;
    }
    let Some(content) = node.get_mut("content").and_then(Value::as_array_mut) else {
        return;
    };
    let old = std::mem::take(content);
    for mut child in old {
        let is_plain = child["type"] == "text" && !is_marked(&child);
        if is_plain {
            content.extend(split(&child, people, found));
        } else {
            mention(&mut child, people, found);
            content.push(child);
        }
    }
}

fn is_marked(node: &Value) -> bool {
    let mut marks = node["marks"].as_array().into_iter().flatten();
    marks.any(|mark| mark["type"] == "code" || mark["type"] == "link")
}

/// A text with the mentions in it as nodes of their own.
fn split(node: &Value, people: &[&Person], found: &mut Vec<String>) -> Vec<Value> {
    let words = node["text"].as_str().unwrap_or_default();
    let part = |words: &str| {
        let mut part = node.clone();
        part["text"] = json!(words);
        (!words.is_empty()).then_some(part)
    };
    let mut nodes = Vec::new();
    let (mut start, mut from) = (0, 0);
    while let Some(at) = words[from..].find('@').map(|at| from + at) {
        from = at + 1;
        if let Some(person) = named(words, at, people) {
            nodes.extend(part(&words[start..at]));
            let shown = format!("@{}", person.name);
            nodes.push(json!({"type": "mention", "attrs": {"id": person.id, "text": shown}}));
            if !found.contains(&person.name) {
                found.push(person.name.clone());
            }
            from += person.name.len();
            start = from;
        }
    }
    nodes.extend(part(&words[start..]));
    nodes
}

/// The person whose name stands behind the `@` here. An address such as
/// `team@anna` is none.
fn named<'a>(words: &str, at: usize, people: &[&'a Person]) -> Option<&'a Person> {
    let is_word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    if is_word(words[..at].chars().next_back()) {
        return None;
    }
    let after = &words[at + 1..];
    let is_it = |person: &&&Person| {
        let rest = after.strip_prefix(person.name.as_str());
        rest.is_some_and(|rest| !is_word(rest.chars().next()))
    };
    people.iter().find(is_it).copied()
}

#[cfg(test)]
#[path = "post_text_tests.rs"]
mod tests;

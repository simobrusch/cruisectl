//! What the engine says about a change that did not work, against what Jira
//! really got and answered.

use super::super::fake::Answer;
use super::super::*;
use super::watcher::Running;
use crate::ports::PortError;

/// How often each kind of ending was seen.
#[derive(Debug, Default)]
pub struct Endings {
    pub done: usize,
    pub refused: usize,
    pub unclear: usize,
    pub not_sent: usize,
    pub partly: usize,
    /// Changes that still waited for another one.
    pub waiting: usize,
}

/// What Jira knows of one change.
pub struct Facts<'a> {
    made: Vec<&'a str>,
    /// The stories that Jira refused while others may have moved.
    pub refused: Vec<&'a str>,
    /// The last call, unless Jira made it.
    open: Option<(&'a str, &'a Answer)>,
    /// Whether that call surely changed nothing.
    is_refused: bool,
    /// Surely not made.
    left: Vec<&'a str>,
}

impl<'a> Facts<'a> {
    pub fn new(plan: &'a [String], got: &'a [(String, Answer)]) -> Self {
        // The same change may have been asked for again.
        let ours = got.iter().filter(|(call, _)| plan.contains(call));
        let ours = ours.take(plan.len());
        let (made, open): (Vec<_>, Vec<_>) =
            ours.partition(|(_, answer)| matches!(answer, Some(Ok(_))));
        let answers = made
            .iter()
            .filter_map(|(_, answer)| answer.as_ref()?.as_ref().ok());
        let refused = answers.flatten().map(String::as_str).collect();
        let made: Vec<&str> = made.into_iter().map(|(call, _)| call.as_str()).collect();
        assert!(open.len() < 2, "{open:?}");
        let open = open.first().map(|(call, answer)| (call.as_str(), answer));
        // Of several stories, some may have moved in spite of the error.
        let is_refused = open.is_some_and(|(call, answer)| {
            let is_clear = !matches!(
                answer,
                None | Some(Err(PortError::Other(_) | PortError::NoAnswer(_)))
            );
            is_clear && (!call.starts_with("sprint") || call.split(' ').count() == 3)
        });
        let is_open = |call: &str| !is_refused && open.is_some_and(|open| open.0 == call);
        let left = plan.iter().map(String::as_str);
        let left = left.filter(|call| !made.contains(call) && !is_open(call));
        let left = left.collect();
        Self {
            made,
            refused,
            open,
            is_refused,
            left,
        }
    }

    pub fn is_refused_partly(&self) -> bool {
        self.is_refused && !self.made.is_empty()
    }

    /// Whether the text names every refused story.
    pub fn check_refused(&self, text: &str, when: &str) {
        for name in &self.refused {
            assert!(text.contains(name), "{when}: {text} But {name} was refused");
        }
    }

    /// For a change that failed, with or without a stop.
    pub fn check_rest(&self, text: &str, when: &str) {
        let is_partly = text.starts_with("Only partly undone. ");
        assert_eq!(is_partly, !self.made.is_empty(), "{when}: {text}");
        let rest = self.rest();
        if is_partly {
            assert!(text.ends_with(&rest), "{when}: {text} But expected: {rest}");
        } else if self.is_refused {
            assert!(!text.contains("Done: "), "{when}: {text}");
        }
    }

    fn rest(&self) -> String {
        let mut rest = String::new();
        for (what, calls) in [(" Done: ", &self.made), (" Not done: ", &self.left)] {
            if !calls.is_empty() {
                rest = format!("{rest}{what}{}.", names(calls));
            }
        }
        rest
    }

    /// How the text must end.
    fn end(&self) -> String {
        if self.open.is_none() && self.made.is_empty() {
            return "Nothing was changed.".into();
        }
        if self.is_refused && self.made.is_empty() {
            return String::new();
        }
        let is_unclear = self.open.is_some() && !self.is_refused;
        let next = if is_unclear { "Sync to check." } else { "" };
        format!("{next}{}", self.rest())
    }
}

impl Endings {
    /// `got` is what Jira had at the stop.
    pub async fn check(&mut self, running: Running, got: &[(String, Answer)], when: &str) {
        let outcome = running.task.await.expect("act");
        if running.plan.is_empty() {
            let is_told = match &outcome {
                Failed(text) => ["sent to Jira.", "sent, because Jira didn't answer."]
                    .iter()
                    .any(|end| text.ends_with(end)),
                other => *other == done(""),
            };
            assert!(is_told, "{when}: {outcome:?}");
            self.waiting += 1;
            return;
        }
        let facts = Facts::new(&running.plan, &got[running.calls_before..]);
        if !facts.refused.is_empty() {
            let Failed(text) = &outcome else {
                panic!("{when}: {outcome:?} But refused: {:?}", facts.refused)
            };
            facts.check_refused(text, when);
            self.refused += 1;
            return;
        }
        let is_done = facts.open.is_none() && facts.left.is_empty();
        assert_eq!(matches!(outcome, Done(_)), is_done, "{when}: {outcome:?}");
        let text = match outcome {
            Failed(text) => text,
            ActionOutcome::NeedsFields(fields) => {
                let asked = Some(Err(PortError::NeedsFields(fields)));
                let answer = facts.open.map(|(_, answer)| answer);
                assert_eq!(answer, Some(&asked), "{when}");
                self.refused += 1;
                return;
            }
            _ => {
                self.done += 1;
                return;
            }
        };
        facts.check_rest(&text, when);
        let when = format!("{when}: {text}");
        let is_unclear = text.contains("Jira didn't answer");
        assert_eq!(is_unclear, matches!(facts.open, Some((_, None))), "{when}");
        let end = facts.end();
        assert!(text.ends_with(&end), "{when} But expected: {end}");
        if let Some((_, Some(Err(PortError::Changed { now })))) = facts.open {
            let names_it = text.contains(now);
            assert!(
                names_it && text.contains(" Done: ") != facts.made.is_empty(),
                "{when}: {text}"
            );
        } else if let Some((call, answer)) = facts.open {
            let name = name(call);
            let is_only_step = running.plan.len() == 1;
            let target = if is_only_step { who(&name) } else { &name };
            assert!(text.contains(&format!("{target}: ")), "{when}");
            if let Some(Err(error)) = answer {
                assert!(text.contains(&error.to_string()), "{when}");
            }
        }
        self.partly += usize::from(!facts.made.is_empty());
        match facts.open {
            None => self.not_sent += 1,
            Some((_, None)) => self.unclear += 1,
            Some(_) => self.refused += 1,
        }
    }
}

/// `PAY-1, PAY-2 to Sprint 42` for `sprint PAY-1 PAY-2: Some(42)`.
fn name(call: &str) -> String {
    let (what, place) = call.split_once(": ").expect("call");
    let mut words = what.split(' ');
    let kind = words.next().expect("kind");
    let keys: Vec<&str> = words.collect();
    let who = if keys.len() > 3 {
        format!("{} stories", keys.len())
    } else {
        keys.join(", ")
    };
    match (kind, place) {
        ("rank", "the end") => format!("{who} to the end"),
        ("rank", before) => format!("{who} before {before}"),
        ("move", columns) => {
            let (_, to) = columns.split_once(" > ").expect("columns");
            format!("{who} to {to}")
        }
        (_, "None") => format!("{who} to the backlog"),
        (_, sprint) => {
            let id = sprint.trim_start_matches("Some(").trim_end_matches(')');
            format!("{who} to Sprint {id}")
        }
    }
}

/// The stories of a name.
fn who(name: &str) -> &str {
    let end = name.find(" to ").or_else(|| name.find(" before "));
    &name[..end.expect("place")]
}

fn names(calls: &[&str]) -> String {
    let (ranks, others): (Vec<&str>, Vec<&str>) =
        calls.iter().partition(|call| call.starts_with("rank"));
    let mut names: Vec<String> = others.into_iter().map(name).collect();
    if ranks.len() > 3 {
        names.push(format!("the order of {} stories", ranks.len()));
    } else {
        names.extend(ranks.into_iter().map(name));
    }
    names.join("; ")
}

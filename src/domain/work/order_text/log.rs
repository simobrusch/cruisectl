//! Which lines of a log an agent gets.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::Texts;
use crate::domain::{Log, LogLine};

/// How many of the last lines, if there is room.
const LAST: usize = 200;
/// How many before the first error, and as many after it.
const AROUND: usize = 25;
/// In characters. Longer ones are mostly data that nobody reads.
const LONGEST_LINE: usize = 500;

/// Some lines of a log, by their place in it.
pub(super) struct Parts {
    pub lines: BTreeMap<usize, String>,
    /// In bytes.
    pub size: usize,
    /// How many lines come before the first one of the log. `None` if nobody
    /// counted.
    before: Option<u64>,
    /// How many lines there are that say something, or come before one.
    count: usize,
}

/// The last lines and those around the error, as many as there is room for. Of
/// both, the nearest ones come first.
pub(super) fn parts(log: &Log, error: Option<usize>, room: usize, texts: &Texts) -> Parts {
    let says_something = |line: &LogLine| !texts.line(&line.text).is_empty();
    let last = log.lines.iter().rposition(says_something);
    let mut parts = Parts {
        lines: BTreeMap::new(),
        size: 0,
        before: log.before,
        count: last.map_or(0, |last| last + 1),
    };
    for index in in_order(error, parts.count) {
        if parts.lines.contains_key(&index) {
            continue;
        }
        let (line, _) = texts.start(&log.lines[index].text, LONGEST_LINE);
        let size = line.len() + 1;
        if parts.size + size > room {
            break;
        }
        parts.size += size;
        parts.lines.insert(index, line);
    }
    parts
}

/// The places of the lines, the most important first. Some come twice.
fn in_order(error: Option<usize>, count: usize) -> Vec<usize> {
    let error = error.filter(|error| *error < count);
    let around = error.into_iter().flat_map(|error| {
        let beside = (1..=AROUND).flat_map(move |far| [error.checked_sub(far), Some(error + far)]);
        [Some(error)].into_iter().chain(beside)
    });
    let mut around = around.flatten().filter(|index| *index < count);
    let mut last = (0..count).rev().take(LAST);
    let mut all = Vec::new();
    loop {
        let both = [around.next(), last.next()];
        if both == [None, None] {
            return all;
        }
        all.extend(both.into_iter().flatten());
    }
}

impl Parts {
    pub fn add_to(&self, job: &mut Value) {
        let mut parts: Vec<(Option<u64>, Vec<&str>)> = Vec::new();
        let mut next = 0;
        for (&index, line) in &self.lines {
            let gap = (index - next) as u64;
            match parts.last_mut() {
                Some((_, lines)) if gap == 0 => lines.push(line),
                Some(_) => parts.push((Some(gap), vec![line])),
                None => parts.push((self.before.map(|before| before + gap), vec![line])),
            }
            next = index + 1;
        }
        let part = |(gap, lines): &(Option<u64>, Vec<&str>)| json!({ "left_out_before": gap, "text": lines.join("\n") });
        job["log"] = parts.iter().map(part).collect();
        if next < self.count {
            job["left_out_after"] = (self.count - next).into();
        }
    }
}

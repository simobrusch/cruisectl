//! Whether two failures are the same one, although lines, durations and
//! temporary folders differ. Everything else that differs is a difference.

use serde::{Deserialize, Serialize};

use super::accidents::without_accidents;
use crate::clean::clean;

/// More of an error isn't compared.
const LONGEST: usize = 500;

/// The first error of a check, without what differs in each run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fingerprint {
    pub check: String,
    pub error: String,
}

impl Fingerprint {
    /// `None` if there is no error to compare.
    pub fn of(check: &str, error: &str) -> Option<Self> {
        let start: String = without_colors(error).chars().take(LONGEST).collect();
        let lines = start.lines().map(clean);
        let kept: Vec<String> = lines
            .flat_map(|line| line_without_accidents(&line))
            .collect();
        let error = kept.join(" ");
        let check = check.to_owned();
        (!error.is_empty()).then_some(Self { check, error })
    }
}

fn line_without_accidents(line: &str) -> Vec<String> {
    let words: Vec<&str> = line.split_whitespace().collect();
    (0..words.len())
        .map(|nth| without_accidents(&words, nth))
        .collect()
}

/// Leaves out the codes that color a log.
fn without_colors(text: &str) -> String {
    let mut parts = text.split("\u{1b}[");
    let first = parts.next().unwrap_or_default().to_owned();
    let after_code = |part: &str| {
        let code = |c: char| c.is_ascii_digit() || c == ';';
        let rest = part.trim_start_matches(code);
        let mut rest = rest.chars();
        rest.next();
        rest.as_str().to_owned()
    };
    parts.map(after_code).fold(first, |all, part| all + &part)
}

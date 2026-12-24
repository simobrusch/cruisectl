//! Finds old lines in a text word by word. They can be in the middle of a line, on
//! more than one line, or have other space in them.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::time::Instant;

use super::text_lines::{Counts, key, tokens};

/// The words and signs of all lines of a text, each with its line.
struct Stream<'a>(Vec<(&'a [u8], usize)>);

impl<'a> Stream<'a> {
    /// `None` if it would take too long.
    fn of(lines: &[&'a [u8]], until: Instant) -> Option<Self> {
        let mut all = Vec::new();
        for (at, line) in lines.iter().enumerate() {
            if Instant::now() >= until {
                return None;
            }
            all.extend(tokens(line).into_iter().map(|token| (token, at)));
        }
        Some(Self(all))
    }
}

/// Old lines, put together by what they begin with.
struct Traces<'a> {
    next: HashMap<(usize, &'a [u8]), usize>,
    /// Which old line ends at a step.
    ends: HashMap<usize, usize>,
}

impl<'a> Traces<'a> {
    /// Leaves out lines with a word that isn't in `now`.
    fn of(old: &HashSet<&'a [u8]>, now: &Stream<'_>, until: Instant) -> Option<Self> {
        let known: HashSet<&[u8]> = now.0.iter().map(|(token, _)| *token).collect();
        let mut traces = Self {
            next: HashMap::new(),
            ends: HashMap::new(),
        };
        for line in old {
            if Instant::now() >= until {
                return None;
            }
            let tokens = tokens(line);
            if tokens.is_empty() || !tokens.iter().all(|token| known.contains(token)) {
                continue;
            }
            let mut step = 0;
            for token in tokens {
                let new = traces.next.len() + 1;
                step = *traces.next.entry((step, token)).or_insert(new);
            }
            // Two that differ only in their space are the same.
            let new = traces.ends.len();
            traces.ends.entry(step).or_insert(new);
        }
        Some(traces)
    }

    /// For each old line, the lines of the text that have it.
    fn find(&self, text: &Stream<'_>, until: Instant) -> Option<Vec<Vec<Range<usize>>>> {
        let mut found = vec![Vec::new(); self.ends.len()];
        for start in 0..text.0.len() {
            if start % 64 == 0 && Instant::now() >= until {
                return None;
            }
            let mut step = 0;
            for (token, line) in &text.0[start..] {
                let Some(next) = self.next.get(&(step, *token)) else {
                    break;
                };
                step = *next;
                if let Some(old) = self.ends.get(&step) {
                    found[*old].push(text.0[start].1..line + 1);
                }
            }
        }
        Some(found)
    }
}

/// The texts that an old line may still be in.
pub(super) struct Allowed<'a> {
    /// As main has it, also where both sides have changed the text.
    pub main: Vec<&'a [u8]>,
    /// Only the places that both sides have changed.
    pub base: Vec<&'a [u8]>,
    pub ours: Vec<&'a [u8]>,
}

/// Those lines of `now` in which there is an old line more often than main and we
/// together have it. `None` if it would take too long.
pub(super) fn traces(
    old: &HashSet<&[u8]>,
    allowed: &Allowed<'_>,
    now: &[&[u8]],
    until: Instant,
) -> Option<Vec<usize>> {
    let text = Stream::of(now, until)?;
    let traces = Traces::of(old, &text, until)?;
    let found = traces.find(&text, until)?;
    if found.iter().all(Vec::is_empty) {
        return Some(Vec::new());
    }
    let count = |lines| traces.find(&Stream::of(lines, until)?, until);
    let (main, base) = (count(&allowed.main)?, count(&allowed.base)?);
    let ours = count(&allowed.ours)?;
    let sides = [&allowed.main, &allowed.ours].map(|lines| Counts::of_lines(lines));
    let is_known = |at: usize| sides.iter().any(|side| side.get(key(now[at])) > 0);
    let mut lines = HashSet::new();
    for (at, mut places) in found.into_iter().enumerate() {
        let by_us = ours[at].len().saturating_sub(base[at].len());
        let more = places.len().saturating_sub(main[at].len() + by_us);
        // Lines that no side has come first, and then the last ones.
        places.reverse();
        places.sort_by_key(|place| place.clone().all(is_known));
        lines.extend(places.into_iter().take(more).flatten());
    }
    let mut lines: Vec<usize> = lines.into_iter().collect();
    lines.sort_unstable();
    Some(lines)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::super::hunks::lines;
    use super::*;

    /// The texts are the old lines, main's, the solution, and then what both sides
    /// have made of the old text.
    fn found([old, main, now, base, ours]: [&str; 5], until: Instant) -> Option<Vec<usize>> {
        let old = lines(old.as_bytes()).into_iter().collect();
        let [main, base, ours] = [main, base, ours].map(|text| lines(text.as_bytes()));
        let allowed = Allowed { main, base, ours };
        traces(&old, &allowed, &lines(now.as_bytes()), until)
    }

    #[test]
    fn an_old_line_is_found_wherever_it_is() {
        let soon = Instant::now() + Duration::from_secs(60);
        for (texts, expected) in [
            (["f(a)", "x\ny", "x\ny", "", ""], vec![]),
            (["f(a)", "x\ny", "x\nif b: f( a );\ny", "", ""], vec![1]),
            (["f(a)", "x", "x\nf(\n  a\n)", "", ""], vec![1, 2, 3]),
            (["f(a)\ng", "x", "g\nx\nf(a)", "", ""], vec![0, 2]),
            (["f(a)\nf(a, b)", "x", "f(a, b)", "", ""], vec![0]),
            // Main has it within another line, and once is enough.
            (["f(a)", "f(a) + m", "f(a) + m", "", ""], vec![]),
            (["f(a)", "f(a) + m", "f(a)\nf(a) + m", "", ""], vec![0]),
            // We have added it once more.
            (["f(a)", "", "g(f(a))", "f(a)", "f(a)\ng(f(a))"], vec![]),
            (
                ["f(a)", "", "f(a)\ng(f(a))", "f(a)", "f(a)\ng(f(a))"],
                vec![1],
            ),
        ] {
            assert_eq!(found(texts, soon), Some(expected), "{texts:?}");
        }
        assert_eq!(found(["a", "", "a", "", ""], Instant::now()), None);
    }
}

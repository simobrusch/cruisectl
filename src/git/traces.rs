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

/// Those lines of `now` that no side has, and in which there is an old line. A line
/// of main that is gone can have lent it. `by_us` are lines that only we have added.
/// `None` if it would take too long.
pub(super) fn traces(
    old: &HashSet<&[u8]>,
    [main, by_us]: [&[&[u8]]; 2],
    now: &[&[u8]],
    until: Instant,
) -> Option<Vec<usize>> {
    let [mut of_main, mut of_us] = [main, by_us].map(Counts::of_lines);
    let is_new = |line: &&[u8]| of_main.take(key(line)) == 0 && of_us.take(key(line)) == 0;
    let is_new: Vec<bool> = now.iter().map(is_new).collect();
    let text = Stream::of(now, until)?;
    let traces = Traces::of(old, &text, until)?;
    let mut found = traces.find(&text, until)?;
    for places in &mut found {
        places.retain(|place| is_new[place.clone()].contains(&true));
    }
    if found.iter().all(Vec::is_empty) {
        return Some(Vec::new());
    }
    let main = main.iter().copied();
    let gone: Vec<&[u8]> = main.filter(|line| of_main.take(key(line)) > 0).collect();
    let gone = traces.find(&Stream::of(&gone, until)?, until)?;
    let more = found.into_iter().zip(&gone).flat_map(|(places, lent)| {
        let more = places.len().saturating_sub(lent.len());
        places.into_iter().rev().take(more).flatten()
    });
    let mut lines: Vec<usize> = more.collect();
    lines.sort_unstable();
    lines.dedup();
    Some(lines)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::super::hunks::lines;
    use super::*;

    /// The texts are the old lines, main's, those that we have added, and the solution.
    fn found(texts: [&str; 4], until: Instant) -> Option<Vec<usize>> {
        let [old, main, by_us, now] = texts.map(|text| lines(text.as_bytes()));
        let old = old.into_iter().collect();
        traces(&old, [&main, &by_us], &now, until)
    }

    #[test]
    fn an_old_line_is_found_wherever_it_is() {
        let soon = Instant::now() + Duration::from_secs(60);
        for (texts, expected) in [
            (["f(a)", "x\ny", "", "x\ny"], vec![]),
            (["f(a)", "x\ny", "", "x\nif b: f( a );\ny"], vec![1]),
            (["f(a)", "x", "", "x\nf(\n  a\n)"], vec![1, 2, 3]),
            (["f(a)\ng", "x", "", "g\nx\nf(a)"], vec![0, 2]),
            (["f(a)\nf(a, b)", "x", "", "f(a, b)"], vec![0]),
            // Main has it within another line, and once is enough.
            (["f(a)", "f(a) + m", "", "f(a) + m"], vec![]),
            (["f(a)", "f(a) + m", "", "f(a) + m + o"], vec![]),
            (["f(a)", "f(a) + m", "", "f(a)\nf(a) + m"], vec![0]),
            // We have it within another line too, and the solution has both.
            (
                ["f(a)", "f(a) + m", "f(a) + o", "f(a) + o\nf(a) + m"],
                vec![],
            ),
            (["f(a)", "", "g(f(a))", " f(a)"], vec![0]),
            // The end of one line and the start of the next one.
            (["a b", "x a", "b y", "x a\nb y"], vec![]),
        ] {
            assert_eq!(found(texts, soon), Some(expected), "{texts:?}");
        }
        assert_eq!(found(["a", "", "", "a"], Instant::now()), None);
    }
}

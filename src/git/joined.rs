//! A line that both sides have changed can't be in the solution as main has it.

use std::time::Instant;

use super::text_lines::{Counts, aligned, tokens};

/// Nobody writes a longer line, and it would take long to compare it.
const MOST: usize = 2000;

/// The versions of one line before the solution.
#[derive(Clone, Copy, Debug)]
pub(super) struct Versions<'a> {
    pub base: &'a [u8],
    pub main: &'a [u8],
    pub ours: &'a [u8],
}

impl Versions<'_> {
    /// Whether `now` has both changes in their order and nothing else, as if Git
    /// had merged the words instead of the lines. Only a comma can be new, since two
    /// additions often need one between them.
    pub fn are_joined_in(&self, now: &[u8], until: Instant) -> bool {
        self.has_space_of(now) && self.has_words_of(now, until).unwrap_or(false)
    }

    /// The space at the start is main's, unless only we have changed it.
    fn has_space_of(&self, now: &[u8]) -> bool {
        let is_by_main = space(self.main) != space(self.base);
        space(now) == space(if is_by_main { self.main } else { self.ours })
    }

    fn has_words_of(&self, now: &[u8], until: Instant) -> Option<bool> {
        let [base, main, ours, now] = [self.base, self.main, self.ours, now].map(tokens);
        if [&base, &main, &ours, &now]
            .iter()
            .any(|all| all.len() > MOST)
        {
            return None;
        }
        let to_main = aligned(&base, &main, until)?;
        let to_ours = aligned(&base, &ours, until)?;
        // Each side without what the other one has taken away.
        let main = left(&main, &to_main.old, &to_ours.new);
        let ours = left(&ours, &to_ours.old, &to_main.new);
        let shared = to_main.new.iter().zip(&to_ours.new).zip(&base);
        let shared = shared.filter(|((main, ours), _)| main.is_some() && ours.is_some());
        let shared = Counts::of(shared.map(|(_, token)| *token));
        let [in_main, in_ours] = [&main, &ours].map(|all| Counts::of(all.iter().copied()));
        let is_known = |(token, times): (&[u8], usize)| {
            token == b"," || times + shared.get(token) <= in_main.get(token) + in_ours.get(token)
        };
        let has_no_other = Counts::of(now.iter().copied()).iter().all(is_known);
        Some(has_no_other && are_in_order(&main, &now) && are_in_order(&ours, &now))
    }
}

fn space(line: &[u8]) -> &[u8] {
    &line[..line.len() - line.trim_ascii_start().len()]
}

/// `old` has the place of each token in the old line, and `other` that of each
/// old token on the other side.
fn left<'a>(all: &[&'a [u8]], old: &[Option<usize>], other: &[Option<usize>]) -> Vec<&'a [u8]> {
    let all = all.iter().zip(old);
    let left = all.filter(|(_, old)| old.is_none_or(|old| other[old].is_some()));
    left.map(|(token, _)| *token).collect()
}

fn are_in_order(few: &[&[u8]], all: &[&[u8]]) -> bool {
    let mut all = all.iter();
    few.iter().all(|one| all.any(|other| other == one))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn joined([base, main, ours, now]: [&str; 4]) -> bool {
        let versions = Versions {
            base: base.as_bytes(),
            main: main.as_bytes(),
            ours: ours.as_bytes(),
        };
        let soon = Instant::now() + Duration::from_secs(60);
        versions.are_joined_in(now.as_bytes(), soon)
    }

    #[test]
    fn a_line_with_both_changes_is_right() {
        for versions in [
            ["f(a)", "f(a, m)", "f(a, o)", "f(a, o, m)"],
            ["f(a)", "f(a, m)", "f(a, o)", "f(a, m, o)"],
            ["f()", "f(m)", "f(o)", "f(o, m)"],
            ["f(a, b)", "f(a)", "f(a, b, c)", "f(a, c)"],
            ["log(a).at(b)", "at(b)", "log(a).at(s(b))", "at(s(b))"],
            ["use .a(b)", "use ..a(b)", "use .a(b, o)", "use ..a(b, o)"],
            [" f(a)", " f(a, m)", "  f(a)", "  f(a, m)"],
            [" f(a)", "  f(a, m)", "f(a)", "  f(a, m)"],
        ] {
            assert!(joined(versions), "{versions:?}");
        }
    }

    #[test]
    fn any_other_line_is_not() {
        for versions in [
            // Main's words, but as a comment or in another sense.
            ["c = 3", "c = 30", "c = 3 + x", "c = 3 + x # 30"],
            ["c = 3", "c = 30", "c = 3 + x", "c = 3 + 30"],
            ["f(a)", "f(a, m)", "f(a) // o", "// f(a, m) o"],
            ["f(a)", "f(a, m)", "f(a) // o", "f(a) // o, m"],
            ["f(a)", "f(a, m)", "f(a, o)", "!f(a, m, o)"],
            ["f(a)", "f(a, m, n)", "f(a, o)", "f(a, o, n, m)"],
            ["f(a)", "f(a, m)", "f(a, o)", "f(a, m, m, o)"],
            [" f(a)", " f(a, m)", " f(a, o)", "f(a, m, o)"],
            // Each has taken out something else, and nobody can tell which comma.
            ["f(a, b, c)", "f(a, b)", "f(a, c)", "f(a)"],
            // One change is missing.
            ["f(a)", "f(a, m)", "f(a, o)", "f(a,o)"],
            ["f(a, b)", "f(a)", "f(a, b, o)", "f(a, b,o)"],
            ["f(a)", "f(a, m)", "f(a, o)", "f(a,m)"],
        ] {
            assert!(!joined(versions), "{versions:?}");
        }
        let long = "a ".repeat(MOST + 1);
        assert!(!joined(["a", &long, "a o", &(long.clone() + "o")]));
    }

    #[test]
    fn without_time_it_is_no_such_line() {
        let versions = Versions {
            base: b"f(a)",
            main: b"f(a, m)",
            ours: b"f(a, o)",
        };
        assert!(!versions.are_joined_in(b"f(a, m, o)", Instant::now()));
    }
}

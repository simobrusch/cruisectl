//! Whether a test surely gets to a check of its own. A run shows nothing about that: a
//! test that returns early passes as well.
//!
//! The rule is small on purpose. A test is certain only if one of the plain forms in
//! [`sure`] stands directly in its body, or in a loop there that [`loops`] knows to run,
//! and nothing in the body can leave the test, except its last statement. All the rest is
//! a doubt.
//!
//! # What this doesn't see
//!
//! - What a check compares, and whether it is the one that matters. One is enough, also
//!   if others stand under a condition.
//! - Functions that end the whole program, or that skip the test. The runs show both.
//! - A panic of another reason in a test with `#[should_panic]`.
//! - What only another file says about the name of a check, see [`known`], and a mock
//!   that replaces a check while the tests run.
//!
//! [`known`]: super::known
//! [`loops`]: super::loops
//! [`sure`]: super::sure

use super::super::scan::{Scan, Tongue};
use super::super::statements::statements;
use super::inner::end_of_function;
use super::loops::code_of_loop;
use super::runs::{Range, Runs, on_level};
use super::sure::{Sure, is_plain_end};
use super::unclear::Unclear;

const RETURNS: Runs = Runs::Unknown("it may end before it checks anything");
const UNCHECKED: Runs = Runs::Unknown("no check that is known here surely runs in it");
const UNCLEAR: Runs = Runs::Unknown("only a parser could tell its texts from its code");

/// Looks for early ends in the tests of one file.
pub(super) struct Early<'a> {
    scan: &'a Scan<'a>,
    sure: Sure<'a>,
    unclear: Unclear,
}

/// The names that stand for a test in its own code, as `t` in Go.
pub(super) type Own<'o> = &'o dyn Fn(&str) -> bool;

impl<'a> Early<'a> {
    pub(super) fn new(scan: &'a Scan<'a>) -> Self {
        Self {
            scan,
            sure: Sure::new(scan),
            unclear: Unclear::of(scan),
        }
    }

    /// Whether a test with this list of statements surely checks something.
    pub(super) fn whole(&self, (from, to): Range, own: Own) -> Runs {
        let groups = joined(self.scan, (from, to));
        let mut is_checked = false;
        for (at, group) in groups.iter().enumerate() {
            let is_last = at + 1 == groups.len();
            if !is_last && self.may_leave(*group, own) {
                return RETURNS;
            }
            is_checked |= self.is_check(*group, is_last, own);
        }
        if is_checked {
            self.clear((from, to))
        } else if groups.last().is_some_and(|last| self.may_leave(*last, own)) {
            RETURNS
        } else {
            UNCHECKED
        }
    }

    /// The same for a test whose code is one value: `() => expect(1).toBe(2)`.
    pub(super) fn value(&self, value: Range, own: Own) -> Runs {
        if self.sure.is_check(value, true, own) {
            self.clear(value)
        } else {
            UNCHECKED
        }
    }

    /// What it means that nothing speaks against some code.
    fn clear(&self, code: Range) -> Runs {
        if self.unclear.is_in(code) {
            UNCLEAR
        } else {
            Runs::Always
        }
    }

    /// What the file says about the names of its checks.
    pub(super) fn sure(&self) -> &Sure<'a> {
        &self.sure
    }

    /// Whether some code surely gets to the token `part` in it.
    pub(super) fn before(&self, (from, to): Range, part: usize, own: Own) -> Runs {
        let scan = self.scan;
        let mut before = joined(scan, (from, to)).into_iter();
        let mut before = before.by_ref().take_while(|group| group.0 < part);
        let leaves = |(from, to): Range| {
            let jumps = |i: usize| matches!(scan.code(i), "break" | "continue");
            self.may_leave((from, to.min(part)), own)
                || to > part && self.words((from, part)).any(jumps)
        };
        if before.any(leaves) {
            RETURNS
        } else {
            self.clear((from, part))
        }
    }

    fn is_check(&self, code: Range, is_last: bool, own: Own) -> bool {
        match code_of_loop(self.scan, code) {
            Some(inner) => !self.may_leave(code, own) && self.checks_each(inner, own),
            None => self.is_plain_check(code, is_last, own),
        }
    }

    /// Whether each round of a loop surely gets to a check.
    fn checks_each(&self, code: Range, own: Own) -> bool {
        let jumps = |i: usize| matches!(self.scan.code(i), "break" | "continue");
        let mut groups = joined(self.scan, code).into_iter();
        !self.words(code).any(jumps) && groups.any(|it| self.is_plain_check(it, false, own))
    }

    fn is_plain_check(&self, (from, to): Range, is_last: bool, own: Own) -> bool {
        let scan = self.scan;
        if is_last && scan.code(from) == "return" {
            return !self.may_leave((from + 1, to), own)
                && self.sure.is_check((from + 1, to), true, own);
        }
        if scan.tongue() == Tongue::Go && scan.code(from) == "if" {
            return self.fails_if((from, to), own);
        }
        // Only the last one could have a `return` in it.
        !(is_last && self.may_leave((from, to), own)) && self.sure.is_check((from, to), false, own)
    }

    /// `if got != want { t.Error(got) }`, which is how Go checks something.
    fn fails_if(&self, (from, to): Range, own: Own) -> bool {
        let scan = self.scan;
        let mut head = on_level(scan, (from + 1, to));
        let Some(open) = head.find(|&i| scan.code(i) == "{") else {
            return false;
        };
        // With an `&&` or a `!(...)`, a part of it can say that there is nothing to check.
        let is_split = (from..open).any(|i| {
            let signs = (scan.code(i), scan.code(i + 1));
            matches!(signs, ("&", "&") | ("!", "("))
        });
        let start = on_level(scan, (from, open)).filter(|&i| scan.code(i) == ";");
        let start = start.last().unwrap_or(from) + 1;
        if is_split || super::super::statements::fixed(scan, start, open).is_some() {
            return false;
        }
        for statement in statements(scan, scan.inside(open).0, scan.inside(open).1) {
            let it = (statement.from, statement.to);
            if self.sure.is_failure(it, own) {
                return true;
            }
            if self.may_leave(it, own) {
                return false;
            }
        }
        false
    }

    /// The tokens of some code, without those in functions in it.
    fn words(&self, (from, to): Range) -> impl Iterator<Item = usize> {
        let scan = self.scan;
        let mut i = from;
        std::iter::from_fn(move || {
            while i < to {
                match end_of_function(scan, i) {
                    Some(end) => i = end.max(i + 1),
                    None => {
                        i += 1;
                        return Some(i - 1);
                    }
                }
            }
            None
        })
    }

    /// Whether something in some code can end the test, so that it passes.
    fn may_leave(&self, code: Range, own: Own) -> bool {
        let scan = self.scan;
        self.words(code)
            .any(|i| is_end(scan, i) && !self.is_shown(i, own) || self.sure.is_leaving_macro(i))
    }

    /// Whether a run shows this `return`, as in `t.Skip(); return`.
    fn is_shown(&self, i: usize, own: Own) -> bool {
        let scan = self.scan;
        if scan.tongue() != Tongue::Go {
            return false;
        }
        let end = i - usize::from(scan.before(i) == ";");
        let close = end.checked_sub(1).filter(|_| scan.code(i) == "return");
        let open = close.and_then(|close| scan.partner(close));
        let Some(start) = open.and_then(|open| open.checked_sub(3)) else {
            return false;
        };
        let is_alone = scan.is_first(start) || matches!(scan.before(start), "{" | ";" | "}");
        is_alone && self.sure.is_shown((start, end), own)
    }
}

/// Whether this word ends the function around it, or the whole program.
fn is_end(scan: &Scan, i: usize) -> bool {
    matches!(scan.code(i), "return" | "goto") || is_plain_end(scan, i)
}

/// The statements of some code. What belongs together is one of them: an `if` and its
/// `else`, a `try` and its `except`.
fn joined(scan: &Scan, (from, to): Range) -> Vec<Range> {
    let mut groups: Vec<(Range, usize)> = Vec::new();
    for it in statements(scan, from, to) {
        let goes_on = matches!(
            scan.code(it.from),
            "else" | "elif" | "except" | "catch" | "finally"
        );
        // `for i := 0; i < 9; i++ {`
        let is_head = |((start, _), parts): (Range, usize)| {
            matches!(scan.code(start), "for" | "if" | "switch")
                && scan.tongue() == Tongue::Go
                && parts < 3
                && on_level(scan, (start, it.from)).all(|i| scan.code(i) != "{")
        };
        // `for _, card := range []Card{{1}, {2}} {`
        let is_list = |((start, _), _): (Range, usize)| {
            scan.tongue() == Tongue::Go
                && scan.code(start) != "{"
                && scan.code(it.from) == "{"
                && !scan.is_first(it.from)
        };
        match groups.last_mut() {
            Some(group) if goes_on || is_head(*group) || is_list(*group) => {
                group.0.1 = it.to;
                group.1 += 1;
            }
            _ => groups.push(((it.from, it.to), 1)),
        }
    }
    groups.into_iter().map(|(group, _)| group).collect()
}

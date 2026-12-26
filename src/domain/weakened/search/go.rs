//! Whether a test of Go surely runs.

use std::collections::HashSet;

use super::super::go::{is_test, testers};
use super::super::go_functions::has_no_output;
use super::super::leaves::leaves_early;
use super::super::reading::{Effect, Reading};
use super::super::scan::Scan;
use super::super::statements::statements;
use super::early::Early;
use super::functions::{Callee, Function, function};
use super::go_build::file;
use super::known::is_argument;
use super::place::{Around, around};
use super::runs::{MAX_DEPTH, MAX_SKIPS, Range, Runs, TOO_DEEP, TOO_MANY};
use super::sure::is_plain_end;

const SKIPS: [&str; 3] = ["Skip", "SkipNow", "Skipf"];

const NO_TEST: Runs = Runs::Unknown("it doesn't look like the tests that Go runs");
const NO_CODE: Runs = Runs::Unknown("its code is somewhere else");
const IN_FUNCTION: Runs = Runs::Unknown("it is in a function that something else has to call");
const IN_OTHER: Runs = Runs::Unknown("it is in code that isn't known here");
const IN_LOOP: Runs = Runs::Unknown("a loop skips it");
const OTHER_CALL: Runs = Runs::Unknown("a function that isn't known here may make a test of it");
const GIVEN_AWAY: Runs = Runs::Unknown("its skip is given to something else");
const OF_OUTER: Runs = Runs::Unknown("a part of it skips it");
const ENDS: Runs = Runs::Unknown("the file may end before it");
const UNSURE_MAIN: Runs = Runs::Unknown("`TestMain` may hide how the tests ended");

pub(super) struct Go<'a> {
    scan: &'a Scan<'a>,
    testers: HashSet<&'a str>,
    /// Names that also stand for something else, as in `t := later()`.
    others: HashSet<&'a str>,
    early: Early<'a>,
    /// What the head of the file says.
    file: Runs,
}

impl<'a> Go<'a> {
    pub(super) fn new(scan: &'a Scan<'a>, reading: &Reading) -> Self {
        let mut testers = testers(scan);
        // `tt := t`
        let mut others = HashSet::new();
        for i in 0..scan.tokens.len() {
            let is_new = [1, 2].map(|next| scan.code(i + next)) == [":", "="];
            let is_whole = scan.is_first(i + 4) || matches!(scan.code(i + 4), ";" | "}");
            if is_new && is_whole && testers.contains(scan.code(i + 3)) {
                testers.insert(scan.code(i));
            } else if is_new {
                others.insert(scan.code(i));
            }
        }
        let mains = reading.marks.iter().filter(|mark| mark.tool == "TestMain");
        let mains = mains.map(|mark| match mark.effect {
            Effect::Weakens => Runs::Never,
            _ => UNSURE_MAIN,
        });
        Self {
            scan,
            testers,
            others,
            early: Early::new(scan),
            file: Runs::all(mains).and(file(scan)).and(before_tests(scan)),
        }
    }

    /// Functions by their names, and the texts behind `Run(`.
    pub(super) fn names(&self) -> Vec<(String, usize)> {
        let scan = self.scan;
        let name = |i: usize| {
            if scan.code(i) == "func" && scan.outer(i).is_none() {
                let at = self.name_of(i);
                let name = scan.code(at);
                return (is_test(name) && name != "TestMain").then(|| (name.to_string(), at));
            }
            let is_part = scan.is_text(i)
                && scan.before(i) == "("
                && i > 2
                && scan.code(i - 2) == "Run"
                && scan.code(i - 3) == ".";
            is_part.then(|| (super::said(scan, i), i))
        };
        (0..scan.tokens.len()).filter_map(name).collect()
    }

    fn name_of(&self, func: usize) -> usize {
        match self.scan.code(func + 1) {
            "(" => self.scan.skip(func + 1),
            _ => func + 1,
        }
    }

    pub(super) fn judge(&self, name: usize) -> Option<(usize, Runs)> {
        let scan = self.scan;
        if scan.is_text(name) {
            return self.part(name).map(|runs| (name - 2, runs));
        }
        let func = (0..name).rev().find(|&i| scan.code(i) == "func")?;
        let open = scan.skip(name + 1);
        let code = (scan.code(open) == "{").then(|| scan.inside(open));
        let is_example = scan.code(name).starts_with("Example");
        if is_example && has_no_output(scan, code) {
            return None;
        }
        let runs = match code {
            // The check of an example is what it prints, so it has to get to its end.
            Some(code) if is_example => {
                let printed = self.skips(code, Some(code.1));
                self.head(func, name).and(printed)
            }
            Some(code) => self.head(func, name).and(self.skips(code, None)),
            None => NO_TEST,
        };
        Some((func, runs.and(self.file)))
    }

    /// `func TestPay(t *testing.T) {`
    fn head(&self, func: usize, name: usize) -> Runs {
        let scan = self.scan;
        let kind = match scan.code(name) {
            it if it.starts_with("Test") => "T",
            it if it.starts_with("Fuzz") => "F",
            _ => "",
        };
        let (from, to) = scan.inside(name + 1);
        let given: Vec<&str> = (from + 1..to).map(|i| scan.code(i)).take(6).collect();
        let is_right = match given.as_slice() {
            [] => kind.is_empty() && from == to,
            ["*", "testing", ".", of] | ["*", "testing", ".", of, ","] => *of == kind,
            _ => false,
        };
        let is_plain = func + 1 == name && scan.code(name + 1) == "(";
        if is_plain && is_right {
            Runs::Always
        } else {
            NO_TEST
        }
    }

    /// `t.Run("pays", ...)`
    fn part(&self, name: usize) -> Option<Runs> {
        let scan = self.scan;
        let open = name - 1;
        let (from, to) = scan.inside(open);
        let parts = scan.parts(from, to);
        let [title, code] = parts.as_slice() else {
            return None;
        };
        if title.0 + 1 != title.1 {
            return None;
        }
        if !self.is_run(open) {
            return Some(OTHER_CALL);
        }
        let place = self.place(open);
        let code = self.code(*code);
        let own = || code.map_or(NO_CODE, |code| self.skips(code, None));
        Some(place.and(own()).and(self.file))
    }

    /// Whether this bracket belongs to the `Run` of a test.
    fn is_run(&self, open: usize) -> bool {
        let callee = Callee::of(self.scan, open);
        callee.is_some_and(|callee| match callee.words.as_slice() {
            [owner, "Run"] => self.testers.contains(owner) && !self.others.contains(owner),
            _ => false,
        })
    }

    /// The code of a part, which can be a function of this file.
    fn code(&self, (from, to): Range) -> Option<Range> {
        let scan = self.scan;
        if let Some(Function { code, .. }) = function(scan, (from, to)) {
            return Some(code);
        }
        let is_it = |i: &usize| {
            scan.code(*i) == "func"
                && scan.code(i + 1) == scan.code(from)
                && scan.code(i + 2) == "("
        };
        let mut functions = (0..scan.tokens.len()).filter(is_it);
        let is_name = from + 1 == to && scan.is_word(from);
        let func = functions.next().filter(|_| is_name)?;
        let open = scan.skip(func + 2);
        (scan.code(open) == "{").then(|| scan.inside(open))
    }

    /// Whether the code around a part gets to it.
    fn place(&self, open: usize) -> Runs {
        let mut runs = Runs::Always;
        let mut at = open;
        for _ in 0..MAX_DEPTH {
            let (reached, next) = self.step(at);
            runs = runs.and(reached);
            match next {
                Some(next) => at = next,
                None => return runs,
            }
        }
        TOO_DEEP
    }

    /// Goes from a call to the function around it, and from there to the call that it
    /// is given to.
    fn step(&self, open: usize) -> (Runs, Option<usize>) {
        let scan = self.scan;
        let start = Callee::of(scan, open).map_or(open, |callee| callee.start);
        let (runs, around) = around(scan, start, Runs::Always);
        let runs = runs.registered();
        match around {
            Around::Given { open, code } if self.is_run(open) => {
                (runs.and(self.skips(code, Some(start))), Some(open))
            }
            Around::Given { .. } | Around::Called { .. } | Around::Nothing => {
                (runs.and(IN_FUNCTION), None)
            }
            Around::Block(brace) => {
                let func = self.function(brace);
                let Some(func) = func else {
                    return (runs.and(IN_OTHER), None);
                };
                let name = self.name_of(func);
                let head = if is_test(scan.code(name)) {
                    self.head(func, name)
                } else {
                    IN_FUNCTION
                };
                let skips = self.skips(scan.inside(brace), Some(start));
                (runs.and(head).and(skips), None)
            }
        }
    }

    /// The function of the package whose code starts here.
    fn function(&self, brace: usize) -> Option<usize> {
        let scan = self.scan;
        let before = (0..brace).rev();
        let mut before = before.take_while(|&i| scan.outer(i).is_some() || scan.code(i) != "}");
        let func = before.find(|&i| scan.code(i) == "func" && scan.outer(i).is_none())?;
        let open = scan.skip(self.name_of(func) + 1);
        (open == brace).then_some(func)
    }

    /// Whether some code of a test gets to its end, or to the token `until`.
    fn skips(&self, (from, to): Range, until: Option<usize>) -> Runs {
        let scan = self.scan;
        let end = until.unwrap_or(to);
        let statements = statements(scan, from, to);
        let early = leaves_early(scan, &statements);
        if early.is_some_and(|early| until.is_none_or(|until| early.to <= until)) {
            return Runs::Never;
        }
        let is_skip = |i: &usize| SKIPS.contains(&scan.code(*i)) && scan.before(*i) == ".";
        let tester = self.tester((from, to));
        let own = |name: &str| tester == Some(name);
        let mut runs = match until {
            Some(part) => self.early.before((from, to), part, &own),
            None => self.early.whole((from, to), &own),
        };
        for (count, i) in (from..end).filter(is_skip).enumerate() {
            if count == MAX_SKIPS {
                return runs.and(TOO_MANY);
            }
            let callee = Callee::of(scan, i + 1);
            let is_ours = callee.as_ref().is_some_and(|it| match it.words.as_slice() {
                [owner, _] => self.testers.contains(owner),
                [_, "T", _] => true,
                _ => false,
            });
            let Some(callee) = callee.filter(|_| is_ours) else {
                continue;
            };
            if scan.code(i + 1) != "(" {
                return runs.and(GIVEN_AWAY);
            }
            runs = runs.and(self.skip(&callee, (from, to)));
        }
        runs
    }

    /// The name that a function with this code has for its test, if nothing in it can give
    /// that another value: `func(t *testing.T) {`.
    fn tester(&self, (from, to): Range) -> Option<&'a str> {
        let scan = self.scan;
        let close = from.checked_sub(2).filter(|&i| scan.code(i) == ")")?;
        let given = scan.partner(close)? + 1;
        let name = scan.code(given);
        let kind = [1, 2, 3, 4].map(|next| scan.code(given + next));
        let is_tester = matches!(kind, ["*", package, ".", "T" | "F"]
            if self.early.sure().is_testing(package));
        let is_kept = |i: usize| {
            let next = scan.code(i + 1);
            let is_typed = next == "*" && scan.code(i + 2) == "testing";
            scan.code(i) != name || scan.before(i) == "." || next == "." || is_typed || {
                is_argument(scan, i)
            }
        };
        (is_tester && (from..to).all(is_kept)).then_some(name)
    }

    /// What a call of `Skip` leaves of the test with this code.
    fn skip(&self, callee: &Callee, code: Range) -> Runs {
        let scan = self.scan;
        let mut at = callee.start;
        let mut runs = Runs::Always;
        for _ in 0..MAX_DEPTH {
            let (reached, around) = around(scan, at, IN_LOOP);
            runs = runs.and(reached);
            match around {
                Around::Given { code: inner, .. } if inner == code => return runs.not(),
                Around::Block(open) if scan.inside(open) == code => return runs.not(),
                Around::Called { from } => at = from,
                Around::Given { open, code: inner } if self.is_run(open) => {
                    // The name of the inner test can hide the one around it.
                    let is_own = (open..inner.0).any(|i| scan.code(i) == callee.words[0]);
                    return if is_own { Runs::Always } else { OF_OUTER };
                }
                Around::Given { .. } => return runs.and(IN_FUNCTION),
                _ => return runs.and(IN_OTHER),
            }
        }
        TOO_DEEP
    }

    /// The names of parts that only a run shows.
    pub(super) fn made(&self) -> Vec<Range> {
        let scan = self.scan;
        let made = |i: usize| {
            let is_run = scan.code(i) == "Run" && scan.before(i) == "." && scan.code(i + 1) == "(";
            let (from, to) = scan.inside(i + 1);
            let parts = if is_run {
                scan.parts(from, to)
            } else {
                Vec::new()
            };
            let [title, _] = parts.as_slice() else {
                return None;
            };
            let is_plain = title.0 + 1 == title.1 && scan.is_text(title.0);
            (!is_plain).then_some(*title)
        };
        (0..scan.tokens.len()).filter_map(made).collect()
    }
}

/// `func init() { os.Exit(0) }` ends all tests, and the run is fine.
fn before_tests(scan: &Scan) -> Runs {
    let is_init = |i: &usize| scan.code(*i) == "init" && scan.before(*i) == "func";
    let ends = |i: usize| {
        let (from, to) = scan.inside(scan.skip(i + 1));
        (from..to).any(|i| is_plain_end(scan, i))
    };
    let mut inits = (0..scan.tokens.len()).filter(is_init);
    if inits.any(ends) { ENDS } else { Runs::Always }
}

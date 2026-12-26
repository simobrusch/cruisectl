//! Whether a test can pass without its checks: it returns before them under a condition,
//! something catches them, or they stand where nothing has to run them. A run shows
//! nothing of all that.
//!
//! # What this doesn't see
//!
//! - Tests without any check that is known here. They run, and that is all that is said.
//! - Which check matters: one that surely runs is enough, also if others don't.
//! - Loops over tables without rows, and `#[should_panic]` for another panic.
//! - Macros and functions of other files that return, or catch what fails.

use std::cell::{Cell, OnceCell};
use std::collections::{HashMap, HashSet};

use super::super::scan::{Scan, Tongue};
use super::super::statements::{Statement, is_idle, statements};
use super::inner::{Inner, Use, inner};
use super::runs::{MAX_DEPTH, Range, Runs, TOO_DEEP, on_level};
use super::shape::{Shape, arms, joined, shape};
use super::signs::{Sign, catches_checks, counts_checks, is_runner, sign};

const RETURNS: Runs = Runs::Unknown("it may end before it checks anything");
const UNCHECKED: Runs = Runs::Unknown("it may pass without any of its checks");

/// How macros start that leave a test if something is missing: `skip_without_docker!()`.
const LEAVING: [&str; 3] = ["skip", "need", "only"];

/// Looks for early ends in the tests of one file.
pub(super) struct Early<'a> {
    scan: &'a Scan<'a>,
    /// The macros of the file that can end what they stand in.
    macros: OnceCell<HashSet<&'a str>>,
}

/// What some code can do.
#[derive(Clone, Copy, Debug, Default)]
struct Flow {
    every: Every,
    has_checks: bool,
    does_something: bool,
    leaves: Leaves,
    jumps: Jumps,
}

/// What happens on every way through some code.
#[derive(Clone, Copy, Debug, Default)]
struct Every {
    checks: bool,
    /// It skips the test, which the runs show.
    skips: bool,
    fails: bool,
}

/// Whether some code may end the test without a check.
#[derive(Clone, Copy, Debug, Default)]
struct Leaves {
    /// Nothing that was left out has been seen so far.
    plainly: bool,
    /// The same out of a loop, which may only wait for something.
    from_loop: bool,
    /// Something was left out.
    is_early: bool,
}

/// Whether some code may leave the loop around it, or its round.
#[derive(Clone, Copy, Debug, Default)]
struct Jumps {
    breaks: bool,
    continues: bool,
}

/// What is around some code.
#[derive(Clone, Copy, Debug, Default)]
struct Place {
    /// It is the code before a part, which doesn't run after any return.
    has_part: bool,
    /// Only checks count as left out, as in a loop or a function.
    only_checks: bool,
    /// It is one of many ways, so a check before a return is enough.
    is_way: bool,
    value: Value,
    depth: usize,
}

/// What is around a value.
#[derive(Clone, Copy, Debug, Default)]
struct Value {
    /// Something waits for it.
    is_awaited: bool,
    /// Something before it decides whether it runs: `a && ...`.
    is_maybe: bool,
}

impl Place {
    fn deeper(self) -> Self {
        Self {
            depth: self.depth + 1,
            is_way: false,
            value: Value {
                is_maybe: false,
                ..self.value
            },
            ..self
        }
    }
}

/// The code of one test.
struct Look<'e, 'a> {
    early: &'e Early<'a>,
    scan: &'a Scan<'a>,
    /// Functions of the test by their names.
    helpers: HashMap<&'a str, Flow>,
    /// The part that the test is about, if it isn't all of the code.
    part: Option<usize>,
    /// Whether the test ends only once it is told to: `done => ...`.
    has_done: bool,
    is_too_deep: Cell<bool>,
}

/// What a test is, besides its code.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Kind {
    /// Its code is a value that it gives back.
    pub is_value: bool,
    /// It ends only once it is told to.
    pub has_done: bool,
}

impl<'a> Early<'a> {
    pub(super) fn new(scan: &'a Scan<'a>) -> Self {
        Self {
            scan,
            macros: OnceCell::new(),
        }
    }

    /// Whether a test with this code surely gets to its checks.
    pub(super) fn whole(&self, code: Range, kind: Kind) -> Runs {
        let mut look = self.look(None, kind.has_done);
        let place = Place {
            value: Value {
                is_awaited: kind.is_value,
                is_maybe: false,
            },
            ..Place::default()
        };
        let flow = if kind.is_value {
            look.plain(code, place)
        } else {
            if look.counts(code) {
                return Runs::Always;
            }
            look.list(code, place)
        };
        if look.is_too_deep.get() {
            TOO_DEEP
        } else if flow.leaves.is_early {
            RETURNS
        } else if flow.has_checks && !flow.every.checks {
            UNCHECKED
        } else {
            Runs::Always
        }
    }

    /// Whether some code surely gets to the token `part` in it.
    pub(super) fn before(&self, code: Range, part: usize) -> Runs {
        let mut look = self.look(Some(part), false);
        let place = Place {
            has_part: true,
            ..Place::default()
        };
        let flow = look.list(code, place);
        if look.is_too_deep.get() {
            TOO_DEEP
        } else if flow.leaves.is_early {
            RETURNS
        } else {
            Runs::Always
        }
    }

    fn look(&self, part: Option<usize>, has_done: bool) -> Look<'_, 'a> {
        Look {
            early: self,
            scan: self.scan,
            helpers: HashMap::new(),
            part,
            has_done,
            is_too_deep: Cell::new(false),
        }
    }

    /// Whether a macro can end the test: `docker!()`.
    fn is_leaving(&self, i: usize) -> bool {
        let scan = self.scan;
        if scan.tongue() != Tongue::Rust || scan.code(i + 1) != "!" {
            return false;
        }
        let macros = self.macros.get_or_init(|| {
            let is_macro = |i: &usize| scan.code(*i) == "macro_rules";
            let leaves = |i: usize| {
                let (from, to) = scan.inside(i + 3);
                (from..to).any(|i| sign(scan, i) == Sign::Leaves)
            };
            let all = (0..scan.tokens.len()).filter(is_macro);
            let all = all.filter(|&i| leaves(i));
            all.map(|i| scan.code(i + 2)).collect()
        });
        let name = scan.code(i);
        macros.contains(name) || LEAVING.iter().any(|start| name.starts_with(start))
    }
}

impl<'a> Look<'_, 'a> {
    /// Whether the test says itself how many checks it needs.
    fn counts(&self, code: Range) -> bool {
        let scan = self.scan;
        let mut all = on_level(scan, code);
        all.any(|i| scan.code(i) == "." && i > 0 && counts_checks(scan, i - 1))
    }

    fn list(&mut self, (from, to): Range, place: Place) -> Flow {
        if place.depth > MAX_DEPTH {
            self.is_too_deep.set(true);
            return Flow::default();
        }
        let all = statements(self.scan, from, to);
        let groups = joined(self.scan, &all);
        let mut flows = Vec::with_capacity(groups.len());
        let mut at = 0;
        for group in &groups {
            let part = &all[at..at + group.len()];
            at += group.len();
            flows.push(self.group(group, part, place));
        }
        in_a_row(&flows, place)
    }

    fn group(&mut self, group: &[Range], all: &[Statement], place: Place) -> Flow {
        let scan = self.scan;
        let place = place.deeper();
        let mut flow = match shape(scan, group) {
            Shape::Plain(code) => self.plain(code, place),
            Shape::Named { name, code } => {
                let flow = self.function(code, false, place);
                self.helpers.insert(scan.code(name), flow);
                Flow {
                    has_checks: flow.has_checks,
                    ..Flow::default()
                }
            }
            Shape::Block { head, code } => {
                let head = self.plain(head, place);
                let is_caught = self.catches(group[0]);
                let flow = self.list(code, place);
                let mut flow = in_a_row(&[head, flow], place);
                flow.every.checks &= !is_caught;
                flow.every.fails &= !is_caught;
                flow
            }
            Shape::Choice {
                heads,
                ways,
                takes_break,
            } => {
                let mut flow = self.choice(&heads, &ways, place);
                flow.jumps.breaks &= !takes_break;
                flow
            }
            Shape::Loop {
                head,
                code,
                is_sure,
                is_endless,
            } => {
                let head = self.plain(head, place);
                let inner = Place {
                    only_checks: true,
                    ..place
                };
                let flow = self.list(code, inner);
                let leaves = flow.leaves;
                Flow {
                    every: Every {
                        checks: head.every.checks || flow.every.checks && (is_sure || is_endless),
                        skips: flow.every.skips && is_endless,
                        fails: flow.every.fails && is_endless,
                    },
                    leaves: Leaves {
                        plainly: false,
                        // Nothing but this return ends an endless loop well.
                        from_loop: leaves.plainly
                            || leaves.from_loop
                            || is_endless && leaves.is_early,
                        is_early: leaves.is_early && !is_endless,
                    },
                    jumps: Jumps::default(),
                    ..head.with(flow)
                }
            }
            Shape::Try {
                code,
                catches,
                last,
            } => self.attempt(&code, &catches, last, place),
        };
        flow.does_something |= !is_idle(scan, all);
        flow
    }

    /// `with suppress(AssertionError):`
    fn catches(&self, (from, to): Range) -> bool {
        let scan = self.scan;
        let mut head = on_level(scan, (from, to)).take_while(|&i| scan.code(i) != ":");
        scan.tongue() == Tongue::Python && head.any(|i| scan.code(i) == "suppress")
    }

    fn choice(&mut self, heads: &[Range], ways: &[Range], place: Place) -> Flow {
        let has_ways = !ways.is_empty();
        let heads: Vec<_> = heads.iter().map(|head| self.plain(*head, place)).collect();
        let place = Place {
            is_way: true,
            ..place
        };
        let mut all = Flow::default();
        let mut every = Every {
            checks: has_ways,
            skips: has_ways,
            fails: has_ways,
        };
        let mut can_fail = false;
        for way in ways {
            let flow = self.list(*way, place);
            every.checks &= flow.every.checks || flow.every.skips;
            every.skips &= flow.every.skips;
            every.fails &= flow.every.fails;
            can_fail |= flow.every.fails;
            all = all.with(flow);
        }
        let mut of_heads = false;
        for head in heads {
            of_heads |= head.every.checks;
            all = all.with(head);
        }
        // `if a != b { panic!() }` is a check.
        every.checks = every.checks && !every.skips || can_fail || of_heads;
        Flow { every, ..all }
    }

    fn attempt(
        &mut self,
        code: &[Range],
        catches: &[(Range, Range)],
        last: Option<Range>,
        place: Place,
    ) -> Flow {
        let normal: Vec<_> = code.iter().map(|code| self.list(*code, place)).collect();
        let normal = in_a_row(&normal, place);
        let last = last.map_or_else(Flow::default, |last| self.list(last, place));
        let way = Place {
            is_way: true,
            ..place
        };
        let mut all = normal.with(last);
        let mut every = normal.every;
        every.skips &= catches.is_empty();
        for (head, code) in catches {
            let flow = self.list(*code, way);
            // `try { pay(); fail(); } catch (NoMoney expected) {}`
            let is_expected = normal.every.fails && !catches_checks(self.scan, *head);
            every.checks &= flow.every.checks || flow.every.skips || is_expected;
            every.fails &= flow.every.fails;
            all = all.with(flow);
        }
        every.checks |= last.every.checks;
        every.fails |= last.every.fails;
        Flow { every, ..all }
    }

    fn function(&mut self, code: Range, is_value: bool, place: Place) -> Flow {
        let place = Place {
            only_checks: true,
            is_way: false,
            value: Value {
                is_maybe: false,
                is_awaited: is_value,
            },
            ..place
        };
        let mut flow = if is_value {
            self.plain(code, place.deeper())
        } else {
            self.list(code, place.deeper())
        };
        flow.every.skips = false;
        flow.leaves.plainly = false;
        flow.leaves.from_loop = false;
        flow.jumps = Jumps::default();
        flow
    }

    /// A statement without blocks of its own, or a value.
    fn plain(&mut self, (from, to): Range, place: Place) -> Flow {
        let scan = self.scan;
        let mut place = place;
        let mut from = from;
        while scan.code(from) == "#" && scan.code(from + 1) == "[" && from < to {
            place.value.is_maybe |= matches!(scan.code(from + 2), "cfg" | "cfg_attr");
            from = scan.skip(from + 1);
        }
        let first = if from < to { scan.code(from) } else { "" };
        place.value.is_awaited |= first == "return";
        let mut flow = Flow {
            jumps: Jumps {
                breaks: first == "break",
                continues: matches!(first, "continue" | "goto"),
            },
            ..Flow::default()
        };
        self.walk((from, to), None, place, &mut flow);
        let every = flow.every;
        if every.checks || every.skips || every.fails {
            // `return expect(...)`
            flow.leaves.plainly = false;
        }
        flow
    }

    /// Reads some tokens and all that is in their brackets.
    fn walk(&mut self, (from, to): Range, open: Option<usize>, place: Place, flow: &mut Flow) {
        if place.depth > MAX_DEPTH {
            self.is_too_deep.set(true);
            return;
        }
        let scan = self.scan;
        let mut place = place;
        // The word that a brace belongs to.
        let mut word = "";
        let mut i = from;
        while i < to {
            if self.part == Some(i) {
                flow.has_checks = true;
                flow.does_something = true;
            }
            if let Some(inner) = inner(scan, i, to, open) {
                self.inner(&inner, place, flow, i);
                i = inner.end.max(i + 1);
                continue;
            }
            match scan.code(i) {
                "&" | "|" if scan.code(i + 1) == scan.code(i) => place.value.is_maybe = true,
                "and" | "or" if scan.tongue() == Tongue::Python => place.value.is_maybe = true,
                "?" if self.is_ternary(i) => place.value.is_maybe = true,
                "await" | "yield" => place.value.is_awaited = true,
                it @ ("match" | "switch" | "select" | "loop" | "unsafe" | "if") => word = it,
                "(" | "[" => {
                    let inner = Place {
                        depth: place.depth + 1,
                        ..place
                    };
                    self.walk(scan.inside(i), Some(i), inner, flow);
                }
                "{" => {
                    self.brace(i, word, place, flow, open);
                    word = "";
                }
                _ => self.word(i, place, flow),
            }
            i = scan.skip(i);
        }
    }

    fn is_ternary(&self, i: usize) -> bool {
        let scan = self.scan;
        matches!(scan.tongue(), Tongue::Script | Tongue::Java)
            && !matches!(scan.code(i + 1), "." | "?" | ">" | "," | ":")
            && !matches!(scan.before(i), "?" | "<")
    }

    fn word(&self, i: usize, place: Place, flow: &mut Flow) {
        let scan = self.scan;
        let is_sure = !place.value.is_maybe;
        match sign(scan, i) {
            Sign::Checks => {
                flow.has_checks = true;
                flow.every.checks |= is_sure && (place.value.is_awaited || !self.is_later(i));
            }
            Sign::Fails => {
                flow.has_checks = true;
                flow.every.checks |= is_sure;
                flow.every.fails |= is_sure;
            }
            Sign::Leaves if self.part.is_none_or(|part| i < part) => flow.leaves.plainly = true,
            Sign::Leaves => {}
            Sign::Skips => flow.every.skips |= is_sure,
            Sign::None if self.early.is_leaving(i) => flow.leaves.plainly = true,
            Sign::None => {
                let is_call = scan.code(i + 1) == "(" && scan.before(i) != ".";
                let Some(helper) = self.helpers.get(scan.code(i)).filter(|_| is_call) else {
                    return;
                };
                flow.every.checks |= is_sure && helper.every.checks;
                flow.has_checks |= helper.has_checks;
                flow.leaves.is_early |= helper.leaves.is_early;
            }
        }
    }

    /// Whether a check only comes true once somebody waits for it:
    /// `expect(paid).resolves.toBe(1)`.
    fn is_later(&self, i: usize) -> bool {
        let scan = self.scan;
        let end = scan.skip(i + 1);
        let behind = (scan.code(end), scan.code(end + 1));
        scan.code(i) == "expect" && matches!(behind, (".", "resolves" | "rejects"))
    }

    /// A brace in a statement: `let x = match y { ... }`, `else { return }`.
    fn brace(&mut self, i: usize, word: &str, place: Place, flow: &mut Flow, open: Option<usize>) {
        let scan = self.scan;
        let code = scan.inside(i);
        let inner = place.deeper();
        // `{ pays() { ... } }`, or a class without a name.
        if scan.before(i) == ")" && word.is_empty() {
            let method = self.function(code, false, place);
            flow.has_checks |= method.has_checks;
            return;
        }
        let found = match word {
            "match" | "switch" | "select" => self.choice(&[], &arms(scan, i, word), inner),
            _ => {
                let of_macro = open
                    .and_then(|open| open.checked_sub(2))
                    .is_some_and(|name| {
                        let is_macro = scan.code(name + 1) == "!";
                        is_macro && is_runner(scan, "", scan.code(name), false)
                    });
                let is_sure = of_macro || matches!(word, "loop" | "unsafe") || {
                    scan.tongue() == Tongue::Rust && scan.before(i) == "="
                };
                let way = Place {
                    is_way: true,
                    ..inner
                };
                let mut found = self.list(code, way);
                if word == "loop" {
                    found.jumps = Jumps::default();
                }
                found.every = Every {
                    checks: found.every.checks && is_sure || found.every.fails,
                    skips: false,
                    fails: found.every.fails && is_sure,
                };
                found
            }
        };
        let is_sure = !place.value.is_maybe;
        *flow = flow.with(found);
        flow.every.checks |= found.every.checks && is_sure;
        flow.every.fails |= found.every.fails && is_sure;
    }

    /// A function in a statement.
    fn inner(&mut self, inner: &Inner<'a>, place: Place, flow: &mut Flow, start: usize) {
        let scan = self.scan;
        if self.part.is_some() {
            // It isn't around the part: that one has a look of its own.
            return;
        }
        let found = self.function(inner.code, inner.is_value, place);
        flow.has_checks |= found.has_checks;
        let is_script = scan.tongue() == Tongue::Script;
        let is_waited = place.value.is_awaited || !(is_script && inner.is_async);
        let runs = match inner.used {
            Use::Named(name) => {
                self.helpers.insert(name, found);
                false
            }
            // `go func() { ... }()`
            Use::Called => is_waited && scan.before(start) != "go",
            Use::Given(first, last) => {
                // `card.unwrap_or_else(|| panic!())`
                if last.ends_with("or_else") && found.every.fails {
                    flow.every.checks |= !place.value.is_maybe;
                }
                is_waited && is_runner(scan, first, last, place.value.is_awaited)
            }
            Use::Unknown => false,
        };
        if runs || self.has_done {
            flow.every.checks |= found.every.checks && !place.value.is_maybe;
            flow.leaves.is_early |= found.leaves.is_early;
        }
    }
}

impl Flow {
    /// What both can do, without what every way through them does.
    fn with(self, other: Self) -> Self {
        Self {
            has_checks: self.has_checks || other.has_checks,
            does_something: self.does_something || other.does_something,
            leaves: Leaves {
                plainly: self.leaves.plainly || other.leaves.plainly,
                from_loop: self.leaves.from_loop || other.leaves.from_loop,
                is_early: self.leaves.is_early || other.leaves.is_early,
            },
            jumps: Jumps {
                breaks: self.jumps.breaks || other.jumps.breaks,
                continues: self.jumps.continues || other.jumps.continues,
            },
            ..self
        }
    }
}

/// What statements do that follow each other.
fn in_a_row(flows: &[Flow], place: Place) -> Flow {
    let mut all = Flow::default();
    let mut first_check = flows.len();
    for (at, flow) in flows.iter().enumerate() {
        let every = flow.every;
        // Nothing is sure behind a `break` or a `continue`.
        if !all.jumps.breaks && !all.jumps.continues {
            // A part behind it still needs to run after a check that passed.
            let is_enough = every.checks && !place.has_part;
            if is_enough || every.skips || every.fails {
                first_check = first_check.min(at);
            }
            all.every.checks |= every.checks;
            all.every.skips |= every.skips;
            all.every.fails |= every.fails;
        }
        all = all.with(Flow {
            leaves: Leaves::default(),
            ..*flow
        });
    }
    let mut fails = false;
    let mut is_left_out = false;
    for (at, flow) in flows.iter().enumerate().rev() {
        let leaves = flow.leaves;
        let is_checked = place.is_way && first_check < at;
        let plainly = leaves.plainly && !is_checked;
        // `for _ in 0..9 { if paid() { return; } } panic!("late");`
        let from_loop = leaves.from_loop && !is_checked && !fails;
        all.leaves.plainly |= plainly;
        all.leaves.from_loop |= from_loop;
        all.leaves.is_early |= leaves.is_early || (plainly || from_loop) && is_left_out;
        fails |= flow.every.fails;
        is_left_out |= if place.only_checks {
            flow.has_checks
        } else {
            flow.does_something
        };
    }
    all
}

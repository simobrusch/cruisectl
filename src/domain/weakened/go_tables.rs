//! Tables of Go that have no cases, with a loop over them.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::WeakKind;
use super::collector::{Collector, end_of};
use super::go_scopes::Scopes;
use super::go_steps::{Empty, Step, empty_table, step};
use super::reading::{Effect, Mark};
use super::scan::Scan;

/// How deep a loop can lie in functions.
const MAX_DEPTH: usize = 16;

/// The tables that belong to the whole package.
pub(super) struct Shared<'a> {
    empty: HashMap<&'a str, Empty>,
    /// Those that have cases from the start.
    full: HashSet<&'a str>,
    /// Where each name gets cases for the first and for the last time.
    fills: HashMap<&'a str, (usize, usize)>,
}

impl<'a> Shared<'a> {
    pub(super) fn of(scan: &Scan<'a>, dead: &[(usize, usize)]) -> Self {
        let mut shared = Self {
            empty: HashMap::new(),
            full: HashSet::new(),
            fills: HashMap::new(),
        };
        let mut scopes = Scopes::default();
        let mut i = 0;
        while i < scan.tokens.len() {
            if let Some(end) = end_of(dead, i) {
                i = end;
                continue;
            }
            scopes.enter(scan, i);
            let is_shared = scan.outer(i).is_none_or(|open| scan.before(open) == "var");
            match step(scan, i) {
                Some((name, Step::Set(Some(empty), _))) if is_shared => {
                    shared.empty.insert(name, empty);
                }
                Some((name, Step::Set(None, _))) if is_shared => {
                    shared.full.insert(name);
                }
                Some((name, Step::Fill | Step::Give | Step::Set(None, false)))
                    if !is_shared && !scopes.hides(name, i) =>
                {
                    shared.fills.entry(name).or_insert((i, i)).1 = i;
                }
                _ => {}
            }
            i += 1;
        }
        shared
    }

    pub(super) fn full(&self) -> HashSet<Rc<str>> {
        self.full.iter().map(|name| Rc::from(*name)).collect()
    }

    /// The table, if nothing outside of this function fills it.
    fn get(&self, name: &str, (from, to): (usize, usize)) -> Option<Empty> {
        let is_filled = self
            .fills
            .get(name)
            .is_some_and(|(first, last)| *first < from || *last >= to);
        self.empty.get(name).copied().filter(|_| !is_filled)
    }
}

/// Marks each loop over a table that is still empty when the loop starts.
pub(super) fn tables<'a>(
    found: &mut Collector<'a>,
    scan: &Scan<'a>,
    shared: &Shared<'a>,
    dead: &[(usize, usize)],
    (from, to): (usize, usize),
) {
    // Those of this function. Without a table, one of the package is hidden or
    // filled here.
    let mut own: HashMap<&str, Option<Empty>> = HashMap::new();
    let mut marked = HashSet::new();
    let mut last_fills = None;
    let mut i = from;
    while i < to {
        if let Some(end) = end_of(dead, i) {
            i = end;
            continue;
        }
        if scan.code(i) == "range" {
            let table = scan.code(i + 1);
            let is_own = own.contains_key(table);
            let named = || match own.get(table) {
                Some(own) => *own,
                None => shared.get(table, (from, to)),
            };
            let direct = empty_table(scan, i + 1);
            let is_whole = matches!(scan.code(i + 2), "{" | "[");
            let empty = direct.or_else(|| named().filter(|_| is_whole));
            if let Some(empty) = empty {
                if marked.insert(empty.from) {
                    let at = if empty.from < from { i } else { empty.from };
                    let text = scan.slice(empty.from, empty.to);
                    let mark = Mark::new(WeakKind::TestSkipped, "cases", scan.line(at), text);
                    let fills = last_fills.get_or_insert_with(|| fills(scan, dead, (from, to)));
                    let is_later = direct.is_none()
                        && later_end(scan, i, from)
                            .is_some_and(|end| fills.get(table).is_some_and(|last| *last > end));
                    let mark = Mark {
                        table: (direct.is_none() && !is_own).then(|| table.into()),
                        ..mark
                    };
                    found.mark_inside(
                        at,
                        if is_later || mark.table.is_some() {
                            mark.with_effect(Effect::Unsure)
                        } else {
                            mark
                        },
                    );
                }
                // What such a loop does never happens.
                let open = direct.map_or(i + 2, |empty| empty.to);
                if scan.code(open) == "{" {
                    i = scan.skip(open);
                    continue;
                }
            }
        }
        match step(scan, i) {
            Some((name, Step::Set(empty, _))) => drop(own.insert(name, empty)),
            Some((name, Step::Fill)) => drop(own.insert(name, None)),
            Some((name, Step::Give)) => {
                let empty = own
                    .get(name)
                    .copied()
                    .unwrap_or_else(|| shared.get(name, (from, to)));
                if empty.is_some_and(|empty| empty.is_map) {
                    own.insert(name, None);
                }
            }
            None => {}
        }
        i += 1;
    }
}

/// Where each table of a function gets cases for the last time.
fn fills<'a>(
    scan: &Scan<'a>,
    dead: &[(usize, usize)],
    (from, to): (usize, usize),
) -> HashMap<&'a str, usize> {
    (from..to)
        .filter(|&i| end_of(dead, i).is_none())
        .filter_map(|i| match step(scan, i)? {
            (name, Step::Fill | Step::Set(None, false)) => Some((name, i)),
            _ => None,
        })
        .collect()
}

/// The end of the function around a loop, if that runs later than it stands
/// there: `run := func() { ... }`, `defer func() { ... }()`, `t.Cleanup(...)`.
fn later_end(scan: &Scan, i: usize, from: usize) -> Option<usize> {
    let around = std::iter::successors(scan.outer(i), |&i| scan.outer(i));
    around
        .take(MAX_DEPTH)
        .take_while(|open| *open >= from)
        .filter(|open| scan.code(*open) == "{")
        .find(|&open| {
            // `func() {`
            let at = scan.partner(open - 1).and_then(|open| open.checked_sub(1));
            let before = |back| {
                at.and_then(|at| at.checked_sub(back))
                    .map_or("", |i| scan.code(i))
            };
            let is_later = matches!(before(1), "=" | "defer" | "go");
            before(0) == "func" && (is_later || (before(1), before(2)) == ("(", "Cleanup"))
        })
        .and_then(|open| scan.partner(open))
}

//! The function of Go that starts the tests: whether it tells how they ended.

use std::collections::{HashMap, HashSet};

use super::collector::is_in;
use super::leaves::leaves_early;
use super::scan::Scan;
use super::statements::{Fixed, fixed, statements};

/// How many tokens the line before a block can have.
const MAX_HEAD: usize = 100;
/// How deep blocks can lie around an exit.
const MAX_DEPTH: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Hides {
    No,
    /// It ends with success under a condition that isn't about the tests.
    Unsure,
    Yes,
}

/// When some code runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum When {
    Always,
    /// Only if all tests passed.
    Passed,
    /// Always if one failed, and only then.
    Failed,
    /// The result plays a part, but not so simply.
    ByResult,
    ByOther,
}

struct Main<'a, 'b> {
    scan: &'b Scan<'a>,
    from: usize,
    /// The name of its `*testing.M`.
    m: &'b str,
    /// The names that get what `m.Run()` gives back.
    results: HashSet<&'a str>,
}

/// Whether `TestMain` starts no tests, or doesn't tell what came out. `m` runs
/// them, or is given to something that does.
pub(super) fn hides_result(
    scan: &Scan,
    dead: &[(usize, usize)],
    (from, to): (usize, usize),
    m: &str,
) -> Hides {
    let live = || (from..to).filter(|&i| !is_in(dead, i));
    let runs = |i: usize| {
        let next = (scan.code(i + 1), scan.code(i + 2));
        scan.code(i) == m && (next == (".", "Run") || matches!(next.0, ")" | ","))
    };
    if !live().any(runs) || leaves_early(scan, &statements(scan, from, to)).is_some() {
        return Hides::Yes;
    }
    let is_result = |i: &usize| {
        let set = i + 1 + usize::from(scan.code(i + 1) == ":");
        let call = [set, set + 1, set + 2, set + 3].map(|i| scan.code(i));
        scan.is_word(*i) && call == ["=", m, ".", "Run"]
    };
    let main = Main {
        scan,
        from,
        m,
        results: live().filter(is_result).map(|i| scan.code(i)).collect(),
    };
    let zeros = always_zero(scan, live());
    let first_run = live().find(|&i| runs(i)).unwrap_or(to);
    let mut worst = Hides::No;
    for i in live() {
        // What `os.Exit(...)` is given, if that is one word.
        let call = [i, i + 1, i + 2, i + 3, i + 5].map(|i| scan.code(i));
        let code = scan.code(i + 4);
        let exits = call == ["os", ".", "Exit", "(", ")"] && (code == "0" || zeros.contains(code));
        // Without a run, that ends with success too.
        let returns = i < first_run && call[0] == "return" && !main.is_in_function(i);
        let is_good = exits || returns;
        let when = if is_good || main.fails(i) {
            main.when(i)
        } else {
            continue;
        };
        match (is_good, when) {
            // Whoever comes further passed, or nobody comes further.
            (false, When::Always | When::Failed) => break,
            (true, When::Always | When::Failed | When::ByResult) => return Hides::Yes,
            (true, When::ByOther) if main.does_nothing_else(i) => return Hides::Yes,
            (true, When::ByOther) => worst = Hides::Unsure,
            (true, When::Passed) | (false, _) => {}
        }
    }
    worst
}

impl Main<'_, '_> {
    /// Whether the program ends here without success, or with the result.
    fn fails(&self, i: usize) -> bool {
        let scan = self.scan;
        let is_call = scan.code(i + 1) == "(" && scan.outer(i).is_some();
        match scan.code(i) {
            "Exit" => is_call && !matches!(scan.code(i + 2), "0" | ")"),
            "Fatal" | "Fatalf" | "Fatalln" => is_call && scan.before(i) == ".",
            "panic" => is_call && scan.before(i) != ".",
            _ => false,
        }
    }

    /// Walks from the inner blocks to the outer ones.
    fn when(&self, i: usize) -> When {
        let mut when = When::Always;
        let mut at = i;
        for _ in 0..MAX_DEPTH {
            let Some(open) = self.scan.outer(at).filter(|open| *open >= self.from) else {
                return when;
            };
            if self.scan.code(open) == "{" {
                when = match (when, self.head(open)) {
                    (when, When::Always) | (When::Always, when) => when,
                    (When::ByResult | When::Failed, _) | (_, When::ByResult | When::Failed) => {
                        When::ByResult
                    }
                    (When::Passed, _) | (_, When::Passed) => When::Passed,
                    (When::ByOther, When::ByOther) => When::ByOther,
                };
            }
            at = open;
        }
        When::ByOther
    }

    /// The start of the line before a block.
    fn start_of(&self, open: usize) -> usize {
        let mut before = (self.from..open).rev().take(MAX_HEAD);
        let start = before.find(|&i| starts(self.scan, i));
        start.unwrap_or(self.from)
    }

    /// The blocks around a token, from the inner to the outer ones.
    fn blocks(&self, i: usize) -> impl Iterator<Item = usize> {
        std::iter::successors(self.scan.outer(i), |&i| self.scan.outer(i))
            .take(MAX_DEPTH)
            .take_while(|open| *open >= self.from)
            .filter(|open| self.scan.code(*open) == "{")
    }

    /// Whether a function in this one is around a token.
    fn is_in_function(&self, i: usize) -> bool {
        self.blocks(i)
            .any(|open| (self.start_of(open)..open).any(|i| self.scan.code(i) == "func"))
    }

    /// Whether the code that leads to this end only writes something before. A
    /// helper process does its work there, and then ends like that too.
    fn does_nothing_else(&self, i: usize) -> bool {
        let mut end = i;
        for open in self.blocks(i) {
            // Whoever does so much before the end does something.
            let Some(from) = self.start_in(open, end) else {
                return false;
            };
            let before = statements(self.scan, from, end);
            if !before
                .iter()
                .all(|it| only_writes(self.scan, it.from, it.to))
            {
                return false;
            }
            // `a(); if b() {`
            let head = (self.start_of(open)..open).rev();
            let mut words = head.filter(|&i| is_head(self.scan.code(i)));
            end = words.next().unwrap_or_else(|| self.start_of(open));
        }
        !self.is_in_function(i)
    }

    /// Where the code of a block starts, or that of the `case` around a token.
    fn start_in(&self, open: usize, i: usize) -> Option<usize> {
        let scan = self.scan;
        let mut at = i;
        for _ in 0..MAX_HEAD {
            if at <= open + 1 {
                return Some(open + 1);
            }
            at -= 1;
            at = scan.partner(at).filter(|other| *other < at).unwrap_or(at);
            if matches!(scan.code(at), "case" | "default") {
                let on_level = std::iter::successors(Some(at), |&i| Some(scan.skip(i)));
                let mut on_level = on_level.take_while(|&at| at < i);
                return on_level.find(|&i| scan.code(i) == ":").map(|i| i + 1);
            }
        }
        None
    }

    /// When the code of a block runs, by the line before it.
    fn head(&self, open: usize) -> When {
        let scan = self.scan;
        if starts(scan, open) || scan.before(open) == ";" {
            return When::Always;
        }
        let start = self.start_of(open);
        if (start..open).any(|i| scan.code(i) == "func") {
            // `defer func() { ... }()` runs, the others when somebody calls them.
            let is_called = scan.code(scan.skip(open)) == "(";
            return if is_called {
                When::Always
            } else {
                When::ByOther
            };
        }
        if scan.code(start) == "else" {
            return self.behind_else(start, open);
        }
        match scan.code(start) {
            "if" => self.condition(start + 1, open),
            "for" if start + 1 == open => When::Always,
            _ => When::ByOther,
        }
    }

    fn behind_else(&self, start: usize, open: usize) -> When {
        let block = start
            .checked_sub(1)
            .and_then(|close| self.scan.partner(close));
        let before = block.map_or(When::ByOther, |block| {
            let first = (self.from..block).rev().take(MAX_HEAD);
            let first = first
                .take_while(|&i| !matches!(self.scan.code(i), "{" | "}"))
                .last();
            first.map_or(When::ByOther, |first| {
                let asks = (first..block).find(|&i| self.scan.code(i) == "if");
                asks.map_or(When::ByOther, |asks| self.condition(asks + 1, block))
            })
        });
        let own = if self.scan.code(start + 1) == "if" {
            self.condition(start + 2, open)
        } else {
            When::Always
        };
        match (before, own) {
            (When::Passed, When::Always) => When::Failed,
            (When::Failed, When::Always) | (_, When::Passed) => When::Passed,
            (When::ByOther, When::Always | When::ByOther) => When::ByOther,
            _ => When::ByResult,
        }
    }

    fn condition(&self, from: usize, to: usize) -> When {
        let scan = self.scan;
        let asked = (from..to).rev().find(|&i| scan.code(i) == ";");
        let asked = asked.map_or(from, |at| at + 1);
        if fixed(scan, asked, to) == Some(Fixed::True) {
            return When::Always;
        }
        if !self.asks_result(from, to) {
            return When::ByOther;
        }
        // `m.Run()` or its name, and what follows.
        let is_call = [asked, asked + 1, asked + 2].map(|i| scan.code(i)) == [self.m, ".", "Run"];
        let is_name = self.results.contains(scan.code(asked));
        let sign = if is_call {
            scan.skip(asked + 3)
        } else {
            asked + 1
        };
        let signs = [sign, sign + 1, sign + 2].map(|i| scan.code(i));
        match signs {
            _ if !is_call && !is_name => When::ByResult,
            ["=", "=", "0"] if !(sign..to).any(|i| scan.code(i) == "|") => When::Passed,
            ["!", "=", "0"] if sign + 3 == to => When::Failed,
            [">", "0", _] if sign + 2 == to => When::Failed,
            _ => When::ByResult,
        }
    }

    fn asks_result(&self, from: usize, to: usize) -> bool {
        (from..to).any(|i| {
            let word = self.scan.code(i);
            self.results.contains(word) || word == self.m && self.scan.code(i + 2) == "Run"
        })
    }
}

fn is_head(word: &str) -> bool {
    matches!(word, "if" | "for" | "switch" | "select")
}

fn starts(scan: &Scan, i: usize) -> bool {
    scan.is_first(i) || matches!(scan.before(i), "{" | "}")
}

/// `fmt.Println(...)`, `log.Printf(...)`
fn only_writes(scan: &Scan, from: usize, to: usize) -> bool {
    let (owner, name) = (scan.code(from), scan.code(from + 2));
    let is_print = scan.code(from + 1) == "." && matches!(owner, "fmt" | "log");
    let is_print = is_print && (name.starts_with("Print") || name.starts_with("Fprint"));
    let open = if is_print { from + 3 } else { from + 1 };
    let end = scan.skip(open);
    (is_print || matches!(owner, "print" | "println")) && (end..to).all(|i| scan.code(i) == ";")
}

/// The names that are declared here and never get another value than zero.
fn always_zero<'a>(scan: &Scan<'a>, tokens: impl Iterator<Item = usize>) -> HashSet<&'a str> {
    let mut names: HashMap<&str, bool> = HashMap::new();
    for i in tokens.filter(|&i| scan.is_word(i) && scan.before(i) != ".") {
        let is_new = scan.code(i + 1) == ":" && scan.code(i + 2) == "=";
        let is_set = scan.code(i + 1) == "=" && scan.code(i + 2) != "=";
        // `code, err := run(m)`
        let is_of_many = scan.code(i + 1) == "," && scan.tokens[i].is_first;
        let value = i + if is_new { 3 } else { 2 };
        let ends = |i: usize| scan.tokens.get(i).is_none_or(|token| token.is_first);
        let is_zero = scan.code(value) == "0"
            && (ends(value + 1) || matches!(scan.code(value + 1), ";" | "}"));
        if scan.before(i) == "var" && !is_set {
            // `var code int = 0` is rare, so what follows the type is not read.
            let has_value = (i + 1..i + 4).any(|i| scan.code(i) == "=");
            names.insert(scan.code(i), !has_value);
        } else if is_new || is_set && scan.before(i) == "var" {
            names.insert(scan.code(i), is_zero);
        } else if is_set && !is_zero || is_of_many {
            names.entry(scan.code(i)).and_modify(|zero| *zero = false);
        }
    }
    let zeros = names.into_iter().filter(|(_, is_zero)| *is_zero);
    zeros.map(|(name, _)| name).collect()
}

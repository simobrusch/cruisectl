//! Which statements some code has, and which of them do something. That is
//! enough to see that a test was emptied, or that it returns too early.

use super::scan::{Scan, Tongue};

/// How deep an `if` in an `if` is followed.
const MAX_DEPTH: usize = 4;
/// Longer conditions are not worked out.
const MAX_CONDITION: usize = 32;

/// Words that start a statement with a block, so that `}` ends it.
const WITH_BLOCK: [&str; 16] = [
    "{",
    "if",
    "for",
    "while",
    "loop",
    "match",
    "switch",
    "try",
    "do",
    "with",
    "unsafe",
    "fn",
    "function",
    "class",
    "else",
    "synchronized",
];
/// Words after which a statement goes on behind its block.
const GOES_ON: [&str; 3] = ["else", "catch", "finally"];
/// The same for Python, where all deeper lines belong to it.
const PYTHON_BLOCK: [&str; 14] = [
    "if", "elif", "else", "for", "while", "with", "try", "except", "finally", "def", "class",
    "async", "match", "@",
];
/// Words that do nothing by themselves.
const IDLE: [&str; 14] = [
    "pass",
    "return",
    "undefined",
    "null",
    "None",
    "nil",
    "void",
    "true",
    "false",
    "True",
    "False",
    "Ok",
    "Promise",
    "resolve",
];

type Range = (usize, usize);

#[derive(Clone, Copy, Debug)]
pub(super) struct Statement {
    pub from: usize,
    pub to: usize,
    /// Whether it has a name that `break` can use: `'a: loop`.
    pub has_label: bool,
    /// The condition of an `if` or a `while`, and the code that depends on it.
    branch: Option<(Range, Range)>,
}

/// What a condition is that nothing can change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fixed {
    True,
    False,
    /// It is fixed, but takes some thought, such as `1 == 2`.
    Either,
}

/// The value of a condition, if it is always the same.
pub(super) fn fixed(scan: &Scan, from: usize, to: usize) -> Option<Fixed> {
    let (mut from, mut to) = (from, to);
    let mut is_negated = false;
    for _ in 0..MAX_DEPTH {
        if scan.code(from) == "(" && scan.partner(from) == to.checked_sub(1) {
            (from, to) = scan.inside(from);
        } else if matches!(scan.code(from), "!" | "not") {
            is_negated = !is_negated;
            from += 1;
        }
    }
    let first = (from < to).then(|| value(scan, from)).flatten()?;
    let ends = |i: usize| i >= to || (scan.code(i), scan.code(i + 1)) == ("&", "&");
    let decides = match first {
        Fixed::False => ends(from + 1) || scan.code(from + 1) == "and",
        Fixed::True => {
            let or = (scan.code(from + 1), scan.code(from + 2)) == ("|", "|");
            from + 1 >= to || or || scan.code(from + 1) == "or"
        }
        Fixed::Either => false,
    };
    if decides {
        return Some(match (first, is_negated) {
            (Fixed::True, false) | (Fixed::False, true) => Fixed::True,
            _ => Fixed::False,
        });
    }
    let is_word = |i: usize| scan.is_word(i) || scan.is_text(i);
    let all =
        to - from <= MAX_CONDITION && (from..to).all(|i| !is_word(i) || value(scan, i).is_some());
    all.then_some(Fixed::Either)
}

fn value(scan: &Scan, i: usize) -> Option<Fixed> {
    if scan.is_text(i) {
        return Some(if scan.text(i).len() > 2 {
            Fixed::True
        } else {
            Fixed::False
        });
    }
    match scan.code(i) {
        "true" | "True" => Some(Fixed::True),
        "false" | "False" | "None" | "null" | "nil" | "undefined" | "NaN" | "TYPE_CHECKING" => {
            Some(Fixed::False)
        }
        word if word.starts_with(|c: char| c.is_ascii_digit()) => {
            let is_zero = word.chars().all(|c| c == '0');
            Some(if is_zero { Fixed::False } else { Fixed::True })
        }
        _ => None,
    }
}

/// The statements between two tokens, without those in their blocks.
pub(super) fn statements(scan: &Scan, from: usize, to: usize) -> Vec<Statement> {
    let end = match scan.tongue() {
        Tongue::Python => python_end,
        _ => statement_end,
    };
    let mut found = Vec::new();
    let mut start = from;
    while start < to {
        let next = end(scan, start, to).clamp(start + 1, to);
        let from = behind_labels(scan, start).min(next - 1);
        found.push(Statement {
            from,
            to: next,
            has_label: from > start,
            branch: branch(scan, from, next),
        });
        start = next;
    }
    found
}

/// What follows the names of a statement, as in `a: for (;;)` or `'a: loop`.
fn behind_labels(scan: &Scan, from: usize) -> usize {
    if scan.tongue() == Tongue::Python {
        return from;
    }
    let mut from = from;
    for _ in 0..MAX_DEPTH {
        let name = from + usize::from(scan.tongue() == Tongue::Rust && scan.code(from) == "'");
        let is_name = scan.is_word(name) && !matches!(scan.code(name), "case" | "default");
        // `a::b()` and `a := b` are none.
        let is_label = scan.code(name + 1) == ":" && !matches!(scan.code(name + 2), ":" | "=");
        if !is_name || !is_label {
            break;
        }
        from = name + 2;
    }
    from
}

/// Where the statement ends that starts at `start`.
pub(super) fn statement_end(scan: &Scan, start: usize, to: usize) -> usize {
    let start = behind_labels(scan, start);
    let is_do = scan.code(start) == "do" && scan.code(start + 1) == "{";
    if is_do && scan.code(scan.skip(start + 1)) == "while" {
        // `do { ... } while (...);`
        let end = scan.skip(scan.skip(start + 1) + 1);
        return (end + usize::from(scan.code(end) == ";")).min(to);
    }
    let has_block = WITH_BLOCK.contains(&scan.code(start));
    let by_lines = matches!(scan.tongue(), Tongue::Script | Tongue::Go);
    let mut i = start;
    while i < to {
        let next = scan.skip(i);
        let last = scan.code(next - 1);
        let is_block = last == "}" && has_block && !GOES_ON.contains(&scan.code(next));
        if last == ";" || is_block || by_lines && next < to && ends_line(scan, start, next) {
            return next;
        }
        i = next;
    }
    to
}

/// Whether a statement that starts at `start` ends with the line before `next`.
pub(super) fn ends_line(scan: &Scan, start: usize, next: usize) -> bool {
    if !scan.tokens[next].is_first {
        return false;
    }
    let last = next - 1;
    if scan.code(last) == "return" {
        return true;
    }
    let closes = matches!(scan.code(last), ")" | "]" | "}");
    let counts = matches!(scan.code(last), "+" | "-") && scan.code(last) == scan.before(last);
    let is_whole = scan.is_word(last) || scan.is_text(last) || closes || counts;
    let goes_on = !scan.is_word(next) && !scan.is_text(next) && scan.code(next) != "{"
        || GOES_ON.contains(&scan.code(next));
    let waits = matches!(scan.code(last), "else" | "do") || is_head(scan, start, last);
    is_whole && !goes_on && !waits
}

/// Whether this bracket ends the condition of an `if (...)`.
fn is_head(scan: &Scan, start: usize, close: usize) -> bool {
    let open = scan.partner(close).unwrap_or(0);
    let word = scan.before(open);
    // `for await (const card of cards)`
    let is_waiting = word == "await" && open > 1 && scan.before(open - 1) == "for";
    scan.code(close) == ")"
        && (matches!(word, "if" | "for" | "while" | "with") || is_waiting)
        && scan.tongue() == Tongue::Script
        && close > start
}

fn python_end(scan: &Scan, start: usize, to: usize) -> usize {
    // Looked up only once it counts: many statements can share a long line.
    let mut column = None;
    let mut is_deeper = |i| scan.column(i) > *column.get_or_insert_with(|| scan.column(start));
    let has_block = PYTHON_BLOCK.contains(&scan.code(start));
    let mut i = start;
    while i < to {
        i = scan.skip(i);
        let is_line = i < to && scan.tokens[i].is_first;
        if is_line && !(has_block && is_deeper(i)) {
            return i;
        }
        if !has_block && scan.code(i) == ";" {
            return i + 1;
        }
    }
    to
}

fn branch(scan: &Scan, from: usize, to: usize) -> Option<(Range, Range)> {
    if !matches!(scan.code(from), "if" | "while" | "for") {
        return None;
    }
    let on_level = |from| std::iter::successors(Some(from), |&i| Some(scan.skip(i)));
    let first = |sign: &str| {
        on_level(from + 1)
            .take_while(|&i| i < to)
            .find(|&i| scan.code(i) == sign)
    };
    let (condition, block) = match scan.tongue() {
        Tongue::Python => {
            let colon = first(":")?;
            ((from + 1, colon), (colon + 1, to))
        }
        Tongue::Script | Tongue::Java if scan.code(from + 1) == "(" => {
            let condition = scan.inside(from + 1);
            let next = condition.1 + 1;
            let is_block = scan.code(next) == "{";
            (
                condition,
                if is_block {
                    scan.inside(next)
                } else {
                    (next, to)
                },
            )
        }
        _ => {
            let open = first("{")?;
            ((from + 1, open), scan.inside(open))
        }
    };
    Some((condition, block))
}

impl Statement {
    /// `None` if it depends on something whether the block runs.
    pub(super) fn fixed(&self, scan: &Scan) -> Option<(Fixed, Range)> {
        let ((from, to), block) = self.branch?;
        let value = match scan.code(self.from) {
            // `for _ in []` runs for nothing.
            "for" => for_nothing(scan, from, to).then_some(Fixed::False),
            _ => fixed(scan, from, to),
        };
        Some((value?, block))
    }

    /// The block of an `if`, if that never runs.
    pub(super) fn dead_block(&self, scan: &Scan) -> Option<Range> {
        let (value, block) = self.fixed(scan)?;
        (value != Fixed::True).then_some(block)
    }

    /// Whether it does nothing: a text, `pass`, `let _ = x`, or a function that
    /// nobody has called yet.
    fn is_idle(&self, scan: &Scan) -> bool {
        let first = scan.code(self.from);
        let start = self.from + usize::from(matches!(first, "let" | "const" | "var" | "async"));
        let discards = scan.code(start) == "_" && scan.code(start + 1) == "=";
        if discards || matches!(scan.code(start), "function" | "fn" | "def") {
            return true;
        }
        let dead = self.dead_block(scan).unwrap_or((self.to, self.to));
        let from = match self.branch {
            Some(((_, end), _)) if dead.0 < self.to => end,
            _ => self.from,
        };
        (from..dead.0)
            .chain(dead.1..self.to)
            .all(|i| does_nothing(scan, i))
    }
}

/// Whether the block of this line of Python never runs.
pub(super) fn never_runs(scan: &Scan, from: usize, to: usize) -> bool {
    branch(scan, from, to).is_some_and(|branch| {
        let branch = Some(branch);
        let statement = Statement {
            from,
            to,
            has_label: false,
            branch,
        };
        statement.dead_block(scan).is_some()
    })
}

/// Whether a loop never runs: `for (; false;)`, `for _ in []`.
pub(super) fn for_nothing(scan: &Scan, from: usize, to: usize) -> bool {
    let on_level = std::iter::successors(Some(from), |&i| Some(scan.skip(i)));
    let mut signs = on_level
        .take(MAX_CONDITION)
        .take_while(|&i| i < to)
        .filter(|&i| scan.code(i) == ";");
    match (signs.next(), signs.next()) {
        (Some(first), Some(second)) => {
            let value = fixed(scan, first + 1, second);
            value.is_some_and(|value| value != Fixed::True)
        }
        _ => has_no_values(scan, from, to),
    }
}

/// Whether there is nothing in the table behind `in`.
fn has_no_values(scan: &Scan, from: usize, to: usize) -> bool {
    let Some(at) = (from..to)
        .take(MAX_CONDITION)
        .find(|&i| matches!(scan.code(i), "in" | "of"))
    else {
        return false;
    };
    let is_empty = scan.partner(at + 1) == Some(at + 2) && at + 3 == to;
    let texts = [1, 2, 3].map(|next| scan.code(at + next));
    is_empty || texts == ["range", "(", "0"] && at + 5 == to
}

fn does_nothing(scan: &Scan, i: usize) -> bool {
    !scan.is_word(i) || IDLE.contains(&scan.code(i)) || scan.code(i) == "else" || {
        scan.code(i).starts_with(|c: char| c.is_ascii_digit())
    }
}

/// Whether nothing happens in this code.
pub(super) fn is_idle(scan: &Scan, statements: &[Statement]) -> bool {
    statements.iter().all(|it| it.is_idle(scan))
}

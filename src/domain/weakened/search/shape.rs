//! What a statement is made of: the ways through it, its loops and what it catches.

use super::super::scan::{Scan, Tongue};
use super::super::statements::Statement;
use super::runs::{Range, on_level};

/// A statement, with what surely runs before its blocks as `head`.
pub(super) enum Shape {
    /// It has no blocks of its own.
    Plain(Range),
    /// A block that runs whenever the statement does.
    Block { head: Range, code: Range },
    /// One of these blocks runs. `is_whole` says that there is always one.
    Choice {
        heads: Vec<Range>,
        ways: Vec<Range>,
        is_whole: bool,
        /// Whether `break` only leaves these blocks.
        takes_break: bool,
    },
    Loop {
        head: Range,
        code: Range,
        /// Whether its code runs before anything is asked.
        is_sure: bool,
        is_endless: bool,
    },
    Try {
        code: Vec<Range>,
        /// What each `catch` asks for, and what it does.
        catches: Vec<(Range, Range)>,
        last: Option<Range>,
    },
    /// A function or a class, which does nothing by itself.
    Named { name: usize, code: Range },
}

/// Joins what belongs together: an `if` and its `else`, a `try` and its `except`.
pub(super) fn joined(scan: &Scan, all: &[Statement]) -> Vec<Vec<Range>> {
    let mut groups: Vec<Vec<Range>> = Vec::new();
    for it in all {
        let goes_on = matches!(
            scan.code(it.from),
            "else" | "elif" | "except" | "catch" | "finally"
        );
        // `for i := 0; i < 9; i++ {`
        let is_head = |group: &Vec<Range>| {
            let start = group[0].0;
            matches!(scan.code(start), "for" | "if" | "switch")
                && scan.tongue() == Tongue::Go
                && group.len() < 3
                && on_level(scan, (start, it.from)).all(|i| scan.code(i) != "{")
        };
        match groups.last_mut() {
            Some(group) if goes_on || is_head(group) => group.push((it.from, it.to)),
            _ => groups.push(vec![(it.from, it.to)]),
        }
    }
    groups
}

/// The shape of statements that belong together.
pub(super) fn shape(scan: &Scan, group: &[Range]) -> Shape {
    let from = group[0].0;
    let to = group.last().map_or(from, |last| last.1);
    let mut start = from;
    while matches!(
        scan.code(start),
        "async" | "pub" | "export" | "const" | "final" | "static" | "abstract"
    ) && start + 1 < to
    {
        start += 1;
    }
    match scan.code(start) {
        "fn" | "function" | "def" | "class" | "struct" | "enum" | "impl" | "trait" | "mod"
        | "macro_rules" | "interface" | "record" => named(scan, start, to),
        _ if scan.tongue() == Tongue::Python => python(scan, start, group),
        _ => braces(scan, (from, to)),
    }
}

fn named(scan: &Scan, start: usize, to: usize) -> Shape {
    let name = start + 1 + usize::from(matches!(scan.code(start + 1), "*" | "!"));
    let code = if scan.tongue() == Tongue::Python {
        (behind_colon(scan, (start, to)), to)
    } else {
        let mut tokens = on_level(scan, (start, to));
        let open = tokens.find(|&i| scan.code(i) == "{");
        open.map_or((to, to), |open| scan.inside(open))
    };
    Shape::Named { name, code }
}

fn behind_colon(scan: &Scan, (from, to): Range) -> usize {
    let mut tokens = on_level(scan, (from, to));
    tokens.find(|&i| scan.code(i) == ":").map_or(to, |i| i + 1)
}

fn python(scan: &Scan, start: usize, group: &[Range]) -> Shape {
    let (from, to) = (start, group[0].1);
    let whole = (from, group.last().map_or(to, |last| last.1));
    let is_match = || {
        let code = behind_colon(scan, (from, to));
        code < to && scan.code(code) == "case"
    };
    let parts = group.iter().map(|&(from, to)| {
        let from = from + usize::from(scan.code(from) == "async");
        let code = behind_colon(scan, (from, to));
        (
            scan.code(from),
            (from + 1, code.max(from + 2) - 1),
            (code, to),
        )
    });
    match scan.code(from) {
        "if" => {
            let parts: Vec<_> = parts.collect();
            Shape::Choice {
                heads: vec![parts[0].1],
                ways: parts.iter().map(|part| part.2).collect(),
                is_whole: parts.iter().any(|part| part.0 == "else"),
                takes_break: false,
            }
        }
        "try" => {
            let mut code = Vec::new();
            let mut catches = Vec::new();
            let mut last = None;
            for (word, head, block) in parts {
                match word {
                    "except" => catches.push((head, block)),
                    "finally" => last = Some(block),
                    _ => code.push(block),
                }
            }
            Shape::Try {
                code,
                catches,
                last,
            }
        }
        word @ ("for" | "while") => {
            let code = behind_colon(scan, (from, to));
            let head = (from + 1, code.max(from + 2) - 1);
            Shape::Loop {
                head,
                code: (code, whole.1),
                is_sure: word == "for",
                is_endless: word == "while" && matches!(scan.code(from + 1), "True" | "1"),
            }
        }
        "with" => {
            let code = behind_colon(scan, (from, to));
            Shape::Block {
                head: (from + 1, code.max(from + 2) - 1),
                code: (code, whole.1),
            }
        }
        "match" if is_match() => {
            let code = (behind_colon(scan, (from, to)), to);
            let (ways, is_whole) = cases(scan, code);
            Shape::Choice {
                heads: Vec::new(),
                ways,
                is_whole,
                takes_break: false,
            }
        }
        // An `else` without its `if` can't be, but it doesn't have to run either.
        "else" | "elif" | "except" | "finally" => Shape::Choice {
            heads: Vec::new(),
            ways: vec![whole],
            is_whole: false,
            takes_break: false,
        },
        _ => Shape::Plain(whole),
    }
}

fn braces(scan: &Scan, (from, to): Range) -> Shape {
    let brace = |from: usize| {
        let mut tokens = on_level(scan, (from, to));
        tokens.find(|&i| scan.code(i) == "{")
    };
    let block = |open: usize| Shape::Block {
        head: (from, from),
        code: scan.inside(open),
    };
    match scan.code(from) {
        "{" if scan.skip(from) == to => block(from),
        "unsafe" | "synchronized" => brace(from).map_or(Shape::Plain((from, to)), block),
        "if" => chain(scan, (from, to)),
        "for" | "while" | "loop" => {
            let (head, code, _) = part(scan, (from, to));
            let word = scan.code(from);
            let is_true = scan.code(head.0) == "true" && head.0 + 1 == head.1;
            let is_empty = (head.0..head.1).all(|i| scan.code(i) == ";");
            let is_endless = word == "loop" || word == "while" && is_true;
            Shape::Loop {
                head,
                code,
                is_sure: word != "while",
                is_endless: is_endless || word == "for" && is_empty,
            }
        }
        "do" => Shape::Loop {
            head: (from, from),
            code: scan.inside(from + 1),
            is_sure: true,
            is_endless: false,
        },
        "try" if scan.code(from + 1) != "!" => attempt(scan, (from, to)),
        "match" | "switch" | "select" => {
            let Some(open) = brace(from) else {
                return Shape::Plain((from, to));
            };
            let (ways, is_whole) = arms(scan, open, scan.code(from));
            Shape::Choice {
                heads: vec![(from + 1, open)],
                ways,
                is_whole,
                takes_break: scan.code(from) != "match",
            }
        }
        _ => Shape::Plain((from, to)),
    }
}

/// The condition, the code and the end of `if (a) { ... }`, `for x in y { ... }` or
/// `while (a) b();`.
fn part(scan: &Scan, (from, to): Range) -> (Range, Range, usize) {
    let is_else = |i: usize| scan.code(i) == "else";
    let start = from + 1 + usize::from(scan.code(from + 1) == "await");
    let has_brackets = matches!(scan.tongue(), Tongue::Script | Tongue::Java);
    if has_brackets && scan.code(start) == "(" {
        let code = scan.skip(start);
        let is_block = scan.code(code) == "{";
        let end = if is_block {
            scan.skip(code)
        } else {
            // The `else` of an `if` in it belongs to that one.
            let is_if = scan.code(code) == "if";
            let mut tokens = on_level(scan, (code, to));
            tokens.find(|&i| is_else(i) && !is_if).unwrap_or(to)
        };
        let code = if is_block {
            scan.inside(code)
        } else {
            (code, end)
        };
        return (scan.inside(start), code, end);
    }
    let mut last = None;
    for i in on_level(scan, (from, to)).take_while(|&i| !is_else(i)) {
        if scan.code(i) == "{" {
            last = Some(i);
        }
    }
    match last {
        Some(open) => ((from + 1, open), scan.inside(open), scan.skip(open)),
        None => ((from + 1, to), (to, to), to),
    }
}

/// `if a { ... } else if b { ... } else { ... }`
fn chain(scan: &Scan, (from, to): Range) -> Shape {
    let mut heads = Vec::new();
    let mut ways = Vec::new();
    let mut at = from;
    loop {
        let (head, code, end) = part(scan, (at, to));
        if heads.is_empty() {
            heads.push(head);
        }
        ways.push(code);
        if end >= to || scan.code(end) != "else" {
            return Shape::Choice {
                heads,
                ways,
                is_whole: false,
                takes_break: false,
            };
        }
        if scan.code(end + 1) == "if" {
            at = end + 1;
            continue;
        }
        ways.push(if scan.code(end + 1) == "{" {
            scan.inside(end + 1)
        } else {
            (end + 1, to)
        });
        return Shape::Choice {
            heads,
            ways,
            is_whole: true,
            takes_break: false,
        };
    }
}

fn attempt(scan: &Scan, (from, to): Range) -> Shape {
    let mut code = Vec::new();
    let mut catches = Vec::new();
    let mut last = None;
    let mut word = "try";
    let mut head = (from, from);
    for i in on_level(scan, (from, to)) {
        match scan.code(i) {
            it @ ("try" | "catch" | "finally") => {
                word = it;
                head = (i, i);
            }
            "(" => head = scan.inside(i),
            "{" => match word {
                "try" => {
                    code.push(head);
                    code.push(scan.inside(i));
                }
                "catch" => catches.push((head, scan.inside(i))),
                _ => last = Some(scan.inside(i)),
            },
            _ => {}
        }
    }
    Shape::Try {
        code,
        catches,
        last,
    }
}

/// The ways through a `match` or a `switch` whose brace opens here, and whether one of
/// them is always taken.
pub(super) fn arms(scan: &Scan, open: usize, word: &str) -> (Vec<Range>, bool) {
    let code = scan.inside(open);
    if word != "match" {
        let (ways, has_other) = cases(scan, code);
        return (ways, has_other || word == "select");
    }
    let mut ways = Vec::new();
    let mut start = None;
    let mut i = code.0;
    while i < code.1 {
        let next = scan.skip(i);
        if let Some(from) = start {
            let is_block = from == i && scan.code(i) == "{";
            if is_block || scan.code(i) == "," {
                ways.push(if is_block { scan.inside(i) } else { (from, i) });
                start = None;
            }
        } else if scan.code(i) == "=" && scan.code(i + 1) == ">" {
            start = Some(i + 2);
            i += 2;
            continue;
        }
        i = next;
    }
    ways.extend(start.map(|from| (from, code.1)));
    (ways, true)
}

/// The code behind each `case`, and whether there is one for all the rest.
fn cases(scan: &Scan, code: Range) -> (Vec<Range>, bool) {
    let is_python = scan.tongue() == Tongue::Python;
    let column = is_python.then(|| scan.column(code.0));
    let is_case = |i: usize| match scan.code(i) {
        "case" | "default" if is_python => {
            scan.is_first(i) && Some(scan.column(i)) == column || i == code.0
        }
        "case" | "default" => scan.before(i) != ".",
        _ => false,
    };
    let starts: Vec<usize> = on_level(scan, code).filter(|&i| is_case(i)).collect();
    let mut ways = Vec::new();
    let mut is_whole = false;
    for (at, &start) in starts.iter().enumerate() {
        let end = starts.get(at + 1).copied().unwrap_or(code.1);
        let is_colon = |i: &usize| scan.code(*i) == ":" && scan.code(i + 1) != "=";
        let is_arrow = |i: &usize| scan.code(*i) == "-" && scan.code(i + 1) == ">";
        let mut tokens = on_level(scan, (start, end));
        let Some(sign) = tokens.find(|i| is_colon(i) || is_arrow(i)) else {
            continue;
        };
        is_whole |= scan.code(start) == "default" || is_python && scan.code(start + 1) == "_";
        let from = sign + 1 + usize::from(is_arrow(&sign));
        // Without any code it goes on with the next one, but not in Go.
        if from < end || scan.tongue() == Tongue::Go || at + 1 == starts.len() {
            ways.push((from, end));
        }
    }
    (ways, is_whole)
}

//! What has to happen before some code of JavaScript, Go or Java runs: the conditions
//! before it and the blocks around it.

use super::super::scan::{Scan, Tongue};
use super::super::statements::for_nothing;
use super::functions::{Function, function};
use super::runs::{MAX_DEPTH, Range, Runs, TOO_DEEP, back, condition, on_level};

/// How many tokens the line before a block, or a value before `&&`, can have.
const MAX_HEAD: usize = 200;

/// Where the way from some code to the outside ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Around {
    /// The file.
    Nothing,
    /// The code of a function that is given to a call, whose bracket opens here.
    Given { open: usize, code: Range },
    /// The code of a function that is called where it stands.
    Called { from: usize },
    /// Any other brace.
    Block(usize),
}

/// What is around the statement of a token, and whether it runs whenever that does.
/// `in_loop` says what a loop makes of it.
pub(super) fn around(scan: &Scan, at: usize, in_loop: Runs) -> (Runs, Around) {
    let mut runs = Runs::Always;
    let mut at = at;
    for _ in 0..MAX_DEPTH {
        let before = before(scan, at, in_loop);
        runs = runs.and(before.runs);
        let open = scan.outer(before.start);
        if before.is_arrow {
            let given = open.and_then(|open| given(scan, open, before.start));
            return (runs, given.unwrap_or(Around::Block(before.start)));
        }
        let Some(open) = open else {
            return (runs, Around::Nothing);
        };
        match block(scan, open) {
            Block::If(asked, start) => {
                runs = runs.and(condition(scan, asked));
                at = start;
            }
            Block::Else(start) => {
                let (other, first) = behind_else(scan, start);
                runs = runs.and(other);
                at = first;
            }
            Block::Loop(asked, start) => {
                runs = runs.and(looped(scan, asked, in_loop));
                at = start;
            }
            Block::Other(around) => return (runs, around),
        }
    }
    (TOO_DEEP, Around::Nothing)
}

/// What a loop with this head makes of its code.
fn looped(scan: &Scan, asked: Range, in_loop: Runs) -> Runs {
    let is_never = for_nothing(scan, asked.0, asked.1) || condition(scan, asked) == Runs::Never;
    if is_never { Runs::Never } else { in_loop }
}

struct Before {
    runs: Runs,
    /// The start of the whole statement.
    start: usize,
    /// Whether it is what `a => ...` gives back.
    is_arrow: bool,
}

const PART_OF_MORE: Runs = Runs::Unknown("it is a part of a longer statement");

/// What stands before some code on its level, such as `if (old)` or `old &&`.
fn before(scan: &Scan, at: usize, in_loop: Runs) -> Before {
    let mut start = at;
    let mut runs = Runs::Always;
    for _ in 0..MAX_DEPTH {
        let sign = scan.before(start);
        let earlier = |back: usize| start.checked_sub(back).map_or("", |i| scan.code(i));
        let end = |runs| Before {
            runs,
            start,
            is_arrow: false,
        };
        match sign {
            ";" | "{" | "}" => return end(runs),
            "" if start == 0 => return end(runs),
            "await" | "void" | "return" if scan.tongue() == Tongue::Script => start -= 1,
            "else" => {
                let (other, first) = behind_else(scan, start - 1);
                runs = runs.and(other);
                start = first;
            }
            ">" if matches!(earlier(2), "=" | "-") => {
                return Before {
                    is_arrow: true,
                    ..end(runs)
                };
            }
            "&" | "|" if earlier(2) == sign => {
                let asked = (value_before(scan, start - 2), start - 2);
                let value = condition(scan, asked);
                runs = runs.and(if sign == "&" { value } else { value.not() });
                start = asked.0;
            }
            // `ok := t.Run(...)`
            "=" if scan.tongue() == Tongue::Go && !scan.is_first(start) => {
                start = value_before(scan, start - 1);
            }
            _ => {
                let head = start.checked_sub(1).and_then(|close| head(scan, close));
                let Some((word, asked)) = head else {
                    let is_line = scan.is_first(start) && ends_statement(scan, start - 1);
                    return end(if is_line {
                        runs
                    } else {
                        runs.and(PART_OF_MORE)
                    });
                };
                runs = runs.and(match scan.code(word) {
                    "if" => condition(scan, asked),
                    _ => looped(scan, asked, in_loop),
                });
                start = word;
            }
        }
    }
    Before {
        runs: TOO_DEEP,
        start,
        is_arrow: false,
    }
}

/// Whether a statement can end with this token, so that the next line starts another
/// one.
fn ends_statement(scan: &Scan, i: usize) -> bool {
    matches!(scan.code(i), ")" | "]") || scan.is_word(i) || scan.is_text(i)
}

/// The word and the condition of `if (...)`, whose bracket ends here.
fn head(scan: &Scan, close: usize) -> Option<(usize, Range)> {
    let open = scan.partner(close).filter(|_| scan.code(close) == ")")?;
    let word = open.checked_sub(1)?;
    let word = word - usize::from(scan.code(word) == "await" && word > 0);
    let is_head = matches!(scan.code(word), "if" | "for" | "while");
    (is_head && scan.tongue() != Tongue::Go).then(|| (word, scan.inside(open)))
}

/// Where the value starts that ends before a token.
fn value_before(scan: &Scan, end: usize) -> usize {
    let mut start = end;
    for _ in 0..MAX_HEAD {
        let is_start = matches!(
            scan.before(start),
            "" | ";" | "{" | "}" | "(" | "[" | "," | ">"
        ) && !scan.is_text(start.saturating_sub(1));
        if start < end && (is_start || scan.is_first(start)) || start == 0 {
            break;
        }
        start = back(scan, start).unwrap_or(0);
    }
    start
}

enum Block {
    /// The condition, and the word before it.
    If(Range, usize),
    /// The word `else`.
    Else(usize),
    Loop(Range, usize),
    Other(Around),
}

fn block(scan: &Scan, open: usize) -> Block {
    let other = Block::Other(Around::Block(open));
    if scan.code(open) != "{" {
        return other;
    }
    if let Some(given) = scan
        .outer(open)
        .and_then(|call| given(scan, call, open + 1))
    {
        return Block::Other(given);
    }
    if scan.before(open) == "else" {
        return Block::Else(open - 1);
    }
    let is_called = scan.code(scan.skip(open)) == "(";
    if scan.tongue() == Tongue::Go {
        let Some(word) = go_head(scan, open) else {
            return other;
        };
        let asked = behind_semicolon(scan, (word + 1, open));
        return match scan.code(word) {
            "if" => Block::If(asked, word),
            "for" => Block::Loop((word + 1, open), word),
            "func" if is_called => Block::Other(Around::Called { from: word }),
            _ => other,
        };
    }
    match head(scan, open.saturating_sub(1)) {
        Some((word, asked)) => match scan.code(word) {
            "if" => Block::If(asked, word),
            _ => Block::Loop(asked, word),
        },
        _ => other,
    }
}

/// The word that starts the line before a block of Go.
fn go_head(scan: &Scan, open: usize) -> Option<usize> {
    let words = ["if", "for", "func", "switch", "select"];
    let mut i = open;
    for _ in 0..MAX_HEAD {
        i = back(scan, i)?;
        if words.contains(&scan.code(i)) {
            return Some(i);
        }
        if matches!(scan.code(i), "{" | "}") {
            return None;
        }
    }
    None
}

/// `err != nil` of `if err := try(); err != nil`
fn behind_semicolon(scan: &Scan, (from, to): Range) -> Range {
    let last = (from..to).rev().find(|&i| scan.code(i) == ";");
    (last.map_or(from, |at| at + 1), to)
}

/// When the code behind this `else` runs, and where the first `if` starts.
fn behind_else(scan: &Scan, word: usize) -> (Runs, usize) {
    let mut runs = Runs::Always;
    let mut word = word;
    for _ in 0..MAX_DEPTH {
        let close = word.checked_sub(1).filter(|&i| scan.code(i) == "}");
        let open = close.and_then(|close| scan.partner(close));
        let Some(Block::If(asked, start)) = open.map(|open| block(scan, open)) else {
            return (PART_OF_MORE, word);
        };
        runs = runs.and(condition(scan, asked).not());
        if scan.before(start) != "else" {
            return (runs, start);
        }
        word = start - 1;
    }
    (TOO_DEEP, word)
}

/// The function that is given to a call, if its code starts at `start`.
fn given(scan: &Scan, open: usize, start: usize) -> Option<Around> {
    if scan.code(open) != "(" {
        return None;
    }
    // Only the argument around it is read: there can be many.
    let (from, to) = scan.inside(open);
    let mut first = start;
    while first > from && scan.before(first) != "," {
        first = back(scan, first)?;
    }
    let is_end = |i: &usize| scan.code(*i) == ",";
    let end = on_level(scan, (first, to)).find(is_end).unwrap_or(to);
    let Function { code, .. } = function(scan, (first, end))?;
    (code.0 == start).then_some(Around::Given { open, code })
}

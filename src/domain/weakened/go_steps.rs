//! What a piece of Go does to a table: it sets it, or puts something into it.

use super::scan::Scan;

/// How many parts the type of a table can have.
const MAX_TYPE: usize = 16;
/// How many names can be set at once.
const MAX_NAMES: usize = 16;

/// Functions of the language that only read a table, or make it shorter.
const READS: [&str; 9] = [
    "len", "cap", "append", "delete", "clear", "print", "println", "panic", "range",
];
/// Values whose methods only show or compare what they are given.
const SHOWS: [&str; 11] = [
    "fmt", "log", "t", "b", "tb", "assert", "require", "reflect", "slices", "cmp", "json",
];

/// An empty table, from its name on.
#[derive(Clone, Copy)]
pub(super) struct Empty {
    pub from: usize,
    pub to: usize,
    /// Who is given a map can fill it. A list needs `&` for that.
    pub is_map: bool,
}

/// What some code does to a table.
pub(super) enum Step {
    /// It gets another value. `true` for a new name.
    Set(Option<Empty>, bool),
    Fill,
    /// A function gets it.
    Give,
}

pub(super) fn step<'a>(scan: &Scan<'a>, i: usize) -> Option<(&'a str, Step)> {
    let name = scan.code(i);
    if name == "append" && scan.code(i + 1) == "(" {
        return Some((scan.code(i + 2), Step::Fill));
    }
    if !scan.is_word(i) || scan.before(i) == "." {
        return None;
    }
    if is_pointed_at(scan, i) {
        return Some((name, Step::Fill));
    }
    let is_in_list = || {
        let open = scan.outer(i).filter(|open| scan.before(*open) == "var");
        open.is_some() && scan.tokens[i].is_first
    };
    // `var tests []int` has its type there.
    let is_var = scan.before(i) == "var" || is_in_list();
    let end = if is_var {
        i + 1
    } else {
        behind_indexes(scan, i + 1)
    };
    let is_new = scan.code(end) == ":" && scan.code(end + 1) == "=";
    let place = place_in_list(scan, i);
    if end > i + 1 {
        let is_set = changes(scan, end) || list_value(scan, end, place).is_some();
        return is_set.then_some((name, Step::Fill));
    }
    let value = if is_new && place == 0 {
        Some(end + 2)
    } else if sets(scan, end) && place == 0 {
        Some(end + 1)
    } else if let Some((value, is_new)) = list_value(scan, end, place) {
        let empty = value.and_then(|value| empty_from(scan, i, value));
        return Some((name, Step::Set(empty, is_new)));
    } else if is_var {
        Some(behind_type(scan, i + 1)?)
    } else {
        return is_given(scan, i).then_some((name, Step::Give));
    };
    let empty = value.and_then(|value| empty_from(scan, i, value));
    Some((name, Step::Set(empty, is_new)))
}

/// `=`, but not `==`
fn sets(scan: &Scan, i: usize) -> bool {
    scan.code(i) == "=" && scan.code(i + 1) != "="
}

/// `m[k] = 1`, `m[k]++`, `m[k] += 1`, but not `m[k] <= 1`
fn changes(scan: &Scan, i: usize) -> bool {
    let signs = [i, i + 1, i + 2].map(|i| scan.code(i));
    match signs {
        ["+", "+", _]
        | ["-", "-", _]
        | ["<", "<", "="]
        | [">", ">", "="]
        | ["&", "^", "="]
        | ["+" | "-" | "*" | "/" | "%" | "&" | "|" | "^", "=", _] => true,
        _ => sets(scan, i),
    }
}

/// What follows `[a][b]`.
fn behind_indexes(scan: &Scan, from: usize) -> usize {
    let mut i = from;
    for _ in 0..MAX_NAMES {
        if scan.code(i) != "[" {
            break;
        }
        i = scan.skip(i);
    }
    i
}

/// `&tests`, but not `a & tests`
fn is_pointed_at(scan: &Scan, i: usize) -> bool {
    let Some(before) = i.checked_sub(2).filter(|_| scan.before(i) == "&") else {
        return false;
    };
    let is_value = scan.is_word(before) && scan.code(before) != "return" || scan.is_text(before);
    !is_value && !matches!(scan.code(before), "&" | ")" | "]")
}

/// `fill(tests)`, but not `len(tests)` or `t.Log(tests)`
fn is_given(scan: &Scan, i: usize) -> bool {
    let is_whole = matches!(scan.before(i), "(" | ",") && matches!(scan.code(i + 1), ")" | ",");
    let Some(open) = scan
        .outer(i)
        .filter(|open| is_whole && scan.code(*open) == "(")
    else {
        return false;
    };
    let word = |back: usize| open.checked_sub(back).map_or("", |i| scan.code(i));
    let is_call = open > 0 && scan.is_word(open - 1);
    let is_method = word(2) == ".";
    is_call && !(is_method && SHOWS.contains(&word(3)) || !is_method && READS.contains(&word(1)))
}

/// How many names stand before this one in `a, b = ...`.
fn place_in_list(scan: &Scan, i: usize) -> usize {
    let mut place = 0;
    let mut at = i;
    while place < MAX_NAMES && at > 0 && scan.code(at - 1) == "," && !scan.is_first(at) {
        place += 1;
        at -= 1;
        // `m[k].a`
        for _ in 0..MAX_NAMES {
            if at == 0 || scan.is_first(at) || !is_part_of_name(scan, at - 1) {
                break;
            }
            at -= 1;
            at = scan.partner(at).filter(|other| *other < at).unwrap_or(at);
        }
    }
    place
}

fn is_part_of_name(scan: &Scan, i: usize) -> bool {
    scan.is_word(i) || matches!(scan.code(i), "." | "]")
}

/// What the name at this place of a list is set to, if there is a value for
/// each, and whether the names are new.
fn list_value(scan: &Scan, end: usize, place: usize) -> Option<(Option<usize>, bool)> {
    let mut names = place + 1;
    let mut i = end;
    while scan.code(i) == "," && names <= MAX_NAMES {
        names += 1;
        i += 1;
        for _ in 0..MAX_NAMES {
            if !(scan.is_word(i) || matches!(scan.code(i), "." | "[" | "*")) {
                break;
            }
            i = scan.skip(i);
        }
    }
    let is_new = scan.code(i) == ":" && scan.code(i + 1) == "=";
    if names == 1 || !is_new && !sets(scan, i) {
        return None;
    }
    let on_level = |from| std::iter::successors(Some(from), |&i| Some(scan.skip(i)));
    let mut value = i + 1 + usize::from(is_new);
    for _ in 0..place {
        let comma = on_level(value)
            .take(MAX_TYPE)
            .take_while(|&i| !matches!(scan.code(i), ";" | "}" | ")"))
            .find(|&i| scan.code(i) == ",");
        let Some(comma) = comma else {
            return Some((None, is_new));
        };
        value = comma + 1;
    }
    Some((Some(value), is_new))
}

/// What follows the `=` in `var name type = value`.
fn behind_type(scan: &Scan, from: usize) -> Option<usize> {
    let on_level = std::iter::successors(Some(from), |&i| Some(scan.skip(i)));
    on_level
        .take(MAX_TYPE)
        .take_while(|&i| scan.tokens.get(i).is_some_and(|token| !token.is_first))
        .find(|&i| scan.code(i) == "=")
        .map(|i| i + 1)
}

/// The table from a name on, if this value is empty.
fn empty_from(scan: &Scan, name: usize, value: usize) -> Option<Empty> {
    let empty = empty_table(scan, value)?;
    Some(Empty {
        from: name,
        ..empty
    })
}

/// `[]T{}` or `map[A]B{}`
pub(super) fn empty_table(scan: &Scan, from: usize) -> Option<Empty> {
    let is_map = scan.code(from) == "map";
    if !is_map && scan.code(from) != "[" {
        return None;
    }
    // The fields of `[]struct{ a int }{}` are no cases.
    let is_type = |i: usize| matches!(scan.before(i), "struct" | "interface");
    let open = std::iter::successors(Some(from), |&i| Some(scan.skip(i)))
        .take(MAX_TYPE)
        .find(|&i| scan.code(i) == "{" && !is_type(i))?;
    (scan.partner(open) == Some(open + 1)).then_some(Empty {
        from,
        to: open + 2,
        is_map,
    })
}

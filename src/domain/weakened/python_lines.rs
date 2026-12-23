//! The lines of a Python file, and the names that they give another value.

use super::scan::Scan;

/// The tokens of a line; brackets can make it span several ones.
pub(super) struct Line {
    pub from: usize,
    pub to: usize,
    pub indent: usize,
}

pub(super) fn lines(scan: &Scan) -> Vec<Line> {
    let starts: Vec<usize> = (0..scan.tokens.len())
        .filter(|&i| scan.tokens[i].is_first && scan.outer(i).is_none())
        // A closing bracket is outside of its pair, but starts no line.
        .filter(|&i| !matches!(scan.code(i), ")" | "]" | "}"))
        .collect();
    let ends = starts.iter().skip(1).copied().chain([scan.tokens.len()]);
    starts
        .iter()
        .zip(ends)
        .map(|(&from, to)| Line {
            from,
            to,
            indent: scan.column(from),
        })
        .collect()
}

/// The colon that ends the head of a function.
pub(super) fn colon(scan: &Scan, from: usize, to: usize) -> usize {
    std::iter::successors(Some(from), |&i| Some(scan.skip(i)))
        .take_while(|&i| i < to)
        .find(|&i| scan.code(i) == ":")
        .unwrap_or(to)
}

/// The names that stand for something else after `a = b = c`, `a, b = c` or
/// `a: int = c`. After `a = slow(a)` it is still the same.
pub(super) fn assigned<'a>(scan: &Scan<'a>, line: &Line) -> Vec<&'a str> {
    // Those before the last `=`, and those behind it.
    let (mut names, mut words) = (Vec::new(), Vec::new());
    let mut is_type = false;
    let mut i = line.from;
    while i < line.to {
        let next = scan.code(i + 1);
        let is_equals = scan.code(i) == "=" && scan.outer(i).is_none();
        if is_equals && (next == "=" || is_sign_before(scan, i)) {
            break;
        }
        if is_equals {
            names.append(&mut words);
            is_type = false;
        } else if scan.code(i) == ":" && scan.outer(i).is_none() {
            is_type = true;
        } else if scan.is_word(i) && scan.before(i) != "." && !is_type && next != "." {
            words.push(scan.code(i));
        }
        // `a[b] = c` gives neither of them another value.
        let is_part = scan.is_word(i) && matches!(next, "[" | "(") && !scan.is_first(i + 1);
        i = if is_part && names.is_empty() {
            words.pop();
            scan.skip(i + 1)
        } else {
            i + 1
        };
    }
    let value: std::collections::HashSet<&str> = (i.min(line.to)..line.to)
        .map(|i| scan.code(i))
        .chain(words)
        .collect();
    names.retain(|name| !value.contains(name));
    names
}

/// `a += b`, `a <= b`
fn is_sign_before(scan: &Scan, i: usize) -> bool {
    let signs = [
        "+", "-", "*", "/", "%", "&", "|", "^", "@", "<", ">", "!", ":",
    ];
    signs.contains(&scan.before(i))
}

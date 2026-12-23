//! Which names of Go belong to a function, so that they hide the ones of the
//! package.

use std::collections::HashMap;

use super::scan::Scan;

/// How many parts the head of a function can have.
const MAX_HEAD: usize = 100;
/// How deep a name can lie in brackets.
const MAX_DEPTH: usize = 16;

/// The names that are declared up to some token, each with the end of the block
/// in which it counts.
#[derive(Default)]
pub(super) struct Scopes<'a>(HashMap<&'a str, usize>);

impl<'a> Scopes<'a> {
    /// Notes what a token declares. They have to come in their order.
    pub(super) fn enter(&mut self, scan: &Scan<'a>, i: usize) {
        if scan.code(i) == "func" {
            self.parameters(scan, i);
        } else if scan.is_word(i)
            && scan.before(i) != "."
            && is_declared(scan, i)
            && let Some(end) = block_end(scan, i)
        {
            self.add(scan.code(i), end);
        }
    }

    pub(super) fn hides(&self, name: &str, i: usize) -> bool {
        self.0.get(name).is_some_and(|end| i < *end)
    }

    fn add(&mut self, name: &'a str, end: usize) {
        let last = self.0.entry(name).or_default();
        *last = end.max(*last);
    }

    /// The names in the brackets of `func (s *Suite) pay(sum int) (err error) {`
    fn parameters(&mut self, scan: &Scan<'a>, at: usize) {
        let on_level = || std::iter::successors(Some(at + 1), |&i| Some(scan.skip(i)));
        let is_body =
            |i: &usize| scan.code(*i) == "{" && !matches!(scan.before(*i), "struct" | "interface");
        let Some(open) = on_level().take(MAX_DEPTH).find(is_body) else {
            return;
        };
        let end = scan.partner(open).unwrap_or(open);
        for i in (at + 1..open).take(MAX_HEAD) {
            let is_first = matches!(scan.before(i), "(" | ",");
            // `func(int)` has a type there, which hides nothing.
            if is_first && scan.is_word(i) && scan.code(i + 1) != "." {
                self.add(scan.code(i), end);
            }
        }
    }
}

/// `a :=`, `a, b :=`, `var a`, and `a` in `var ( ... )`
fn is_declared(scan: &Scan, i: usize) -> bool {
    if scan.before(i) == "var" {
        return true;
    }
    let is_in_list = || {
        let open = scan.outer(i).filter(|open| scan.before(*open) == "var");
        open.is_some() && scan.is_first(i)
    };
    let names = (i + 1..i + 2 * MAX_DEPTH).step_by(2);
    let after = names.take_while(|&i| scan.code(i) == ",").count();
    let sign = i + 1 + 2 * after;
    let is_new = scan.code(sign) == ":" && scan.code(sign + 1) == "=";
    is_new || is_in_list()
}

/// The end of the block around a name, or nothing for one of the package.
fn block_end(scan: &Scan, i: usize) -> Option<usize> {
    let around = std::iter::successors(scan.outer(i), |&i| scan.outer(i));
    let open = around.take(MAX_DEPTH).find(|&i| scan.code(i) == "{")?;
    scan.partner(open)
}

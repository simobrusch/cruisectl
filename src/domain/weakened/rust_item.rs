//! What stands behind the attributes of Rust.

use super::scan::Scan;

/// How many words can stand between the attributes and `fn`.
const MAX_BEFORE_NAME: usize = 12;
/// How many parts the head of a function can have.
const MAX_HEAD: usize = 200;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum What {
    Function,
    Module,
    /// A call such as `proptest! { ... }`.
    Macro,
    /// `macro_rules! name { ... }`
    Rules,
    Other,
}

pub(super) struct Item<'a> {
    pub what: What,
    pub name: &'a str,
    /// The token of `fn` or `mod`, or else the first one.
    pub start: usize,
    pub first: usize,
}

impl<'a> Item<'a> {
    pub(super) fn at(scan: &Scan<'a>, first: usize) -> Self {
        let other = Self {
            what: What::Other,
            name: "",
            start: first,
            first,
        };
        let mut i = first;
        for _ in 0..MAX_BEFORE_NAME {
            let what = match scan.code(i) {
                "fn" => What::Function,
                "mod" => What::Module,
                "pub" | "async" | "const" | "unsafe" | "extern" | "default" => {
                    i += 1;
                    if scan.code(i) == "(" {
                        i = scan.skip(i);
                    }
                    continue;
                }
                _ if scan.is_text(i) => {
                    i += 1;
                    continue;
                }
                _ if scan.code(i + 1) == "!" && scan.is_word(i) => {
                    return Self::of_macro(scan, i, first);
                }
                _ => return other,
            };
            return if scan.is_word(i + 1) {
                Self {
                    what,
                    name: scan.code(i + 1),
                    start: i,
                    first,
                }
            } else {
                other
            };
        }
        other
    }

    fn of_macro(scan: &Scan<'a>, start: usize, first: usize) -> Self {
        let is_definition = scan.code(start) == "macro_rules";
        Self {
            what: if is_definition {
                What::Rules
            } else {
                What::Macro
            },
            name: scan.code(if is_definition { start + 2 } else { start }),
            start,
            first,
        }
    }

    /// The code between the brackets of a function, a module or a macro.
    pub(super) fn body(&self, scan: &Scan) -> Option<(usize, usize)> {
        let mut i = self.start + 2;
        let is_open = |i: &usize| matches!(scan.code(*i), "{" | "(" | "[");
        match self.what {
            What::Module => return (scan.code(i) == "{").then(|| scan.inside(i)),
            What::Rules => return Some(i + 1).filter(is_open).map(|i| scan.inside(i)),
            What::Macro => return Some(i).filter(is_open).map(|i| scan.inside(i)),
            _ => {}
        }
        for _ in 0..MAX_HEAD {
            match scan.code(i) {
                "{" => return Some(scan.inside(i)),
                ";" | "}" | ")" | "#" => return None,
                "" if !scan.is_text(i) => return None,
                _ => i = scan.skip(i),
            }
        }
        None
    }
}

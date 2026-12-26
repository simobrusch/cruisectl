//! Which names of a file surely are the checks they are called like. A file can give any
//! of them another meaning, and then none of its checks with this name counts.
//!
//! Everywhere a name stands, it has to have one of a few plain forms: where it comes from,
//! and where it is used. Any other place could change what it means.
//!
//! What only another file says isn't seen here: macros that `use cards::*` or
//! `#[macro_use]` bring along, a class of the same package that is called `Assert`, and
//! methods that a class of Java has from its base class.

mod go;
mod java;
mod python;
mod rust;
mod script;

pub(super) use go::Packages;
pub(super) use java::Classes;
pub(super) use python::Modules;
pub(super) use rust::Macros;
pub(super) use script::Globals;

use super::super::scan::{Scan, Tongue};

pub(super) enum Known<'a> {
    Rust(Macros<'a>),
    Script(Globals),
    Python(Modules<'a>),
    Go(Packages),
    Java(Classes<'a>),
}

impl<'a> Known<'a> {
    pub(super) fn of(scan: &Scan<'a>) -> Self {
        match scan.tongue() {
            Tongue::Rust => Self::Rust(Macros::of(scan)),
            Tongue::Script => Self::Script(Globals::of(scan)),
            Tongue::Python => Self::Python(Modules::of(scan)),
            Tongue::Go => Self::Go(Packages::of(scan)),
            Tongue::Java => Self::Java(Classes::of(scan)),
        }
    }
}

/// Whether a name gets a value here: `name = 1`, but not `name == 1`.
fn is_set(scan: &Scan, i: usize) -> bool {
    scan.code(i + 1) == "=" && scan.code(i + 2) != "="
}

/// Whether this name is one of the things that a call is given: `pay(name, 1)`.
pub(super) fn is_argument(scan: &Scan, i: usize) -> bool {
    let Some(open) = scan.outer(i).filter(|open| scan.code(*open) == "(") else {
        return false;
    };
    let is_whole = matches!(scan.before(i), "(" | ",") && matches!(scan.code(i + 1), "," | ")");
    let is_call = open.checked_sub(1).is_some_and(|name| scan.is_word(name));
    is_whole && is_call && !matches!(scan.before(open), "as" | "for" | "func" | "lambda")
}

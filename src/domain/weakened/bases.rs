//! The base classes of a class in Python, which may give it their tests.

use std::collections::HashMap;

use super::scan::Scan;

/// Whether a class has tests, of its own or from a base class.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Inherits {
    Nothing,
    /// A base class is in another file.
    Unknown,
    Tests,
}

/// What the base classes have. `gives` are the classes of this file.
pub(super) fn inherits(scan: &Scan, open: usize, gives: &HashMap<&str, Inherits>) -> Inherits {
    if scan.code(open) != "(" {
        return Inherits::Nothing;
    }
    let (from, to) = scan.inside(open);
    let has = |(from, to): (usize, usize)| match scan.code(from) {
        // `metaclass=Meta`
        _ if scan.code(from + 1) == "=" => Inherits::Nothing,
        "object" if from + 1 == to => Inherits::Nothing,
        name if from + 1 == to => gives.get(name).copied().unwrap_or(Inherits::Unknown),
        _ => Inherits::Unknown,
    };
    let all = scan.parts(from, to).into_iter().map(has);
    all.max().unwrap_or(Inherits::Nothing)
}

//! The modules of Python.

use std::collections::{HashMap, HashSet};

use super::super::super::scan::{Scan, without_quotes};
use super::{is_argument, is_set};

/// The checks of `unittest`, behind `self.`.
const OF_UNITTEST: [&str; 31] = [
    "assertAlmostEqual",
    "assertCountEqual",
    "assertDictEqual",
    "assertEqual",
    "assertFalse",
    "assertGreater",
    "assertGreaterEqual",
    "assertIn",
    "assertIs",
    "assertIsInstance",
    "assertIsNone",
    "assertIsNot",
    "assertIsNotNone",
    "assertLess",
    "assertLessEqual",
    "assertListEqual",
    "assertMultiLineEqual",
    "assertNotAlmostEqual",
    "assertNotEqual",
    "assertNotIn",
    "assertNotIsInstance",
    "assertNotRegex",
    "assertRaises",
    "assertRaisesRegex",
    "assertRegex",
    "assertSequenceEqual",
    "assertSetEqual",
    "assertTrue",
    "assertTupleEqual",
    "assertWarns",
    "fail",
];
/// The classes that have them.
const CASES: [&str; 5] = [
    "IsolatedAsyncioTestCase",
    "LiveServerTestCase",
    "SimpleTestCase",
    "TestCase",
    "TransactionTestCase",
];

/// What a name stands for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Thing {
    Pytest,
    Unittest,
    Case,
    Other,
}

/// The statement around a token.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Around {
    /// `import cards as c`
    Import,
    /// `from cards import visa as v`, with the first token behind `from` and whether the
    /// names have begun.
    From(usize, bool),
    Else,
}

pub(in super::super) struct Modules<'a> {
    things: HashMap<&'a str, Thing>,
    /// Checks that can be another one in this file, and `self` if it can be.
    others: HashSet<&'a str>,
}

impl<'a> Modules<'a> {
    pub(super) fn of(scan: &Scan<'a>) -> Self {
        let mut modules = Self {
            things: HashMap::new(),
            others: HashSet::new(),
        };
        let around = statements(scan);
        for (i, around) in around.iter().enumerate() {
            if let Some((name, thing)) = import(scan, i, *around) {
                let things = modules.things.entry(name).or_insert(thing);
                if *things != thing {
                    *things = Thing::Other;
                }
            }
        }
        for (i, around) in around.iter().enumerate() {
            let word = scan.code(i);
            if scan.is_text(i) {
                // `setattr(self, "assertEqual", print)`
                let text = without_quotes(scan.text(i));
                if OF_UNITTEST.contains(&text) {
                    modules.others.insert(text);
                }
            } else if OF_UNITTEST.contains(&word) {
                if scan.before(i) != "." || scan.code(i + 1) != "(" {
                    modules.others.insert(word);
                }
            } else if *around == Around::Else && scan.before(i) != "." {
                let is_known = word == "self" || modules.things.contains_key(word);
                if is_known && !is_read(scan, i) {
                    modules.others.insert(word);
                }
            }
        }
        modules
    }

    fn is(&self, name: &str, thing: Thing) -> bool {
        self.things.get(name) == Some(&thing) && !self.others.contains(name)
    }

    /// Whether this name surely stands for Pytest.
    pub(in super::super) fn is_pytest(&self, name: &str) -> bool {
        self.is(name, Thing::Pytest)
    }

    /// Whether `self` surely has this check in a class of `unittest`.
    pub(in super::super) fn has_check(&self, name: &str) -> bool {
        OF_UNITTEST.contains(&name) && !self.others.contains(name) && !self.others.contains("self")
    }

    /// Whether the only base of a class is one of `unittest`. Another one could have its
    /// own checks.
    pub(in super::super) fn is_case(&self, scan: &Scan, class: usize) -> bool {
        let (from, to) = scan.inside(class + 2);
        let name = scan.code(from);
        match to - from {
            1 => self.is(name, Thing::Case),
            3 => {
                self.is(name, Thing::Unittest)
                    && scan.code(from + 1) == "."
                    && CASES.contains(&scan.code(from + 2))
            }
            _ => false,
        }
    }
}

/// The statement around each token.
fn statements(scan: &Scan) -> Vec<Around> {
    let mut around = Around::Else;
    let all = (0..scan.tokens.len()).map(|i| {
        let is_start = scan.outer(i).is_none()
            && (scan.is_first(i) || matches!(scan.before(i), ";" | ":"))
            && !matches!(scan.code(i), ")" | "]" | "}");
        around = match (scan.code(i), around) {
            ("import", _) if is_start => Around::Import,
            ("from", _) if is_start => Around::From(i + 1, false),
            ("import", Around::From(from, false)) => Around::From(from, true),
            _ if is_start => Around::Else,
            _ => around,
        };
        around
    });
    all.collect()
}

/// The name that an import gives to something at this token.
fn import<'a>(scan: &Scan<'a>, i: usize, around: Around) -> Option<(&'a str, Thing)> {
    let is_name = scan.is_word(i)
        && matches!(scan.before(i), "import" | "," | "(" | "as")
        && scan.code(i + 1) != "as";
    // `import cards as c`
    let at = if scan.before(i) == "as" {
        i.checked_sub(2)?
    } else {
        i
    };
    let is_whole = matches!(scan.before(at), "import" | "," | "(");
    let name = scan.code(at);
    let thing = match (around, name) {
        (Around::Import, "pytest") if is_whole => Thing::Pytest,
        (Around::Import, "unittest") if is_whole => Thing::Unittest,
        (Around::From(from, true), _) if is_whole && CASES.contains(&name) => {
            let words = [0, 1, 2].map(|next| scan.code(from + next));
            match words {
                ["unittest", "import", _] | ["django", ".", "test"] => Thing::Case,
                _ => Thing::Other,
            }
        }
        (Around::Else | Around::From(_, false), _) => return None,
        _ => Thing::Other,
    };
    is_name.then(|| (scan.code(i), thing))
}

/// Whether a name is only used here, and keeps its value.
fn is_read(scan: &Scan, i: usize) -> bool {
    if scan.code(i + 1) == "." {
        return !is_set(scan, i + 2);
    }
    // `class Cards(TestCase):`, but not `setattr(pytest, "fail", print)`
    let is_base = || {
        let open = scan.outer(i).filter(|open| *open > 1);
        open.is_some_and(|open| scan.code(open - 2) == "class")
    };
    // `Card(owner=self)`
    let is_named = scan.before(i) == "=" && matches!(scan.code(i + 1), "," | ")");
    let is_given = is_argument(scan, i) && (scan.code(i) == "self" || is_base());
    is_given || is_named || scan.before(i) == "return"
}

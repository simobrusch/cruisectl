//! The classes of Java.

use std::collections::HashSet;

use super::super::super::scan::Scan;

/// The checks of `JUnit` and `TestNG`.
const OF_JUNIT: [&str; 16] = [
    "assertArrayEquals",
    "assertEquals",
    "assertFalse",
    "assertInstanceOf",
    "assertIterableEquals",
    "assertLinesMatch",
    "assertNotEquals",
    "assertNotNull",
    "assertNotSame",
    "assertNull",
    "assertSame",
    "assertThrows",
    "assertThrowsExactly",
    "assertTrue",
    "expectThrows",
    "fail",
];
const OF_ASSERTJ: [&str; 2] = ["assertThat", "fail"];
/// The classes that have them.
const CLASSES: [(&str, &[&str]); 6] = [
    ("junit.framework.Assert", &OF_JUNIT),
    ("junit.framework.TestCase", &OF_JUNIT),
    ("org.assertj.core.api.Assertions", &OF_ASSERTJ),
    ("org.junit.Assert", &OF_JUNIT),
    ("org.junit.jupiter.api.Assertions", &OF_JUNIT),
    ("org.testng.Assert", &OF_JUNIT),
];
/// Packages whose other names hide none of these checks.
const PACKAGES: [&str; 5] = [
    "junit.framework.",
    "org.assertj.",
    "org.hamcrest.",
    "org.junit.",
    "org.testng.",
];

pub(in super::super) struct Classes<'a> {
    /// The checks that can be called by their name alone.
    checks: HashSet<&'a str>,
    /// The classes that are imported, with their checks.
    imported: Vec<(&'static str, &'static [&'static str])>,
    /// Names that can stand for something else in this file.
    others: HashSet<&'a str>,
}

impl<'a> Classes<'a> {
    pub(super) fn of(scan: &Scan<'a>) -> Self {
        let mut all = Self {
            checks: HashSet::new(),
            imported: Vec::new(),
            others: HashSet::new(),
        };
        let mut is_old = false;
        let mut end = 0;
        for i in 0..scan.tokens.len() {
            let word = scan.code(i);
            if word == "import" && scan.is_first(i) {
                end = all.import(scan, i + 1);
            }
            is_old |= word == "TestCase" && scan.before(i) == "extends";
            if i >= end && is_new(scan, i) {
                all.others.insert(word);
            }
        }
        if is_old && all.has_class("TestCase") {
            all.checks.extend(OF_JUNIT);
        }
        all
    }

    /// Reads what follows an `import`, and says where that ends.
    fn import(&mut self, scan: &Scan<'a>, from: usize) -> usize {
        let is_static = scan.code(from) == "static";
        let from = from + usize::from(is_static);
        let mut end = from;
        while !matches!(scan.code(end), ";" | "") {
            end += 1;
        }
        let path = scan.slice(from, end);
        let last = scan.before(end);
        let owner = path.strip_suffix(last).unwrap_or_default();
        let is_harmless = PACKAGES.iter().any(|it| path.starts_with(it));
        let of_class = CLASSES
            .iter()
            .find(|(class, _)| is_static && owner.strip_suffix('.') == Some(class));
        match (is_static, last) {
            (true, "*") => match of_class {
                Some((_, checks)) => self.checks.extend(checks.iter()),
                None if !is_harmless => self.others.extend(OF_JUNIT.iter().chain(&OF_ASSERTJ)),
                None => {}
            },
            (true, _) => match of_class {
                Some((_, checks)) if checks.contains(&last) => {
                    self.checks.insert(last);
                }
                _ => {
                    self.others.insert(last);
                }
            },
            (false, _) => {
                let given = CLASSES.iter().filter_map(|(class, checks)| {
                    let (package, name) = class.rsplit_once('.')?;
                    let is_given =
                        *class == path || last == "*" && owner.strip_suffix('.') == Some(package);
                    is_given.then_some((name, *checks))
                });
                let before = self.imported.len();
                self.imported.extend(given);
                // `import cards.*` hides no name that is imported by itself.
                if self.imported.len() == before && last != "*" && !is_harmless {
                    self.others.insert(last);
                }
            }
        }
        end
    }

    fn has_class(&self, name: &str) -> bool {
        self.imported.iter().any(|(it, _)| *it == name) && !self.others.contains(name)
    }

    /// Whether the file gives this name another meaning.
    pub(in super::super) fn is_other(&self, name: &str) -> bool {
        self.others.contains(name)
    }

    /// `assertEquals`, and `Assert.assertEquals` with its owner.
    pub(in super::super) fn has_check(&self, owner: Option<&str>, name: &str) -> bool {
        let Some(owner) = owner else {
            return self.checks.contains(name) && !self.others.contains(name);
        };
        let mut classes = self.imported.iter();
        self.has_class(owner) && classes.any(|(it, checks)| *it == owner && checks.contains(&name))
    }
}

/// Whether the file itself gives a name to something here.
fn is_new(scan: &Scan, i: usize) -> bool {
    if !scan.is_word(i) || scan.before(i) == "." {
        return false;
    }
    let before = scan.before(i);
    if matches!(scan.code(i), "Assert" | "Assertions") {
        return scan.code(i + 1) != ".";
    }
    let is_type = matches!(before, "class" | "enum" | "interface" | "record");
    // `void assertEquals(int a, int b) {`, but not `return assertEquals(a, b)`
    let is_method = scan.code(i + 1) == "("
        && !matches!(before, "return" | "else" | "new" | "do" | "yield")
        && i > 1
        && (scan.is_word(i - 1) || before == "]" || before == ">" && scan.code(i - 2) != "-");
    is_type || is_method
}

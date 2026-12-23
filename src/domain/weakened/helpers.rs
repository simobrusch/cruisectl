//! Functions that check something for a test.

use std::collections::HashSet;

use super::body::number;
use super::checks::Check;
use super::scan::{Scan, Tongue};

/// How names of functions start that check something.
const STARTS: [&str; 8] = [
    "assert", "check", "ensure", "expect", "require", "should", "validate", "verify",
];

/// The names of the functions in a file, each as a number.
#[derive(Debug, Default)]
pub(super) struct Helpers {
    pub defined: HashSet<u32>,
    /// Those with an assertion.
    pub checking: HashSet<u32>,
}

impl Helpers {
    /// `loose` are the assertions outside of tests, in the order of the file.
    /// Each gets the name of the function around it.
    pub(super) fn of(scan: &Scan, loose: &mut [Check]) -> Self {
        let mut helpers = Self::default();
        let mut last = None;
        let mut loose = loose.iter_mut().peekable();
        for i in 0..scan.tokens.len() {
            if let Some(name) = defined(scan, i) {
                let name = number(name);
                helpers.defined.insert(name);
                last = Some(name);
            }
            if let Some(check) = loose.next_if(|check| check.at == i) {
                check.home = last;
                helpers.checking.extend(last);
            }
        }
        helpers
    }
}

/// The name of the function that starts here.
fn defined<'a>(scan: &Scan<'a>, i: usize) -> Option<&'a str> {
    let at = match (scan.tongue(), scan.code(i)) {
        // `func (s *Suite) check()`
        (Tongue::Go, "func") if scan.code(i + 1) == "(" => scan.skip(i + 1),
        (Tongue::Rust, "fn")
        | (Tongue::Python, "def")
        | (Tongue::Script, "function")
        | (Tongue::Go, "func") => i + 1,
        (Tongue::Script, "const" | "let" | "var") => {
            let is_function = matches!(scan.code(i + 3), "(" | "async" | "function");
            return (scan.code(i + 2) == "=" && is_function).then(|| scan.code(i + 1));
        }
        (Tongue::Java, _) => {
            let is_head = scan.is_word(i)
                && scan.code(i + 1) == "("
                && (scan.is_word(i.saturating_sub(1)) || matches!(scan.before(i), ">" | "]"))
                && !matches!(scan.before(i), "new" | "return" | "else" | "throw");
            let end = scan.skip(i + 1);
            let is_method = is_head && matches!(scan.code(end), "{" | "throws");
            return is_method.then(|| scan.code(i));
        }
        _ => return None,
    };
    scan.is_word(at).then(|| scan.code(at))
}

/// Whether the function that is called here says by its name that it checks
/// something: `checkSum(...)`, but not `checkout(...)`.
pub(super) fn sounds_like_check(scan: &Scan, i: usize) -> bool {
    if !scan.is_word(i) || !matches!(scan.code(i + 1), "(" | "!") {
        return false;
    }
    let name = scan.code(i).trim_start_matches('_');
    let ends = |rest: &str| rest.starts_with(|c: char| c == '_' || c.is_uppercase());
    STARTS.iter().any(|start| {
        name.get(..start.len())
            .is_some_and(|it| it.eq_ignore_ascii_case(start))
            && ends(&name[start.len()..])
    })
}

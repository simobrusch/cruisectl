//! What decorators and marks of Python say about a test.

use super::super::python_skip::{Names, has_no_cases};
use super::super::scan::{Scan, without_quotes};
use super::runs::{MAX_SKIPS, Range, Runs, TOO_MANY, condition, on_level};

/// How often a name can stand for another one.
const MAX_NAMES: usize = 4;

/// Decorators that neither skip a test nor give it another name, by one of their
/// words.
const HARMLESS: [&str; 20] = [
    "activate",
    "assume",
    "asyncio",
    "django_db",
    "example",
    "filterwarnings",
    "flaky",
    "freeze_time",
    "gen_test",
    "given",
    "modify_settings",
    "note",
    "override_settings",
    "patch",
    "reproduce_failure",
    "requests_mock",
    "retry",
    "seed",
    "settings",
    "usefixtures",
];

/// Whatever isn't known could also give the test another name.
pub(super) const ALIAS: Runs = Runs::Unknown("it has a decorator that isn't known here");
const NO_CONDITION: Runs = Runs::Unknown("its condition can't be read");
const OTHER_MARKS: Runs = Runs::Unknown("the marks of all its tests can't be read");

pub(super) struct Marks<'a, 'b> {
    pub scan: &'a Scan<'a>,
    /// Other names for the functions that skip.
    pub skips: &'b Names<'a>,
}

impl Marks<'_, '_> {
    /// Whether a test with this decorator or mark runs.
    pub(super) fn runs(&self, (from, to): Range, depth: usize) -> Runs {
        let scan = self.scan;
        let mut words = Vec::new();
        let mut i = from;
        while scan.is_word(i) && i < to {
            words.push(i);
            i += if scan.code(i + 1) == "." { 2 } else { 1 };
            if scan.before(i) != "." {
                break;
            }
        }
        let has_args = scan.code(i) == "(" && scan.skip(i) == to;
        let Some(&last) = words.last().filter(|_| i == to || has_args) else {
            return ALIAS;
        };
        let is_mark = words.iter().any(|&i| scan.code(i) == "mark");
        let word = self.skips.get(scan.code(last)).copied();
        let word = word.unwrap_or(scan.code(last));
        let args = || {
            let (from, to) = if has_args { scan.inside(i) } else { (i, i) };
            scan.parts(from, to)
        };
        match word {
            "skip" | "expectedFailure" => Runs::Never,
            "skipif" | "skipIf" => self.first(&args()).map_or(NO_CONDITION, Runs::not),
            // Without a condition, it fails or passes as it likes.
            "xfail" => self.first(&args()).map_or(Runs::Never, Runs::not),
            "skipUnless" => self.first(&args()).unwrap_or(NO_CONDITION),
            "parametrize" if has_no_cases(scan, last) => Runs::Never,
            _ if is_mark || words.iter().any(|&i| HARMLESS.contains(&scan.code(i))) => Runs::Always,
            _ if words.len() == 1 && !has_args && depth < MAX_NAMES => {
                let value = self.value(scan.code(last));
                value.map_or(ALIAS, |value| self.runs(value, depth + 1))
            }
            _ => ALIAS,
        }
    }

    /// What follows `later =` at the start of a line, if there is only one.
    fn value(&self, name: &str) -> Option<Range> {
        let scan = self.scan;
        let is_it =
            |i: &usize| scan.is_first(*i) && scan.code(*i) == name && scan.code(i + 1) == "=";
        let mut all = (0..scan.tokens.len()).filter(is_it);
        let at = all.next().filter(|_| all.next().is_none())?;
        let mut rest = on_level(scan, (at + 2, scan.tokens.len())).skip(1);
        let end = rest.find(|&i| scan.is_first(i));
        Some((at + 2, end.unwrap_or(scan.tokens.len())))
    }

    /// The condition among the arguments: the first one, or the one with this name.
    fn first(&self, args: &[Range]) -> Option<Runs> {
        let scan = self.scan;
        let is_named = |(from, to): &Range| {
            let is_sign = scan.code(from + 1) == "=" && scan.code(from + 2) != "=";
            scan.is_word(*from) && is_sign && from + 2 < *to
        };
        if args.iter().any(|(from, _)| scan.code(*from) == "*") {
            return Some(NO_CONDITION);
        }
        let named = args.iter().filter(|it| is_named(it));
        let mut named = named.filter(|(from, _)| scan.code(*from) == "condition");
        let named = named.next().map(|(from, to)| (from + 2, *to));
        let first = args.first().filter(|it| !is_named(it)).copied();
        named.or(first).map(|asked| self.asked(asked))
    }

    /// The condition of a mark. Pytest runs one that is a text.
    fn asked(&self, (from, to): Range) -> Runs {
        if from + 1 != to || !self.scan.is_text(from) {
            return self.condition((from, to));
        }
        match without_quotes(self.scan.text(from)) {
            "True" | "1" => Runs::Always,
            "False" | "0" => Runs::Never,
            _ => Runs::Sometimes,
        }
    }

    /// The value of a condition.
    pub(super) fn condition(&self, (from, to): Range) -> Runs {
        let scan = self.scan;
        if scan.code(from) == "not" {
            return self.condition((from + 1, to)).not();
        }
        let signs = [from + 1, from + 2].map(|i| scan.code(i));
        let names = [from, from + 3];
        let is_main = names.iter().any(|i| scan.code(*i) == "__name__")
            && names
                .iter()
                .any(|i| without_quotes(scan.text(*i)) == "__main__");
        match signs {
            // `if []:`
            _ if matches!(scan.code(from), "[" | "{") && scan.skip(from) == to => NO_CONDITION,
            ["=", "="] if is_main && from + 4 == to => Runs::Never,
            [".", "TYPE_CHECKING"] if from + 3 == to => Runs::Never,
            _ => condition(scan, (from, to)),
        }
    }

    /// `pytestmark = [...]` and `__test__ = False`
    pub(super) fn setting(&self, (from, to): Range) -> Runs {
        let scan = self.scan;
        if scan.code(from + 1) != "=" {
            return OTHER_MARKS;
        }
        let value = (from + 2, to);
        if scan.code(from) == "__test__" {
            return match scan.code(value.0) {
                _ if value.0 + 1 != to => OTHER_MARKS,
                "True" => Runs::Always,
                "False" => Runs::Never,
                _ => OTHER_MARKS,
            };
        }
        let marks = if scan.code(value.0) == "[" && scan.skip(value.0) == to {
            let (from, to) = scan.inside(value.0);
            scan.parts(from, to)
        } else {
            vec![value]
        };
        if marks.len() > MAX_SKIPS {
            return TOO_MANY;
        }
        Runs::all(marks.into_iter().map(|mark| self.runs(mark, 0)))
    }
}

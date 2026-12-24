//! Finds the names of the tests that passed in what a test program writes.

use std::collections::HashSet;

use super::words::name;

/// More names than that help nobody.
const MOST: usize = 10_000;

/// The names of tests in the output of one run.
#[derive(Default)]
pub(super) struct Names {
    passed: Vec<String>,
    failed: HashSet<String>,
}

impl Names {
    pub fn add(&mut self, line: &str) {
        match verdict(line) {
            Some((name, true)) if self.passed.len() < MOST => self.passed.push(name),
            Some((name, false)) if self.failed.len() < MOST => {
                self.failed.insert(name);
            }
            _ => {}
        }
    }

    /// Those that passed and never failed. None if more have failed than we can
    /// remember, since any of them could be among those.
    pub fn passed(mut self) -> Vec<String> {
        if self.failed.len() >= MOST {
            return Vec::new();
        }
        self.passed.retain(|name| !self.failed.contains(name));
        self.passed
    }
}

/// The test that this line is about, and whether it has passed. It knows Cargo,
/// nextest, pytest, Go, Gradle, Jest, Vitest, Mocha and TAP. Mocha numbers those
/// that failed, and that looks like any other list.
fn verdict(line: &str) -> Option<(String, bool)> {
    let line = without_codes(line);
    let line = line.trim();
    let (found, has_passed) = cargo(line)
        .or_else(|| nextest(line))
        .or_else(|| go(line))
        .or_else(|| word(line))
        .or_else(|| mark(line))
        .or_else(|| tap(line))?;
    let found = name(found);
    (!found.is_empty()).then_some((found, has_passed))
}

/// `test money::adds ... ok`
fn cargo(line: &str) -> Option<(&str, bool)> {
    let line = line.strip_prefix("test ")?;
    let passed = line.strip_suffix(" ... ok").map(|name| (name, true));
    passed.or_else(|| Some((line.strip_suffix(" ... FAILED")?, false)))
}

/// `PASS [   0.005s] (1/3) shop money::adds`, or `SIGSEGV [` and other words
fn nextest(line: &str) -> Option<(&str, bool)> {
    let (word, line) = line.split_once(' ')?;
    let has_passed = word == "PASS";
    let has_failed = ["FAIL", "ABORT", "TIMEOUT"].contains(&word) || word.starts_with("SIG");
    let (_, name) = line.trim_start().strip_prefix('[')?.split_once(']')?;
    let name = name.trim_start();
    let counted = name
        .strip_prefix('(')
        .and_then(|name| name.split_once(") "));
    let name = counted.map_or(name, |(_, name)| name);
    (has_passed || has_failed).then_some((name, has_passed))
}

/// `--- PASS: TestMoney/adds (0.00s)`
fn go(line: &str) -> Option<(&str, bool)> {
    let line = line.strip_prefix("--- ")?;
    let passed = line.strip_prefix("PASS: ").map(|rest| (rest, true));
    let (rest, has_passed) = passed.or_else(|| Some((line.strip_prefix("FAIL: ")?, false)))?;
    let (name, _) = rest.rsplit_once(" (")?;
    Some((name, has_passed))
}

/// `money.py::adds PASSED [ 50%]`, `PASSED money.py::adds` and
/// `MoneyTest > adds() PASSED`. The same with `FAILED`, which pytest follows with
/// the reason, and with `ERROR`.
fn word(line: &str) -> Option<(&str, bool)> {
    let mut words = [("PASSED", true), ("FAILED", false), ("ERROR", false)].into_iter();
    words.find_map(|(word, has_passed)| {
        if let Some(name) = line
            .strip_prefix(word)
            .and_then(|rest| rest.strip_prefix(' '))
        {
            let name = if has_passed {
                name
            } else {
                name.split(" - ").next().unwrap_or(name)
            };
            return name.contains("::").then_some((name, has_passed));
        }
        let (name, rest) = line.rsplit_once(word)?;
        let name = name.strip_suffix(' ')?;
        let rest = rest.trim_start();
        (rest.is_empty() || rest.starts_with('[')).then_some((name, has_passed))
    })
}

/// `✓ adds money (5 ms)`
fn mark(line: &str) -> Option<(&str, bool)> {
    let passed = line.strip_prefix(['✓', '✔']).map(|name| (name, true));
    let failed = || Some((line.strip_prefix(['✕', '✗', '×', '✖'])?, false));
    let (name, has_passed) = passed.or_else(failed)?;
    let name = name.trim();
    let in_brackets = name
        .strip_suffix(')')
        .and_then(|name| name.rsplit_once(" ("));
    let (short, time) = in_brackets
        .or_else(|| name.rsplit_once(' '))
        .unwrap_or((name, ""));
    let name = if is_duration(time) { short } else { name };
    Some((name, has_passed))
}

/// Such as `5ms` or `1.2 s`.
fn is_duration(text: &str) -> bool {
    let number = text.strip_suffix("ms").or_else(|| text.strip_suffix('s'));
    number.is_some_and(|number| number.trim().parse::<f64>().is_ok())
}

/// `ok 1 - adds money`, but none that was left out.
fn tap(line: &str) -> Option<(&str, bool)> {
    let failed = line.strip_prefix("not ");
    let line = failed.unwrap_or(line).strip_prefix("ok ")?;
    let (number, name) = line.split_once(" - ")?;
    let is_run = !name.contains(" # ");
    let has_number = number.parse::<u64>().is_ok();
    (is_run && has_number).then_some((name, failed.is_none()))
}

/// The text without the codes for colors, of which [`crate::clean`] would leave
/// the visible part.
pub(super) fn without_codes(text: &str) -> String {
    let mut parts = text.split("\u{1b}[");
    let mut plain = parts.next().unwrap_or_default().to_string();
    for part in parts {
        // The first letter ends a code.
        let end = part.find(|c: char| ('@'..='~').contains(&c));
        plain.push_str(end.map_or("", |end| &part[end + 1..]));
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_passed_tests_are_found() {
        for (line, name) in [
            ("test money::adds ... ok", "money::adds"),
            (
                "test money::adds - should panic ... ok",
                "money::adds - should panic",
            ),
            (
                "        PASS [   0.005s] shop money::adds",
                "shop money::adds",
            ),
            (
                "        PASS [   0.005s] (1/3) shop money::adds",
                "shop money::adds",
            ),
            (
                "tests/test_money.py::test_adds[a b] PASSED    [ 50%]",
                "tests/test_money.py::test_adds[a b]",
            ),
            (
                "PASSED tests/test_money.py::test_adds",
                "tests/test_money.py::test_adds",
            ),
            ("    --- PASS: TestMoney/adds (0.00s)", "TestMoney/adds"),
            ("  ✓ adds money (5 ms)", "adds money"),
            (
                " ✓ src/money.test.ts > adds money 5ms",
                "src/money.test.ts > adds money",
            ),
            ("  \u{1b}[32m✔\u{1b}[0m adds money", "adds money"),
            ("MoneyTest > adds() PASSED", "MoneyTest > adds()"),
            ("ok 1 - adds money", "adds money"),
        ] {
            assert_eq!(verdict(line), Some((name.into(), true)), "{line}");
        }
    }

    #[test]
    fn names_of_failed_tests_are_found() {
        for (line, name) in [
            ("test money::adds ... FAILED", "money::adds"),
            (
                "        FAIL [   0.005s] (1/3) shop money::adds",
                "shop money::adds",
            ),
            (
                "     SIGSEGV [   0.005s] shop money::adds",
                "shop money::adds",
            ),
            (
                "     TIMEOUT [   0.005s] shop money::adds",
                "shop money::adds",
            ),
            (
                "tests/test_money.py::adds FAILED [ 50%]",
                "tests/test_money.py::adds",
            ),
            (
                "tests/test_money.py::adds ERROR",
                "tests/test_money.py::adds",
            ),
            (
                "FAILED tests/test_money.py::adds - assert 1 == 2",
                "tests/test_money.py::adds",
            ),
            ("    --- FAIL: TestMoney/adds (0.00s)", "TestMoney/adds"),
            ("  ✕ adds money (5 ms)", "adds money"),
            (
                " × src/money.test.ts > adds money 5ms",
                "src/money.test.ts > adds money",
            ),
            ("MoneyTest > adds() FAILED", "MoneyTest > adds()"),
            ("not ok 1 - adds money", "adds money"),
        ] {
            assert_eq!(verdict(line), Some((name.into(), false)), "{line}");
        }
    }

    #[test]
    fn other_lines_have_no_name() {
        for line in [
            "",
            "test money::adds ... ignored",
            "test result: ok. 3 passed; 0 failed",
            "ok  \tshop/money\t0.003s",
            "ok 2 - adds money # SKIP no bank",
            "ok 3 - adds money # TODO later",
            "not ok 4 - adds money # TODO later",
            " PASSED",
            " FAILED",
            "PASS",
            "ok",
        ] {
            assert_eq!(verdict(line), None, "{line}");
        }
    }
}

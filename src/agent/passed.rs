//! Finds the names of the tests that passed in what a test program writes.

use super::words::name;

/// The test that this line says has passed. It knows Cargo, nextest, pytest,
/// Go, Gradle, Jest, Vitest, Mocha and TAP.
pub(super) fn passed(line: &str) -> Option<String> {
    let line = without_codes(line);
    let line = line.trim();
    let found = cargo(line)
        .or_else(|| nextest(line))
        .or_else(|| go(line))
        .or_else(|| word(line))
        .or_else(|| mark(line))
        .or_else(|| tap(line))?;
    let found = name(found);
    (!found.is_empty()).then_some(found)
}

/// `test money::adds ... ok`
fn cargo(line: &str) -> Option<&str> {
    line.strip_prefix("test ")?.strip_suffix(" ... ok")
}

/// `PASS [   0.005s] (1/3) shop money::adds`
fn nextest(line: &str) -> Option<&str> {
    let line = line.strip_prefix("PASS ")?.trim_start();
    let (_, name) = line.strip_prefix('[')?.split_once(']')?;
    let name = name.trim_start();
    let counted = name
        .strip_prefix('(')
        .and_then(|name| name.split_once(") "));
    Some(counted.map_or(name, |(_, name)| name))
}

/// `--- PASS: TestMoney/adds (0.00s)`
fn go(line: &str) -> Option<&str> {
    let (name, _) = line.strip_prefix("--- PASS: ")?.rsplit_once(" (")?;
    Some(name)
}

/// `money.py::adds PASSED [ 50%]`, `PASSED money.py::adds` and
/// `MoneyTest > adds() PASSED`
fn word(line: &str) -> Option<&str> {
    if let Some(name) = line.strip_prefix("PASSED ") {
        return name.contains("::").then_some(name);
    }
    let (name, rest) = line.rsplit_once(" PASSED")?;
    let rest = rest.trim_start();
    (rest.is_empty() || rest.starts_with('[')).then_some(name)
}

/// `✓ adds money (5 ms)`
fn mark(line: &str) -> Option<&str> {
    let name = line.strip_prefix(['✓', '✔'])?.trim();
    let in_brackets = name
        .strip_suffix(')')
        .and_then(|name| name.rsplit_once(" ("));
    let (short, time) = in_brackets
        .or_else(|| name.rsplit_once(' '))
        .unwrap_or((name, ""));
    Some(if is_duration(time) { short } else { name })
}

/// Such as `5ms` or `1.2 s`.
fn is_duration(text: &str) -> bool {
    let number = text.strip_suffix("ms").or_else(|| text.strip_suffix('s'));
    number.is_some_and(|number| number.trim().parse::<f64>().is_ok())
}

/// `ok 1 - adds money`, but none that was left out.
fn tap(line: &str) -> Option<&str> {
    let (number, name) = line.strip_prefix("ok ")?.split_once(" - ")?;
    let name_only = name.split(" # ").next().unwrap_or(name);
    let is_run = name_only.len() == name.len();
    (is_run && number.parse::<u64>().is_ok()).then_some(name)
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
            assert_eq!(passed(line).as_deref(), Some(name), "{line}");
        }
    }

    #[test]
    fn other_lines_have_no_name() {
        for line in [
            "",
            "test money::adds ... FAILED",
            "test money::adds ... ignored",
            "test result: ok. 3 passed; 0 failed",
            "        FAIL [   0.005s] shop money::adds",
            "tests/test_money.py::test_adds FAILED [ 50%]",
            "--- FAIL: TestMoney (0.00s)",
            "  ✕ adds money (5 ms)",
            "not ok 1 - adds money",
            "ok  \tshop/money\t0.003s",
            "ok 2 - adds money # SKIP no bank",
            "ok 3 - adds money # TODO later",
            " PASSED",
            "PASS",
            "ok",
        ] {
            assert_eq!(passed(line), None, "{line}");
        }
    }
}

//! What weakens checks in JavaScript and TypeScript.

use super::WeakKind;
use super::aliases::Aliases;
use super::call::Call;
use super::collector::{Collector, WHOLE};
use super::comments::{Marker, Reach, Rules, lines, marks_in};
use super::reading::{Language, Mark, Place, Reading, extension, file_name, folders};
use super::scan::{Comment, Lost, Scan, Tongue};
use super::unreached::unreached;

pub(super) struct Script;

const ENDINGS: [&str; 8] = ["js", "jsx", "ts", "tsx", "mjs", "cjs", "mts", "cts"];

const MARKERS: [Marker; 24] = [
    lint(
        "eslint-disable-next-line",
        "eslint",
        Reach::Line,
        Rules::List,
    ),
    lint("eslint-disable-line", "eslint", Reach::Line, Rules::List),
    lint("eslint-disable", "eslint", Reach::Rest, Rules::List),
    lint(
        "oxlint-disable-next-line",
        "eslint",
        Reach::Line,
        Rules::List,
    ),
    lint("oxlint-disable-line", "eslint", Reach::Line, Rules::List),
    lint("oxlint-disable", "eslint", Reach::Rest, Rules::List),
    lint("eslint-enable", "eslint", Reach::End, Rules::List),
    lint("oxlint-enable", "eslint", Reach::End, Rules::List),
    lint("deno-lint-ignore-file", "deno", Reach::File, Rules::Words),
    lint("deno-lint-ignore", "deno", Reach::Line, Rules::Words),
    lint("@ts-ignore", "typescript", Reach::Line, Rules::None),
    lint("@ts-expect-error", "typescript", Reach::Line, Rules::None),
    lint("@ts-nocheck", "typescript", Reach::File, Rules::None),
    lint("biome-ignore-all", "biome", Reach::File, Rules::Word),
    lint("biome-ignore-start", "biome", Reach::Rest, Rules::Word),
    lint("biome-ignore-end", "biome", Reach::End, Rules::Word),
    lint("biome-ignore", "biome", Reach::Line, Rules::Word),
    lint(
        "tslint:disable-next-line",
        "tslint",
        Reach::Line,
        Rules::Marked,
    ),
    lint("tslint:disable-line", "tslint", Reach::Line, Rules::Marked),
    lint("tslint:enable", "tslint", Reach::End, Rules::Marked),
    lint("tslint:disable", "tslint", Reach::Rest, Rules::Marked),
    coverage("istanbul ignore"),
    coverage("v8 ignore"),
    coverage("c8 ignore"),
];

const fn lint(start: &'static str, tool: &'static str, reach: Reach, rules: Rules) -> Marker {
    Marker {
        start,
        kind: WeakKind::LintOff,
        tool,
        reach,
        rules,
    }
}

const fn coverage(start: &'static str) -> Marker {
    Marker {
        start,
        kind: WeakKind::CoverageOut,
        tool: "coverage",
        reach: Reach::Line,
        rules: Rules::Word,
    }
}

impl Language for Script {
    fn tongue(&self) -> Tongue {
        Tongue::Script
    }

    fn reads(&self, path: &str) -> bool {
        ENDINGS.contains(&extension(path))
    }

    fn place(&self, path: &str) -> Place {
        let name = file_name(path);
        let names = [".test.", ".spec.", ".cy.", ".e2e.", "_test.", "-test."];
        let test_folders = ["test", "tests", "spec", "specs", "e2e", "cypress"];
        if names.iter().any(|part| name.contains(part))
            || name.starts_with("test.")
            || folders(path).any(|part| part == "__tests__")
        {
            Place::TestName
        } else if folders(path).any(|part| test_folders.contains(&part)) {
            Place::TestFolder
        } else {
            Place::Elsewhere
        }
    }

    fn read(&self, scan: &Scan, path: &str) -> Result<Reading, Lost> {
        let mut found = Collector::new(scan, is_assertion);
        let name = file_name(path);
        let is_of_types = [".test-d.", ".spec-d.", ".tst."]
            .iter()
            .any(|part| name.contains(part))
            || folders(path).any(|part| part == "test-d");
        for comment in &scan.comments {
            for (line, piece) in lines(scan.source, comment) {
                // In a test of types, this is how something is expected to fail.
                if is_of_types && piece.starts_with("@ts-expect-error") {
                    continue;
                }
                marks_in(&mut found, piece, &MARKERS, comment, line);
            }
            for mark in settings(scan, comment) {
                found.mark(mark);
            }
        }
        unreached(&mut found, scan);
        let aliases = Aliases::of(scan);
        let calls = || (0..scan.tokens.len()).filter_map(|i| Call::at(scan, i, &aliases));
        let is_of_tests = self.place(path) != Place::Elsewhere
            || aliases.has_library
            || calls().any(|call| call.shows_tests(scan));
        if is_of_tests {
            if let Some(lost) = scan.unbalanced {
                return Err(lost);
            }
            for call in calls() {
                if !found.has_time() {
                    break;
                }
                call.judge(&mut found, scan)?;
            }
        }
        found.finish()
    }
}

/// `/* eslint no-alert: "off" */`, also over several lines.
fn settings(scan: &Scan, comment: &Comment) -> Vec<Mark> {
    let text = &scan.source[comment.start..comment.end];
    let frame = |c: char| c.is_whitespace() || matches!(c, '/' | '*');
    let list = text
        .strip_prefix("/*")
        .and_then(|text| text.trim_start_matches(frame).strip_prefix("eslint"))
        .filter(|list| list.starts_with(char::is_whitespace));
    let Some(list) = list else {
        return Vec::new();
    };
    let is_off = |value: &str| {
        let value = value.trim_start_matches(|c: char| c.is_whitespace() || "[\"'".contains(c));
        value.starts_with("off") || value.starts_with('0')
    };
    let around = |c: char| frame(c) || matches!(c, '"' | '\'');
    let off: Vec<_> = list
        .split(',')
        .filter_map(|part| part.split_once(':'))
        .filter(|(_, value)| is_off(value))
        .map(|(rule, _)| rule.trim_matches(around))
        .collect();
    if off.is_empty() {
        return Vec::new();
    }
    Mark::new(WeakKind::LintOff, "eslint", comment.line, text)
        .with_range(Some(WHOLE))
        .for_each(&off)
}

/// Words behind `expect.` that only describe a value.
const VALUES: [&str; 9] = [
    "any",
    "anything",
    "arrayContaining",
    "closeTo",
    "extend",
    "not",
    "objectContaining",
    "stringContaining",
    "stringMatching",
];

pub(super) fn is_assertion(scan: &Scan, i: usize) -> bool {
    match (scan.code(i), scan.code(i + 1)) {
        ("expect", ".") => !VALUES.contains(&scan.code(i + 2)),
        ("expect" | "assert", "(") | ("assert", ".") => true,
        _ => false,
    }
}

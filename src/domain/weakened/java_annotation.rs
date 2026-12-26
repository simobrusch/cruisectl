//! The annotations of Java.

use super::WeakKind;
use super::reading::{Effect, Mark};
use super::scan::Scan;

const TESTS: [&str; 6] = [
    "Test",
    "ParameterizedTest",
    "RepeatedTest",
    "TestFactory",
    "TestTemplate",
    "Property",
];

pub(super) struct Annotation<'a> {
    pub name: &'a str,
    pub span: (usize, usize),
    pub args: Option<(usize, usize)>,
}

impl<'a> Annotation<'a> {
    pub(super) fn at(scan: &Scan<'a>, i: usize) -> Option<Self> {
        if scan.code(i) != "@" || !scan.is_word(i + 1) || scan.code(i + 1) == "interface" {
            return None;
        }
        let mut last = i + 1;
        while scan.code(last + 1) == "." && scan.is_word(last + 2) {
            last += 2;
        }
        let args = (scan.code(last + 1) == "(").then(|| scan.inside(last + 1));
        let end = args.map_or(last + 1, |(_, end)| end + 1);
        Some(Self {
            name: scan.code(last),
            span: (i, end),
            args,
        })
    }

    fn mark(&self, scan: &Scan, kind: WeakKind, tool: &'static str) -> Mark {
        let (from, to) = self.span;
        Mark::new(kind, tool, scan.line(from), scan.slice(from, to)).at(from)
    }

    /// `@ValueSource(ints = {})`
    pub(super) fn is_empty(&self, scan: &Scan) -> bool {
        self.args
            .is_some_and(|(_, to)| to > 1 && scan.partner(to - 1) == Some(to - 2))
    }

    fn args_text(&self, scan: &Scan) -> String {
        self.args
            .map_or_else(String::new, |(from, to)| scan.plain(from, to))
    }

    pub(super) fn is_test(&self) -> bool {
        TESTS.contains(&self.name)
    }

    pub(super) fn skip(&self, scan: &Scan) -> Option<Mark> {
        let args = self.args_text(scan);
        let is_condition = [
            "DisabledIf",
            "DisabledOn",
            "DisabledFor",
            "DisabledIn",
            "EnabledIf",
        ]
        .iter()
        .chain(&["EnabledOn", "EnabledFor", "EnabledIn"])
        .any(|start| self.name.starts_with(start));
        let skipped = |tool| self.mark(scan, WeakKind::TestSkipped, tool);
        match self.name {
            // Their only argument is a reason.
            "Disabled" | "Ignore" => Some(skipped("disabled")),
            "Tag" | "Tags" | "Category" => Some(skipped("tag").with_rule(&args)),
            name if name.ends_with("Source") && self.is_empty(scan) => Some(skipped("cases")),
            _ if is_condition => Some(skipped("condition").with_rule(&args)),
            "Test" if args.contains("enabled = false") => Some(skipped("disabled")),
            "Test" if args.contains("expected = ") => {
                Some(skipped("expected").with_effect(Effect::WeakensOldTests))
            }
            _ => None,
        }
    }

    pub(super) fn lints(&self, scan: &Scan) -> Vec<Mark> {
        let (kind, tool) = match self.name {
            "SuppressWarnings" => (WeakKind::LintOff, "javac"),
            "SuppressFBWarnings" => (WeakKind::LintOff, "spotbugs"),
            // `@GeneratedValue` belongs to a database, not to the coverage.
            name if name.contains("Generated") && name != "GeneratedValue" => {
                (WeakKind::CoverageOut, "jacoco")
            }
            _ => return Vec::new(),
        };
        let mark = self.mark(scan, kind, tool);
        let (from, to) = self.args.unwrap_or_default();
        let is_rule = |i: &usize| {
            let is_named = scan.before(*i) == "=" && scan.code(i.saturating_sub(2)) != "value";
            scan.is_text(*i) && !is_named
        };
        let rules: Vec<_> = (from..to)
            .filter(is_rule)
            .map(|i| scan.text(i).trim_matches('"'))
            .collect();
        mark.for_each(if kind == WeakKind::LintOff {
            &rules
        } else {
            &[]
        })
    }
}

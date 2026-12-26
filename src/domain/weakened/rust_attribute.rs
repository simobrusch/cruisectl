//! The attributes of Rust.

use std::rc::Rc;

use super::WeakKind;
use super::reading::{ALL_RULES, About, Effect, Mark, short_rule};
use super::scan::Scan;

/// Attributes that make a test, besides `test` and all that end with `_test`.
const TESTS: [&str; 5] = ["rstest", "test_case", "quickcheck", "gtest", "googletest"];

pub(super) struct Attribute<'a> {
    /// The last word of its path, such as `test` of `tokio::test`.
    pub name: &'a str,
    /// The tokens between its brackets or behind its `=`.
    pub args: Option<(usize, usize)>,
    /// All its tokens.
    pub span: (usize, usize),
    /// The condition of the `cfg_attr` around it.
    condition: Option<Rc<str>>,
    pub is_inner: bool,
}

impl<'a> Attribute<'a> {
    pub(super) fn at(scan: &Scan<'a>, i: usize) -> Option<(Self, usize)> {
        if scan.code(i) != "#" {
            return None;
        }
        let is_inner = scan.code(i + 1) == "!";
        let open = i + 1 + usize::from(is_inner);
        if scan.code(open) != "[" {
            return None;
        }
        let close = scan.partner(open)?;
        let attribute = Self {
            is_inner,
            ..Self::of(scan, (open + 1, close), None)
        };
        Some((attribute, close + 1))
    }

    pub(super) fn of(scan: &Scan<'a>, span: (usize, usize), condition: Option<Rc<str>>) -> Self {
        let (from, to) = span;
        let is_path = |i: &usize| scan.is_word(*i) || scan.code(*i) == ":";
        // `unsafe(no_mangle)` is not worth a case of its own.
        let end = (from..to).find(|i| !is_path(i)).unwrap_or(to);
        let args = match scan.code(end) {
            "(" if end < to => Some(scan.inside(end)),
            "=" if end < to => Some((end + 1, to)),
            _ => None,
        };
        Self {
            name: scan.before(end),
            args,
            span,
            condition,
            is_inner: false,
        }
    }

    /// The attributes that a `cfg_attr` stands for, or the attribute itself.
    pub(super) fn unfold(self, scan: &Scan<'a>) -> Vec<Self> {
        let mut found = Vec::new();
        let mut open = vec![self];
        while let Some(attribute) = open.pop() {
            let Some((from, to)) = attribute.args.filter(|_| attribute.name == "cfg_attr") else {
                found.push(attribute);
                continue;
            };
            let parts = scan.parts(from, to);
            let Some(((from, to), inner)) = parts.split_first() else {
                continue;
            };
            let condition = match &attribute.condition {
                // One condition is enough to know that there are some.
                Some(outer) => outer.clone(),
                None => short_rule(&scan.plain(*from, *to)),
            };
            open.extend(inner.iter().rev().map(|part| Self {
                is_inner: attribute.is_inner,
                ..Self::of(scan, *part, Some(condition.clone()))
            }));
        }
        found
    }

    pub(super) fn is_test(&self) -> bool {
        self.name == "test" || self.name.ends_with("_test") || TESTS.contains(&self.name)
    }

    pub(super) fn mark(&self, scan: &Scan, kind: WeakKind, tool: &'static str) -> Mark {
        let (from, to) = self.span;
        let bang = if self.is_inner { "!" } else { "" };
        let text = format!("#{bang}[{}]", scan.slice(from, to));
        Mark::new(kind, tool, scan.line(from), &text).at(from)
    }

    pub(super) fn args_text(&self, scan: &Scan) -> String {
        self.args
            .map_or_else(String::new, |(from, to)| scan.plain(from, to))
    }

    /// Rules that it turns off or on, for code at this place.
    pub(super) fn lints(&self, scan: &Scan, about: &About) -> Vec<Mark> {
        let (kind, effect, tool) = match self.name {
            "allow" | "expect" => (WeakKind::LintOff, Effect::Weakens, "allow"),
            "warn" => (WeakKind::LintOff, Effect::Guards, "warn"),
            "deny" => (WeakKind::LintOff, Effect::Guards, "deny"),
            "forbid" => (WeakKind::LintOff, Effect::Guards, "forbid"),
            "coverage" if self.args_text(scan) == "off" => {
                (WeakKind::CoverageOut, Effect::Weakens, "coverage")
            }
            "no_coverage" => (WeakKind::CoverageOut, Effect::Weakens, "coverage"),
            _ => return Vec::new(),
        };
        let mark = self
            .mark(scan, kind, tool)
            .with_effect(effect)
            .about(about.clone());
        if kind == WeakKind::CoverageOut {
            return vec![mark];
        }
        let (from, to) = self.args.unwrap_or_default();
        let rules: Vec<_> = scan
            .parts(from, to)
            .into_iter()
            .filter(|(from, _)| scan.code(*from) != "reason")
            .map(|(from, to)| scan.slice(from, to))
            .collect();
        if rules.is_empty() {
            return Vec::new();
        }
        mark.for_each(&rules)
    }

    /// What may keep a test from running.
    pub(super) fn skip(&self, scan: &Scan) -> Option<Mark> {
        let skipped = WeakKind::TestSkipped;
        let condition = self.condition.clone();
        match self.name {
            "ignore" => {
                let mark = self.mark(scan, skipped, "ignore");
                Some(mark.with_rule(condition.as_deref().unwrap_or(ALL_RULES)))
            }
            "should_panic" => {
                let mark = self.mark(scan, skipped, "should_panic");
                Some(mark.with_effect(Effect::WeakensOldTests))
            }
            "cfg" => {
                let rule = self.args_text(scan);
                (rule != "test").then(|| self.mark(scan, skipped, "cfg").with_rule(&rule))
            }
            _ if self.is_test() => {
                condition.map(|rule| self.mark(scan, skipped, "cfg").with_rule(&rule))
            }
            _ => None,
        }
    }

    /// The text of `#[path = "x.rs"]`.
    pub(super) fn path(&self, scan: &Scan) -> Option<String> {
        let (from, _) = self.args.filter(|_| self.name == "path")?;
        let text = scan.text(from).trim_start_matches('r').trim_matches('#');
        Some(text.trim_matches('"').into())
    }

    /// `#[cfg(test)]`, alone or with other conditions.
    pub(super) fn is_for_tests(&self, scan: &Scan) -> bool {
        let (from, to) = self.args.unwrap_or_default();
        self.name == "cfg" && (from..to).any(|i| scan.code(i) == "test")
    }
}

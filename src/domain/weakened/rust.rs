//! What weakens checks in Rust.

use std::collections::HashMap;

use super::collector::{Collector, WHOLE, first_and_last};
use super::doc_tests::examples;
use super::modules::Module;
use super::names::is_of_tests;
use super::reading::{About, Language, Mark, Place, Reading, Start, extension};
use super::rust_attribute::Attribute;
use super::rust_item::{Item, What};
use super::scan::{Lost, Scan, Tongue};

pub(super) struct Rust;

/// How deep modules can lie in each other. Of those that lie deeper, nobody
/// knows the file.
const MAX_MODULES: usize = 8;

impl Language for Rust {
    fn tongue(&self) -> Tongue {
        Tongue::Rust
    }

    fn reads(&self, path: &str) -> bool {
        extension(path) == "rs"
    }

    fn place(&self, _path: &str) -> Place {
        Place::TestName
    }

    fn read(&self, scan: &Scan, _path: &str) -> Result<Reading, Lost> {
        if let Some(lost) = scan.unbalanced {
            return Err(lost);
        }
        let mut walk = Walk {
            scan,
            found: Collector::new(scan, is_assertion),
            groups: Vec::new(),
            modules: Vec::new(),
            function_end: 0,
            macros: Vec::new(),
        };
        let mut waiting: Vec<Attribute> = Vec::new();
        let mut i = 0;
        while i < scan.tokens.len() {
            if let Some((attribute, end)) = Attribute::at(scan, i) {
                if attribute.is_inner {
                    walk.inner(attribute);
                } else {
                    waiting.extend(attribute.unfold(scan));
                }
                i = end;
                continue;
            }
            let item = Item::at(scan, i);
            walk.item(&item, &waiting);
            waiting.clear();
            i = item.start + 1;
        }
        walk.found.reading.examples = examples(scan);
        walk.finish()
    }
}

struct Walk<'a> {
    scan: &'a Scan<'a>,
    found: Collector<'a>,
    /// Marks that only count if there is a test in their range.
    groups: Vec<Mark>,
    /// The modules around the current token: their ends and names.
    modules: Vec<(usize, &'a str)>,
    /// Where the last function around the current token ends. A test in a
    /// function never runs.
    function_end: usize,
    /// The macros of this file and their code.
    macros: Vec<(&'a str, (usize, usize))>,
}

impl<'a> Walk<'a> {
    /// An attribute for everything around it.
    fn inner(&mut self, attribute: Attribute<'a>) {
        let scan = self.scan;
        let around = scan.outer(attribute.span.0.saturating_sub(1));
        // It belongs to the module around it, and stands where that starts.
        let (at, about, range) = match around {
            Some(open) => {
                let start = scan.start_of_statement(open);
                let about = About::Code(scan.place_at(start));
                (open, about, scan.inside(open))
            }
            None => (0, About::File, WHOLE),
        };
        for attribute in attribute.unfold(scan) {
            for mark in attribute.lints(scan, &about) {
                self.found.mark(mark.at(at).with_range(Some(range)));
            }
            if attribute.name == "cfg" {
                let mark = attribute.skip(scan);
                let mark = mark.map(|mark| mark.about(about.clone()).with_range(Some(range)));
                self.groups.extend(mark);
            }
        }
    }

    fn item(&mut self, item: &Item<'a>, attributes: &[Attribute<'a>]) {
        let scan = self.scan;
        if !attributes.is_empty() {
            let about = About::Code(scan.place_at(item.first));
            for attribute in attributes {
                for mark in attribute.lints(scan, &about) {
                    self.found.mark(mark.starting(Start::Item(item.first)));
                }
            }
        }
        match item.what {
            What::Function => self.function(item, attributes),
            What::Module => self.module(item, attributes),
            What::Macro => {
                let body = item.body(scan);
                if item.first >= self.function_end {
                    self.found.reading.made.extend(body);
                }
                if !attributes.is_empty() {
                    let about = About::Code(format!("{}!", item.name).into());
                    self.group(attributes, &about, item.start, body);
                }
            }
            What::Rules => {
                let is_shared = attributes.iter().any(|it| it.name == "macro_export");
                let body = item.body(scan).filter(|_| !is_shared);
                self.macros.extend(body.map(|body| (item.name, body)));
            }
            What::Other => {}
        }
    }

    fn function(&mut self, item: &Item<'a>, attributes: &[Attribute<'a>]) {
        let scan = self.scan;
        let body = item.body(scan);
        let is_reached = item.first >= self.function_end;
        let end = body.map_or(item.start + 2, |(_, end)| end);
        self.function_end = self.function_end.max(end);
        if !is_reached || !attributes.iter().any(Attribute::is_test) {
            return;
        }
        let about = About::Test(item.name.into());
        for mark in attributes.iter().filter_map(|it| it.skip(scan)) {
            self.found.mark(mark.about(about.clone()).at(item.start));
        }
        let line = scan.line(item.start);
        self.found.test(item.name, line, (item.start, end), body);
    }

    /// Marks for all tests in some code. Without that, they are in another file.
    fn group(
        &mut self,
        attributes: &[Attribute],
        about: &About,
        at: usize,
        range: Option<(usize, usize)>,
    ) {
        for mark in attributes.iter().filter_map(|it| it.skip(self.scan)) {
            let mark = mark.about(about.clone()).at(at).with_range(range);
            if range.is_some() {
                self.groups.push(mark);
            } else {
                self.found.mark(mark);
            }
        }
    }

    fn module(&mut self, item: &Item<'a>, attributes: &[Attribute<'a>]) {
        let scan = self.scan;
        let about = About::Code(format!("mod {}", item.name).into());
        let range = item.body(scan);
        let has_tests = is_of_tests(item.name) || attributes.iter().any(|it| it.is_for_tests(scan));
        if range.is_some() || has_tests {
            self.group(attributes, &about, item.start, range);
        }
        self.found.group(item.name, range);
        while self.modules.pop_if(|(end, _)| *end <= item.first).is_some() {}
        if let Some((_, end)) = range {
            self.modules.push((end, item.name));
            return;
        }
        let is_known = self.modules.len() <= MAX_MODULES;
        self.found.reading.modules.push(Module {
            name: item.name.into(),
            path: attributes.iter().find_map(|it| it.path(scan)),
            around: is_known.then(|| {
                self.modules
                    .iter()
                    .map(|(_, name)| (*name).into())
                    .collect()
            }),
            has_tests,
            line: scan.line(item.start),
        });
    }

    fn finish(mut self) -> Result<Reading, Lost> {
        let uses = if self.macros.is_empty() {
            HashMap::new()
        } else {
            first_and_last(self.scan)
        };
        for (name, (from, to)) in self.macros {
            // Its name stands two tokens before its code.
            let is_outside = |(first, last): &(usize, usize)| *first + 2 < from || *last >= to;
            if !uses.get(name).is_some_and(is_outside) {
                self.found.dead(from, to);
            }
        }
        self.found.leave_out_dead();
        for mark in self.groups {
            let (from, to) = mark.range.unwrap_or(WHOLE);
            if self.found.has_test_in(from, to) {
                self.found.mark(mark);
            }
        }
        self.found.finish()
    }
}

pub(super) fn is_assertion(scan: &Scan, i: usize) -> bool {
    let word = scan.code(i);
    scan.code(i + 1) == "!" && (word.contains("assert") || matches!(word, "panic" | "unreachable"))
}

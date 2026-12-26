//! What weakens checks in Python.

use super::WeakKind;
use super::blocks::Blocks;
use super::collector::{Collector, WHOLE};
use super::comments::{Marker, Reach, Rules, marks_in};
use super::python_lines::lines;
use super::reading::{
    About, Effect, Language, Mark, Place, Reading, Start, extension, file_name, folders,
};
use super::scan::{Lost, Scan, Tongue};

pub(super) struct Python;

/// How many settings one comment can have.
const MAX_SETTINGS: usize = 50;
/// How much of a comment is read to find `pragma: no cover`.
const MAX_PRAGMA: usize = 40;

const MARKERS: [Marker; 16] = [
    lint("noqa", "noqa", Reach::Line, Rules::Codes),
    lint("ruff: noqa", "ruff", Reach::File, Rules::Codes),
    lint("flake8: noqa", "ruff", Reach::File, Rules::Codes),
    lint("ruff: ignore", "ruff", Reach::Line, Rules::Marked),
    lint("ruff: file-ignore", "ruff", Reach::File, Rules::Marked),
    lint("ruff: disable", "ruff", Reach::Rest, Rules::Marked),
    lint("ruff: enable", "ruff", Reach::End, Rules::Marked),
    lint("type: ignore", "types", Reach::Line, Rules::Marked),
    lint("ty: ignore", "types", Reach::Line, Rules::Marked),
    lint("pyright: ignore", "types", Reach::Line, Rules::Marked),
    lint("pyrefly: ignore", "types", Reach::Line, Rules::Marked),
    lint("pylint: disable-next", "pylint", Reach::Line, Rules::Marked),
    lint(
        "pylint: disable",
        "pylint",
        Reach::RestIfAlone,
        Rules::Marked,
    ),
    lint("pylint: enable", "pylint", Reach::End, Rules::Marked),
    lint("pylint: skip-file", "pylint", Reach::File, Rules::None),
    lint("nosec", "bandit", Reach::Line, Rules::None),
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

impl Language for Python {
    fn tongue(&self) -> Tongue {
        Tongue::Python
    }

    fn reads(&self, path: &str) -> bool {
        matches!(extension(path), "py" | "pyi")
    }

    fn place(&self, path: &str) -> Place {
        let name = file_name(path).trim_end_matches(".py");
        if name.starts_with("test_") || name.ends_with("_test") {
            Place::TestName
        } else if matches!(name, "tests" | "conftest")
            || folders(path).any(|part| matches!(part, "test" | "tests"))
        {
            Place::TestFolder
        } else {
            Place::Elsewhere
        }
    }

    fn read(&self, scan: &Scan, path: &str) -> Result<Reading, Lost> {
        if let Some(lost) = scan.unbalanced {
            return Err(lost);
        }
        let mut found = Collector::new(scan, is_assertion);
        for comment in &scan.comments {
            // `# why # noqa` is one comment with two parts.
            for piece in scan.source[comment.start..comment.end].split('#') {
                let piece = piece.trim();
                marks_in(&mut found, piece, &MARKERS, comment, comment.line);
                for mark in settings(piece, comment.line) {
                    found.mark(mark);
                }
                if let Some(mark) = no_coverage(piece, comment.line) {
                    let place = scan.place_of(comment);
                    let mark = mark.at(comment.next).about(About::Code(place));
                    found.mark(mark.starting(Start::Line(scan.start_beside(comment))));
                }
            }
        }
        let is_place = self.place(path) != Place::Elsewhere;
        let mut blocks = Blocks::new(scan, found);
        for line in lines(scan) {
            blocks.line(&line);
        }
        blocks.finish(is_place)
    }
}

/// Settings for one file, such as `# pyright: basic` or `# mypy: strict`.
fn settings(piece: &str, line: u32) -> Vec<Mark> {
    let (tool, list) = if let Some(list) = piece.strip_prefix("pyright:") {
        ("pyright", list)
    } else if let Some(list) = piece.strip_prefix("mypy:") {
        ("mypy", list)
    } else {
        return Vec::new();
    };
    list.split(',')
        .map(str::trim)
        .filter(|setting| !setting.is_empty())
        // `pyright: ignore` is for one line, and has its own marker.
        .filter(|setting| tool != "pyright" || !setting.starts_with("ignore"))
        .take(MAX_SETTINGS)
        .map(|setting| {
            let (name, value) = setting.split_once('=').unwrap_or((setting, "true"));
            let (name, value) = (name.trim(), value.trim().to_ascii_lowercase());
            let mark = Mark::new(WeakKind::LintOff, "types", line, piece)
                .with_rule(name)
                .with_range(Some(WHOLE));
            if is_strict(tool, name, &value) {
                mark.with_effect(Effect::Guards)
            } else {
                mark
            }
        })
        .collect()
}

/// Whether a setting asks for more checks than there are without it.
fn is_strict(tool: &str, name: &str, value: &str) -> bool {
    if tool == "pyright" {
        let is_off = matches!(value, "false" | "none" | "information" | "warning");
        return name == "strict" || name.starts_with("report") && !is_off;
    }
    let name = name.replace('_', "-");
    let checks = [
        "disallow",
        "warn",
        "strict",
        "check",
        "enable",
        "extra",
        "no-implicit",
    ]
    .iter()
    .any(|start| name.starts_with(start));
    checks == (value != "false")
}

/// `pragma: no cover`, in all the forms that Coverage.py reads.
fn no_coverage(piece: &str, line: u32) -> Option<Mark> {
    let letters: String = piece
        .chars()
        .take(MAX_PRAGMA)
        .filter(|c| c.is_alphanumeric())
        .collect();
    let rest = letters.to_ascii_lowercase();
    let rest = rest.strip_prefix("pragmano")?;
    let is_known = rest.starts_with("cover") || rest.starts_with("branch");
    is_known.then(|| Mark::new(WeakKind::CoverageOut, "coverage", line, piece))
}

pub(super) fn is_assertion(scan: &Scan, i: usize) -> bool {
    let word = scan.code(i);
    word == "assert"
        || scan.before(i) == "."
            && (word.starts_with("assert") || matches!(word, "raises" | "fail"))
}

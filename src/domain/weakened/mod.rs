//! Changes that make checks pass by weakening them: a deleted or skipped test,
//! a lint rule that is off, code that the coverage no longer counts.
//!
//! Everything comes from the files before and after. Whole files are compared,
//! by the names of their tests and by their markers. Code that moves together
//! with its marker is no finding. If the files can't tell a harmless change from
//! a harmful one, there is a note, which stops nothing.
//!
//! The files come from an agent and may try to hide something. Hence the scan
//! takes time and memory in line with their size, uses no recursion, and says
//! [`WeakKind::Unreadable`] when it can't follow.
//!
//! # Files that control the checks
//!
//! Workflows, settings of the tools, commands and instructions for an AI are
//! treated the other way round: any change to them is part of one question,
//! [`Judged::controls`], unless it is on the closed list of `harmless.rs`. That
//! includes files that are new, gone, somewhere else or not readable, and every link and
//! submodule that changed: what lies behind it isn't in the change.
//!
//! # What this doesn't see
//!
//! No finding is no proof. A review has to read every change of a test, above
//! all for these:
//!
//! - Other assertions. As many new ones as lost ones in a test are a note,
//!   whatever they compare: with another expected value, with a value that the
//!   test sets itself, or a copy of one that stays. Only one that asks for
//!   hardly anything, such as `toBeDefined()`, is known to be weaker.
//! - An expected value in a variable or a table that changed, and a table with
//!   fewer or easier cases. Only one without any is found: in Go one written as
//!   `[]T{}`, as long as nothing in its file may fill it. For a table of the
//!   package it is a note, if the file didn't have its cases before; that
//!   another file emptied it, or no longer fills it, nobody says.
//! - Assertions that come too late: in `setTimeout`, in a `go func()`, behind
//!   `assert.rejects(...)` without an `await`.
//! - That a block keeps an assertion from running is a note, and only for the
//!   usual ones: `if`, loops, `try`, functions that nobody calls. An error can
//!   be swallowed in other ways, such as `.catch(() => {})`.
//! - A helper that checks less than before.
//! - A skip that goes from one test to another with the same name and group.
//! - The tests that a Python class left out with `__test__ = False` had from a
//!   base class in another file: that is a note.
//! - Code under test that knows its tests and gives them what they want.
//! - Markers under another name: own annotations and decorators, helpers from
//!   another file, names put together when the test runs, options in a variable.
//!   `const later = it.skip` in the same file is found, but not `it = xit`.
//! - Tests made or left out by own macros, by `include!` or by a loop.
//! - A return behind a condition that is always true but doesn't look fixed, in
//!   a `match` or `switch` with only one way, in a loop such as `for _ in 0..1`,
//!   or in a `try` behind another call.
//! - Tests of JavaScript that no code reaches, other than behind a fixed
//!   condition or in an unused function: in an exported function that nobody
//!   calls, behind a `throw` in `describe`, after the process ended itself.
//! - An example in the documentation of Rust that is indented and has no fence,
//!   or is in a `#[doc = "..."]`.
//! - A function that moves into code where a rule is off already.
//! - Skips in helpers outside of the folders for tests.
//! - Other languages, and snapshots inside the code. A changed test file in
//!   another language is a note.
//! - Whether a runner looks into a file. The usual names and folders are known,
//!   but not the settings of a project, nor a file of Rust that no `mod` ever
//!   named. If its `mod` is gone and the file did not change, that is a note.
//! - What `@generated` hides in a file that had it before: findings in it are
//!   notes. A caller that knows `.gitattributes` can say more.
//! - A script that only another script starts, or that only another repo names, also
//!   if it is a submodule. What counts is named by a file that controls the checks
//!   itself, so a review has to look at every changed script.
//! - A file that is used by a path through several links, if one of them leads to a
//!   folder above itself or comes twice. Such links can give each file thousands of
//!   names, and then every changed file would ask. A changed link itself always asks.
//! - Other files that the checks use: named in settings or instructions without a
//!   `./`, `../`, `/` or `@` in front, by a pattern such as `src/*.ts`, by a
//!   program that puts the name together, or in a folder that a tool reads by
//!   itself.
//! - `.gitignore`, though some tools skip what is in it, and templates of GitHub.
//! - A dependency that behaves differently: a new one, or a newer version that
//!   checks less. One that is gone or older asks.
//! - Program code that switches off checks when it runs, `setup.py` for example.

mod aliases;
mod along;
mod bases;
mod blocks;
mod body;
mod call;
mod chain;
mod change;
mod checks;
mod choices;
mod code;
mod code_lines;
mod collector;
mod commands;
mod comments;
mod controls;
mod count;
mod dependencies;
mod differ;
mod difference;
mod digest;
mod doc_tests;
mod doubt;
mod ends;
mod examples;
mod extent;
mod generated;
mod given_skip;
mod go;
mod go_functions;
mod go_main;
mod go_scopes;
mod go_steps;
mod go_tables;
mod groups;
mod harmless;
mod helpers;
mod hidden;
mod java;
mod java_annotation;
mod kept;
mod leaves;
mod lex;
mod links;
mod marks;
mod modules;
mod moved;
mod named;
mod names;
mod numbers;
mod other_tests;
mod prints;
mod python;
mod python_lines;
mod python_skip;
mod question;
mod ranges;
mod reading;
mod renamed;
mod rust;
mod rust_attribute;
mod rust_item;
mod scan;
mod script;
mod seen;
mod sides;
mod snapshots;
mod statements;
mod strength;
mod tree;
mod truth;
mod unreached;
mod used;
mod whole;
mod words;
mod work;

#[cfg(test)]
mod tests;

use std::collections::HashMap;

pub(crate) use change::excerpt;
pub use change::{
    ChangedLine, ControlFile, Controls, FilePair, Judged, LinePart, Note, NoteKind, Text, WeakId,
    WeakKind, Weakened,
};
pub use seen::{Agreed, SeenChange, WeakChange};
pub use used::{NotRead, UsedByChecks, WantedTexts};

use code::Code;
use generated::is_generated;
use other_tests::OtherTests;
use snapshots::Snapshots;

/// How many findings of one file are named one by one.
const MAX_FINDINGS: usize = 100;
/// The same for all files together.
const MAX_ALL_FINDINGS: usize = 500;
/// The same for notes.
const MAX_NOTES: usize = 20;
/// How many bytes the texts of all findings have together. The rest is only named, since
/// all of it is saved with each step.
const MAX_ALL_SHOWN: usize = 200_000;

/// Rules for one sort of files.
pub(crate) trait Rules {
    /// Whether they judge a file with this path, before or after the change.
    fn applies(&self, path: &str) -> bool;
    fn judge(&self, file: &FilePair, all: &[FilePair]) -> Judged;
}

/// Judges all changed files of a branch. The findings are in the order of the
/// files, and in each file in the order of the lines.
///
/// `used` is what the checks of the base branch use.
///
/// Many megabytes take many seconds, so call it where nothing else waits.
pub fn weakened_from(files: &[FilePair], used: &UsedByChecks) -> Judged {
    let (found, notes) = judge_all(files);
    Judged {
        controls: question::ask(files, used),
        weakened: within(only(few(found, MAX_ALL_FINDINGS, words::too_many_files))),
        notes,
    }
}

/// Only the tests and the exceptions in the code.
#[cfg(test)]
fn weakened(files: &[FilePair]) -> Judged {
    let (found, notes) = judge_all(files);
    Judged {
        weakened: only(found),
        notes,
        controls: None,
    }
}

/// A finding with the kinds of all that it stands for.
struct Found {
    weak: Weakened,
    kinds: Vec<WeakKind>,
}

fn only(found: Vec<Found>) -> Vec<Weakened> {
    found.into_iter().map(|found| found.weak).collect()
}

/// With whole texts as long as there is room for them.
fn within(found: Vec<Weakened>) -> Vec<Weakened> {
    let mut left = MAX_ALL_SHOWN;
    let one = |weak: Weakened| match left.checked_sub(weak.size()) {
        Some(rest) => {
            left = rest;
            weak
        }
        None => weak.shortened(),
    };
    found.into_iter().map(one).collect()
}

fn judge_all(files: &[FilePair]) -> (Vec<Found>, Vec<Note>) {
    let code = Code::new(files);
    let rules: [&dyn Rules; 3] = [&code, &Snapshots, &OtherTests];
    let (mut all, mut all_notes) = (Vec::new(), Vec::new());
    for file in files {
        let (found, notes) = judge(&rules, file, files);
        all.extend(found);
        all_notes.extend(notes);
    }
    (all, all_notes)
}

fn judge(rules: &[&dyn Rules], file: &FilePair, all: &[FilePair]) -> (Vec<Found>, Vec<Note>) {
    let judged = rules
        .iter()
        .filter(|rules| rules.applies(&file.path) || rules.applies(file.path_before()))
        .map(|rules| rules.judge(file, all))
        .fold(Judged::default(), Judged::and);
    let mut weakened = judged.weakened;
    weakened.sort_by_key(|weak| weak.line);
    let one = |weak: Weakened| Found {
        kinds: vec![weak.kind],
        weak,
    };
    let found = with_own_ids(weakened).into_iter().map(one).collect();
    let found = few(found, MAX_FINDINGS, words::too_many);
    let mut notes = judged.notes;
    if is_generated(file) {
        notes.extend(only(found).into_iter().map(words::in_generated));
        return (Vec::new(), few_notes(notes));
    }
    (found, few_notes(notes))
}

/// The same as [`few`] for notes. What may be weaker comes first then.
fn few_notes(mut notes: Vec<Note>) -> Vec<Note> {
    if notes.len() <= MAX_NOTES {
        return notes;
    }
    notes.sort_by_key(|note| (note.kind.rank(), note.line.is_none()));
    let rest = notes.split_off(MAX_NOTES);
    notes.extend(
        rest.first()
            .map(|first| words::more_notes(first, rest.len())),
    );
    notes
}

/// To accept a change must not accept a second one that looks the same.
fn with_own_ids(weakened: Vec<Weakened>) -> Vec<Weakened> {
    let mut seen: HashMap<WeakId, usize> = HashMap::new();
    let own = |weak: Weakened| {
        let times = seen.entry(weak.id.clone()).or_default();
        *times += 1;
        let id = match *times {
            1 => weak.id,
            times => weak.id.again(times),
        };
        Weakened { id, ..weak }
    };
    weakened.into_iter().map(own).collect()
}

/// Nobody reads hundreds of findings, so the last one stands for the rest. The
/// tests come first then, so that nothing can hide them.
fn few(mut found: Vec<Found>, max: usize, say: fn(usize, &[WeakKind]) -> String) -> Vec<Found> {
    if found.len() <= max {
        return found;
    }
    // The kinds are declared in the order of their weight.
    found.sort_by_key(|found| found.weak.kind);
    let rest = found.split_off(max);
    let ids: Vec<_> = rest.iter().map(|found| found.weak.id.0.as_str()).collect();
    // One of them can be the rest of a file.
    let mut kinds: Vec<_> = rest.iter().flat_map(|found| found.kinds.clone()).collect();
    kinds.sort_unstable();
    let count = kinds.len();
    let more = rest.first().map(|Found { weak: first, .. }| {
        let mut named = kinds.clone();
        named.dedup();
        Weakened::new(first.kind, &first.path, ["", ""], &ids.join("\n")).saying(say(count, &named))
    });
    found.extend(more.map(|weak| Found { weak, kinds }));
    found
}

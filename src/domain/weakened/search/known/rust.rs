//! The macros of Rust.

use std::collections::{HashMap, HashSet};

use super::super::super::scan::Scan;
use super::super::sure::is_plain_end;

/// Macros that every file has. None of them leaves the code around it, except by a
/// failure.
const OF_STD: [&str; 33] = [
    "assert",
    "assert_eq",
    "assert_ne",
    "cfg",
    "column",
    "concat",
    "dbg",
    "debug_assert",
    "debug_assert_eq",
    "debug_assert_ne",
    "env",
    "eprint",
    "eprintln",
    "file",
    "format",
    "format_args",
    "include_bytes",
    "include_str",
    "line",
    "matches",
    "module_path",
    "option_env",
    "panic",
    "print",
    "println",
    "stringify",
    "thread_local",
    "todo",
    "unimplemented",
    "unreachable",
    "vec",
    "write",
    "writeln",
];
/// The same for macros that a file has to import, or to name with their crate.
const OF_CRATES: [(&str, &[&str]); 9] = [
    ("anyhow", &["anyhow", "bail", "ensure"]),
    ("assert_matches", &["assert_matches"]),
    ("core", &["assert_matches"]),
    (
        "insta",
        &[
            "assert_debug_snapshot",
            "assert_json_snapshot",
            "assert_snapshot",
            "assert_yaml_snapshot",
        ],
    ),
    ("pretty_assertions", &["assert_eq", "assert_ne"]),
    (
        "proptest",
        &["prop_assert", "prop_assert_eq", "prop_assert_ne"],
    ),
    ("serde_json", &["json"]),
    ("similar_asserts", &["assert_eq"]),
    ("std", &["assert_matches"]),
];

pub(in super::super) struct Macros<'a> {
    /// Names that can stand for something else in this file.
    others: HashSet<&'a str>,
    /// Its own modules. They can only be mistaken for a crate.
    modules: HashSet<&'a str>,
    /// What it imports from the crates above.
    given: HashSet<&'a str>,
    /// Its own macros, and whether each can leave the code around it.
    own: HashMap<&'a str, bool>,
}

impl<'a> Macros<'a> {
    pub(super) fn of(scan: &Scan<'a>) -> Self {
        let mut macros = Self {
            others: HashSet::new(),
            modules: HashSet::new(),
            given: HashSet::new(),
            own: HashMap::new(),
        };
        let mut bodies = Vec::new();
        for i in 0..scan.tokens.len() {
            match scan.code(i) {
                "use" => macros.import(scan, i + 1),
                // `mod std { ... }`
                "mod" => {
                    macros.modules.insert(scan.code(i + 1));
                }
                // `extern crate cards as std;`
                "extern" if scan.code(i + 3) == "as" => {
                    macros.others.insert(scan.code(i + 4));
                }
                "macro_rules" if scan.code(i + 1) == "!" => {
                    macros.own.insert(scan.code(i + 2), false);
                    bodies.push((scan.code(i + 2), scan.inside(i + 3)));
                }
                // `macro pays($card:expr) { ... }`
                "macro" if scan.is_word(i + 1) => {
                    macros.own.insert(scan.code(i + 1), true);
                }
                _ => {}
            }
        }
        for (name, (from, to)) in bodies {
            let mut body = from..to;
            let leaves = body.any(|i| {
                scan.code(i) == "return" || is_plain_end(scan, i) || {
                    is_call(scan, i) && macros.name(scan, i).is_none()
                }
            });
            if leaves {
                macros.own.insert(name, true);
            }
        }
        macros
    }

    /// Reads what follows a `use`.
    fn import(&mut self, scan: &Scan<'a>, from: usize) {
        let from = from + if scan.code(from) == ":" { 2 } else { 0 };
        let crate_name = scan.code(from);
        let known = OF_CRATES.iter().find(|(name, _)| *name == crate_name);
        for i in from..scan.tokens.len() {
            let word = scan.code(i);
            match (word, known) {
                (";", _) => break,
                ("as", _) => {
                    self.others.insert(scan.code(i + 1));
                }
                ("*", Some((_, all))) => self.given.extend(all.iter().copied()),
                (_, Some((_, all))) if all.contains(&word) => {
                    self.given.insert(word);
                }
                // Only the last name of a path is new here.
                (_, None) if matches!(scan.code(i + 1), "," | "}" | ";") => {
                    self.others.insert(word);
                }
                _ => {}
            }
        }
    }

    /// Whether the file gives this name another meaning.
    pub(in super::super) fn is_other(&self, name: &str) -> bool {
        self.others.contains(name)
    }

    /// The name of the macro that is called at a word, if it surely is a known one.
    pub(in super::super) fn name(&self, scan: &Scan<'a>, i: usize) -> Option<&'a str> {
        let name = scan.code(i);
        let is_std = OF_STD.contains(&name);
        if scan.before(i) != ":" {
            let is_other = self.others.contains(name) || self.own.contains_key(name);
            return (!is_other && (is_std || self.given.contains(name))).then_some(name);
        }
        // `std::assert_eq!`, but not `cards::std::assert_eq!`
        let owner = i.checked_sub(3)?;
        let of_crate = scan.code(owner);
        let is_known = matches!(of_crate, "std" | "core") && is_std
            || OF_CRATES
                .iter()
                .any(|(it, all)| *it == of_crate && all.contains(&name));
        let is_whole = scan.code(i - 2) == ":" && scan.before(owner) != ":";
        let is_other = self.others.contains(of_crate) || self.modules.contains(of_crate);
        (is_known && is_whole && !is_other).then_some(name)
    }

    /// Whether this word calls a macro that could have a `return` in it.
    pub(in super::super) fn may_leave(&self, scan: &Scan<'a>, i: usize) -> bool {
        if !is_call(scan, i) {
            return false;
        }
        let own = self.own.get(scan.code(i)).filter(|_| scan.before(i) != ":");
        own.copied().unwrap_or_else(|| self.name(scan, i).is_none())
    }
}

/// `docker!()`
fn is_call(scan: &Scan, i: usize) -> bool {
    scan.is_word(i) && scan.code(i + 1) == "!" && matches!(scan.code(i + 2), "(" | "[" | "{")
}

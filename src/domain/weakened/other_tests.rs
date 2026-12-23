//! Tests in languages that have no rules here. All that can be said is that they
//! changed.

use super::names::{is_folder_of_tests, parts};
use super::reading::{extension, file_name, folders};
use super::{FilePair, Judged, Rules, words};

pub(super) struct OtherTests;

const ENDINGS: [&str; 38] = [
    "bats", "c", "cc", "clj", "cljs", "cpp", "cr", "cs", "cxx", "dart", "elm", "erl", "ex", "exs",
    "feature", "fs", "groovy", "h", "hpp", "hs", "jl", "kt", "kts", "lua", "m", "ml", "mm", "nim",
    "php", "pl", "r", "rb", "scala", "sh", "svelte", "swift", "vb", "vue",
];

impl Rules for OtherTests {
    fn applies(&self, path: &str) -> bool {
        let is_spec = |part: &&str| {
            let part = part.to_ascii_lowercase();
            matches!(part.as_str(), "test" | "tests" | "spec" | "specs")
        };
        ENDINGS.contains(&extension(path))
            && (parts(file_name(path)).iter().any(is_spec)
                || matches!(extension(path), "bats" | "feature")
                || folders(path).any(|part| is_folder_of_tests(part) || is_spec(&part)))
    }

    /// A new file takes nothing away.
    fn judge(&self, file: &FilePair, _all: &[FilePair]) -> Judged {
        let is_changed = file.was.is_some() && file.was != file.now;
        let note = is_changed.then(|| words::other_language(file));
        Judged {
            notes: note.into_iter().collect(),
            ..Judged::default()
        }
    }
}

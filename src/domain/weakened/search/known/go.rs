//! The packages of Go.

use super::super::super::scan::{Scan, without_quotes};

/// The packages of Testify, by the names that they have in a file.
const PACKAGES: [(&str, &str); 2] = [
    ("assert", "github.com/stretchr/testify/assert"),
    ("require", "github.com/stretchr/testify/require"),
];

pub(in super::super) struct Packages {
    names: Vec<&'static str>,
}

impl Packages {
    pub(super) fn of(scan: &Scan) -> Self {
        let all = 0..scan.tokens.len();
        let is_import = |i: usize, path: &str| {
            scan.is_text(i)
                && (scan.is_first(i) || scan.before(i) == "import")
                && without_quotes(scan.text(i)) == path
        };
        // `var assert fake` and `assert "cards/soft"` have no dot there.
        let is_kept = |name: &str| {
            let mut all = all.clone();
            all.all(|i| scan.code(i) != name || scan.before(i) == "." || scan.code(i + 1) == ".")
        };
        let mut names = Vec::new();
        for (name, path) in PACKAGES {
            if all.clone().any(|i| is_import(i, path)) && is_kept(name) {
                names.push(name);
            }
        }
        if is_kept("testing") {
            names.push("testing");
        }
        Self { names }
    }

    pub(in super::super) fn has(&self, name: &str) -> bool {
        self.names.contains(&name)
    }
}

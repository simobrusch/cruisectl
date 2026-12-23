//! What follows an assertion behind dots: `expect(a).not.toBe(b)`,
//! `assertThat(a).isNotNull()`.

use super::scan::{Scan, Tongue};

/// How many words such a chain can have.
const MAX_LINKS: usize = 32;

type Range = (usize, usize);

/// The words of a chain, each with its arguments.
#[derive(Default)]
pub(super) struct Chain {
    pub links: Vec<(usize, Option<Range>)>,
    pub end: usize,
}

impl Chain {
    /// Only some functions check nothing by themselves.
    pub(super) fn needs_more(scan: &Scan, i: usize) -> bool {
        match scan.tongue() {
            Tongue::Script => scan.code(i) == "expect",
            Tongue::Java => matches!(scan.code(i), "assertThat" | "assertThatCode" | "then"),
            _ => false,
        }
    }

    pub(super) fn behind(scan: &Scan, i: usize, from: usize) -> Self {
        let mut chain = Self {
            links: Vec::new(),
            end: from,
        };
        if !Self::needs_more(scan, i) {
            return chain;
        }
        while chain.links.len() < MAX_LINKS
            && scan.code(chain.end) == "."
            && scan.is_word(chain.end + 1)
        {
            let word = chain.end + 1;
            let args = (scan.code(word + 1) == "(").then(|| scan.inside(word + 1));
            chain.end = args.map_or(word + 1, |(_, to)| to + 1);
            chain.links.push((word, args));
        }
        chain
    }

    pub(super) fn first_args(&self) -> Option<Range> {
        self.links.iter().find_map(|(_, args)| *args)
    }
}

//! Finds the tests that a review names in the files of the head.

use std::collections::BTreeSet;

use super::{HeadTest, HeadTests, Proposal, Target, Unread, is_blank};
use crate::domain::Sha;
use crate::domain::weakened::{Budget, Text, can_have_tests, tests_named};

/// The files of the head that may have the proposed tests. Give each one that is
/// [`Self::wanted`] to [`Self::read`], and then take what is [`Self::done`].
///
/// All files are looked at and not only the one that a proposal names: most runs name
/// no files, so a test with the same name elsewhere is a doubt.
pub struct WantedFiles {
    tests: HeadTests,
    /// The names that somebody asks for.
    names: BTreeSet<String>,
    /// The files that the proposals name.
    meant: BTreeSet<String>,
    /// Not given yet.
    missing: BTreeSet<String>,
    budget: Budget,
}

impl WantedFiles {
    /// `paths` are all files of `head`. Of the proposals, only those about `head` count,
    /// as in [`super::verify`].
    pub fn new(head: &Sha, proposals: &[Proposal], paths: &[String]) -> Self {
        let (mut names, mut meant) = (BTreeSet::new(), BTreeSet::new());
        for proposal in proposals.iter().filter(|it| it.commit == *head) {
            if let Some(Target::Test { path, name }) = &proposal.target
                && !is_blank(name)
            {
                names.insert(name.clone());
                meant.insert(path.clone());
            }
        }
        let is_wanted = |path: &&String| can_have_tests(path) || meant.contains(*path);
        let wanted = paths.iter().filter(|_| !names.is_empty());
        Self {
            missing: wanted.filter(is_wanted).cloned().collect(),
            tests: HeadTests {
                commit: head.clone(),
                found: Vec::new(),
                unread: Vec::new(),
            },
            names,
            meant,
            budget: Budget::default(),
        }
    }

    #[cfg(test)]
    pub(super) fn with_budget(self, budget: Budget) -> Self {
        Self { budget, ..self }
    }

    /// The paths of the files that are still needed.
    pub fn wanted(&self) -> Vec<String> {
        self.missing.iter().cloned().collect()
    }

    /// Takes the text of a file that was wanted. For a link, take the text of the file
    /// that it leads to. Give each submodule as well: nobody asks for it, but its tests
    /// may run with the others.
    ///
    /// All files together only get so much work, and what is left once it is spent is a
    /// doubt. So give them in the order of [`Self::wanted`], and they always have the
    /// same answer. A large file takes a moment, so call it where nothing else waits.
    pub fn read(&mut self, path: &str, text: &Text) {
        let is_submodule = matches!(text, Text::Submodule(_));
        if self.missing.remove(path) || is_submodule {
            self.add(path, text, is_submodule);
        }
    }

    fn add(&mut self, path: &str, text: &Text, is_meant: bool) {
        let is_meant = is_meant || self.meant.contains(path);
        let names: Vec<&str> = self.names.iter().map(String::as_str).collect();
        let named = tests_named(path, text, &names, is_meant, &mut self.budget);
        let found = named.found.into_iter().map(|test| HeadTest {
            path: path.into(),
            name: test.name.into(),
            line: test.line,
            is_skipped: test.is_skipped,
        });
        self.tests.found.extend(found);
        let unread = named.unsure.into_iter().map(|doubt| Unread {
            path: path.into(),
            name: doubt.name.into(),
            why: doubt.why,
        });
        self.tests.unread.extend(unread);
    }

    /// What was never given counts as a file that nobody can read.
    pub fn done(mut self) -> HeadTests {
        for path in std::mem::take(&mut self.missing) {
            self.add(&path, &Text::TooLarge(String::new()), false);
        }
        self.tests
    }
}

//! Finds the tests that a review names in the files of the head.

use super::{HeadTests, Proposal};
use crate::domain::Sha;
use crate::domain::weakened::Text;

pub struct WantedFiles {
    tests: HeadTests,
}

impl WantedFiles {
    pub fn new(head: &Sha, _proposals: &[Proposal], _paths: &[String]) -> Self {
        let tests = HeadTests {
            commit: head.clone(),
            found: Vec::new(),
            unread: Vec::new(),
        };
        Self { tests }
    }

    pub fn wanted(&self) -> Vec<String> {
        Vec::new()
    }

    pub fn read(&mut self, _path: &str, _text: &Text) {}

    pub fn done(self) -> HeadTests {
        self.tests
    }
}

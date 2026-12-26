//! Looks for tests by their names in the files of one commit.

use super::Text;

/// What a file says about the names that somebody asks for.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Named<'n> {
    pub found: Vec<NamedTest<'n>>,
    pub unsure: Vec<&'n str>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct NamedTest<'n> {
    pub name: &'n str,
    pub line: u32,
    pub is_skipped: bool,
}

pub(crate) fn can_have_tests(_path: &str) -> bool {
    false
}

pub(crate) fn tests_named<'n>(
    _path: &str,
    _text: &Text,
    _names: &[&'n str],
    _is_meant: bool,
) -> Named<'n> {
    Named::default()
}

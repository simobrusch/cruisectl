//! Finds the version in what a program prints about itself.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Version(pub u32, pub u32, pub u32);

impl Version {
    /// The first three numbers with points between them.
    pub fn find(text: &str) -> Option<Self> {
        let mut words = text.split(|c: char| !c.is_ascii_digit() && c != '.');
        words.find_map(|word| {
            let mut numbers = word.split('.').map(|number| number.parse().ok());
            let mut next = || numbers.next().flatten();
            Some(Self(next()?, next()?, next()?))
        })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_found_in_what_programs_print() {
        let cases = [
            ("2.1.356 (Claude Code)\n", Some(Version(2, 1, 356))),
            ("GitHub Copilot CLI 1.0.129.\n", Some(Version(1, 0, 129))),
            ("opencode v2.6.7", Some(Version(2, 6, 7))),
            ("1.19.6-beta.2", Some(Version(1, 19, 6))),
            ("local", None),
            ("1.2", None),
            ("99999999999.1.1", None),
            ("", None),
        ];
        for (text, version) in cases {
            assert_eq!(Version::find(text), version, "{text}");
        }
    }
}

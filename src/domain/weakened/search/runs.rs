//! Whether some code runs, as far as the code itself says.

use super::super::scan::Scan;
use super::super::statements::{Fixed, fixed};

/// How deep blocks can lie in each other, and how long a chain of `else if` can be.
/// Beyond that, nobody can tell.
pub(super) const MAX_DEPTH: usize = 64;

/// How many skips, decorators or marks of one test or file are read.
pub(super) const MAX_SKIPS: usize = 64;

pub(super) type Range = (usize, usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Runs {
    Always,
    /// It depends on something that only a run knows.
    Sometimes,
    Never,
    /// Nobody can tell, and why.
    Unknown(&'static str),
}

pub(super) const TOO_MANY: Runs = Runs::Unknown("it has too many skips, marks or decorators");
pub(super) const TOO_DEEP: Runs = Runs::Unknown("its code lies in each other too deep");
const WORKED_OUT: Runs = Runs::Unknown("a condition is always the same, but has to be worked out");

impl Runs {
    /// Both have to run.
    pub(super) fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::Never, _) | (_, Self::Never) => Self::Never,
            (Self::Unknown(why), _) | (_, Self::Unknown(why)) => Self::Unknown(why),
            (Self::Sometimes, _) | (_, Self::Sometimes) => Self::Sometimes,
            (Self::Always, Self::Always) => Self::Always,
        }
    }

    /// One of them is enough.
    pub(super) fn or(self, other: Self) -> Self {
        self.not().and(other.not()).not()
    }

    pub(super) fn not(self) -> Self {
        match self {
            Self::Always => Self::Never,
            Self::Never => Self::Always,
            _ => self,
        }
    }

    /// What it means for a test that something decides whether the runner hears of it at
    /// all. Then a run can't show that it was left out.
    pub(super) fn registered(self) -> Self {
        match self {
            Self::Sometimes => Self::Unknown("a condition decides whether it is there"),
            _ => self,
        }
    }

    /// All of them have to run. It stops where more can't change the answer.
    pub(super) fn all(parts: impl IntoIterator<Item = Self>) -> Self {
        let mut all = Self::Always;
        for part in parts {
            all = all.and(part);
            if all == Self::Never {
                break;
            }
        }
        all
    }
}

/// The value of a condition.
pub(super) fn condition(scan: &Scan, (from, to): Range) -> Runs {
    match fixed(scan, from, to) {
        Some(Fixed::True) => Runs::Always,
        Some(Fixed::False) => Runs::Never,
        Some(Fixed::Either) => WORKED_OUT,
        None => Runs::Sometimes,
    }
}

/// The tokens on the level of the first one.
pub(super) fn on_level(scan: &Scan, (from, to): Range) -> impl Iterator<Item = usize> {
    std::iter::successors(Some(from), |&i| Some(scan.skip(i))).take_while(move |&i| i < to)
}

/// Goes back to the token before this one, or to the start of the bracket that ends
/// there.
pub(super) fn back(scan: &Scan, i: usize) -> Option<usize> {
    let before = i.checked_sub(1)?;
    let start = scan.partner(before).filter(|other| *other < before);
    Some(start.unwrap_or(before))
}

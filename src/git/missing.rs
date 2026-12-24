//! What the solution of a merge lacks of main, for the user or an agent.

use std::path::PathBuf;

use sha2::{Digest, Sha256};

use super::listing::Entry;
use super::moved::Spot;
use super::place::Lacks;
use crate::clean::clean;

/// More lines only make it harder to see what is wrong.
const MOST_IN_FILE: usize = 20;
const MOST_TOGETHER: usize = 200;
const LONGEST_LINE: usize = 200;

/// What main has changed in a file, but the solution of a merge doesn't have.
/// Hand it in to go on all the same: then this file may stay as it is now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingChange {
    /// As the solution calls it, or as main does if it isn't there.
    pub path: PathBuf,
    /// Git's ID of what is in the file now. `None` if the file isn't there.
    pub id: Option<String>,
    /// Main's file, or that of the merge if main has no file of this name. So a yes
    /// doesn't count for whatever main has there later.
    pub main: Option<Entry>,
    pub what: Missing,
    /// Where the solution has lines of main that aren't at their place. Whether they
    /// do the same there, only a reader can tell.
    pub moved_to: Vec<Spot>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Missing {
    Lines {
        /// In the order of the file. Never all of a long change.
        places: Vec<MissingLines>,
        /// How many lines are left out here.
        more: usize,
        /// Stands for all lines, also those that aren't shown.
        digest: String,
    },
    /// Main has deleted the file or given it another name, but it is still there.
    Deletion,
    /// Main has only changed the ends of the lines.
    LineEnds,
    /// Main has changed whether the file is a program or a link.
    Kind,
    /// Main has changed it, but its lines can't be shown or compared: it is empty,
    /// no text, too big, a submodule, or it looks like a key.
    Content,
    /// It took too long to compare the file, so it may lack nothing.
    TooLong,
    /// Nothing of main is gone by this, but it can change what main's lines do: a
    /// file that was in no conflict isn't as Git has merged it, or lines that neither
    /// side has are right before one of main.
    Besides {
        /// `removed` are lines that neither side has, and `added` those that Git has
        /// merged, but that aren't there. None if only something else is different,
        /// or if they can't be shown.
        places: Vec<MissingLines>,
        more: usize,
        digest: String,
    },
}

/// The lines are text of the repo, not ours: an agent or a stranger can have
/// written them. They are cleaned for the terminal, and long ones are cut off.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MissingLines {
    /// Where it is in the file as it is now, from 1.
    pub line: usize,
    /// Both sides had changed this place.
    pub was_in_conflict: bool,
    /// Lines of main that aren't there.
    pub added: Vec<String>,
    /// Lines that main has deleted, but that are still there, or our version of them.
    pub removed: Vec<String>,
}

/// One place before it is shown.
#[derive(Clone, Debug)]
pub(super) struct Found<'a> {
    pub line: usize,
    pub was_in_conflict: bool,
    pub lacks: Lacks<'a>,
}

/// The same for the same lines at the same places.
fn digest(found: &[Found<'_>]) -> String {
    let mut all = Sha256::new();
    for place in found {
        let kind = u8::from(place.was_in_conflict);
        all.update(place.line.to_le_bytes());
        for (side, lines) in [(0, &place.lacks.added), (2, &place.lacks.removed)] {
            for line in lines {
                all.update([side + kind]);
                all.update(line.len().to_le_bytes());
                all.update(line);
            }
        }
    }
    let bytes = all.finalize();
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The lines of one file that are missing.
pub(super) fn shown(found: Vec<Found<'_>>) -> Missing {
    let digest = digest(&found);
    let (places, more) = cut_off(found);
    Missing::Lines {
        places,
        more,
        digest,
    }
}

/// The same for lines that are only different from what Git has merged.
pub(super) fn shown_besides(found: Vec<Found<'_>>) -> Missing {
    let digest = digest(&found);
    let (places, more) = cut_off(found);
    Missing::Besides {
        places,
        more,
        digest,
    }
}

/// Cuts off what is too much for one file, and says how many lines that is.
fn cut_off(mut found: Vec<Found<'_>>) -> (Vec<MissingLines>, usize) {
    found.sort_by_key(|place| place.line);
    let mut left = MOST_IN_FILE;
    let mut more = 0;
    let mut take = |lines: &[&[u8]]| {
        let taken = lines.len().min(left);
        left -= taken;
        more += lines.len() - taken;
        lines[..taken].iter().map(|line| readable(line)).collect()
    };
    let places = found.iter().map(|place| MissingLines {
        line: place.line,
        was_in_conflict: place.was_in_conflict,
        added: take(&place.lacks.added),
        removed: take(&place.lacks.removed),
    });
    let mut places: Vec<MissingLines> = places.collect();
    places.retain(|place| !place.added.is_empty() || !place.removed.is_empty());
    (places, more)
}

/// The same for all files together. Each file stays, if only with its name.
pub(super) fn limited(mut changes: Vec<MissingChange>) -> Vec<MissingChange> {
    let mut left = MOST_TOGETHER;
    for change in &mut changes {
        let (Missing::Lines { places, more, .. } | Missing::Besides { places, more, .. }) =
            &mut change.what
        else {
            continue;
        };
        for lines in places
            .iter_mut()
            .flat_map(|place| [&mut place.added, &mut place.removed])
        {
            let all = lines.len();
            lines.truncate(left);
            left -= lines.len();
            *more += all - lines.len();
        }
        places.retain(|place| !place.added.is_empty() || !place.removed.is_empty());
    }
    changes
}

/// The space at the start says where a line belongs, but [`clean`] keeps it.
fn readable(line: &[u8]) -> String {
    let line = clean(&String::from_utf8_lossy(line));
    let line = line.trim_end();
    if line.chars().count() <= LONGEST_LINE {
        return line.to_string();
    }
    line.chars().take(LONGEST_LINE - 1).chain(['…']).collect()
}

#[cfg(test)]
mod tests {
    use super::super::hunks::lines;
    use super::*;

    fn found<'a>(line: usize, added: &'a [u8], removed: &'a [u8]) -> Found<'a> {
        Found {
            line,
            was_in_conflict: false,
            lacks: Lacks {
                added: lines(added),
                removed: lines(removed),
                joined: Vec::new(),
            },
        }
    }

    #[test]
    fn hostile_text_is_cleaned_and_cut_off() {
        let long = "x".repeat(300);
        let text = format!("\tred\u{1b}[31m \u{202e}\r\n{long}");

        let shown = shown(vec![found(3, text.as_bytes(), b"\xff")]);

        let Missing::Lines {
            places, more: 0, ..
        } = shown
        else {
            panic!("{shown:?}");
        };
        assert_eq!(places[0].added[0], " red[31m");
        assert_eq!(places[0].added[1], "x".repeat(199) + "…");
        assert_eq!(places[0].removed, ["\u{fffd}"]);
    }

    #[test]
    fn what_is_left_out_is_counted() {
        let many = "a\n".repeat(15);
        let places = [found(9, many.as_bytes(), b""), found(2, b"b", b"c")];

        let one = shown(places.to_vec());

        let Missing::Lines {
            places, more: 0, ..
        } = &one
        else {
            panic!("{one:?}");
        };
        assert_eq!((places[0].line, places[1].added.len()), (2, 15));
        let more = "a\n".repeat(33);
        let more = shown(vec![found(1, more.as_bytes(), b"")]);
        assert!(matches!(more, Missing::Lines { more: 13, .. }));
        let change = |what: &Missing| MissingChange {
            path: "a".into(),
            id: None,
            main: None,
            what: what.clone(),
            moved_to: Vec::new(),
        };
        let all = limited(vec![change(&more); 12]);
        let left = all.iter().filter_map(|change| match &change.what {
            Missing::Lines { places, more, .. } => Some((places.len(), *more)),
            _ => None,
        });
        let left: Vec<(usize, usize)> = left.collect();
        assert_eq!(left[9..], [(1, 13), (0, 33), (0, 33)]);
    }

    #[test]
    fn lines_that_are_not_shown_count_too() {
        let of = |line, last: &str| {
            let text = "a\n".repeat(40) + last;
            digest(&[found(line, text.as_bytes(), b"")])
        };
        assert_eq!(of(1, "b"), of(1, "b"));
        assert_ne!(of(1, "b"), of(1, "c"));
        assert_ne!(of(1, "b"), of(2, "b"));
        assert_ne!(
            digest(&[found(1, b"a", b"")]),
            digest(&[found(1, b"", b"a")])
        );
    }
}

//! Counts what a commit adds or changes, without a list of its files.
//!
//! A folder can have the same folder in it many times, and that one again. A few
//! small objects are then billions of files for every command that lists them.
//! So folders that are the same are read once for each level, and counted as
//! often as they are there. What was in the same place before doesn't count, and
//! isn't even read. At the limit, the reading stops.

use std::collections::HashMap;
use std::iter::once;

use super::error::{GitError, TooBig};
use super::folders::{Entries, Folders, Id};
use super::sizes::Limits;

/// A commit is compared with so many others. More only come from many merges,
/// and the newest have nearly all that the others have.
const MOST_BASES: usize = 8;

/// What a commit adds or changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Changes {
    /// Files and folders.
    pub entries: u64,
    /// The length of all their paths together, which Git keeps in memory.
    pub paths: u64,
}

impl Changes {
    pub fn fit(self, limits: Limits) -> bool {
        self.entries <= limits.entries && self.paths <= limits.paths
    }

    pub fn and(self, other: Self) -> Self {
        Self {
            entries: self.entries.saturating_add(other.entries),
            paths: self.paths.saturating_add(other.paths),
        }
    }
}

/// A folder that is not at the remote in this place.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    folder: Id,
    /// What is there in the commits that it is compared with.
    bases: Box<[Id]>,
    times: u64,
    /// The length of the paths to it, together.
    paths: u64,
}

/// Each once, and not too many.
pub(super) fn few(ids: impl IntoIterator<Item = Id>) -> Vec<Id> {
    let mut few: Vec<Id> = Vec::new();
    for id in ids {
        if few.len() < MOST_BASES && !few.contains(&id) {
            few.push(id);
        }
    }
    few
}

/// What was compared already, first the files of a commit, then its `bases`. Many
/// commits can take turns with the same long lists.
pub(super) type Known = HashMap<(Id, Vec<Id>), Option<Changes>>;

/// How a commit with these files is different from all of `bases`. `None` if
/// that is over a limit, which has to be the same for all in `known`.
pub(super) async fn changes(
    source: &mut (impl Folders + Send),
    known: &mut Known,
    root: Id,
    bases: &[Id],
    limits: Limits,
) -> Result<Option<Changes>, GitError> {
    let question = (root, bases.to_vec());
    if let Some(answer) = known.get(&question) {
        return Ok(*answer);
    }
    let answer = compare_all(source, root, bases, limits).await?;
    known.insert(question, answer);
    Ok(answer)
}

async fn compare_all(
    source: &mut (impl Folders + Send),
    root: Id,
    bases: &[Id],
    limits: Limits,
) -> Result<Option<Changes>, GitError> {
    let mut all = Changes::default();
    if bases.contains(&root) {
        return Ok(Some(all));
    }
    let mut level = vec![Place {
        folder: root,
        bases: bases.into(),
        times: 1,
        paths: 0,
    }];
    while !level.is_empty() {
        let mut next = Vec::new();
        let mut places = level.iter();
        let mut contents = Vec::new();
        let ids = level.iter().flat_map(|x| once(&x.folder).chain(&x.bases));
        let ids: Vec<Id> = ids.copied().collect();
        let length = source.length();
        let read = source.read(&ids, |content| {
            contents.push(content);
            let Some(place) = places.as_slice().first() else {
                return Ok(());
            };
            if contents.len() <= place.bases.len() {
                return Ok(());
            }
            places.next();
            compare(place, &contents, length, &mut all, &mut next).ok_or_else(broken)?;
            contents.clear();
            // More of them would change nothing.
            if all.fit(limits) {
                Ok(())
            } else {
                Err(TooBig::Files.into())
            }
        });
        match read.await {
            Err(GitError::TooBig(TooBig::Files)) => return Ok(None),
            read => read?,
        }
        level = merged(next);
    }
    Ok(Some(all))
}

fn broken() -> GitError {
    GitError::Failed("a folder in a commit makes no sense".to_string())
}

/// Adds what is in a folder and in none of those that it is compared with.
/// `contents` has the folder first. `None` if it makes no sense.
fn compare(
    place: &Place,
    contents: &[Vec<u8>],
    length: usize,
    all: &mut Changes,
    next: &mut Vec<Place>,
) -> Option<()> {
    let (folder, bases) = contents.split_first()?;
    let mut entries = Entries::new(folder, length);
    let bases = bases
        .iter()
        .map(|base| Entries::new(base, length).peekable());
    let mut bases: Vec<_> = bases.collect();
    for entry in entries.by_ref() {
        let mut is_known = false;
        let mut inside = Vec::new();
        for base in &mut bases {
            // Both are sorted. If the one of the agent isn't, more counts.
            while base.next_if(|old| old.order(&entry).is_lt()).is_some() {}
            if let Some(old) = base.next_if(|old| old.order(&entry).is_eq()) {
                is_known |= old == entry;
                inside.extend(old.folder());
            }
        }
        if is_known {
            continue;
        }
        let name = place.times.saturating_mul(entry.name.len() as u64 + 1);
        let paths = place.paths.saturating_add(name);
        *all = all.and(Changes {
            entries: place.times,
            paths,
        });
        if let Some(folder) = entry.folder() {
            next.push(Place {
                folder,
                bases: few(inside).into(),
                times: place.times,
                paths,
            });
        }
    }
    entries.is_done().then_some(())
}

/// Folders that are the same count together from here on.
fn merged(mut places: Vec<Place>) -> Vec<Place> {
    places.sort_unstable_by(|a, b| (&a.folder, &a.bases).cmp(&(&b.folder, &b.bases)));
    places.dedup_by(|one, kept| {
        let is_same = one.folder == kept.folder && one.bases == kept.bases;
        if is_same {
            kept.times = kept.times.saturating_add(one.times);
            kept.paths = kept.paths.saturating_add(one.paths);
        }
        is_same
    });
    places
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Limits = Limits {
        file: u64::MAX,
        other: u64::MAX,
        together: u64::MAX,
        entries: u64::MAX,
        paths: u64::MAX,
    };

    /// IDs have four bytes here.
    #[derive(Default)]
    struct Made {
        folders: HashMap<Id, Vec<u8>>,
        read: usize,
    }

    impl Made {
        /// `(name, id)`, where a name with a `/` is a folder.
        fn add<'a>(&mut self, id: u32, entries: impl IntoIterator<Item = (&'a str, u32)>) {
            let entries = entries.into_iter().flat_map(|(name, id)| {
                let (mode, name) = match name.strip_suffix('/') {
                    Some(name) => ("40000", name),
                    None => ("100644", name),
                };
                let facts = format!("{mode} {name}\0").into_bytes();
                [facts, id.to_be_bytes().to_vec()].concat()
            });
            self.folders.insert(id_of(id), entries.collect());
        }

        async fn count(&mut self, root: u32, bases: &[u32], limits: Limits) -> Option<Changes> {
            let bases: Vec<Id> = bases.iter().copied().map(id_of).collect();
            let known = &mut Known::new();
            let counted = changes(self, known, id_of(root), &bases, limits).await;
            counted.expect("should make sense")
        }
    }

    impl Folders for Made {
        fn length(&self) -> usize {
            4
        }

        async fn read(
            &mut self,
            ids: &[Id],
            mut each: impl FnMut(Vec<u8>) -> Result<(), GitError> + Send,
        ) -> Result<(), GitError> {
            tokio::task::yield_now().await;
            for id in ids {
                self.read += 1;
                each(self.folders[id].clone())?;
            }
            Ok(())
        }
    }

    fn id_of(id: u32) -> Id {
        super::super::folders::padded(&id.to_be_bytes())
    }

    fn of(entries: u64, paths: u64) -> Changes {
        Changes { entries, paths }
    }

    #[tokio::test]
    async fn a_folder_counts_as_often_as_it_is_there() {
        let mut made = Made::default();
        made.add(1, [("a/", 2), ("b/", 2), ("f", 9)]);
        made.add(2, [("x", 9), ("y", 9), ("z", 9)]);

        let counted = made.count(1, &[], ALL).await;

        // `f`, `a`, `b`, and three times each of `a/x` and `b/x`.
        assert_eq!(counted, Some(of(9, 3 * 2 + 6 * 4)));
        assert_eq!(made.read, 2);
    }

    #[tokio::test]
    async fn very_deep_folders_can_be_counted() {
        let last = 200_000;
        let mut made = Made::default();
        for at in 0..last {
            made.add(at, [("a/", at + 1), ("b/", at + 1)]);
        }
        made.add(last, [("f", 9)]);

        assert_eq!(made.count(0, &[], ALL).await, Some(of(u64::MAX, u64::MAX)));
        made.read = 0;
        let limits = Limits {
            entries: 1000,
            ..ALL
        };
        assert_eq!(made.count(0, &[], limits).await, None);
        assert_eq!(made.read, 9, "each level has twice as many");
    }

    /// Only the paths are too long here.
    #[tokio::test]
    async fn a_long_way_down_ends_at_the_limit_for_paths() {
        let mut made = Made::default();
        for at in 0..10_000 {
            made.add(at, [("a/", at + 1)]);
        }
        let limits = Limits {
            paths: 1000 * 1000,
            ..ALL
        };

        assert_eq!(made.count(0, &[], limits).await, None);
        assert_eq!(made.read, 1000);
    }

    #[tokio::test]
    async fn reading_stops_at_the_limit() {
        let mut made = Made::default();
        let names: Vec<String> = (0..10_000).map(|at| format!("{at:05}")).collect();
        let lists: Vec<String> = (0..200).map(|at| format!("{at:03}/")).collect();
        for list in 1..=200 {
            made.add(list, names.iter().map(|name| (name.as_str(), list)));
        }
        made.add(0, lists.iter().map(String::as_str).zip(1..));
        let limits = Limits {
            entries: 100_000,
            ..ALL
        };

        assert_eq!(made.count(0, &[], limits).await, None);
        assert_eq!(made.read, 1 + 10);
    }

    #[tokio::test]
    async fn commits_that_take_turns_are_read_once() {
        let mut made = Made::default();
        made.add(1, [("a", 1), ("b", 1), ("c", 1)]);
        made.add(2, [("a", 2), ("b", 2), ("c", 1)]);
        let mut known = Known::new();
        for commit in 0..100 {
            let (root, base) = (1 + commit % 2, 2 - commit % 2);
            let counted = changes(&mut made, &mut known, id_of(root), &[id_of(base)], ALL).await;
            assert_eq!(counted, Ok(Some(of(2, 4))));
        }
        assert_eq!(made.read, 4, "both, in both directions");
    }

    /// Reading one that isn't there would fail.
    #[tokio::test]
    async fn what_was_there_before_is_not_even_read() {
        let mut made = Made::default();
        made.add(1, [("a", 9), ("big/", 100), ("src/", 2)]);
        made.add(2, [("deep/", 101), ("x", 9), ("y", 9)]);
        made.add(3, [("big/", 100), ("src/", 4)]);
        made.add(4, [("deep/", 101), ("x", 8), ("y", 9), ("z", 9)]);

        // `a` is gone, and `src`, `src/x` and `src/z` are not as before.
        let counted = made.count(3, &[1], ALL).await;
        assert_eq!(counted, Some(of(3, 4 + 6 + 6)));
        assert_eq!(made.count(1, &[1], ALL).await, Some(of(0, 0)));
    }

    #[tokio::test]
    async fn what_was_there_before_counts_in_another_place() {
        let mut made = Made::default();
        made.add(1, [("big/", 2)]);
        made.add(2, [("x", 9), ("y", 9)]);
        made.add(3, [("big/", 2), ("more/", 2), ("moved/", 1)]);

        // `more` with two files, and `moved` with `big` and its two.
        let counted = made.count(3, &[1], ALL).await;
        assert_eq!(counted.expect("fits").entries, 3 + 4);
    }

    #[tokio::test]
    async fn a_file_in_the_place_of_a_folder_is_another_one() {
        let mut made = Made::default();
        made.add(1, [("a.b", 9), ("a/", 2), ("b", 9)]);
        made.add(2, [("x", 9)]);
        made.add(3, [("a", 2), ("a.b", 9), ("b/", 2)]);

        assert_eq!(made.count(3, &[1], ALL).await, Some(of(3, 2 + 2 + 4)));
    }

    #[tokio::test]
    async fn a_merge_has_only_what_neither_side_has() {
        let mut made = Made::default();
        made.add(1, [("src/", 11)]);
        made.add(2, [("src/", 12)]);
        made.add(3, [("src/", 13)]);
        made.add(11, [("a", 1), ("b", 1), ("c", 1)]);
        made.add(12, [("a", 2), ("b", 2), ("c", 1)]);
        made.add(13, [("a", 1), ("b", 2), ("c", 3)]);

        assert_eq!(made.count(3, &[1, 2], ALL).await, Some(of(2, 4 + 6)));
    }

    /// Git would refuse it, but only later.
    #[tokio::test]
    async fn names_that_are_there_twice_or_not_sorted_count() {
        let mut made = Made::default();
        made.add(1, [("a/", 2), ("b", 9), ("c", 9)]);
        made.add(2, [("x", 9)]);
        made.add(3, [("a/", 2), ("a/", 2), ("c", 9), ("b", 9)]);

        assert_eq!(made.count(3, &[1], ALL).await, Some(of(3, 2 + 4 + 2)));
    }

    #[tokio::test]
    async fn half_an_entry_is_an_error() {
        let mut made = Made::default();
        made.folders.insert(id_of(1), b"100644 a\0\x01".to_vec());

        let counted = changes(&mut made, &mut Known::new(), id_of(1), &[], ALL).await;

        assert!(matches!(counted, Err(GitError::Failed(_))), "{counted:?}");
    }
}

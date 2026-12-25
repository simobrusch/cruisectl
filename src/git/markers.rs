//! Finds the marks that a merge leaves in a file.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::blobs::{ALL, Blob, read_blobs};
use super::differ::{Change, differ};
use super::error::GitError;
use super::repo::Commit;
use super::stand_in::StandIn;
use super::tree::Tree;

/// How long the marks are, unless a repo has set `conflict-marker-size`.
const USUAL: usize = 7;
/// Shorter ones are found in many texts.
const SHORTEST: usize = 3;

/// A file with marks of a conflict that wasn't there before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkedFile {
    pub path: PathBuf,
    /// Git's ID of the content.
    pub id: String,
    /// This is a conflict that someone has to solve: the merge has left it in this
    /// file, or a mark names a commit. Otherwise it can be an example.
    pub is_conflict: bool,
}

impl MarkedFile {
    /// What to hand in after the user has said that these marks are examples, as
    /// in a manual or a test. Only the user can say so, never an agent. `None`
    /// for a conflict.
    pub fn as_examples(&self) -> Option<ExampleMarks> {
        (!self.is_conflict).then(|| ExampleMarks::saved(self.path.clone(), self.id.clone()))
    }
}

/// The user has agreed to the marks in this file. It counts for this content
/// only, and never for a file that was in conflict in the merge that is open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExampleMarks {
    path: PathBuf,
    id: String,
}

impl ExampleMarks {
    /// One that the user has given before, after a new start of the program.
    pub fn saved(path: PathBuf, id: String) -> Self {
        Self { path, id }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Git's ID of the content.
    pub fn id(&self) -> &str {
        &self.id
    }

    fn fits(&self, file: &MarkedFile) -> bool {
        !file.is_conflict && file.path == self.path && file.id == self.id
    }
}

/// How many lines of a file are marks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Marks {
    /// With a name behind them, as Git writes them.
    named: usize,
    /// This can be a title too.
    middles: usize,
    /// Those that name a commit by its whole ID, as our merges do.
    commits: usize,
}

fn count(text: &[u8]) -> Marks {
    let mut marks = Marks::default();
    // Marks of another length since the last begin of that length.
    let mut open: HashMap<usize, (usize, bool)> = HashMap::new();
    for line in text.split(|byte| *byte == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let Some((sign, length, name)) = mark(line) else {
            continue;
        };
        if length == USUAL {
            marks.named += usize::from(sign != b'=');
            marks.middles += usize::from(sign == b'=');
            marks.commits += usize::from(sign != b'|' && names_commit(name));
            continue;
        }
        match (sign, open.get_mut(&length)) {
            (b'<', _) => {
                open.insert(length, (1, false));
            }
            (b'|', Some((count, _))) => *count += 1,
            (b'=', Some((_, has_middle))) => *has_middle = true,
            (b'>', Some((count, has_middle))) if *has_middle || length > USUAL => {
                marks.named += *count + 1;
                open.remove(&length);
            }
            _ => {}
        }
    }
    marks
}

/// The sign that a mark is made of, how often it is there, and the name after it.
fn mark(line: &[u8]) -> Option<(u8, usize, &[u8])> {
    let sign = *line.first().filter(|sign| b"<|=>".contains(sign))?;
    let length = line.iter().take_while(|byte| **byte == sign).count();
    let rest = &line[length..];
    let name = if sign == b'=' {
        rest.is_empty().then_some(rest)
    } else {
        rest.strip_prefix(b" ").filter(|name| !name.is_empty())
    };
    name.filter(|_| length >= SHORTEST)
        .map(|name| (sign, length, name))
}

fn names_commit(name: &[u8]) -> bool {
    let id = name.split(|byte| *byte == b':').next().unwrap_or_default();
    std::str::from_utf8(id).is_ok_and(|id| Commit::parse(id).is_some())
}

/// The files in `new` that have more marks in them than in any of `olds`. A file
/// that is as in one of those has none of its own.
///
/// In the files `in_conflict`, a middle on its own is enough. Those that the user
/// has agreed to are left out.
pub(super) async fn marked(
    own: &StandIn<'_>,
    olds: &[&str],
    new: &Tree,
    in_conflict: &[PathBuf],
    examples: &[ExampleMarks],
) -> Result<Vec<MarkedFile>, GitError> {
    let mut files: HashMap<PathBuf, (String, Vec<String>)> = HashMap::new();
    let mut before = HashSet::new();
    for (at, old) in olds.iter().enumerate() {
        let how = ["--ignore-submodules=all", "-M", "-l1000"];
        let changes = differ(own, old, new.as_str(), &how).await?;
        let known = changes.iter().filter(|change| change.was_there());
        before.extend(known.map(|change| change.old_id.clone()));
        let changes = changes.into_iter().filter(Change::is_there);
        let mut changes: HashMap<PathBuf, Change> = changes
            .map(|change| (change.path.clone(), change))
            .collect();
        if at == 0 {
            let first = changes.into_iter();
            files = first
                .map(|(path, x)| (path, (x.id, vec![x.old_id])))
                .collect();
            continue;
        }
        files.retain(|path, _| changes.contains_key(path));
        for (path, (_, olds)) in &mut files {
            olds.extend(changes.remove(path).map(|change| change.old_id));
        }
    }
    // A file that only moved is none that somebody changed.
    files.retain(|_, (id, _)| !before.contains(id));
    let mut files: Vec<(PathBuf, (String, Vec<String>))> = files.into_iter().collect();
    files.sort();
    let mut found = find(own, files, in_conflict).await?;
    found.retain(|file| !examples.iter().any(|known| known.fits(file)));
    Ok(found)
}

async fn find(
    own: &StandIn<'_>,
    files: Vec<(PathBuf, (String, Vec<String>))>,
    in_conflict: &[PathBuf],
) -> Result<Vec<MarkedFile>, GitError> {
    // Each file is followed by its old versions.
    let ids = files
        .iter()
        .flat_map(|(_, (new, olds))| [new].into_iter().chain(olds));
    let ids = ids.cloned().collect();
    let marks = read_blobs(own, ids, ALL, |_, blob| match blob {
        Blob::Whole(text) => count(&text),
        Blob::NotRead(_) => Marks::default(),
    });
    let mut marks = marks.await?.into_iter();
    let mut found = Vec::new();
    for (path, (id, olds)) in files {
        let new = marks.next().unwrap_or_default();
        let olds: Vec<Marks> = marks.by_ref().take(olds.len()).collect();
        let most = |of: fn(&Marks) -> usize| olds.iter().map(of).max().unwrap_or(0);
        let has_middle = new.middles > most(|marks| marks.middles);
        let was_in_conflict = in_conflict.contains(&path);
        if new.named > most(|marks| marks.named) || (has_middle && was_in_conflict) {
            let names_commit = new.commits > most(|marks| marks.commits);
            found.push(MarkedFile {
                path,
                id,
                is_conflict: was_in_conflict || names_commit,
            });
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_lines_as_git_writes_them_are_marks() {
        let named = |text: &str| count(text.as_bytes()).named;
        assert_eq!(named("<<<<<<< a\n=======\n>>>>>>> b"), 2);
        assert_eq!(named("<<<<<<< a\r\n||||||| c\r\n>>>>>>> b:s.rs\r\n"), 3);
        assert_eq!(named("<<<<<<<\n>>>>>>>\n<<<<<<< \n<<<<<<<< a\n"), 0);
        assert_eq!(named(" <<<<<<< a\n>>>>>> b\n\"<<<<<<< a\n"), 0);
        assert_eq!(count(b"=======\r\n========\n=======").middles, 2);
    }

    #[test]
    fn marks_of_another_size_need_a_begin_and_an_end() {
        let text = |sign: &str, name: &str, size| sign.repeat(size) + name + "\n";
        let conflict = |size| {
            let (begin, end) = (text("<", " a", size), text(">", " b", size));
            begin + "1\n" + &text("=", "", size) + "2\n" + &end
        };
        let named = |text: &str| count(text.as_bytes()).named;
        for size in [3, 6, 7, 8, 32] {
            assert_eq!(named(&conflict(size)), 2, "{size}");
        }
        let with_base = conflict(32).replacen("1\n", &text("|", " c", 32), 1);
        assert_eq!(named(&with_base), 3);
        // A half solved one, which is only sure if it is long.
        let without_middle = |size| text("<", " a", size) + &text(">", " b", size);
        assert_eq!(
            (named(&without_middle(8)), named(&without_middle(4))),
            (2, 0)
        );
        let other = text("<", " a", 9) + &text(">", " b", 8);
        assert_eq!((named(&other), named("< a\n=\n> b\n")), (0, 0));
    }

    #[test]
    fn only_a_whole_id_names_a_commit() {
        let id = "a1".repeat(20);
        let commits = |text: &str| count(text.as_bytes()).commits;
        assert_eq!(commits(&format!("<<<<<<< {id}\n>>>>>>> {id}:a.rs")), 2);
        assert_eq!(commits("<<<<<<< HEAD\n>>>>>>> a1a1a1a"), 0);
    }
}

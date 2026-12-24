//! Finds the marks that a merge leaves in a file.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use super::blobs::{ALL, Blob, read_blobs};
use super::differ::{Change, differ};
use super::error::GitError;
use super::stand_in::StandIn;
use super::tree::Tree;

/// Git writes a name after each of these.
const NAMED: [&[u8]; 3] = [b"<<<<<<< ", b"||||||| ", b">>>>>>> "];
/// This can be a title too.
const MIDDLE: &[u8] = b"=======";

/// How many lines of a file are marks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Marks {
    named: usize,
    middles: usize,
}

fn count(text: &[u8]) -> Marks {
    let mut marks = Marks::default();
    for line in text.split(|byte| *byte == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let is_named = NAMED
            .iter()
            .any(|mark| line.starts_with(mark) && line.len() > mark.len());
        marks.named += usize::from(is_named);
        marks.middles += usize::from(line == MIDDLE);
    }
    marks
}

/// The files in `new` that have more marks in them than in any of `olds`. A file
/// that is as in one of those has none of its own.
///
/// In the files `in_conflict`, a middle on its own is enough.
pub(super) async fn marked(
    own: &StandIn<'_>,
    olds: &[&str],
    new: &Tree,
    in_conflict: &[PathBuf],
) -> Result<Vec<PathBuf>, GitError> {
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
    find(own, files, in_conflict).await
}

async fn find(
    own: &StandIn<'_>,
    files: Vec<(PathBuf, (String, Vec<String>))>,
    in_conflict: &[PathBuf],
) -> Result<Vec<PathBuf>, GitError> {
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
    for (path, (_, olds)) in files {
        let new = marks.next().unwrap_or_default();
        let olds: Vec<Marks> = marks.by_ref().take(olds.len()).collect();
        let most = |of: fn(&Marks) -> usize| olds.iter().map(of).max().unwrap_or(0);
        let has_middle = new.middles > most(|marks| marks.middles);
        if new.named > most(|marks| marks.named) || (has_middle && in_conflict.contains(&path)) {
            found.push(path);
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
}

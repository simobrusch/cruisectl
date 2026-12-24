//! What would be lost if files of a work folder were written.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::differ::{Change, SUBMODULE};
use super::error::GitError;
use super::files::on_disk;
use super::refused::Refused;
use super::tree::Files;
use super::walk::Place;
use super::work_folder::WorkFolder;

/// Fails if a file is in the way that isn't in `files`. Returns those that the
/// user has hidden from Git and that are not there.
pub(super) async fn check_way(
    folder: &WorkFolder,
    files: &Files,
    changes: &[Change],
) -> Result<HashSet<PathBuf>, GitError> {
    let root = folder.path.clone();
    let changes = changes.to_vec();
    let hidden: HashSet<PathBuf> = files.hidden.iter().cloned().collect();
    on_disk(move || {
        let place = Place::open(&root).map_err(|error| GitError::file(&root, &error))?;
        let known: HashSet<&Path> = changes
            .iter()
            .filter(|change| change.was_there())
            .map(|change| change.path.as_path())
            .collect();
        let (mut way, mut absent) = (Vec::new(), HashSet::new());
        for change in &changes {
            let path = &change.path;
            if hidden.contains(path) {
                if place.has(path) {
                    way.push(path.clone());
                } else {
                    absent.insert(path.clone());
                }
            } else if change.is_there() && !(change.kind == SUBMODULE && is_folder(&place, path)) {
                way.extend(in_the_way(&place, path, &known));
            }
        }
        way.sort();
        way.dedup();
        if way.is_empty() {
            return Ok(absent);
        }
        Err(Refused::InTheWay(way).into())
    })
    .await
}

/// A submodule can use the folder that is there, and what is in it stays.
fn is_folder(place: &Place, path: &Path) -> bool {
    place.entry(path).is_ok_and(|entry| entry.is_folder)
}

/// What is at this path, above it and below it, and isn't `known`.
fn in_the_way(place: &Place, path: &Path, known: &HashSet<&Path>) -> Vec<PathBuf> {
    let is_folder = |path: &Path| is_folder(place, path);
    let mut above: Vec<&Path> = path.ancestors().skip(1).collect();
    above.reverse();
    for folder in above.into_iter().filter(|path| *path != Path::new("")) {
        if !place.has(folder) {
            return Vec::new();
        }
        if !is_folder(folder) {
            let folder = Some(folder).filter(|path| !known.contains(path));
            return folder.map(Path::to_path_buf).into_iter().collect();
        }
    }
    if known.contains(path) && !is_folder(path) {
        return Vec::new();
    }
    if !is_folder(path) {
        let path = Some(path).filter(|path| place.has(path));
        return path.map(Path::to_path_buf).into_iter().collect();
    }
    let mut found = Vec::new();
    let walked = place.below(path).and_then(|folder| {
        folder.walk(&mut |entry| {
            let file = path.join(&entry.path);
            if !entry.is_folder && !known.contains(file.as_path()) {
                found.push(file);
            }
        })
    });
    if walked.is_err() {
        // Nobody can tell what is in there.
        found.push(path.to_path_buf());
    }
    found
}

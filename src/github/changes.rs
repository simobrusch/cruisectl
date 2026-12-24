//! The changed files of a pull request.

use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use tokio::time::Instant;

use super::error::Failed;
use super::line::WHOLE_READ_OF_USER;
use super::log_text::tidy;
use super::patch::patch;
use super::reader::Reader;
use crate::domain::{ChangeBody, ChangeKind, Changes, FileChange, Hunk, PrId, Sha};
use crate::http::aside::aside;

/// GitHub lists no more.
const MOST_FILES: usize = 3000;
/// All lines together have to go through a socket at once, with room for their
/// numbers and for quotes, and the screen keeps them. Files that would be too
/// much come without lines.
const MOST_ROWS: usize = 50_000;
/// In bytes.
const MOST_TEXT: usize = 4 * 1024 * 1024;
/// How often the files are read if somebody pushes meanwhile.
const TRIES: usize = 2;
/// What is left for the question whether somebody pushed meanwhile. Without its
/// answer all files would be lost.
const LAST_QUESTION: Duration = Duration::from_secs(6);
/// How long a list stays cut before it is read again.
const PAUSE: Duration = Duration::from_secs(10 * 60);
/// What Git calls a file without content.
const EMPTY: &str = "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391";

#[derive(Clone, Deserialize)]
struct Pull {
    head: Commit,
    base: Commit,
    changed_files: usize,
}

impl Pull {
    /// What its files depend on: the same commit against another base changes
    /// something else.
    fn mark(&self) -> String {
        format!("{}...{}", self.base.sha, self.head.sha)
    }
}

#[derive(Clone, Deserialize)]
struct Commit {
    sha: String,
}

/// A file as GitHub describes it.
#[derive(Deserialize)]
struct Listed {
    filename: String,
    previous_filename: Option<String>,
    status: String,
    additions: u32,
    deletions: u32,
    sha: Option<String>,
    patch: Option<String>,
}

/// What was read, for the next look.
#[derive(Clone)]
struct Kept {
    changes: Changes,
    /// About how many bytes it takes.
    size: usize,
    /// When to try again to get more. None if there is no more to get for these
    /// commits.
    again: Option<Instant>,
}

impl Kept {
    fn is_due(&self) -> bool {
        self.again.is_some_and(|again| Instant::now() >= again)
    }

    fn has_less_than(&self, other: &Self) -> bool {
        self.changes.is_cut && self.changes.files.len() < other.changes.files.len()
    }

    /// The same, but the next try has to wait again.
    fn for_later(&self) -> Self {
        Self {
            again: Some(Instant::now() + PAUSE),
            ..self.clone()
        }
    }
}

enum Read {
    Done(Kept),
    /// Somebody pushed meanwhile.
    Moved(Pull),
}

/// If nobody pushed since the last look, this costs one request.
pub(super) async fn read(on: &Reader, pr: &PrId) -> Result<Changes, Failed> {
    let Some((owner, name)) = pr.repo.split_once('/') else {
        return Err(Failed::Refused("This repo has no owner.".into()));
    };
    let number = pr.number.to_string();
    let at = ["repos", owner, name, "pulls", &number, "files"];
    let end = Instant::now() + WHOLE_READ_OF_USER;
    let end_of_files = end - LAST_QUESTION;
    let on = on.until(end);
    let mut pull = newest(&on, &at).await?;
    for round in 0..TRIES {
        let mark = pull.mark();
        let known = on.kept::<Kept>(&at, &mark);
        if let Some(known) = known.as_ref().filter(|known| !known.is_due()) {
            return Ok(known.changes.clone());
        }
        let read = match (read_files(&on, &at, &pull, end_of_files).await, known) {
            (Ok(Read::Moved(after)), _) => {
                pull = after;
                continue;
            }
            (Ok(Read::Done(new)), Some(known)) if new.has_less_than(&known) => known.for_later(),
            (Ok(Read::Done(new)), _) => new,
            // What is known still fits these commits.
            (Err(_), Some(known)) => known.for_later(),
            (Err(_), None) if round > 0 && Instant::now() >= end_of_files => break,
            (Err(why), None) => return Err(why),
        };
        let changes = read.changes.clone();
        let size = read.size;
        on.keep(&at, &mark, Arc::new(read), size);
        return Ok(changes);
    }
    Err(Failed::Conflict(
        "New commits came while this was read. cruisectl tries it again soon.".into(),
    ))
}

async fn read_files(
    on: &Reader,
    at: &[&str; 6],
    pull: &Pull,
    end: Instant,
) -> Result<Read, Failed> {
    let files = on.until(end).pages::<Listed>(at, &[], MOST_FILES).await?;
    let (files, missing) = files.split();
    let after = newest(on, at).await?;
    if after.mark() != pull.mark() {
        return Ok(Read::Moved(after));
    }
    let is_cut = missing.is_some() || files.len() < pull.changed_files;
    // Also a cut list is kept. An open view would otherwise read it from the start
    // every few seconds.
    let can_grow = is_cut && files.len() < MOST_FILES;
    let (files, size) = described(files).await?;
    let changes = Changes {
        head: Sha(tidy(&pull.head.sha)),
        files,
        is_cut,
    };
    Ok(Read::Done(Kept {
        changes,
        size,
        again: can_grow.then(|| Instant::now() + PAUSE),
    }))
}

/// The pull request whose files are `at` this place, as it is now.
async fn newest(on: &Reader, at: &[&str; 6]) -> Result<Pull, Failed> {
    let pull = on.get::<Pull>(&at[..5], &[]).await?.into_inner();
    let (pull, _) = pull.as_ref().clone().split();
    Ok(pull)
}

/// The files with their lines, and about how many bytes they take.
async fn described(files: Vec<Listed>) -> Result<(Vec<FileChange>, usize), Failed> {
    let patches = files.iter().filter_map(|file| file.patch.as_ref());
    let size = patches.map(String::len).sum();
    let work = move || {
        let mut room = Room::default();
        let files = files.into_iter().map(|file| described_one(file, &mut room));
        let files = files.collect();
        (files, room.size())
    };
    let stopping = || Failed::NoAnswer("cruisectl is stopping.".into());
    aside(size, work).await.ok_or_else(stopping)
}

fn described_one(file: Listed, room: &mut Room) -> FileChange {
    let kind = match file.status.as_str() {
        "added" => ChangeKind::Added,
        "removed" => ChangeKind::Removed,
        "modified" => ChangeKind::Modified,
        "renamed" => ChangeKind::Renamed,
        "copied" => ChangeKind::Copied,
        _ => ChangeKind::Other,
    };
    let has_moved = matches!(kind, ChangeKind::Renamed | ChangeKind::Copied);
    let has_lines = file.additions > 0 || file.deletions > 0;
    let body = match file.patch.as_deref().filter(|patch| !patch.is_empty()) {
        Some(text) => match patch(text) {
            Ok(hunks) if room.takes(&hunks) => ChangeBody::Rows(hunks),
            Ok(_) => ChangeBody::TooLarge,
            Err(why) => {
                tracing::warn!("unexpected changes of a file from GitHub: {why}");
                ChangeBody::Unreadable
            }
        },
        None if has_lines => ChangeBody::TooLarge,
        None if has_moved => ChangeBody::OnlyRenamed,
        None if file.sha.as_deref() == Some(EMPTY) => ChangeBody::Rows(Vec::new()),
        None => ChangeBody::NoPatch,
    };
    let old_path = file.previous_filename.filter(|_| has_moved);
    FileChange {
        path: tidy(&file.filename),
        old_path: old_path.map(|path| tidy(&path)),
        kind,
        added: file.additions,
        removed: file.deletions,
        body,
    }
}

/// What the files so far take.
#[derive(Default)]
struct Room {
    rows: usize,
    text: usize,
}

impl Room {
    /// Whether these still fit. If not, a smaller file can.
    fn takes(&mut self, hunks: &[Hunk]) -> bool {
        let rows = hunks.iter().map(|hunk| hunk.lines.len() + 1);
        let rows = self.rows + rows.sum::<usize>();
        let of_hunk = |hunk: &Hunk| {
            let lines = hunk.lines.iter().map(|row| row.text.len());
            hunk.header.len() + lines.sum::<usize>()
        };
        let text = self.text + hunks.iter().map(of_hunk).sum::<usize>();
        let has_room = rows <= MOST_ROWS && text <= MOST_TEXT;
        if has_room {
            *self = Self { rows, text };
        }
        has_room
    }

    fn size(&self) -> usize {
        self.text + self.rows * size_of::<crate::domain::Row>()
    }
}

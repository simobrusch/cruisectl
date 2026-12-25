//! Looks up where a finding is, and gives it an ID that lasts when lines move.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Number;
use sha2::{Digest, Sha256};

use super::{About, AiFinding, Found, Place, Said, is_blank};
use crate::domain::weakened::{FilePair, Text};
use crate::domain::work::FindingId;

/// Changes with how the ID is made. Later reviews find nothing again then.
const FORM: &str = "finding 1";
/// In characters.
const LONGEST_PATH: usize = 500;

/// The changed files of a commit.
pub(super) struct Files<'a> {
    by_path: BTreeMap<&'a str, File<'a>>,
}

struct File<'a> {
    now: Option<&'a Text>,
    /// Only once somebody asks for them.
    lines: Option<Vec<&'a str>>,
}

impl<'a> Files<'a> {
    pub fn of(changes: &'a [FilePair]) -> Self {
        let file = |pair: &'a FilePair| {
            let now = pair.now.as_ref();
            (pair.path.as_str(), File { now, lines: None })
        };
        Self {
            by_path: changes.iter().map(file).collect(),
        }
    }

    /// `None` without a path.
    pub fn place(&mut self, path: &str, line: Option<&Number>) -> Option<Place> {
        let path = from_root(path);
        if is_blank(path) {
            return None;
        }
        let number = line.and_then(line_number);
        let Some(file) = self.by_path.get_mut(path) else {
            return Some(Place {
                path: Said::cut_at(path, LONGEST_PATH)?.0,
                line: number,
                found: Found::NoFile,
            });
        };
        let found = match (line, file.now) {
            (None, _) => Found::Yes,
            (Some(_), Some(Text::TooLarge(_) | Text::NotText(_))) => Found::Unread,
            (Some(_), _) if number.is_some_and(|it| file.line(it).is_some()) => Found::Yes,
            (Some(_), _) => Found::NoLine,
        };
        Some(Place {
            path: path.into(),
            line: number,
            found,
        })
    }

    /// The code at a place, which stays when other lines come or go.
    fn code(&mut self, place: &Place) -> Option<&'a str> {
        let line = place.line.filter(|_| place.found == Found::Yes)?;
        self.by_path.get_mut(place.path.as_str())?.line(line)
    }
}

impl<'a> File<'a> {
    fn line(&mut self, number: u32) -> Option<&'a str> {
        let Some(Text::Whole(text)) = self.now else {
            return None;
        };
        let lines = self.lines.get_or_insert_with(|| text.lines().collect());
        let index = usize::try_from(number).ok()?.checked_sub(1)?;
        lines.get(index).copied()
    }
}

/// A line that a file can have.
pub(super) fn line_number(line: &Number) -> Option<u32> {
    let line = u32::try_from(line.as_u64()?).ok()?;
    (line > 0).then_some(line)
}

pub(super) fn from_root(path: &str) -> &str {
    path.strip_prefix("./").unwrap_or(path)
}

/// Gives each finding its ID and leaves out what is there twice. `text` is what
/// the reviewer wrote, before it was cut.
///
/// The ID knows the code of the line and not its number. If the same is said
/// about several lines with the same code, it also knows how many they are and
/// which one it is. So an answer to one of them is lost when their number
/// changes, but never meant for another one.
pub(super) fn each_with_id(
    findings: Vec<(AiFinding, String)>,
    files: &mut Files,
) -> Vec<AiFinding> {
    let mut lines: BTreeMap<String, BTreeSet<Option<u32>>> = BTreeMap::new();
    let mut named = Vec::with_capacity(findings.len());
    for (finding, text) in findings {
        let place = finding.place.as_ref();
        let line = place.and_then(|place| place.line);
        let key = key(&finding, &text, files);
        lines.entry(key.clone()).or_default().insert(line);
        named.push((key, line, finding));
    }
    let lines: BTreeMap<String, Vec<_>> = (lines.into_iter())
        .map(|(key, lines)| (key, lines.into_iter().collect()))
        .collect();
    let id = |key: &str, line| {
        let same = &lines[key];
        let before = same.partition_point(|one| *one < line);
        match same.len() {
            1 => key.to_owned(),
            count => hash(&[key, &before.to_string(), &count.to_string()]),
        }
    };
    let mut places: BTreeMap<String, usize> = BTreeMap::new();
    let mut all: Vec<AiFinding> = Vec::new();
    for (key, line, finding) in named {
        let id = id(&key, line);
        if let Some(index) = places.get(&id) {
            let before = &mut all[*index];
            before.weight = before.weight.max(finding.weight);
            continue;
        }
        places.insert(id.clone(), all.len());
        all.push(AiFinding {
            id: FindingId(id),
            ..finding
        });
    }
    all
}

fn key(finding: &AiFinding, text: &str, files: &mut Files) -> String {
    let (about, criterion) = match &finding.about {
        About::Code => ("code", ""),
        About::Criterion(id) => ("criterion", id.0.as_str()),
        About::NotDone => ("not done", ""),
        About::NotDescribed => ("not described", ""),
    };
    let place = finding.place.as_ref();
    let path = place.map_or("", |place| &place.path);
    let line = place.and_then(|place| place.line);
    let number = line.map(|line| line.to_string()).unwrap_or_default();
    let (kind, at) = match place.and_then(|place| files.code(place)) {
        Some(code) => ("text", code.trim()),
        None => ("number", number.as_str()),
    };
    hash(&[about, criterion, path, kind, at, text])
}

/// Of the parts with their lengths, so that no two lists of parts are the same.
fn hash(parts: &[&str]) -> String {
    let start = Sha256::new_with_prefix(FORM);
    let all = parts.iter().fold(start, |all, part| {
        let length = part.len().to_string();
        all.chain_update(length)
            .chain_update(" ")
            .chain_update(part)
    });
    let bytes = all.finalize();
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

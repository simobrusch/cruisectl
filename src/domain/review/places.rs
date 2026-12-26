//! Looks up where a finding is, and gives it an ID that lasts when lines move.

use std::collections::BTreeMap;

use serde_json::Number;
use sha2::{Digest, Sha256};

use super::{About, AiFinding, Found, Place, Said};
use crate::domain::weakened::{FilePair, Text};
use crate::domain::work::FindingId;

/// Changes with how the ID is made. Later reviews find nothing again then.
const FORM: &str = "finding 1";
/// In characters.
const LONGEST_PATH: usize = 500;

/// The changed files of a commit.
pub(super) struct Files<'a> {
    by_path: BTreeMap<&'a str, File<'a>>,
    /// The new paths of renamed files, by their old ones.
    renamed: BTreeMap<&'a str, &'a str>,
}

struct File<'a> {
    now: Option<&'a Text>,
    /// Only once somebody asks for them.
    lines: Option<Lines<'a>>,
}

struct Lines<'a> {
    all: Vec<&'a str>,
    /// The numbers of the lines that have this code.
    by_code: BTreeMap<&'a str, Vec<u32>>,
}

/// What a line has beside its number.
struct Code<'a> {
    text: &'a str,
    /// The numbers of all lines of the file that have it.
    lines: &'a [u32],
}

impl<'a> Files<'a> {
    pub fn of(changes: &'a [FilePair]) -> Self {
        let file = |pair: &'a FilePair| {
            let now = pair.now.as_ref();
            (pair.path.as_str(), File { now, lines: None })
        };
        let renamed = |pair: &'a FilePair| Some((pair.old_path.as_deref()?, pair.path.as_str()));
        Self {
            by_path: changes.iter().map(file).collect(),
            renamed: changes.iter().filter_map(renamed).collect(),
        }
    }

    /// `None` without a path.
    pub fn place(&mut self, path: &str, line: Option<&Number>) -> Option<Place> {
        let path = from_root(path);
        let path = match self.renamed.get(path) {
            Some(new) if !self.by_path.contains_key(path) => new,
            _ => path,
        };
        let number = line.and_then(line_number);
        let Some(file) = self.by_path.get_mut(path) else {
            return Some(Place {
                path: Said::cut_at(path, LONGEST_PATH)?.0,
                line: number,
                found: Found::NoFile,
            });
        };
        let found = match (line, file.unread()) {
            (None, _) => Found::Yes,
            (Some(_), Some(_)) => Found::Unread,
            (Some(_), _) if number.is_some_and(|it| file.line(it).is_some()) => Found::Yes,
            (Some(_), _) => Found::NoLine,
        };
        Some(Place {
            path: path.into(),
            line: number,
            found,
        })
    }

    /// What the ID of a finding knows about its line.
    fn line_for_id(&mut self, place: &Place) -> Vec<String> {
        let number = place.line.map(|line| line.to_string()).unwrap_or_default();
        let by_number = |content: &str| vec!["number".into(), number.clone(), content.into()];
        let Some(file) = self.by_path.get_mut(place.path.as_str()) else {
            return by_number("");
        };
        if let Some(content) = file.unread() {
            return by_number(content);
        }
        let Some((line, code)) = place.line.and_then(|line| Some((line, file.code(line)?))) else {
            return by_number("");
        };
        let before = code.lines.partition_point(|one| *one < line);
        vec![
            "code".into(),
            code.text.into(),
            before.to_string(),
            code.lines.len().to_string(),
        ]
    }
}

impl<'a> File<'a> {
    /// What stands for the content if it has no lines that we could look at. Name
    /// each kind, or an answer about a new one would cover every later content.
    fn unread(&self) -> Option<&'a str> {
        match self.now {
            None | Some(Text::Whole(_)) => None,
            Some(
                Text::TooLarge(content)
                | Text::NotText(content)
                | Text::Link(content)
                | Text::Submodule(content),
            ) => Some(content),
        }
    }

    fn lines(&mut self) -> Option<&Lines<'a>> {
        let Some(Text::Whole(text)) = self.now else {
            return None;
        };
        Some(self.lines.get_or_insert_with(|| Lines::of(text)))
    }

    fn line(&mut self, number: u32) -> Option<&'a str> {
        let index = usize::try_from(number).ok()?.checked_sub(1)?;
        self.lines()?.all.get(index).copied()
    }

    fn code(&mut self, number: u32) -> Option<Code<'_>> {
        let text = self.line(number)?.trim();
        let lines = self.lines()?.by_code.get(text)?;
        Some(Code { text, lines })
    }
}

impl<'a> Lines<'a> {
    fn of(text: &'a str) -> Self {
        let all: Vec<&str> = text.lines().collect();
        let mut by_code: BTreeMap<&str, Vec<u32>> = BTreeMap::new();
        for (line, number) in all.iter().zip(1..) {
            by_code.entry(line.trim()).or_default().push(number);
        }
        Self { all, by_code }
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
/// The ID knows the code of the line and not its number. It also knows how many
/// lines of the file have the same code, and which one of them it is. So an answer
/// to a finding is lost when such a line comes or goes. Only if one goes and
/// another one comes, it can be meant for the wrong one of them.
///
/// Where there is no code, it knows the number. If the file is there but can't be
/// read, it also knows its content, so an answer is lost with each change of it.
pub(super) fn each_with_id(
    findings: Vec<(AiFinding, String)>,
    files: &mut Files,
) -> Vec<AiFinding> {
    let mut places: BTreeMap<String, usize> = BTreeMap::new();
    let mut all: Vec<AiFinding> = Vec::new();
    for (finding, text) in findings {
        let id = id(&finding, &text, files);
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

fn id(finding: &AiFinding, text: &str, files: &mut Files) -> String {
    let about = match finding.about {
        About::Code => "code",
        About::NotDone => "not done",
        About::NotDescribed => "not described",
    };
    let criterion = finding.criterion.as_ref();
    let criterion = criterion.map_or("", |id| id.0.as_str());
    let place = finding.place.as_ref();
    let path = place.map_or("", |place| &place.path);
    let line = place.map(|place| files.line_for_id(place));
    let line = line.unwrap_or_default();
    let mut parts = vec![about, criterion, path, text];
    parts.extend(line.iter().map(String::as_str));
    hash(&parts)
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

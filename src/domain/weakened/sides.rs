//! A changed file on both sides of the change.

use super::go::Go;
use super::java::Java;
use super::python::Python;
use super::reading::{Language, Place, Reading};
use super::rust::Rust;
use super::scan::{Lost, Scan};
use super::script::Script;
use super::{FilePair, Text, WeakKind, Weakened, words};

pub(super) const LANGUAGES: [&dyn Language; 5] = [&Rust, &Script, &Python, &Go, &Java];

/// Longer files are hardly written by hand.
pub(super) const MAX_BYTES: usize = 1 << 20;
/// The same for all files together, before and after.
const MAX_ALL_BYTES: usize = 20_000_000;

pub(super) fn language_of(path: &str) -> Option<usize> {
    LANGUAGES.iter().position(|language| language.reads(path))
}

pub(super) struct Side {
    pub language: Option<usize>,
    pub place: Place,
    pub reading: Reading,
}

impl Default for Side {
    fn default() -> Self {
        Self {
            language: None,
            place: Place::Elsewhere,
            reading: Reading::default(),
        }
    }
}

impl Side {
    fn of(path: &str, text: Option<&Text>) -> Result<Self, Lost> {
        let (Some(index), Some(text)) = (language_of(path), text) else {
            return Ok(Self::default());
        };
        let nowhere = |why| Lost { line: 0, why };
        let source = match text {
            Text::NotText(_) => return Err(nowhere("it is no text")),
            Text::Whole(source) if source.len() <= MAX_BYTES => source,
            Text::Link(_) | Text::Submodule(_) => return Ok(Self::default()),
            Text::Whole(_) | Text::TooLarge(_) => return Err(nowhere("it is too large")),
        };
        let language = LANGUAGES[index];
        let scan = Scan::new(source, language.tongue())?;
        Ok(Self {
            language: Some(index),
            place: language.place(path),
            reading: language.read(&scan, path)?,
        })
    }
}

#[derive(Default)]
pub(super) struct Sides {
    pub was: Side,
    pub now: Side,
}

impl Sides {
    /// All files, and what is wrong with those that can't be read.
    pub(super) fn of_all(files: &[FilePair]) -> Vec<Result<Self, Box<Weakened>>> {
        let mut left = MAX_ALL_BYTES;
        let one = |file: &FilePair| {
            let size: usize = [
                (file.path_before(), &file.was),
                (file.path.as_str(), &file.now),
            ]
            .iter()
            .map(|(path, text)| match text {
                Some(Text::Whole(text)) if language_of(path).is_some() => text.len(),
                _ => 0,
            })
            .sum();
            match left.checked_sub(size) {
                Some(rest) => {
                    left = rest;
                    Self::of(file)
                }
                None => {
                    let why = "all changed files together are too large";
                    Err(Box::new(unreadable(file, Lost { line: 0, why })))
                }
            }
        };
        files.iter().map(one).collect()
    }

    fn of(file: &FilePair) -> Result<Self, Box<Weakened>> {
        let is_same = matches!((&file.was, &file.now), (Some(Text::Whole(a)), Some(Text::Whole(b))) if a == b);
        if is_same && file.path_before() == file.path {
            return Ok(Self::default());
        }
        let was = Side::of(file.path_before(), file.was.as_ref());
        let now = Side::of(&file.path, file.now.as_ref());
        match (was, now) {
            (Ok(was), Ok(now)) => Ok(Self { was, now }),
            // The new file is the one that counts, so its problem comes first.
            (_, Err(lost)) | (Err(lost), Ok(_)) => Err(Box::new(unreadable(file, lost))),
        }
    }
}

/// The ID knows both texts, as far as they are given.
fn unreadable(file: &FilePair, lost: Lost) -> Weakened {
    let whole = |text: &Option<Text>| match text {
        None => "no file".to_string(),
        Some(Text::TooLarge(hash)) => format!("too large {hash}"),
        Some(Text::NotText(hash)) => format!("no text {hash}"),
        Some(Text::Whole(text)) => format!("text {text}"),
        Some(Text::Link(to)) => format!("link {to}"),
        Some(Text::Submodule(commit)) => format!("submodule {commit}"),
    };
    let texts = [whole(&file.was), whole(&file.now)];
    let id = [texts[0].as_str(), texts[1].as_str()].join("\n");
    Weakened::new(WeakKind::Unreadable, &file.path, ["", ""], &id)
        .at((lost.line > 0).then_some(lost.line))
        .saying(words::unreadable(lost.why))
}

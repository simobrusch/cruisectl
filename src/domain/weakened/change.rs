//! What is compared, and what is found.

use serde::{Deserialize, Serialize};

use super::digest::Digest;

/// How many characters of a source text are kept to show it.
const MAX_SHOWN: usize = 10_000;
/// How many bytes of a longer list are put together. More characters than can be shown fit
/// into them.
pub(super) const MAX_READ: usize = 5 * MAX_SHOWN;
/// The same where there is little room.
const MAX_SHORT: usize = 200;
/// How the sentence starts about a file that can't be shown.
pub(super) const CANT_SHOW: &str = "cruisectl can't show what changed";

/// A file before and after the change. A new file has no `was`, a deleted one
/// no `now`. Give every changed file of the branch at once: only then a moved
/// test is seen as moved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilePair {
    pub path: String,
    /// The path before, if the file was renamed.
    pub old_path: Option<String>,
    pub was: Option<Text>,
    pub now: Option<Text>,
}

impl FilePair {
    pub fn path_before(&self) -> &str {
        self.old_path.as_deref().unwrap_or(&self.path)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Text {
    Whole(String),
    /// With a hash of the content, such as the one of Git. Without it, whoever
    /// accepts the file would accept every later content.
    TooLarge(String),
    /// The same for a file that is no text.
    NotText(String),
    /// A link, with the path that it leads to, or its hash if that is no text.
    Link(String),
    /// Another repo in this one, with its commit.
    Submodule(String),
}

/// The same change has the same ID on every computer and in every version of
/// cruisectl. Another change has another ID, even in the same place.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct WeakId(pub String);

impl WeakId {
    pub(crate) fn of(kind: WeakKind, parts: &[&str]) -> Self {
        Self::tagged(kind.tag(), parts)
    }

    pub(super) fn tagged(tag: &str, parts: &[&str]) -> Self {
        let digest = Digest::default().with(tag.as_bytes());
        let digest = parts
            .iter()
            .fold(digest, |digest, part| digest.with(part.as_bytes()));
        Self(digest.hex())
    }

    /// The ID of the same change when it is there once more.
    pub(super) fn again(&self, times: usize) -> Self {
        let digest = Digest::default().with(self.0.as_bytes());
        Self(digest.with(times.to_string().as_bytes()).hex())
    }
}

/// A change that may make a check pass without solving the problem.
///
/// `was`, `now` and `words` come from the files, so clean them before you show
/// them. Long ones are cut and then end with `…`; the ID knows the whole text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Weakened {
    pub id: WeakId,
    pub kind: WeakKind,
    /// The file as it is called now. For a deleted file, its last name.
    pub path: String,
    /// The line in the new file. What is gone has the line of the old one.
    pub line: Option<u32>,
    /// Whether it is the line of the old one.
    #[serde(default)]
    pub is_old_line: bool,
    pub was: String,
    pub now: String,
    /// One or two sentences for the user.
    pub words: String,
}

impl Weakened {
    /// `was` and `now` are whole texts here; `place` tells equal changes in
    /// one file apart.
    pub(crate) fn new(kind: WeakKind, path: &str, texts: [&str; 2], place: &str) -> Self {
        let [was, now] = texts;
        Self {
            id: WeakId::of(kind, &[path, was, now, place]),
            kind,
            path: path.into(),
            line: None,
            is_old_line: false,
            was: cut(was, MAX_SHOWN),
            now: cut(now, MAX_SHOWN),
            words: String::new(),
        }
    }

    pub(crate) fn at(self, line: Option<u32>) -> Self {
        Self { line, ..self }
    }

    /// The line where it was in the old file.
    pub(super) fn at_old(self, line: u32) -> Self {
        Self {
            line: Some(line),
            is_old_line: true,
            ..self
        }
    }

    /// Shows more than what its ID is made of.
    pub(super) fn showing(self, was: &str, now: &str) -> Self {
        let kept = |text: &str| cut(text, MAX_SHOWN).replace("\r\n", "\n");
        Self {
            was: kept(was),
            now: kept(now),
            ..self
        }
    }

    /// How much there is to save and to send.
    pub(super) fn size(&self) -> usize {
        self.was.len() + self.now.len()
    }

    pub(super) fn shortened(self) -> Self {
        Self {
            was: excerpt(&self.was),
            now: excerpt(&self.now),
            ..self
        }
    }

    /// Whether all of the change is in it. The end of a file can look like a cut, so this
    /// is only certain if it says yes.
    pub fn is_whole(&self) -> bool {
        let is_cut = [&self.was, &self.now]
            .iter()
            .any(|text| text.ends_with('…'));
        self.size() > 0 && !is_cut
    }

    pub(crate) fn saying(self, words: String) -> Self {
        Self { words, ..self }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
/// From the most to the least serious.
pub enum WeakKind {
    TestGone,
    /// The test is still there and lost assertions, or has weaker ones now.
    TestWeaker,
    TestSkipped,
    /// A marker like `.only`, which skips all other tests.
    OnlySomeTests,
    LintOff,
    CoverageOut,
    /// Nobody could check it, so a person has to look.
    Unreadable,
}

impl WeakKind {
    /// Part of the IDs. Never change one: accepted changes would come back.
    fn tag(self) -> &'static str {
        match self {
            Self::TestGone => "test-gone",
            Self::TestWeaker => "test-weaker",
            Self::TestSkipped => "test-skipped",
            Self::OnlySomeTests => "only-some-tests",
            Self::LintOff => "lint-off",
            Self::CoverageOut => "coverage-out",
            Self::Unreadable => "unreadable",
        }
    }
}

/// Something to look at that never stops a push.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub kind: NoteKind,
    pub path: String,
    pub line: Option<u32>,
    pub words: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoteKind {
    AssertionsRemoved,
    SnapshotChanged,
    /// A lint rule was off for a function or a type, which has another name now.
    ExemptionMoved,
    /// A test in a language that has no rules here changed or is gone.
    OtherLanguage,
    /// A finding in a file that a program wrote, and had written before.
    Generated,
    /// A test got a tag like `slow`, and a run can leave out tags.
    TestTagged,
    /// A new test that runs only under a condition, for example on one system.
    NewTestConditional,
    /// It may weaken a check or not: the changed files don't tell.
    Unsure,
}

impl NoteKind {
    /// Of many notes, those with a low rank are shown.
    pub(super) fn rank(self) -> usize {
        match self {
            Self::Unsure => 0,
            Self::AssertionsRemoved => 1,
            Self::Generated => 2,
            _ => 3,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Judged {
    pub weakened: Vec<Weakened>,
    /// The files that control the checks: one question for all of them.
    pub controls: Option<Controls>,
    pub notes: Vec<Note>,
}

/// Files that decide what is checked and how, and that changed in a way that
/// isn't certainly harmless. Somebody has to look at them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Controls {
    /// It knows the whole texts of all these files on both sides, so any other
    /// change to one of them is another question.
    pub id: WeakId,
    /// Those that hold commands come first.
    pub files: Vec<ControlFile>,
    /// How many more there are.
    #[serde(default)]
    pub more: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlFile {
    /// Characters that nobody sees are written as `\u{…}`, in both paths.
    pub path: String,
    /// The path before, if it is another one.
    pub old_path: Option<String>,
    /// Sentences of cruisectl. They never contain text from a file.
    pub words: Vec<String>,
    /// The changed lines, those that are gone and those that are new.
    pub lines: Vec<ChangedLine>,
    /// How many more old lines are gone.
    pub hidden_old: usize,
    /// How many more lines are new.
    pub hidden_new: usize,
}

impl ControlFile {
    /// Whether all of the change is in it.
    pub fn is_whole(&self) -> bool {
        let is_unread = self.words.iter().any(|words| words.starts_with(CANT_SHOW));
        let mut parts = self.lines.iter().flat_map(|line| &line.parts);
        let is_cut = parts.any(|part| part.skipped > 0);
        !is_unread && !is_cut && self.hidden_old + self.hidden_new == 0
    }
}

/// A line from the repository. Show it as a quote: it may say anything.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangedLine {
    /// Whether it is new. Otherwise it is gone.
    pub is_new: bool,
    /// Its number in the new file, or in the old one if it is gone.
    pub number: u32,
    /// The line above that this one belongs to, such as a key of YAML. Only there
    /// if it is another one than for the line before.
    pub below: Option<Vec<LinePart>>,
    pub parts: Vec<LinePart>,
}

/// A part of a line. A long line has a few of them, and the last one is always
/// its end.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinePart {
    /// How many characters before it aren't shown.
    pub skipped: usize,
    /// Characters that nobody sees are written as `\u{…}` here.
    pub text: String,
}

impl Judged {
    pub(super) fn and(self, other: Self) -> Self {
        let mut all = self;
        all.weakened.extend(other.weakened);
        all.notes.extend(other.notes);
        all
    }
}

/// The start of a text, for where there is little room.
pub(crate) fn excerpt(text: &str) -> String {
    cut(text, MAX_SHORT)
}

/// The text without outer space, and at most so many characters of it.
fn cut(text: &str, most: usize) -> String {
    let text = text.trim();
    match text.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.into(),
    }
}

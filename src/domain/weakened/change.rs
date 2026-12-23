//! What is compared, and what is found.

use serde::{Deserialize, Serialize};

use super::digest::Digest;

/// How many characters of a source text are kept to show it.
const MAX_SHOWN: usize = 200;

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
}

/// The same change has the same ID on every computer and in every version of
/// cruisectl. Another change has another ID, even in the same place.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct WeakId(pub String);

impl WeakId {
    pub(crate) fn of(kind: WeakKind, parts: &[&str]) -> Self {
        let digest = Digest::default().with(kind.tag().as_bytes());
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
            was: cut(was),
            now: cut(now),
            words: String::new(),
        }
    }

    pub(crate) fn at(self, line: Option<u32>) -> Self {
        Self { line, ..self }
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
    LimitLower,
    SettingMilder,
    WorkflowChanged,
    StartChanged,
    AiInstructions,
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
            Self::LimitLower => "limit-lower",
            Self::SettingMilder => "setting-milder",
            Self::WorkflowChanged => "workflow-changed",
            Self::StartChanged => "start-changed",
            Self::AiInstructions => "ai-instructions",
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
    pub notes: Vec<Note>,
}

impl Judged {
    pub(super) fn and(self, other: Self) -> Self {
        let mut all = self;
        all.weakened.extend(other.weakened);
        all.notes.extend(other.notes);
        all
    }
}

/// The text without outer space, short enough to show.
pub(crate) fn cut(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(MAX_SHOWN) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.into(),
    }
}

//! The files in which the user's editor changes a text.
//!
//! What was written there may never reach a draft: the window can be closed while
//! the editor is still open. So a file stays until its text is in a draft on
//! disk, and beside it is what the text belongs to. The window holds a lock on
//! that, so a file without one was left behind.

use std::fs::{self, DirEntry, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::aside::delete;
use crate::domain::{JiraAccount, PostInput, PostKind, StoryInput, StoryKey};
use crate::paths::{Paths, create_private_dir};

/// More than Jira would ever take.
const LONGEST: u64 = 4 << 20;
/// What a text belongs to.
pub(super) const ABOUT: &str = "json";
/// The same before it has its lock.
const NEW: &str = "new";
/// Many editors show Markdown better if the file is called so.
pub(super) const TEXT: &str = "md";

/// The folder for these files.
#[derive(Clone, Debug)]
pub struct EditorFiles {
    pub(super) folder: PathBuf,
    /// Nobody looks for texts while one is taken away.
    pub(super) turn: Arc<Mutex<()>>,
    /// An editor saves this right before the next file is taken away.
    #[cfg(test)]
    pub just_before: Arc<Mutex<Option<(PathBuf, String)>>>,
    /// Another program does this after each step in which a file is created. An error
    /// is one of the disk.
    #[cfg(test)]
    meanwhile: Option<fn(&EditorFiles) -> io::Result<()>>,
}

/// Which text of which story this is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EditedText {
    pub draft: Uuid,
    pub account: Option<JiraAccount>,
    /// The story of Jira that is edited, `None` for a new one.
    #[serde(default)]
    pub edits: Option<StoryKey>,
    /// The ID of its field, `None` for the description.
    pub field: Option<String>,
    /// All of the story, as it was before the editor started.
    pub input: StoryInput,
}

impl EditedText {
    /// The text as it is in this story.
    pub fn text_in<'a>(&self, input: &'a StoryInput) -> &'a str {
        match &self.field {
            None => &input.text,
            Some(id) => input.fields.get(id).and_then(|x| x.as_str()).unwrap_or(""),
        }
    }

    /// Whether this text and all else in the form is as in this story.
    pub fn is_same_as(&self, text: &str, input: &StoryInput) -> bool {
        let known = self.text_in(input);
        let mut mine = self.with_text(known);
        // An empty field can also be missing.
        if let Some(id) = self.field.as_ref().filter(|_| known.is_empty()) {
            match input.fields.get(id) {
                Some(value) => mine.fields.insert(id.clone(), value.clone()),
                None => mine.fields.remove(id),
            };
        }
        text.trim() == known.trim() && mine == *input
    }

    /// The story with this text.
    pub fn with_text(&self, text: &str) -> StoryInput {
        let mut input = self.input.clone();
        match &self.field {
            None => input.text = text.into(),
            Some(id) => {
                input.fields.insert(id.clone(), text.into());
            }
        }
        input
    }
}

/// Which comment this text belongs to. It can be all that is left of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EditedPost {
    pub draft: Uuid,
    pub account: Option<JiraAccount>,
    pub key: StoryKey,
    pub kind: PostKind,
    /// As it was before the editor started.
    pub input: PostInput,
}

/// A file that belongs to a window. Dropping this doesn't delete it, but then
/// others may take its text.
#[derive(Debug)]
pub struct EditorFile {
    pub id: Uuid,
    path: PathBuf,
    /// Ends with the program, whatever happens to it.
    _lock: File,
}

impl EditorFile {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn read(&self) -> io::Result<String> {
        read(&self.path)
    }
}

/// A file with a text that the window still has.
#[derive(Debug)]
pub struct LoneFile(Option<PathBuf>);

impl LoneFile {
    pub fn path(&self) -> &Path {
        self.0.as_deref().unwrap_or(Path::new(""))
    }

    pub fn read(&self) -> io::Result<String> {
        read(self.path())
    }

    /// Leaves it there for the user.
    pub fn keep(mut self) -> PathBuf {
        self.0.take().unwrap_or_default()
    }
}

impl Drop for LoneFile {
    fn drop(&mut self) {
        let removed = self.0.take().map(fs::remove_file);
        if let Some(Err(error)) = removed.filter(|x| !is_missing(x)) {
            tracing::warn!("could not remove the file of an editor: {}", error.kind());
        }
    }
}

fn is_missing(removed: &io::Result<()>) -> bool {
    matches!(removed, Err(error) if error.kind() == ErrorKind::NotFound)
}

/// A text whose window is gone.
#[derive(Debug, PartialEq)]
pub struct LeftText<A = EditedText> {
    pub file: Uuid,
    pub about: A,
    pub text: String,
}

#[derive(Debug)]
pub struct LeftTexts<A = EditedText> {
    /// The oldest one first.
    pub texts: Vec<LeftText<A>>,
    /// Those that can't be read, or that belong to nothing.
    pub unreadable: Vec<PathBuf>,
}

impl<A> Default for LeftTexts<A> {
    fn default() -> Self {
        Self {
            texts: Vec::new(),
            unreadable: Vec::new(),
        }
    }
}

impl EditorFiles {
    pub fn new(paths: &Paths) -> Self {
        Self {
            folder: paths.data_dir.join("editing"),
            turn: Arc::default(),
            #[cfg(test)]
            just_before: Arc::default(),
            #[cfg(test)]
            meanwhile: None,
        }
    }

    /// Those with comments, which no older version may take for stories.
    pub fn of_posts(paths: &Paths) -> Self {
        Self {
            folder: paths.data_dir.join("editing-comments"),
            ..Self::new(paths)
        }
    }

    /// Removes everything, for the demo.
    pub fn clear(&self) -> io::Result<()> {
        match fs::remove_dir_all(&self.folder) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// A new file with this text, which only the user can read.
    pub fn lend(&self, about: &impl Serialize, text: &str) -> io::Result<EditorFile> {
        create_private_dir(&self.folder)?;
        let id = Uuid::new_v4();
        let mut note = self.create_note(id)?;
        let path = self.path(id, TEXT);
        if let Err(error) = self.fill(id, &mut note, about, text) {
            // While the note still has its lock, or a part of the text would be offered
            // as one that the user wrote.
            delete(&path);
            self.forget(id);
            return Err(error);
        }
        Ok(EditorFile {
            id,
            path,
            _lock: note,
        })
    }

    fn fill(
        &self,
        id: Uuid,
        note: &mut File,
        about: &impl Serialize,
        text: &str,
    ) -> io::Result<()> {
        note.write_all(&serde_json::to_vec(about)?)?;
        let mut file = create(&self.path(id, TEXT))?;
        #[cfg(test)]
        self.let_others_work()?;
        file.write_all(text.as_bytes())
    }

    /// An empty file for what a text belongs to, with a lock. With its real name but no
    /// lock yet, another program would take it for one that was left behind.
    pub(super) fn create_note(&self, id: Uuid) -> io::Result<File> {
        let new = self.path(id, NEW);
        let note = create(&new)?;
        let named = self.lock_and_name(&note, &new, id);
        if named.is_err() {
            delete(&new);
        }
        named.map(|()| note)
    }

    fn lock_and_name(&self, note: &File, new: &Path, id: Uuid) -> io::Result<()> {
        #[cfg(test)]
        self.let_others_work()?;
        note.try_lock()?;
        fs::rename(new, self.path(id, ABOUT))?;
        #[cfg(test)]
        self.let_others_work()?;
        Ok(())
    }

    /// The same for a text that belongs to no draft. Nobody looks for such a file
    /// later: it goes when this is dropped.
    pub fn lend_alone(&self, text: &str) -> io::Result<LoneFile> {
        create_private_dir(&self.folder)?;
        // With a name that `left` takes for none of the others.
        let path = self.folder.join(format!("{}.text.{TEXT}", Uuid::new_v4()));
        let mut written = create(&path)?;
        let file = LoneFile(Some(path));
        written.write_all(text.as_bytes())?;
        Ok(file)
    }

    /// The texts that no window has any more. Blocks.
    pub fn left(&self) -> LeftTexts {
        self.left_of()
    }

    /// The same for any kind of text.
    pub fn left_of<A: DeserializeOwned>(&self) -> LeftTexts<A> {
        let _turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        self.bring_back();
        let mut left = LeftTexts::default();
        let entries = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        let has_end = |entry: &DirEntry, end: &str| entry.path().extension() == Some(end.as_ref());
        let entries = entries.filter(|entry| has_end(entry, ABOUT) || has_end(entry, TEXT));
        let (mut files, texts): (Vec<DirEntry>, Vec<_>) =
            entries.partition(|entry| has_end(entry, ABOUT));
        files.sort_by_key(|entry| entry.metadata().and_then(|x| x.modified()).ok());
        for entry in files {
            let path = entry.path();
            let stem = path.file_stem().and_then(|stem| stem.to_str());
            let id = stem.and_then(|stem| Uuid::parse_str(stem).ok());
            if let Some(id) = id.filter(|_| is_left(&path)) {
                self.take(id, &mut left);
            }
        }
        let alone = texts.iter().map(DirEntry::path);
        left.unreadable.extend(alone.filter(|path| is_alone(path)));
        left
    }

    fn take<A: DeserializeOwned>(&self, id: Uuid, left: &mut LeftTexts<A>) {
        let path = self.path(id, TEXT);
        let about = read(&self.path(id, ABOUT)).ok();
        let about = about.and_then(|about| serde_json::from_str(&about).ok());
        match (read(&path), about) {
            // A crash came before there was a text, or while it was removed.
            (Err(error), _) if error.kind() == ErrorKind::NotFound => self.forget(id),
            (Ok(text), Some(about)) => left.texts.push(LeftText {
                file: id,
                about,
                text,
            }),
            _ => left.unreadable.push(path),
        }
    }

    #[cfg(test)]
    pub(super) fn let_others_work(&self) -> io::Result<()> {
        self.meanwhile.map_or(Ok(()), |work| work(self))
    }

    pub(super) fn path(&self, id: Uuid, end: &str) -> PathBuf {
        self.folder.join(format!("{id}.{end}"))
    }
}

/// Whether an editor saved this after cruisectl was done with it. The order
/// matters: a file on its way in or out never looks like that.
fn is_alone(text: &Path) -> bool {
    let is_there = |path: &Path| path.try_exists().unwrap_or(true);
    let stem = text.file_stem().and_then(|stem| stem.to_str());
    let is_ours = stem.is_some_and(|stem| Uuid::parse_str(stem).is_ok());
    is_ours && !is_there(&text.with_extension(ABOUT)) && is_there(text)
}

pub(super) fn is_left(path: &Path) -> bool {
    File::open(path).is_ok_and(|file| file.try_lock().is_ok())
}

/// Only the user can read it.
pub(super) fn create(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true).mode(0o600).open(path)
}

pub(super) fn read(path: &Path) -> io::Result<String> {
    let mut text = String::new();
    let file = File::open(path)?;
    file.take(LONGEST + 1).read_to_string(&mut text)?;
    if text.len() as u64 > LONGEST {
        return Err(io::Error::other("too long"));
    }
    Ok(text)
}

#[cfg(test)]
#[path = "editing_tests.rs"]
mod tests;

//! Deletes a file of the user's editor, but never a text that nobody has read.
//!
//! The editor can save at any moment. So the file gets another name first, then
//! comes a look at it, and only a text that is known goes.

use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::Path;
use std::sync::PoisonError;

use uuid::Uuid;

use super::editing::{ABOUT, EditorFiles, TEXT, is_left, read};
use crate::domain::KnownText;

/// Of a file that is about to go.
const ASIDE: &str = "aside";

/// A file that the editor no longer finds. Without [`EditorFiles::discard`], the
/// next look for texts brings it back.
#[derive(Debug)]
pub struct Aside {
    known: KnownText,
    _lock: Option<File>,
}

impl EditorFiles {
    /// `None` if one of them isn't as it was read. Then all of them stay.
    pub fn set_aside(&self, known: &[KnownText]) -> io::Result<Option<Vec<Aside>>> {
        let _turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        #[cfg(test)]
        self.save_as_an_editor();
        let mut all = Vec::new();
        for text in known {
            let taken = self.take_away(text);
            if let Ok(Some(aside)) = taken {
                all.push(aside);
                continue;
            }
            for aside in all {
                self.restore(aside.known.file);
            }
            return taken.map(|_| None);
        }
        Ok(Some(all))
    }

    fn take_away(&self, known: &KnownText) -> io::Result<Option<Aside>> {
        let id = known.file;
        let about = File::open(self.path(id, ABOUT)).ok();
        // A window that still has it holds the lock itself.
        let lock = about.filter(|about| about.try_lock().is_ok());
        let aside = self.path(id, ASIDE);
        if is_there(&aside) {
            self.restore(id);
        }
        match fs::rename(self.path(id, TEXT), &aside) {
            Ok(()) if is_still(&aside, known) => {}
            Ok(()) => {
                self.restore(id);
                return Ok(None);
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        Ok(Some(Aside {
            known: *known,
            _lock: lock,
        }))
    }

    /// These go for good. Whatever an editor has saved since stays, also what it
    /// wrote into the file that it still had open.
    pub fn discard(&self, all: Vec<Aside>) {
        let _turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        for aside in all {
            let id = aside.known.file;
            let path = self.path(id, ASIDE);
            if is_there(&path) && !is_still(&path, &aside.known) {
                self.restore(id);
                continue;
            }
            delete(&path);
            if !is_there(&self.path(id, TEXT)) {
                self.forget(id);
            }
        }
    }

    pub fn put_back(&self, all: Vec<Aside>) {
        let _turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        for aside in all {
            self.restore(aside.known.file);
        }
    }

    /// Call this once the text is safe, or if there is nothing new in it.
    pub fn remove(&self, known: KnownText) {
        match self.set_aside(&[known]) {
            Ok(Some(aside)) => self.discard(aside),
            Ok(None) => tracing::info!("an editor has saved its file again, so it stays"),
            Err(error) => {
                tracing::warn!("could not remove the file of an editor: {}", error.kind());
            }
        }
    }

    /// Without its text, what it belongs to means nothing.
    pub(super) fn forget(&self, id: Uuid) {
        delete(&self.path(id, ABOUT));
    }

    /// Brings back what a crash left aside.
    pub(super) fn bring_back(&self) {
        let entries = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        let paths = entries.map(|entry| entry.path());
        for path in paths.filter(|path| path.extension() == Some(ASIDE.as_ref())) {
            let about = path.with_extension(ABOUT);
            let stem = path.file_stem().and_then(|stem| stem.to_str());
            let id = stem.and_then(|stem| Uuid::parse_str(stem).ok());
            if let Some(id) = id.filter(|_| is_left(&about) || !is_there(&about)) {
                self.restore(id);
            }
        }
    }

    /// Never writes over what the editor has saved meanwhile.
    fn restore(&self, id: Uuid) {
        if let Err(error) = self.try_restore(id) {
            tracing::warn!(
                "could not bring back the file of an editor: {}",
                error.kind()
            );
        }
    }

    fn try_restore(&self, id: Uuid) -> io::Result<()> {
        let (aside, text) = (self.path(id, ASIDE), self.path(id, TEXT));
        match fs::hard_link(&aside, &text) {
            Ok(()) => fs::remove_file(aside),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            // Not every disk can link.
            Err(_) if !is_there(&text) => fs::rename(aside, text),
            Err(_) if read(&aside)? == read(&text)? => fs::remove_file(aside),
            Err(_) => {
                let new = Uuid::new_v4();
                let mut about = File::open(self.path(id, ABOUT))?;
                // Its lock holds until the text is there too.
                let mut note = self.create_note(new)?;
                io::copy(&mut about, &mut note)?;
                #[cfg(test)]
                self.let_others_work()?;
                fs::rename(aside, self.path(new, TEXT))
            }
        }
    }

    #[cfg(test)]
    fn save_as_an_editor(&self) {
        let next = self.just_before.lock().expect("lock").take();
        if let Some((path, text)) = next {
            fs::write(path, text).expect("written");
        }
    }
}

fn is_still(path: &Path, known: &KnownText) -> bool {
    read(path).is_ok_and(|text| KnownText::of(known.file, &text) == *known)
}

fn is_there(path: &Path) -> bool {
    path.try_exists().unwrap_or(true)
}

pub(super) fn delete(path: &Path) {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            tracing::warn!("could not remove the file of an editor: {}", error.kind());
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::StoryInput;
    use crate::paths::{Folders, Paths, Profile};
    use crate::story_draft::EditedText;

    fn files() -> (tempfile::TempDir, EditorFiles, KnownText) {
        let home = tempfile::tempdir().expect("temp dir");
        let folder = |name: &str| home.path().join(name);
        let folders = Folders {
            config: folder("config"),
            data: folder("data"),
            runtime: None,
            temp: folder("temp"),
        };
        let files = EditorFiles::new(&Paths::in_folders(&folders, 501, &Profile::demo()));
        let about = EditedText {
            draft: Uuid::new_v4(),
            account: None,
            edits: None,
            field: None,
            input: StoryInput::default(),
        };
        let file = files.lend(&about, "One").expect("a file");
        let known = KnownText::of(file.id, "One");
        drop(file);
        (home, files, known)
    }

    fn texts(files: &EditorFiles) -> Vec<String> {
        let left = files.left();
        assert_eq!(left.unreadable, Vec::<std::path::PathBuf>::new());
        let mut texts: Vec<String> = left.texts.into_iter().map(|x| x.text).collect();
        texts.sort();
        texts
    }

    #[test]
    fn only_a_text_that_was_read_goes() {
        let (_home, files, known) = files();
        fs::write(files.path(known.file, TEXT), "Two").expect("written");
        files.remove(known);
        assert_eq!(texts(&files), ["Two"]);
        files.remove(KnownText::of(known.file, "Two"));
        assert_eq!(fs::read_dir(&files.folder).expect("there").count(), 0);
    }

    #[test]
    fn a_text_that_is_saved_meanwhile_stays() {
        let (_home, files, known) = files();
        let aside = files.set_aside(&[known]).expect("works").expect("known");
        // Its own look finds nothing while it is aside.
        assert_eq!(texts(&files), Vec::<String>::new());
        fs::write(files.path(known.file, TEXT), "Two").expect("written");
        files.put_back(aside);
        assert_eq!(texts(&files), ["One", "Two"]);

        let aside = files.set_aside(&[KnownText::of(known.file, "Two")]);
        let aside = aside.expect("works").expect("known");
        fs::write(files.path(known.file, TEXT), "Three").expect("written");
        files.discard(aside);
        assert_eq!(texts(&files), ["One", "Three"]);
    }

    /// Some editors write into the file that they have open, whatever its name is.
    #[test]
    fn a_text_that_is_written_into_the_file_aside_stays() {
        let (_home, files, known) = files();
        let aside = files.set_aside(&[known]).expect("works").expect("known");
        fs::write(files.path(known.file, ASIDE), "Two").expect("written");
        files.discard(aside);
        assert_eq!(texts(&files), ["Two"]);
    }

    #[test]
    fn if_one_is_new_all_stay() {
        let (_home, files, known) = files();
        let about = files.left().texts.remove(0).about;
        let other = files.lend(&about, "Other").expect("a file").id;
        let both = [known, KnownText::of(other, "Something else")];
        assert!(files.set_aside(&both).expect("works").is_none());
        assert_eq!(texts(&files), ["One", "Other"]);
    }

    #[test]
    fn a_crash_brings_it_back() {
        let (_home, files, known) = files();
        drop(files.set_aside(&[known]));
        assert_eq!(texts(&files), ["One"]);
    }
}

use std::cell::RefCell;

use tempfile::TempDir;

use super::*;
use crate::domain::KnownText;
use crate::paths::{Folders, Profile};

const FIELD: &str = "customfield_1";

fn about(field: Option<&str>, input: &StoryInput) -> EditedText {
    EditedText {
        draft: Uuid::new_v4(),
        account: None,
        edits: None,
        field: field.map(Into::into),
        input: input.clone(),
    }
}

#[test]
fn a_form_is_the_same_only_if_nothing_was_typed_anywhere() {
    let story = StoryInput {
        text: "Template".into(),
        ..StoryInput::default()
    };
    let titled = StoryInput {
        title: "Typed".into(),
        ..story.clone()
    };
    // Editors add an empty line at the end.
    assert!(about(None, &story).is_same_as("Template\n", &story));
    assert!(!about(None, &story).is_same_as("Template and more", &story));
    assert!(!about(None, &titled).is_same_as("Template", &story));
}

#[test]
fn an_empty_field_is_the_same_as_none() {
    let story = StoryInput::default();
    let mut empty = story.clone();
    empty.fields.insert(FIELD.into(), "".into());
    for story in [&story, &empty] {
        assert!(about(Some(FIELD), story).is_same_as("", story));
        assert!(!about(Some(FIELD), story).is_same_as("Typed", story));
    }
}

/// Of a window, and those of the engine for the same folder. `meanwhile` is what the
/// engine or the disk does while the window creates a file.
fn files(meanwhile: fn(&EditorFiles) -> io::Result<()>) -> (TempDir, EditorFiles, EditorFiles) {
    let home = tempfile::tempdir().expect("temp dir");
    let folder = |name: &str| home.path().join(name);
    let folders = Folders {
        config: folder("config"),
        data: folder("data"),
        runtime: None,
        temp: folder("temp"),
    };
    let paths = Paths::in_folders(&folders, 501, &Profile::demo());
    let window = EditorFiles {
        meanwhile: Some(meanwhile),
        ..EditorFiles::new(&paths)
    };
    (home, window, EditorFiles::new(&paths))
}

/// The engine is another program, so it doesn't wait for the turn of the window.
fn engine_looks(window: &EditorFiles) {
    let engine = EditorFiles {
        turn: Arc::default(),
        meanwhile: None,
        ..window.clone()
    };
    let left = engine.left();
    assert_eq!((left.texts, left.unreadable), (vec![], vec![]));
}

/// The paths of all files with this end.
fn with_end(files: &EditorFiles, end: &str) -> Vec<PathBuf> {
    let all = fs::read_dir(&files.folder).expect("a folder").flatten();
    let all = all.map(|entry| entry.path());
    all.filter(|path| path.extension() == Some(end.as_ref()))
        .collect()
}

fn count(files: &EditorFiles) -> usize {
    fs::read_dir(&files.folder).expect("a folder").count()
}

#[test]
fn a_new_file_is_never_taken_for_one_that_was_left() {
    let (_home, window, engine) = files(|window| {
        engine_looks(window);
        Ok(())
    });
    let about = about(None, &StoryInput::default());

    let file = window.lend(&about, "Words").expect("a file");
    assert_eq!(engine.left().texts, []);
    drop(file);

    let left = engine.left();
    assert_eq!(left.unreadable, Vec::<PathBuf>::new());
    let [text] = left.texts.try_into().expect("one text");
    assert_eq!((text.about, text.text.as_str()), (about, "Words"));
}

/// An editor that runs on saves twice while the window removes its file.
#[test]
fn a_text_that_gets_a_file_of_its_own_keeps_what_it_belongs_to() {
    let (_home, window, engine) = files(|window| {
        engine_looks(window);
        Ok(())
    });
    let about = about(None, &StoryInput::default());
    let file = window.lend(&about, "One").expect("a file");
    let known = KnownText::of(file.id, "One");
    let aside = window.set_aside(&[known]).expect("works").expect("known");
    fs::write(file.path(), "Two").expect("written");

    window.put_back(aside);
    drop(file);

    let left = engine.left();
    assert_eq!(left.unreadable, Vec::<PathBuf>::new());
    let mut texts: Vec<_> = left.texts.into_iter().map(|x| (x.text, x.about)).collect();
    texts.sort_by(|one, other| one.0.cmp(&other.0));
    assert_eq!(
        texts,
        [("One".into(), about.clone()), ("Two".into(), about)]
    );
}

#[test]
fn a_text_that_the_disk_did_not_take_is_never_offered() {
    let (_home, window, engine) = files(|window| match with_end(window, TEXT).len() {
        0 => Ok(()),
        _ => Err(ErrorKind::StorageFull.into()),
    });

    let lent = window.lend(&about(None, &StoryInput::default()), "Words");

    let why = lent.map(|file| file.id).map_err(|error| error.kind());
    assert_eq!(why, Err(ErrorKind::StorageFull));
    // Counted first, because a look clears up a note without a text.
    assert_eq!((count(&window), engine.left().texts), (0, vec![]));
}

#[test]
fn a_file_that_can_not_be_created_leaves_nothing() {
    thread_local!(static HELD: RefCell<Option<File>> = const { RefCell::new(None) });
    let no_lock = |window: &EditorFiles| {
        let new = File::open(&with_end(window, NEW)[0])?;
        new.try_lock()?;
        HELD.set(Some(new));
        Ok(())
    };
    let no_name = |window: &EditorFiles| {
        // No file can take the name of a folder.
        fs::create_dir(with_end(window, NEW)[0].with_extension(ABOUT))
    };
    for (meanwhile, others) in [(no_lock as fn(&_) -> _, 0), (no_name, 1)] {
        let (_home, window, _) = files(meanwhile);
        let lent = window.lend(&about(None, &StoryInput::default()), "Words");
        assert!(lent.is_err());
        assert_eq!(count(&window), others);
    }
}

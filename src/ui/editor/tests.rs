use std::fs;
use std::os::unix::fs::PermissionsExt;

use tempfile::TempDir;
use uuid::Uuid;

use super::*;
use crate::domain::{PostInput, PostKind, StoryInput, StoryKey};
use crate::paths::{Folders, Profile};

/// An editor that is a script of `/bin/sh`, whose file is `$1`.
struct Home(TempDir);

impl Home {
    fn new() -> Self {
        Self(tempfile::tempdir().expect("temp dir"))
    }

    fn paths(&self) -> Paths {
        let folder = |name: &str| self.0.path().join(name);
        let folders = Folders {
            config: folder("config"),
            data: folder("data"),
            runtime: None,
            temp: folder("temp"),
        };
        Paths::in_folders(&folders, 501, &Profile::demo())
    }

    fn folder(&self) -> PathBuf {
        self.paths().data_dir.join("editing")
    }

    fn editor(&self, script: &str) -> Editor {
        let words = ["/bin/sh", "-c", script, "editor"];
        Editor {
            files: EditorFiles::new(&self.paths()),
            posts: EditorFiles::of_posts(&self.paths()),
            commands: vec![words.map(OsString::from).into()],
        }
    }

    fn files(&self) -> Vec<PathBuf> {
        let entries = fs::read_dir(self.folder()).expect("the folder");
        entries.map(|entry| entry.expect("a file").path()).collect()
    }
}

fn about(text: &str) -> EditedText {
    EditedText {
        draft: Uuid::from_u128(1),
        account: None,
        edits: None,
        field: None,
        input: StoryInput {
            text: text.into(),
            ..StoryInput::default()
        },
    }
}

#[test]
fn what_the_editor_saves_is_the_new_text_and_stays_until_it_is_safe() {
    let home = Home::new();
    let editor = home.editor(r#"echo "$(command cat "$1") and more" > "$1""#);

    let edited = editor.edit(What::Story(&about("Some words")));

    assert_eq!(edited.text.as_deref(), Some("Some words and more\n"));
    assert_eq!(edited.why, None);
    // As long as this window lives, the text is its own.
    let left = || editor.files.left().texts;
    assert_eq!(left(), []);
    drop(edited);
    let found = left();
    assert_eq!(found[0].text, "Some words and more\n");
    assert_eq!(found[0].about, about("Some words"));

    editor
        .files
        .remove(KnownText::of(found[0].file, &found[0].text));
    assert_eq!(home.files(), [] as [PathBuf; 0]);
}

#[test]
fn nobody_else_can_read_the_files() {
    let home = Home::new();
    let script = r#"stat -c %a "$1" "${1%md}json" "$(dirname "$1")" > "$1.modes" 2>/dev/null ||
        stat -f %Lp "$1" "${1%md}json" "$(dirname "$1")" > "$1.modes""#;
    home.editor(script).edit(What::Story(&about("Private")));

    let modes = fs::read_to_string(&home.files()[0]).expect("the modes");
    assert_eq!(modes, "600\n600\n700\n");
    let folder = fs::metadata(home.folder()).expect("the folder");
    assert_eq!(folder.permissions().mode() & 0o777, 0o700);
}

/// Such as one that opens a window of its own and returns at once.
#[test]
fn an_editor_that_changes_nothing_says_what_may_be_wrong() {
    let home = Home::new();
    let edited = home.editor("exit 0").edit(What::Story(&about("Before")));

    assert_eq!(edited.text, None);
    let why = "The editor changed nothing. If it opens a window of its own, it has to wait, such \
               as code --wait.";
    assert_eq!(edited.why.as_deref(), Some(why));
    assert_eq!(home.files(), [] as [PathBuf; 0]);
}

#[test]
fn an_editor_that_fails_leaves_what_it_saved() {
    let home = Home::new();
    let failed = "sh ended with an error, so the text is as before.";

    let quits = home.editor("exit 1").edit(What::Story(&about("Before")));
    assert_eq!((quits.text, quits.why.as_deref()), (None, Some(failed)));
    assert_eq!(home.files(), [] as [PathBuf; 0]);

    let crashes = home.editor(r#"echo Half > "$1"; kill -9 $$"#);
    let crashes = crashes.edit(What::Story(&about("Before")));
    assert_eq!(crashes.why.as_deref(), Some(failed));
    assert_eq!(crashes.text.as_deref(), Some("Half\n"));
}

#[test]
fn a_file_that_is_no_text_stays() {
    let home = Home::new();
    let editor = home.editor(r#"printf '\377' > "$1""#);
    let broken = editor.edit(What::Story(&about("Before")));

    assert_eq!(broken.text, None);
    let why = broken.why.expect("a reason");
    let left = editor.files.left().unreadable;
    assert!(left[0].exists());
    assert!(why.contains("the text is as before"), "{why}");
    assert!(why.contains(&left[0].display().to_string()), "{why}");
}

#[test]
fn the_wishes_of_the_user_come_first_and_missing_programs_are_skipped() {
    let home = Home::new();
    let commands = |visual: Option<&str>, editor: Option<&str>| {
        let variable = |name: &str| match name {
            "VISUAL" => visual.map(OsString::from),
            _ => editor.map(OsString::from),
        };
        Editor::of_user(&home.paths(), variable).commands
    };
    let first = |visual, editor| commands(visual, editor)[0].clone();
    assert_eq!(first(Some("code --wait"), Some("nano")), ["code", "--wait"]);
    assert_eq!(first(None, Some("nano")), ["nano"]);
    assert_eq!(first(Some(" "), None), ["nvim"]);
    assert_eq!(commands(None, None), [["nvim"], ["vim"], ["vi"]]);

    let missing = vec!["/nowhere/to-be-found".into()];
    let mut editor = home.editor(r#"echo Found > "$1""#);
    editor.commands.insert(0, missing.clone());
    assert_eq!(
        editor.edit(What::Story(&about(""))).text.as_deref(),
        Some("Found\n")
    );
    editor.commands = vec![missing];
    let why = editor.edit(What::Story(&about(""))).why.expect("a reason");
    assert!(why.starts_with("No editor was found."), "{why}");
}

#[test]
fn quotes_keep_spaces_and_nothing_goes_through_a_shell() {
    let cases: [(&str, &[&str]); 5] = [
        (r#""/My Apps/edit" -n"#, &["/My Apps/edit", "-n"]),
        (r"/My\ Apps/edit", &["/My Apps/edit"]),
        ("vim -c 'set tw=72'", &["vim", "-c", "set tw=72"]),
        ("vim; rm $HOME `x`", &["vim;", "rm", "$HOME", "`x`"]),
        ("  ", &[]),
    ];
    for (setting, expected) in cases {
        assert_eq!(words(OsStr::new(setting)), expected, "{setting}");
    }
}

#[test]
fn a_comment_has_its_own_files() {
    let home = Home::new();
    let about = EditedPost {
        draft: Uuid::from_u128(1),
        account: None,
        key: StoryKey("PAY-142".into()),
        kind: PostKind::Comment,
        input: PostInput {
            text: "One\n".into(),
            ..PostInput::default()
        },
    };
    let edited = home.editor("echo Two >> $1").edit(What::Post(&about));
    assert_eq!(edited.text.as_deref(), Some("One\nTwo\n"));
    let file = edited.file.expect("its file");
    let folder = home.paths().data_dir.join("editing-comments");
    assert!(folder.is_dir());
    drop(file);
}

#[test]
fn a_text_without_a_draft_leaves_no_file() {
    let home = Home::new();
    let script = r#"stat -c %a "$1" 2>/dev/null > "$1.mode" || stat -f %Lp "$1" > "$1.mode"
        mv "$1.mode" "$(dirname "$1")/../mode"; echo More >> "$1""#;
    let edited = home.editor(script).edit(What::Text("Before\n"));

    assert_eq!(edited.text.as_deref(), Some("Before\nMore\n"));
    assert_eq!(edited.why, None);
    assert_eq!(home.files(), [] as [PathBuf; 0]);
    let mode = home.paths().data_dir.join("mode");
    assert_eq!(fs::read_to_string(mode).expect("the mode"), "600\n");
}

#[test]
fn a_text_stays_if_its_editor_fails() {
    let home = Home::new();
    let nothing = home.editor("exit 0").edit(What::Text("Before"));
    assert_eq!(nothing.text, None);
    assert!(
        nothing
            .why
            .expect("a reason")
            .starts_with("The editor changed nothing.")
    );

    let crashes = home.editor(r#"echo Half > "$1"; kill -9 $$"#);
    let crashes = crashes.edit(What::Text("Before"));
    assert_eq!(crashes.text.as_deref(), Some("Half\n"));
    assert!(crashes.why.is_some());
    assert_eq!(home.files(), [] as [PathBuf; 0]);

    // Then only the file has what was saved.
    let editor = home.editor(r#"printf '\377' > "$1""#);
    let broken = editor.edit(What::Text("Before"));
    assert_eq!(broken.text, None);
    let file = home.files().remove(0);
    let why = broken.why.expect("a reason");
    assert!(
        why.contains(&file.display().to_string()),
        "it names the file"
    );
    // The next form for a story must not offer it.
    assert_eq!(editor.files.left().unreadable, [] as [PathBuf; 0]);
}

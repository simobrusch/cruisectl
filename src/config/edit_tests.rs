use std::fs::Permissions;
use std::os::unix::fs::{PermissionsExt, symlink};

use tempfile::TempDir;

use super::*;

const JIRA: &str = "[jira]\nsite = \"example.atlassian.net\"\nemail = \"alex@example.com\"\n";

fn account() -> JiraConfig {
    JiraConfig {
        site: "example.atlassian.net".into(),
        email: "alex@example.com".into(),
        board: Some(42),
    }
}

/// Settings in a folder of their own.
struct Settings {
    folder: TempDir,
    file: PathBuf,
}

impl Settings {
    fn new(text: &str) -> Self {
        let folder = TempDir::new().expect("temp dir");
        let file = folder.path().join("default.toml");
        fs::write(&file, text).expect("write");
        Self { folder, file }
    }

    fn complete(&self) -> Result<(), EditError> {
        complete(&self.file, None, &account())
    }

    fn text(&self) -> String {
        fs::read_to_string(&self.file).expect("read")
    }

    fn files(&self) -> usize {
        fs::read_dir(self.folder.path()).expect("list").count()
    }
}

fn completed(text: &str) -> String {
    let settings = Settings::new(text);
    settings.complete().expect("should succeed");
    assert_eq!(settings.files(), 1, "nothing else is left");
    settings.text()
}

#[test]
fn comments_in_the_settings_stay() {
    let before = "# Mine\n\n[jira] # work\nemail = \"alex@example.com\"   # not the old one\n\
                  site=\"example.atlassian.net\"\n\n[keys]\n# vim\nundo = [\"U\"]\n";

    let after = completed(before);

    assert_eq!(
        after,
        "# Mine\n\n[jira] # work\nemail = \"alex@example.com\"   # not the old one\nboard = 42\n\
         site=\"example.atlassian.net\"\n\n[keys]\n# vim\nundo = [\"U\"]\n"
    );
}

#[test]
fn the_board_is_added_in_every_way_to_write_a_table() {
    let cases = [
        // Without a line end, with the line ends of Windows, and indented.
        (JIRA.trim_end().to_string(), format!("{JIRA}board = 42")),
        (
            JIRA.replace('\n', "\r\n"),
            format!("{JIRA}board = 42\n").replace('\n', "\r\n"),
        ),
        (
            JIRA.replace("\nemail", "\n  email"),
            format!("{JIRA}  board = 42\n").replace("\nemail", "\n  email"),
        ),
        (
            "jira = { site = \"example.atlassian.net\", email = \"alex@example.com\" }\n".into(),
            "jira = { site = \"example.atlassian.net\", email = \"alex@example.com\", board = 42 }\n"
                .into(),
        ),
        (
            "jira.site = \"example.atlassian.net\"\njira.email = \"alex@example.com\"\n".into(),
            "jira.site = \"example.atlassian.net\"\njira.email = \"alex@example.com\"\n\
             jira.board = 42\n"
                .into(),
        ),
    ];

    for (before, after) in cases {
        assert_eq!(completed(&before), after);
    }
}

#[test]
fn a_missing_account_is_added_at_the_end() {
    let table = format!("{JIRA}board = 42\n");

    assert_eq!(completed(""), table);
    assert_eq!(completed("# mine\n"), format!("# mine\n\n{table}"));
    assert_eq!(
        completed("[keys]\nundo = [\"U\"]"),
        format!("[keys]\nundo = [\"U\"]\n\n{table}")
    );
}

#[test]
fn a_link_stays_and_only_the_owner_can_read_the_file() {
    let settings = Settings::new(JIRA);
    fs::set_permissions(&settings.file, Permissions::from_mode(0o640)).expect("chmod");
    let link = settings.folder.path().join("link.toml");
    symlink(&settings.file, &link).expect("link");

    complete(&link, None, &account()).expect("should succeed");

    assert!(link.symlink_metadata().expect("exists").is_symlink());
    assert!(settings.text().contains("board = 42"));
    let mode = settings.file.metadata().expect("exists").permissions();
    assert_eq!(mode.mode() & 0o777, 0o600);
}

#[test]
fn a_file_that_must_not_change_stays() {
    let settings = Settings::new(JIRA);
    fs::set_permissions(&settings.file, Permissions::from_mode(0o400)).expect("chmod");

    let error = settings.complete().expect_err("should fail").to_string();

    assert!(error.contains("is read-only"), "{error}");
    assert!(error.ends_with("board = 42"), "{error}");
    assert_eq!(settings.text(), JIRA);
    assert_eq!(settings.files(), 1);
}

/// Someone may have edited the file while the setup asked its questions.
#[test]
fn a_file_that_has_changed_since_is_not_overwritten() {
    for text in [
        JIRA.replace("alex", "sam"),
        format!("{JIRA}board = 7\n"),
        "[jira\n".to_string(),
    ] {
        let settings = Settings::new(&text);

        settings.complete().expect_err("should fail");

        assert_eq!(settings.text(), text);
    }
}

#[test]
fn a_mouse_that_is_off_stays_off() {
    let after = completed("mouse = false\n");
    let config = Config::parse(&after, None).expect("valid");
    assert!(!config.mouse, "{after}");
}

/// Whatever way of writing the account is tried, no other setting may change.
#[test]
fn every_other_setting_has_to_stay() {
    let parse = |text: &str| Config::parse(text, None).expect("valid");
    let old = parse("leave_terminal = \"f12\"\n");
    let with_account = completed("leave_terminal = \"f12\"\n");
    assert!(is_same_besides_jira(&parse(&with_account), &old));

    for other in [
        "",
        "leave_terminal = \"f11\"\n",
        "leave_terminal = \"f12\"\nmouse = false\n",
        "leave_terminal = \"f12\"\n[keys]\nundo = [\"U\"]\n",
    ] {
        assert!(!is_same_besides_jira(&parse(other), &old), "{other:?}");
    }
}

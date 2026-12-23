use std::fs;
use std::os::unix::fs::symlink;
use std::sync::mpsc::channel;
use std::time::Duration;

use rustix::fs::{CWD, FileType, Mode};
use tempfile::TempDir;

use super::*;

/// A repo with `docs/story.md`, next to a file that isn't in the repo.
struct Place {
    folder: TempDir,
}

impl Place {
    fn new() -> Self {
        let folder = TempDir::new().expect("temp dir");
        fs::create_dir_all(folder.path().join("repo/docs")).expect("create");
        let place = Self { folder };
        fs::write(place.repo().join("docs/story.md"), "inside").expect("write");
        fs::write(place.outside(), "outside").expect("write");
        place
    }

    fn repo(&self) -> PathBuf {
        self.folder.path().join("repo")
    }

    fn outside(&self) -> PathBuf {
        self.folder.path().join("secret.md")
    }

    fn read(&self, path: impl Into<PathBuf>) -> Result<String, FileError> {
        let path = path.into();
        let repo = self.repo();
        TemplateFile { path, repo }.read()
    }

    fn put(&self, content: &[u8]) -> Result<String, FileError> {
        fs::write(self.repo().join("a.md"), content).expect("write");
        self.read("a.md")
    }
}

#[test]
fn a_file_is_read_by_any_kind_of_path() {
    let place = Place::new();
    symlink("docs/story.md", place.repo().join("link.md")).expect("link");
    symlink(place.repo().join("docs"), place.repo().join("all")).expect("link");

    for path in [
        "docs/story.md",
        "./docs/../docs/story.md",
        "link.md",
        "all/story.md",
    ] {
        assert_eq!(place.read(path).expect(path), "inside");
    }
    assert_eq!(place.read(place.outside()).expect("absolute"), "outside");
}

/// The repo itself may be a link.
#[test]
fn a_linked_repo_works() {
    let place = Place::new();
    let repo = place.folder.path().join("link");
    symlink(place.repo(), &repo).expect("link");
    let path = "docs/story.md".into();

    assert_eq!(TemplateFile { path, repo }.read().expect("reads"), "inside");
}

#[test]
fn a_path_out_of_the_repo_is_refused() {
    let place = Place::new();
    symlink(place.outside(), place.repo().join("link.md")).expect("link");
    symlink("..", place.repo().join("up")).expect("link");
    // Its path starts like the one of the repo.
    let twin = place.folder.path().join("repo-2");
    fs::create_dir(&twin).expect("create");
    fs::write(twin.join("a.md"), "outside").expect("write");

    for path in [
        "../secret.md",
        "docs/../../secret.md",
        "link.md",
        "up/secret.md",
        "../repo-2/a.md",
    ] {
        let read = place.read(path);
        assert!(matches!(read, Err(FileError::Outside)), "{path}: {read:?}");
    }
}

/// As if the link had been put there after the path was checked.
#[test]
fn a_link_put_there_meanwhile_is_not_followed() {
    let place = Place::new();
    symlink(place.outside(), place.repo().join("link.md")).expect("link");
    symlink("..", place.repo().join("up")).expect("link");
    let open = |path: &str| open_beneath(&place.repo(), Path::new(path)).map(read_text);

    assert!(matches!(open("docs/story.md"), Ok(Ok(text)) if text == "inside"));
    for path in ["link.md", "up/secret.md"] {
        let opened = open(path);
        assert!(
            matches!(opened, Err(FileError::Io(_))),
            "{path}: {opened:?}"
        );
    }
}

#[test]
fn a_missing_file_and_a_missing_repo_are_named() {
    let place = Place::new();
    let lost = TemplateFile {
        path: "a.md".into(),
        repo: "/nonexistent".into(),
    };

    assert!(matches!(place.read("b.md"), Err(FileError::Missing)));
    assert!(matches!(
        place.read("/nonexistent"),
        Err(FileError::Missing)
    ));
    assert!(matches!(lost.read(), Err(FileError::Missing)));
}

#[test]
fn a_folder_is_refused() {
    let place = Place::new();

    for path in ["docs", ".", "", "/"] {
        let read = place.read(path);
        assert!(
            matches!(read, Err(FileError::NotAFile)),
            "{path:?}: {read:?}"
        );
    }
}

#[test]
fn a_pipe_or_a_device_is_refused_at_once() {
    let place = Place::new();
    let pipe = place.repo().join("pipe");
    rustix::fs::mknodat(CWD, &pipe, FileType::Fifo, Mode::RUSR | Mode::WUSR, 0).expect("pipe");
    let (tell, told) = channel();

    std::thread::spawn(move || {
        let root = place.repo();
        let reads =
            ["pipe".into(), root.join("pipe"), "/dev/zero".into()].map(|x: PathBuf| place.read(x));
        // Without the look at the path before, as if it was put there meanwhile.
        let late = open_beneath(&root, Path::new("pipe")).and_then(read_text);
        tell.send((reads, late)).expect("send");
    });

    let (reads, late) = told
        .recv_timeout(Duration::from_secs(10))
        .expect("no blocking");
    for read in reads.into_iter().chain([late]) {
        assert!(matches!(read, Err(FileError::NotAFile)), "{read:?}");
    }
}

#[test]
fn a_file_of_64_kb_is_the_largest() {
    let place = Place::new();

    assert_eq!(place.put(&vec![b'a'; 65_536]).expect("fits").len(), 65_536);
    assert!(matches!(
        place.put(&vec![b'a'; 65_537]),
        Err(FileError::TooLarge)
    ));
}

/// A file may say that it is empty and never end, or grow while it is read.
#[test]
fn a_file_is_not_trusted_about_its_size() {
    let maps = File::open("/proc/self/maps");
    let Ok(maps) = maps else { return };

    assert!(!read_text(maps).expect("reads").is_empty());
}

#[test]
fn text_in_another_encoding_is_refused() {
    let place = Place::new();

    assert!(matches!(place.put(b"Gr\xfc\xdfe"), Err(FileError::NotText)));
    assert!(matches!(place.put(b"\xff\xfea\0"), Err(FileError::NotText)));
}

#[test]
fn windows_files_read_like_others() {
    let place = Place::new();

    assert_eq!(
        place.put(b"\xef\xbb\xbfa\r\n\r\nb").expect("reads"),
        "a\n\nb"
    );
}

/// A repo can come from anyone.
#[test]
fn hidden_characters_are_removed() {
    let place = Place::new();

    let text = place.put("a\u{202e}\u{200b}\x1b[2J\tb\n".as_bytes());

    assert_eq!(text.expect("reads"), "a[2J\tb\n");
}

#[test]
fn the_settings_name_the_file() {
    let folder = TempDir::new().expect("temp dir");
    let path = |name: &str| {
        let path = folder.path().join(name);
        fs::create_dir_all(&path).expect("create");
        path
    };
    let (web, api) = (path("web"), path("api"));
    let text = format!(
        "[[repos]]\npath = {web:?}\njira_projects = [\"PAY\"]\ntemplates = {{ bug = \"web.md\" }}\n\
         [[repos]]\npath = {api:?}\njira_projects = [\"OPS\", \"PAY\"]\n\
         templates = {{ bug = \"api.md\", \"User Story\" = \"/srv/a.md\", \"U\u{308}bung\" = \"/srv/u.md\" }}\n"
    );
    let config = Config::parse(&text, None).expect("loads");
    let find = |project, kind| {
        let file = TemplateFile::find(&config, project, kind)?;
        Some((file.repo, file.path.display().to_string()))
    };

    assert_eq!(find("PAY", "Bug"), Some((web, "web.md".into())));
    assert_eq!(
        find("PAY", "User story"),
        Some((api.clone(), "/srv/a.md".into()))
    );
    assert_eq!(find("OPS", "bug"), Some((api.clone(), "api.md".into())));
    // The same letter, put together in another way.
    assert_eq!(
        find("PAY", "\u{fc}bung"),
        Some((api.clone(), "/srv/u.md".into()))
    );
    assert_eq!(find("PAY", "Task"), None);
    assert_eq!(find("WEB", "Bug"), None);
}

#[test]
fn a_problem_is_shown_in_one_safe_line() {
    let problem = TemplateProblem {
        path: "/a\n\x1b/b.md".into(),
        line: None,
        reason: "There is no\nsuch file.".into(),
        serious: false,
    };

    let shown = "The template /a /b.md is not used: There is no such file.";
    assert_eq!(problem.to_string(), shown);
    let problem = TemplateProblem {
        line: Some(3),
        ..problem
    };
    let shown = "The template /a /b.md has a mistake in line 3: There is no such file.";
    assert_eq!(problem.to_string(), shown);
}

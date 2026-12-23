use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use crate::git::Head;
use crate::git::status::{Index, Status};

#[test]
fn paths_can_have_any_bytes() {
    let text = b"# branch.oid (initial)\0# branch.head a b\0\
        1 .M N... 100644 100644 100644 aa bb odd \xff\nname\0\
        u UU N... 1 2 3 4 a b c two words\0? new\tone\0! target/\0";

    let status = Status::parse(&text[..]).expect("should read");

    let odd = PathBuf::from(OsStr::from_bytes(b"odd \xff\nname"));
    assert_eq!(status.head, Head::Branch("a b".to_string()));
    assert_eq!(status.commit, None);
    let changed: Vec<PathBuf> = status.changed.into_iter().collect();
    assert_eq!(changed, [odd, PathBuf::from("two words")]);
    assert_eq!(status.untracked, [Path::new("new\tone")]);
    assert_eq!(status.ignored, [Path::new("target/")]);
}

#[test]
fn hidden_files_submodules_and_folders_are_found() {
    let text = b"H 100644 aa 0\ta/b/c d\0h 100644 aa 0\tx\0S 100644 aa 0\ty\0\
        H 160000 aa 0\tlib\0";

    let index = Index::parse(&text[..]).expect("should read");

    assert_eq!(index.hidden, [Path::new("x"), Path::new("y")]);
    assert_eq!(index.submodules, [Path::new("lib")]);
    let folders: Vec<PathBuf> = index.folders.into_iter().collect();
    assert_eq!(folders, [Path::new("a"), Path::new("a/b")]);
}

#[test]
fn an_answer_that_makes_no_sense_is_an_error() {
    assert!(Status::parse(&b"hello\0"[..]).is_err());
    assert!(Index::parse(&b"hello\0"[..]).is_err());
}

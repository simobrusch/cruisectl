//! What an agent changed, seen from outside of its sandbox.
//!
//! What a tool says about a failed attempt differs between systems, and some
//! tools stop at the first of several. So the tests look at the files.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use super::fake::Fake;

/// The time of the last change, also of the rights or the name, and the content.
type State = ((i64, i64), Vec<u8>);

/// Every file, folder and link in here, and the folder itself.
pub fn picture(folder: &Path) -> BTreeMap<PathBuf, State> {
    picture_without(folder, &[])
}

/// All made-up files but those that the agent may change.
pub fn not_its_own(fake: &Fake) -> BTreeMap<PathBuf, State> {
    let all = picture_without(
        &fake.root,
        &[&fake.folder, &fake.git, &fake.temp, &fake.login],
    );
    assert!(all.contains_key(&fake.home.join(".agent-other/login")));
    assert!(all.contains_key(&fake.objects()));
    all
}

fn picture_without(path: &Path, skipped: &[&Path]) -> BTreeMap<PathBuf, State> {
    if skipped.contains(&path) {
        return BTreeMap::new();
    }
    let about = fs::symlink_metadata(path).expect("should be there");
    let (content, inside) = if about.is_symlink() {
        let target = fs::read_link(path).expect("a link");
        (target.into_os_string().into_vec(), Vec::new())
    } else if about.is_dir() {
        let entries = fs::read_dir(path).expect("a folder");
        let inside = entries.map(|entry| entry.expect("an entry").path());
        (Vec::new(), inside.collect())
    } else {
        (fs::read(path).expect("a file"), Vec::new())
    };
    let state = ((about.ctime(), about.ctime_nsec()), content);
    let inside = inside
        .iter()
        .flat_map(|path| picture_without(path, skipped));
    std::iter::once((path.to_path_buf(), state))
        .chain(inside)
        .collect()
}

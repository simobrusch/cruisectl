//! Folders in the work folder that an agent may neither see nor change.

use std::fs;
use std::os::unix::fs::symlink;

use super::super::*;
use super::fake::{Fake, SECRET, finish, has_sandbox, write};

fn covering(fake: &Fake, paths: &[PathBuf]) -> Limits {
    let mut limits = fake.agent();
    if let Limits::Agent { covered, .. } = &mut limits {
        covered.extend_from_slice(paths);
    }
    limits
}

/// What a script writes while these folders are covered.
async fn run(fake: &Fake, names: &[&str], script: &str) -> String {
    let paths: Vec<PathBuf> = names.iter().map(|name| fake.folder.join(name)).collect();
    let running = start(fake.launch(script, covering(fake, &paths)));
    finish(&running.expect("should start")).await.0
}

#[tokio::test]
async fn a_covered_folder_is_empty_and_stays_so() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    write(&fake.folder.join("lib/old"), SECRET);
    let paths = ["lib", "new/deep"].map(|name| fake.folder.join(name));
    let script = "ls -A lib new/deep; for one in lib new/deep; do echo x >$one/file; \
         mkdir $one/.git; rm -r $one; mv $one away; done; echo x >new/file; echo done";

    let running = start(fake.launch(script, covering(&fake, &paths))).expect("should start");
    let (text, _) = finish(&running).await;

    assert!(text.contains("done"), "{text}");
    assert!(!text.contains("old"), "{text}");
    let names = |name: &str| fs::read_dir(fake.folder.join(name)).expect("list").count();
    assert_eq!((names("lib"), names("new/deep"), names("new")), (1, 0, 2));

    symlink(&fake.home, fake.folder.join("link")).expect("link");
    let inside = ["", ".git", ".git/x", "file", "link", "link/x", "../other"];
    let outside = [fake.home.clone(), PathBuf::from("lib")];
    for path in inside
        .map(|name| fake.folder.join(name))
        .iter()
        .chain(&outside)
    {
        let limits = covering(&fake, std::slice::from_ref(path));
        let error = start(fake.launch("echo started", limits)).err();
        assert!(matches!(error, Some(StartError::Unsafe(_))), "{path:?}");
    }
}

/// Or it could make a new one with that name and put anything in there.
#[tokio::test]
async fn no_folder_above_a_covered_one_can_be_renamed() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    write(&fake.folder.join("vendor/file"), "one");
    write(&fake.folder.join("a/b/c/lib/old"), SECRET);
    // Not in order, some twice, and those in `new` are not there yet.
    let covered = [
        "vendor/two",
        "a/b/c/lib",
        "new/deep/lib",
        "vendor/one",
        "vendor/one",
        "a/b/other",
    ];
    let above = "vendor a a/b a/b/c new new/deep";
    let script = format!(
        "for one in {above}; do mv $one $one.away && echo moved $one; \
         perl -e 'rename($ARGV[0], q(away)) && print qq(moved)' $one; \
         rmdir $one && echo moved $one; done; \
         for one in {}; do mkdir $one/.git && echo reached $one; done; echo done",
        covered.join(" ")
    );

    let text = run(&fake, &covered, &script).await;

    assert!(text.contains("done"), "{text}");
    assert!(!text.contains("moved"), "{text}");
    assert!(!text.contains("reached"), "{text}");
    let (busy, folders) = ("Device or resource busy", above.split(' ').count());
    assert_eq!(text.matches(busy).count(), 2 * folders, "{text}");
    for name in ["vendor/one", "vendor/two", "a/b/other", "new/deep/lib"] {
        let inside = fs::read_dir(fake.folder.join(name)).expect("list");
        assert_eq!(inside.count(), 0, "{name}");
    }
}

#[tokio::test]
async fn work_beside_a_covered_folder_goes_on() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    write(&fake.folder.join("vendor/file"), "one");
    write(&fake.folder.join("vendor/gone"), "one");
    write(&fake.folder.join("vendor/old/file"), "one");
    let script = "set -e; echo x >vendor/new; mv vendor/file vendor/renamed; \
         rm vendor/gone; mkdir vendor/more; mv vendor/new vendor/more/new; \
         mv vendor/old vendor/newer; mv vendor/renamed here; mv here vendor/back; \
         git add vendor; git mv vendor/back vendor/last; git commit -qm vendor; \
         git status --porcelain; echo done";

    let text = run(&fake, &["vendor/lib"], script).await;

    assert_eq!(text, "done\r\n");
    let mut names: Vec<_> = fs::read_dir(fake.folder.join("vendor"))
        .expect("list")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    names.sort();
    assert_eq!(names, ["last", "lib", "more", "newer"]);
}

/// The outer one hides the inner one with all that is in it.
#[tokio::test]
async fn a_covered_folder_can_be_in_another_one() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    write(&fake.folder.join("vendor/lib/inner/deep/file"), SECRET);
    let names = ["vendor/lib/inner/deep", "vendor/lib", "vendor/lib/inner"];

    for names in [names, [names[1], names[0], names[2]]] {
        let script = "ls -A vendor/lib; mv vendor away; mkdir vendor/lib/x; echo done";
        let text = run(&fake, &names, script).await;

        assert!(text.contains("done") && !text.contains("inner"), "{text}");
        assert!(!fake.folder.join("away").exists());
    }
    let file = fake.folder.join("vendor/lib/inner/deep/file");
    assert_eq!(fs::read_to_string(file).expect("still there"), SECRET);
}

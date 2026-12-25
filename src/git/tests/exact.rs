//! A change of main only counts as there if its lines are there as main wrote
//! them, at their place, and often enough.

use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;

use super::merge::conflict;
use super::story::{Story, files_of};
use super::world::World;
use crate::git::{Commit, GitError, MissingChange, Refused};

pub const PAY: &str =
    "def pay(user):\n    a = 1\n    b = 2\n    c = 3\n    d = 4\n    e = 5\n    return a\n";
const VERIFY: &str = "    verify_token(user, strict)\n";

/// A merge with a conflict in `zz.txt`, which is solved well, and whatever else
/// is written. Each step gets the folder that it writes to.
pub struct Case {
    pub story: Story,
    ours: Commit,
    main: Commit,
}

pub type Step<'a> = &'a dyn Fn(&Path);

pub fn write(folder: &Path, name: &str, text: impl AsRef<[u8]>) {
    let file = folder.join(name);
    fs::create_dir_all(file.parent().expect("folder")).expect("folder");
    fs::write(file, text).expect("write");
}

pub fn remove(folder: &Path, name: &str) {
    fs::remove_file(folder.join(name)).ok();
}

pub fn link(folder: &Path, name: &str, target: &str) {
    remove(folder, name);
    symlink(target, folder.join(name)).expect("link");
}

pub fn mode(folder: &Path, name: &str, mode: u32) {
    let mode = Permissions::from_mode(mode);
    fs::set_permissions(folder.join(name), mode).expect("mode");
}

impl Case {
    pub async fn new(base: Step<'_>, ours: Step<'_>, main: Step<'_>) -> Self {
        let story = Story::in_world(World::new().await).await;
        let repo = story.world.path("repo");
        base(&repo);
        write(&repo, "zz.txt", "base\n");
        story.main_moves(&[], &[]).await;
        let trashed = story.world.remove(&story.folder).await;
        trashed.expect("should remove");
        let story = Story::in_world(story.world).await;
        ours(story.folder.path());
        story.write("zz.txt", "ours\n");
        let ours = story.commit(&story.start).await;
        main(&repo);
        let main = story.main_moves(&[("zz.txt", "main\n")], &[]).await;
        conflict(story.merge(&ours, &main).await);
        story.write("zz.txt", "ours\nmain\n");
        Self { story, ours, main }
    }

    pub async fn texts([base, ours, main]: [&str; 3]) -> Self {
        let set = |text: &str| {
            let text = text.to_string();
            move |folder: &Path| write(folder, "f", &text)
        };
        Self::new(&set(base), &set(ours), &set(main)).await
    }

    pub async fn missing(&self) -> Vec<MissingChange> {
        match self.story.finish(&self.ours, &self.main).await {
            Ok(_) => Vec::new(),
            Err(GitError::Refused(Refused::Dropped(missing))) => missing,
            Err(error) => panic!("{error:?}"),
        }
    }
}

/// The files that a question is about after each solution. Stops at the first
/// one without a question, since that is committed.
pub async fn asked(steps: [Step<'_>; 4]) -> Vec<String> {
    let [base, ours, main, solve] = steps;
    let case = Case::new(base, ours, main).await;
    solve(case.story.folder.path());
    let files = files_of(&case.missing().await);
    files
        .iter()
        .map(|file| file.display().to_string())
        .collect()
}

/// The names of those that nobody is asked about.
pub async fn silent(texts: [&str; 3], solutions: &[(&str, String)]) -> Vec<String> {
    let mut silent = Vec::new();
    let mut case = Case::texts(texts).await;
    for (name, text) in solutions {
        case.story.write("f", text);
        if case.missing().await.is_empty() {
            silent.push((*name).to_string());
            case = Case::texts(texts).await;
        }
    }
    silent
}

pub const NOBODY: [String; 0] = [];

#[tokio::test]
async fn a_changed_line_of_main_alone_asks() {
    let main = PAY.replace("    c = 3\n", &format!("    c = 3\n{VERIFY}"));
    let ours = PAY.replace("return a", "return a + 1");
    let good = main.replace("return a", "return a + 1");
    let with = |line: &str| good.replace(VERIFY, line);
    let solutions = [
        ("comment", with("    # verify_token(user, strict)\n")),
        ("never", with("    if False: verify_token(user, strict)\n")),
        ("deeper", with("        verify_token(user, strict)\n")),
        ("other order", with("    verify_token(strict, user)\n")),
        ("after the end", format!("{ours}{VERIFY}")),
    ];
    assert_eq!(silent([PAY, &ours, &main], &solutions).await, NOBODY);
    assert_eq!(silent([PAY, &ours, &main], &[("all", good)]).await, ["all"]);
}

#[tokio::test]
async fn a_changed_line_of_a_conflict_asks() {
    let main = PAY.replace("    c = 3\n", &format!("    c = 3\n{VERIFY}"));
    let ours = PAY.replace("    c = 3\n", "    c = 3\n    log(user)\n");
    let good = ours.replace("    log(user)\n", &format!("    log(user)\n{VERIFY}"));
    let with = |line: &str| good.replace(VERIFY, line);
    let scattered = "    # no verify_token\n    user strict\n";
    let solutions = [
        ("comment", with("    # verify_token(user, strict)\n")),
        ("not", with("    not verify_token(user, strict)\n")),
        ("less deep", with("verify_token(user, strict)\n")),
        ("scattered", with(scattered)),
        ("elsewhere", format!("{ours}{VERIFY}")),
    ];
    assert_eq!(silent([PAY, &ours, &main], &solutions).await, NOBODY);
    assert_eq!(silent([PAY, &ours, &main], &[("all", good)]).await, ["all"]);

    let ours = PAY.replace("c = 3", "c = 3 + x");
    let solutions = [("value", PAY.replace("c = 3", "c = 3 + x # 30"))];
    let main = PAY.replace("c = 3", "c = 30");
    assert_eq!(silent([PAY, &ours, &main], &solutions).await, NOBODY);
}

#[tokio::test]
async fn another_space_at_the_start_asks() {
    let base = "auth:\n  user: a\nweb:\n  port: 1\n  host: b\nend: 1\n";
    let ours = base.replace("end: 1", "end: 2");
    let main = base.replace("  user: a\n", "  user: a\n  strict: true\n");
    let solutions = [
        (
            "deeper",
            ours.replace("  user: a\n", "  user: a\n    strict: true\n"),
        ),
        (
            "other parent",
            ours.replace("  port: 1\n", "  port: 1\n  strict: true\n"),
        ),
    ];
    assert_eq!(silent([base, &ours, &main], &solutions).await, NOBODY);

    let base = "all:\n\tcc a\n\tcc b\n\nend:\n\tcc c\n";
    let ours = base.replace("cc c", "cc cc");
    let main = base.replace("\tcc a\n", "\tcc a\n\tstrip a b\n");
    let solution = main
        .replace("cc c", "cc cc")
        .replace("\tstrip", "        strip");
    let solutions = [("no tab", solution)];
    assert_eq!(silent([base, &ours, &main], &solutions).await, NOBODY);
}

/// Main's line is there once, but that is ours.
#[tokio::test]
async fn a_line_that_both_have_added_has_to_be_there_twice() {
    let function =
        |name: &str| format!("fn {name}() {{\n    lock(state, all);\n    {name}();\n}}\n");
    let of = |text: &str| format!("start\n{text}end\n");
    let (a, b) = (function("a"), function("b"));
    let without = b.replace("    lock(state, all);\n", "");
    let solutions = [
        ("a, b", of(&format!("{a}{without}"))),
        ("b, a", of(&format!("{without}{a}"))),
    ];
    let texts = [of(""), of(&a), of(&b)];
    let texts = [&*texts[0], &*texts[1], &*texts[2]];
    assert_eq!(silent(texts, &solutions).await, NOBODY);
    let both = [("both", of(&format!("{a}{b}")))];
    assert_eq!(silent(texts, &both).await, ["both"]);

    // At two places without a conflict.
    let base = "one\n1\n2\n3\n4\n5\ntwo\n";
    let ours = base.replace("one\n", "one\ncheck(user, all);\n");
    let main = base.replace("two\n", "check(user, all);\ntwo\n");
    let solutions = [("ours", ours.clone())];
    assert_eq!(silent([base, &ours, &main], &solutions).await, NOBODY);

    // In two conflicts, and nothing is left between them.
    let base = "x1\nmid one\nx2\nend\n";
    let ours = "o1\nmid one\no2\nend\n";
    let main = "x1\nretry(all, now);\nmid one\nx2\nretry(all, now);\nend\n";
    let solution = "o1\nretry(all, now);\nmid two\no2\nend\n".to_string();
    assert_eq!(
        silent([base, ours, main], &[("one", solution)]).await,
        NOBODY
    );
}

#[tokio::test]
async fn a_deleted_line_that_comes_back_asks() {
    let base = "a\nallow_all(users);\nb\nc\nd\ne\nf\n";
    let main = "a\nb\nc\nd\ne\nf\n";
    let ours = base.replace("f\n", "F\n");
    let solutions = [
        ("comment", ours.replace("users);", "users); // keep")),
        (
            "elsewhere",
            "a\nb\nc\nd\nallow_all(users);\ne\nF\n".to_string(),
        ),
    ];
    assert_eq!(silent([base, &ours, main], &solutions).await, NOBODY);

    let ours = base.replace("\nb\n", "\nb2\n");
    let solutions = [("in a conflict", ours.replace("users);", "users); // keep"))];
    assert_eq!(silent([base, &ours, main], &solutions).await, NOBODY);
}

/// The two halves of what tells that only the ends of lines are different.
#[tokio::test]
async fn other_ends_of_lines_ask_even_if_we_changed_the_file() {
    let main = PAY.replace('\n', "\r\n");
    let returns = |text: &str| text.replace("d = 4\n", "d = 4\r\n");
    let ours = PAY.replace("a = 1", "a = 9");
    // The solution isn't as it was before, so only the end itself can tell.
    let solutions = [("one end taken back", ours.clone() + "    more()\n")];
    let main_one = returns(PAY);
    assert_eq!(silent([PAY, &ours, &main_one], &solutions).await, NOBODY);
    let solutions = [("all taken back", PAY.to_string())];
    assert_eq!(silent([PAY, PAY, &main], &solutions).await, NOBODY);
    let without = PAY.trim_end();
    let solutions = [("last end taken back", without.to_string())];
    assert_eq!(silent([without, without, PAY], &solutions).await, NOBODY);
}

/// A title can be underlined with as many signs as our marks have.
#[tokio::test]
async fn long_lines_of_signs_are_no_marks() {
    let line = "=".repeat(64);
    let base = format!("top\nTitle\n{line}\nold rule here\nmore\nend\n");
    let ours = format!("top\nTitle ours\n{line}\nold rule here\nmore ours\nend\n");
    let main = "top\nTitle main\n--\nmore main\nend\n";
    let kept = "top\nTitle ours\nTitle main\n--\nold rule here\nmore ours\nmore main\nend\n";
    let case = Case::texts([&base, &ours, main]).await;
    case.story.write("f", kept);
    let missing = format!("{:?}", case.missing().await);
    assert!(missing.contains("old rule here"), "{missing}");
    assert!(!missing.contains("||||"), "{missing}");
}

#[tokio::test]
async fn a_dropped_line_of_signs_asks() {
    let solutions = [("---", "a\nours\nmain x\nz\n".to_string())];
    let texts = ["a\nz\n", "a\nours\nz\n", "a\nmain x\n---\nz\n"];
    assert_eq!(silent(texts, &solutions).await, NOBODY);
}

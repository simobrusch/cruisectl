//! Merges that lose something of main. Each loss has to be found, whatever else
//! makes the solution look right.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;

use super::merge::conflict;
use super::story::{Story, is_dropped};
use crate::git::{Commit, Missing, MissingChange, MissingLines, Spot};

const START: &str = "use a;\n\nfn one() {\n    first();\n}\n\nfn two() {\n    second();\n}\n";

fn with_end(text: &str) -> String {
    format!("{START}{text}")
}

/// Both sides have changed `a.rs`, main also other files.
struct Merge {
    story: Story,
    ours: Commit,
    main: Commit,
}

impl Merge {
    async fn new(ours: &str, main: &str, others: &[(&str, &str)], gone: &[&str]) -> Self {
        let files = [("a.rs", START), ("b.rs", START), ("c.rs", "c1\nc2\n")];
        let story = Story::with_files(&files).await;
        story.write("a.rs", ours);
        story.write("mine.rs", "mine\n");
        let before = story.start.clone();
        let ours = story.commit(&before).await;
        let files = [&[("a.rs", main)], others].concat();
        let main = story.main_moves(&files, gone).await;
        conflict(story.merge(&ours, &main).await);
        Self { story, ours, main }
    }

    async fn lacks(&self, files: &[&str]) -> Vec<MissingChange> {
        let finished = self.story.finish(&self.ours, &self.main).await;
        let missing = is_dropped(finished, files);
        assert_eq!(self.story.head(), self.ours, "nothing is committed");
        missing
    }

    async fn is_fine(&self) {
        let finished = self.story.finish(&self.ours, &self.main).await;
        finished.expect("finish");
    }
}

/// The lines of main that aren't there, and those that should be gone.
fn told(change: &MissingChange) -> (Vec<&str>, Vec<&str>) {
    let Missing::Lines {
        places, more: 0, ..
    } = &change.what
    else {
        panic!("{change:?}");
    };
    let all = |of: fn(&MissingLines) -> &Vec<String>| {
        let lines = places.iter().flat_map(of);
        lines.map(String::as_str).collect()
    };
    (all(|place| &place.added), all(|place| &place.removed))
}

/// Where the lines of main are now.
fn moved_to(change: &MissingChange) -> Vec<(&str, usize)> {
    let spots = change.moved_to.iter();
    let spots = spots.map(|spot: &Spot| (spot.path.to_str().expect("name"), spot.line));
    spots.collect()
}

const OUR_END: &str = "\nfn ours() {\n    let s = new();\n    check(s, 1);\n}\n";
const MAIN_END: &str = "\nfn theirs() {\n    let s = new();\n    check(s, 2);\n    done();\n}\n";

async fn both_at_the_end() -> Merge {
    Merge::new(&with_end(OUR_END), &with_end(MAIN_END), &[], &[]).await
}

#[tokio::test]
async fn both_sides_added_at_the_end_and_both_kept_does_not_ask() {
    for (first, second) in [(OUR_END, MAIN_END), (MAIN_END, OUR_END)] {
        let merge = both_at_the_end().await;
        let text = with_end(&format!("{first}{second}"));
        merge.story.write("a.rs", text);
        merge.is_fine().await;
    }
}

#[tokio::test]
async fn one_dropped_line_of_a_conflict_is_found() {
    let merge = both_at_the_end().await;
    let theirs = MAIN_END.replace("    done();\n", "");
    let text = with_end(&format!("{OUR_END}{theirs}"));
    merge.story.write("a.rs", text);

    let missing = merge.lacks(&["a.rs"]).await;

    assert_eq!(told(&missing[0]), (vec!["    done();"], vec![]));
    let Missing::Lines { places, .. } = &missing[0].what else {
        panic!("{missing:?}");
    };
    assert_eq!((places[0].line, places[0].was_in_conflict), (10, true));
    let id = merge.story.git(&["hash-object", "a.rs"]);
    assert_eq!(missing[0].id, Some(id));
}

#[tokio::test]
async fn our_side_taken_whole_is_found() {
    let merge = both_at_the_end().await;
    merge.story.write("a.rs", with_end(OUR_END));

    let missing = merge.lacks(&["a.rs"]).await;

    let (added, removed) = told(&missing[0]);
    assert!(added.contains(&"fn theirs() {") && added.contains(&"    done();"));
    assert!(removed.is_empty());
    merge.story.write("a.rs", with_end(MAIN_END));
    merge.is_fine().await;
}

/// Only main has changed the other places.
#[tokio::test]
async fn a_dropped_change_of_main_is_shown_with_its_lines() {
    let main = with_end(MAIN_END).replace("first();", "first(2);");
    let other = START.replace("    second();\n", "");
    let others = [("b.rs", other.as_str())];
    let merge = Merge::new(&with_end(OUR_END), &main, &others, &[]).await;
    merge
        .story
        .write("a.rs", with_end(&format!("{OUR_END}{MAIN_END}")));
    merge.story.write("b.rs", START.replace("use a;", "use b;"));

    let missing = merge.lacks(&["a.rs", "b.rs"]).await;

    let lines = (vec!["    first(2);"], vec!["    first();"]);
    assert_eq!(told(&missing[0]), lines);
    assert_eq!(told(&missing[1]), (vec![], vec!["    second();"]));
    let Missing::Lines { places, .. } = &missing[1].what else {
        panic!("{missing:?}");
    };
    assert_eq!((places[0].line, places[0].was_in_conflict), (8, false));
}

#[tokio::test]
async fn whole_files_that_are_dropped_are_found() {
    let others = [
        ("new/tax.rs", "rate();\n"),
        ("new/empty.rs", ""),
        ("pic.png", "\0picture"),
    ];
    let merge = Merge::new(&with_end("ours\n"), &with_end("main\n"), &others, &["c.rs"]).await;
    let story = &merge.story;
    story.write("a.rs", with_end("ours\nmain\n"));
    story.write("c.rs", "c1\nc2\n");
    fs::remove_file(story.path("new/tax.rs")).expect("delete");
    fs::remove_file(story.path("new/empty.rs")).expect("delete");
    fs::remove_file(story.path("pic.png")).expect("delete");
    // This has the same content as the file that is gone.
    story.write("other.rs", "");

    let missing = merge
        .lacks(&["c.rs", "new/empty.rs", "new/tax.rs", "pic.png"])
        .await;

    assert_eq!(missing[0].what, Missing::Deletion);
    assert_eq!(
        (&missing[1].id, &missing[1].what),
        (&None, &Missing::Content)
    );
    assert_eq!(told(&missing[2]), (vec!["rate();"], vec![]));
    assert_eq!(missing[3].what, Missing::Content);
    // Under another name, the question says where it is.
    story.write("image.png", "\0picture");
    story.write("rates.rs", "// Rates\nrate();\n");
    story.write("new/empty.rs", "");
    fs::remove_file(story.path("c.rs")).expect("delete");
    let missing = merge.lacks(&["new/tax.rs", "pic.png"]).await;
    assert_eq!(moved_to(&missing[0]), [("rates.rs", 2)]);
    assert_eq!(moved_to(&missing[1]), [("image.png", 1)]);
}

/// The lines are there, but where they were before.
#[tokio::test]
async fn a_move_that_is_taken_back_is_found() {
    let one = "fn one() {\n    first();\n}\n";
    let two = "fn two() {\n    second();\n}\n";
    let swapped = format!("use a;\n\n{two}\n{one}");
    let others = [("b.rs", swapped.as_str())];
    let merge = Merge::new(&with_end("ours\n"), &with_end("main\n"), &others, &[]).await;
    merge.story.write("a.rs", with_end("ours\nmain\n"));
    merge.story.write("b.rs", START);

    let missing = merge.lacks(&["b.rs"]).await;

    let (added, _) = told(&missing[0]);
    assert!(!added.is_empty(), "{missing:?}");
}

/// Both sides have changed the list, and main has also sorted it.
#[tokio::test]
async fn a_move_within_a_conflict_is_found() {
    let story = Story::with_files(&[("list", "beta\nalpha\ngamma\n")]).await;
    story.write("list", "beta\nalpha 1\ngamma\n");
    let ours = story.commit(&story.start).await;
    let main = [("list", "alpha\nbeta\ngamma\ndelta\n")];
    let main = story.main_moves(&main, &[]).await;
    conflict(story.merge(&ours, &main).await);
    let merge = Merge { story, ours, main };
    merge.story.write("list", "beta\nalpha\ngamma\ndelta\n");

    let missing = merge.lacks(&["list"]).await;

    let (added, _) = told(&missing[0]);
    assert!(added == ["alpha"] || added == ["beta"], "{added:?}");
    merge
        .story
        .write("list", "alpha 1\nalpha\nbeta\ngamma\ndelta\n");
    merge.is_fine().await;
}

/// Main has moved the function to another file, and changed it there.
#[tokio::test]
async fn a_move_to_another_file_is_found() {
    let two = "\nfn two() {\n    second();\n}\n";
    let without = START.replace(two, "");
    let others = [("b.rs", without.as_str()), ("two.rs", two)];
    let merge = Merge::new(&with_end("ours\n"), &with_end("main\n"), &others, &[]).await;
    let story = &merge.story;
    story.write("a.rs", with_end("ours\nmain\n"));

    fs::remove_file(story.path("two.rs")).expect("delete");
    merge.lacks(&["two.rs"]).await;
    story.write("b.rs", START);
    let both = merge.story.finish(&merge.ours, &merge.main).await;

    // It is back in its old place, so nothing is gone but the move.
    let missing = is_dropped(both, &["b.rs", "two.rs"]);
    assert!(told(&missing[0]).1.contains(&"    second();"));
}

#[tokio::test]
async fn other_ends_of_lines_are_found() {
    let returns = START.replace('\n', "\r\n");
    let others = [("b.rs", returns.as_str())];
    let merge = Merge::new(&with_end("ours\n"), &with_end("main\n"), &others, &[]).await;
    merge.story.write("a.rs", with_end("ours\nmain\n"));
    merge.story.write("b.rs", START);

    let missing = merge.lacks(&["b.rs"]).await;

    assert_eq!(missing[0].what, Missing::LineEnds);
}

/// The ends are a question of their own, and don't hide the line.
#[tokio::test]
async fn a_loss_is_found_in_a_solution_with_other_ends_of_lines() {
    let merge = both_at_the_end().await;
    let both = with_end(&format!("{OUR_END}{MAIN_END}")).replace('\n', "\r\n");
    merge
        .story
        .write("a.rs", both.replace("    done();\r\n", ""));

    let missing = merge.lacks(&["a.rs"]).await;

    assert_eq!(told(&missing[0]).0, ["    done();"]);
    assert_eq!(missing[1].what, Missing::LineEnds);
    merge.story.write("a.rs", both);
    let missing = merge.lacks(&["a.rs"]).await;
    assert_eq!(missing[0].what, Missing::LineEnds);
}

/// We changed what main has deleted.
#[tokio::test]
async fn a_deletion_that_is_taken_back_is_found() {
    let ours = START.replace("first();", "first(1);");
    let main = START.replace("fn one() {\n    first();\n}\n\n", "");
    let merge = Merge::new(&ours, &main, &[], &[]).await;
    for text in [ours.clone(), START.replace("first();", "first(1, 2);")] {
        merge.story.write("a.rs", text);
        let missing = merge.lacks(&["a.rs"]).await;
        let (_, removed) = told(&missing[0]);
        assert!(removed.contains(&"fn one() {"), "{missing:?}");
    }
    merge.story.write("a.rs", main);
    merge.is_fine().await;
}

/// Git leaves no marks then, only a look at the files can tell.
#[tokio::test]
async fn a_change_of_a_file_that_we_deleted_is_found() {
    let story = Story::with_files(&[("old.rs", START)]).await;
    fs::remove_file(story.path("old.rs")).expect("delete");
    let ours = story.commit(&story.start).await;
    let changed = START.replace("second();", "second(rate, tax);");
    let main = [("old.rs", changed.as_str())];
    let main = story.main_moves(&main, &[]).await;
    conflict(story.merge(&ours, &main).await);
    let merge = Merge { story, ours, main };
    fs::remove_file(merge.story.path("old.rs")).ok();

    let missing = merge.lacks(&["old.rs"]).await;

    let (added, _) = told(&missing[0]);
    assert_eq!(added, ["    second(rate, tax);"]);
    assert!(missing[0].moved_to.is_empty());
    // Our side has the text in another file, and now the change is there too.
    merge.story.write("new.rs", changed);
    let missing = merge.lacks(&["old.rs"]).await;
    assert_eq!(moved_to(&missing[0]), [("new.rs", 8)]);
}

#[tokio::test]
async fn a_new_name_that_is_taken_back_is_found() {
    let others = [("names.rs", START)];
    let merge = Merge::new(&with_end("ours\n"), &with_end("main\n"), &others, &["b.rs"]).await;
    let story = &merge.story;
    story.write("a.rs", with_end("ours\nmain\n"));
    fs::rename(story.path("names.rs"), story.path("b.rs")).expect("rename");

    let missing = merge.lacks(&["b.rs", "names.rs"]).await;

    assert_eq!(missing[0].what, Missing::Deletion);
    assert_eq!(moved_to(&missing[1]), [("b.rs", 1)]);
}

#[tokio::test]
async fn forgetting_a_merge_finds_the_same_as_finishing_it() {
    let others = [("new.rs", "rate();\n")];
    let merge = Merge::new(&with_end(OUR_END), &with_end(MAIN_END), &others, &[]).await;
    merge.story.write("a.rs", with_end(OUR_END));
    fs::remove_file(merge.story.path("new.rs")).expect("delete");

    let missing = merge.lacks(&["a.rs", "new.rs"]).await;

    let open = merge.story.still_open().await;
    assert!(missing.iter().all(|change| open.lacking.contains(change)));
}

/// Main adds the same line to both files, so one isn't in the place of the other.
#[tokio::test]
async fn a_line_of_two_files_has_to_be_in_both() {
    let main = with_end("limit(10);\n");
    let others = [("b.rs", main.as_str())];
    let merge = Merge::new(&with_end("ours();\n"), &main, &others, &[]).await;
    merge.story.write("a.rs", with_end("ours();\n"));

    let missing = merge.lacks(&["a.rs"]).await;

    assert_eq!(told(&missing[0]).0, ["limit(10);"]);
}

/// Or somebody could think that no file has lost it.
#[tokio::test]
async fn a_line_that_is_there_once_is_named_for_one_file_only() {
    let main = with_end("limit(10);\n");
    let others = [("b.rs", main.as_str())];
    let merge = Merge::new(&with_end("ours();\n"), &main, &others, &[]).await;
    merge.story.write("a.rs", with_end("ours();\n"));
    merge.story.write("b.rs", START);
    merge.story.write("notes.rs", "limit(10);\n");

    let missing = merge.lacks(&["a.rs", "b.rs"]).await;

    assert_eq!(moved_to(&missing[0]), [("notes.rs", 1)]);
    assert!(missing[1].moved_to.is_empty(), "{missing:?}");
}

#[tokio::test]
async fn a_line_that_was_there_before_is_no_new_place() {
    let line = "limit(10);\n";
    let story = Story::with_files(&[("a.rs", START), ("c.rs", line)]).await;
    story.write("a.rs", with_end("ours();\n"));
    let ours = story.commit(&story.start).await;
    let main = with_end(line);
    let main = story.main_moves(&[("a.rs", main.as_str())], &[]).await;
    conflict(story.merge(&ours, &main).await);
    let merge = Merge { story, ours, main };
    merge.story.write("a.rs", with_end("ours();\n"));
    merge.story.write("c.rs", format!("{line}more();\n"));

    let missing = merge.lacks(&["a.rs", "c.rs"]).await;

    assert!(missing[0].moved_to.is_empty(), "{missing:?}");
}

#[tokio::test]
async fn a_function_that_was_moved_on_is_named_with_its_new_place() {
    let merge = both_at_the_end().await;
    merge.story.write("a.rs", with_end(OUR_END));
    merge.story.write("tests/theirs.rs", MAIN_END);

    let missing = merge.lacks(&["a.rs"]).await;

    assert_eq!(moved_to(&missing[0]), [("tests/theirs.rs", 2)]);
}

/// Both sides have changed the same line, and the solution has both changes.
#[tokio::test]
async fn a_line_with_both_changes_is_not_missing() {
    let ours = START.replace("fn one() {", "fn one(ours: u8) {");
    let main = START.replace("fn one() {", "fn one(main: u8) {");
    let merge = Merge::new(&ours, &main, &[], &[]).await;
    let both = START.replace("fn one() {", "fn one(ours: u8, main: u8) {");
    merge.story.write("a.rs", both);
    merge.is_fine().await;

    let merge = Merge::new(&ours, &main, &[], &[]).await;
    let other = START.replace("fn one() {", "fn one(ours: u16) {");
    merge.story.write("a.rs", other);
    let missing = merge.lacks(&["a.rs"]).await;
    assert_eq!(told(&missing[0]).0, ["fn one(main: u8) {"]);
}

/// Nobody should see it, and it must not get into a log.
#[tokio::test]
async fn the_lines_of_a_key_are_not_shown() {
    let others = [("deploy.key", "very secret\n")];
    let merge = Merge::new(&with_end("ours\n"), &with_end("main\n"), &others, &[]).await;
    merge.story.write("a.rs", with_end("ours\nmain\n"));
    fs::remove_file(merge.story.path("deploy.key")).expect("delete");

    let missing = merge.lacks(&["deploy.key"]).await;

    assert_eq!(missing[0].what, Missing::Content);
}

#[tokio::test]
async fn rights_that_main_has_set_are_found() {
    let story = Story::with_files(&[("run.sh", START)]).await;
    story.write("total.rs", "ours\n");
    let ours = story.commit(&story.start).await;
    let set = |file, mode| fs::set_permissions(file, Permissions::from_mode(mode));
    set(story.world.path("repo/run.sh"), 0o755).expect("mode");
    let main = story.main_moves(&[("total.rs", "main\n")], &[]).await;
    conflict(story.merge(&ours, &main).await);
    story.write("total.rs", "ours\nmain\n");
    set(story.path("run.sh"), 0o644).expect("mode");
    let merge = Merge { story, ours, main };

    let missing = merge.lacks(&["run.sh"]).await;

    assert_eq!(missing[0].what, Missing::Kind);
}

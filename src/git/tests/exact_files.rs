//! The same as `exact` for whole files, and for those that are no text.

use std::fs;
use std::path::Path;

use super::exact::{Case, NOBODY, PAY, Step, asked, link, mode, remove, write};
use super::story::files_of;
use crate::git::Missing;

#[tokio::test]
async fn a_deleted_file_that_comes_back_asks() {
    let base: Step<'_> = &|to| write(to, "a.py", PAY);
    let gone: Step<'_> = &|to| remove(to, "a.py");
    let nothing: Step<'_> = &|_| {};
    let copy: Step<'_> = &|to| write(to, "b.py", PAY);
    assert_eq!(asked([base, nothing, gone, copy]).await, ["b.py"]);
    let changed: Step<'_> = &|to| write(to, "b.py", PAY.replace("d = 4", "d = 5"));
    assert_eq!(asked([base, nothing, gone, changed]).await, ["b.py"]);

    // This has no lines that could tell.
    let (picture, copy) = ("p.png", "q.png");
    let base: Step<'_> = &|to| write(to, picture, "\0picture");
    let gone: Step<'_> = &|to| remove(to, picture);
    let back: Step<'_> = &|to| write(to, copy, "\0picture");
    assert_eq!(asked([base, nothing, gone, back]).await, [copy]);
    let changed: Step<'_> = &|to| write(to, picture, "\0another picture");
    assert_eq!(asked([base, nothing, gone, changed]).await, [picture]);
}

/// Main still has the same file under another name.
#[tokio::test]
async fn a_copy_of_what_main_has_does_not_ask() {
    let nothing: Step<'_> = &|_| {};
    for text in ["debug: true\nport: 1\n", "\0picture"] {
        let base = |to: &Path| {
            write(to, "a", text);
            write(to, "b", text);
        };
        let gone: Step<'_> = &|to| remove(to, "a");
        let copy = |to: &Path| write(to, "c", text);
        assert_eq!(asked([&base, nothing, gone, &copy]).await, NOBODY);
    }
}

const GUARD: &str = "fn guard() {\n    require_admin(request, realm);\n}\n";

#[tokio::test]
async fn a_change_that_is_only_in_another_file_asks() {
    let nothing: Step<'_> = &|_| {};
    let guard: Step<'_> = &|to| write(to, "src/guard.rs", GUARD);
    let old: Step<'_> = &|to| {
        remove(to, "src/guard.rs");
        write(to, "notes/old.txt", GUARD);
    };
    assert_eq!(
        asked([nothing, nothing, guard, old]).await,
        ["src/guard.rs"]
    );
    let quoted: Step<'_> = &|to| {
        remove(to, "src/guard.rs");
        write(to, "notes/old.txt", format!("Dropped:\n{GUARD}bye\n"));
    };
    assert_eq!(
        asked([nothing, nothing, guard, quoted]).await,
        ["src/guard.rs"]
    );

    let base: Step<'_> = &|to| write(to, "a", "1\n2\n3\n4\n");
    let main: Step<'_> = &|to| write(to, "a", "1\n2\nrequire_admin(request, realm);\n3\n4\n");
    let solve: Step<'_> = &|to| {
        write(to, "a", "1\n2\n3\n4\n");
        write(to, "TODO", "require_admin(request, realm);\n");
    };
    assert_eq!(asked([base, nothing, main, solve]).await, ["a"]);
}

#[tokio::test]
async fn one_new_name_does_not_stand_for_two_files() {
    let nothing: Step<'_> = &|_| {};
    let main: Step<'_> = &|to| {
        write(to, "x/m.rs", GUARD);
        write(to, "y/m.rs", GUARD);
    };
    let solve: Step<'_> = &|to| {
        remove(to, "y/m.rs");
        fs::rename(to.join("x/m.rs"), to.join("x/n.rs")).expect("rename");
    };
    let files = asked([nothing, nothing, main, solve]).await;
    assert!(files.contains(&"y/m.rs".to_string()), "{files:?}");
}

/// Nothing tells whether main's change is in it.
#[tokio::test]
async fn a_conflict_without_text_asks_unless_it_is_as_main_has_it() {
    let set = |text: &'static str| move |to: &Path| write(to, "p", format!("\0{text}"));
    let (base, ours, main) = (set("base"), set("ours"), set("main"));
    let third: Step<'_> = &set("ours.");
    let text: Step<'_> = &|to| write(to, "p", "x\n");
    for solve in [third, text] {
        assert_eq!(asked([&base, &ours, &main, solve]).await, ["p"]);
    }
    assert_eq!(asked([&base, &ours, &main, &set("main")]).await, NOBODY);

    let set = |target: &'static str| move |to: &Path| link(to, "l", target);
    let (base, ours, main) = (set("zz.txt"), set("ours"), set("main"));
    assert_eq!(asked([&base, &ours, &main, &set("third")]).await, ["l"]);

    let to_link = asked([
        &|to| write(to, "l", "one\ntwo\n"),
        &|to| write(to, "l", "one\nours\n"),
        &|to| link(to, "l", "main"),
        &|to| {
            for entry in fs::read_dir(to).expect("list") {
                let name = entry.expect("entry").file_name();
                let name = name.to_string_lossy();
                if name.starts_with("l~") {
                    remove(to, &name);
                }
            }
            remove(to, "l");
            write(to, "l", "one\nours 2\n");
        },
    ]);
    assert_eq!(to_link.await, ["l"]);
}

#[tokio::test]
async fn rights_of_main_that_are_lost_in_a_conflict_ask() {
    let set = |name: &'static str, text: &'static str, rights| {
        move |to: &Path| {
            remove(to, name);
            write(to, name, text);
            mode(to, name, rights);
        }
    };
    let nothing: Step<'_> = &|_| {};
    // Both sides have added the file.
    let (ours, main) = (set("new", "ours\n", 0o644), set("new", "main\n", 0o755));
    let solved = set("new", "ours\nmain\n", 0o644);
    assert_eq!(asked([nothing, &ours, &main, &solved]).await, ["new"]);
    // The text has no conflict, but the kind has one.
    let link: Step<'_> = &|to| link(to, "p", "zz.txt");
    let (ours, main) = (set("p", "same\n", 0o644), set("p", "same\n", 0o755));
    let solved = set("p", "same\n", 0o644);
    assert_eq!(asked([link, &ours, &main, &solved]).await, ["p"]);
}

/// An agent that writes a file anew can lose them.
#[tokio::test]
async fn rights_that_all_sides_have_are_not_lost_in_a_conflict() {
    let set = |text: &'static str, rights| {
        move |to: &Path| {
            remove(to, "run");
            write(to, "run", text);
            mode(to, "run", rights);
        }
    };
    for (rights, other) in [(0o755, 0o644), (0o644, 0o755)] {
        let (base, ours) = (set("base\n", rights), set("ours\n", rights));
        let main = set("main\n", rights);
        for text in ["ours\nmain\n", "main\n"] {
            let solved = set(text, other);
            assert_eq!(asked([&base, &ours, &main, &solved]).await, ["run"]);
        }
        let solved = set("ours\nmain\n", rights);
        assert_eq!(asked([&base, &ours, &main, &solved]).await, NOBODY);
        // Only we have changed them.
        let ours = set("ours\n", other);
        let solved = set("ours\nmain\n", other);
        assert_eq!(asked([&base, &ours, &main, &solved]).await, NOBODY);
    }
}

#[tokio::test]
async fn a_solution_that_is_no_text_asks() {
    let set = |text: &'static str| move |to: &Path| write(to, "f", text);
    let solved = set("\0ours main");
    let asked = asked([&set("base\n"), &set("ours\n"), &set("main\n"), &solved]).await;
    assert_eq!(asked, ["f"]);
}

#[tokio::test]
async fn a_picture_that_only_main_changed_and_that_is_taken_back_asks() {
    let nothing: Step<'_> = &|_| {};
    let set = |text: &'static str| move |to: &Path| write(to, "p", text);
    let asked = asked([&set("\0base"), nothing, &set("\0main"), &set("\0base")]).await;
    assert_eq!(asked, ["p"]);
}

/// Git finds these conflicts only when it merges main's changes once more.
#[tokio::test]
async fn a_new_version_of_what_only_main_changed_asks() {
    let nothing: Step<'_> = &|_| {};
    let set = |text: &'static str| move |to: &Path| write(to, "p", text);
    let third = asked([&set("\0base"), nothing, &set("\0main"), &set("\0third")]).await;
    assert_eq!(third, ["p"]);
    let gone: Step<'_> = &|to| remove(to, "p");
    let changed = asked([&set("1\n2\n"), nothing, gone, &set("1\n2\n3\n")]).await;
    assert_eq!(changed, ["p"]);
}

/// Git gives a file another name if a folder is in its place.
fn without_made_up_names(folder: &Path) {
    for entry in fs::read_dir(folder).expect("list") {
        let name = entry.expect("entry").file_name();
        let name = name.to_string_lossy();
        if name.starts_with("place~") {
            remove(folder, &name);
        }
    }
}

/// Main has a file where our folder is, so Git puts it under another name.
#[tokio::test]
async fn a_file_in_the_place_of_our_folder_that_is_dropped_asks() {
    let nothing: Step<'_> = &|_| {};
    let case = Case::new(nothing, &|to| write(to, "place/ours.rs", "ours\n"), &|to| {
        write(to, "place", "rule of main\n");
    });
    let case = case.await;
    without_made_up_names(case.story.folder.path());
    let files = files_of(&case.missing().await);
    assert_eq!(files.len(), 1);
    assert!(files[0].to_string_lossy().starts_with("place"));
}

/// The same content under another name of ours says nothing about main's file.
#[tokio::test]
async fn a_dropped_file_asks_even_if_we_have_the_same_content_elsewhere() {
    for text in ["", "rule of main\n"] {
        let base: Step<'_> = &|to| write(to, "same", text);
        let ours: Step<'_> = &|to| write(to, "place/ours.rs", "ours\n");
        let main: Step<'_> = &|to| write(to, "place", text);
        let files = asked([base, ours, main, &without_made_up_names]).await;
        assert!(
            files.len() == 1 && files[0].starts_with("place"),
            "{files:?}"
        );
    }
}

#[tokio::test]
async fn a_folder_of_main_in_the_place_of_our_file_is_compared_too() {
    let base: Step<'_> = &|to| write(to, "place", PAY);
    let ours: Step<'_> = &|to| write(to, "place", PAY.replace("a = 1", "a = 9"));
    let main: Step<'_> = &|to| {
        remove(to, "place");
        write(to, "place/main.rs", "rule of main\n");
    };
    let dropped: Step<'_> = &|to| {
        without_made_up_names(to);
        write(to, "place/main.rs", "rule of nobody\n");
    };
    let files = asked([base, ours, main, dropped]).await;
    assert_eq!(files, ["place/main.rs"]);
    let solved = asked([base, ours, main, &without_made_up_names]).await;
    assert_eq!(solved, NOBODY);
}

/// Main has deleted the file, and we have changed it.
#[tokio::test]
async fn our_version_of_a_file_that_main_has_deleted_asks() {
    let base: Step<'_> = &|to| write(to, "f", PAY);
    let ours: Step<'_> = &|to| write(to, "f", PAY.replace("a = 1", "a = 9"));
    let gone: Step<'_> = &|to| remove(to, "f");
    assert_eq!(asked([base, ours, gone, ours]).await, ["f"]);
    assert_eq!(asked([base, ours, gone, gone]).await, NOBODY);
}

/// We have deleted the file, and main has made it empty.
#[tokio::test]
async fn an_empty_file_of_main_in_a_conflict_asks() {
    let set = |text: &'static str| move |to: &Path| write(to, "f", text);
    let gone: Step<'_> = &|to| remove(to, "f");
    assert_eq!(asked([&set("base\n"), gone, &set(""), gone]).await, ["f"]);
}

#[tokio::test]
async fn a_file_that_is_too_big_to_compare_asks() {
    let big = |first: &str| format!("{first}\n{}", "a line of text\n".repeat(1_200_000));
    let set = |text: String| move |to: &Path| write(to, "f", &text);
    let (base, ours, main) = (set(big("base")), set(big("ours")), set(big("rule of main")));
    let cut = set("ours\n".to_string());
    for solved in [&set(big("ours 2")) as Step<'_>, &cut] {
        assert_eq!(asked([&base, &ours, &main, solved]).await, ["f"]);
    }
}

/// Git has kept our name, but the content is what main has made of it.
#[tokio::test]
async fn main_s_picture_under_our_name_is_no_deletion() {
    let picture = |text: &str| format!("\0{}{text}", "a long picture\n".repeat(20));
    let (base, ours, main) = (picture("base"), picture("ours"), picture("main"));
    let case = |rights| {
        let (base, ours, main) = (base.clone(), ours.clone(), main.clone());
        async move {
            let renamed: Step<'_> = &|to| {
                remove(to, "a");
                write(to, "b", &ours);
            };
            let changed: Step<'_> = &|to| {
                write(to, "a", &main);
                mode(to, "a", 0o755);
            };
            let case = Case::new(&|to| write(to, "a", &base), renamed, changed).await;
            write(case.story.folder.path(), "b", &main);
            mode(case.story.folder.path(), "b", rights);
            let missing = case.missing().await;
            missing.into_iter().map(|x| x.what).collect::<Vec<_>>()
        }
    };
    assert_eq!(case(0o644).await, [Missing::Kind]);
    assert_eq!(case(0o755).await, []);
}

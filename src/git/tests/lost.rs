//! What is said about commits that no branch has.

use std::fs;

use super::remove::kept;
use super::world::World;
use crate::git::Kept;

/// Git leaves out spaces when it compares changes. In Python they say what
/// belongs to an `if`.
#[tokio::test]
async fn other_spaces_are_another_change() {
    let world = World::new().await;
    let folder = world.pushed().await;
    let file = folder.path().join("round.py");
    let git = |words: &[&str]| world.git_in(folder.path(), words);
    fs::write(&file, "if a():\n    b()\n    c()\n").expect("write");
    git(&["add", "."]);
    git(&["commit", "--quiet", "-m", "round"]);
    fs::write(&file, "if a():\n    b()\nc()\n").expect("write");
    git(&["commit", "--quiet", "--all", "--amend", "-m", "round"]);
    world.push(&folder).await.expect("push");

    let Kept::Forgotten(forgotten) = kept(&world, &folder).await else {
        panic!("should name it");
    };

    assert_eq!(forgotten.own.len(), 1);
    assert!(!forgotten.own[0].is_amended);
}

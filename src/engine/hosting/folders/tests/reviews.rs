//! What a reviewer gets to see of a work.

use super::*;
use crate::domain::weakened::Text;

const NEW: &str = "pub fn new() {}\n";

/// A work with one commit.
async fn committed(site: &Site) -> Sha {
    let base = site.make().await;
    site.write("new.rs", NEW).await;
    site.commit(&base).await
}

#[tokio::test]
async fn a_reviewer_reads_exactly_the_commit() {
    let site = Site::new().await;
    if !has_sandbox(&site.world.git) {
        return;
    }
    let commit = committed(&site).await;
    site.write("new.rs", "of a later try\n").await;
    site.write("later.rs", "in no commit\n").await;

    let copy = site.folders.review_place(&place(), &commit).await;
    let copy = copy.expect("a place");

    let read = |name: &str| fs::read_to_string(copy.folder.join(name)).ok();
    assert_eq!(read("new.rs").as_deref(), Some(NEW));
    assert_eq!(read("later.rs"), None);
    assert_ne!(copy.folder, site.folder().await);

    // What is written there reaches nobody, and is gone after the step.
    fs::write(copy.folder.join("new.rs"), "changed\n").expect("write");
    site.folders.leave_place(&copy).await;
    assert_eq!(site.temps(), 0);
    assert_eq!(site.read("new.rs").await, "of a later try\n");
    assert_eq!(site.read("later.rs").await, "in no commit\n");
}

#[tokio::test]
async fn the_folder_of_the_work_stays_when_its_agent_is_done() {
    let site = Site::new().await;
    if !has_sandbox(&site.world.git) {
        return;
    }
    committed(&site).await;
    let agent = site.folders.agent_place(&place()).await.expect("a place");

    site.folders.leave_place(&agent).await;

    assert_eq!(site.temps(), 0);
    assert!(agent.git.exists());
    assert_eq!(site.read("new.rs").await, NEW);
}

#[tokio::test]
async fn without_the_commit_nobody_reviews() {
    let site = Site::new().await;
    if !has_sandbox(&site.world.git) {
        return;
    }
    committed(&site).await;
    let gone = Sha("5".repeat(40));

    let copy = site.folders.review_place(&place(), &gone).await;

    let failure = copy.expect_err("there is no such commit");
    assert!(!failure.again, "{failure:?}");
    assert_eq!(site.temps(), 0, "nothing is left");
    assert!(site.folders.changed(&place(), &gone).await.is_err());
}

#[tokio::test]
async fn only_what_the_work_has_changed_is_reviewed() {
    let site = Site::new().await;
    let commit = committed(&site).await;
    let tree = site.folders.tree(&place()).await.expect("a tree");
    site.write("later.rs", "in no commit\n").await;
    site.main_moves("other.rs", "of somebody else\n");
    site.folders.remote(&place()).await.expect("a look");

    let changed = site.folders.changed(&place(), &commit).await;

    let changed = changed.expect("the changes");
    assert_eq!(changed.tree, tree);
    let [file] = &changed.files[..] else {
        panic!("{:?}", changed.files);
    };
    assert_eq!(file.path, "new.rs");
    assert_eq!(
        (&file.was, &file.now),
        (&None, &Some(Text::Whole(NEW.into())))
    );
}

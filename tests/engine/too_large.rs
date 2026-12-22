//! Saved data that is too much for one message must not lock anyone out.

use cruisectl::demo;
use cruisectl::domain::FileChange;
use cruisectl::paths::Profile;
use cruisectl::store::Store;

use super::*;

/// Saves pull requests with 21 MB of patches, as an earlier engine may have.
async fn save_large_patches(world: &World) {
    let github = demo::ports(jiff::Timestamp::UNIX_EPOCH).github;
    let mut prs = github.fetch().await.expect("demo").prs;
    let file = |number| FileChange {
        path: format!("src/large_{number}.rs"),
        added: 1,
        removed: 0,
        patch: "+".repeat(280_000),
    };
    prs[0].files = (0..75).map(file).collect();
    world.paths.create_dirs().expect("folders");
    let mut store = Store::open(&world.paths.database).expect("store");
    store.replace(&prs).expect("save");
}

#[tokio::test]
async fn too_large_saved_data_locks_nobody_out() {
    let world = World::new(&Profile::default());
    save_large_patches(&world).await;

    let mut client = world.connect().await;
    let shown = snapshot(&mut client, |_| true).await;

    let files = &shown.prs[0].files;
    assert_eq!(files.len(), 75);
    assert!(files.iter().all(|file| file.patch.is_empty()));
    let note = "Some details are too large to show.";
    assert!(
        shown.problems.iter().any(|line| line == note),
        "{:?}",
        shown.problems
    );

    let output = world.run(&["stop"]).await;
    assert_stopped(&output);
    assert!(says_bye(&mut client).await);
}

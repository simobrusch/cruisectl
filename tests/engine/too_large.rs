//! Saved data that is too much for one message must not lock anyone out.

use cruisectl::demo;
use cruisectl::domain::Session;
use cruisectl::paths::Profile;
use cruisectl::store::Store;

use super::*;

/// Saves 21 MB of outputs, as an earlier engine may have.
async fn save_large_outputs(world: &World) {
    let agents = demo::ports(jiff::Timestamp::UNIX_EPOCH).agents;
    let sessions = agents.sessions().await.expect("demo");
    let large = sessions.into_iter().map(|session| Session {
        output: "+".repeat(7_000_000),
        ..session
    });
    let sessions: Vec<Session> = large.collect();
    world.paths.create_dirs().expect("folders");
    let mut store = Store::open(&world.paths.database).expect("store");
    store.replace(&sessions).expect("save");
}

#[tokio::test]
async fn too_large_saved_data_locks_nobody_out() {
    let world = World::new(&Profile::default());
    save_large_outputs(&world).await;

    let mut client = world.connect().await;
    let shown = snapshot(&mut client, |_| true).await;

    assert_eq!(shown.sessions.len(), 3);
    assert!(shown.sessions.iter().all(|x| x.output.is_empty()));
    let note = "Some details are too large to show.";
    assert!(
        shown.problems.iter().any(|line| line == note),
        "{:?}",
        shown.problems
    );

    let output = world.run(&["stop", "--force"]).await;
    assert_stopped(&output);
    assert!(says_bye(&mut client).await);
}

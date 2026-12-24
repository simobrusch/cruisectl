//! Lines above the screen.

use super::support::*;
use crate::protocol::{HISTORY_PAGE, ToUi};
use crate::terminal::Page;

/// Asks for lines above the one with this number.
async fn ask(looker: &mut Looker, before: u64, count: usize) -> Page {
    let (session, client) = (looker.session, looker.client.clone());
    let asked = looker
        .terminals
        .history(session, &client, before, count)
        .await;
    asked.expect("should ask");
    looker
        .find(|message| match message {
            ToUi::History {
                before: about,
                page,
                ..
            } => (about == before).then_some(page),
            _ => None,
        })
        .await
}

#[tokio::test]
async fn the_history_comes_in_pages() {
    let world = World::new();
    let session = world.start("seq 1000; echo ready; sleep 60").await;
    let mut looker = world.look_at(&session, SIZE);
    looker.until("ready").await;

    // 1,001 lines and the one of the cursor, less those on the screen.
    let first = looker.shown.first;
    assert_eq!(first, 1002 - 24);
    let page = ask(&mut looker, first, usize::MAX).await;

    assert_eq!(page.rows.len(), HISTORY_PAGE);
    assert!(page.more);
    assert_eq!(page.first, first - 200);
    assert_eq!(page.rows[HISTORY_PAGE - 1].text(), first.to_string());

    let page = ask(&mut looker, 78, 200).await;
    assert_eq!((page.first, page.rows.len()), (0, 78));
    assert_eq!(page.rows[0].text(), "1");
    assert!(!page.more);
}

/// How many lines there are above the screen.
async fn kept(looker: &mut Looker) -> u64 {
    let end = looker.shown.first;
    let mut first = end;
    loop {
        let page = ask(looker, first, HISTORY_PAGE).await;
        first = page.first;
        if !page.more {
            return end - first;
        }
    }
}

#[tokio::test]
async fn all_sessions_share_the_room_for_their_history() {
    let world = World::new();
    // At this width, 5,000 lines take about 60 MB.
    let wide = crate::terminal::Size {
        columns: 500,
        ..SIZE
    };
    let session = world
        .start("read -r x; seq 6000; echo ready; sleep 60")
        .await;
    let mut looker = world.look_at(&session, wide);
    looker.enter("").await;
    looker.until("ready").await;
    let first = looker.shown.first;
    let alone = kept(&mut looker).await;

    for _ in 0..9 {
        world.start("sleep 60").await;
    }
    let shared = kept(&mut looker).await;
    let page = ask(&mut looker, first, 1).await;

    assert!(shared * 8 < alone, "{alone} lines, then {shared}");
    assert_eq!(
        page.rows[0].text(),
        (6002 - 24).to_string(),
        "the newest stay"
    );
}

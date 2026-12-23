//! Lines above the screen.

use super::support::*;
use crate::protocol::{HISTORY_PAGE, ToUi};
use crate::terminal::Page;

async fn ask(looker: &mut Looker, from: usize, count: usize) -> (usize, usize, Page) {
    let (session, client) = (looker.session, looker.client.clone());
    let asked = looker
        .terminals
        .history(session, &client, from, count)
        .await;
    asked.expect("should ask");
    looker
        .find(|message| match message {
            ToUi::History {
                from, lines, page, ..
            } => Some((from, lines, page)),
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

    let (from, lines, page) = ask(&mut looker, 0, usize::MAX).await;

    // 1,001 lines and the one of the cursor, less those on the screen.
    assert_eq!((from, lines), (0, 1002 - 24));
    assert_eq!(page.rows.len(), HISTORY_PAGE);
    assert!(page.more);
    assert_eq!(page.rows[HISTORY_PAGE - 1].text(), lines.to_string());

    let (from, _, page) = ask(&mut looker, 900, 200).await;
    assert_eq!(from, 900);
    assert_eq!(page.rows.len(), lines - 900);
    assert_eq!(page.rows[0].text(), "1");
    assert!(!page.more);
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
    let (_, alone, _) = ask(&mut looker, 0, 1).await;

    for _ in 0..9 {
        world.start("sleep 60").await;
    }
    let (_, shared, page) = ask(&mut looker, 0, 1).await;

    assert!(shared * 8 < alone, "{alone} lines, then {shared}");
    assert_eq!(
        page.rows[0].text(),
        (6002 - 24).to_string(),
        "the newest stay"
    );
}

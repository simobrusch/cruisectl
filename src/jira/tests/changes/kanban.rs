//! Stories that go from the backlog of a board without sprints to the board and
//! back.

use std::time::Duration;

use tokio::time::sleep;

use super::*;
use crate::domain::{BoardKind, ON_BOARD};

const TO_BOARD: &str = "/rest/agile/1.0/board/7/issue";
const TO_BACKLOG: &str = "/rest/agile/1.0/backlog/7/issue";
const BACKLOG: &str = "/rest/software/1.0/board/7/backlog";
/// The stories of the board and of its backlog.
const ALL: &str = "/rest/software/1.0/board/7/issue";
const BOARD: Option<u64> = Some(ON_BOARD);

async fn team() -> Reader {
    let mut data = Data::team_kanban();
    data.add(5, None);
    Reader::once(data).await.0
}

#[tokio::test(start_paused = true)]
async fn stories_go_to_the_end_of_the_board_and_back() {
    let reader = team().await;
    let start = reader.fake.seen().len();

    let there = to_sprint([5, 3], None, BOARD);
    assert_eq!(reader.jira.set_sprint(&there).await, Ok(vec![]));

    assert_eq!(reader.really(BOARD), ["PAY-1", "PAY-2", "PAY-5", "PAY-3"]);
    let body = json!({
        "issues": ["10005", "10003"], "rankAfterIssue": "PAY-2", "rankCustomFieldId": 10_019,
    });
    assert_eq!(reader.changes(), [body]);
    let sent = |path: &str| {
        let post = format!("POST {path}");
        reader.requests_since(start).contains(&post)
    };
    assert!(sent(TO_BOARD) && !sent(TO_BACKLOG));

    let back = to_sprint([3], BOARD, None);
    assert_eq!(reader.jira.set_sprint(&back).await, Ok(vec![]));

    assert_eq!(reader.really(BOARD), ["PAY-1", "PAY-2", "PAY-5"]);
    assert_eq!(reader.really(None), ["PAY-4", "PAY-3"]);
    assert!(sent(TO_BACKLOG));
}

#[tokio::test(start_paused = true)]
async fn a_change_works_before_the_first_fetch() {
    let reader = Reader::new(Data::team_kanban());

    let planned = reader.jira.set_sprint(&to_sprint([3], None, BOARD)).await;

    assert_eq!(planned, Ok(vec![]));
    assert_eq!(reader.really(BOARD), ["PAY-1", "PAY-2", "PAY-3"]);
}

#[tokio::test(start_paused = true)]
async fn someone_else_was_faster() {
    let reader = team().await;
    reader.fake.edit(|data| {
        data.issue(3).sprint = BOARD;
        data.issue(1).sprint = None;
    });

    let there = reader
        .jira
        .set_sprint(&to_sprint([3, 4], None, BOARD))
        .await;
    let back = reader.jira.set_sprint(&to_sprint([1], BOARD, None)).await;

    let why = "Someone else moved it from the backlog to the board.";
    assert_eq!(there, Ok(vec![refusal(3, why)]));
    let why = "Someone else moved it from the board to the backlog.";
    assert_eq!(back, Ok(vec![refusal(1, why)]));
    assert_eq!(reader.changes().len(), 1);
}

/// The backlog says who is on the board, so it has to be as fresh as the board.
#[tokio::test(start_paused = true)]
async fn a_colleague_is_noticed_while_the_backlog_is_slow() {
    let reader = team().await;
    let busy = Reply::error(429, "Slow down.").header("Retry-After", "3");
    let old = reader.fake.edit(|data| {
        data.once(BACKLOG, Reply::json(200, &json!({"issues": []})));
        data.once(BACKLOG, busy);
        data.issue(1).sprint
    });
    assert_eq!(old, BOARD);
    let someone_else = async {
        sleep(Duration::from_secs(2)).await;
        reader.fake.edit(|data| data.issue(1).sprint = None);
    };
    let change = to_sprint([1], BOARD, None);

    let (planned, ()) = tokio::join!(reader.jira.set_sprint(&change), someone_else);

    let why = "Someone else moved it from the board to the backlog.";
    assert_eq!(planned, Ok(vec![refusal(1, why)]));
    assert_eq!(reader.changes(), Vec::<Value>::new());
}

/// Jira's address for a story doesn't tell whether it's on the board.
#[tokio::test(start_paused = true)]
async fn stories_that_jira_leaves_out_are_named() {
    for (numbers, from, to) in [([3, 4], None, BOARD), ([1, 2], BOARD, None)] {
        let reader = team().await;
        reader
            .fake
            .edit(|data| data.writes.locked = vec![numbers[0]]);

        let planned = reader.jira.set_sprint(&to_sprint(numbers, from, to)).await;

        let why = "Jira can't rank this now.";
        assert_eq!(planned, Ok(vec![refusal(numbers[0], why)]), "{to:?}");
        let moved = format!("PAY-{}", numbers[1]);
        assert!(reader.really(to).contains(&moved));
    }
}

#[tokio::test(start_paused = true)]
async fn stories_are_ranked_among_those_beside_them() {
    let reader = team().await;

    let up = to_place(2, Place::Before(key(1)), BOARD, (Some(1), None));
    reader.jira.rank(&up).await.expect("should rank");
    let up = to_place(5, Place::Before(key(3)), None, (Some(4), None));
    reader.jira.rank(&up).await.expect("should rank");

    assert_eq!(reader.really(BOARD), ["PAY-2", "PAY-1"]);
    assert_eq!(reader.really(None), ["PAY-5", "PAY-3", "PAY-4"]);
}

/// The lists still say what was there before.
#[tokio::test(start_paused = true)]
async fn a_lag_of_our_own_change_blames_nobody() {
    let reader = team().await;
    reader.fake.edit(|data| data.writes.lags = true);

    let there = reader.jira.set_sprint(&to_sprint([3], None, BOARD)).await;
    let back = reader.jira.set_sprint(&to_sprint([3], BOARD, None)).await;

    assert_eq!((there, back), (Ok(vec![]), Ok(vec![])));
    assert_eq!(reader.really(BOARD), ["PAY-1", "PAY-2"]);
}

/// There, a status leads to the backlog and out of it.
#[tokio::test(start_paused = true)]
async fn a_company_managed_backlog_is_a_status() {
    let (reader, _) = Reader::once(Data::kanban_with_backlog()).await;

    let there = to_status(3, "9", &["1"]);
    let there = reader.jira.move_story(&there).await;
    assert_eq!(there, Ok(named_status("1", "To Do")));
    let back = to_status(3, "1", &["9"]);
    let back = reader.jira.move_story(&back).await;
    assert_eq!(back, Ok(named_status("9", "Backlog")));

    let text = "This board has no sprints, so stories can't be planned here.";
    for to in [BOARD, None, Some(2)] {
        let planned = reader.jira.set_sprint(&to_sprint([3], None, to)).await;
        assert_eq!(planned, Err(PortError::Refused(text.into()).into()));
    }
}

/// It has a board and a backlog, but no sprint.
#[tokio::test(start_paused = true)]
async fn a_board_beside_its_backlog_has_no_sprints() {
    let reader = team().await;

    let planned = reader.jira.set_sprint(&to_sprint([3], None, Some(2))).await;

    let text = "This board has no sprints, so stories can't be planned here.";
    assert_eq!(planned, Err(PortError::Refused(text.into()).into()));
    assert_eq!(reader.changes(), Vec::<Value>::new());
}

/// The board counts only together with the backlog, so both have to be fresh.
/// If the whole backlog takes too long, it's asked about these stories alone. If
/// only one of the lists is slow, the other one is read again after it.
#[tokio::test(start_paused = true)]
async fn a_slow_list_does_not_stop_a_change() {
    let slow_backlog = [(1, 1.2), (2, 0.6), (5, 0.3)].map(|(pages, x)| (BACKLOG, pages, x));
    for (list, pages, seconds) in slow_backlog.into_iter().chain([(ALL, 1, 1.2)]) {
        let mut data = Data::team_kanban();
        // The story and its neighbors are on one page of the board.
        data.page = if list == ALL { 4 } else { 2 };
        for number in 5..3 + 2 * pages {
            data.add(number, None);
        }
        let reader = Reader::once(data).await.0;
        let slow = Duration::from_secs_f64(seconds);
        reader.fake.edit(|data| data.slow.insert(list.into(), slow));

        let up = to_place(2, Place::Before(key(1)), BOARD, (Some(1), None));
        assert_eq!(reader.jira.rank(&up).await, Ok(()), "{list}, {pages}");
        let back = to_sprint([1], BOARD, None);
        let back = reader.jira.set_sprint(&back).await;

        assert_eq!(back, Ok(vec![]), "{list}, {pages}");
        assert_eq!(reader.really(BOARD), ["PAY-2"]);
    }
}

/// Jira's lists can lag behind, but not for stories that are named.
#[tokio::test(start_paused = true)]
async fn a_colleague_is_noticed_although_the_lists_lag() {
    let up = to_place(2, Place::Before(key(1)), BOARD, (Some(1), None));
    let back = to_sprint([2], BOARD, None);
    for is_rank in [true, false] {
        // The backlog has three pages.
        let mut data = Data::team_kanban();
        data.page = 2;
        for number in 5..9 {
            data.add(number, None);
        }
        let reader = Reader::once(data).await.0;
        let slow = Duration::from_secs_f64(0.6);
        reader
            .fake
            .edit(|data| data.slow.insert(BACKLOG.into(), slow));
        let someone_else = async {
            sleep(Duration::from_secs(1)).await;
            reader.fake.edit(|data| {
                data.lagging = Some(data.issues.clone());
                data.issue(2).sprint = None;
            });
        };

        let change = async {
            if is_rank {
                let ranked = reader.jira.rank(&up).await;
                let text = "Jira's list of the board doesn't show PAY-2, so it can't be ranked.";
                assert_eq!(ranked, refused(text));
            } else {
                let planned = reader.jira.set_sprint(&back).await;
                let why = "Someone else moved it from the board to the backlog.";
                assert_eq!(planned, Ok(vec![refusal(2, why)]));
            }
        };
        tokio::join!(change, someone_else);

        assert_eq!(reader.changes(), Vec::<Value>::new());
    }
}

/// Then nobody knows where the story is.
#[tokio::test(start_paused = true)]
async fn an_answer_about_single_stories_can_be_too_old_as_well() {
    let reader = team().await;
    reader.fake.edit(|data| {
        for (path, seconds) in [(BACKLOG, 3.0), (ALL, 1.5)] {
            data.slow
                .insert(path.into(), Duration::from_secs_f64(seconds));
        }
    });

    let back = reader.jira.set_sprint(&to_sprint([1], BOARD, None)).await;

    let text = "Jira answers too slowly to do this safely.";
    assert_eq!(back, Err(PortError::NotSent(text.into()).into()));
    assert_eq!(reader.changes(), Vec::<Value>::new());
}

/// Jira refuses to look for a story that is gone.
#[tokio::test(start_paused = true)]
async fn a_story_that_is_deleted_meanwhile_does_not_stop_the_others() {
    // The backlog has five pages.
    let mut data = Data::team_kanban();
    data.page = 2;
    for number in 5..13 {
        data.add(number, None);
    }
    let reader = Reader::once(data).await.0;
    let slow = Duration::from_secs_f64(0.3);
    reader
        .fake
        .edit(|data| data.slow.insert(BACKLOG.into(), slow));
    let someone_else = async {
        sleep(Duration::from_secs(1)).await;
        reader.fake.edit(|data| data.remove(2));
    };
    let change = to_sprint([1, 2], BOARD, None);

    let (planned, ()) = tokio::join!(reader.jira.set_sprint(&change), someone_else);

    let refused = planned.expect("an answer");
    let refused: Vec<&StoryKey> = refused.iter().map(|x| &x.key).collect();
    assert_eq!(refused, [&key(2)]);
    assert!(reader.really(None).contains(&"PAY-1".into()));
}

/// The list of the board is fresh and has the story, but only because it has
/// those of the backlog too. The backlog was read before the story came there.
#[tokio::test(start_paused = true)]
async fn an_old_backlog_does_not_tell_that_a_story_is_on_the_board() {
    let reader = team().await;
    reader.fake.edit(|data| {
        let first = json!({"issues": [], "nextPageToken": "0"});
        data.once(BACKLOG, Reply::json(200, &first));
        for path in [BACKLOG, ALL] {
            data.slow.insert(path.into(), Duration::from_secs(2));
        }
    });
    let someone_else = async {
        sleep(Duration::from_secs(1)).await;
        reader.fake.edit(|data| {
            data.issue(2).sprint = None;
            data.slow.clear();
        });
    };
    let up = to_place(2, Place::Before(key(1)), BOARD, (Some(1), None));

    let (ranked, ()) = tokio::join!(reader.jira.rank(&up), someone_else);

    let text = "Jira's list of the board doesn't show PAY-2, so it can't be ranked.";
    assert_eq!(ranked, refused(text));
    assert_eq!(reader.changes(), Vec::<Value>::new());
}

#[tokio::test(start_paused = true)]
async fn a_refused_story_is_named_although_it_can_not_be_looked_up() {
    let reader = team().await;
    reader.fake.edit(|data| {
        data.writes.locked = vec![1];
        let path = "/rest/agile/1.0/issue/10001";
        data.broken.insert(path.into(), Reply::text(500, ""));
    });

    let planned = reader
        .jira
        .set_sprint(&to_sprint([1, 2], BOARD, None))
        .await;

    let why = "Jira can't rank this now.";
    assert_eq!(planned, Ok(vec![refusal(1, why)]));
}

/// Whether there is a backlog is open until Jira tells, and here it has none.
#[tokio::test(start_paused = true)]
async fn a_rank_works_while_the_backlog_is_unclear() {
    let mut data = Data::kanban();
    data.columns[0]["statuses"] = json!([{"id": "9"}]);
    data.broken.insert(BACKLOG.into(), Reply::text(500, ""));
    let reader = Reader::new(data);
    let read = reader.jira.fetch(&Ask::everything()).await;
    let read = read.expect("should read").data.expect("data");
    assert_eq!(read.board, BoardKind::Unclear);
    reader.fake.edit(|data| {
        let text = "Backlogs are not supported on this board";
        data.broken.insert(BACKLOG.into(), Reply::error(400, text));
    });

    let up = to_place(2, Place::Before(key(1)), None, (Some(1), Some(3)));

    assert_eq!(reader.jira.rank(&up).await, Ok(()));
}

/// Jira's backlog lists only stories that are still to do, so these would show
/// up on the board again.
#[tokio::test(start_paused = true)]
async fn finished_stories_stay_on_the_board() {
    let mut data = Data::team_kanban();
    data.set(1, "status", json!({"id": "4", "name": "Done"}));
    let reader = Reader::once(data).await.0;

    let planned = reader
        .jira
        .set_sprint(&to_sprint([1, 2], BOARD, None))
        .await;

    let why = "It's finished, so it stays on the board.";
    assert_eq!(planned, Ok(vec![refusal(1, why)]));
    assert_eq!(reader.really(BOARD), ["PAY-1"]);
}

/// The way back of a move that was made before.
#[tokio::test(start_paused = true)]
async fn a_board_that_has_sprints_by_now_says_so() {
    let mut data = Data::scrum();
    data.issue(2).sprint = None;
    let reader = Reader::once(data).await.0;
    let start = reader.fake.seen().len();

    let there = reader.jira.set_sprint(&to_sprint([4], None, BOARD)).await;
    let back = reader
        .jira
        .set_sprint(&to_sprint([1, 2], BOARD, None))
        .await;

    let text = "This board has sprints now. Choose one in :backlog.";
    assert_eq!(there, Err(PortError::Refused(text.into()).into()));
    let why = |place| format!("Someone else moved it from the board to {place}.");
    let refused = vec![
        refusal(1, &why("Sprint 1")),
        refusal(2, &why("the backlog")),
    ];
    assert_eq!(back, Ok(refused));
    assert_eq!(reader.changes(), Vec::<Value>::new());
    let asked = reader.requests_since(start);
    let odd = asked.iter().find(|x| x.contains("/sprint/0/"));
    assert_eq!(odd, None, "Jira has no such sprint");
}

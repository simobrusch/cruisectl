//! Stories that go from the backlog of a board without sprints to the board and
//! back.

use std::time::Duration;

use tokio::time::sleep;

use super::*;
use crate::domain::ON_BOARD;

const TO_BOARD: &str = "/rest/agile/1.0/board/7/issue";
const TO_BACKLOG: &str = "/rest/agile/1.0/backlog/7/issue";
const BACKLOG: &str = "/rest/software/1.0/board/7/backlog";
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

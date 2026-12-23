//! Changes of so many stories that they take several requests, or that Jira
//! takes only in part.

use super::sprints::{SPRINT_2, with_backlog};
use super::*;

#[tokio::test(start_paused = true)]
async fn ninety_stories_go_in_two_batches() {
    let reader = with_backlog(90).await;

    let refused = reader
        .jira
        .set_sprint(&to_sprint(5..95, None, Some(2)))
        .await;

    assert_eq!(refused, Ok(vec![]));
    let sizes: Vec<usize> = reader
        .changes()
        .iter()
        .map(|x| x["issues"].as_array().expect("issues").len())
        .collect();
    assert_eq!(sizes, [50, 40]);
    let names = (5..95).map(|number| format!("PAY-{number}"));
    let expected: Vec<String> = ["PAY-3".to_string()].into_iter().chain(names).collect();
    assert_eq!(reader.really(Some(2)), expected);
}

#[tokio::test(start_paused = true)]
async fn half_a_batch_that_failed_shows_the_truth() {
    let reader = with_backlog(60).await;
    // Of the first batch, Jira takes all but two.
    reader.fake.edit(|data| data.writes.locked = vec![6, 54]);

    let refused = reader
        .jira
        .set_sprint(&to_sprint(5..65, None, Some(2)))
        .await;

    let why = "Some issues are locked.";
    assert_eq!(refused, Ok(vec![refusal(6, why), refusal(54, why)]));
    assert_eq!(reader.changes()[1]["rankAfterIssue"], "PAY-53");
    assert_eq!(reader.really(None), ["PAY-4", "PAY-6", "PAY-54"]);
}

/// The answer tells about the rank, not about the way into the backlog.
#[tokio::test(start_paused = true)]
async fn a_story_that_only_lost_its_rank_has_moved() {
    let (reader, _) = Reader::once(Data::scrum()).await;
    reader.fake.edit(|data| {
        data.writes.unranked = vec![1];
        data.writes.locked = vec![2];
    });

    let refused = reader
        .jira
        .set_sprint(&to_sprint([1, 2], Some(1), None))
        .await;

    assert_eq!(refused, Ok(vec![refusal(2, "Jira can't rank this now.")]));
    assert_eq!(reader.really(None), ["PAY-1", "PAY-4"]);
}

/// Jira's backlog doesn't list it, but the story itself tells where it is.
#[tokio::test(start_paused = true)]
async fn a_finished_story_that_only_lost_its_rank_has_moved() {
    let (reader, _) = Reader::once(Data::scrum()).await;
    reader.fake.edit(|data| {
        data.set(1, "status", json!({"id": "4", "name": "Done"}));
        data.writes.unranked = vec![1];
    });

    let refused = reader
        .jira
        .set_sprint(&to_sprint([1, 2], Some(1), None))
        .await;

    assert_eq!(refused, Ok(vec![]));
}

/// Without another look, nobody knows.
#[tokio::test(start_paused = true)]
async fn a_failed_batch_that_cannot_be_checked_is_unknown() {
    let reader = with_backlog(2).await;
    let list = "/rest/software/1.0/board/7/sprint/2/issue";
    reader.fake.edit(|data| {
        let now = json!({"issues": []});
        data.once(list, Reply::json(200, &now));
        data.once(list, Reply::text(500, ""));
        data.once(SPRINT_2, Reply::text(204, ""));
        data.once(SPRINT_2, Reply::error(400, "Odd."));
    });

    let result = reader
        .jira
        .set_sprint(&to_sprint([4, 5, 6], None, Some(2)))
        .await;

    assert_eq!(result, Err(PortError::Other("Odd.".into()).into()));
}

#[tokio::test(start_paused = true)]
async fn after_a_lost_answer_nothing_else_is_sent() {
    for loss in [Loss::BeforeIt, Loss::AfterIt] {
        let reader = with_backlog(60).await;
        reader.fake.edit(|data| data.writes.loss = Some(loss));

        let result = reader
            .jira
            .set_sprint(&to_sprint(5..65, None, Some(2)))
            .await;

        assert_eq!(
            result,
            Err(PortError::NoAnswer("Jira's answer got lost.".into()).into())
        );
        assert_eq!(reader.changes().len(), 1);
    }
}

/// What Jira didn't take because it's busy is told apart from the rest.
#[tokio::test(start_paused = true)]
async fn if_jira_gets_busy_the_rest_is_not_sent() {
    let reader = with_backlog(120).await;
    reader.fake.edit(|data| {
        data.once(SPRINT_2, Reply::text(204, ""));
        let busy = Reply::error(429, "Slow down.").header("Retry-After", "60");
        data.once(SPRINT_2, busy);
    });

    let refused = reader
        .jira
        .set_sprint(&to_sprint(5..125, None, Some(2)))
        .await;

    let refused = refused.expect("some moved");
    assert_eq!(refused.len(), 70);
    assert_eq!(refused[0].key, key(55));
    assert!(refused[0].why.starts_with("The service is busy."));
    assert_eq!(reader.changes().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_change_between_two_batches_is_noticed() {
    let reader = with_backlog(60).await;
    reader.fake.edit(|data| {
        data.writes.meanwhile = Some(|data| data.issue(60).sprint = Some(1));
    });

    let refused = reader
        .jira
        .set_sprint(&to_sprint(5..65, None, Some(2)))
        .await;

    let why = "Someone else moved it from the backlog to Sprint 1.";
    assert_eq!(refused, Ok(vec![refusal(60, why)]));
    assert_eq!(reader.really(Some(1)), ["PAY-1", "PAY-2", "PAY-60"]);
}

/// In an empty sprint, every story would be tried alone.
#[tokio::test(start_paused = true)]
async fn the_same_refusal_again_and_again_ends_it() {
    let reader = with_backlog(9).await;
    reader.fake.edit(|data| {
        data.remove(3);
        data.writes.locked = (4..14).collect();
    });

    let refused = reader
        .jira
        .set_sprint(&to_sprint(4..14, None, Some(2)))
        .await;

    let why = "Some issues are locked.";
    let rest = "Not tried, because Jira refused the first 3 stories: Some issues are locked.";
    let tried = (4..7).map(|number| refusal(number, why));
    let others = (7..14).map(|number| refusal(number, rest));
    assert_eq!(refused, Ok(tried.chain(others).collect()));
    assert_eq!(reader.changes().len(), 3);
}

/// The first story moves, so it isn't the first ones that Jira refused.
#[tokio::test(start_paused = true)]
async fn the_same_refusal_later_says_so() {
    let reader = with_backlog(210).await;
    reader
        .fake
        .edit(|data| data.writes.locked = (55..215).collect());

    let change = to_sprint(5..215, None, Some(2));
    let refused = reader.jira.set_sprint(&change).await.expect("some moved");

    let rest = "Not tried, because Jira refused the last 150 stories: Some issues are locked.";
    assert_eq!(refused.len(), 160);
    assert_eq!(refused[149], refusal(204, "Some issues are locked."));
    assert_eq!(refused[150], refusal(205, rest));
}

/// The backlog doesn't list these, so each is looked up. The first one goes
/// into the empty sprint alone, and the others need no second look-up.
#[tokio::test(start_paused = true)]
async fn many_finished_stories_go_into_an_empty_sprint() {
    let reader = with_backlog(14).await;
    reader.fake.edit(|data| {
        data.remove(3);
        for number in 4..19 {
            data.set(number, "status", json!({"id": "4", "name": "Done"}));
        }
    });
    let start = reader.fake.seen().len();

    let change = to_sprint(4..19, None, Some(2));
    let refused = reader.jira.set_sprint(&change).await;

    assert_eq!(refused, Ok(vec![]));
    let requests = reader.requests_since(start);
    let look_ups = requests.iter().filter(|x| x.contains("/agile/1.0/issue/1"));
    assert_eq!(look_ups.count(), 15);
}

/// One look-up fails, so that story stays open. The other one is known.
#[tokio::test(start_paused = true)]
async fn an_error_tells_which_stories_surely_did_not_move() {
    let (reader, _) = Reader::once(Data::scrum()).await;
    reader.fake.edit(|data| {
        data.set(1, "status", json!({"id": "4", "name": "Done"}));
        data.writes.unranked = vec![1];
        data.writes.locked = vec![2];
        let story = "/rest/agile/1.0/issue/10001";
        data.once(story, Reply::text(500, ""));
    });

    let planned = reader
        .jira
        .set_sprint(&to_sprint([1, 2], Some(1), None))
        .await;

    let why = "Jira can't rank this now.";
    let failed = planned.expect_err("should be open");
    assert_eq!(failed.error, PortError::Other(why.into()));
    assert_eq!(failed.refused, [refusal(2, why)]);
}

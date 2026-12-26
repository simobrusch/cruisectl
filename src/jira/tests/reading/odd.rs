//! Answers that nobody expects.

use super::*;
use crate::http::fake::log_of;
use crate::jira::boards;

const CONFIGURATION: &str = "/rest/agile/1.0/board/7/configuration";
const FEATURES: &str = "/rest/agile/1.0/board/7/features";
const PERMISSIONS: &str = "/rest/api/3/mypermissions";
const SPRINTS: &str = "/rest/agile/1.0/board/7/sprint";
const BULK: &str = "/rest/api/3/issue/bulkfetch";
const HIDDEN: &str = "Your account can't see the stories of PAY in Jira. \
    Ask an administrator for access.";

fn simple(features: &[&'static str]) -> Data {
    Data {
        kind: "simple",
        features: features.to_vec(),
        ..Data::scrum()
    }
}

#[tokio::test(start_paused = true)]
async fn json_that_is_no_object_does_no_harm() {
    for odd in [json!([]), json!("x"), json!(7), json!(true), json!(null)] {
        let first = async |path: &str| {
            let reader = Reader::new(simple(&["SPRINTS", "BACKLOG"]));
            let path = path.to_string();
            let reply = Reply::json(200, &odd);
            reader.fake.edit(|data| data.broken.insert(path, reply));
            reader.jira.fetch(&Ask::everything()).await
        };
        let form = "Jira's answer has an unexpected form.";

        for path in [CONFIGURATION, SPRINTS] {
            let error = first(path).await.expect_err("should fail").to_string();
            assert!(error.contains(form), "{path}: {error}");
        }
        for path in [FEATURES, PERMISSIONS] {
            let read = first(path).await.expect("should read");
            assert_eq!(read.data.expect("data").stories.len(), 4, "{path}");
        }
        let read = first(&format!("{LISTS}/backlog")).await;
        let problems = read.expect("should read").problems;
        assert!(problems[0].contains(form), "{problems:?}");

        let fake = Fake::start();
        fake.on("GET", SITE, "/rest/agile/1.0/board", Reply::json(200, &odd));
        let error = boards(&client(&fake), "PAY")
            .await
            .expect_err("should fail");
        assert!(error.to_string().contains(form), "{error}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_batch_that_is_no_object_does_no_harm() {
    let (reader, _) = Reader::with(Data::scrum()).await;
    reader.fake.edit(|data| {
        data.broken
            .insert(BULK.into(), Reply::json(200, &json!(["x"])));
        data.add(6, None);
        data.issue(6).updated = jiff::Timestamp::UNIX_EPOCH;
    });

    reader.next().await;
    let instead = reader.next().await;
    reader.fake.edit(|data| {
        data.add(7, None);
        data.issue(7).updated = jiff::Timestamp::UNIX_EPOCH;
    });
    reader.next().await;
    let fetched = reader.next().await;

    assert_eq!(instead.problems, Vec::<String>::new());
    let read = fetched.data.expect("data");
    assert_eq!(order(&read, None), ["PAY-4", "PAY-6"]);
    let text = &fetched.problems[0];
    assert!(
        text.starts_with("Could not update the backlog: Jira's answer"),
        "{text}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_project_that_jira_does_not_find_is_hidden() {
    for (reply, problems) in [
        (Reply::error(404, "No project PAY."), vec![HIDDEN]),
        // This says nothing about the project.
        (Reply::error(400, "Odd."), vec![]),
        (trouble(), vec![]),
    ] {
        let reader = Reader::new(Data::scrum());
        reader
            .fake
            .edit(|data| data.broken.insert(PERMISSIONS.into(), reply));

        let fetched = reader.jira.fetch(&Ask::everything()).await;

        assert_eq!(fetched.expect("should read").problems, problems);
    }
}

#[tokio::test(start_paused = true)]
async fn one_refused_request_never_hides_the_sprints() {
    let mut data = simple(&["SPRINTS", "BACKLOG"]);
    let sprints = std::mem::take(&mut data.sprints);
    let (reader, _) = Reader::with(data).await;
    reader.fake.edit(|data| {
        data.sprints = sprints;
        data.once(SPRINTS, Reply::error(400, "Odd."));
    });

    let problems = reader.next().await.problems;
    let read = reader.next().await.data.expect("data");

    assert_eq!(problems, ["Could not update the list of sprints: Odd."]);
    assert_eq!(read.sprints.len(), 2);
}

/// Only a 400 means that there are no sprints.
#[tokio::test(start_paused = true)]
async fn a_refusal_for_another_reason_is_a_problem() {
    let reader = Reader::new(simple(&[]));
    reader.fake.edit(|data| {
        data.broken.insert(FEATURES.into(), trouble());
        data.broken
            .insert(SPRINTS.into(), Reply::error(404, "Gone."));
    });

    let error = reader.jira.fetch(&Ask::everything()).await;

    let text = "Could not update the list of sprints: Gone.";
    assert_eq!(error, Err(PortError::Refused(text.into())));
}

#[tokio::test(start_paused = true)]
async fn unreadable_features_keep_the_old_ones() {
    let (reader, _) = Reader::with(simple(&["SPRINTS", "BACKLOG"])).await;
    let estimate = json!(3);
    reader.fake.edit(|data| {
        data.broken.insert(FEATURES.into(), trouble());
        data.set(1, "customfield_10016", estimate);
    });
    advance(Duration::from_secs(60 * 60)).await;

    let read = reader.next().await.data.expect("another time of PAY-1");

    assert_eq!(find(&read, "10001").points, None, "still without estimates");
    // Then it doesn't wait for another hour.
    reader.fake.edit(|data| {
        data.broken.clear();
        data.features.push("ESTIMATION");
    });
    let read = reader.next().await.data.expect("data");
    assert_eq!(find(&read, "10001").points, Some(3.0));
    let next = reader.requests_of_next().await;
    assert!(next.iter().all(|x| x.url.path() != FEATURES));
}

#[tokio::test(start_paused = true)]
async fn a_story_without_a_key_gets_it_from_another_request() {
    let mut data = Data::scrum();
    let nameless = json!({"id": "10004", "fields": {"summary": "Nameless"}});
    let reply = Reply::json(200, &json!({ "issues": [nameless] }));
    data.once(&format!("{LISTS}/backlog"), reply);

    let (reader, read) = Reader::once(data).await;

    assert_eq!(order(&read, None), ["PAY-4"]);
    let batches = reader.fake.seen();
    let batches = batches.iter().filter(|x| x.url.path() == BULK);
    assert_eq!(batches.count(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_update_without_a_key_keeps_the_known_one() {
    let (reader, _) = Reader::with(Data::scrum()).await;
    reader.fake.edit(|data| {
        let nameless = json!({"id": "10004", "fields": {"summary": "Nameless"}});
        let reply = Reply::json(200, &json!({ "issues": [nameless] }));
        data.once(&format!("{LISTS}/backlog"), reply);
    });

    let requests = reader.fake.seen().len();
    let read = reader.next().await.data.expect("data");

    assert_eq!(order(&read, None), ["PAY-4"]);
    assert_eq!(find(&read, "10004").title, "Nameless");
    assert_eq!(reader.fake.seen().len(), requests + 4);
}

#[tokio::test(start_paused = true)]
async fn stories_without_an_id_are_logged_once() {
    let mut data = Data::scrum();
    let reply = Reply::json(200, &json!({"issues": [{"key": "PAY-1"}, 7]}));
    data.broken.insert(format!("{LISTS}/backlog"), reply);
    let reader = Reader::new(data);

    let log = log_of(async {
        for _ in 0..5 {
            reader.next().await;
        }
    })
    .await;

    assert_eq!(log.matches("no usable ID").count(), 1, "{log}");
}

/// The next requests would take just as long.
#[tokio::test(start_paused = true)]
async fn a_jira_that_never_answers_ends_the_fetch() {
    let mut data = Data::scrum();
    for id in 3..=12 {
        let sprint = json!({"id": id, "name": format!("Sprint {id}"), "state": "future"});
        data.sprints.push(sprint);
    }
    let (reader, _) = Reader::with(data).await;
    reader.fake.edit(|data| {
        let mut lists: Vec<_> = (1..=12)
            .map(|id| format!("{LISTS}/sprint/{id}/issue"))
            .collect();
        lists.push(format!("{LISTS}/backlog"));
        for path in lists {
            let silent = page(&[], None).after(Duration::from_secs(60));
            data.broken.insert(path, silent);
        }
    });
    let before = reader.fake.seen().len();

    let error = reader.try_next().await.expect_err("should fail");

    let text = "Jira didn't answer in time. Try again.";
    assert_eq!(error, PortError::NoAnswer(text.into()));
    assert_eq!(reader.fake.seen().len() - before, 4);
}

#[tokio::test(start_paused = true)]
async fn a_few_silent_lists_do_not_stop_the_others() {
    let mut data = Data::scrum();
    for id in 3..=6 {
        let sprint = json!({"id": id, "name": format!("Sprint {id}"), "state": "future"});
        data.sprints.push(sprint);
    }
    let (reader, _) = Reader::with(data).await;
    reader.fake.edit(|data| {
        data.set(4, "summary", json!("New"));
        for id in 3..=6 {
            let silent = page(&[], None).after(Duration::from_secs(60));
            let path = format!("{LISTS}/sprint/{id}/issue");
            data.broken.insert(path, silent);
        }
    });

    let fetched = reader.next().await;

    assert_eq!(fetched.problems.len(), 4);
    assert_eq!(find(&fetched.data.expect("data"), "10004").title, "New");
}

/// Without its features, Jira never told whether the board has sprints.
#[tokio::test(start_paused = true)]
async fn sprints_that_are_turned_on_later_are_noticed_within_an_hour() {
    let mut data = simple(&[]);
    data.broken.insert(FEATURES.into(), trouble());
    let (reader, read) = Reader::with(data).await;
    assert_eq!(read.sprints, []);
    let asked = reader.requests_of_next().await;
    assert!(asked.iter().all(|x| x.url.path() != SPRINTS));
    reader.fake.edit(|data| data.features.push("SPRINTS"));
    advance(Duration::from_secs(60 * 60)).await;

    let read = reader.next().await.data.expect("data");

    assert_eq!(read.sprints.len(), 2);
    assert_eq!(order(&read, Some(1)), ["PAY-1", "PAY-2"]);
}

#[tokio::test(start_paused = true)]
async fn asking_for_sprints_again_hides_no_stories() {
    let mut data = simple(&[]);
    data.broken.insert(FEATURES.into(), trouble());
    let (reader, read) = Reader::with(data).await;
    assert_eq!(read.stories.len(), 4);
    reader.fake.edit(|data| {
        data.broken.insert(SPRINTS.into(), trouble());
    });
    advance(Duration::from_secs(60 * 60)).await;

    let fetched = reader.next().await;

    assert_eq!(fetched.data, Some(read), "nothing changed");
    assert_eq!(fetched.problems.len(), 1);
}

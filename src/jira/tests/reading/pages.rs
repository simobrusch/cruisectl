//! Lists that come in pages.

use super::*;

const SPRINT: &str = "/rest/software/1.0/board/7/sprint/1/issue";

#[tokio::test(start_paused = true)]
async fn a_page_smaller_than_asked_is_not_the_end() {
    let mut data = Data::scrum();
    data.page = 1;

    let (reader, read) = Reader::once(data).await;

    assert_eq!(order(&read, Some(1)), ["PAY-1", "PAY-2"]);
    assert_eq!(read.sprints.len(), 2, "sprints come in pages too");
    let seen = reader.fake.seen();
    let pages = seen.iter().filter(|x| x.url.path() == SPRINT);
    assert_eq!(pages.count(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_repeated_page_token_ends_in_a_problem() {
    let reader = Reader::new(Data::scrum());
    reader
        .fake
        .on("GET", SITE, SPRINT, page(&[1, 2], Some("again")));

    let fetched = reader.jira.fetch(&Ask::everything()).await;

    let fetched = fetched.expect("should read");
    let text = "Could not update \"Sprint 1\": \
                Jira sent the same page again and again. Try again later.";
    assert_eq!(fetched.problems, [text]);
    let read = fetched.data.expect("data");
    assert_eq!(order(&read, Some(1)), ["PAY-1", "PAY-2"]);
    let seen = reader.fake.seen();
    let pages = seen.iter().filter(|x| x.url.path() == SPRINT);
    assert_eq!(pages.count(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_story_on_two_pages_counts_once() {
    let reader = Reader::new(Data::scrum());
    let pages = [page(&[1, 2], Some("a")), page(&[2, 5], None)];
    for page in pages {
        reader.fake.on("GET", SITE, SPRINT, page);
    }

    let fetched = reader.jira.fetch(&Ask::everything()).await;

    let read = fetched.expect("should read").data.expect("data");
    assert_eq!(order(&read, Some(1)), ["PAY-1", "PAY-2", "PAY-5"]);
}

#[tokio::test(start_paused = true)]
async fn few_lists_are_read_at_once() {
    let mut data = Data::scrum();
    for id in 3..=12 {
        let sprint = json!({"id": id, "name": format!("Sprint {id}"), "state": "future"});
        data.sprints.push(sprint);
        let path = format!("{LISTS}/sprint/{id}/issue");
        let slow = page(&[], None).after(Duration::from_secs(9));
        data.broken.insert(path, slow);
    }

    let (reader, _) = Reader::once(data).await;

    assert_eq!(reader.fake.most_at_once(), 3);
}

#[tokio::test(start_paused = true)]
async fn a_problem_says_which_of_two_sprints_with_one_name_it_is() {
    let mut data = Data::scrum();
    data.sprints[1]["name"] = json!("Sprint 1");
    let (reader, _) = Reader::with(data).await;
    let trouble = Reply::text(500, "");
    let path = "/rest/software/1.0/board/7/sprint/2/issue";
    reader.fake.edit(|data| {
        data.broken.insert(path.into(), trouble);
    });

    let answer = reader.next().await;

    let text = "Could not update \"Sprint 1\" (ID 2): ";
    assert!(answer.problems[0].starts_with(text), "{answer:?}");
}

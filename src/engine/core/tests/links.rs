//! Which story the pull requests belong to, over time.

use super::github::{after_restart, of_demo, tell};
use super::hanging_disk::hang;
use super::noted::run_sql;
use super::*;
use crate::domain::{Consent, Deed, Link, Pr, PrId};
use crate::engine::linking::keep_link;
use crate::ports::GitHubData;

const NOT_SAVED: &str = "This counts for now, but it isn't saved yet. If the engine stops \
    before that, it is lost.";

/// The pull request of PAY-142.
fn pr_id() -> PrId {
    PrId {
        repo: "shop/billing-api".into(),
        number: 88,
    }
}

fn to(story: Option<&str>) -> Deed {
    let story = story.map(|name| StoryKey(name.into()));
    Deed::Link { pr: pr_id(), story }
}

async fn say(t: &Setup, deed: Deed) -> ActionOutcome {
    let me = t.now().github_me.clone().expect("a login").id;
    let (client, yes) = (Uuid::nil(), Consent::Yes);
    t.engine
        .do_deed(client, 1, Some(&me), deed.into(), &yes)
        .await
}

fn link_in(s: &Snapshot) -> (Link, Option<String>) {
    let pr = s.prs.iter().find(|pr| pr.id == pr_id());
    let pr = pr.expect("the pull request");
    (pr.link, pr.story.clone().map(|key| key.0))
}

fn is(link: Link, story: &str) -> (Link, Option<String>) {
    (link, Some(story.into()))
}

/// GitHub has news, so the link is made again.
async fn sync_with_news(t: &Setup) {
    let mut data = of_demo(t).await;
    let change = |pr: &mut Pr| pr.title = format!("{} again", pr.title);
    data.prs.iter_mut().for_each(change);
    tell(t, data);
    t.engine.sync().await;
}

#[tokio::test(start_paused = true)]
async fn a_manual_link_stays() {
    let t = synced_engine().await;
    assert_eq!(link_in(&t.now()), is(Link::Branch, "PAY-142"));

    let outcome = say(&t, to(Some("PAY-151"))).await;

    assert_eq!(outcome, Done(String::new()));
    assert_eq!(link_in(&t.now()), is(Link::Manual, "PAY-151"));
    sync_with_news(&t).await;
    assert_eq!(link_in(&t.now()), is(Link::Manual, "PAY-151"));
    let saved = after_restart(&t).await;
    assert_eq!(link_in(&saved), is(Link::Manual, "PAY-151"));
}

#[tokio::test(start_paused = true)]
async fn a_removed_link_does_not_come_back() {
    let t = synced_engine().await;

    say(&t, to(None)).await;

    let none = (Link::Manual, None);
    assert_eq!(link_in(&t.now()), none);
    sync_with_news(&t).await;
    assert_eq!(link_in(&t.now()), none);
    assert_eq!(link_in(&*after_restart(&t).await), none);

    // Until the user wants the branch to decide.
    say(&t, Deed::ForgetLink { pr: pr_id() }).await;
    assert_eq!(link_in(&t.now()), is(Link::Branch, "PAY-142"));
    let saved = after_restart(&t).await;
    assert_eq!(link_in(&saved), is(Link::Branch, "PAY-142"));
}

/// Jira can be slower than GitHub, or the story is new.
#[tokio::test(start_paused = true)]
async fn a_link_is_made_once_jira_has_the_story() {
    let t = synced_engine().await;
    let mut data = of_demo(&t).await;
    let pr = data.prs.iter_mut().find(|pr| pr.id == pr_id());
    pr.expect("the pull request").branch = "retry".into();
    data.prs.iter_mut().for_each(|pr| pr.also = Vec::new());
    tell(&t, GitHubData { ..data.clone() });
    t.engine.sync().await;
    assert_eq!(link_in(&t.now()), (Link::None, None));

    let new = StoryKey("PAY-900".into());
    let pr = data.prs.iter_mut().find(|pr| pr.id == pr_id());
    pr.expect("the pull request").also = vec![new.clone()];
    tell(&t, data);
    t.engine.sync().await;
    assert_eq!(link_in(&t.now()), (Link::None, None), "nobody knows it");

    t.engine.change(|state| {
        let first = state.board.stories[0].clone();
        state.board.stories.push(Story { key: new, ..first });
    });

    assert_eq!(link_in(&t.now()), is(Link::Guess, "PAY-900"));
}

#[tokio::test(start_paused = true)]
async fn only_a_story_and_a_pull_request_that_are_there_can_be_linked() {
    let t = synced_engine().await;

    let outcome = say(&t, to(Some("PAY-9999"))).await;
    let why =
        "Nothing was changed. PAY-9999 isn't on your board. Check the key, or sync and try again.";
    assert_eq!(outcome, failed(why));

    let other = PrId {
        number: 9999,
        ..pr_id()
    };
    let deed = Deed::Link {
        pr: other,
        story: None,
    };
    let why = "Nothing was changed. shop/billing-api#9999 isn't among the pull requests any more.";
    assert_eq!(say(&t, deed).await, failed(why));
    assert_eq!(link_in(&t.now()), is(Link::Branch, "PAY-142"));
}

#[tokio::test(start_paused = true)]
async fn a_link_that_is_not_saved_is_not_done() {
    let t = synced_engine().await;
    run_sql(&t, "ALTER TABLE pr_links RENAME TO away");

    assert_eq!(say(&t, to(Some("PAY-151"))).await, failed(NOT_SAVED));

    assert_eq!(link_in(&t.now()), is(Link::Manual, "PAY-151"));
    // The next one takes it along.
    run_sql(&t, "ALTER TABLE away RENAME TO pr_links");
    let other = Deed::Link {
        pr: PrId {
            number: 90,
            ..pr_id()
        },
        story: None,
    };
    assert_eq!(say(&t, other).await, Done(String::new()));
    let saved = after_restart(&t).await;
    assert_eq!(link_in(&saved), is(Link::Manual, "PAY-151"));
}

/// Only the last word counts, also on the disk.
#[tokio::test(start_paused = true)]
async fn a_link_that_was_taken_back_before_it_was_saved_is_gone() {
    let t = synced_engine().await;
    let release = hang(&t).await;
    for deed in [to(None), Deed::ForgetLink { pr: pr_id() }] {
        t.engine.change(|state| {
            keep_link(state, &deed).expect("kept");
        });
    }

    drop(release);

    t.engine.saved().await;
    assert_eq!(open_store(&t.dir).links().expect("read").items, []);
}

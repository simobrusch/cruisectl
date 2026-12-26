use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::{Value, json};

use super::{CHANGED, EMPTY, find};
use crate::domain::{Deed, Made};
use crate::github::client::Client;
use crate::github::deeds::fixture::{about, changes, found, found_without_time, github, pr, send};
use crate::github::error::Failed;
use crate::github::fake::{Data, Fake, Reply};
use crate::github::reader::Reader;
use crate::ports::{Found, Sent};

const OLD: &str = "Pay by card";
const NEW: &str = "feat: pay by card";
/// Before the deed was sent, as [`found`] says it, and in the same second.
const BEFORE: &str = "2026-12-24T10:00:04Z";
const SINCE: &str = "2026-12-24T10:00:05Z";

/// The pull request on GitHub, which changes.
#[derive(Clone)]
struct There(Arc<Mutex<Held>>);

struct Held {
    pr: Value,
    /// What somebody else calls it right before our own change arrives.
    faster: Option<&'static str>,
}

fn rename(at: &str, from: &str, to: &str) -> Value {
    json!({"createdAt": at, "previousTitle": from, "currentTitle": to})
}

impl There {
    fn new(title: &str) -> Self {
        let pr = json!({
            "id": "PR_7",
            "state": "OPEN",
            "title": title,
            "viewerCanUpdate": true,
            "renames": {"nodes": []},
        });
        Self(Arc::new(Mutex::new(Held { pr, faster: None })))
    }

    fn with(self, name: &str, value: impl Into<Value>) -> Self {
        self.lock().pr[name] = value.into();
        self
    }

    fn renamed(self, renames: &Value) -> Self {
        self.with("renames", json!({"nodes": renames}))
    }

    fn lock(&self) -> MutexGuard<'_, Held> {
        self.0.lock().expect("lock")
    }

    fn title(&self) -> String {
        self.lock().pr["title"].as_str().expect("a title").into()
    }

    fn data(&self) -> Data {
        let (read, write) = (self.clone(), self.clone());
        Data::default()
            .answers("Title", move |_| about(&read.lock().pr))
            .answers("Retitle", move |asked| {
                let mut held = write.lock();
                assert_eq!(asked["pr"], "PR_7");
                if let Some(title) = held.faster.take() {
                    held.take(title);
                }
                held.take(asked["title"].as_str().expect("a title"));
                let result = json!({"updatePullRequest": {"pullRequest": held.pr}});
                Reply::graph(&result, &[])
            })
    }

    async fn github(&self) -> (Fake, Client) {
        github(self.data()).await
    }

    /// Why the deed was refused. The title is as it was then.
    async fn refuses(&self, deed: &Deed) -> Failed {
        let before = self.title();
        let (fake, client) = self.github().await;
        let made = send(&client, deed).await;
        assert!(changes(&fake).is_empty(), "{:?}", changes(&fake));
        assert_eq!(self.title(), before);
        made.expect_err("it was changed")
    }

    async fn found(&self) -> Found {
        found(self.data(), &retitle(NEW), None).await
    }
}

impl Held {
    fn take(&mut self, title: &str) {
        let before = self.pr["title"].as_str().expect("a title").to_string();
        self.pr["renames"] = json!({"nodes": [rename(SINCE, &before, title)]});
        self.pr["title"] = title.into();
    }
}

fn retitle(title: &str) -> Deed {
    Deed::Retitle {
        pr: pr(),
        title: title.into(),
        was: OLD.into(),
    }
}

#[tokio::test(start_paused = true)]
async fn our_title_gets_another_one() {
    let there = There::new(OLD);
    let (fake, client) = there.github().await;

    assert_eq!(send(&client, &retitle(NEW)).await, Ok(Made::Done));

    assert_eq!(there.title(), NEW);
    assert_eq!(changes(&fake).len(), 1);
    let sent = changes(&fake)[0].json()["variables"].clone();
    assert_eq!(sent, json!({"pr": "PR_7", "title": NEW}));
}

#[tokio::test(start_paused = true)]
async fn a_title_that_is_there_already_is_not_sent_again() {
    for state in ["OPEN", "MERGED"] {
        let there = There::new(NEW).with("state", state);
        let (fake, client) = there.github().await;
        assert_eq!(send(&client, &retitle(NEW)).await, Ok(Made::Done));
        assert!(changes(&fake).is_empty(), "{:?}", changes(&fake));
    }
}

#[tokio::test(start_paused = true)]
async fn the_title_of_somebody_else_stays() {
    for title in ["Pay by Card", "Pay by card ", "Something else", ""] {
        let refused = There::new(title).refuses(&retitle(NEW)).await;
        assert_eq!(refused, Failed::Theirs(CHANGED.into()), "{title}");
    }
}

#[tokio::test(start_paused = true)]
async fn nothing_is_sent_without_a_title_a_right_or_an_open_pull_request() {
    let there = There::new(OLD);
    let refused = there.refuses(&retitle(" ")).await;
    assert_eq!(refused, Failed::Refused(EMPTY.into()));

    let refused = there.with("viewerCanUpdate", false);
    let needs = "changing the title of shop/pay#7".into();
    let expected = Failed::MissingRight { needs };
    assert_eq!(refused.refuses(&retitle(NEW)).await, expected);

    let closed = There::new(OLD).with("state", "CLOSED");
    let why = "shop/pay#7 is already closed.".into();
    assert_eq!(closed.refuses(&retitle(NEW)).await, Failed::NotSent(why));
}

/// GitHub can't refuse it, so at least the user has to know.
#[tokio::test(start_paused = true)]
async fn a_title_that_changed_at_the_same_moment_is_told() {
    let there = There::new(OLD);
    there.lock().faster = Some("Pay by any card");
    let (_fake, client) = there.github().await;
    assert_eq!(send(&client, &retitle(NEW)).await, Ok(Made::DoneOver));
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_does_not_show_the_title_is_unclear() {
    for changed in [json!(null), json!({"title": OLD, "renames": null})] {
        let there = There::new(OLD);
        let data = there.data().answers("Retitle", move |_| {
            let result = json!({"updatePullRequest": {"pullRequest": changed}});
            Reply::graph(&result, &[])
        });
        let (_fake, client) = github(data).await;
        let made = send(&client, &retitle(NEW)).await;
        assert!(matches!(made, Err(Failed::NoAnswer(_))), "{made:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_look_finds_the_new_title() {
    assert_eq!(There::new(NEW).found().await, Found::Made(Made::Done));
    assert_eq!(There::new(OLD).found().await, Found::NotMade(None));
    assert_eq!(There::new("Another").found().await, Found::Unclear);
}

/// Then it must not come back.
#[tokio::test(start_paused = true)]
async fn a_look_sees_that_somebody_took_the_new_title_back() {
    let undone = |at| json!([rename(at, OLD, NEW), rename(at, NEW, OLD)]);
    let there = There::new(OLD).renamed(&undone(SINCE));
    assert_eq!(there.found().await, Found::Unclear);

    // That belongs to something before.
    let there = There::new(OLD).renamed(&undone(BEFORE));
    assert_eq!(there.found().await, Found::NotMade(None));
    let look = found_without_time(there.data(), &retitle(NEW)).await;
    assert_eq!(look, Found::Unclear, "nobody knows when it was sent");

    // Something else was renamed and back.
    let others = json!([rename(SINCE, OLD, "Other"), rename(SINCE, "Other", OLD)]);
    let there = There::new(OLD).renamed(&others);
    assert_eq!(there.found().await, Found::NotMade(None));

    // GitHub doesn't show what happened.
    for hidden in [json!(null), json!({"nodes": [null]})] {
        let there = There::new(OLD).with("renames", hidden);
        assert_eq!(there.found().await, Found::Unclear);
    }
}

#[tokio::test(start_paused = true)]
async fn a_look_at_a_pull_request_that_is_gone_is_no_answer() {
    let data = Data::default().answers("Title", |_| about(&json!(null)));
    let (_fake, client) = github(data).await;
    let on = Reader::new(client.for_user());
    let look = find(&on, &retitle(NEW), &Sent::default()).await;
    assert!(matches!(look, Err(Failed::NotSent(_))), "{look:?}");
}

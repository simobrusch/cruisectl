use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::{Value, json};

use crate::domain::pr_text::{PartMissing, add_part, own_part, part_hash, replace_part};
use crate::domain::{Deed, Made, PartHash};
use crate::github::client::Client;
use crate::github::deeds::fixture::{
    about, changes, found, found_since, found_without_time, github, pr, send,
};
use crate::github::error::Failed;
use crate::github::fake::{Data, Fake, Reply};
use crate::github::reader::Reader;
use crate::ports::{Found, Sent};

use super::{CHANGED, EMPTY, UNKNOWN, find};

const OLD: &str = "Written by an agent.\n\nIt retries webhooks.";
const NEW: &str = "Written by an agent.\n\nIt retries webhooks, and stops after a day.";
/// Before the deed was sent, as [`found`] says it, and after that.
const BEFORE: &str = "2026-12-24T10:00:04Z";
const SINCE: &str = "2026-12-24T10:00:05Z";
const LATER: &str = "2026-12-24T10:00:06Z";

/// The pull request on GitHub, which changes.
#[derive(Clone)]
struct There(Arc<Mutex<Held>>);

struct Held {
    pr: Value,
    /// What somebody else writes right before our own change arrives.
    faster: Vec<String>,
}

impl There {
    fn new(body: &str) -> Self {
        let pr = json!({
            "id": "PR_7",
            "state": "OPEN",
            "body": body,
            "viewerCanUpdate": true,
            "userContentEdits": {"totalCount": 0, "nodes": []},
        });
        let faster = Vec::new();
        Self(Arc::new(Mutex::new(Held { pr, faster })))
    }

    fn with(self, name: &str, value: impl Into<Value>) -> Self {
        self.lock().pr[name] = value.into();
        self
    }

    /// With changes from these times, the newest first.
    fn edited(self, at: &[&str]) -> Self {
        let nodes: Vec<_> = at.iter().map(|at| json!({"editedAt": at})).collect();
        self.with(
            "userContentEdits",
            json!({"totalCount": at.len(), "nodes": nodes}),
        )
    }

    fn lock(&self) -> MutexGuard<'_, Held> {
        self.0.lock().expect("lock")
    }

    fn body(&self) -> String {
        let body = self.lock().pr["body"].as_str().map(String::from);
        body.expect("a description")
    }

    fn data(&self) -> Data {
        let (read, write) = (self.clone(), self.clone());
        Data::default()
            .answers("Description", move |_| about(&read.lock().pr))
            .answers("Describe", move |asked| {
                let mut held = write.lock();
                assert_eq!(asked["pr"], "PR_7");
                for body in std::mem::take(&mut held.faster) {
                    held.take(&body);
                }
                held.take(asked["body"].as_str().expect("a text"));
                let result = json!({"updatePullRequest": {"pullRequest": held.pr}});
                Reply::graph(&result, &[])
            })
    }

    async fn github(&self) -> (Fake, Client) {
        github(self.data()).await
    }

    /// Why the deed was refused. The description is as it was then.
    async fn refuses(&self, deed: &Deed) -> Failed {
        let before = self.body();
        let (fake, client) = self.github().await;
        let made = send(&client, deed).await;
        assert!(changes(&fake).is_empty(), "{:?}", changes(&fake));
        assert_eq!(self.body(), before);
        made.expect_err("it was changed")
    }
}

impl Held {
    /// GitHub also keeps the text from before the first change.
    fn take(&mut self, body: &str) {
        let count = &mut self.pr["userContentEdits"]["totalCount"];
        *count = (count.as_u64().expect("a number") + 1).max(2).into();
        self.pr["body"] = body.into();
    }
}

fn describe(was: Option<&str>) -> Deed {
    Deed::Describe {
        pr: pr(),
        part: NEW.into(),
        was: was.map_or(PartHash(None), part_hash),
    }
}

/// A description of a person with our part at its end.
fn whole(part: &str) -> String {
    below("## Why\r\n\r\nThey got lost.  \r\n", part)
}

fn below(text: &str, part: &str) -> String {
    add_part(text, part).expect("a place")
}

#[tokio::test(start_paused = true)]
async fn only_our_part_changes() {
    let above = "\r\n## Why\r\n\r\n  They got lost. \u{1F98A} <!-- keep -->  \r\n\t";
    let after = "\r\n\r\n- [ ] Ask Lena\r\n";
    let body = |part: &str| format!("{}{after}", below(above, part));
    let there = There::new(&body(OLD));
    let (fake, client) = there.github().await;

    let made = send(&client, &describe(Some(OLD))).await;

    assert_eq!(made, Ok(Made::Done));
    assert_eq!(there.body(), body(NEW));
    assert_eq!(changes(&fake).len(), 1);
    assert_eq!(
        changes(&fake)[0].json()["variables"],
        json!({"pr": "PR_7", "body": body(NEW)})
    );
}

#[tokio::test(start_paused = true)]
async fn a_part_that_a_person_has_moved_changes_where_it_is_now() {
    let body = |part: &str| format!("{}\r\n\r\n## Why\r\nThey got lost.", below("", part));
    let there = There::new(&body(OLD));
    let (_fake, client) = there.github().await;

    assert_eq!(send(&client, &describe(Some(OLD))).await, Ok(Made::Done));

    assert_eq!(there.body(), body(NEW));
}

#[tokio::test(start_paused = true)]
async fn other_line_endings_are_no_change_of_our_part() {
    // The form in the browser sends all of them like that.
    let there = There::new(&whole(OLD).replace("\r\n", "\n").replace('\n', "\r\n"));
    let (_fake, client) = there.github().await;

    assert_eq!(send(&client, &describe(Some(OLD))).await, Ok(Made::Done));

    let body = there.body();
    assert_eq!(own_part(&body).map(part_hash), Ok(part_hash(NEW)));
    assert!(
        body.starts_with("## Why\r\n\r\nThey got lost.  \r\n"),
        "{body}"
    );
}

#[tokio::test(start_paused = true)]
async fn the_first_part_goes_below_what_is_there() {
    for body in ["", "They got lost.", "## Why\r\n\r\nThey got lost.\r\n"] {
        let there = There::new(body);
        let (_fake, client) = there.github().await;

        assert_eq!(send(&client, &describe(None)).await, Ok(Made::Done));

        assert!(there.body().starts_with(body), "{}", there.body());
        assert_eq!(own_part(&there.body()), Ok(NEW));
    }
}

#[tokio::test(start_paused = true)]
async fn a_part_that_is_there_already_is_not_sent_again() {
    for (state, was) in [("OPEN", Some(OLD)), ("OPEN", None), ("MERGED", Some(OLD))] {
        let there = There::new(&whole(NEW)).with("state", state);
        let (fake, client) = there.github().await;

        assert_eq!(send(&client, &describe(was)).await, Ok(Made::Done));

        assert!(changes(&fake).is_empty(), "{:?}", changes(&fake));
    }
}

#[tokio::test(start_paused = true)]
async fn an_unclear_description_is_left_alone() {
    let part = below("", OLD);
    let half = part.trim_end().rsplit_once('\n').expect("two marks").0;
    let (gone, doubled) = (PartMissing::Gone, PartMissing::Doubled);
    let damaged = PartMissing::Damaged;
    for (body, was, why) in [
        (
            whole(&format!("{OLD} And more.")),
            Some(OLD),
            CHANGED.into(),
        ),
        (whole(OLD), None, UNKNOWN.into()),
        ("They got lost.".into(), Some(OLD), gone.to_string()),
        (String::new(), Some(OLD), gone.to_string()),
        (format!("{part}\n\n{part}"), Some(OLD), doubled.to_string()),
        (half.into(), Some(OLD), damaged.to_string()),
        (half.into(), None, damaged.to_string()),
    ] {
        let refused = There::new(&body).refuses(&describe(was)).await;
        assert_eq!(refused, Failed::Theirs(why), "{body}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_pull_request_that_is_over_keeps_its_description() {
    for (state, why) in [
        ("MERGED", "shop/pay#7 is already merged."),
        ("CLOSED", "shop/pay#7 is already closed."),
    ] {
        let there = There::new(&whole(OLD)).with("state", state);
        let refused = there.refuses(&describe(Some(OLD))).await;
        assert_eq!(refused, Failed::NotSent(why.into()));
    }
}

#[tokio::test(start_paused = true)]
async fn without_the_right_nothing_is_sent() {
    let there = There::new(&whole(OLD)).with("viewerCanUpdate", false);
    let refused = there.refuses(&describe(Some(OLD))).await;
    let needs = "changing the description of shop/pay#7".into();
    assert_eq!(refused, Failed::MissingRight { needs });
}

#[tokio::test(start_paused = true)]
async fn a_very_long_description_is_changed_whole_or_not_at_all() {
    // In characters, not in bytes.
    let rest = 65_536 - below("a", NEW).chars().count();
    let long = "\u{E4}".repeat(rest);
    let there = There::new(&below(&long, OLD));
    let (_fake, client) = there.github().await;
    assert_eq!(send(&client, &describe(Some(OLD))).await, Ok(Made::Done));
    assert_eq!(Ok(there.body()), replace_part(&below(&long, OLD), NEW));

    let too_long = Failed::Refused(PartMissing::TooLong.to_string());
    let there = There::new(&below(&format!("{long}ab"), OLD));
    assert_eq!(there.refuses(&describe(Some(OLD))).await, too_long);
    let there = There::new(&format!("{long}ab"));
    assert_eq!(there.refuses(&describe(None)).await, too_long);
}

/// GitHub can't refuse it, so at least the user has to know.
#[tokio::test(start_paused = true)]
async fn a_change_at_the_same_moment_is_told() {
    let first = There::new(&whole(OLD));
    let later = There::new(&whole(OLD)).edited(&[BEFORE, BEFORE]);
    for there in [first, later] {
        there.lock().faster = vec![format!("{}\nMore of Lena.", whole(OLD))];
        let (fake, client) = there.github().await;

        let made = send(&client, &describe(Some(OLD))).await;

        assert_eq!(made, Ok(Made::DoneOver));
        assert_eq!(changes(&fake).len(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn older_changes_are_no_change_at_the_same_moment() {
    for edits in [&[][..], &[BEFORE, BEFORE], &[BEFORE; 5]] {
        let there = There::new(&whole(OLD)).edited(edits);
        let (_fake, client) = there.github().await;
        assert_eq!(send(&client, &describe(Some(OLD))).await, Ok(Made::Done));
    }
}

#[tokio::test(start_paused = true)]
async fn an_answer_without_our_part_is_no_success() {
    let changed = |pr: Value| {
        let result = json!({"updatePullRequest": {"pullRequest": pr}});
        Reply::graph(&result, &[])
    };
    let edits = json!({"totalCount": 2});
    for reply in [
        changed(json!({"body": whole(OLD), "userContentEdits": edits})),
        changed(Value::Null),
        Reply::text(502, ""),
    ] {
        let read = about(&There::new(&whole(OLD)).lock().pr);
        let data = Data::default().query("Description", read);
        let (_fake, client) = github(data.query("Describe", reply)).await;

        let made = send(&client, &describe(Some(OLD))).await;

        assert!(matches!(made, Err(Failed::NoAnswer(_))), "{made:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_description_that_nobody_could_read_is_left_alone() {
    let reply = |pr: Value, kind, path: &str| {
        Reply::graph(&json!({"repository": {"pullRequest": pr}}), &[(kind, path)])
    };
    let of = |there: There| there.lock().pr.clone();
    let without_text = of(There::new("").with("body", Value::Null));
    let hidden_edit = json!({"totalCount": 2, "nodes": [null, {"editedAt": BEFORE}]});
    let hidden_edit = of(There::new("").with("userContentEdits", hidden_edit));
    let is_gone = "shop/pay#7 isn't on GitHub any more, or your login may not see it.";
    let is_denied = "GitHub doesn't let your login do this: Something is FORBIDDEN";
    for (reply, why) in [
        (
            reply(without_text, "FORBIDDEN", "repository.pullRequest.body"),
            is_denied,
        ),
        (
            reply(
                hidden_edit,
                "FORBIDDEN",
                "repository.pullRequest.userContentEdits.nodes.0",
            ),
            is_denied,
        ),
        (
            reply(Value::Null, "NOT_FOUND", "repository.pullRequest"),
            is_gone,
        ),
        (about(&Value::Null), is_gone),
        (Reply::text(502, ""), "GitHub has a problem (error 502)."),
    ] {
        let (fake, client) = github(Data::default().query("Description", reply)).await;

        let made = send(&client, &describe(None)).await;

        let refused = made.expect_err("nobody could read it");
        assert!(!matches!(refused, Failed::NoAnswer(_)), "{refused:?}");
        assert_eq!(refused.to_string(), why);
        assert!(changes(&fake).is_empty(), "{:?}", changes(&fake));
    }
}

#[tokio::test(start_paused = true)]
async fn a_lost_change_is_found() {
    let without_text = |deed: &Deed| deed.without_text();
    let deed = describe(Some(OLD));
    let first = describe(None);
    let done = Found::Made(Made::Done);
    let not = Found::NotMade(None);
    let other = whole("Written by an agent, and by me.");
    for (body, deed, expected) in [
        (whole(NEW), &deed, &done),
        (
            whole(NEW).replace("\r\n", "\n").replace('\n', "\r\n"),
            &deed,
            &done,
        ),
        (whole(NEW), &first, &done),
        (whole(OLD), &deed, &not),
        (whole(OLD), &without_text(&deed), &not),
        ("They got lost.".into(), &first, &not),
        // It can have arrived before somebody changed it.
        (other.clone(), &deed, &Found::Unclear),
        ("They got lost.".into(), &deed, &Found::Unclear),
        (whole(OLD), &first, &Found::Unclear),
        (
            format!("{}{}", whole(NEW), whole(NEW)),
            &deed,
            &Found::Unclear,
        ),
        // The text isn't there any more to compare it.
        (whole(NEW), &without_text(&deed), &Found::Unclear),
        (whole(""), &without_text(&deed), &Found::Unclear),
    ] {
        let there = There::new(&body).edited(&[SINCE, BEFORE]);
        assert_eq!(found(there.data(), deed, None).await, *expected, "{body}");
    }
}

/// It says nothing about the text, and nobody may take it for one that somebody changed.
#[tokio::test(start_paused = true)]
async fn a_look_at_a_pull_request_that_is_gone_is_no_answer() {
    let gone = Data::default().query("Description", about(&Value::Null));
    let (_fake, client) = github(gone).await;
    let reader = Reader::new(client.for_user());

    let found = find(&reader, &describe(Some(OLD)), &Sent::default()).await;

    let why = found.expect_err("it is gone").to_string();
    let expected = "shop/pay#7 isn't on GitHub any more, or your login may not see it.";
    assert_eq!(why, expected);
}

#[tokio::test(start_paused = true)]
async fn a_change_around_a_lost_one_is_told() {
    for (edits, expected) in [
        (&[LATER, SINCE, BEFORE][..], Made::DoneOver),
        (&[SINCE, BEFORE, BEFORE], Made::Done),
    ] {
        let there = There::new(&whole(NEW)).edited(edits);
        let found = found(there.data(), &describe(Some(OLD)), None).await;
        assert_eq!(found, Found::Made(expected));
    }
}

/// An opening makes no version, so already with two of them, somebody changed what we opened.
#[tokio::test(start_paused = true)]
async fn a_part_that_was_taken_out_of_an_opened_one_does_not_come_back() {
    let deed = describe(None);
    let since = jiff::Timestamp::UNIX_EPOCH;
    for (edits, expected) in [
        (&[LATER, BEFORE][..], Found::Unclear),
        (&[], Found::NotMade(None)),
    ] {
        let there = There::new("They got lost.").edited(edits);
        let found = found_since(there.data(), &deed, None, since).await;
        assert_eq!(found, expected, "{edits:?}");
    }
}

/// Ours arrived, its answer got lost, and somebody took it out again before the look.
#[tokio::test(start_paused = true)]
async fn a_part_that_somebody_took_out_does_not_come_back() {
    let there = There::new("They got lost.");
    let deed = describe(None);
    let (_fake, client) = there.github().await;
    assert_eq!(send(&client, &deed).await, Ok(Made::Done));
    there.lock().take("They got lost.");

    let there = there.edited(&[LATER, SINCE, BEFORE]);

    let found = found(there.data(), &deed, None).await;
    assert_eq!(found, Found::Unclear);
}

#[tokio::test(start_paused = true)]
async fn a_lost_change_was_only_not_made_if_nobody_can_have_undone_it() {
    let (not, unclear) = (Found::NotMade(None), Found::Unclear);
    let hidden =
        json!({"totalCount": 3, "nodes": [null, {"editedAt": SINCE}, {"editedAt": BEFORE}]});
    let first = || There::new("They got lost.");
    let later = || There::new(&whole(OLD));
    for (there, was, with_time, without_time) in [
        (first(), None, &not, &not),
        (first().edited(&[BEFORE, BEFORE]), None, &not, &not),
        (first().edited(&[SINCE, BEFORE]), None, &not, &not),
        (first().edited(&[LATER, SINCE]), None, &unclear, &not),
        // Without the time, any two of them can be ours and its end.
        (first().edited(&[BEFORE; 3]), None, &not, &unclear),
        (
            first().edited(&[LATER, SINCE, BEFORE]),
            None,
            &unclear,
            &unclear,
        ),
        // More of them than GitHub shows, or none that it shows.
        (
            first().with("userContentEdits", hidden.clone()),
            None,
            &unclear,
            &unclear,
        ),
        (
            first().with("userContentEdits", Value::Null),
            None,
            &unclear,
            &unclear,
        ),
        // An older text of our own can be put back. Whoever does that wants no other end.
        (later().edited(&[SINCE, BEFORE]), Some(OLD), &not, &not),
        (later().edited(&[BEFORE; 5]), Some(OLD), &not, &not),
        (
            later().edited(&[LATER, SINCE, BEFORE]),
            Some(OLD),
            &unclear,
            &not,
        ),
        (
            later().with("userContentEdits", hidden),
            Some(OLD),
            &unclear,
            &not,
        ),
    ] {
        let edits = there.lock().pr["userContentEdits"].clone();
        let deed = describe(was);
        let found = found(there.data(), &deed, None).await;
        assert_eq!(found, *with_time, "{was:?} {edits}");
        let found = found_without_time(there.data(), &deed).await;
        assert_eq!(found, *without_time, "{was:?} {edits}");
    }
}

/// GitHub's schema allows that. Nobody can tell then whether somebody else was faster.
#[tokio::test(start_paused = true)]
async fn without_the_number_of_versions_a_change_still_arrives() {
    let some = |count: u32| json!({"totalCount": count});
    for (before, after, expected) in [
        // One of these two was there from the start.
        (Value::Null, some(2), Made::Done),
        (Value::Null, some(3), Made::DoneOver),
        (
            json!({"totalCount": 0, "nodes": []}),
            Value::Null,
            Made::DoneOver,
        ),
    ] {
        let read = There::new(&whole(OLD)).with("userContentEdits", before.clone());
        let read = about(&read.lock().pr);
        let changed = json!({"body": whole(NEW), "userContentEdits": after});
        let changed = Reply::graph(&json!({"updatePullRequest": {"pullRequest": changed}}), &[]);
        let data = Data::default().query("Description", read);
        let (_fake, client) = github(data.query("Describe", changed)).await;

        let made = send(&client, &describe(Some(OLD))).await;

        assert_eq!(made, Ok(expected), "{before} {after}");
    }
    let there = There::new(&whole(NEW)).with("userContentEdits", Value::Null);
    let deed = describe(Some(OLD));
    let with_time = found(there.data(), &deed, None).await;
    assert_eq!(with_time, Found::Made(Made::DoneOver));
    let without_time = found_without_time(there.data(), &deed).await;
    assert_eq!(without_time, Found::Made(Made::Done));
}

/// The log forgets the text, and such a deed must not empty our part.
#[tokio::test(start_paused = true)]
async fn an_empty_part_is_never_sent() {
    for (body, was) in [
        (whole(OLD), Some(OLD)),
        (whole(""), Some("")),
        (String::new(), None),
    ] {
        let there = There::new(&body);
        let (fake, client) = there.github().await;

        let made = send(&client, &describe(was).without_text()).await;

        assert_eq!(made, Err(Failed::Refused(EMPTY.into())));
        assert!(fake.seen().iter().all(|seen| seen.url.path() != "/graphql"));
    }
}

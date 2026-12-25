//! Which pull request is read in full, and when.

use super::*;

fn on_screen(number: u32) -> GitHubAsk {
    GitHubAsk {
        on_screen: Some(ItemRef::Pr(id(PAY, number))),
        ..next()
    }
}

fn numbered(number: u32) -> Value {
    let mut pr = fine();
    let usual = node(number);
    for field in ["number", "url", "headRefName"] {
        pr[field] = usual[field].clone();
    }
    pr
}

#[tokio::test(start_paused = true)]
async fn one_that_stays_the_same_is_read_in_full_once() {
    let world = world(fine()).await;
    for ask in [whole(), next(), next()] {
        let pr = only(world.fetch(&ask).await);
        assert!(is_clean(&pr), "{:?}", pr.clean);
        after(65).await;
    }
    assert_eq!(world.asked("WholePr").len(), 1);
}

#[tokio::test(start_paused = true)]
async fn whatever_changes_makes_it_come_again() {
    for (path, value) in [
        ("/headRefOid", json!("b2")),
        ("/baseRefName", json!("next")),
        ("/isDraft", json!(true)),
        ("/updatedAt", json!("2026-12-23T11:00:00Z")),
        (
            "/reviewThreads",
            json!({"totalCount": 1, "nodes": [{"isResolved": false}]}),
        ),
    ] {
        let world = world(fine()).await;
        world.fetch(&whole()).await;
        let mut pr = fine();
        *pr.pointer_mut(path).expect("a field") = value;
        world.put(PAY, pr);
        after(65).await;
        world.fetch(&next()).await;
        assert_eq!(world.asked("WholePr").len(), 2, "{path}");
    }
}

/// While checks run, the list tells enough about them.
#[tokio::test(start_paused = true)]
async fn it_waits_until_all_checks_are_finished() {
    let running = || run("Test", "IN_PROGRESS", None);
    let world = world(with_checks(&[run("Lint", "QUEUED", None), running()])).await;
    world.fetch(&whole()).await;
    for (checks, count) in [
        (vec![running(), running()], 1),
        (vec![check("Lint", "SUCCESS"), running()], 1),
        (vec![check("Lint", "SUCCESS"), check("Test", "SUCCESS")], 2),
    ] {
        world.put(PAY, with_checks(&checks));
        after(65).await;
        let pr = only(world.fetch(&next()).await);
        assert_eq!(world.asked("WholePr").len(), count);
        assert_eq!(is_clean(&pr), count == 2);
    }
}

/// The checks of a new commit take a moment to appear.
#[tokio::test(start_paused = true)]
async fn a_new_commit_is_not_clean_for_a_minute() {
    let new = || {
        let mut pr = fine();
        pr["updatedAt"] = json!(Timestamp::now().to_string());
        pr
    };
    let pushed = new();
    let world = world(pushed.clone()).await;
    let first = only(world.fetch(&whole()).await);
    assert_eq!(unproven(&first), [Gap::NotReadYet]);

    after(20).await;
    let second = only(world.fetch(&on_screen(7)).await);
    assert_eq!(unproven(&second), [Gap::NotReadYet]);

    // What began only after the first look has to show now.
    let mut late = with_checks(&[check("Test", "SUCCESS")]);
    late["updatedAt"] = pushed["updatedAt"].clone();
    late["whole"]["suites"] = json!([suite("Slow", "QUEUED", None)]);
    world.put(PAY, late);
    after(65).await;
    let third = only(world.fetch(&next()).await);
    assert_eq!(unproven(&third), [Gap::StillRunning("Slow".into())]);

    world.put(PAY, pushed);
    after(130).await;
    let last = only(world.fetch(&on_screen(7)).await);
    assert!(is_clean(&last), "{:?}", last.clean);
}

/// These start workflows as well, and their checks take a moment too.
#[tokio::test(start_paused = true)]
async fn one_that_is_ready_or_has_a_new_target_is_not_clean_for_a_minute() {
    for (field, before) in [("isDraft", json!(true)), ("baseRefName", json!("next"))] {
        let mut old = fine();
        old[field] = before;
        let world = world(old).await;
        let rules = "/repos/shop/pay/rules/branches/next";
        world.fake.edit(|github| github.put(rules, json!([])));
        assert!(is_clean(&only(world.fetch(&whole()).await)), "{field}");
        after(65).await;
        let mut new = fine();
        new["updatedAt"] = json!(Timestamp::now().to_string());
        world.put(PAY, new);

        let early = only(world.fetch(&next()).await);
        assert_eq!(unproven(&early), [Gap::NotReadYet], "{field}");

        after(65).await;
        let later = only(world.fetch(&next()).await);
        assert!(is_clean(&later), "{field}: {:?}", later.clean);
    }
}

/// Its last job shows as finished in the list, and nothing in the list changes when
/// the run itself ends.
#[tokio::test(start_paused = true)]
async fn a_run_that_ends_after_its_last_job_is_looked_at_again() {
    let at = |status, conclusion| {
        let mut pr = fine();
        pr["whole"]["suites"] = json!([suite("CI", status, conclusion)]);
        pr
    };
    let world = world(at("IN_PROGRESS", None)).await;
    let first = only(world.fetch(&whole()).await);
    assert_eq!(unproven(&first), [Gap::StillRunning("CI".into())]);

    world.put(PAY, at("COMPLETED", Some("SUCCESS")));
    after(65).await;
    let second = only(world.fetch(&next()).await);

    assert!(is_clean(&second), "{:?}", second.clean);
}

#[tokio::test(start_paused = true)]
async fn a_run_that_never_ends_is_looked_at_less_and_less() {
    let mut pr = fine();
    pr["whole"]["suites"] = json!([suite("CI", "IN_PROGRESS", None)]);
    let world = world(pr).await;
    world.fetch(&whole()).await;
    for _ in 0..60 {
        after(60).await;
        world.fetch(&next()).await;
    }
    let read = world.in_full().len();
    assert!((5..=8).contains(&read), "{read} times in an hour");
}

/// Only a few are read at a time, and repeated tries must not take all of them.
#[tokio::test(start_paused = true)]
async fn those_that_nobody_has_read_come_before_another_try() {
    let world = World::new(&[PAY], &[]).await;
    let mut old = numbered(1);
    old["updatedAt"] = json!("2026-12-23T09:00:00Z");
    world.put(PAY, old);
    for number in 2..=100 {
        let mut pr = numbered(number);
        pr["whole"]["suites"] = json!([suite("CI", "IN_PROGRESS", None)]);
        world.put(PAY, pr);
    }
    world.fetch(&whole()).await;
    // Eight in each round, so all of them had their turn after 13.
    for _ in 0..13 {
        after(20).await;
        world.fetch(&next()).await;
    }
    let mut read = world.in_full();
    read.sort_unstable();
    read.dedup();
    assert_eq!(read.len(), 100);
}

/// The list still has the old commit, which nobody should merge any more.
#[tokio::test(start_paused = true)]
async fn a_push_between_two_pages_makes_a_clean_one_doubtful() {
    let world = world(many("COMPLETED", Some("SUCCESS"))).await;
    assert!(is_clean(&only(world.fetch(&whole()).await)));
    world.edit(|shop| shop.pushes_after_a_page = true);
    after(65).await;

    let pushed = only(world.fetch(&on_screen(7)).await);
    assert_eq!(unproven(&pushed), [Gap::NotReadYet]);

    world.edit(|shop| shop.pushes_after_a_page = false);
    after(65).await;
    let read = only(world.fetch(&on_screen(7)).await);
    assert!(is_clean(&read), "{:?}", read.clean);
}

/// GitHub only starts to work it out once somebody asks.
#[tokio::test(start_paused = true)]
async fn unknown_is_asked_again() {
    let mut unknown = fine();
    unknown["mergeable"] = json!("UNKNOWN");
    unknown["mergeStateStatus"] = json!("UNKNOWN");
    let world = world(unknown).await;
    let first = only(world.fetch(&whole()).await);
    assert_eq!(unproven(&first), [Gap::MergeStatePending]);
    assert_eq!(
        first.merge,
        MergeState::Unknown(vec![Gap::MergeStatePending])
    );

    world.put(PAY, fine());
    after(20).await;
    let second = only(world.fetch(&next()).await);
    assert_eq!(second.merge, MergeState::Ready);
    assert!(is_clean(&second), "{:?}", second.clean);

    after(20).await;
    assert_eq!(world.fetch(&next()).await.data, None, "it is known now");
}

/// Sometimes GitHub never finds out.
#[tokio::test(start_paused = true)]
async fn what_stays_unknown_is_not_asked_for_all_the_time() {
    let mut unknown = fine();
    unknown["mergeable"] = json!("UNKNOWN");
    let world = world(unknown).await;
    world.fetch(&whole()).await;
    for _ in 0..30 {
        after(20).await;
        world.fetch(&next()).await;
    }
    let asked = world.asked("OnePr").len();
    assert!((3..=6).contains(&asked), "{asked}");
}

#[tokio::test(start_paused = true)]
async fn the_one_on_the_screen_comes_first_and_stays_fresh() {
    let world = World::new(&[PAY], &[]).await;
    for number in 1..=30 {
        world.put(PAY, numbered(number));
    }
    let ask = GitHubAsk {
        whole: true,
        ..on_screen(17)
    };
    let fetched = world.fetch(&ask).await;
    assert_eq!(world.in_full()[0], 17);
    let is_done = |pr: &&Pr| is_clean(pr);
    let prs = fetched.data.expect("data").prs;
    let count = prs.iter().filter(is_done).count();
    assert!((2..30).contains(&count), "the others take turns: {count}");

    for _ in 0..6 {
        after(20).await;
        world.fetch(&on_screen(17)).await;
    }
    let all = world.in_full();
    let of_screen = all.iter().filter(|number| **number == 17).count();
    assert_eq!(of_screen, 3, "once a minute: {all:?}");
    let mut others = all.clone();
    others.sort_unstable();
    others.dedup();
    assert_eq!(others.len(), 30, "all of them had their turn");
}

/// It costs more than the list, so those that wait for the user come first.
#[tokio::test(start_paused = true)]
async fn those_of_the_user_come_first() {
    let world = World::new(&[PAY], &[]).await;
    let alex = person(101, "alex");
    let mut own = numbered(1);
    own["author"] = alex.clone();
    world.put(PAY, own);
    let mut asked = numbered(2);
    asked["reviewRequests"] = json!({"totalCount": 1, "nodes": [
        {"asCodeOwner": false, "requestedReviewer": alex},
    ]});
    world.put(PAY, asked);
    for number in 3..=30 {
        world.put(PAY, numbered(number));
    }

    world.fetch(&whole()).await;

    let mut first = world.in_full()[..2].to_vec();
    first.sort_unstable();
    assert_eq!(first, [1, 2]);
}

#[tokio::test(start_paused = true)]
async fn one_that_can_not_be_read_in_full_is_told_and_tried_again() {
    let world = world(fine()).await;
    world.gives_only_lists();

    let fetched = world.fetch(&whole()).await;

    let problem = "shop/pay#7: Its reviews and checks couldn't be read. \
                   GitHub has a problem (error 500).";
    assert_eq!(fetched.problems, [problem]);
    let failed = Gap::SourceFailed("all of the pull request".into());
    let pr = only(fetched);
    assert_eq!(unproven(&pr)[..2], [Gap::NotReadYet, failed]);
    let asked = world.asked("WholePr").len();

    after(20).await;
    assert_eq!(world.fetch(&next()).await.problems, [problem]);
    assert_eq!(world.asked("WholePr").len(), asked, "not so soon");

    world.edit(|shop| shop.whole = None);
    after(45).await;
    let fetched = world.fetch(&next()).await;
    assert_eq!(fetched.problems, [""; 0]);
    assert!(is_clean(&only(fetched)));
}

/// Nothing about it matters any more.
#[tokio::test(start_paused = true)]
async fn one_that_has_ended_is_not_read_in_full() {
    let world = World::new(&[PAY], &[]).await;
    world.put(PAY, merged(7));
    let ask = GitHubAsk {
        changed: vec![id(PAY, 7)],
        ..next()
    };
    world.fetch(&ask).await;
    assert_eq!(world.asked("WholePr").len(), 0);
}

#[tokio::test(start_paused = true)]
async fn only_what_the_user_looks_at_is_read_once_little_is_left() {
    let world = World::new(&[PAY], &[]).await;
    for number in 1..=20 {
        world.put(PAY, numbered(number));
    }
    let list = world.edit(|shop| shop.list(&json!({"owner": "shop", "name": "pay", "first": 10})));
    world.fetch(&whole()).await;
    world.breaks(PAY, list.left("graphql", 100, 2_800));
    after(65).await;
    world.fetch(&next()).await;
    let seen = world.in_full().len();
    after(20).await;

    world.fetch(&on_screen(20)).await;

    let later = world.in_full()[seen..].to_vec();
    assert_eq!(later, [20]);
}

impl World {
    /// The numbers of the pull requests that were read in full, in that order.
    fn in_full(&self) -> Vec<u64> {
        let seen = self.fake.seen().into_iter();
        let seen = seen.filter(|seen| seen.url.path() == "/graphql");
        let seen = seen.filter(|seen| seen.operation().as_deref() == Some("WholePr"));
        let number = |seen: Seen| seen.json()["variables"]["number"].as_u64();
        seen.filter_map(number).collect()
    }
}

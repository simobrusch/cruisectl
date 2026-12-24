//! Without a colleague and without lost answers, everything ends as asked, and
//! Jira never finds a story elsewhere than the engine says.

use super::expected::names;
use super::*;

/// Mostly in one list, and often to its end or its first places.
fn crowded(random: &mut Random, t: &Setup) -> Action {
    let now = t.now();
    let list = t.ranked(Some(42));
    match random.below(8) {
        0 | 1 if !list.is_empty() => rank(&random.pick(&list), None),
        2 | 3 if list.len() > 1 => {
            let place = random.index_below(list.len().min(4));
            let mut others = list.clone();
            others.remove(place);
            let before = random.pick(&others);
            rank(&list[place], Some(&before))
        }
        4 => set_sprint(&[&random.pick(&now.stories).key.0], Some(42)),
        5 => t.latest_undo(),
        _ => random.action(&now.stories, &now.pending),
    }
}

async fn play_alone(round: u64) -> usize {
    let mut random = Random(SEED ^ (round + 77).wrapping_mul(0x9e37_79b9_7f4a_7c15));
    let t = synced_engine().await;
    let (mut tasks, mut syncs) = (Vec::new(), Vec::new());
    for _ in 0..TICKS {
        t.fake.on_fetch(random.reply());
        t.fake.on_change(random.reply());
        if random.below(6) == 0 {
            syncs.push(t.start_sync().await);
        } else {
            let action = crowded(&mut random, &t);
            tasks.push((action.clone(), t.start(action).await));
        }
        wait_ms(random.below(250)).await;
    }
    let mut outcomes = Vec::new();
    for (action, task) in tasks {
        outcomes.push((action, task.await.expect("act")));
    }
    // These stayed in their list, so a rank in the other one can't work.
    let answers = t.fake.got().into_iter().filter_map(|(_, answer)| answer);
    let refused: Vec<String> = answers.filter_map(Result::ok).flatten().collect();
    for (action, outcome) in outcomes {
        let outcome = format!("{outcome:?}");
        let was_refused = names(&action).iter().any(|name| refused.contains(name));
        let mut blames = vec!["omeone else", "meantime"];
        if !was_refused {
            blames.push("another list");
        }
        let is_blamed = blames.iter().any(|text| outcome.contains(text));
        assert!(!is_blamed, "round {round}: {action:?}: {outcome}");
    }
    for sync in syncs {
        sync.await.expect("sync");
    }
    let misplaced = t.fake.misplaced();
    assert!(misplaced.is_empty(), "round {round}: {misplaced:?}");
    t.engine.sync().await;
    assert_like_jira(&t, &format!("round {round}")).await;
    let sent = t.fake.sent();
    let to_end = |call: &&Call| {
        let Call::Rank(change) = call else {
            return false;
        };
        matches!(change.place, Place::After(_))
    };
    sent.iter().filter(to_end).count()
}

#[tokio::test(start_paused = true)]
async fn our_own_changes_never_get_in_each_others_way() {
    let mut to_end = 0;
    for round in 0..rounds() {
        to_end += play_alone(round).await;
    }
    let rounds = usize::try_from(rounds()).expect("not that many rounds");
    assert!(to_end > 2 * rounds, "only {to_end} ranks to the end");
}

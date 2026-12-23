//! Many random changes, while Jira's lists lag behind, fall back, and come in
//! pages that know different things.

mod judge;
mod world;

use fastrand::Rng;

use self::world::{LISTS, World, in_list, moment, story};
use super::*;
use crate::domain::Spot;

const RUNS: u64 = 20_000;

fn keys(order: &str) -> Vec<StoryKey> {
    order.split(' ').map(|key| StoryKey(key.into())).collect()
}

fn listed(sprint: Option<u64>, order: &str) -> Vec<Story> {
    let stories = (0..).zip(keys(order));
    stories
        .map(|(rank, key)| story(&key, sprint, rank))
        .collect()
}

fn after(seconds: u64) -> Moment {
    moment(Duration::from_secs(seconds))
}

/// Puts story 6 into a list that had this order.
fn put_6(sprint: Option<u64>, place: Place, before: &str) -> Reordered {
    Reordered {
        sprint,
        keys: keys("6"),
        place: Some(place),
        before: keys(before),
    }
}

/// The old list has fewer stories than the one that showed our change.
#[test]
fn a_list_can_fall_back_to_before_a_new_story() {
    let own = Own::default();
    let shown = |order: &str, at: u64| {
        let shown = own.arrange(listed(None, order), after(at));
        let keys: Vec<String> = ranked(&shown, None).into_iter().map(|key| key.0).collect();
        keys.join(" ")
    };
    let change = put_6(None, Place::Before(StoryKey("4".into())), "4 5 6 7");
    own.note_order(&keys("6"), change, after(0));

    assert_eq!(shown("4 5 6 7", 1), "6 4 5 7");
    for (order, at) in [("6 4 5 7", 2), ("6 20 4 5 7", 3), ("4 5 6 7", 4)] {
        assert_eq!(shown(order, at), order);
    }
}

/// We take a story out of a list and bring it back, to the end. Its first place
/// can be a lag, unless a list has shown that it was away.
#[test]
fn a_place_from_before_a_known_change_explains_nothing() {
    for (is_known, explained) in [(false, Explained::Yes), (true, Explained::Unsure)] {
        let (own, moved) = (Own::default(), keys("6"));
        let old = listed(None, "4 5 6 7");
        own.note_left(&moved[0], &old, after(0));
        let there = put_6(Some(2), Place::After(StoryKey("3".into())), "3");
        own.note_order(&moved, there, after(0));
        if is_known {
            own.arrange(listed(Some(2), "3 6"), after(1));
        }
        let back = put_6(None, Place::After(StoryKey("7".into())), "4 5 7");
        own.note_order(&moved, back, after(2));

        let expected = Spot::of(&listed(None, "4 5 7 6"), &moved[0]).expect("a spot");
        let found = own.explain(&moved[0], &expected, &old, after(3));

        assert_eq!(found, explained);
    }
}

/// Both neighbors of a place can be ours. If only one of them is still there,
/// it may have come along with the story.
#[test]
fn a_neighbor_that_we_moved_explains_nothing() {
    let (own, three) = (Own::default(), keys("3"));
    let to_the_end = Reordered {
        sprint: Some(2),
        keys: three.clone(),
        place: Some(Place::After(StoryKey("10".into()))),
        before: keys("3 9 10"),
    };
    own.note_order(&three, to_the_end, after(0));
    let behind = put_6(Some(2), Place::After(StoryKey("3".into())), "9 10 3");
    own.note_order(&keys("6"), behind, after(1));

    let expected = Spot::of(&listed(Some(2), "9 10 3 6"), &three[0]).expect("a spot");
    for (seen, explained) in [
        ("9 10 3 6", Explained::Yes),
        ("9 3 6 10", Explained::Unsure),
    ] {
        let found = own.explain(&three[0], &expected, &listed(Some(2), seen), after(2));
        assert_eq!(found, explained, "{seen}");
    }
}

/// Story 7 marks the place of 6, and we take it away. If the list still has it,
/// that is a lag, or Jira never took it. Then 6 has to be on its side of it, also
/// if the list had them the other way round when we took it away.
#[test]
fn a_neighbor_that_we_took_away_has_to_be_where_it_was() {
    for left in ["4 5 7 6", "4 5 6 7"] {
        let own = Own::default();
        let behind = put_6(None, Place::After(StoryKey("7".into())), "4 6 5 7");
        own.note_order(&keys("6"), behind, after(0));
        own.note_left(&keys("7")[0], &listed(None, left), after(1));
        let away = Reordered {
            sprint: Some(2),
            keys: keys("7"),
            place: Some(Place::After(StoryKey("3".into()))),
            before: keys("3"),
        };
        own.note_order(&keys("7"), away, after(1));

        let six = &keys("6")[0];
        let expected = Spot::of(&listed(None, "4 5 7 6"), six).expect("a spot");
        for (seen, explained) in [
            ("4 5 6", Explained::Yes),
            ("4 20 5 7 6", Explained::Yes),
            ("4 5 6 7", Explained::Unsure),
        ] {
            let found = own.explain(six, &expected, &listed(None, seen), after(2));
            assert_eq!(found, explained, "{seen}, {left}");
        }
    }
}

/// The first change is known at once. Only then, the place beside it says that
/// the second one is, too.
#[test]
fn a_list_can_confirm_one_change_through_another() {
    let own = Own::default();
    for (moved, last, before) in [("8", "9", "8 4 7 9"), ("4", "8", "4 7 9 8")] {
        let change = Reordered {
            sprint: None,
            keys: keys(moved),
            place: Some(Place::After(StoryKey(last.into()))),
            before: keys(before),
        };
        own.note_order(&keys(moved), change, after(0));
    }
    own.arrange_read(listed(None, "7 9 8 4 20"), &[], after(1));

    let four = StoryKey("4".into());
    let expected = Spot::of(&listed(None, "7 9 8 4 20"), &four).expect("a spot");
    let now = listed(None, "4 7 9 8 20");
    assert_eq!(own.explain(&four, &expected, &now, after(2)), Explained::No);
}

/// Whatever Jira sends, a story twice or one that nobody knows.
#[test]
fn nothing_panics_and_no_story_gets_lost() {
    problems(RUNS, |seed| {
        let mut random = Rng::with_seed(seed);
        let mut some = |most: usize| -> Vec<StoryKey> {
            let count = random.usize(..=most);
            let key = |_| StoryKey(random.usize(..6).to_string());
            (0..count).map(key).collect()
        };
        let mut lists: Vec<Vec<StoryKey>> = (0..60).map(|_| some(7)).collect();
        let own = Own::default();
        let mut now = Duration::ZERO;
        while lists.len() >= 3 {
            now += Duration::from_secs(random.u64(..20));
            let list = LISTS[random.usize(..LISTS.len())];
            let (seen, before, keys) = (lists.pop(), lists.pop(), lists.pop());
            let seen: Vec<Story> = (0..)
                .zip(seen.iter().flatten())
                .map(|(rank, key)| story(key, list, rank))
                .collect();
            let shown = own.arrange(seen.clone(), moment(now));
            let sorted = |stories: &[Story]| {
                let mut keys = ranked(stories, list);
                keys.sort();
                keys
            };
            if sorted(&shown) != sorted(&seen) {
                return Err(format!("{seen:?} became {shown:?}"));
            }
            let keys = keys.unwrap_or_default();
            for key in &keys {
                own.explain(key, &Spot::default(), &seen, moment(now));
                own.note_left(key, &seen, moment(now));
            }
            let place = keys.first().cloned();
            let place = place.map(if random.bool() {
                Place::After
            } else {
                Place::Before
            });
            let change = Reordered {
                sprint: list,
                keys: keys.clone(),
                place,
                before: before.unwrap_or_default(),
            };
            own.note_order(&keys, change, moment(now));
        }
        Ok(())
    });
}

/// The first change shows at once. After several, the board can be wrong for a
/// moment, but it's right soon after Jira's lists are.
#[test]
fn our_own_changes_show_until_a_list_knows_them() {
    problems(2_000, |seed| {
        let mut world = World::new(seed, false);
        for step in 0..12 {
            world.time_goes_on();
            match world.random.usize(..3) {
                0 => world.rank()?,
                1 => world.plan(),
                _ => world.sync(),
            }
            let is_first = world.events.iter().filter(|x| x.is_ours).count() == 1;
            let is_new = world
                .events
                .last()
                .is_some_and(|x| world.now.saturating_sub(x.at) < SHOWN);
            let is_known = world.shown + 1 == world.orders.len() && !is_new;
            world.sync();
            for list in LISTS {
                let (mut shown, mut truth) = (world.shown(list), in_list(world.truth(), list));
                // Which stories are in it is another question.
                shown.retain(|key| truth.contains(key));
                truth.retain(|key| shown.contains(key));
                if shown != truth && (is_known || (is_first && is_new)) {
                    return Err(format!("step {step}: {shown:?} not {truth:?}"));
                }
            }
        }
        Ok(())
    });
}

fn problems(runs: u64, mut run: impl FnMut(u64) -> Result<(), String>) {
    let mut problems = Vec::new();
    for seed in 0..runs {
        if let Err(problem) = run(seed) {
            problems.push(format!("{seed}, {problem}"));
        }
    }
    let some: Vec<_> = problems.iter().take(5).collect();
    let count = problems.len();
    assert!(problems.is_empty(), "{count} runs, such as {some:#?}");
}

#[test]
fn a_colleagues_change_is_never_overwritten_without_a_word() {
    problems(RUNS, |seed| {
        let mut world = World::new(seed, true);
        for step in 0..14 {
            world.time_goes_on();
            match world.random.usize(..8) {
                0..2 => {
                    let done = world.rank();
                    done.map_err(|problem| format!("step {step}: {problem}"))?;
                }
                2 => world.plan(),
                3..5 => world.sync(),
                _ => world.colleague(),
            }
        }
        Ok(())
    });
}

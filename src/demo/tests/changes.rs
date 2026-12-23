//! Tests of the changes the demo takes and refuses.

use super::{jira, key, now, numbered, ranked};
use crate::demo::ports;
use crate::domain::samples::status;
use crate::domain::{FieldAnswer, IssueId, Spot, Status};
use crate::ports::{Moving, Place, PortError, Ports, RankMove, Refusal, SprintMove, StatusMove};

async fn status_of(ports: &Ports, name: &str) -> String {
    let stories = jira(ports).await.stories;
    let story = stories.into_iter().find(|story| story.key == key(name));
    story.expect("story exists").status.name
}

fn refused<T>(text: &str) -> Result<T, PortError> {
    Err(PortError::Refused(text.into()))
}

fn issue(name: &str) -> IssueId {
    IssueId(name.replace("PAY-", "10"))
}

fn to_status(name: &str, from: &str, to: &str) -> StatusMove {
    StatusMove {
        id: issue(name),
        key: key(name),
        expected: status(from).id,
        to: vec![status(to).id],
        via: None,
        fields: Vec::new(),
    }
}

async fn move_story(ports: &Ports, name: &str, from: &str, to: &str) -> Result<Status, PortError> {
    ports.jira.move_story(&to_status(name, from, to)).await
}

async fn rank(ports: &Ports, name: &str, place: Place) -> Result<(), PortError> {
    let expected = Spot::of(&jira(ports).await.stories, &key(name));
    rank_from(ports, name, place, expected.unwrap_or_default()).await
}

async fn rank_from(
    ports: &Ports,
    name: &str,
    place: Place,
    expected: Spot,
) -> Result<(), PortError> {
    let change = RankMove {
        id: issue(name),
        key: key(name),
        place,
        expected,
    };
    ports.jira.rank(&change).await
}

fn before(name: &str) -> Place {
    Place::Before(key(name))
}

fn after(name: &str) -> Place {
    Place::After(key(name))
}

async fn set_sprint(
    ports: &Ports,
    names: &[&str],
    to: Option<u64>,
) -> Result<Vec<Refusal>, PortError> {
    let known = jira(ports).await.stories;
    let sprint = |name: &str| known.iter().find(|x| x.key == key(name))?.sprint;
    let moving = |name: &&str| Moving {
        id: issue(name),
        key: key(name),
        expected: sprint(name),
    };
    let stories = names.iter().map(moving).collect();
    let set = ports.jira.set_sprint(&SprintMove { stories, to }).await;
    set.map_err(|failed| failed.error)
}

#[tokio::test]
async fn moving_changes_the_next_fetch() {
    let ports = ports(now());

    let moved = move_story(&ports, "PAY-155", "To Do", "In Progress").await;

    assert_eq!(moved, Ok(status("In Progress")));
    assert_eq!(status_of(&ports, "PAY-155").await, "In Progress");
}

#[tokio::test]
async fn moving_with_a_wrong_from_is_refused() {
    let ports = ports(now());

    let moved = move_story(&ports, "PAY-155", "In Review", "Done").await;

    assert_eq!(
        moved,
        Err(PortError::Changed {
            now: "To Do".into()
        })
    );
    assert_eq!(status_of(&ports, "PAY-155").await, "To Do");
}

#[tokio::test]
async fn the_first_status_of_a_column_is_taken_unless_the_story_has_another() {
    let ports = ports(now());
    let to_done = |name, from| StatusMove {
        to: ["Done", "Released"].map(|name| status(name).id).into(),
        ..to_status(name, from, "Done")
    };

    let moved = ports.jira.move_story(&to_done("PAY-155", "To Do")).await;
    let stayed = ports.jira.move_story(&to_done("PAY-130", "Released")).await;

    assert_eq!(moved, Ok(status("Done")));
    assert_eq!(stayed, Ok(status("Released")));
    assert_eq!(status_of(&ports, "PAY-130").await, "Released");
}

#[tokio::test]
async fn pay_133_cannot_go_to_done() {
    let ports = ports(now());

    let moved = move_story(&ports, "PAY-133", "In Review", "Done").await;

    assert_eq!(moved, refused("PAY-133 needs one more approval first."));
    assert_eq!(status_of(&ports, "PAY-133").await, "In Review");
}

#[tokio::test]
async fn pay_148_needs_a_resolution_to_be_done() {
    let ports = ports(now());
    let answered = |value: &str| StatusMove {
        fields: vec![FieldAnswer {
            id: "resolution".into(),
            value: value.into(),
        }],
        ..to_status("PAY-148", "In Progress", "Done")
    };

    let asked = move_story(&ports, "PAY-148", "In Progress", "Done").await;

    let Err(PortError::NeedsFields(fields)) = asked else {
        panic!("{asked:?}")
    };
    let names: Vec<&str> = fields[0].options.iter().map(|x| x.label.as_str()).collect();
    assert_eq!(names, ["Fixed", "Cannot reproduce"]);
    let wrong = ports.jira.move_story(&answered("9")).await;
    assert!(matches!(wrong, Err(PortError::NeedsFields(_))));
    assert_eq!(status_of(&ports, "PAY-148").await, "In Progress");

    let value = &fields[0].options[0].via;
    let moved = ports.jira.move_story(&answered(value)).await;
    assert_eq!(moved, Ok(status("Done")));
}

#[tokio::test]
async fn pay_139_has_two_ways_to_be_done() {
    let ports = ports(now());
    let through = |via: &str, fields: Vec<FieldAnswer>| StatusMove {
        via: Some(via.into()),
        fields,
        ..to_status("PAY-139", "In Review", "Done")
    };

    let asked = move_story(&ports, "PAY-139", "In Review", "Done").await;

    let Err(PortError::Choose(ways)) = asked else {
        panic!("{asked:?}")
    };
    let names: Vec<&str> = ways.iter().map(|way| way.label.as_str()).collect();
    assert_eq!(names, ["Approve", "Approve without a second review"]);
    let unknown = ports.jira.move_story(&through("9", Vec::new())).await;
    assert!(matches!(unknown, Err(PortError::Choose(_))), "{unknown:?}");

    let short = &ways[1].via;
    let asked = ports.jira.move_story(&through(short, Vec::new())).await;
    let Err(PortError::NeedsFields(fields)) = asked else {
        panic!("{asked:?}")
    };
    assert_eq!(fields[0].name, "Reason");
    assert!(fields[0].options.is_empty(), "any text will do");
    let reason = FieldAnswer {
        id: fields[0].id.clone(),
        value: "Only names changed.".into(),
    };
    let moved = ports.jira.move_story(&through(short, vec![reason])).await;
    assert_eq!(moved, Ok(status("Done")));
}

#[tokio::test]
async fn moving_to_an_unknown_place_is_refused() {
    let ports = ports(now());

    let story = move_story(&ports, "PAY-999", "To Do", "Done").await;
    let status = move_story(&ports, "PAY-155", "To Do", "Later").await;

    assert_eq!(story, refused("PAY-999 doesn't exist."));
    assert_eq!(status, refused("There is no status later."));
}

#[tokio::test]
async fn ranking_reorders_and_renumbers_one_list() {
    let ports = ports(now());

    let first = rank(&ports, "PAY-161", before("PAY-160")).await;

    assert_eq!(first, Ok(()));
    assert_eq!(
        ranked(&ports, None).await,
        numbered(&["PAY-161", "PAY-160"])
    );
    assert_eq!(
        ranked(&ports, Some(43)).await,
        numbered(&["PAY-163", "PAY-164"])
    );
}

#[tokio::test]
async fn ranking_after_the_last_story_puts_the_story_last() {
    let ports = ports(now());

    let last = rank(&ports, "PAY-163", after("PAY-164")).await;
    let unmoved = rank(&ports, "PAY-160", before("PAY-160")).await;

    assert_eq!((last, unmoved), (Ok(()), Ok(())));
    assert_eq!(
        ranked(&ports, Some(43)).await,
        numbered(&["PAY-164", "PAY-163"])
    );
    assert_eq!(
        ranked(&ports, None).await,
        numbered(&["PAY-160", "PAY-161"])
    );
}

#[tokio::test]
async fn ranking_against_the_wrong_story_is_refused() {
    let ports = ports(now());
    let old = jira(&ports).await;

    let unknown = rank(&ports, "PAY-999", after("PAY-161")).await;
    let neighbor = rank(&ports, "PAY-160", before("PAY-998")).await;
    let elsewhere = rank(&ports, "PAY-160", before("PAY-163")).await;

    assert_eq!(unknown, refused("PAY-999 doesn't exist."));
    assert_eq!(neighbor, refused("PAY-998 doesn't exist."));
    assert_eq!(elsewhere, refused("PAY-163 is in another list."));
    assert_eq!(jira(&ports).await, old);
}

#[tokio::test]
async fn setting_the_sprint_appends_the_stories_there() {
    let ports = ports(now());

    let set = set_sprint(&ports, &["PAY-161", "PAY-163"], Some(43)).await;

    assert_eq!(set, Ok(Vec::new()));
    assert_eq!(ranked(&ports, None).await, numbered(&["PAY-160"]));
    assert_eq!(
        ranked(&ports, Some(43)).await,
        numbered(&["PAY-163", "PAY-164", "PAY-161"])
    );
}

#[tokio::test]
async fn setting_an_unknown_sprint_or_story_changes_nothing() {
    let ports = ports(now());
    let old = jira(&ports).await;

    let sprint = set_sprint(&ports, &["PAY-160"], Some(99)).await;
    let story = set_sprint(&ports, &["PAY-160", "PAY-999"], Some(42)).await;

    assert_eq!(sprint, refused("There is no sprint 99."));
    assert_eq!(story, refused("PAY-999 doesn't exist."));
    assert_eq!(jira(&ports).await, old);
}

#[tokio::test]
async fn setting_no_sprint_moves_the_stories_into_the_backlog() {
    let ports = ports(now());

    let set = set_sprint(&ports, &["PAY-155", "PAY-142"], None).await;

    assert_eq!(set, Ok(Vec::new()));
    assert_eq!(
        ranked(&ports, None).await,
        numbered(&["PAY-160", "PAY-161", "PAY-155", "PAY-142"])
    );
    let active = ranked(&ports, Some(42)).await;
    assert!(active.iter().all(|(k, _)| k != "PAY-155" && k != "PAY-142"));
}

/// Someone else moved it there, so it is not ours to take back.
#[tokio::test]
async fn a_target_status_that_was_not_expected_is_a_change() {
    let ports = ports(now());
    let back = to_status("PAY-155", "In Review", "To Do");

    let moved = ports.jira.move_story(&back).await;

    let now = "To Do".into();
    assert_eq!(moved, Err(PortError::Changed { now }));
}

#[tokio::test]
async fn a_rank_needs_one_of_the_expected_neighbors() {
    let ports = ports(now());
    let spot = Spot::of(&jira(&ports).await.stories, &key("PAY-155")).expect("spot");
    let next = Spot {
        previous: Some(key("PAY-999")),
        ..spot.clone()
    };
    let none = Spot {
        next: None,
        ..next.clone()
    };
    let list = Spot {
        sprint: Some(43),
        ..spot
    };
    let to = || before("PAY-151");
    let changed = |now: &str| Err(PortError::Changed { now: now.into() });

    let other_place = rank_from(&ports, "PAY-155", to(), none).await;
    let other_list = rank_from(&ports, "PAY-155", to(), list).await;
    let one_neighbor = rank_from(&ports, "PAY-155", to(), next).await;

    assert_eq!(other_place, changed("another place"));
    assert_eq!(other_list, changed("Sprint 42"));
    assert_eq!(one_neighbor, Ok(()));
}

#[tokio::test]
async fn a_story_from_an_unexpected_sprint_stays_and_the_others_move() {
    let ports = ports(now());
    let moving = |name: &str| Moving {
        id: issue(name),
        key: key(name),
        expected: None,
    };
    let change = SprintMove {
        stories: vec![moving("PAY-155"), moving("PAY-160")],
        to: Some(43),
    };

    let refused = ports.jira.set_sprint(&change).await.expect("some move");

    let why = "It changed in the meantime. It is now in Sprint 42.".into();
    let key = key("PAY-155");
    assert_eq!(refused, [Refusal { key, why }]);
    let list = ranked(&ports, Some(43)).await;
    assert_eq!(list, numbered(&["PAY-163", "PAY-164", "PAY-160"]));
}

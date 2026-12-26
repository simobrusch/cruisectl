//! Changes to the board and when to ask before making them.

use serde::{Deserialize, Serialize};

use super::sprint_name::called;
use super::{ON_BOARD, Snapshot, StatusId, Story, StoryKey};

/// A question names no more stories than these and counts the rest.
const MOST_NAMES: usize = 3;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    /// Puts the story into the column that has this status. Jira may pick
    /// another status of that column.
    MoveStory {
        key: StoryKey,
        to: StatusId,
        /// The way that the user chose, if Jira knows several.
        via: Option<String>,
        /// What the user filled in, if Jira needs more for this move.
        fields: Vec<FieldAnswer>,
    },
    /// Puts the story before another one, or last when `before` is `None`.
    Rank {
        key: StoryKey,
        before: Option<StoryKey>,
    },
    SetSprint {
        keys: Vec<StoryKey>,
        sprint: Option<u64>,
    },
    /// Takes back the change with this number, if it is still the latest one. Jira
    /// may have a question about a move back as well, so it can have the same
    /// answers. For those only the question counts, not the number: after a skip it
    /// is about an older change.
    Undo {
        change: u64,
        via: Option<String>,
        fields: Vec<FieldAnswer>,
    },
    /// Answers the question about an undo: leaves that change as it is and takes
    /// back the one before it.
    SkipUndo,
}

/// The value of a field that a move needs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldAnswer {
    pub id: String,
    pub value: String,
}

/// One of several ways to make a change, or of the values of a field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    /// How the service calls it, to send back as it is.
    pub via: String,
    pub label: String,
}

/// A field that Jira needs for a move.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldAsk {
    pub id: String,
    pub name: String,
    /// The possible values; empty if any text will do.
    pub options: Vec<Choice>,
}

impl Action {
    /// An undo with nothing to choose or to fill in yet.
    pub fn undo(change: u64) -> Self {
        Self::Undo {
            change,
            via: None,
            fields: Vec::new(),
        }
    }

    /// A move with nothing to choose or to fill in yet.
    pub fn move_story(key: StoryKey, to: StatusId) -> Self {
        Self::MoveStory {
            key,
            to,
            via: None,
            fields: Vec::new(),
        }
    }

    /// Whether it is an undo that says how Jira should make it.
    pub fn is_answered_undo(&self) -> bool {
        matches!(self, Self::Undo { via, fields, .. } if via.is_some() || !fields.is_empty())
    }
}

/// The question to ask before the action, or `None` if it needs no answer.
pub fn confirmation(action: &Action, s: &Snapshot) -> Option<String> {
    match action {
        Action::MoveStory { key, .. } => move_question(key, s),
        Action::SetSprint { keys, sprint } => sprint_question(&[(keys, *sprint)], false, s),
        Action::Rank { .. } | Action::Undo { .. } | Action::SkipUndo => None,
    }
}

fn move_question(key: &StoryKey, s: &Snapshot) -> Option<String> {
    let story = s.stories.iter().find(|story| story.key == *key)?;
    others_question(&[story], s)
}

/// The question before stories of other people move.
fn others_question(moving: &[&Story], s: &Snapshot) -> Option<String> {
    let owned = moving.iter().filter_map(|story| {
        let owner = story.assignee.as_ref().filter(|a| a.id != s.me.id)?;
        Some((story.key.0.as_str(), owner.name.as_str()))
    });
    let owned: Vec<_> = owned.collect();
    match owned[..] {
        [] => None,
        [(key, owner)] => Some(format!("{key} is {owner}'s story. Move it anyway?")),
        _ => {
            let keys: Vec<&str> = owned.iter().map(|(key, _)| *key).collect();
            let names = listed_or_counted(&keys);
            Some(format!("{names} are stories of others. Move them anyway?"))
        }
    }
}

/// The question before one change of sprints, if the team sees it. Without
/// sprints, stories go onto the board and off it, which is like any other move.
/// Each step has its stories and their new sprint; an undo can have one for every
/// old place. It names the stories, because a filter may hide them.
pub fn sprint_question(
    steps: &[(&[StoryKey], Option<u64>)],
    is_undo: bool,
    s: &Snapshot,
) -> Option<String> {
    let is_active = |id: Option<u64>| s.sprints.iter().any(|x| x.active && Some(x.id) == id);
    let mut is_public = false;
    let mut all_moving: Vec<&Story> = Vec::new();
    // The stories that really move, and where they go.
    let mut moves: Vec<(Vec<&str>, String)> = Vec::new();
    for (keys, target) in steps {
        let moving = s
            .stories
            .iter()
            .filter(|story| keys.contains(&story.key) && story.sprint != *target);
        let moving: Vec<_> = moving.collect();
        is_public |= moving
            .iter()
            .any(|story| is_active(story.sprint) || is_active(*target));
        all_moving.extend(&moving);
        if !moving.is_empty() {
            let names = moving.iter().map(|story| story.key.0.as_str());
            moves.push((names.collect(), sprint_name(*target, s)));
        }
    }
    if !s.board.has_sprints() {
        return others_question(&all_moving, s);
    }
    let (start, to) = if is_undo {
        ("Undo: move", "back to")
    } else {
        ("Move", "to")
    };
    let what = what_goes_where(&moves, to);
    is_public.then(|| format!("{start} {what}? The whole team sees this."))
}

/// Every story with its place, or with many stories only some of them.
fn what_goes_where(moves: &[(Vec<&str>, String)], to: &str) -> String {
    let names: Vec<&str> = moves.iter().flat_map(|(names, _)| names).copied().collect();
    if names.len() > MOST_NAMES {
        let places: Vec<&str> = moves.iter().map(|(_, place)| place.as_str()).collect();
        return format!("{} {to} {}", listed_or_counted(&names), listed(&places));
    }
    let parts = moves.iter();
    let parts = parts.map(|(names, place)| format!("{} {to} {place}", listed(names)));
    let parts: Vec<String> = parts.collect();
    listed(&parts.iter().map(String::as_str).collect::<Vec<_>>())
}

fn sprint_name(id: Option<u64>, s: &Snapshot) -> String {
    let id = match id {
        None => return "the backlog".into(),
        Some(ON_BOARD) => return "the board".into(),
        Some(id) => id,
    };
    let sprint = s.sprints.iter().find(|sprint| sprint.id == id);
    sprint.map_or("another sprint".into(), |sprint| {
        called(&s.sprints, id, &sprint.name)
    })
}

/// Such as `a, b, c and 2 more`.
fn listed_or_counted(names: &[&str]) -> String {
    if names.len() <= MOST_NAMES {
        return listed(names);
    }
    let more = format!("{} more", names.len() - MOST_NAMES);
    listed(&[&names[..MOST_NAMES], &[more.as_str()]].concat())
}

/// Such as `a, b and c`.
fn listed(texts: &[&str]) -> String {
    match texts {
        [first @ .., last] if !first.is_empty() => format!("{} and {last}", first.join(", ")),
        _ => texts.concat(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::fixtures::*;
    use crate::domain::*;

    const ACTIVE: u64 = 1;
    const FUTURE: u64 = 2;

    fn board() -> Snapshot {
        let sprint = |id, active| Sprint {
            id,
            name: format!("Sprint {id}"),
            goal: String::new(),
            ends: None,
            active,
        };
        let story_in = |name: &str, assignee, sprint| Story {
            assignee,
            sprint,
            ..story(name)
        };
        Snapshot {
            sprints: vec![sprint(ACTIVE, true), sprint(FUTURE, false)],
            stories: vec![
                story_in("PAY-1", Some(alex()), None),
                story_in("PAY-129", Some(lena()), None),
                story_in("PAY-3", None, Some(ACTIVE)),
                story_in("PAY-4", Some(alex()), Some(FUTURE)),
            ],
            ..snapshot()
        }
    }

    fn move_story(name: &str) -> Action {
        Action::move_story(key(name), samples::status("Done").id)
    }

    #[test]
    fn a_question_tells_sprints_with_one_name_apart() {
        let mut s = board();
        for sprint in &mut s.sprints {
            sprint.name = "Same".into();
        }
        let question = confirmation(&set_sprint("PAY-3", Some(FUTURE)), &s);
        let text = "Move PAY-3 to Same (ID 2)? The whole team sees this.";
        assert_eq!(question.as_deref(), Some(text));
    }

    fn set_sprint(name: &str, sprint: Option<u64>) -> Action {
        Action::SetSprint {
            keys: vec![key(name)],
            sprint,
        }
    }

    #[test]
    fn moving_a_colleagues_story_asks_first() {
        let question = confirmation(&move_story("PAY-129"), &board());

        assert_eq!(
            question.as_deref(),
            Some("PAY-129 is Lena's story. Move it anyway?")
        );
    }

    #[test]
    fn moving_my_unassigned_or_unknown_story_does_not_ask() {
        for name in ["PAY-1", "PAY-3", "PAY-999"] {
            assert_eq!(confirmation(&move_story(name), &board()), None, "{name}");
        }
    }

    fn set_sprints(names: &[&str], sprint: Option<u64>) -> Action {
        Action::SetSprint {
            keys: names.iter().map(|name| key(name)).collect(),
            sprint,
        }
    }

    #[test]
    fn a_change_of_the_active_sprint_says_what_goes_where() {
        let cases = [
            (set_sprint("PAY-1", Some(ACTIVE)), "PAY-1 to Sprint 1"),
            (set_sprint("PAY-3", None), "PAY-3 to the backlog"),
            (set_sprint("PAY-3", Some(FUTURE)), "PAY-3 to Sprint 2"),
            (set_sprint("PAY-3", Some(9)), "PAY-3 to another sprint"),
            // PAY-4 is in that sprint already.
            (
                set_sprints(&["PAY-4", "PAY-3"], Some(FUTURE)),
                "PAY-3 to Sprint 2",
            ),
            (
                set_sprints(&["PAY-1", "PAY-129", "PAY-4"], Some(ACTIVE)),
                "PAY-1, PAY-129 and PAY-4 to Sprint 1",
            ),
        ];

        for (action, what) in cases {
            assert_eq!(
                confirmation(&action, &board()),
                Some(format!("Move {what}? The whole team sees this.")),
            );
        }
    }

    /// Five stories in the active sprint.
    fn full_sprint() -> Snapshot {
        let names = ["PAY-10", "PAY-11", "PAY-12", "PAY-13", "PAY-14"];
        let stories = names.map(|name| Story {
            sprint: Some(ACTIVE),
            ..story(name)
        });
        Snapshot {
            stories: stories.to_vec(),
            ..board()
        }
    }

    /// The question for steps with these stories and targets.
    fn asked(steps: &[(&[&str], Option<u64>)], undo: bool) -> Option<String> {
        let keys = steps.iter().map(|(names, sprint)| {
            let keys: Vec<StoryKey> = names.iter().map(|name| key(name)).collect();
            (keys, *sprint)
        });
        let keys: Vec<_> = keys.collect();
        let steps: Vec<_> = keys.iter().map(|(k, to)| (k.as_slice(), *to)).collect();
        sprint_question(&steps, undo, &full_sprint())
    }

    #[test]
    fn of_many_stories_three_are_named_and_the_rest_is_counted() {
        let names: &[&str] = &["PAY-10", "PAY-11", "PAY-12", "PAY-13", "PAY-14"];
        for (undo, question) in [
            (
                false,
                "Move PAY-10, PAY-11, PAY-12 and 2 more to the backlog?",
            ),
            (
                true,
                "Undo: move PAY-10, PAY-11, PAY-12 and 2 more back to the backlog?",
            ),
        ] {
            assert_eq!(
                asked(&[(names, None)], undo),
                Some(format!("{question} The whole team sees this."))
            );
        }
    }

    #[test]
    fn an_undo_names_the_stories_of_all_its_steps() {
        type Steps<'a> = &'a [(&'a [&'a str], Option<u64>)];

        let future = Some(FUTURE);
        let cases: [(Steps, &str); 4] = [
            (&[(&["PAY-10"], None)], "PAY-10 back to the backlog"),
            (
                &[(&["PAY-10"], None), (&["PAY-11"], future)],
                "PAY-10 back to the backlog and PAY-11 back to Sprint 2",
            ),
            (
                &[(&["PAY-10"], None), (&["PAY-11", "PAY-12"], future)],
                "PAY-10 back to the backlog and PAY-11 and PAY-12 back to Sprint 2",
            ),
            (
                &[
                    (&["PAY-10", "PAY-11", "PAY-12"], None),
                    (&["PAY-13"], future),
                ],
                "PAY-10, PAY-11, PAY-12 and 1 more back to the backlog and Sprint 2",
            ),
        ];
        for (steps, what) in cases {
            assert_eq!(
                asked(steps, true),
                Some(format!("Undo: move {what}? The whole team sees this."))
            );
        }
    }

    #[test]
    fn one_step_that_the_team_sees_is_enough_to_ask() {
        // Only the second story is in the active sprint.
        let keys = [key("PAY-1"), key("PAY-3")];
        let steps = [(&keys[..1], Some(FUTURE)), (&keys[1..], None)];

        assert_eq!(
            sprint_question(&steps, true, &board()).as_deref(),
            Some(
                "Undo: move PAY-1 back to Sprint 2 and PAY-3 back to the backlog? \
                 The whole team sees this."
            )
        );
        assert_eq!(sprint_question(&steps[..1], true, &board()), None);
    }

    /// Such a board has no sprint that the team has agreed on.
    #[test]
    fn a_kanban_board_only_asks_about_the_stories_of_others() {
        let s = Snapshot {
            board: BoardKind::ColumnsAndBacklog,
            sprints: Vec::new(),
            stories: vec![
                story("PAY-1"),
                Story {
                    assignee: None,
                    ..story("PAY-2")
                },
                Story {
                    assignee: Some(lena()),
                    ..story("PAY-3")
                },
                Story {
                    assignee: Some(jonas()),
                    ..story("PAY-4")
                },
                Story {
                    assignee: Some(jonas()),
                    sprint: Some(ON_BOARD),
                    ..story("PAY-5")
                },
            ],
            ..snapshot()
        };
        let all = ["PAY-1", "PAY-2", "PAY-3", "PAY-4", "PAY-5"];
        let one = "PAY-3 is Lena's story. Move it anyway?";
        let several = "PAY-3 and PAY-4 are stories of others. Move them anyway?";
        for (names, question) in [
            (&all[..2], None),
            (&all[..3], Some(one)),
            // PAY-5 is on the board already.
            (&all, Some(several)),
        ] {
            let action = set_sprints(names, Some(ON_BOARD));
            assert_eq!(confirmation(&action, &s).as_deref(), question, "{names:?}");
        }
    }

    #[test]
    fn changes_outside_the_active_sprint_do_not_ask() {
        let cases = [
            set_sprint("PAY-1", Some(FUTURE)),
            set_sprint("PAY-4", None),
            set_sprint("PAY-3", Some(ACTIVE)),
            Action::Rank {
                key: key("PAY-129"),
                before: None,
            },
            Action::undo(1),
        ];

        for action in cases {
            assert_eq!(confirmation(&action, &board()), None, "{action:?}");
        }
    }
}

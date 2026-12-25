use std::collections::BTreeMap;

use super::*;
use crate::ui::key::parse_sequence;
use crate::ui::layout::{Arrangement, Direction, Flow};
use crate::ui::{PaneCmd, ScreenId};

/// Presses the keys of a sequence one after the other.
fn type_keys(map: &KeyMap, sequence: &str) -> Press {
    let mut pending = Vec::new();
    let mut result = Press::Nothing;
    for key in parse_sequence(sequence).expect(sequence) {
        result = map.press(&pending, key);
        pending = match &result {
            Press::Wait(keys) => keys.clone(),
            _ => Vec::new(),
        };
    }
    result
}

fn overrides(entries: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
    entries
        .iter()
        .map(|(action, keys)| {
            let keys = keys.iter().map(ToString::to_string).collect();
            (action.to_string(), keys)
        })
        .collect()
}

fn refused(entries: &[(&str, &[&str])]) -> Vec<KeyProblem> {
    KeyMap::with(&overrides(entries)).expect_err("these keys should be refused")
}

fn problems(entries: &[(&str, &[&str])]) -> Vec<String> {
    let problems = refused(entries).into_iter();
    problems.map(|problem| problem.message).collect()
}

#[test]
fn each_problem_names_an_action_from_the_settings() {
    for (entries, action) in [
        (&[("help", &["z"][..]), ("undo", &["help"])][..], "undo"),
        (&[("open", &["z"]), ("undoo", &["y"])], "undoo"),
        // The other action has its default key.
        (&[("comment", &["j"])], "comment"),
        (&[("move_down", &["c"])], "move_down"),
        (&[("back", &[])], "back"),
    ] {
        let actions: Vec<_> = refused(entries).into_iter().map(|p| p.action).collect();
        assert_eq!(actions, [action]);
    }
}

const DEFAULTS: &[(&str, &str, Cmd)] = &[
    ("move_left", "h", Cmd::MoveLeft),
    ("move_left", "left", Cmd::MoveLeft),
    ("move_down", "j", Cmd::MoveDown),
    ("move_down", "down", Cmd::MoveDown),
    ("move_up", "k", Cmd::MoveUp),
    ("move_up", "up", Cmd::MoveUp),
    ("move_right", "l", Cmd::MoveRight),
    ("move_right", "right", Cmd::MoveRight),
    ("top", "g g", Cmd::Top),
    ("top", "home", Cmd::Top),
    ("bottom", "G", Cmd::Bottom),
    ("bottom", "end", Cmd::Bottom),
    ("half_down", "ctrl+d", Cmd::HalfDown),
    ("half_down", "pgdn", Cmd::HalfDown),
    ("half_up", "ctrl+u", Cmd::HalfUp),
    ("half_up", "pgup", Cmd::HalfUp),
    ("open", "enter", Cmd::Open),
    ("back", "esc", Cmd::Back),
    ("command", ":", Cmd::CommandPrompt),
    ("filter", "/", Cmd::Filter),
    ("next_match", "n", Cmd::NextMatch),
    ("previous_match", "N", Cmd::PreviousMatch),
    ("tab_1", "1", Cmd::Tab(1)),
    ("tab_2", "2", Cmd::Tab(2)),
    ("tab_3", "3", Cmd::Tab(3)),
    ("tab_4", "4", Cmd::Tab(4)),
    ("tab_5", "5", Cmd::Tab(5)),
    ("tab_6", "6", Cmd::Tab(6)),
    ("next_tab", "tab", Cmd::NextTab),
    ("previous_tab", "shift+tab", Cmd::PreviousTab),
    ("select", "v", Cmd::Select),
    ("select_lines", "V", Cmd::SelectLines),
    ("card_left", "H", Cmd::CardLeft),
    ("card_right", "L", Cmd::CardRight),
    ("rank_down", "J", Cmd::RankDown),
    ("rank_up", "K", Cmd::RankUp),
    ("pane_left", "ctrl+w h", Cmd::PaneLeft),
    ("pane_down", "ctrl+w j", Cmd::PaneDown),
    ("pane_up", "ctrl+w k", Cmd::PaneUp),
    ("pane_right", "ctrl+w l", Cmd::PaneRight),
    (
        "split_right",
        "ctrl+w v",
        Cmd::Pane(PaneCmd::Split(Flow::Row)),
    ),
    (
        "split_below",
        "ctrl+w s",
        Cmd::Pane(PaneCmd::Split(Flow::Column)),
    ),
    ("close_pane", "ctrl+w q", Cmd::Pane(PaneCmd::Close)),
    ("full_screen", "ctrl+w z", Cmd::Pane(PaneCmd::Zoom)),
    (
        "move_pane_left",
        "ctrl+w H",
        Cmd::Pane(PaneCmd::Move(Direction::Left)),
    ),
    (
        "move_pane_down",
        "ctrl+w J",
        Cmd::Pane(PaneCmd::Move(Direction::Down)),
    ),
    (
        "move_pane_up",
        "ctrl+w K",
        Cmd::Pane(PaneCmd::Move(Direction::Up)),
    ),
    (
        "move_pane_right",
        "ctrl+w L",
        Cmd::Pane(PaneCmd::Move(Direction::Right)),
    ),
    ("swap_panes", "ctrl+w x", Cmd::Pane(PaneCmd::Swap)),
    ("wider", "ctrl+w >", Cmd::Pane(PaneCmd::Grow(Flow::Row))),
    (
        "narrower",
        "ctrl+w <",
        Cmd::Pane(PaneCmd::Shrink(Flow::Row)),
    ),
    ("taller", "ctrl+w +", Cmd::Pane(PaneCmd::Grow(Flow::Column))),
    (
        "shorter",
        "ctrl+w -",
        Cmd::Pane(PaneCmd::Shrink(Flow::Column)),
    ),
    ("equal_panes", "ctrl+w =", Cmd::Pane(PaneCmd::Equal)),
    (
        "columns",
        "ctrl+w 1",
        Cmd::Pane(PaneCmd::Arrange(Arrangement::Columns)),
    ),
    (
        "rows",
        "ctrl+w 2",
        Cmd::Pane(PaneCmd::Arrange(Arrangement::Rows)),
    ),
    (
        "grid",
        "ctrl+w 3",
        Cmd::Pane(PaneCmd::Arrange(Arrangement::Grid)),
    ),
    (
        "one_large",
        "ctrl+w 4",
        Cmd::Pane(PaneCmd::Arrange(Arrangement::Large)),
    ),
    ("new_pane_tab", "ctrl+w t", Cmd::Pane(PaneCmd::NewTab)),
    ("pane_to_tab", "ctrl+w T", Cmd::Pane(PaneCmd::ToNewTab)),
    ("next_pane_tab", "ctrl+w n", Cmd::Pane(PaneCmd::NextTab)),
    (
        "previous_pane_tab",
        "ctrl+w p",
        Cmd::Pane(PaneCmd::PreviousTab),
    ),
    ("choose_pane", "ctrl+w a", Cmd::Pane(PaneCmd::Choose)),
    (
        "type_together",
        "ctrl+w b",
        Cmd::Pane(PaneCmd::TypeTogether),
    ),
    ("next_change", "] c", Cmd::NextChange),
    ("previous_change", "[ c", Cmd::PreviousChange),
    ("help", "?", Cmd::Help),
    ("redraw", "ctrl+l", Cmd::Redraw),
    ("toggle_sprint", "b", Cmd::ToggleSprint),
    ("move_to_sprint", "M", Cmd::ToSprint),
    ("sprints", "B", Cmd::Sprints),
    ("start_agent", "s", Cmd::StartAgent),
    ("approve", "a", Cmd::Approve),
    ("stop", "x", Cmd::Stop),
    ("comment", "c", Cmd::Comment),
    ("answer", "C", Cmd::Answer),
    ("edit_comment", "E", Cmd::EditComment),
    ("log_time", "T", Cmd::LogTime),
    ("edit", "e", Cmd::Edit),
    ("status", "m", Cmd::Status),
    ("rerun", "r", Cmd::Rerun),
    ("take_over", "t", Cmd::TakeOver),
    ("send_to_team", "p", Cmd::SendToTeam),
    ("browser", "o", Cmd::Browser),
    ("reload", "R", Cmd::Reload),
    ("new_story", "w", Cmd::NewStory),
    ("shell", "S", Cmd::Shell),
    ("undo", "u", Cmd::Undo),
    ("type", "i", Cmd::Type),
    ("copy", "y", Cmd::Copy),
    ("story", "g s", Cmd::Story),
];

#[test]
fn every_default_key_gives_its_action() {
    let map = KeyMap::default();
    for (_, sequence, cmd) in DEFAULTS {
        assert_eq!(type_keys(&map, sequence), Press::Run(*cmd), "{sequence}");
    }
}

#[test]
fn the_action_list_has_exactly_the_default_keys() {
    let map = KeyMap::default();
    let listed: Vec<_> = map
        .bindings()
        .iter()
        .flat_map(|binding| {
            let action = binding.action;
            binding
                .keys
                .iter()
                .map(move |keys| (action.name, keys.clone(), action.cmd))
        })
        .collect();
    let expected: Vec<_> = DEFAULTS
        .iter()
        .map(|(name, keys, cmd)| (*name, parse_sequence(keys).expect(keys), *cmd))
        .collect();
    assert_eq!(listed, expected);
}

#[test]
fn every_action_has_a_description_and_a_group() {
    for binding in KeyMap::default().bindings() {
        assert!(!binding.action.description.is_empty());
        assert!(!binding.action.group.is_empty());
    }
}

#[test]
fn the_first_key_of_a_sequence_waits_for_the_next() {
    let map = KeyMap::default();
    let g = parse_sequence("g").expect("g");
    assert_eq!(type_keys(&map, "g"), Press::Wait(g));
    assert_eq!(type_keys(&map, "g g"), Press::Run(Cmd::Top));
}

#[test]
fn a_wrong_second_key_does_nothing_and_clears() {
    let map = KeyMap::default();
    assert_eq!(type_keys(&map, "g x"), Press::Nothing);
    // `j` alone moves, but not after `g`.
    assert_eq!(type_keys(&map, "g j"), Press::Nothing);
    assert_eq!(type_keys(&map, "g x j"), Press::Run(Cmd::MoveDown));
}

#[test]
fn esc_clears_a_waiting_key_without_going_back() {
    let map = KeyMap::default();
    assert_eq!(type_keys(&map, "g esc"), Press::Nothing);
    assert_eq!(type_keys(&map, "ctrl+w esc"), Press::Nothing);
    assert_eq!(type_keys(&map, "g esc esc"), Press::Run(Cmd::Back));
}

#[test]
fn an_unbound_key_does_nothing() {
    assert_eq!(type_keys(&KeyMap::default(), "z"), Press::Nothing);
}

#[test]
fn a_new_key_replaces_all_old_ones() {
    let map = KeyMap::with(&overrides(&[("move_down", &["z"])])).expect("valid");
    assert_eq!(type_keys(&map, "z"), Press::Run(Cmd::MoveDown));
    assert_eq!(type_keys(&map, "j"), Press::Nothing);
    assert_eq!(type_keys(&map, "down"), Press::Nothing);
}

#[test]
fn a_freed_key_can_be_used_elsewhere() {
    let map =
        KeyMap::with(&overrides(&[("move_down", &["down"]), ("comment", &["j"])])).expect("valid");
    assert_eq!(type_keys(&map, "j"), Press::Run(Cmd::Comment));
}

#[test]
fn an_action_without_keys_is_allowed_for_most_actions() {
    let map = KeyMap::with(&overrides(&[("undo", &[])])).expect("valid");
    assert_eq!(type_keys(&map, "u"), Press::Nothing);
}

#[test]
fn the_same_key_twice_for_one_action_counts_once() {
    let map = KeyMap::with(&overrides(&[("undo", &["z", "z"])])).expect("valid");
    assert_eq!(type_keys(&map, "z"), Press::Run(Cmd::Undo));
}

#[test]
fn two_actions_on_one_key_names_both() {
    assert_eq!(
        problems(&[("comment", &["j"])]),
        [r#""j" is used for both move_down and comment."#]
    );
}

#[test]
fn a_key_that_starts_another_sequence_is_refused() {
    assert_eq!(
        problems(&[("comment", &["g"])]),
        [
            r#""g" (comment) is also the start of "gg" (top)."#,
            r#""g" (comment) is also the start of "gs" (story)."#,
        ]
    );
    assert_eq!(
        problems(&[("comment", &["z"]), ("undo", &["z u"])]),
        [r#""z" (comment) is also the start of "zu" (undo)."#]
    );
}

#[test]
fn an_unknown_action_names_the_closest_one() {
    assert_eq!(
        problems(&[("move_dwn", &["z"])]),
        [r#""move_dwn" isn't an action. Did you mean "move_down"?"#]
    );
}

#[test]
fn an_unknown_key_names_the_closest_one() {
    for (typed, meant) in [
        ("entr", "enter"),
        ("spcae", "space"),
        ("ctlr+d", "ctrl+d"),
        ("shift+g", "G"),
        ("g entr", "enter"),
    ] {
        let wrong = typed.rsplit(' ').next().expect("a key");
        assert_eq!(
            problems(&[("undo", &[typed])]),
            [format!(
                r#"undo: "{wrong}" isn't a key. Did you mean "{meant}"?"#
            )],
            "{typed}"
        );
    }
}

#[test]
fn an_empty_key_is_refused() {
    assert_eq!(problems(&[("undo", &[" "])]), ["undo: the key is empty."]);
}

#[test]
fn command_and_back_need_a_key() {
    assert_eq!(
        problems(&[("command", &[]), ("back", &[])]),
        ["back needs a key.", "command needs a key."]
    );
}

#[test]
fn a_misspelled_key_for_back_is_reported_once() {
    assert_eq!(problems(&[("back", &["ecs"])]).len(), 1);
}

#[test]
fn keys_of_live_terminals_are_reserved() {
    for typed in ["ctrl+q", "ctrl+\\ ctrl+n", "g ctrl+q", "ctrl+\\", "ctrl+4"] {
        let found = problems(&[("undo", &[typed])]);
        assert_eq!(found.len(), 1, "{typed}");
        assert!(found[0].ends_with("is reserved for terminals."), "{typed}");
    }
    assert_eq!(
        problems(&[("undo", &["ctrl+q"])]),
        [r#"undo: "Ctrl+q" is reserved for terminals."#]
    );
}

#[test]
fn all_problems_are_reported_together() {
    let found = problems(&[("comment", &["j"]), ("nope", &["z"]), ("undo", &["entr"])]);
    assert_eq!(found.len(), 3, "{found:?}");
}

#[test]
fn screens_have_no_keys_of_their_own() {
    let map = KeyMap::default();
    let shows = |cmd| matches!(cmd, Cmd::Show(ScreenId::Board));
    assert!(!map.bindings().iter().any(|b| shows(b.action.cmd)));
}

#[test]
fn ctrl_alt_q_is_not_reserved() {
    let map = KeyMap::with(&overrides(&[("undo", &["ctrl+alt+q"])])).expect("valid");
    assert_eq!(type_keys(&map, "ctrl+alt+q"), Press::Run(Cmd::Undo));
}

#[test]
fn ctrl_alt_with_punctuation_or_space_is_refused() {
    for typed in ["ctrl+alt+]", "ctrl+alt+.", "ctrl+alt+space"] {
        assert_eq!(
            problems(&[("undo", &[typed])]),
            [format!(
                r#"undo: "{typed}" can't be told apart from AltGr."#
            )]
        );
    }
}

#[test]
fn two_keys_can_be_swapped() {
    let map =
        KeyMap::with(&overrides(&[("move_down", &["k"]), ("move_up", &["j"])])).expect("valid");
    assert_eq!(type_keys(&map, "k"), Press::Run(Cmd::MoveDown));
    assert_eq!(type_keys(&map, "j"), Press::Run(Cmd::MoveUp));
}

#[test]
fn the_first_key_of_the_pane_keys_cannot_be_taken() {
    let found = problems(&[("comment", &["ctrl+w"])]);
    assert_eq!(
        found,
        [
            r#""Ctrl+w" (comment) is also the start of "Ctrl+w h" (pane_left)."#,
            r#""Ctrl+w" (comment) is also the start of "Ctrl+w j" (pane_down)."#,
            r#""Ctrl+w" (comment) is also the start of "Ctrl+w k" (pane_up)."#,
            r#""Ctrl+w" (comment) is also the start of 25 other keys."#,
        ]
    );
}

#[test]
fn the_first_key_of_the_change_keys_cannot_be_taken() {
    assert_eq!(
        problems(&[("comment", &["]"])]),
        [r#""]" (comment) is also the start of "]c" (next_change)."#]
    );
}

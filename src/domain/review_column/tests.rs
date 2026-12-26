use super::*;
use crate::domain::{Limits, StatusId};

/// A board as `To Do; Testing: Ready, Checking`: columns with their statuses. One
/// without any gets a status of its own name.
struct Board {
    columns: Vec<Column>,
    statuses: Vec<Status>,
}

fn status(name: &str) -> Status {
    Status {
        id: StatusId(format!("id of {name}")),
        name: name.into(),
    }
}

fn board(text: &str) -> Board {
    let mut statuses = Vec::new();
    let columns = text.split(';').map(|column| {
        let (name, inside) = column.split_once(':').unwrap_or((column, column));
        let inside: Vec<Status> = inside.split(',').map(|x| status(x.trim())).collect();
        statuses.extend(inside.clone());
        Column {
            name: name.trim().into(),
            statuses: inside.into_iter().map(|status| status.id).collect(),
            limits: Limits::default(),
        }
    });
    let columns = columns.collect();
    Board { columns, statuses }
}

impl Board {
    /// With a workflow that allows every move.
    fn from(&self, now: &str, setting: Option<&str>) -> ReviewMove {
        self.with_ways(now, setting, &self.statuses)
    }

    fn with_ways(&self, now: &str, setting: Option<&str>, ways: &[Status]) -> ReviewMove {
        review_move(&ReviewFacts {
            setting,
            columns: &self.columns,
            statuses: Some(&self.statuses),
            now: &status(now),
            ways: Some(ways),
        })
    }
}

fn go(name: &str, column: &str) -> ReviewMove {
    ReviewMove::Go {
        to: status(name),
        column: Some(column.into()),
    }
}

fn several(names: &[&str]) -> ReviewMove {
    let named = |name: &&str| Candidate {
        status: (*name).into(),
        column: None,
    };
    ReviewMove::Stay(Why::Several(names.iter().map(named).collect()))
}

/// The story is after a place that has the right name, but may be another review.
fn past(now: &str, target: &str) -> ReviewMove {
    ReviewMove::Stay(Why::Past {
        now: now.into(),
        target: target.into(),
        may_be_elsewhere: true,
    })
}

fn past_for_sure(now: &str, target: &str) -> ReviewMove {
    ReviewMove::Stay(Why::Past {
        now: now.into(),
        target: target.into(),
        may_be_elsewhere: false,
    })
}

fn candidate(name: &str) -> Candidate {
    Candidate {
        status: name.into(),
        column: None,
    }
}

/// The statuses of a column, of which only the column says that they could be meant.
fn several_in(column: &str, names: &[&str]) -> Vec<Candidate> {
    let named = |name: &&str| Candidate {
        status: (*name).into(),
        column: Some(column.into()),
    };
    names.iter().map(named).collect()
}

/// What becomes of a story in progress if a status has this name.
fn with_name(name: &str) -> ReviewMove {
    let mut board = board("To Do; In Progress; Here: x; Done");
    let named = Status {
        name: name.into(),
        ..status("x")
    };
    board.statuses[2] = named;
    board.from("In Progress", None)
}

fn goes(name: &str) -> bool {
    matches!(with_name(name), ReviewMove::Go { to, .. } if to.name == name)
}

#[test]
fn the_one_review_status_is_found() {
    let board = board("To Do; In Progress; In Review; Done");
    assert_eq!(
        board.from("In Progress", None),
        go("In Review", "In Review")
    );
}

#[test]
fn a_status_is_found_in_a_column_with_another_name() {
    let board = board("To Do; Doing: In Progress, Code Review; Done");
    assert_eq!(board.from("In Progress", None), go("Code Review", "Doing"));
}

#[test]
fn usual_names_are_known_in_several_languages() {
    for name in [
        "Review",
        "IN REVIEW",
        " in  review ",
        "Code-Review",
        "PR Review",
        "Pull Request Review",
        "Ready for review",
        "Waiting for code review",
        "Im Review",
        "In Überprüfung",
        "In U\u{308}berpru\u{308}fung",
        "Bereit zur Überprüfung",
        "Revue de code",
        "En revisión",
        "Pendiente de revisión",
        "Em revisão",
        "In revisione",
        "Klaar voor review",
        "Reviewing",
        "Codereview",
        "На ревью",
        "In\u{200b} Review",
        // Each other word that can stand beside it.
        "Waiting for review by the team",
        "Awaiting peer review",
        "Under review",
        "To review",
        "Need review",
        "Needs review",
        "Review needed",
        "Pending review",
        "Bereit für Review",
        "Wartet auf Review",
        "Zum Review",
        "Review der PR",
        "Review des Code",
        "En attente de revue",
        "Prêt pour revue",
        "Listo para revisión",
        "Lista para revisión",
        "En espera de revisión",
        "Revisión del código",
        "Por revisión",
        "Aguardando revisão",
        "Revisão pendente",
        "Pronto para revisão",
        "Revisione di codice",
        "Pronto per revisione",
        "Wacht op review",
        "Код на ревью",
        // Signs that belong to one name.
        "Review (Team)",
        "[PR] Review",
        "Code_Review",
        "Team: Review",
        "Pull-Request Review",
        "InReview",
    ] {
        assert!(goes(name), "{name}");
    }
}

#[test]
fn a_name_about_another_review_is_not_taken() {
    for name in [
        "Legal Review",
        "Sprint Review",
        "Review done",
        "Review failed",
        "Not in review",
        "Request review",
        "In Progress / Review",
        "Review/Ready",
        "Ready & Review",
        "Ready + Review",
        "Ready, Review",
        "Ready | Review",
        "Ready; Review",
        "Ready > Review",
        "Ready → Review",
        "Ready • Review",
        "Review ✅",
        "Review ✔",
        "❌ Review",
        "🚫 In Review",
        "Review?",
        // What comes after it says how it ended.
        "Review ready",
        "Review bereit",
        "Review klaar",
        "Revisión lista",
        "Código de revisión listo",
        "Revue prêt",
        "Revisione pronto",
        "Reviews",
        "Relecture",
        "Beoordeling",
        "Проверка",
        "На проверке",
        "In Prüfung",
        "En révision",
    ] {
        let unsure = ReviewMove::Stay(Why::Unsure(name.into()));
        assert_eq!(with_name(name), unsure, "{name}");
    }
}

#[test]
fn a_name_that_only_looks_right_does_not_fit() {
    // The last has a Cyrillic letter.
    for name in [
        "Preview",
        "Reviewed",
        "Interview",
        "Testing",
        "In R\u{435}view",
    ] {
        let none = ReviewMove::Stay(Why::NothingFits);
        assert_eq!(with_name(name), none, "{name}");
    }
}

#[test]
fn a_look_alike_beside_the_right_one_changes_nothing() {
    let board = board("To Do; In Progress; Preview; In Review; Reviewed; Done");
    assert_eq!(
        board.from("In Progress", None),
        go("In Review", "In Review")
    );
}

#[test]
fn without_a_review_column_the_story_stays() {
    let board = board("To Do; In Progress; Done");
    let stays = ReviewMove::Stay(Why::NothingFits);
    assert_eq!(board.from("In Progress", None), stays);
}

#[test]
fn two_review_columns_are_a_question() {
    let two = board("To Do; In Progress; Code Review; In Review; Done");
    let both = several(&["Code Review", "In Review"]);
    assert_eq!(two.from("In Progress", None), both);
    // That only one is allowed now doesn't tell that it's the right one.
    let ways = [status("In Review")];
    assert_eq!(two.with_ways("In Progress", None, &ways), both);
    // An unsure one could be meant just as well.
    let unsure = board("To Do; In Progress; In Review; Design Review; Done");
    let both = several(&["In Review", "Design Review"]);
    assert_eq!(unsure.from("In Progress", None), both);
}

#[test]
fn two_review_statuses_in_one_column_are_a_question() {
    let board = board("To Do; In Progress; Review: Ready for review, In Review; Done");
    let both = several(&["Ready for review", "In Review"]);
    assert_eq!(board.from("In Progress", None), both);
}

#[test]
fn the_name_of_a_column_counts_if_its_statuses_say_nothing() {
    let one = board("To Do; In Progress; Code Review: Checking; Done");
    assert_eq!(one.from("In Progress", None), go("Checking", "Code Review"));
    let more = board("To Do; In Progress; Code Review: Checking, Waiting; Done");
    let both = Why::Several(several_in("Code Review", &["Checking", "Waiting"]));
    assert_eq!(more.from("In Progress", None), ReviewMove::Stay(both));
    let unsure = board("To Do; In Progress; Legal Review: Checking; Done");
    let stays = ReviewMove::Stay(Why::Unsure("Legal Review".into()));
    assert_eq!(unsure.from("In Progress", None), stays);
}

#[test]
fn an_unsure_name_in_a_review_column_does_not_hide_the_others() {
    let mixed = board("To Do; Review: Legal Review, Waiting; Done");
    let mut both = several_in("Review", &["Waiting"]);
    both.insert(0, candidate("Legal Review"));
    let both = ReviewMove::Stay(Why::Several(both));
    assert_eq!(mixed.from("To Do", None), both);
    assert_eq!(mixed.from("Waiting", None), both);
}

#[test]
fn in_a_review_column_the_status_with_the_right_name_counts() {
    let board = board("To Do; Review: In Progress, In Review; Done");
    assert_eq!(board.from("To Do", None), go("In Review", "Review"));
    // It moves within the column too.
    assert_eq!(board.from("In Progress", None), go("In Review", "Review"));
}

#[test]
fn statuses_of_other_projects_do_not_count() {
    let mut board = board("To Do; In Progress; Review: In Review, Code Review; Done");
    board.statuses.retain(|status| status.name != "Code Review");
    assert_eq!(board.from("In Progress", None), go("In Review", "Review"));
}

#[test]
fn a_status_that_only_the_workflow_names_counts_too() {
    let board = board("To Do; In Progress; In Review; Done");
    let ways = [status("In Review"), status("Code Review")];
    let both = several(&["In Review", "Code Review"]);
    assert_eq!(board.with_ways("In Progress", None, &ways), both);
}

#[test]
fn a_status_that_the_board_does_not_show_is_not_taken_by_its_name() {
    let mut board = board("To Do; In Progress; Done");
    board.statuses.push(status("In Review"));
    let hidden = ReviewMove::Stay(Why::OffBoard("In Review".into()));
    assert_eq!(board.from("In Progress", None), hidden);
    let wanted = ReviewMove::Go {
        to: status("In Review"),
        column: None,
    };
    assert_eq!(board.from("In Progress", Some("In Review")), wanted);
}

#[test]
fn a_status_that_counts_as_done_needs_the_setting() {
    let mut board = board("To Do; In Progress; Review");
    let done = ReviewMove::Stay(Why::CountsAsDone("Review".into()));
    assert_eq!(board.from("In Progress", None), done);
    let wanted = go("Review", "Review");
    assert_eq!(board.from("In Progress", Some("Review")), wanted);
    // A column without a status is not the last one.
    board.columns.push(Column {
        name: "Done".into(),
        statuses: Vec::new(),
        limits: Limits::default(),
    });
    assert_eq!(board.from("In Progress", None), done);
}

#[test]
fn a_status_that_the_workflow_does_not_allow_is_named() {
    let board = board("To Do; In Progress; In Review; Done");
    let no_way = ReviewMove::Stay(Why::NoWay {
        now: "To Do".into(),
        target: "In Review".into(),
    });
    let ways = [status("In Progress")];
    assert_eq!(board.with_ways("To Do", None, &ways), no_way);
    let set = Some("In Review");
    assert_eq!(board.with_ways("To Do", set, &ways), no_way);
}

#[test]
fn no_way_at_all_is_another_reason() {
    let board = board("To Do; In Progress; In Review; Done");
    let none = ReviewMove::Stay(Why::NoMoves("To Do".into()));
    assert_eq!(board.with_ways("To Do", None, &[]), none);
    assert_eq!(board.with_ways("To Do", Some("In Review"), &[]), none);
}

#[test]
fn a_story_that_is_there_already_stays() {
    let two = board("To Do; In Progress; Review: Ready for review, In Review; Done");
    assert_eq!(two.from("In Review", None), ReviewMove::There);
    assert_eq!(two.with_ways("In Review", None, &[]), ReviewMove::There);
    let column = board("To Do; Code Review: Checking; Done");
    assert_eq!(column.from("Checking", None), ReviewMove::There);
    // Another column doesn't make it less sure.
    let other = board("To Do; Code Review: Checking; In Review; Done");
    assert_eq!(other.from("Checking", None), ReviewMove::There);
    // Somebody has just moved it there, and the list doesn't have that status yet.
    let mut old = board("To Do; Review: Ready for review, In Review; Done");
    old.statuses.retain(|status| status.name != "In Review");
    assert_eq!(old.from("In Review", None), ReviewMove::There);
    let set = board("To Do; Team: Checking; Done");
    assert_eq!(set.from("Checking", Some("team")), ReviewMove::There);
}

#[test]
fn a_story_in_an_unsure_status_is_not_called_there() {
    let board = board("To Do; Legal Review; Done");
    let unsure = ReviewMove::Stay(Why::Unsure("Legal Review".into()));
    assert_eq!(board.from("Legal Review", None), unsure);
}

#[test]
fn a_story_that_is_further_does_not_go_back() {
    let board = board("To Do; In Review; Testing; Done");
    let set = Some("In Review");
    assert_eq!(board.from("Testing", None), past("Testing", "In Review"));
    let further = past_for_sure("Testing", "In Review");
    assert_eq!(board.from("Testing", set), further);
    let further = past_for_sure("Done", "In Review");
    assert_eq!(board.from("Done", None), further);
    assert_eq!(board.from("Done", set), further);
}

#[test]
fn the_place_before_the_story_can_be_the_wrong_one() {
    let hint = "If the team reviews somewhere else, set review_column for this repo";
    let text = |board: &Board, now: &str, setting| match board.from(now, setting) {
        ReviewMove::Stay(why @ Why::Past { .. }) => why.to_string(),
        other => panic!("{other:?}"),
    };
    let unsure = board("Backlog; Design Review; In Progress; QA; Done");
    assert!(text(&unsure, "In Progress", None).contains(hint));
    let sure = board("Needs review; In Progress; QA; Done");
    assert!(text(&sure, "In Progress", None).contains(hint));
    // From the last column it goes nowhere, and what the user set is no mistake.
    assert!(!text(&sure, "Done", None).contains("review_column"));
    let set = text(&sure, "In Progress", Some("Needs review"));
    assert!(!set.contains("review_column"));
}

#[test]
fn a_reason_has_the_name_that_the_list_knows() {
    let board = board("To Do; In Progress; In Review; Testing; Done");
    let reason = |now: &str, ways: &[Status]| {
        let now = Status {
            name: String::new(),
            ..status(now)
        };
        review_move(&ReviewFacts {
            setting: None,
            columns: &board.columns,
            statuses: Some(&board.statuses),
            now: &now,
            ways: Some(ways),
        })
    };
    assert_eq!(reason("Testing", &[]), past("Testing", "In Review"));
    let none = Why::NoMoves("To Do".into());
    assert_eq!(reason("To Do", &[]), ReviewMove::Stay(none));
    let no_way = Why::NoWay {
        now: "To Do".into(),
        target: "In Review".into(),
    };
    let ways = [status("In Progress")];
    assert_eq!(reason("To Do", &ways), ReviewMove::Stay(no_way));
}

#[test]
fn a_reason_never_has_the_missing_name_of_a_column() {
    let mut board = board("To Do; Nameless: Code Review, In Review; Testing; Done");
    board.columns[1].name = String::new();
    assert_eq!(board.from("Testing", None), past("Testing", "In Review"));
}

#[test]
fn a_story_that_is_further_has_nothing_to_choose() {
    let two = board("To Do; Code Review; In Review; Testing; Done");
    assert_eq!(two.from("Done", None), past_for_sure("Done", "In Review"));
    let unsure = board("To Do; Legal Review; Testing; Done");
    let further = past("Testing", "Legal Review");
    assert_eq!(unsure.from("Testing", None), further);
    let set = board("To Do; Team: Waiting, Checking; Testing; Done");
    let further = past_for_sure("Testing", "Team");
    assert_eq!(set.from("Testing", Some("Team")), further);
    // The reason has the name that says review.
    let own = board("To Do; Team: Waiting, In Review; Testing; Done");
    assert_eq!(own.from("Testing", None), past("Testing", "In Review"));
    let column = board("To Do; Code Review: Checking; Testing; Done");
    let further = past("Testing", "Code Review");
    assert_eq!(column.from("Testing", None), further);
    // It isn't further than all of them.
    let between = board("To Do; Code Review; Testing; In Review; Done");
    let both = several(&["Code Review", "In Review"]);
    assert_eq!(between.from("Testing", None), both);
    let mut hidden = board("To Do; Code Review; Testing; Done");
    hidden.statuses.push(status("In Review"));
    assert_eq!(hidden.from("Testing", None), both);
}

#[test]
fn a_story_outside_the_board_can_go() {
    let board = board("To Do; In Review; Done");
    assert_eq!(board.from("Waiting", None), go("In Review", "In Review"));
}

#[test]
fn the_setting_beats_every_name() {
    let board = board("To Do; In Progress; In Review; Beim Team: Wartet; Done");
    for setting in ["Beim Team", " beim  TEAM ", "Wartet"] {
        let wanted = go("Wartet", "Beim Team");
        assert_eq!(
            board.from("In Progress", Some(setting)),
            wanted,
            "{setting}"
        );
    }
}

#[test]
fn a_setting_that_fits_nothing_is_no_reason_to_guess() {
    let board = board("To Do; In Progress; In Review; Done");
    let wrong = ReviewMove::Stay(Why::WrongSetting("Reviewing".into()));
    assert_eq!(board.from("In Progress", Some("Reviewing")), wrong);
}

#[test]
fn a_set_column_without_a_status_for_the_story_is_no_wrong_name() {
    let mut board = board("To Do; In Progress; Team: Theirs; Done");
    board.statuses.retain(|status| status.name != "Theirs");
    let empty = ReviewMove::Stay(Why::EmptyColumn("Team".into()));
    assert_eq!(board.from("In Progress", Some("Team")), empty);
    // A status of that name is still meant, wherever it is.
    board.statuses.push(status("Team"));
    let hidden = ReviewMove::Go {
        to: status("Team"),
        column: None,
    };
    assert_eq!(board.from("In Progress", Some("Team")), hidden);
    board.columns[1].statuses.push(status("Team").id);
    let shown = go("Team", "In Progress");
    assert_eq!(board.from("In Progress", Some("Team")), shown);
}

#[test]
fn a_status_with_the_set_name_comes_before_a_column() {
    let board = board("To Do; Doing: In Progress, Code Review; Code Review: Checking; Done");
    let mut both = several_in("Code Review", &["Checking"]);
    both.insert(
        0,
        Candidate {
            status: "Code Review".into(),
            column: None,
        },
    );
    let both = ReviewMove::Stay(Why::Several(both));
    assert_eq!(board.from("In Progress", None), both);
    // So the user gets what the question named.
    let wanted = go("Code Review", "Doing");
    assert_eq!(board.from("In Progress", Some("Code Review")), wanted);
    let wanted = go("Checking", "Code Review");
    assert_eq!(board.from("In Progress", Some("Checking")), wanted);
}

#[test]
fn a_hidden_status_does_not_beat_or_join_a_set_column() {
    let mut board = board("To Do; In Progress; Team: Checking; Done");
    board.statuses.extend([status("Team"), status("Hidden")]);
    let set = Some("Team");
    for now in ["In Progress", "Hidden", "Team"] {
        assert_eq!(board.from(now, set), go("Checking", "Team"), "{now}");
    }
}

#[test]
fn in_a_set_column_only_a_name_decides() {
    let set = Some("Team");
    let two = board("To Do; In Progress; Team: Waiting, Changes requested; Done");
    let both = several(&["Waiting", "Changes requested"]);
    assert_eq!(two.from("In Progress", set), both);
    // Not the workflow, and not that the story is in one of them.
    let ways = [status("Changes requested"), status("Done")];
    assert_eq!(two.with_ways("In Progress", set, &ways), both);
    assert_eq!(two.from("Changes requested", set), both);

    let same_name = board("To Do; In Progress; Team: Waiting, Team; Done");
    assert_eq!(same_name.from("In Progress", set), go("Team", "Team"));
    let review = board("To Do; In Progress; Team: Waiting, In Review; Done");
    assert_eq!(review.from("In Progress", set), go("In Review", "Team"));
    // Unsure names say nothing about the others.
    let unsure = board("To Do; In Progress; Team: Waiting, Legal Review; Done");
    let both = several(&["Waiting", "Legal Review"]);
    assert_eq!(unsure.from("In Progress", set), both);
    let unsure = board("To Do; In Progress; Team: Waiting, Legal Review, Design Review; Done");
    let all = several(&["Waiting", "Legal Review", "Design Review"]);
    assert_eq!(unsure.from("In Progress", set), all);
    let sure = board("To Do; In Progress; Team: Waiting, In Review, Code Review; Done");
    let both = several(&["In Review", "Code Review"]);
    assert_eq!(sure.from("In Progress", set), both);
    assert_eq!(sure.from("In Review", set), ReviewMove::There);
}

#[test]
fn a_story_goes_to_the_review_from_another_status_of_the_column() {
    let sent_back = board("To Do; In Progress; In Review: In Review, Changes requested; Done");
    let doing = board("To Do; In Review: In Progress, In Review; Done");
    for setting in [None, Some("In Review")] {
        let to_review = go("In Review", "In Review");
        assert_eq!(sent_back.from("Changes requested", setting), to_review);
        assert_eq!(doing.from("In Progress", setting), to_review);
        // The one that the workflow allows is not the right one.
        let ways = [status("Changes requested")];
        let no_way = ReviewMove::Stay(Why::NoWay {
            now: "In Progress".into(),
            target: "In Review".into(),
        });
        let found = sent_back.with_ways("In Progress", setting, &ways);
        assert_eq!(found, no_way);
    }
}

#[test]
fn a_column_with_several_statuses_does_not_say_that_the_story_is_there() {
    let board = board("To Do; Code Review: Checking, Changes requested; Done");
    let both = several_in("Code Review", &["Checking", "Changes requested"]);
    let both = ReviewMove::Stay(Why::Several(both));
    assert_eq!(board.from("Changes requested", None), both);
}

#[test]
fn an_unsure_column_with_several_statuses_is_named_as_unsure() {
    let one = board("To Do; Legal Review: Checking, Waiting; Done");
    let unsure = ReviewMove::Stay(Why::Unsure("Legal Review".into()));
    assert_eq!(one.from("To Do", None), unsure);
    let two = board("To Do; Legal Review: Checking, Waiting; Design Review; Done");
    let ReviewMove::Stay(Why::Several(all)) = two.from("To Do", None) else {
        panic!("one was chosen");
    };
    let mut wanted = several_in("Legal Review", &["Checking", "Waiting"]);
    wanted.push(Candidate {
        status: "Design Review".into(),
        column: None,
    });
    assert_eq!(all, wanted);
}

#[test]
fn two_ways_to_one_status_are_one_target() {
    let board = board("To Do; In Progress; Team: Checking; Done");
    let ways = [status("Checking"), status("Checking")];
    let only = go("Checking", "Team");
    assert_eq!(board.with_ways("In Progress", Some("Team"), &ways), only);
}

#[test]
fn what_was_not_read_is_never_a_target() {
    let board = board("To Do; In Progress; In Review; Done");
    let (now, ways) = (status("In Progress"), board.statuses.as_slice());
    let all = ReviewFacts {
        setting: None,
        columns: &board.columns,
        statuses: Some(&board.statuses),
        now: &now,
        ways: Some(ways),
    };
    for setting in [None, Some("In Review"), Some("Elsewhere")] {
        let all = ReviewFacts { setting, ..all };
        let without = |part| match part {
            Part::Columns => ReviewFacts {
                columns: &[],
                ..all
            },
            Part::Statuses => ReviewFacts {
                statuses: None,
                ..all
            },
            Part::Ways => ReviewFacts { ways: None, ..all },
        };
        for part in [Part::Columns, Part::Statuses] {
            let stays = ReviewMove::Stay(Why::NotRead(part));
            assert_eq!(review_move(&without(part)), stays, "{setting:?}");
        }
    }
    let unread = ReviewFacts { ways: None, ..all };
    let stays = ReviewMove::Stay(Why::NotRead(Part::Ways));
    assert_eq!(review_move(&unread), stays);
    // Where the story stays anyway, nobody has to know its ways.
    let there = ReviewFacts {
        now: &status("In Review"),
        ..unread
    };
    assert_eq!(review_move(&there), ReviewMove::There);
}

#[test]
fn a_list_of_statuses_with_a_gap_was_not_read() {
    let mut board = board("To Do; In Progress; In Review; Testing; Done");
    let stays = ReviewMove::Stay(Why::NotRead(Part::Statuses));
    board.statuses[3].name = " \u{200b}".into();
    assert_eq!(board.from("In Progress", None), stays);
    board.statuses.clear();
    let ways = [status("In Review")];
    assert_eq!(board.with_ways("In Progress", None, &ways), stays);
}

#[test]
fn a_new_status_without_a_name_was_not_read() {
    let board = board("To Do; In Progress; In Review; Done");
    let nameless = |id: &str| Status {
        name: " ".into(),
        ..status(id)
    };
    for setting in [None, Some("In Review")] {
        let mut ways = board.statuses.clone();
        // The list knows the name of this one.
        ways[0] = nameless("To Do");
        let to_review = go("In Review", "In Review");
        let found = board.with_ways("In Progress", setting, &ways);
        assert_eq!(found, to_review);
        ways.push(nameless("new"));
        let stays = ReviewMove::Stay(Why::NotRead(Part::Ways));
        assert_eq!(board.with_ways("In Progress", setting, &ways), stays);
    }
    let now = nameless("new");
    let found = review_move(&ReviewFacts {
        setting: None,
        columns: &board.columns,
        statuses: Some(&board.statuses),
        now: &now,
        ways: Some(&board.statuses),
    });
    assert_eq!(found, ReviewMove::Stay(Why::NotRead(Part::Statuses)));
}

#[test]
fn a_name_can_not_pass_for_our_own_words() {
    let name = format!("A❞, so it moves. ＂B″ {}", "x".repeat(200));
    let text = Why::OffBoard(name).to_string();
    let (_, rest) = text.split_once('"').expect("a quotation begins");
    let (inside, after) = rest.split_once('"').expect("it ends");
    assert!(inside.starts_with("A', so it moves. 'B' xxx"), "{text}");
    assert!(inside.chars().count() <= 60, "{text}");
    assert!(after.starts_with(", so the story stays"), "{text}");
}

#[test]
fn each_reason_says_what_to_do() {
    let name = || String::from("In Review");
    let now = || String::from("To Do");
    let several = |count: usize| {
        let candidates = (1..=count).map(|x| Candidate {
            status: format!("R{x}"),
            column: (x == 2).then(|| "Legal Review".into()),
        });
        Why::Several(candidates.collect())
    };
    let reasons = [
        Why::NotRead(Part::Columns),
        Why::NotRead(Part::Statuses),
        Why::NotRead(Part::Ways),
        Why::NothingFits,
        several(2),
        several(3),
        several(6),
        Why::Unsure("Legal Review".into()),
        Why::OffBoard(name()),
        Why::CountsAsDone(name()),
        Why::EmptyColumn("Team".into()),
        Why::WrongSetting("Team”\u{202e}\n".into()),
        Why::Past {
            now: "Testing".into(),
            target: name(),
            may_be_elsewhere: false,
        },
        Why::Past {
            now: "Testing".into(),
            target: name(),
            may_be_elsewhere: true,
        },
        Why::NoWay {
            now: now(),
            target: name(),
        },
        Why::NoMoves(now()),
    ];
    let texts = reasons.map(|why| why.to_string()).join("\n");
    insta::assert_snapshot!(texts, @r#"
    cruisectl couldn't read the columns of the board, so the story stays where it is. Try again.
    cruisectl couldn't read which statuses this story can have, so the story stays where it is. Try again.
    cruisectl couldn't read where Jira lets you move this story, so the story stays where it is. Try again.
    cruisectl found no column or status for reviews by its name, so the story stays where it is. If it should go somewhere, set review_column for this repo in your settings.
    The story could go to "R1" or "R2" in "Legal Review", so it stays where it is. To choose one, set the name of that status as review_column in your settings.
    The story could go to "R1", "R2" in "Legal Review" or "R3", so it stays where it is. To choose one, set the name of that status as review_column in your settings.
    The story could go to "R1", "R2" in "Legal Review", "R3", "R4", "R5" or "R6", so it stays where it is. To choose one, set the name of that status as review_column in your settings.
    "Legal Review" may be for another review, so the story stays where it is. To say where it should go, set review_column for this repo in your settings.
    The board doesn't show "In Review", so the story stays where it is. To say where it should go, set review_column for this repo in your settings.
    "In Review" is in the last column, where stories count as done, so the story stays where it is. To say where it should go, set review_column for this repo in your settings.
    The column "Team", which your settings name as review_column, has no status for this story, so it stays where it is. Move it yourself if it should go on.
    This story can't be in "Team'", which your settings name as review_column, so it stays where it is. Correct the name.
    The story is in "Testing", which comes after "In Review", so it stays there.
    The story is in "Testing", which comes after "In Review", so it stays there. If the team reviews somewhere else, set review_column for this repo in your settings.
    Jira's workflow has no way from "To Do" to "In Review", so the story stays where it is. Move it yourself, one step at a time.
    Jira offers you no way out of "To Do", so the story stays there. You may lack the permission to move stories.
    "#);
}

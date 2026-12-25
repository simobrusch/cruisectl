//! Opening, moving in and leaving the detail view.

use cruisectl::domain::*;
use cruisectl::protocol::ToUi;
use jiff::SignedDuration;

use super::detail_support::*;
use super::support::*;

const TABS: &str = "1 Overview   2 Story   3 Agent   4 Changes   5 Review   6 Checks";

#[test]
fn enter_opens_the_item_under_the_cursor() {
    let mut ui = list(snapshot(), &[story(142), story(157)]);
    ui.keys("j");
    ui.key(ENTER);

    assert!(body(&ui)[0].starts_with(" PAY-157  Improve errors"));
    assert!(body(&ui)[0].ends_with("To Do"), "{}", ui.text());
    assert!(ui.shows(TABS), "{}", ui.text());
    assert_eq!(open_tab(&ui), "2 Story");
    assert!(!ui.shows("list Story"));
}

#[test]
fn escape_returns_to_the_same_row() {
    let mut ui = list(snapshot(), &[story(142), story(157)]);
    ui.keys("j/im");
    ui.key(ENTER);
    let before = ui.text();

    ui.key(ENTER);
    ui.keys("jjG3");
    assert_ne!(ui.text(), before);
    ui.key(ESC);

    assert_eq!(ui.text(), before);
}

#[test]
fn enter_does_nothing_without_an_item() {
    let mut ui = list(snapshot(), &[]);
    let before = ui.text();
    ui.key(ENTER);

    assert_eq!(ui.text(), before);
}

#[test]
fn a_command_that_opens_a_screen_closes_the_view() {
    let mut ui = detail(snapshot(), story(142));
    ui.command(":board");
    assert!(ui.shows("list Story"), "{}", ui.text());

    ui.command(":work");
    assert!(ui.shows("list Story"), "{}", ui.text());
}

#[test]
fn help_lies_on_top_of_the_view() {
    let mut ui = detail(snapshot(), story(142));
    let before = ui.text();
    ui.keys("?");
    assert!(ui.shows("Open My work"));
    ui.key(ESC);

    assert_eq!(ui.text(), before);
}

#[test]
fn numbers_and_tab_switch_the_tabs() {
    let mut ui = detail(snapshot(), story(142));
    for (key, name) in [
        ("2", "2 Story"),
        ("3", "3 Agent"),
        ("4", "4 Changes"),
        ("5", "5 Review"),
        ("6", "6 Checks"),
        ("1", "1 Overview"),
    ] {
        ui.keys(key);
        assert_eq!(open_tab(&ui), name);
    }
    ui.key(TAB);
    assert_eq!(open_tab(&ui), "2 Story");
    ui.keys("6");
    ui.key(TAB);
    assert_eq!(open_tab(&ui), "1 Overview");
}

#[test]
fn a_pull_request_without_a_story_has_fewer_tabs() {
    let alone = with(|s| pr_in(s, 91).story = None);
    let mut ui = detail(alone, pr(91));

    assert!(body(&ui)[0].starts_with(" #91  Token refresh"));
    assert!(ui.shows("1 Overview   4 Changes   5 Review   6 Checks"));
    assert_eq!(open_tab(&ui), "4 Changes");
    let before = body(&ui);
    ui.keys("23");
    assert_eq!(body(&ui), before);
    ui.keys("1");
    ui.key(TAB);
    assert_eq!(open_tab(&ui), "4 Changes");
}

#[test]
fn a_pull_request_of_a_story_opens_with_everything() {
    let mut ui = detail(two_prs(), pr(77));

    assert!(body(&ui)[0].starts_with(" PAY-142"), "{}", ui.text());
    ui.keys("4");
    read_older(&mut ui);
    assert!(ui.shows("#77"), "{}", ui.text());
    assert!(ui.shows("src/queue.rs"));
}

#[test]
fn a_run_opens_the_checks_of_its_story() {
    let ui = detail(snapshot(), ItemRef::Run(1));

    assert!(body(&ui)[0].starts_with(" PAY-148"), "{}", ui.text());
    assert_eq!(open_tab(&ui), "6 Checks");
    assert!(cursor(&ui).contains("CI"), "{}", cursor(&ui));
}

#[test]
fn the_opened_run_is_selected_among_others() {
    let s = with(|s| {
        let other = s.runs[0].clone();
        s.runs.push(Run {
            id: 50,
            workflow: "Docs".into(),
            state: RunState::Passed,
            ..other
        });
    });
    let ui = detail(s, ItemRef::Run(50));

    assert!(cursor(&ui).contains("Docs"), "{}", ui.text());
}

#[test]
fn a_run_without_a_pull_request_has_only_checks() {
    let mut ui = detail(snapshot(), ItemRef::Run(2));

    assert!(body(&ui)[0].starts_with(" Nightly e2e"), "{}", ui.text());
    assert_eq!(body(&ui)[1].trim(), "6 Checks");
    ui.read();
    assert!(ui.shows("Timed out waiting for #pay-button"));
    let before = body(&ui);
    ui.keys("12345");
    ui.key(TAB);
    assert_eq!(body(&ui), before);
}

#[test]
fn left_and_right_switch_between_pull_requests() {
    let mut ui = detail(two_prs(), story(142));
    ui.keys("4");
    assert!(ui.shows("#88") && ui.shows("1 of 2"), "{}", ui.text());
    ui.keys("l");
    assert!(ui.shows("#77") && ui.shows("2 of 2"), "{}", ui.text());
    read_older(&mut ui);
    assert!(ui.shows("src/queue.rs"));
    ui.keys("l");
    assert!(ui.shows("#77"));

    ui.keys("5");
    assert!(ui.shows("#77"));
    ui.keys("h");
    assert!(ui.shows("#88"));
    ui.keys("6l");
    assert!(ui.shows("#77"));

    // Elsewhere they only say where they work.
    ui.keys("2");
    let before = body(&ui);
    ui.keys("h");
    assert_eq!(body(&ui), before);
    let text = "Use this in the Changes, Review or Checks tab.";
    assert_eq!(ui.bottom().trim(), text);
    ui.keys("4");
    assert!(ui.shows("#77"));
}

#[test]
fn the_view_opens_on_the_pull_request_that_matters() {
    let s = with(|s| {
        let failed = pr_in(s, 90).clone();
        s.prs.push(Pr {
            id: pr_id(95),
            checks: Vec::new(),
            updated: now(),
            ..failed
        });
    });
    let ui = detail(s, story(148));

    assert_eq!(open_tab(&ui), "6 Checks");
    assert!(ui.shows("#90"), "{}", ui.text());
}

#[test]
fn a_new_pull_request_does_not_push_away_the_shown_one() {
    let mut ui = detail(snapshot(), story(142));
    ui.keys("4");
    let newer = with(|s| {
        let shown = pr_in(s, 88).clone();
        s.prs.push(Pr {
            id: pr_id(99),
            updated: now(),
            ..shown
        });
    });
    show(&mut ui, newer);

    assert!(ui.shows("#88") && ui.shows("2 of 2"), "{}", ui.text());
}

#[test]
fn a_story_that_is_gone_is_not_opened() {
    let mut ui = list(snapshot(), &[story(999)]);
    ui.key(ENTER);

    assert_eq!(ui.bottom().trim(), "PAY-999 isn't there any more.");
    assert!(ui.shows("> list Story"));
}

#[test]
fn a_story_deleted_while_open_goes_back() {
    let mut ui = detail(snapshot(), story(157));
    show(&mut ui, with(|s| s.stories.clear()));
    // It was meant for the view, not for the list behind it.
    ui.blind_key(crossterm::event::KeyCode::Char('j'));

    assert_eq!(ui.bottom().trim(), "PAY-157 isn't there any more.");
    assert!(ui.shows("> list Story"), "{}", ui.text());
    ui.keys("j");
    assert!(!ui.shows("> list Story"));
}

#[test]
fn a_search_for_a_deleted_story_does_not_filter_the_list() {
    let mut ui = detail(snapshot(), story(157));
    ui.keys("/im");
    show(&mut ui, with(|s| s.stories.clear()));
    ui.keys("p");

    assert!(ui.shows("filter=<>"), "{}", ui.text());
}

#[test]
fn an_item_without_a_name_of_its_own_can_be_gone_too() {
    let mut ui = list(snapshot(), &[pr(999), ItemRef::Run(999)]);
    ui.key(ENTER);
    assert_eq!(ui.bottom().trim(), "#999 isn't there any more.");
    ui.keys("j");
    ui.key(ENTER);
    assert_eq!(ui.bottom().trim(), "This run isn't there any more.");
}

#[test]
fn a_tab_that_is_gone_gives_way_to_the_first() {
    let alone = |sessions: bool| {
        with(|s| {
            s.stories.clear();
            if !sessions {
                s.sessions.clear();
            }
        })
    };
    let mut ui = detail(alone(true), pr(88));
    ui.keys("3");
    assert_eq!(open_tab(&ui), "3 Agent");
    show(&mut ui, alone(false));

    assert_eq!(open_tab(&ui), "1 Overview");
}

#[test]
fn a_change_on_its_way_is_marked_in_the_title() {
    let pending = with(|s| s.pending.push(StoryKey("PAY-142".into())));

    assert!(detail(pending, story(142)).shows("PAY-142 …  Retry failed"));
}

#[test]
fn new_data_keeps_the_tab_and_the_position() {
    let mut ui = detail(snapshot(), story(142));
    ui.keys("4");
    ui.read();
    ui.keys("jjjjjjjjjj");
    let before = cursor(&ui);
    assert!(!before.trim_matches(['▌', ' ']).is_empty(), "{}", ui.text());

    // A file more above, and another item first.
    show(&mut ui, with(|s| s.stories.reverse()));
    let (ask, at) = ui
        .looks_for(now() + SignedDuration::from_secs(20))
        .expect("a new question");
    let answer = wait(cruisectl::demo::ports(now()).github.look(&at));
    let mut content = answer.expect("the changes");
    files(|files| {
        let first = FileChange {
            path: "README.md".into(),
            ..files[2].clone()
        };
        files.insert(0, first);
    })(&mut content);
    let answer = Ok(Box::new(content));
    ui.app.on_message(ToUi::Look { ask, at, answer });

    assert_eq!(open_tab(&ui), "4 Changes");
    assert_eq!(cursor(&ui), before);
    ui.keys("gg");
    assert!(ui.shows("4 files"), "{}", ui.text());
}

#[test]
fn a_resized_window_keeps_the_position() {
    let mut ui = detail(snapshot(), story(142));
    ui.keys("4G");
    let before = cursor(&ui);
    ui.size = (120, 60);
    ui.buffer();
    ui.size = (80, 24);

    assert_eq!(cursor(&ui), before);
}

#[test]
fn every_tab_keeps_its_own_position() {
    let mut ui = detail(snapshot(), story(142));
    ui.keys("4");
    ui.read();
    ui.keys("jjj");
    let before = ui.text();
    ui.keys("2G4");

    assert_eq!(ui.text(), before);
}

#[test]
fn moving_scrolls_and_stops_at_both_ends() {
    let mut ui = detail(snapshot(), story(142));
    ui.keys("4");
    ui.read();
    let top = ui.text();
    ui.keys("k");
    assert_eq!(ui.text(), top);

    ui.keys("G");
    let bottom = ui.text();
    assert_ne!(bottom, top);
    ui.keys("jj");
    assert_eq!(ui.text(), bottom);
    ui.keys("gg");
    assert_eq!(ui.text(), top);
    ui.ctrl('d');
    assert_ne!(ui.text(), top);
    ui.ctrl('u');
    assert_eq!(ui.text(), top);
}

#[test]
fn the_top_lists_the_keys_that_work() {
    let mut ui = detail(two_prs(), story(142));
    // The tabs stand right below, so their key goes first without room.
    assert!(!hints(&ui).contains("Next tab"), "{}", hints(&ui));
    assert!(hints(&ui).contains("Esc Back"), "{}", hints(&ui));
    assert!(!hints(&ui).contains("Next change"));
    for description in ["Start an agent", "Approve", "Edit your", "Open in the"] {
        assert!(!hints(&ui).contains(description), "{}", hints(&ui));
    }

    ui.size = (160, 45);
    assert!(hints(&ui).contains("Tab Next tab"), "{}", hints(&ui));
    ui.keys("4");
    ui.read();
    assert!(hints(&ui).contains("Next change"), "{}", hints(&ui));
    let ui = detail(snapshot(), ItemRef::Run(2));
    assert!(!hints(&ui).contains("Next tab"), "{}", hints(&ui));
}

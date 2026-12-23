//! The sessions of the coding agents side by side.

use cruisectl::domain::*;

use super::detail_support::*;
use super::support::*;

const NOTE: &str = "Recorded output. Live terminals come later.";

fn agents(snapshot: Snapshot, size: (u16, u16)) -> Ui {
    let mut ui = Ui::showing(snapshot);
    ui.size = size;
    ui.command(":agents");
    ui
}

#[test]
fn a_wide_window_shows_sessions_side_by_side() {
    let ui = agents(snapshot(), (100, 30));
    let heads = &body(&ui)[0];

    assert!(heads.contains("PAY-151  Add rate limit"), "{heads}");
    assert!(heads.contains("PAY-148  Fix date parsing"), "{heads}");
    assert!(body(&ui)[1].contains("claude   ● working   12m"));
    assert!(body(&ui)[1].contains("copilot   ● working   4m"));
    assert!(ui.shows("pub struct RateLimit {"));
    assert!(ui.shows("The test crosses the change to summer time."));
    assert!(ui.shows(NOTE));
    assert!(ui.shows("1 of 3"), "{}", ui.text());

    assert!(agents(snapshot(), (160, 45)).shows("PAY-142  Retry failed webhooks"));
}

#[test]
fn a_narrow_window_shows_one_session() {
    let mut ui = agents(snapshot(), (99, 30));
    assert!(ui.shows("PAY-151"));
    assert!(!ui.shows("PAY-148"), "{}", ui.text());
    assert!(ui.shows(NOTE));

    ui.ctrl('w');
    ui.keys("l");
    assert!(ui.shows("PAY-148") && !ui.shows("PAY-151"));
    assert!(ui.shows("2 of 3"));
    ui.ctrl('w');
    ui.keys("h");
    assert!(ui.shows("PAY-151"));
    ui.ctrl('w');
    ui.keys("h");
    assert!(ui.shows("PAY-151"));
}

#[test]
fn the_panes_follow_the_chosen_session() {
    let mut ui = agents(snapshot(), (100, 30));
    for _ in 0..4 {
        ui.ctrl('w');
        ui.keys("l");
    }

    assert!(ui.shows("PAY-148") && ui.shows("PAY-142"), "{}", ui.text());
    assert!(!ui.shows("PAY-151"));
    assert!(ui.shows("3 of 3"));
}

#[test]
fn only_the_chosen_pane_has_a_cursor() {
    let mut ui = agents(snapshot(), (100, 30));
    let cursors = |ui: &Ui| ui.text().matches('▌').count();
    assert_eq!(cursors(&ui), 1);
    ui.ctrl('w');
    ui.keys("l");

    assert_eq!(cursors(&ui), 1);
    let line = body(&ui).into_iter().find(|line| line.contains('▌'));
    let line = line.expect("a cursor");
    assert!(line.chars().position(|c| c == '▌') > Some(45), "{line}");
}

#[test]
fn each_session_keeps_its_position() {
    let long = with(|s| {
        for session in &mut s.sessions {
            session.output = (1..=99).map(|n| format!("row {n}\n")).collect();
        }
    });
    let mut ui = agents(long, (80, 24));
    assert!(ui.shows("row 99"), "{}", ui.text());
    ui.keys("gg");
    assert!(ui.shows("row 1") && !ui.shows("row 99"));

    ui.ctrl('w');
    ui.keys("l");
    assert!(ui.shows("row 99"));
    ui.ctrl('w');
    ui.keys("h");
    assert!(!ui.shows("row 99"), "{}", ui.text());
}

#[test]
fn the_choice_stays_with_its_session() {
    let mut ui = agents(snapshot(), (80, 24));
    ui.ctrl('w');
    ui.keys("l");
    show(&mut ui, with(|s| s.sessions.reverse()));
    assert!(ui.shows("PAY-148"), "{}", ui.text());

    show(
        &mut ui,
        with(|s| s.sessions.retain(|s| s.story.0 != "PAY-148")),
    );
    assert!(ui.shows("PAY-142"), "{}", ui.text());
}

#[test]
fn enter_opens_the_story_of_the_session() {
    let mut ui = agents(snapshot(), (80, 24));
    ui.key(ENTER);

    assert!(ui.shows("1 Overview"), "{}", ui.text());
    assert!(ui.shows("PAY-151  Add rate limit"));
    let before = ui.text();
    ui.key(ESC);
    assert_ne!(ui.text(), before);
    assert!(ui.shows("1 of 3"));
}

#[test]
fn a_session_without_its_story_opens_the_pull_request() {
    let s = with(|s| {
        s.stories.clear();
        s.sessions.retain(|session| session.story.0 == "PAY-142");
    });
    let mut ui = agents(s, (80, 24));
    assert!(ui.shows("PAY-142"), "{}", ui.text());
    ui.key(ENTER);

    assert!(ui.shows("#88  Retry failed webhooks"), "{}", ui.text());
    assert!(ui.shows("1 Overview   3 Agent   4 Changes"));
}

#[test]
fn the_filter_leaves_matching_sessions() {
    let mut ui = agents(snapshot(), (160, 45));
    ui.keys("/copil");
    ui.key(ENTER);
    assert!(ui.shows("PAY-148") && !ui.shows("PAY-151"), "{}", ui.text());
    assert!(ui.shows("Filter: copil"));

    ui.keys("/nobody");
    assert!(ui.shows("Nothing matches."), "{}", ui.text());
    ui.key(ESC);
    assert!(ui.shows("PAY-151"));
}

#[test]
fn without_sessions_it_says_so() {
    let mut ui = agents(quiet_snapshot(), (80, 24));
    assert!(ui.shows("No agent is working yet."), "{}", ui.text());
    let before = body(&ui);
    ui.keys("jG");
    ui.key(ENTER);

    assert_eq!(body(&ui), before);
}

#[test]
fn a_question_is_shown_with_the_output() {
    let s = with(|s| session_in(s, 151).state = SessionState::Waiting(Why::asks("Which one?")));
    let ui = agents(s, (80, 24));

    assert!(ui.shows("? asks you"), "{}", ui.text());
    assert!(ui.shows("Which one?"), "{}", ui.text());
}

#[test]
fn the_top_lists_only_keys_that_work() {
    let ui = agents(snapshot(), (120, 24));

    assert!(!hints(&ui).contains("Take over"), "{}", hints(&ui));
    assert!(hints(&ui).contains("Enter Open"), "{}", hints(&ui));
}

#[test]
fn the_output_is_cleaned_and_kept_as_recorded() {
    let s = with(|s| {
        session_in(s, 151).output = "**bold** <b>\n    \u{1b}[31mred\u{1b}[0m\n".into();
    });
    let ui = agents(s, (80, 24));

    assert!(ui.shows("**bold** <b>"), "{}", ui.text());
    assert!(ui.shows("    [31mred[0m"), "{}", ui.text());
}

#[test]
fn the_top_lists_the_filter_and_how_to_clear_it() {
    let mut ui = agents(snapshot(), (160, 45));
    assert!(hints(&ui).contains("/ Filter"), "{}", hints(&ui));
    assert!(!hints(&ui).contains("Esc"), "{}", hints(&ui));

    ui.keys("/zzz");
    ui.key(ENTER);
    assert!(hints(&ui).contains("Esc Back   / Filter"), "{}", hints(&ui));
}

#[test]
fn a_small_window_always_offers_to_open_the_story() {
    let mut ui = agents(snapshot(), (80, 24));
    let shown = |ui: &Ui, keys: &str| assert!(hints(ui).starts_with(keys), "{}", hints(ui));
    ui.ctrl('w');
    ui.keys("h");
    shown(&ui, " / Filter   Enter Open   Ctrl+w l Right pane   :");
    ui.ctrl('w');
    ui.keys("l");
    shown(&ui, " / Filter   Enter Open   …");
    ui.ctrl('w');
    ui.keys("l");
    shown(&ui, " / Filter   Enter Open   Ctrl+w h Left pane   :");
    ui.keys("/PAY");
    ui.key(ENTER);
    shown(&ui, " Esc Back   / Filter   Enter Open   …");
}

#[test]
fn without_a_match_there_is_no_pane_to_go_to() {
    let mut ui = agents(snapshot(), (80, 24));
    ui.keys("/zzz");
    ui.key(ENTER);
    for key in ["h", "l"] {
        ui.keys(key);
        assert_eq!(ui.bottom(), " There is no pane there.", "{key}");
    }
}

fn account(site: &str, email: &str) -> JiraAccount {
    JiraAccount {
        site: site.into(),
        email: email.into(),
        board: 7,
    }
}

/// Both sites have a story with this key.
#[test]
fn a_session_of_another_site_is_listed_with_it_and_belongs_to_no_story() {
    let s = with(|s| {
        s.account = Some(account("shop.example", "alex@shop.example"));
        s.sessions.retain(|x| x.story.0 == "PAY-151");
        s.sessions[0].account = Some(account("other.example", "alex@shop.example"));
    });

    let mut ui = agents(s.clone(), (100, 30));
    assert!(ui.shows("PAY-151 at other.example"), "{}", ui.text());
    assert!(!ui.shows("Add rate limit"), "{}", ui.text());
    ui.key(ENTER);
    assert!(!ui.shows("1 Overview"), "{}", ui.text());

    let text = "No agent has worked on this story yet.";
    assert!(tab(s.clone(), story(151), "3").shows(text));
    let mut ui = Ui::showing(s);
    ui.size = (160, 50);
    ui.command(":board");
    assert!(
        ui.shows("PAY-151") && !ui.shows("claude works"),
        "{}",
        ui.text()
    );
}

#[test]
fn a_session_of_another_login_says_whose_it_is_and_belongs_to_its_story() {
    let s = with(|s| {
        s.account = Some(account("shop.example", "alex@shop.example"));
        s.sessions.retain(|x| x.story.0 == "PAY-151");
        s.sessions[0].account = Some(account("Shop.Example", "sam@shop.example"));
    });

    let mut ui = agents(s, (100, 30));

    assert!(
        ui.shows("PAY-151 as sam@shop.example  Add rate"),
        "{}",
        ui.text()
    );
    ui.key(ENTER);
    assert!(ui.shows("1 Overview"), "{}", ui.text());
}

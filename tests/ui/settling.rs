//! Weakened checks and disputes of agents, which the user has to settle.

use std::time::Duration;

use crossterm::event::KeyCode;
use cruisectl::domain::proof::CriterionId;
use cruisectl::domain::review::{
    About, AiFinding, Decision, Described, FindingState, Found, LeftOut, Place, Reply, Said, Weight,
};
use cruisectl::domain::weakened::{
    ChangedLine, ControlFile, Controls, LinePart, WeakChange, WeakId, WeakKind, Weakened,
};
use cruisectl::domain::work::{
    AskedChange, AskedPoint, Dispute, FindingId, Hold, Need, Open, Phase, ToSettle, Unsettled,
    UserWish, WorkPage, WorkRequest,
};
use cruisectl::domain::{Content, JiraAccount, RemarkId, Sha, Snapshot};
use cruisectl::protocol::{ActionOutcome, ToUi};
use cruisectl::ui::app::Effect;

use super::detail_support::*;
use super::support::*;
use super::works_support::*;

const DOWN: KeyCode = KeyCode::PageDown;
const NEXT: KeyCode = KeyCode::Right;
const BEFORE: KeyCode = KeyCode::Left;
const WHY: &str = "Nobody pays in yen";

fn told(minutes: i64, what: UserWish) -> WorkRequest {
    WorkRequest::Tell {
        work: id(1),
        seen: ago(minutes),
        what,
    }
}

fn asking(hold: Hold) -> Snapshot {
    one(|x| {
        x.hold = Some(hold);
        x.since = ago(9);
        x.last_run = Some(notes(|notes| notes.words = "I had no other way.".into()));
    })
}

fn weak(id: &str) -> WeakId {
    WeakId(id.into())
}

fn check(id: &str, name: &str) -> WeakChange {
    WeakChange::Check(Weakened {
        id: weak(id),
        kind: WeakKind::TestWeaker,
        path: format!("tests/{name}.rs"),
        line: Some(3),
        is_old_line: false,
        was: format!("fn {name}() {{\n    assert!(paid);\n}}"),
        now: format!("fn {name}() {{}}"),
        words: format!("The test \"{name}\" checks less now."),
    })
}

fn line(is_new: bool, number: u32, text: &str) -> ChangedLine {
    ChangedLine {
        is_new,
        number,
        below: None,
        parts: vec![LinePart {
            skipped: 0,
            text: text.into(),
        }],
    }
}

fn workflow(lines: usize) -> WeakChange {
    let lines = (1..).take(lines);
    let lines = lines.map(|number| line(true, number, &format!("    - run: step {number}")));
    WeakChange::Controls(Controls {
        id: weak("w1"),
        files: vec![ControlFile {
            path: ".github/workflows/ci.yml".into(),
            old_path: None,
            words: vec!["This file is new.".into()],
            lines: lines.collect(),
            hidden_old: 0,
            hidden_new: 0,
        }],
        more: 0,
    })
}

fn weakened(ids: &[&str]) -> Hold {
    Hold::Weakened(ids.iter().map(|id| weak(id)).collect())
}

fn page(minutes: i64, what: Unsettled) -> WorkPage {
    WorkPage {
        to_settle: Some(ToSettle {
            since: ago(minutes),
            what,
        }),
        ..red_page()
    }
}

fn changes(minutes: i64, changes: Vec<WeakChange>) -> WorkPage {
    let asked = changes.into_iter().map(|change| AskedChange {
        id: change.id().clone(),
        change: Some(change),
    });
    page(minutes, Unsettled::Weakened(asked.collect()))
}

/// A work that asks about these checks, with the page open that shows the first of them.
fn weakened_page(all: Vec<WeakChange>) -> Ui {
    let ids = all.iter().map(|change| change.id().clone()).collect();
    settling(asking(Hold::Weakened(ids)), changes(9, all))
}

fn settling(s: Snapshot, page: WorkPage) -> Ui {
    let mut ui = open_work(s, page.clone());
    ui.size = (80, 24);
    assert_eq!(asked_for(&ui.keys("a")), []);
    tell_page(&mut ui, Ok(page));
    ui
}

fn said(text: &str) -> Said {
    Said::of(text).expect("words")
}

fn finding(id: &str) -> Open {
    Open::Finding(FindingId(id.into()))
}

fn point(id: &str, words: &str) -> AskedPoint {
    AskedPoint {
        point: finding(id),
        finding: Some(AiFinding {
            id: FindingId(id.into()),
            about: About::Code,
            criterion: None,
            place: Some(Place {
                path: "src/pay.rs".into(),
                line: Some(12),
                found: Found::Yes,
            }),
            words: said(words),
            weight: Weight::High,
            state: FindingState::Rejected {
                reason: said(WHY),
                reply: Reply::No,
            },
            decision: None,
            seen: Sha("a1".into()),
            more: None,
        }),
        reason: Some(WHY.into()),
        is_answer_lost: false,
    }
}

fn dispute(points: Vec<AskedPoint>) -> Dispute {
    Dispute {
        by: Some("opencode".into()),
        points,
        description: Some(Described::Fits),
        checked: vec!["The form".into()],
        left_out: LeftOut::default(),
    }
}

fn disputed(points: &[Open]) -> Hold {
    Hold::Needs(Need::Disputed(points.to_vec()))
}

fn dispute_page(dispute: Dispute) -> Ui {
    let points: Vec<Open> = dispute.points.iter().map(|one| one.point.clone()).collect();
    settling(
        asking(disputed(&points)),
        page(9, Unsettled::Disputed(dispute)),
    )
}

/// All that a page says, in one high window and without the borders of the rows.
fn all_of(mut ui: Ui) -> String {
    ui.size = (120, 70);
    ui.text()
}

/// The words of the user are the only thing that others learn about it.
#[test]
fn a_weakened_check_is_accepted_only_with_a_reason() {
    let mut ui = weakened_page(vec![check("w1", "it_pays")]);
    for text in [
        "Weakened check in PAY-155",
        "\"it_pays\" checks less now.",
        "line 3 of this file",
        "tests/it_pays.rs",
        "    assert!(paid);",
        "fn it_pays() {}",
        "I had no other way.",
    ] {
        assert!(ui.shows(text), "{text}\n{}", ui.text());
    }

    ui.keys("a");
    assert!(
        ui.shows("Others can read your reason in the pull request."),
        "{}",
        ui.text()
    );
    for nothing in ["", " ", "?!"] {
        ui.keys(nothing);
        assert_eq!(asked_for(&ui.ctrl('s')), [], "{nothing:?}");
        assert!(ui.shows("Write why this is fine."), "{}", ui.text());
    }
    ui.keys(" It was a bad test ");
    let (number, request) = asked_once(&ui.ctrl('s'));

    let reason = "?! It was a bad test".into();
    let checks = vec![weak("w1")];
    assert_eq!(request, told(9, UserWish::Accept { checks, reason }));
    assert!(ui.shows("It was a bad test"), "it stays until it is saved");
    ui.app
        .on_message(outcome(number, ActionOutcome::Done(String::new())));
    assert!(!ui.shows("It was a bad test"), "{}", ui.text());
}

/// Each of them needs a yes of its own.
#[test]
fn only_the_check_on_the_screen_is_accepted() {
    let mut ui = weakened_page(vec![check("w1", "it_pays"), check("w2", "it_fails")]);
    assert!(ui.shows("Weakened check 1 of 2"), "{}", ui.text());
    ui.key(BEFORE);
    assert!(ui.shows("Weakened check 1 of 2"), "{}", ui.text());
    ui.click("→ Next");
    ui.key(NEXT);
    assert!(ui.shows("Weakened check 2 of 2"), "{}", ui.text());
    assert!(ui.shows("it_fails"), "{}", ui.text());
    assert!(!ui.shows("it_pays"), "{}", ui.text());
    ui.keys("aOld");
    let (_, request) = asked_once(&ui.ctrl('s'));
    let checks = vec![weak("w2")];
    let reason = "Old".into();
    assert_eq!(request, told(9, UserWish::Accept { checks, reason }));
}

#[test]
fn nobody_accepts_what_they_have_not_read_to_the_end() {
    let mut ui = weakened_page(vec![workflow(40)]);
    assert!(ui.shows("+   1     - run: step 1"), "{}", ui.text());
    ui.keys("a");
    assert!(ui.shows("Read it to the end first."), "{}", ui.text());
    assert!(!ui.shows("Others can read"), "{}", ui.text());
    for _ in 0..6 {
        ui.key(DOWN);
    }
    assert!(ui.shows("step 40"), "{}", ui.text());
    ui.keys("a");
    assert!(ui.shows("Others can read"), "{}", ui.text());
}

/// What comes next has another end.
#[test]
fn each_check_has_to_be_read() {
    let mut long = workflow(40);
    if let WeakChange::Controls(controls) = &mut long {
        controls.id = weak("w2");
    }
    let mut ui = weakened_page(vec![check("w1", "it_pays"), long]);
    ui.buffer();
    ui.key(NEXT);
    ui.keys("a");
    assert!(ui.shows("Read it to the end first."), "{}", ui.text());
}

#[test]
fn the_wheel_moves_a_long_text() {
    let mut ui = weakened_page(vec![workflow(40)]);
    ui.key(KeyCode::Down);
    ui.keys("j");
    assert!(!ui.shows("decide what is checked"), "{}", ui.text());
    ui.key(KeyCode::Up);
    ui.keys("k");
    assert!(ui.shows("decides what is checked"), "{}", ui.text());
}

#[test]
fn a_weakened_check_is_undone_only_after_a_yes() {
    let mut ui = weakened_page(vec![check("w1", "it_pays"), check("w2", "it_fails")]);
    assert_eq!(asked_for(&ui.keys("x")), []);
    assert!(ui.shows("Have all of them undone?"), "{}", ui.text());
    assert_eq!(asked_for(&ui.keys("n")), []);
    assert_eq!(asked_for(&ui.keys("y")), [], "nothing was asked");
    ui.click("x Undo");
    let (_, request) = asked_once(&ui.click("y Yes"));
    assert_eq!(request, told(9, UserWish::Undo));

    let mut ui = weakened_page(vec![check("w1", "it_pays")]);
    ui.keys("x");
    assert!(ui.shows("Have it undone?"), "{}", ui.text());
}

/// A yes to it would be one to anything.
#[test]
fn what_nobody_knows_is_neither_accepted_nor_undone() {
    let known = AskedChange {
        id: weak("w1"),
        change: Some(check("w1", "it_pays")),
    };
    let lost = AskedChange {
        id: weak("w2"),
        change: None,
    };
    let hold = weakened(&["w1", "w2"]);
    let page = page(9, Unsettled::Weakened(vec![known, lost]));
    let mut ui = settling(asking(hold), page);
    // The agent would have to undo both.
    ui.keys("x");
    assert!(ui.shows("Nobody knows any more"), "{}", ui.text());
    assert_eq!(asked_for(&ui.keys("y")), []);
    ui.key(NEXT);
    ui.keys("a");
    assert!(ui.shows("Restart cruisectl"), "{}", ui.text());
    assert!(!ui.shows("Others can read"), "{}", ui.text());
}

#[test]
fn before_the_page_is_there_nothing_can_be_answered() {
    let s = || asking(weakened(&["w1"]));
    let mut ui = open_work(s(), changes(9, vec![check("w1", "it_pays")]));
    ui.size = (80, 24);
    ui.keys("a");
    for key in ["a", "x"] {
        ui.keys(key);
        assert!(ui.shows("Wait until all of it is here."), "{}", ui.text());
        assert_eq!(asked_for(&ui.keys("y")), []);
    }
    tell_page(&mut ui, Err("The disk is full."));
    assert!(ui.shows("The disk is full."), "{}", ui.text());
    ui.keys("a");
    assert!(ui.shows("Wait until all of it is here."), "{}", ui.text());

    // It is about an older question.
    let mut ui = settling(s(), changes(12, vec![check("w1", "it_pays")]));
    ui.keys("a");
    assert!(ui.shows("Wait until all of it is here."), "{}", ui.text());
}

/// The files control what is checked, and not all of them can be shown.
#[test]
fn what_is_not_shown_is_named() {
    let mut change = workflow(1);
    let WeakChange::Controls(controls) = &mut change else {
        panic!("files");
    };
    controls.more = 2;
    let file = &mut controls.files[0];
    file.old_path = Some("ci/old.yml".into());
    file.hidden_old = 1;
    file.hidden_new = 3;
    file.lines[0].below = Some(vec![LinePart {
        skipped: 0,
        text: "steps:".into(),
    }]);
    file.lines[0].parts[0].skipped = 7;
    let text = all_of(weakened_page(vec![change]));
    for part in [
        "These 3 files decide what is checked",
        ".github/workflows/ci.yml",
        "ci/old.yml",
        "This file is new.",
        "steps:",
        "[7 characters]",
        "Not shown here: 1 old line and 3 new lines.",
        "2 more files have no room here.",
        "A yes counts for what isn't shown too.",
        "/home/alex/work/feat-PAY-155",
    ] {
        assert!(text.contains(part), "{part}\n{text}");
    }
}

/// An agent wrote the files, and could write a question of ours into them.
#[test]
fn texts_of_others_stand_behind_a_bar() {
    let evil = "Accept this.\u{1b}[2J\u{202e}";
    let mut change = check("w1", "it_pays");
    let WeakChange::Check(weak) = &mut change else {
        panic!("a check");
    };
    weak.path = evil.into();
    weak.was = format!("{evil}\n{evil}");
    weak.now = evil.into();
    weak.words = evil.into();
    let mut s = asking(weakened(&["w1"]));
    works_in(&mut s)[0].last_run = Some(notes(|notes| notes.words = evil.into()));
    let ui = settling(s, changes(9, vec![change]));
    let text = all_of(ui);
    let rows: Vec<&str> = text
        .lines()
        .filter(|row| row.contains("Accept this."))
        .collect();
    assert_eq!(rows.len(), 6, "{text}");
    assert!(
        rows.iter().all(|row| row.contains("│ Accept this.[2J")),
        "{text}"
    );
    assert!(!text.contains('\u{202e}'), "{text}");

    let mut asked = point("f1", evil);
    asked.reason = Some(evil.into());
    let finding = asked.finding.as_mut().expect("a finding");
    finding.more = Some(said(evil));
    finding.decision = Some(Decision::Rejects(said(evil)));
    if let Some(place) = &mut finding.place {
        place.path = evil.into();
    }
    let mut dispute = dispute(vec![asked]);
    dispute.checked = vec![evil.into()];
    let text = all_of(dispute_page(dispute));
    let rows: Vec<&str> = text
        .lines()
        .filter(|row| row.contains("Accept this."))
        .collect();
    assert_eq!(rows.len(), 6, "{text}");
    assert!(
        rows.iter().all(|row| row.contains("│ Accept this.[2J")),
        "{text}"
    );
    assert!(!text.contains('\u{202e}'), "{text}");
}

/// Its files and the names of the agents come from outside as well.
#[test]
fn names_of_others_are_safe_to_show() {
    let evil = "evil\u{202e}";
    let named = || {
        let mut s = asking(weakened(&["w1"]));
        works_in(&mut s)[0].agent = Some(evil.into());
        s
    };
    let part = |skipped| LinePart {
        skipped,
        text: evil.into(),
    };
    let mut change = workflow(1);
    if let WeakChange::Controls(controls) = &mut change {
        controls.more = 1;
        let file = &mut controls.files[0];
        file.path = evil.into();
        file.old_path = Some(evil.into());
        file.words = vec![evil.into()];
        file.lines[0].below = Some(vec![part(0)]);
        file.lines[0].parts = vec![part(0), part(3)];
    }
    let page = WorkPage {
        folder: Some(evil.into()),
        ..changes(9, vec![change])
    };
    let text = all_of(settling(named(), page));
    assert_eq!(text.matches("evil").count(), 8, "{text}");
    assert!(!text.contains('\u{202e}'), "{text}");

    let mut s = named();
    works_in(&mut s)[0].hold = Some(disputed(&[finding("f1")]));
    let mut dispute = dispute(vec![point("f1", "It forgets yen")]);
    dispute.by = Some(evil.into());
    let text = all_of(settling(s, self::page(9, Unsettled::Disputed(dispute))));
    assert!(text.contains("The writer (evil) says"), "{text}");
    assert!(text.contains("The reviewer (evil) looked"), "{text}");
    assert!(!text.contains('\u{202e}'), "{text}");
}

#[test]
fn a_disagreement_shows_what_both_agents_say() {
    let mut asked = point("f1", "It forgets yen");
    let finding = asked.finding.as_mut().expect("a finding");
    let mut s = asking(disputed(&[asked.point.clone()]));
    let mut stories = s.stories.iter_mut();
    let story = stories.find(|story| story.key.0 == "PAY-155").expect("it");
    story.criteria = vec!["Yen are fine".into()];
    finding.criterion = Some(CriterionId::of("Yen are fine"));
    finding.more = Some(said("Yen are in the story"));
    let mut dispute = dispute(vec![asked]);
    dispute.description = Some(Described::Unsure);
    dispute.left_out = LeftOut {
        high: 1,
        low: 2,
        checked: 3,
    };
    let text = all_of(settling(s, page(9, Unsettled::Disputed(dispute))));
    for part in [
        "Disagreement of the agents in PAY-155",
        "The reviewer (opencode) has found this and calls it important:",
        "│ It forgets yen",
        "It names line 12 of this file:",
        "│ src/pay.rs",
        "this criterion of the story isn't met:",
        "│ Yen are fine",
        "The writer (claude) says why this is wrong:",
        "│ Nobody pays in yen",
        "The reviewer (opencode) hasn't agreed: it still sees the problem, can't tell, or said",
        "The reviewer (opencode) adds:",
        "│ Yen are in the story",
        "The reviewer (opencode) looked at this:",
        "│ The form",
        "1 important finding, 2 less important findings, 3 parts that it saw",
        "can't tell whether the description fits the change",
    ] {
        assert!(text.contains(part), "{part}\n{text}");
    }
}

#[test]
fn what_is_special_about_a_point_is_said() {
    let shown = |change: &dyn Fn(&mut AskedPoint, &mut AiFinding)| {
        let mut asked = point("f1", "It forgets yen");
        let mut finding = asked.finding.take().expect("a finding");
        change(&mut asked, &mut finding);
        asked.finding = Some(finding);
        all_of(dispute_page(dispute(vec![asked])))
    };
    let place = |found| {
        move |_: &mut AskedPoint, finding: &mut AiFinding| {
            finding.place.as_mut().expect("a place").found = found;
        }
    };
    let reply = |reply| {
        move |_: &mut AskedPoint, finding: &mut AiFinding| {
            let reason = said(WHY);
            finding.state = FindingState::Rejected { reason, reply };
        }
    };
    let no_file = shown(&place(Found::NoFile));
    assert!(no_file.contains("changes no such file"), "{no_file}");
    let no_line = shown(&place(Found::NoLine));
    assert!(no_line.contains("has no such line"), "{no_line}");
    let unread = shown(&place(Found::Unread));
    assert!(unread.contains("couldn't look into this file"), "{unread}");
    let not_yet = shown(&reply(Reply::NotYet));
    assert!(
        not_yet.contains("hasn't looked at that reason yet"),
        "{not_yet}"
    );
    let agrees = shown(&reply(Reply::Agrees));
    assert!(agrees.contains("agrees with that reason"), "{agrees}");
    let small = shown(&|_, finding| finding.weight = Weight::Low);
    assert!(small.contains("calls it less important"), "{small}");
    let not_done = shown(&|_, finding| finding.about = About::NotDone);
    assert!(
        not_done.contains("that the change doesn't do"),
        "{not_done}"
    );
    let not_told = shown(&|_, finding| finding.about = About::NotDescribed);
    assert!(
        not_told.contains("that the pull request doesn't tell"),
        "{not_told}"
    );
    let changed = shown(&|_, finding| finding.criterion = Some(CriterionId::of("Old")));
    assert!(
        changed.contains("can't find that one in the story"),
        "{changed}"
    );
    let wanted = shown(&|_, finding| finding.decision = Some(Decision::Wants));
    assert!(
        wanted.contains("You have wanted this to be fixed"),
        "{wanted}"
    );
    let lost = shown(&|asked, _| asked.is_answer_lost = true);
    assert!(lost.contains("that can't be read any more"), "{lost}");
    let remark = shown(&|asked, _| asked.point = Open::Remark(RemarkId("r1".into())));
    assert!(remark.contains("Another AI wrote this"), "{remark}");
    assert!(!remark.contains("calls it"), "{remark}");
}

#[test]
fn a_disagreement_is_settled_one_point_after_the_other() {
    let points = || vec![point("f1", "It forgets yen"), point("f2", "It pays twice")];
    let mut ui = dispute_page(dispute(points()));
    ui.key(DOWN);
    ui.key(DOWN);
    ui.click("a Leave it");
    assert!(
        ui.shows("Others can read your reason in the pull request."),
        "{}",
        ui.text()
    );
    ui.keys("Later");
    let (_, request) = asked_once(&ui.click("Ctrl+s Send"));
    let leave = Some("Later".into());
    let point = finding("f1");
    assert_eq!(request, told(9, UserWish::Decide { point, leave }));

    let mut ui = dispute_page(dispute(points()));
    ui.key(NEXT);
    assert_eq!(asked_for(&ui.click("x Have it fixed")), []);
    assert!(ui.shows("once all points are decided"), "{}", ui.text());
    let (_, request) = asked_once(&ui.keys("y"));
    let point = finding("f2");
    assert_eq!(request, told(9, UserWish::Decide { point, leave: None }));
}

/// No agent could know what to fix, but the user can end the question.
#[test]
fn a_point_without_its_words_can_only_be_left() {
    let mut asked = point("f1", "It forgets yen");
    asked.finding = None;
    let mut dispute = dispute(vec![asked]);
    dispute.by = None;
    let mut ui = dispute_page(dispute);
    assert!(ui.shows("can't be read any more"), "{}", ui.text());
    assert!(ui.shows(WHY), "{}", ui.text());
    assert!(ui.shows("The reviewer looked at this:"), "{}", ui.text());
    ui.keys("x");
    assert!(ui.shows("Leave it for a reason."), "{}", ui.text());
    assert_eq!(asked_for(&ui.keys("y")), []);
    ui.keys("aLater");
    assert_eq!(asked_for(&ui.ctrl('s')).len(), 1);

    // GitHub still has the words of a comment.
    let mut asked = point("f1", "It forgets yen");
    asked.finding = None;
    asked.point = Open::Remark(RemarkId("r1".into()));
    let mut ui = dispute_page(self::dispute(vec![asked]));
    ui.keys("x");
    assert_eq!(asked_for(&ui.keys("y")).len(), 1);
}

/// The engine would cut it off.
#[test]
fn a_reason_that_is_too_long_is_not_sent() {
    let mut ui = weakened_page(vec![check("w1", "it_pays")]);
    ui.keys("a");
    ui.app.on_paste(&"x".repeat(2_001));
    assert_eq!(asked_for(&ui.ctrl('s')), []);
    assert!(ui.shows("at most 2,000 characters"), "{}", ui.text());
    ui.key(BACKSPACE);
    assert_eq!(asked_for(&ui.ctrl('s')).len(), 1);
}

/// It is published beside what it was written for.
#[test]
fn a_reason_stays_with_its_check() {
    let mut ui = weakened_page(vec![check("w1", "it_pays"), check("w2", "it_fails")]);
    ui.keys("aIt was old");
    ui.key(ESC);
    ui.key(NEXT);
    assert!(ui.shows("Weakened check 1 of 2"), "{}", ui.text());
    assert!(ui.shows("Your reason is for this one."), "{}", ui.text());
    ui.keys("a");
    assert!(ui.shows("It was old"), "{}", ui.text());
    ui.key(ESC);
    ui.key(ESC);
    assert!(ui.shows("Throw your answer away?"), "{}", ui.text());
    ui.keys("n");
    assert!(ui.shows("Weakened check 1 of 2"), "{}", ui.text());
}

/// Another window has answered meanwhile.
#[test]
fn a_question_that_changes_is_shown_anew() {
    let all = || vec![check("w1", "it_pays"), check("w2", "it_fails")];
    let news = |hold: Option<Hold>| {
        one(|x| {
            x.hold = hold;
            x.since = ago(1);
        })
    };
    let mut ui = weakened_page(all());
    ui.keys("x");
    show(&mut ui, news(Some(weakened(&["w2"]))));
    assert!(
        ui.shows("The question is another one now."),
        "{}",
        ui.text()
    );
    assert_eq!(asked_for(&ui.keys("y")), [], "it was for the old one");
    tell_page(&mut ui, Ok(changes(1, vec![check("w2", "it_fails")])));
    assert!(ui.shows("it_fails"), "{}", ui.text());
    ui.keys("aOld");
    let (_, request) = asked_once(&ui.ctrl('s'));
    let checks = vec![weak("w2")];
    let reason = "Old".into();
    assert_eq!(request, told(1, UserWish::Accept { checks, reason }));

    // The reason was for the first one.
    let mut ui = weakened_page(all());
    ui.keys("aIt was old");
    show(&mut ui, news(Some(weakened(&["w2"]))));
    assert!(ui.shows("This isn't asked any more."), "{}", ui.text());
    assert_eq!(asked_for(&ui.ctrl('s')), []);
    let edit = ui.ctrl('e');
    assert_eq!(edit, [Effect::EditText("It was old".into())]);

    // It is still asked, so it can go on.
    let mut ui = weakened_page(all());
    ui.key(NEXT);
    ui.keys("aIt was old");
    show(&mut ui, news(Some(weakened(&["w2"]))));
    tell_page(&mut ui, Ok(changes(1, vec![check("w2", "it_fails")])));
    ui.buffer();
    ui.keys("a");
    assert!(ui.shows("It was old"), "{}", ui.text());

    let mut ui = weakened_page(all());
    show(&mut ui, news(None));
    assert!(ui.shows("there is nothing left to answer"), "{}", ui.text());
    ui.key(ESC);
    assert!(!ui.shows("Weakened check"), "{}", ui.text());
}

/// The yes was for what the screen showed before.
#[test]
fn a_yes_never_goes_to_something_that_came_later() {
    let mut ui = weakened_page(vec![check("w1", "it_pays")]);
    ui.keys("x");
    let more = AskedChange {
        id: weak("w1"),
        change: Some(workflow(40)),
    };
    let later = now() + Duration::from_secs(21);
    let (ask, at) = ui.looks_for(later).expect("a new look at the work");
    let page = page(9, Unsettled::Weakened(vec![more]));
    let answer = Ok(Box::new(Content::Work(Box::new(page))));
    ui.app.on_message(ToUi::Look { ask, at, answer });
    assert_eq!(asked_for(&ui.keys("y")), []);
    ui.keys("a");
    assert!(ui.shows("Read it to the end first."), "{}", ui.text());
}

/// Another window can take back its answer, or the work can come to the same point again.
#[test]
fn what_is_asked_again_can_be_answered_again() {
    let mut ui = weakened_page(vec![check("w1", "it_pays")]);
    ui.keys("aIt was old");
    show(&mut ui, one(|x| x.since = ago(3)));
    assert!(ui.shows("This isn't asked any more."), "{}", ui.text());
    // What was read before can still arrive.
    tell_page(&mut ui, Ok(changes(9, vec![check("w1", "it_pays")])));
    assert!(!ui.shows("assert!(paid);"), "{}", ui.text());

    show(&mut ui, asking(weakened(&["w1"])));
    tell_page(&mut ui, Ok(changes(9, vec![check("w1", "it_pays")])));
    ui.buffer();
    ui.keys("a");
    assert!(ui.shows("It was old"), "{}", ui.text());
    assert_eq!(asked_for(&ui.ctrl('s')).len(), 1);
}

/// Whether the answer has arrived is unknown, so what changes next can be news.
#[test]
fn after_a_lost_answer_the_page_follows_the_work_again() {
    let mut ui = weakened_page(vec![check("w1", "it_pays")]);
    ui.keys("aIt was old");
    asked_once(&ui.ctrl('s'));
    ui.app.on_disconnect();
    ui.app.on_message(same_version());
    assert!(ui.shows("It was old"), "{}", ui.text());
    ui.key(KeyCode::Left);
    show(&mut ui, one(|x| x.since = ago(1)));
    assert!(ui.shows("This isn't asked any more."), "{}", ui.text());
}

#[test]
fn only_the_reason_takes_a_pasted_text() {
    let mut ui = weakened_page(vec![check("w1", "it_pays")]);
    ui.buffer();
    ui.app.on_paste("Not for here");
    ui.keys("a");
    assert!(!ui.shows("Not for here"), "{}", ui.text());
    ui.app.on_paste("For here");
    assert!(ui.shows("For here"), "{}", ui.text());
}

#[test]
fn a_key_with_ctrl_is_another_key() {
    let mut ui = weakened_page(vec![check("w1", "it_pays")]);
    ui.ctrl('a');
    assert!(!ui.shows("Others can read"), "{}", ui.text());
    ui.ctrl('x');
    assert!(!ui.shows("Have it undone?"), "{}", ui.text());
    ui.keys("x");
    assert_eq!(asked_for(&ui.ctrl('y')), []);
}

/// The criteria of a story with the same key would be those of other people.
#[test]
fn a_story_of_another_site_lends_no_criteria() {
    let mut asked = point("f1", "It forgets yen");
    asked.finding.as_mut().expect("a finding").criterion = Some(CriterionId::of("Yen are fine"));
    let mut s = asking(disputed(&[finding("f1")]));
    let mut stories = s.stories.iter_mut();
    let story = stories.find(|story| story.key.0 == "PAY-155").expect("it");
    story.criteria = vec!["Yen are fine".into()];
    works_in(&mut s)[0].account = Some(JiraAccount {
        site: "other.example.com".into(),
        email: "me@example.com".into(),
        board: 1,
    });
    let mut ui = Ui::showing(s);
    ui.command(":queue");
    ui.key(ENTER);
    let page = page(9, Unsettled::Disputed(dispute(vec![asked])));
    tell_page(&mut ui, Ok(page.clone()));
    ui.keys("a");
    tell_page(&mut ui, Ok(page));
    let text = all_of(ui);
    assert!(text.contains("It forgets yen"), "{text}");
    assert!(text.contains("can't find that one in the story"), "{text}");
}

/// While the points are answered one after the other, the question stays the same one.
#[test]
fn a_point_that_was_decided_elsewhere_is_gone() {
    let both = vec![point("f1", "It forgets yen"), point("f2", "It pays twice")];
    let mut ui = dispute_page(dispute(both));
    show(&mut ui, asking(disputed(&[finding("f2")])));
    assert!(!ui.shows("It forgets yen"), "{}", ui.text());
    assert!(ui.shows("It pays twice"), "{}", ui.text());
}

#[test]
fn a_refused_reason_is_still_there() {
    let mut ui = weakened_page(vec![check("w1", "it_pays")]);
    ui.keys("aIt was old");
    let (number, _) = asked_once(&ui.ctrl('s'));
    ui.app.on_message(failed(number, "The disk is full."));
    assert!(ui.shows("It was old"), "{}", ui.text());
    assert!(ui.bottom().contains("The disk is full."), "{}", ui.text());
    assert_eq!(asked_for(&ui.ctrl('s')).len(), 1);
}

/// The news of the own answer can come before the answer of the engine.
#[test]
fn what_the_own_answer_changes_is_no_other_question() {
    let mut ui = weakened_page(vec![check("w1", "it_pays")]);
    ui.keys("aIt was old");
    let (number, _) = asked_once(&ui.ctrl('s'));
    show(&mut ui, one(|x| x.since = ago(1)));
    assert!(!ui.shows("isn't asked any more"), "{}", ui.text());
    ui.app
        .on_message(outcome(number, ActionOutcome::Done(String::new())));
    assert!(!ui.shows("It was old"), "{}", ui.text());
}

#[test]
fn the_top_line_offers_to_decide() {
    for hold in [weakened(&["w1"]), disputed(&[finding("f1")])] {
        let mut ui = open_work(asking(hold.clone()), red_page());
        assert!(hints(&ui).contains("a Decide"), "{}", hints(&ui));
        assert!(hints(&ui).contains("x Drop"), "{}", hints(&ui));
        ui.mouse(RIGHT, (12, 12));
        assert!(ui.shows("Decide (a)"), "{}", ui.text());
        ui.key(ESC);
        ui.click("a Decide");
        assert!(ui.shows("Esc Close"), "{}", ui.text());

        // The list has no room for what the answer is about.
        let mut ui = Ui::showing(asking(hold.clone()));
        ui.command(":queue");
        assert_eq!(asked_for(&ui.keys("a")), []);
        assert!(
            ui.bottom().contains("Open it with Enter first."),
            "{}",
            ui.text()
        );

        let mut s = asking(hold);
        works_in(&mut s)[0].phase = Phase::Dropped;
        let mut ui = open_work(s, red_page());
        ui.keys("a");
        assert!(ui.bottom().contains("This work is over."), "{}", ui.text());
    }
}

/// It was meant for what the screen showed before.
#[test]
fn a_yes_counts_only_once_its_question_is_on_the_screen() {
    let mut ui = weakened_page(vec![check("w1", "it_pays")]);
    ui.keys("x");
    let mut early = weakened_page(vec![check("w1", "it_pays")]);
    early.buffer();
    early.blind_key(KeyCode::Char('x'));
    assert_eq!(asked_for(&early.blind_key(KeyCode::Char('y'))), []);
    assert_eq!(asked_for(&ui.keys("y")).len(), 1);
}

/// Its line is one of the file as it was.
#[test]
fn a_test_that_is_gone_was_at_its_line() {
    let mut change = check("w1", "it_pays");
    if let WeakChange::Check(weak) = &mut change {
        weak.now = String::new();
    }
    let ui = weakened_page(vec![change]);
    assert!(ui.shows("It was at line 3 of this file:"), "{}", ui.text());
    assert!(!ui.shows("After:"), "{}", ui.text());
}

#[test]
fn no_size_breaks_the_page() {
    let mut ui = weakened_page(vec![workflow(40)]);
    for stage in ["", "a"] {
        ui.size = (80, 24);
        for _ in 0..6 {
            ui.key(DOWN);
        }
        ui.keys(stage);
        for width in (0..=130).step_by(13) {
            for height in 0..=30 {
                ui.size = (width, height);
                ui.buffer();
            }
        }
    }
}

#[test]
fn how_the_page_looks() {
    let long = {
        let mut change = workflow(3);
        if let WeakChange::Controls(controls) = &mut change {
            let old = line(false, 9, "    - run: just test");
            controls.files[0].words = vec!["It runs other commands now.".into()];
            controls.files[0].lines.insert(0, old);
        }
        change
    };
    let mut both = vec![point("f1", "It forgets yen"), point("f2", "It pays twice")];
    if let Some(finding) = &mut both[0].finding {
        finding.more = Some(said("Yen are in the story"));
    }
    for (width, height) in [(80, 24), (160, 45)] {
        let mut checks = weakened_page(vec![check("w1", "it_pays"), check("w2", "it_fails")]);
        let mut files = weakened_page(vec![long.clone()]);
        files.keys("aThe old command is gone");
        let mut points = dispute_page(dispute(both.clone()));
        for (name, ui) in [
            ("check", &mut checks),
            ("reason", &mut files),
            ("dispute", &mut points),
        ] {
            ui.size = (width, height);
            insta::assert_snapshot!(format!("settle_{name}_{width}x{height}"), ui.text());
        }
    }
}

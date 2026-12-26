//! What an agent does with a story by itself, in the tab Agent.

use cruisectl::domain::work::{
    Change, Hold, HowEnded, LeftOver, Need, Open, OrderId, Phase, Step, TestsEnd, Waiting, Why,
    WorkPage,
};
use cruisectl::domain::{JiraAccount, PrId, Snapshot, StoryKey, Subject};
use jiff::SignedDuration;

use super::detail_support::*;
use super::support::*;
use super::works_support::*;

fn tab_of(s: Snapshot, number: u32) -> String {
    open_tab(&detail(s, story(number)))
}

/// The number of the first line that has the text.
fn line_of(ui: &Ui, text: &str) -> usize {
    let line = ui.lines().iter().position(|line| line.contains(text));
    line.unwrap_or_else(|| panic!("no {text:?} in\n{}", ui.text()))
}

/// The rows as one text, so that a line break doesn't matter.
fn words(ui: &Ui) -> String {
    let text = ui.text().replace('│', " ");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn a_story_opens_on_its_agent_when_its_work_asks() {
    assert_eq!(tab_of(one(|_| {}), 155), "3 Agent");
    assert_eq!(tab_of(one(|x| x.hold = Some(Hold::Paused)), 155), "3 Agent");
    // Even if somebody waits for an answer in its pull request.
    let with_pr = |change: fn(&mut cruisectl::domain::work::WorkView)| {
        one(|x| {
            x.story = StoryKey("PAY-133".into());
            x.phase = Phase::Checking;
            x.pr = Some(pr_id(83));
            change(x);
        })
    };
    assert_eq!(tab_of(with_pr(|_| {}), 133), "5 Review");
    let asks = with_pr(|x| x.hold = Some(asks_about_tests()));
    assert_eq!(tab_of(asks, 133), "3 Agent");
    let stuck = with_pr(|x| x.trouble = Some("The disk is full.".into()));
    assert_eq!(tab_of(stuck, 133), "3 Agent");
}

#[test]
fn a_work_shows_who_does_what_and_where() {
    let s = one(|x| x.since = ago(8));
    let ui = open_work(s, WorkPage::default());

    for text in [
        "claude",
        "● working",
        "8m",
        "shop/billing-api",
        "building the story",
    ] {
        assert!(ui.shows(text), "{text}\n{}", ui.text());
    }
    assert!(ui.shows("feat/PAY-155"), "{}", ui.text());
}

#[test]
fn a_question_shows_the_whole_reason() {
    let why = format!(
        "The push was refused: {}and that is all.",
        "word ".repeat(40)
    );
    let ui = open_work(one(|x| x.hold = Some(push_failed(&why))), red_page());

    assert!(ui.shows("? asks you"), "{}", ui.text());
    assert!(
        words(&ui).contains("Fix the cause and go on."),
        "{}",
        ui.text()
    );
    assert!(words(&ui).contains("and that is all."), "{}", ui.text());
}

/// The words of a short one are all in the question.
#[test]
fn a_short_reason_is_there_only_once() {
    let ui = open_work(
        one(|x| x.hold = Some(push_failed("The disk is full"))),
        red_page(),
    );

    assert_eq!(ui.places_of("The disk is full").len(), 1, "{}", ui.text());
}

#[test]
fn every_wish_in_a_question_is_whole() {
    let long = |word: &str| format!("{}{word}", "x ".repeat(80));
    let open = |number, text| Open::Wish {
        id: OrderId(number),
        text,
    };
    let open = vec![open(1, long("one")), open(2, long("two"))];
    let hold = Hold::Needs(Need::RoundsUsed(open));
    let ui = open_work(one(|x| x.hold = Some(hold)), red_page());

    assert!(words(&ui).contains("x one"), "{}", ui.text());
    assert!(words(&ui).contains("x two"), "{}", ui.text());
}

#[test]
fn after_three_red_runs_it_says_what_was_kept_from_the_tests() {
    let mut ui = open_work(one(|x| x.hold = Some(asks_about_tests())), red_page());
    ui.size = (80, 24);

    for text in [
        "The tests failed 3 times in a row.",
        "just test",
        "exit code 101",
        "It wanted to reach db.example.com",
    ] {
        assert!(words(&ui).contains(text), "{text}\n{}", ui.text());
    }
    ui.size = (80, 90);
    assert!(ui.shows("error: no route to host"), "{}", ui.text());
    // Before what matters less for the answer.
    assert!(
        line_of(&ui, "Last tests") < line_of(&ui, "Branch"),
        "{}",
        ui.text()
    );
}

#[test]
fn every_end_of_the_tests_has_words() {
    let cases = [
        (TestsEnd::Passed, "✓ passed"),
        (TestsEnd::Code(1), "✗ failed with exit code 1"),
        (TestsEnd::Signal, "✗ were ended from outside"),
        (TestsEnd::TimeUp, "✗ took too long"),
        (TestsEnd::NotRun, "? didn't start"),
    ];
    for (how, text) in cases {
        let mut page = red_page();
        page.tests.as_mut().expect("tests").how = how;
        let ui = open_work(one(|_| {}), page);
        assert!(ui.shows(text), "{text}\n{}", ui.text());
    }
}

#[test]
fn without_a_command_nobody_has_tested_anything() {
    let mut page = red_page();
    let tests = page.tests.as_mut().expect("tests");
    tests.command = None;
    tests.how = TestsEnd::Passed;
    let ui = open_work(one(|_| {}), page);

    assert!(
        words(&ui).contains("Your settings name no test command"),
        "{}",
        ui.text()
    );
    assert!(!ui.shows("✓ passed"), "{}", ui.text());
}

#[test]
fn the_newest_step_comes_first_with_how_it_ended() {
    let ui = open_work(one(|x| x.hold = Some(asks_about_tests())), red_page());

    let testing = line_of(&ui, "! testing");
    let building = line_of(&ui, "✓ building the story");
    assert!(testing < building, "{}", ui.text());
    assert!(building < line_of(&ui, "✓ planning"), "{}", ui.text());
    let line = &ui.lines()[testing];
    assert!(line.contains("30m") && line.contains("3m 2s"), "{line}");
    assert!(line.contains("$0.20"), "{line}");
    assert!(ui.shows("the tests failed"), "{}", ui.text());
}

#[test]
fn an_end_that_nobody_knows_is_not_called_fine() {
    let page = WorkPage {
        steps: vec![
            past(
                1,
                Step::Folder,
                Some(HowEnded::Failed("no space left".into())),
            ),
            past(2, Step::Push, Some(HowEnded::Unknown)),
            past(3, Step::Build, None),
        ],
        earlier: 12,
        ..WorkPage::default()
    };
    let is_busy = one(|x| x.step = Some(Step::Build));
    let ui = open_work(is_busy, page.clone());
    assert!(ui.shows("● building the story"), "{}", ui.text());
    assert!(ui.shows("? pushing the branch"), "{}", ui.text());
    assert!(ui.shows("✗ making the work folder"), "{}", ui.text());
    assert!(ui.shows("no space left"), "{}", ui.text());
    assert!(ui.shows("12 earlier steps"), "{}", ui.text());

    // Nothing runs any more.
    let ui = open_work(one(|x| x.hold = Some(Hold::Paused)), page);
    assert!(ui.shows("? building the story"), "{}", ui.text());
    assert!(!ui.shows("● building"), "{}", ui.text());
}

/// The engine ended in the middle of the first one, and nobody has seen what became of it.
#[test]
fn only_the_newest_step_can_be_the_one_that_runs() {
    let page = WorkPage {
        steps: vec![past(1, Step::Build, None), past(2, Step::Build, None)],
        ..WorkPage::default()
    };
    let ui = open_work(one(|x| x.step = Some(Step::Build)), page);

    let running = line_of(&ui, "● building the story");
    assert!(
        running < line_of(&ui, "? building the story"),
        "{}",
        ui.text()
    );
    assert_eq!(ui.places_of("● building").len(), 1, "{}", ui.text());
}

#[test]
fn trouble_is_named_on_the_page_of_the_work() {
    let stuck = one(|x| x.trouble = Some("The disk is full.".into()));
    let ui = open_work(stuck, WorkPage::default());
    assert!(ui.shows("! The disk is full."), "{}", ui.text());
}

#[test]
fn a_plan_says_if_the_story_has_changed_since() {
    let mut page = red_page();
    let ui = open_work(one(|_| {}), page.clone());
    assert!(ui.shows("1. Add the amount."), "{}", ui.text());
    assert!(!ui.shows("changed since"), "{}", ui.text());

    page.plan.as_mut().expect("a plan").is_old = true;
    page.story_changed = Some(ago(5));
    let ui = open_work(one(|_| {}), page);
    assert!(ui.shows("The story has changed since."), "{}", ui.text());
    assert!(
        words(&ui).contains("Somebody changed it 5m ago"),
        "{}",
        ui.text()
    );
}

#[test]
fn a_price_that_is_not_complete_says_so() {
    let used = |price, is_complete| {
        let s = one(|x| x.spent = spent(price, is_complete));
        words(&open_work(s, WorkPage::default()))
    };
    let whole = used(Some(1_234_567), true);
    assert!(whole.contains("22m 5s"), "{whole}");
    assert!(whole.contains("41 turns"), "{whole}");
    assert!(whole.contains("$1.23"), "{whole}");
    assert!(!whole.contains("at least"), "{whole}");
    assert!(used(Some(1_234_567), false).contains("at least $1.23"));
    assert!(used(None, false).contains("price unknown"));
    // Less than a cent isn't nothing.
    assert!(used(Some(900), true).contains("less than $0.01"));
}

#[test]
fn it_says_what_the_agent_wanted_and_was_not_allowed_to() {
    let s = one(|x| {
        x.last_run = Some(notes(|notes| {
            notes.words = "I need the network.".into();
            notes.refused = vec!["Run curl".into()];
            notes.blocked = vec!["It wanted to reach evil.example.com".into()];
            notes.left_out = vec!["HTTPS_PROXY".into()];
            notes.about_login = Some("Log in for agents again.".into());
            notes.is_memory_open = true;
        }));
    });
    let ui = open_work(s, WorkPage::default());

    for text in [
        "I need the network.",
        "Run curl",
        "It wanted to reach evil.example.com",
        "HTTPS_PROXY",
        "Log in for agents again.",
        "Nothing limited its memory",
    ] {
        assert!(words(&ui).contains(text), "{text}\n{}", ui.text());
    }
}

#[test]
fn a_wait_says_since_when_and_until() {
    let wait = |until| {
        one(|x| {
            x.phase = Phase::Checking;
            x.wait = Some(Waiting {
                why: Why::ChecksRunning,
                since: ago(6),
                until,
            });
        })
    };
    let ui = open_work(wait(None), WorkPage::default());
    assert!(ui.shows("The checks are running"), "{}", ui.text());
    assert!(ui.shows("since 6m"), "{}", ui.text());
    let until = Some(now() + SignedDuration::from_mins(20));
    let ui = open_work(wait(until), WorkPage::default());
    assert!(ui.shows("for 20m more"), "{}", ui.text());
}

#[test]
fn until_the_answer_comes_it_says_that_it_loads() {
    let mut ui = detail(one(|x| x.hold = Some(asks_about_tests())), story(155));
    assert!(ui.shows("Loading..."), "{}", ui.text());
    assert!(ui.shows("The tests failed 3 times"), "{}", ui.text());
    assert_eq!(
        ui.looks_for(now()).expect("a question").1,
        Subject::Work(id(1))
    );
}

#[test]
fn what_cant_be_read_is_not_empty() {
    let mut ui = detail(one(|_| {}), story(155));
    tell_page(&mut ui, Err("The database is locked."));
    assert!(ui.shows("! The database is locked."), "{}", ui.text());
    assert!(!ui.shows("No step"), "{}", ui.text());

    let page = WorkPage {
        unread: vec!["2 steps can't be read any more.".into()],
        ..WorkPage::default()
    };
    let ui = open_work(one(|_| {}), page);
    assert!(
        ui.shows("! 2 steps can't be read any more."),
        "{}",
        ui.text()
    );
    assert!(!ui.shows("No step"), "{}", ui.text());
}

/// Otherwise the page of a work could be 20 seconds older than its question.
#[test]
fn news_about_a_work_are_read_at_once() {
    let mut ui = open_work(one(|_| {}), WorkPage::default());
    assert_eq!(ui.looks_for(now()), None);
    show(&mut ui, one(|_| {}));
    assert_eq!(ui.looks_for(now()), None);

    show(&mut ui, one(|x| x.hold = Some(asks_about_tests())));
    assert!(ui.shows("The tests failed 3 times"), "{}", ui.text());
    tell_page(&mut ui, Ok(red_page()));
    assert!(
        ui.shows("It wanted to reach db.example.com"),
        "{}",
        ui.text()
    );
}

#[test]
fn a_story_can_have_several_works() {
    let mut s = one(|x| x.repo = "shop/api".into());
    let mut other = works_in(&mut s)[0].clone();
    other.id = id(2);
    other.repo = "shop/web".into();
    other.hold = Some(asks_about_tests());
    works_in(&mut s).push(other);
    let mut ui = detail(s, story(155));
    ui.size = (80, 90);
    for _ in 0..2 {
        tell_page(&mut ui, Ok(red_page()));
    }

    assert_eq!(ui.places_of("just test").len(), 2, "{}", ui.text());
    // What needs the user comes first.
    assert!(
        line_of(&ui, "shop/web") < line_of(&ui, "shop/api"),
        "{}",
        ui.text()
    );
}

#[test]
fn the_same_key_of_another_site_is_another_story() {
    let s = one(|x| {
        x.account = Some(JiraAccount {
            site: "other.example.com".into(),
            email: "me@example.com".into(),
            board: 1,
        });
    });
    let ui = tab(s, story(155), "3");
    assert!(!ui.shows("building the story"), "{}", ui.text());
    assert!(
        ui.shows("No agent has worked on this story yet."),
        "{}",
        ui.text()
    );
}

#[test]
fn a_work_of_a_story_that_isnt_here_opens_from_my_work() {
    let s = one(|x| {
        x.story = StoryKey("PAY-999".into());
        x.hold = Some(push_failed("The disk is full"));
    });
    let mut ui = Ui::showing(s);
    ui.keys("/pay-999");
    ui.key(ENTER);
    ui.key(ENTER);

    assert_eq!(open_tab(&ui), "3 Agent", "{}", ui.text());
    assert!(ui.shows("PAY-999"), "{}", ui.text());
    assert!(ui.shows("The disk is full"), "{}", ui.text());
}

#[test]
fn the_overview_says_whose_turn_it_is() {
    let ui = tab(one(|x| x.step = Some(Step::Build)), story(155), "1");
    let lines = body(&ui).join("\n");
    assert!(lines.contains("claude"), "{lines}");
    assert!(lines.contains("building the story"), "{lines}");

    let ui = tab(one(|x| x.hold = Some(asks_about_tests())), story(155), "1");
    let you = body(&ui).into_iter().find(|line| line.contains("You"));
    let you = you.unwrap_or_else(|| panic!("{}", ui.text()));
    assert!(you.contains("Answer claude"), "{you}");
}

/// They come from stories, agents and GitHub.
#[test]
fn nothing_from_outside_reaches_the_terminal_as_it_is() {
    let bad = "\u{1b}[31m\u{202e}bad\u{7}";
    let s = one(|x| {
        x.branch = bad.into();
        x.agent = Some(bad.into());
        x.trouble = Some(bad.into());
        x.hold = Some(push_failed(bad));
        x.pr = Some(PrId {
            repo: bad.into(),
            number: 7,
        });
        x.last_run = Some(notes(|notes| notes.words = bad.into()));
    });
    let mut page = red_page();
    page.plan.as_mut().expect("a plan").text = bad.into();
    page.tests.as_mut().expect("tests").output = bad.into();
    page.unread = vec![bad.into()];
    let ui = open_work(s, page);

    let text = ui.text();
    assert!(text.contains("bad"), "{text}");
    assert!(!text.contains(['\u{1b}', '\u{202e}', '\u{7}']), "{text:?}");
}

#[test]
fn a_work_fits_into_every_window() {
    let long = "日本語 👨‍👩‍👧‍👦 e\u{301} ".repeat(30);
    let s = one(|x| {
        x.branch = long.clone();
        x.agent = Some(long.clone());
        x.repo = long.clone();
        x.hold = Some(push_failed(&long));
        x.last_run = Some(notes(|notes| notes.blocked = vec![long.clone()]));
    });
    let mut ui = open_work(s, red_page());
    for width in (0..=130).step_by(7) {
        for height in (0..=40).step_by(3) {
            ui.size = (width, height);
            ui.buffer();
        }
    }
}

#[test]
fn how_a_work_looks() {
    for (width, height) in [(80, 24), (160, 45)] {
        let mut ui = open_work(
            one(|x| {
                x.hold = Some(asks_about_tests());
                x.since = ago(27);
                x.spent = spent(Some(1_234_567), true);
            }),
            red_page(),
        );
        ui.size = (width, height);
        insta::assert_snapshot!(format!("work_{width}x{height}"), ui.text());
    }
}

#[test]
fn all_that_is_open_is_named() {
    let check = |name: &str| Open::Check {
        name: name.into(),
        run: None,
        job: None,
    };
    let need = Need::RoundsUsed(vec![check("lint"), check("deploy")]);
    let mut ui = open_work(one(|x| x.hold = Some(Hold::Needs(need))), red_page());
    for text in ["the check \"lint\"", "the check \"deploy\""] {
        assert!(ui.shows(text), "{text}\n{}", ui.text());
    }
    ui.keys("a");
    assert!(ui.shows("Please confirm"), "{}", ui.text());
    for text in ["the check \"lint\"", "the check \"deploy\""] {
        assert!(ui.shows(&format!("│ - {text}")), "{text}\n{}", ui.text());
    }
}

/// What a program wrote could look like the parts of our page.
#[test]
fn texts_of_others_have_a_bar_on_the_page() {
    let forged = "Reading.\n\nSteps  the newest first\n✓ testing";
    let mut page = red_page();
    page.plan.as_mut().expect("a plan").text = forged.into();
    page.tests.as_mut().expect("tests").output = forged.into();
    page.steps[0].end.as_mut().expect("an end").how = HowEnded::Failed(forged.into());
    let s = one(|x| {
        x.last_run = Some(notes(|notes| notes.words = forged.into()));
    });
    let ui = open_work(s, page);
    let places = |text: &str| {
        let lines = ui.lines().into_iter();
        let lines = lines.map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "));
        lines.filter(|line| line.contains(text)).count()
    };
    assert_eq!(places("│ Steps the newest first"), 4, "{}", ui.text());
    assert_eq!(places("Steps the newest first"), 5, "{}", ui.text());
}

#[test]
fn a_work_says_where_its_folder_is_and_what_an_ended_one_left_there() {
    let left = LeftOver {
        change: Change::Yes,
        ..LeftOver::default()
    };
    let s = |phase| {
        one(|x| {
            x.phase = phase;
            x.left = Some(left.clone());
        })
    };
    let ui = open_work(s(Phase::Dropped), red_page());
    assert!(
        ui.shows("Left behind: uncommitted changes"),
        "{}",
        ui.text()
    );
    assert!(ui.shows("/home/alex/work/feat-PAY-155"), "{}", ui.text());
    // As long as it goes on, nothing is left behind.
    let ui = open_work(s(Phase::Doing(Step::Build)), red_page());
    assert!(!ui.shows("Left behind"), "{}", ui.text());
    assert!(ui.shows("/home/alex/work/feat-PAY-155"), "{}", ui.text());
}

#[test]
fn as_long_as_nobody_knows_the_works_it_says_so() {
    let mut s = one(|_| {});
    s.works = None;
    let ui = tab(s.clone(), story(155), "3");
    assert!(
        ui.shows("It isn't known yet whether agents work"),
        "{}",
        ui.text()
    );
    let ui = tab(s, story(155), "1");
    assert!(ui.shows("Not known yet"), "{}", ui.text());
}

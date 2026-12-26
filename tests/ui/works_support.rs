//! Works of agents, and what the engine tells about one that somebody looks at.

use cruisectl::domain::work::Hold;
use cruisectl::domain::work::{
    HowEnded, Need, PastEnd, PastStep, Phase, RunNotes, SeenPlan, SeenTests, Spent, Step, TestsEnd,
    WorkId, WorkPage, WorkRequest, WorkView,
};
use cruisectl::domain::{Content, Snapshot, Subject};
use cruisectl::protocol::{ToEngine, ToUi};
use cruisectl::ui::app::Effect;
use jiff::Timestamp;
use uuid::Uuid;

use super::detail_support::*;
use super::support::*;

pub fn id(number: u128) -> WorkId {
    WorkId(Uuid::from_u128(number))
}

/// One work of an agent, on PAY-155 unless the change says something else. No session has
/// to do with it.
pub fn one(change: impl FnOnce(&mut WorkView)) -> Snapshot {
    let sprint = Snapshot {
        sessions: Vec::new(),
        ..real_snapshot()
    };
    let mut s = showing_works(sprint, &[("PAY-155", Phase::Doing(Step::Build), None)]);
    change(&mut works_in(&mut s)[0]);
    s
}

pub fn works_in(s: &mut Snapshot) -> &mut Vec<WorkView> {
    s.works.as_mut().expect("works")
}

pub fn push_failed(why: &str) -> Hold {
    let step = Step::Push;
    let why = why.into();
    Hold::Needs(Need::StepFailed { step, why })
}

pub fn asks_about_tests() -> Hold {
    Hold::Needs(Need::TestsRed)
}

pub fn past(number: u128, step: Step, end: Option<HowEnded>) -> PastStep {
    let began = ago(60 - i64::try_from(number).expect("small") * 10);
    let end = end.map(|how| PastEnd {
        at: began + jiff::SignedDuration::from_secs(182),
        how,
        spent: Some(spent(Some(200_000), true)),
    });
    PastStep {
        id: Uuid::from_u128(1000 + number),
        step,
        began,
        end,
    }
}

pub fn spent(micro_dollars: Option<u64>, is_price_complete: bool) -> Spent {
    Spent {
        seconds: 1_325,
        turns: Some(41),
        tokens: Some(90_000),
        micro_dollars,
        is_price_complete,
    }
}

/// What agents did for a story whose tests failed three times.
pub fn red_page() -> WorkPage {
    let failed = || Some(HowEnded::Found("the tests failed".into()));
    WorkPage {
        title: Some("Refund a part".into()),
        story_changed: None,
        steps: vec![
            past(1, Step::Plan, Some(HowEnded::Done)),
            past(2, Step::Build, Some(HowEnded::Done)),
            past(3, Step::Test, failed()),
        ],
        earlier: 0,
        plan: Some(SeenPlan {
            text: "1. Add the amount.\n2. Test it.".into(),
            at: ago(47),
            is_old: false,
        }),
        tests: Some(SeenTests {
            command: Some("just test".into()),
            how: TestsEnd::Code(101),
            output: "test refund ... FAILED\nerror: no route to host".into(),
            blocked: vec!["It wanted to reach db.example.com".into()],
            is_memory_open: false,
            at: ago(27),
        }),
        folder: Some("/home/alex/work/feat-PAY-155".into()),
        is_folder_unread: false,
        unread: Vec::new(),
    }
}

pub fn notes(change: impl FnOnce(&mut RunNotes)) -> RunNotes {
    let mut notes = RunNotes {
        step: Uuid::from_u128(1002),
        words: String::new(),
        refused: Vec::new(),
        blocked: Vec::new(),
        left_out: Vec::new(),
        about_login: None,
        is_memory_open: false,
    };
    change(&mut notes);
    notes
}

/// Answers the question about a work that the open view asks.
pub fn tell_page(ui: &mut Ui, page: Result<WorkPage, &str>) {
    tell_page_at(ui, now(), page);
}

/// The same, for a page that is read at this time.
pub fn tell_page_at(ui: &mut Ui, time: Timestamp, page: Result<WorkPage, &str>) {
    let (ask, at) = ui.looks_for(time).expect("a question about a work");
    assert!(matches!(at, Subject::Work(_)), "{at:?}");
    let answer = page.map(|page| Box::new(Content::Work(Box::new(page))));
    let answer = answer.map_err(String::from);
    ui.app.on_message(ToUi::Look { ask, at, answer });
}

/// The tab Agent of PAY-155 in a high window, with all that is known about its work.
pub fn open_work(s: Snapshot, page: WorkPage) -> Ui {
    let mut ui = detail(s, story(155));
    ui.size = (80, 90);
    ui.keys("3");
    tell_page(&mut ui, Ok(page));
    ui
}

/// Works in every state, of which three wait to begin: PAY-155 is the first of them, then
/// PAY-157 and PAY-158.
pub fn queue() -> Snapshot {
    let doing = Phase::Doing(Step::Build);
    let sprint = Snapshot {
        sessions: Vec::new(),
        ..real_snapshot()
    };
    let all = [
        ("PAY-158", Phase::Queued, None),
        ("PAY-151", doing, None),
        ("PAY-155", Phase::Queued, None),
        ("PAY-133", Phase::Checking, Some(asks_about_tests())),
        ("PAY-157", Phase::Queued, None),
        ("PAY-142", Phase::WithTeam, None),
        ("PAY-148", Phase::Merged, None),
        ("PAY-139", Phase::Dropped, None),
    ];
    let mut s = showing_works(sprint, &all);
    for (index, place) in [(0, 2), (2, 0), (4, 1)] {
        works_in(&mut s)[index].place = Some(place);
    }
    s
}

pub fn asked_for(effects: &[Effect]) -> Vec<(u64, WorkRequest)> {
    let asked = effects.iter().filter_map(|effect| match effect {
        Effect::Send(ToEngine::Work { id, request }) => Some((*id, (**request).clone())),
        _ => None,
    });
    asked.collect()
}

/// The only thing that was asked for, with its number.
pub fn asked_once(effects: &[Effect]) -> (u64, WorkRequest) {
    let mut asked = asked_for(effects);
    assert_eq!(asked.len(), 1, "{asked:?}");
    asked.remove(0)
}

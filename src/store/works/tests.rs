use rusqlite::ErrorCode;
use serde_json::json;

use super::*;
use crate::domain::samples::*;
use crate::domain::weakened::{
    Agreed, ChangedLine, ControlFile, Controls, LinePart, WeakChange, WeakKind, Weakened,
};
use crate::domain::work::*;
use crate::domain::{
    Fingerprint as StoryPrint, Readiness, ReadyAnswer, Sha, StoryDetails, StoryKey,
};
use crate::store::Copies;
use crate::store::tests::temp_store;

pub fn work_id(number: u128) -> WorkId {
    WorkId(Uuid::from_u128(number))
}

fn record(number: u128, step: Step) -> StepRecord {
    StepRecord {
        id: Uuid::from_u128(number),
        step,
        attempt: 2,
        before: Before {
            head: Some(sha()),
            tree: Some(Tree("t1".into())),
            conversation: Some(conversation()),
            told: points(),
        },
        began: at(3),
        is_left: true,
        is_stopped: true,
        is_counted: true,
        is_gone: true,
        why: Some("no".into()),
    }
}

fn queued(number: u128) -> Work {
    let branch = format!("feat/pay-{number}");
    Work::new(work_id(number), key(), "shop/pay".into(), branch, at(1))
}

/// Every field has something in it.
fn full() -> Work {
    Work {
        phase: Phase::Doing(Step::Fix),
        round: 2,
        step: Some(record(21, Step::Fix)),
        conversation: Some(conversation()),
        base: Some(Sha("b".into())),
        head: Some(sha()),
        pushed: Some(sha()),
        reviewed: Some(sha()),
        pr: Some(pr_id()),
        is_ready: true,
        is_finishing: true,
        open: points(),
        carried_out: vec![wish()],
        begun: vec![OrderId(1)],
        next_order: OrderId(3),
        rejected: vec![Rejection {
            point: wish(),
            reason: "It is on purpose".into(),
        }],
        past: vec![RoundMark {
            tree: Tree("t0".into()),
            failures: Vec::new(),
            has_fix: true,
        }],
        reruns: vec![Reruns {
            run: 5,
            times: 1,
            attempt: 1,
        }],
        spent: spent(),
        files: Files {
            folder: Folder::Unread {
                told: vec![OrderId(1)],
            },
            trees: vec![Tree("t0".into()), Tree("t1".into())],
            committed: Some(Tree("t0".into())),
            has_gap: true,
        },
        described: Some(sha()),
        waited: vec![Waited {
            why: Why::ChecksRunning,
            seconds: 60,
            looked: at(4),
        }],
        counts: Counts {
            steps: 9,
            failed: 1,
            red: 1,
            is_red: false,
            merges: 1,
            reviews: 1,
            is_merged: true,
            more: 1,
        },
        ..queued(1)
    }
}

fn beside() -> Beside {
    Beside {
        account: Some(account()),
        agent: Some("claude".into()),
        me: Some("a1".into()),
        earlier: Vec::new(),
        prices: vec![
            (Uuid::from_u128(77), PriceBefore::Known(5)),
            (Uuid::from_u128(78), PriceBefore::Unknown),
        ],
        sent: Some(SentDeed {
            step: Step::AskCopilot,
            head: Some(sha()),
            since: Some(at(5)),
        }),
        last_run: Some(run_notes()),
        told: None,
        weakened: None,
        check: None,
    }
}

/// Of the story with nothing around it, as the first versions saw it.
fn story_print() -> StoryPrint {
    let alone = StoryDetails {
        subtasks: Vec::new(),
        links: Vec::new(),
        attachments: Vec::new(),
        ..details()
    };
    StoryPrint::of(&stories()[0], &alone)
}

/// The user's word is there, or the story was ready.
fn checks() -> [StoryCheck; 3] {
    let story = Some(story_print());
    let word = CheckWord {
        question: Need::NotReady(ReadyAnswer {
            readiness: Readiness::Unclear("Nobody says who pays.".into()),
            questions: vec!["Who pays?".into()],
        }),
        answer: Some(OrderId(1)),
        at: at(7),
    };
    let answered = StoryCheck {
        story: story.clone(),
        word: Some(word),
        before: None,
    };
    let ready = StoryCheck {
        story,
        ..StoryCheck::default()
    };
    let has_begun = StoryCheck {
        before: Some(spent()),
        ..StoryCheck::default()
    };
    [answered, ready, has_begun]
}

fn told() -> ToldStory {
    ToldStory {
        title: "Pay by card".into(),
        print: story_print(),
        changed: Some(at(6)),
    }
}

/// One of each kind, and one that the user has agreed to.
fn weakened() -> Vec<SeenChange> {
    let gone = Weakened {
        id: WeakId("w1".into()),
        kind: WeakKind::TestGone,
        path: "tests/pay.rs".into(),
        line: Some(3),
        was: "fn it_pays()".into(),
        now: String::new(),
        words: "The test it_pays is gone.".into(),
    };
    let part = |text: &str| LinePart {
        skipped: 0,
        text: text.into(),
    };
    let workflow = ControlFile {
        path: ".github/workflows/ci.yml".into(),
        old_path: Some(".github/workflows/old.yml".into()),
        words: vec!["This file is in another place, or has another name.".into()],
        lines: vec![ChangedLine {
            is_new: true,
            number: 4,
            below: Some(vec![part("on:")]),
            parts: vec![part("push:")],
        }],
        hidden_old: 1,
        hidden_new: 2,
    };
    let controls = Controls {
        id: WeakId("w2".into()),
        files: vec![workflow],
        more: 2,
    };
    let agreed = Agreed {
        reason: "It was a bad test.".into(),
        at: at(5),
    };
    vec![
        SeenChange {
            change: WeakChange::Check(gone),
            agreed: Some(agreed),
        },
        SeenChange {
            change: WeakChange::Controls(controls),
            agreed: None,
        },
    ]
}

/// Every phase and every kind of question.
pub fn saved_works() -> Vec<SavedWork> {
    let first = SavedWork {
        work: full(),
        beside: beside(),
    };
    let waiting = Work {
        phase: Phase::Doing(Step::Build),
        wait: Some(Waiting {
            why: Why::UsageLimit,
            since: at(3),
            until: Some(at(9)),
        }),
        ..queued(2)
    };
    let phases = [
        Phase::Queued,
        Phase::Checking,
        Phase::Clean,
        Phase::WithTeam,
        Phase::Merged,
        Phase::Dropped,
    ];
    // They came later, and the rows of a sample never change.
    let is_new = |hold: &Hold| {
        matches!(
            hold,
            Hold::Needs(Need::Disputed(_) | Need::ReviewerLogin(_))
        )
    };
    let is_about_story =
        |hold: &Hold| matches!(hold, Hold::Needs(Need::NotReady(_) | Need::NotChecked(_)));
    let (about_story, others): (Vec<Hold>, Vec<Hold>) =
        holds().into_iter().partition(is_about_story);
    let (new, old): (Vec<Hold>, Vec<Hold>) = others.into_iter().partition(is_new);
    let held = old.into_iter().map(|hold| (Phase::Checking, Some(hold)));
    let about_story = about_story
        .into_iter()
        .zip(201..)
        .map(|(hold, number)| SavedWork {
            work: Work {
                phase: Phase::Doing(Step::Readiness),
                hold: Some(hold),
                ..queued(number)
            },
            beside: Beside::default(),
        });
    let rest = phases.into_iter().map(|phase| (phase, None)).chain(held);
    let rest = rest.zip(3..).map(|((phase, hold), number)| Work {
        phase,
        hold,
        ..queued(number)
    });
    let rest = std::iter::once(waiting).chain(rest).map(|work| SavedWork {
        work,
        beside: Beside::default(),
    });
    let with_checks = SavedWork {
        work: queued(100),
        beside: Beside {
            weakened: Some(weakened()),
            ..Beside::default()
        },
    };
    let read = SavedWork {
        work: Work {
            counts: Counts {
                is_red: true,
                ..Counts::default()
            },
            ..queued(37)
        },
        beside: Beside {
            told: Some(told()),
            ..beside()
        },
    };
    let new = new.into_iter().zip(101..).map(|(hold, number)| SavedWork {
        work: Work {
            phase: Phase::Checking,
            hold: Some(hold),
            ..queued(number)
        },
        beside: Beside::default(),
    });
    let works = std::iter::once(first).chain(rest);
    let checked = checks()
        .into_iter()
        .zip(301..)
        .map(|(check, number)| SavedWork {
            work: queued(number),
            beside: Beside {
                check: Some(check),
                ..Beside::default()
            },
        });
    let works = works
        .chain([with_checks, read])
        .chain(new)
        .chain(about_story);
    works.chain(checked).collect()
}

/// The beginning and the end of each kind of step.
pub fn step_lines() -> Vec<StepLine> {
    let tree = || Tree("t1".into());
    let answers = vec![
        Answer {
            point: wish(),
            how: Settled::Fixed,
        },
        Answer {
            point: undo(),
            how: Settled::Rejected("No".into()),
        },
    ];
    let done = |step, result| (step, StepResult::Said(StepEnd::Done(result)));
    let said = |end| (Step::Build, StepResult::Said(end));
    let steps = vec![
        done(
            Step::Folder,
            Yield::Folder {
                base: sha(),
                tree: tree(),
            },
        ),
        done(Step::Plan, Yield::Plan("First the form".into())),
        done(
            Step::Build,
            Yield::Files {
                tree: tree(),
                answers,
            },
        ),
        done(
            Step::Test,
            Yield::Tested {
                tree: tree(),
                passed: true,
            },
        ),
        done(Step::Commit, Yield::Commit(Some(sha()))),
        done(Step::Inspect, Yield::Inspected(vec![WeakId("w1".into())])),
        done(Step::Push, Yield::Pushed(sha())),
        done(Step::Open, Yield::Opened(pr_id())),
        done(Step::AskCopilot, Yield::Nothing),
        done(Step::Review, Yield::Reviewed),
        done(Step::Describe, Yield::Nothing),
        done(Step::Rerun { run: 5, attempt: 1 }, Yield::Nothing),
        done(Step::MergeMain, Yield::MergedMain(Merged::Nothing)),
        done(
            Step::MergeMain,
            Yield::MergedMain(Merged::Done {
                commit: sha(),
                tree: tree(),
            }),
        ),
        done(
            Step::MergeMain,
            Yield::MergedMain(Merged::Conflict {
                files: vec!["a.rs".into()],
                tree: tree(),
            }),
        ),
        done(Step::ReadFolder, Yield::Read(tree())),
        said(StepEnd::Failed {
            why: "no".into(),
            again: true,
        }),
        said(StepEnd::Limit(LimitKind::Time)),
        said(StepEnd::UsageLimit { until: Some(at(9)) }),
        said(StepEnd::Login("claude /login".into())),
        said(StepEnd::GaveUp("I can't".into())),
        said(StepEnd::Stalled),
        said(StepEnd::Stopped),
        (Step::Open, StepResult::Seen(Yield::Opened(pr_id()))),
        (Step::Push, StepResult::NotDone),
        (Step::Push, StepResult::ForeignCommit),
        (Step::Open, StepResult::ClosedPr(pr_id())),
        (Step::Test, StepResult::Unknown),
        (Step::Review, StepResult::Said(StepEnd::Unreachable)),
        done(
            Step::Readiness,
            Yield::Judged(ReadyAnswer {
                readiness: Readiness::Unclear("Nobody says who pays.".into()),
                questions: vec!["Who pays?".into()],
            }),
        ),
        done(Step::Readiness, Yield::NotJudged("no answer".into())),
        done(Step::Plan, Yield::Outdated),
    ];
    let lines = steps
        .into_iter()
        .zip(1..)
        .flat_map(|((step, result), number)| {
            let began = record(number, step);
            let ended = StepPart::Ended {
                result,
                spent: (number % 2 == 0).then(spent),
                at: at(8),
            };
            let id = began.id;
            [StepPart::Began(Box::new(began)), ended].map(|part| StepLine { step: id, part })
        });
    lines.collect()
}

pub fn notes() -> Vec<Note> {
    vec![
        Note {
            id: "n1".into(),
            version: 1,
            json: json!({"text": "A part is missing", "is_new": true}),
        },
        Note {
            id: "n2".into(),
            version: 7,
            json: json!(["a later version"]),
        },
    ]
}

/// The user's own word, and the rules'.
pub fn saved_ready() -> Vec<SavedReady> {
    let story = story_print();
    let mine = ReadyRecord::by_me(story.clone(), Readiness::Ready, at(5));
    let rules = ReadyRecord::by_rules(story, Readiness::TooBig("Split it.".into()), at(5));
    let saved = |(story, record): (&str, ReadyRecord)| SavedReady {
        site: account().site,
        story: StoryKey(story.into()),
        record,
    };
    let ready = Readiness::Ready.into();
    let agent = ReadyRecord::by_agent(story_print(), "Codex".into(), ready, Vec::new(), at(5));
    let agent = agent.with_repo("shop/pay");
    let read_at = agent.clone().with_updated(Some(at(4)));
    let all = [
        ("PAY-1", mine),
        ("PAY-2", rules),
        ("PAY-3", agent),
        ("PAY-4", read_at),
    ];
    all.map(saved).to_vec()
}

#[test]
fn a_work_comes_back_as_it_was_saved() {
    let (_dir, mut store) = temp_store();
    let works = saved_works();
    for saved in &works {
        store.save_work(saved, &[]).expect("save");
    }

    let loaded = store.works().expect("load");

    assert_eq!(loaded.items, works);
    assert_eq!(loaded.problems, Vec::<String>::new());
}

#[test]
fn a_work_is_there_once_with_its_newest_state() {
    let (_dir, mut store) = temp_store();
    let first = saved_works().remove(0);
    let later = SavedWork {
        work: Work {
            phase: Phase::Clean,
            ..first.work.clone()
        },
        beside: Beside::default(),
    };
    store.save_work(&first, &[]).expect("save");
    store.save_work(&later, &[]).expect("save again");

    assert_eq!(store.works().expect("load").items, [later]);
}

/// Its place is known without its text, so the user can be asked about it.
#[test]
fn a_damaged_work_is_a_question_and_not_lost() {
    let (_dir, mut store) = temp_store();
    let saved = saved_works().remove(0);
    store.save_work(&saved, &[]).expect("save");
    let sql = "UPDATE works SET work = 'private words'";
    store.conn.execute(sql, []).expect("damage");

    let loaded = store.works().expect("load");

    let [read] = &loaded.items[..] else {
        panic!("one work, not {}", loaded.items.len());
    };
    assert_eq!(read.work.place(), saved.work.place());
    let hold = &read.work.hold;
    assert!(matches!(hold, Some(Hold::Needs(Need::NotReadable(_)))));
    assert_eq!(read.beside, saved.beside);
}

/// What it lacks is unknown and not empty, so somebody has to say so.
#[test]
fn damage_beside_a_work_is_told_and_the_work_stays() {
    let (_dir, mut store) = temp_store();
    let saved = saved_works().remove(0);
    store.save_work(&saved, &[]).expect("save");
    let sql = "UPDATE works SET beside = 'private words'";
    store.conn.execute(sql, []).expect("damage");

    let loaded = store.works().expect("load");

    assert_eq!(loaded.items[0].work, saved.work);
    assert_eq!(loaded.items[0].beside, Beside::default());
    assert_eq!(loaded.problems, [NO_LOGIN, NO_NOTES]);
}

const NO_LOGIN: &str = "Could not read for which GitHub login 1 work may act. Nothing \
    is sent to GitHub there until you go on as the login that you have now. A work asks you \
    for that when it needs it.";
const NO_NOTES: &str = "Could not read some notes about 1 work, such as what its agent has \
    cost. What is lost counts as unknown from now on.";

/// All that is beside a work.
const PARTS: [&str; 10] = [
    "me", "earlier", "account", "agent", "prices", "sent", "last_run", "told", "weakened", "check",
];

fn lose(beside: &mut Beside, part: &str) {
    let none = Beside::default();
    match part {
        "me" => beside.me = none.me,
        "earlier" => beside.earlier = none.earlier,
        "account" => beside.account = none.account,
        "agent" => beside.agent = none.agent,
        "prices" => beside.prices = none.prices,
        "sent" => beside.sent = none.sent,
        "last_run" => beside.last_run = none.last_run,
        "told" => beside.told = none.told,
        "weakened" => beside.weakened = none.weakened,
        "check" => beside.check = none.check,
        _ => panic!("there is no {part}"),
    }
}

/// Without its login, for example, a work can't end at all.
#[test]
fn a_damaged_part_beside_a_work_takes_no_other_with_it() {
    let mut works = saved_works().into_iter();
    let has_all = |saved: &SavedWork| saved.beside.told.is_some() && saved.beside.me.is_some();
    let mut saved = works.rfind(has_all).expect("a work");
    saved.beside.weakened = Some(weakened());
    saved.beside.earlier = vec!["b2".into()];
    saved.beside.check = Some(checks()[0].clone());
    for part in PARTS {
        let mut expected = saved.beside.clone();
        lose(&mut expected, part);
        let problem = if part == "me" { NO_LOGIN } else { NO_NOTES };
        let (_dir, mut store) = temp_store();
        store.save_work(&saved, &[]).expect("save");
        let sql = "UPDATE works SET beside = json_set(beside, '$.' || ?1, 7)";
        store.conn.execute(sql, [part]).expect("damage");

        let loaded = store.works().expect("load");

        assert_ne!(expected, saved.beside, "{part} has something in it");
        assert_eq!(loaded.items[0].beside, expected, "{part}");
        assert_eq!(loaded.problems, [problem], "{part}");

        let sql = "UPDATE works SET beside = json_remove(beside, '$.' || ?1)";
        store.conn.execute(sql, [part]).expect("remove");
        let loaded = store.works().expect("load");
        assert_eq!(loaded.items[0].beside, expected, "{part} is only missing");
        assert_eq!(loaded.problems, Vec::<String>::new(), "{part}");
    }
}

#[test]
fn a_work_without_a_readable_id_is_counted() {
    let (_dir, store) = temp_store();
    let sql = "INSERT INTO works VALUES ('x', 'PAY-1', 'shop/pay', 'feat/pay-1', '{}', '{}')";
    store.conn.execute(sql, []).expect("insert");

    let loaded = store.works().expect("load");

    assert!(loaded.items.is_empty());
    let expected = "Could not read 1 work, so it was skipped.";
    assert_eq!(loaded.problems, [expected]);
    let lost = store.lost_works().expect("load");
    let (repo, branch) = ("shop/pay".into(), "feat/pay-1".into());
    assert_eq!(lost, [LostWork { repo, branch }]);
}

#[test]
fn the_price_of_a_conversation_is_only_known_if_it_was_saved() {
    let mut beside = Beside::default();
    let new = Conversation {
        is_started: false,
        ..conversation()
    };
    assert_eq!(beside.price_before(&new), PriceBefore::New);
    assert_eq!(beside.price_before(&conversation()), PriceBefore::Unknown);

    beside.set_price(conversation().id, PriceBefore::Known(1));
    beside.set_price(conversation().id, PriceBefore::Known(4));

    assert_eq!(beside.price_before(&conversation()), PriceBefore::Known(4));
    assert_eq!(beside.prices.len(), 1);
}

#[test]
fn the_steps_of_a_work_come_back_in_their_order() {
    let (_dir, mut store) = temp_store();
    let works = saved_works();
    let lines = step_lines();
    let (first, second) = lines.split_at(7);
    store.save_work(&works[0], first).expect("save");
    store
        .save_work(&works[1], &[other_line()])
        .expect("another");
    store.save_work(&works[0], second).expect("save");

    let loaded = store.work_steps(works[0].work.id).expect("load");

    assert_eq!(loaded.items, lines);
    assert_eq!(loaded.problems, Vec::<String>::new());
}

fn other_line() -> StepLine {
    StepLine {
        step: Uuid::from_u128(999),
        part: StepPart::Began(Box::new(record(999, Step::Plan))),
    }
}

/// A save can be tried again after an error that came too late.
#[test]
fn a_step_begins_and_ends_once() {
    let (_dir, mut store) = temp_store();
    let saved = saved_works().remove(0);
    let lines = &step_lines()[..2];
    let another_end = StepLine {
        step: lines[1].step,
        part: StepPart::Ended {
            result: StepResult::Unknown,
            spent: None,
            at: at(99),
        },
    };
    for lines in [lines, lines, &[another_end]] {
        store.save_work(&saved, lines).expect("save");
    }

    assert_eq!(store.work_steps(saved.work.id).expect("load").items, lines);
}

#[test]
fn nobody_can_change_the_steps() {
    let (_dir, mut store) = temp_store();
    let saved = saved_works().remove(0);
    let lines = &step_lines()[..2];
    store.save_work(&saved, lines).expect("save");

    for sql in [
        "UPDATE work_steps SET json = '{}'",
        "DELETE FROM work_steps",
        "INSERT OR REPLACE INTO work_steps VALUES (1, 'w', 's', 'began', '{}')",
    ] {
        let error = store.conn.execute(sql, []).expect_err(sql);
        assert!(error.to_string().contains("only added to"), "{error}");
    }
    let replace = "INSERT OR REPLACE INTO work_steps (work, step, part, json)
        SELECT work, step, part, '{}' FROM work_steps";
    store.conn.execute(replace, []).expect("nothing happens");
    assert_eq!(store.work_steps(saved.work.id).expect("load").items, lines);
}

#[test]
fn what_a_step_gives_besides_is_saved_with_its_end() {
    let (_dir, mut store) = temp_store();
    let saved = saved_works().remove(0);
    let [first, second] = [0, 1].map(|nth| notes().remove(nth));
    let both = [
        (NoteKind::Finding, first.clone()),
        (NoteKind::Proof, second.clone()),
    ];

    let lines = &step_lines()[..2];
    store.save_work_with(&saved, lines, &both).expect("save");

    let id = saved.work.id;
    assert_eq!(
        store.notes(NoteKind::Finding, id).expect("load").items,
        [first]
    );
    assert_eq!(
        store.notes(NoteKind::Proof, id).expect("load").items,
        [second]
    );
    assert_eq!(store.work_steps(id).expect("load").items, lines);
}

/// Or the next start would do a step again that it knows nothing about.
#[test]
fn a_full_disk_saves_neither_the_work_nor_its_step() {
    let (_dir, mut store) = temp_store();
    let saved = saved_works().remove(0);
    store.save_work(&saved, &[]).expect("save");
    let pages = "PRAGMA max_page_count = 1";
    store.conn.query_row(pages, [], |_| Ok(())).expect("limit");
    let later = SavedWork {
        work: Work {
            branch: "x".repeat(100_000),
            ..saved.work.clone()
        },
        beside: Beside::default(),
    };

    let error = store
        .save_work(&later, &step_lines())
        .expect_err("it is full");

    assert!(
        matches!(&error, StoreError::Database(error)
            if error.sqlite_error_code() == Some(ErrorCode::DiskFull)),
        "{error}"
    );
    let id = saved.work.id;
    assert_eq!(store.works().expect("load").items, [saved]);
    assert_eq!(store.work_steps(id).expect("load").items, []);
}

#[test]
fn the_logins_before_stay_known() {
    let mut beside = Beside::default();
    beside.act_for("a1");
    assert_eq!(beside.earlier, Vec::<String>::new());
    for me in ["b2", "b2", "c3", "a1"] {
        beside.act_for(me);
    }

    assert_eq!(beside.me.as_deref(), Some("a1"));
    assert_eq!(beside.earlier, ["b2", "c3"]);
}

#[test]
fn a_forgotten_work_leaves_only_its_steps() {
    let (_dir, mut store) = temp_store();
    let kinds = [NoteKind::Finding, NoteKind::Proof, NoteKind::Accepted];
    let works = &saved_works()[..2];
    for saved in works {
        store.save_work(saved, &[]).expect("save");
        for kind in kinds {
            let saved = store.save_notes(kind, saved.work.id, &notes());
            saved.expect("save");
        }
    }
    let [old, other] = [0, 1].map(|nth: usize| works[nth].work.id);
    let lines = &step_lines()[..2];
    store.save_work(&works[0], lines).expect("save");

    store.forget_work(old).expect("forget");

    assert_eq!(store.works().expect("load").items, works[1..]);
    for kind in kinds {
        assert_eq!(store.notes(kind, old).expect("load").items, []);
        assert_eq!(store.notes(kind, other).expect("load").items, notes());
    }
    assert_eq!(store.work_steps(old).expect("load").items, lines);
}

#[test]
fn notes_belong_to_one_work_and_one_kind() {
    let (_dir, mut store) = temp_store();
    let kinds = [NoteKind::Finding, NoteKind::Proof, NoteKind::Accepted];
    let notes = notes();
    for (kind, note) in kinds.into_iter().zip([&notes[0], &notes[1], &notes[0]]) {
        store
            .save_notes(kind, work_id(1), std::slice::from_ref(note))
            .expect("save");
    }
    let newer = Note {
        version: 2,
        json: json!(null),
        ..notes[0].clone()
    };
    store
        .save_notes(
            NoteKind::Finding,
            work_id(1),
            &[newer.clone(), notes[1].clone()],
        )
        .expect("save");

    let of = |kind, number| store.notes(kind, work_id(number)).expect("load").items;
    assert_eq!(of(NoteKind::Finding, 1), [newer, notes[1].clone()]);
    assert_eq!(of(NoteKind::Proof, 1), notes[1..]);
    assert_eq!(of(NoteKind::Accepted, 1), notes[..1]);
    assert_eq!(of(NoteKind::Finding, 2), []);
}

#[test]
fn a_note_that_can_not_be_read_is_still_named() {
    let (_dir, mut store) = temp_store();
    let kind = NoteKind::Finding;
    store.save_notes(kind, work_id(1), &notes()).expect("save");
    let id = notes()[0].id.clone();
    let damage = "UPDATE findings SET json = 'x' WHERE id = ?1";
    store.conn.execute(damage, [&id]).expect("damage");

    let loaded = store.notes(kind, work_id(1)).expect("load");

    let unread = Note {
        id,
        version: 0,
        json: json!(null),
    };
    assert_eq!(loaded.items, [unread, notes()[1].clone()]);
    let problem = "Could not read 1 note about a work, so it was skipped.";
    assert_eq!(loaded.problems, [problem]);

    store
        .save_notes(kind, work_id(1), &notes()[..1])
        .expect("save again");
    let loaded = store.notes(kind, work_id(1)).expect("load");
    assert_eq!((loaded.items, loaded.problems), (notes(), vec![]));
}

#[test]
fn the_ready_record_of_one_story_is_found() {
    let (_dir, mut store) = temp_store();
    let saved = saved_ready();
    for ready in &saved {
        store.save_ready(ready).expect("save");
    }
    let find = |store: &Store, site: &str, story: &StoryKey| {
        let found = store.ready_record(site, story);
        found.expect("load")
    };

    for ready in &saved {
        let site = ready.site.to_uppercase();
        let found = find(&store, &site, &ready.story);
        assert_eq!(found, Some(ready.record.clone()));
    }
    let story = &saved[0].story;
    assert_eq!(find(&store, "other.example", story), None);
    // It is checked anew then, and never taken for ready.
    let damage = "UPDATE ready SET json = 'x'";
    store.conn.execute(damage, []).expect("damage");
    assert_eq!(find(&store, &saved[0].site, story), None);
}

#[test]
fn a_story_has_one_ready_record_on_each_site() {
    let (_dir, mut store) = temp_store();
    let mut saved = saved_ready();
    for ready in &saved {
        store.save_ready(ready).expect("save");
    }
    let elsewhere = SavedReady {
        site: "https://other.example".into(),
        ..saved[0].clone()
    };
    saved[0].record = saved[1].record.clone();
    for ready in [&elsewhere, &saved[0]] {
        store.save_ready(ready).expect("save");
    }

    let loaded = store.ready_records().expect("load").items;

    assert_eq!(loaded.len(), saved.len() + 1);
    for ready in saved.iter().chain([&elsewhere]) {
        assert!(loaded.contains(ready), "{ready:?}");
    }
}

#[test]
fn the_queue_keeps_the_order_of_the_user() {
    let (_dir, mut store) = temp_store();
    let ids = [3, 1, 2].map(work_id);
    store.save_queue(&ids).expect("save");
    assert_eq!(store.queue().expect("load").items, ids);

    store.save_queue(&ids[1..]).expect("save again");

    assert_eq!(store.queue().expect("load").items, ids[1..]);
}

#[test]
fn damaged_places_in_the_queue_are_counted() {
    let (_dir, mut store) = temp_store();
    store.save_queue(&[work_id(1)]).expect("save");
    let blob = "INSERT INTO queue (work) VALUES (x'ff')";
    store.conn.execute(blob, []).expect("damage");
    let loaded = store.queue().expect("load");
    assert_eq!(loaded.items, [work_id(1)]);
    let one = "Could not read 1 place in the queue, so it was skipped.";
    assert_eq!(loaded.problems, [one]);

    let text = "INSERT INTO queue (work) VALUES ('no id')";
    store.conn.execute(text, []).expect("damage");
    let loaded = store.queue().expect("load");
    assert_eq!(loaded.items, [work_id(1)]);
    let two = "Could not read 2 places in the queue, so they were skipped.";
    assert_eq!(loaded.problems, [two]);
}

/// They have branches and pull requests, which stay after a logout too.
#[test]
fn works_stay_when_the_board_is_forgotten() {
    let (_dir, mut store) = temp_store();
    let saved = saved_works().remove(0);
    store.save_work(&saved, &step_lines()).expect("save");

    store.forget_board(Copies::Delete).expect("forget");

    assert_eq!(store.works().expect("load").items, [saved]);
}

/// Their texts come from stories, agents and repos.
#[test]
fn what_is_printed_of_a_work_has_none_of_its_texts() {
    let saved = saved_works().remove(0);
    let text = format!("{saved:?} {:?} {:?}", step_lines(), notes());
    for private in ["Visa", "form", "on purpose", "git push", "missing", "a.rs"] {
        assert!(!text.contains(private), "{private} in {text}");
    }
}

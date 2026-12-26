use super::*;
use crate::domain::fixtures::{at, story};
use crate::domain::{
    Attachment, Block, Linked, RichComment, Span, SpanKind, StatusId, StoryKey, samples,
};

fn paragraph(text: &str) -> Block {
    let text = text.into();
    Block::Paragraph(vec![Span {
        text,
        ..Span::default()
    }])
}

fn comment(text: &str) -> RichComment {
    RichComment {
        text: vec![paragraph(text)],
        ..samples::details().comments[0].clone()
    }
}

fn details() -> StoryDetails {
    StoryDetails {
        description: vec![paragraph("Cards\nof all kinds")],
        criteria: vec!["Visa works".into(), "Amex works".into()],
        comments: vec![comment("Which cards?"), comment("Visa first")],
        older_comments: 0,
        comment_total: 2,
        comments_problem: None,
        subtasks: Vec::new(),
        links: Vec::new(),
        attachments: Vec::new(),
        ..samples::details()
    }
}

fn print(details: &StoryDetails) -> Fingerprint {
    Fingerprint::of(&story("PAY-1"), details)
}

/// Another program can work it out from the text, so it is the same on every
/// computer and with every version of Rust. If this test fails, users lose
/// their answers with the update.
#[test]
fn the_fingerprint_never_changes_by_itself() {
    let expected = Fingerprint {
        text: "5389204cb70c60f3483ea8174bc6f701df09e81a6c5e3deb45a238495b5fc13a".into(),
        all: "1f2954ab529aeb3ea8aa0abfbb553704c2f67cea219a2a7a5bc3c3677b598fea".into(),
    };

    assert_eq!(print(&details()), expected);
}

/// A new comment changes nothing that an agent was told.
#[test]
fn the_same_text_with_another_comment_is_still_the_same_text() {
    let before = Fingerprint::of_details(&details());
    let mut story = details();
    story.comments.push(comment("Any news?"));
    let commented = Fingerprint::of_details(&story);
    assert!(commented != before && commented.has_same_text(&before));

    let title = "Pay by invoice".into();
    let renamed = Fingerprint::of_details(&StoryDetails { title, ..story });
    assert!(!renamed.has_same_text(&before));
}

#[test]
fn a_changed_story_loses_its_answer() {
    let old = print(&details());
    let mine = ReadyRecord::by_me(old.clone(), Readiness::Ready, at(1));
    let unclear = Readiness::Unclear("Why?".into());
    let rules = ReadyRecord::by_rules(old.clone(), unclear, at(1));
    let ai = by_agent(&old, Readiness::Ready, Vec::new());
    assert_eq!(mine.readiness(&old), Readiness::Ready);
    let changed = [
        StoryDetails {
            description: vec![paragraph("Cards\nof some kinds")],
            ..details()
        },
        StoryDetails {
            criteria: vec!["Visa works".into()],
            ..details()
        },
        StoryDetails {
            criteria: vec!["Visa".into(), "works".into(), "Amex works".into()],
            ..details()
        },
    ];
    let mut prints: Vec<_> = changed.iter().map(print).collect();
    let mut renamed = story("PAY-1");
    renamed.title = "Pay by invoice".into();
    prints.push(Fingerprint::of(&renamed, &details()));

    for (number, now) in prints.iter().enumerate() {
        for record in [&mine, &rules, &ai] {
            assert_eq!(record.readiness(now), Readiness::Unknown, "{number}");
            assert!(!record.is_about(now), "{number}");
        }
    }
}

/// A comment can hold the answer to a question of the AI, but what the user or
/// the rules said is about the text.
#[test]
fn a_new_comment_only_ends_the_answer_of_an_ai() {
    let old = print(&details());
    let mine = ReadyRecord::by_me(old.clone(), Readiness::Ready, at(1));
    let ai = by_agent(&old, Readiness::Ready, Vec::new());
    let changed = [
        StoryDetails {
            comments: vec![comment("Which cards?"), comment("Amex first")],
            ..details()
        },
        StoryDetails {
            comments: vec![comment("Which cards?")],
            ..details()
        },
        StoryDetails {
            older_comments: 1,
            ..details()
        },
    ];

    for (number, now) in changed.iter().map(print).enumerate() {
        assert_eq!(ai.readiness(&now), Readiness::Unknown, "{number}");
        assert_eq!(mine.readiness(&now), Readiness::Ready, "{number}");
        let kept = mine.clone().or_kept(Some(ai.clone()), &now);
        assert_eq!(kept.as_ref(), Some(&mine), "said while it arrived");
    }
}

#[test]
fn text_cannot_move_from_one_part_to_the_next() {
    let moved = StoryDetails {
        criteria: vec!["Visa works".into()],
        comments: vec![
            comment("Amex works"),
            comment("Which cards?"),
            comment("Visa first"),
        ],
        ..details()
    };

    assert_ne!(print(&moved).all, print(&details()).all);
}

#[test]
fn struck_out_text_is_another_text() {
    let mut struck = details();
    struck.description = vec![Block::Paragraph(vec![Span {
        text: "Cards\nof all kinds".into(),
        strike: true,
        ..Span::default()
    }])];

    assert_ne!(print(&struck), print(&details()));
}

#[test]
fn space_at_the_end_of_lines_does_not_count() {
    let spaced = StoryDetails {
        description: vec![paragraph("Cards \t\r\nof all kinds  \n\n")],
        criteria: vec!["Visa works ".into(), "Amex works\n".into()],
        comments: vec![comment("Which\u{a0}cards?\u{a0}"), comment("Visa first\n ")],
        ..details()
    };

    assert_eq!(print(&spaced), print(&details()));
}

/// Labels aren't even read, so their order can't matter either.
#[test]
fn what_nobody_builds_from_does_not_count() {
    let mut moved = story("PAY-1");
    moved.status.id = StatusId("9".into());
    moved.assignee = None;
    moved.points = Some(8.0);
    moved.rank = 7;
    moved.sprint = Some(3);
    moved.readiness = Readiness::Ready;
    let mut read = details();
    read.links = Vec::<Linked>::new();
    read.attachments = Vec::new();
    read.comments[0].at = at(99);
    read.comments[0].author.name = "Another name".into();

    assert_eq!(Fingerprint::of(&moved, &read), print(&details()));
}

/// If the number of comments is known, only the newest hundred are read.
#[test]
fn a_quick_reading_gives_the_same_fingerprint() {
    let all: Vec<_> = (0..130).map(|n| comment(&n.to_string())).collect();
    let quick = StoryDetails {
        comments: all[30..].to_vec(),
        older_comments: 30,
        ..details()
    };
    let whole = StoryDetails {
        comments: all,
        ..details()
    };

    assert_eq!(print(&quick), print(&whole));
}

fn by_agent(story: &Fingerprint, readiness: Readiness, left_out: Vec<LeftOut>) -> ReadyRecord {
    let name = "Claude Code".into();
    ReadyRecord::by_agent(story.clone(), name, readiness.into(), left_out, at(2))
}

#[test]
fn the_users_word_beats_the_ai() {
    let now = print(&details());
    let mine = ReadyRecord::by_me(now.clone(), Readiness::Ready, at(1));
    let unclear = Readiness::Unclear("Which cards?".into());
    let rules = ReadyRecord::by_rules(now.clone(), unclear.clone(), at(2));
    let ai = by_agent(&now, unclear, Vec::new());

    for other in [&rules, &ai] {
        let kept = other.clone().or_kept(Some(mine.clone()), &now);
        assert_eq!(kept.as_ref(), Some(&mine));
        let kept = mine.clone().or_kept(Some(other.clone()), &now);
        assert_eq!(kept.as_ref(), Some(&mine));
    }
    let changed = ReadyRecord::by_me(now.clone(), Readiness::Unknown, at(3));
    let kept = changed.clone().or_kept(Some(mine), &now);
    assert_eq!(kept.as_ref(), Some(&changed), "the user takes it back");
    assert_eq!(ai.clone().or_kept(kept, &now), Some(ai));
}

#[test]
fn the_users_word_ends_when_the_story_changes() {
    let now = print(&details());
    let old = print(&StoryDetails {
        criteria: Vec::new(),
        ..details()
    });
    let mine = ReadyRecord::by_me(old, Readiness::Ready, at(1));
    let ai = by_agent(&now, Readiness::Ready, Vec::new());

    assert_eq!(ai.clone().or_kept(Some(mine), &now), Some(ai));
}

/// The story can change while an AI thinks about it.
#[test]
fn an_answer_that_comes_too_late_is_dropped() {
    let now = print(&details());
    let old = StoryDetails {
        comments: Vec::new(),
        ..details()
    };
    let late = by_agent(&print(&old), Readiness::Ready, Vec::new());
    let kept = by_agent(&now, Readiness::Unclear("Why?".into()), Vec::new());

    let result = late.clone().or_kept(Some(kept.clone()), &now);
    assert_eq!(result, Some(kept));
    assert_eq!(late.or_kept(None, &now), None);
}

#[test]
fn a_story_that_was_only_read_in_part_is_not_ready() {
    let now = print(&details());
    let parts = [
        LeftOut::Title,
        LeftOut::Description,
        LeftOut::Criteria,
        LeftOut::Comments,
    ];
    for part in parts {
        let record = by_agent(&now, Readiness::Ready, vec![LeftOut::Guide, part]);

        let Readiness::Unclear(why) = record.readiness(&now) else {
            panic!("{record:?}");
        };
        assert!(why.contains(&part.words()), "{why}");
        assert!(!why.contains(&LeftOut::Guide.words()), "{why}");
    }
    for part in [LeftOut::OlderComments, LeftOut::Guide] {
        let record = by_agent(&now, Readiness::Ready, vec![part]);
        assert_eq!(record.readiness(&now), Readiness::Ready);
        assert_eq!(record.left_out, [part]);
    }
    let big = Readiness::TooBig("Two results.".into());
    let record = by_agent(&now, big.clone(), vec![LeftOut::Description]);
    assert_eq!(record.readiness(&now), big);
}

#[test]
fn without_an_answer_nobody_knows() {
    assert_eq!(ReadyAnswer::default().readiness, Readiness::Unknown);
}

#[test]
fn a_record_is_saved_as_json() {
    let saved = r#"{"story":{"text":"ab12","all":"cd34"},"answer":{"readiness":{"Unclear":"Why?"},"questions":["Who?"]},"by":{"Agent":"Claude Code"},"at":"1970-01-01T00:00:02Z","left_out":["Guide"]}"#;

    let record: ReadyRecord = serde_json::from_str(saved).expect("a record");

    let expected = ReadyRecord {
        story: Fingerprint {
            text: "ab12".into(),
            all: "cd34".into(),
        },
        answer: ReadyAnswer {
            readiness: Readiness::Unclear("Why?".into()),
            questions: vec!["Who?".into()],
        },
        by: ReadyBy::Agent("Claude Code".into()),
        at: at(2),
        left_out: vec![LeftOut::Guide],
        repo: None,
        updated: None,
    };
    assert_eq!(record, expected);
    assert_eq!(serde_json::to_string(&record).expect("JSON"), saved);
}

#[test]
fn an_answer_of_an_ai_only_counts_for_the_repo_that_it_has_seen() {
    let now = print(&details());
    let ai = by_agent(&now, Readiness::Ready, Vec::new());
    let mine = ReadyRecord::by_me(now.clone(), Readiness::Ready, at(1));
    let rules = ReadyRecord::by_rules(now, Readiness::Unclear("Why?".into()), at(1));

    assert!(!ai.is_for("shop/pay"), "nobody knows which one it has seen");
    let ai = ai.with_repo("shop/pay");
    // GitHub doesn't tell them apart either.
    assert!(ai.is_for("shop/pay") && ai.is_for("Shop/Pay"));
    assert!(!ai.is_for("shop/checkout"));
    assert!(mine.is_for("shop/pay") && rules.is_for("shop/pay"));
    let saved = serde_json::to_string(&ai).expect("JSON");
    assert_eq!(serde_json::from_str::<ReadyRecord>(&saved).ok(), Some(ai));
}

/// The AI may have asked for one of them. It is no other text, though.
#[test]
fn a_file_or_another_story_only_ends_the_answer_of_an_ai() {
    let before = print(&details());
    let ai = by_agent(&before, Readiness::Unclear("No drawing".into()), Vec::new());
    let mine = ReadyRecord::by_me(before.clone(), Readiness::Ready, at(1));
    let sample = samples::details();
    let link = |change: fn(&mut Linked)| {
        let mut link = sample.links[0].clone();
        change(&mut link);
        StoryDetails {
            links: vec![link],
            ..details()
        }
    };
    let file = |size| StoryDetails {
        attachments: vec![Attachment {
            name: "form.png".into(),
            size,
        }],
        ..details()
    };
    let subtasks = StoryDetails {
        subtasks: sample.links.clone(),
        ..details()
    };
    let around = [
        file(1),
        file(2),
        subtasks,
        link(|_| {}),
        link(|link| link.status = "Done".into()),
        link(|link| link.relation = "is blocked by".into()),
        link(|link| link.key = StoryKey("PAY-77".into())),
    ];

    let prints: Vec<_> = around.iter().map(print).collect();

    for (number, now) in prints.iter().enumerate() {
        assert!(!ai.is_about(now) && mine.is_about(now), "{number}");
        assert!(!prints[..number].contains(now), "{number}");
    }
}

/// Nobody promises that Jira always keeps it.
#[test]
fn another_order_of_files_or_stories_is_no_change() {
    let file = |name: &str, size| Attachment {
        name: name.into(),
        size,
    };
    let story = |key: &str, status: &str| Linked {
        key: StoryKey(key.into()),
        status: status.into(),
        ..samples::details().links[0].clone()
    };
    let stories = vec![story("PAY-7", "Done"), story("PAY-8", "To Do")];
    let first = StoryDetails {
        attachments: vec![file("form.png", 2), file("flow.png", 1)],
        subtasks: stories.clone(),
        links: stories,
        ..details()
    };
    let mut second = first.clone();
    second.attachments.reverse();
    second.subtasks.reverse();
    second.links.reverse();
    assert_eq!(print(&first), print(&second));

    // What belongs to one of them still doesn't pass for a part of another.
    let swapped = vec![story("PAY-7", "To Do"), story("PAY-8", "Done")];
    second.links.clone_from(&swapped);
    assert_ne!(print(&first), print(&second));
    second.links.clone_from(&first.links);
    second.subtasks = swapped;
    assert_ne!(print(&first), print(&second));
}

/// An error must not hide what is known.
#[test]
fn an_answer_that_says_nothing_replaces_nothing() {
    let now = print(&details());
    let unknown = by_agent(&now, Readiness::Unknown, Vec::new());
    let known = by_agent(&now, Readiness::Unclear("Why?".into()), Vec::new());

    let kept = unknown.clone().or_kept(Some(known.clone()), &now);
    assert_eq!(kept, Some(known));
    assert_eq!(unknown.clone().or_kept(None, &now), Some(unknown));
}

fn described(spans: Vec<Span>) -> Fingerprint {
    print(&StoryDetails {
        description: vec![Block::Paragraph(spans)],
        ..details()
    })
}

#[test]
fn another_way_to_write_the_same_text_does_not_count() {
    let span = |text: &str, bold, strike| Span {
        text: text.into(),
        bold,
        strike,
        ..Span::default()
    };
    let whole = described(vec![span("Café for all", false, true)]);

    let pieces = vec![
        span("Cafe\u{301}\u{2009}", false, true),
        span("for all", true, true),
    ];

    assert_eq!(described(pieces), whole);
}

#[test]
fn a_new_name_of_a_mentioned_person_does_not_count() {
    let ask = |name: &str, is_mention| {
        let kind = if is_mention {
            SpanKind::Mention
        } else {
            SpanKind::Text
        };
        let name = Span {
            text: name.into(),
            kind,
            ..Span::default()
        };
        let rest = Span {
            text: " decides".into(),
            ..Span::default()
        };
        described(vec![name, rest])
    };

    assert_eq!(ask("@Lena", true), ask("@Lena Meier", true));
    assert_ne!(ask("@Lena", false), ask("@Lena Meier", false));
    assert_ne!(ask("@Lena", true), described(Vec::new()));
}

fn task(marker: &str, text: &str) -> Block {
    let Block::Paragraph(spans) = paragraph(text) else {
        unreachable!("a paragraph");
    };
    Block::Item {
        depth: 0,
        marker: marker.into(),
        spans,
    }
}

#[test]
fn a_tick_does_not_count() {
    let with = |marker: &str, text: &str| {
        let list = Block::Quote(vec![task(marker, text)]);
        print(&StoryDetails {
            description: vec![list],
            ..details()
        })
    };

    assert_eq!(with("[x]", "Visa"), with("[ ]", "Visa"));
    assert_ne!(with("[x]", "Visa"), with("[ ]", "Amex"));
}

/// They would bring the names of mentioned people in again.
#[test]
fn criteria_of_the_description_count_once() {
    let listed = StoryDetails {
        description: vec![task("•", "Visa works")],
        criteria: vec!["Visa works".into()],
        ..details()
    };
    let read_better = StoryDetails {
        criteria: Vec::new(),
        ..listed.clone()
    };

    assert_eq!(print(&listed), print(&read_better));
}

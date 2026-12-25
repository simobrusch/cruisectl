//! What the tabs of the detail view say.

use cruisectl::domain::*;

use super::detail_support::*;
use super::reading::{paragraph, plain, told, whole};
use super::support::*;

#[test]
fn the_story_tab_shows_text_criteria_and_comments() {
    let ui = tab(snapshot(), story(142), "2");

    for text in [
        "As a payment operator I want",
        "Acceptance criteria",
        "1  Retry up to 5 times",
        "3  Alert when all retries fail",
        "Priya   1d",
        "Please use the existing alert channel.",
    ] {
        assert!(ui.shows(text), "{text}\n{}", ui.text());
    }
}

#[test]
fn the_story_tab_says_what_is_missing() {
    let ui = tab(snapshot(), story(157), "2");

    assert!(ui.shows("! Unclear"), "{}", ui.text());
    assert!(ui.shows("Two imports exist: customers and invoices."));
    assert!(ui.shows("None written yet."));
    assert!(ui.shows("No comments."));
}

#[test]
fn criteria_that_nobody_can_read_are_not_called_missing() {
    let shown = |below: &str| {
        told(StoryDetails {
            description: vec![
                Block::Heading(2, vec![plain("Acceptance criteria")]),
                paragraph(below),
            ],
            criteria: Vec::new(),
            ..whole(142)
        })
    };
    let text = shown("[image]");
    assert!(text.contains("None could be read"), "{text}");
    assert!(!text.contains("None written yet."), "{text}");
    assert!(shown("TBD").contains("None written yet."));
}

#[test]
fn parts_that_were_not_read_as_criteria_are_named_below_them() {
    let bold = |words: &str| {
        Block::Paragraph(vec![Span {
            bold: true,
            ..plain(words)
        }])
    };
    let shown = |start: &str, title: &str, criteria: &[&str]| {
        let entry = Block::Item {
            depth: 0,
            marker: "•".into(),
            spans: vec![plain("Money comes back")],
        };
        told(StoryDetails {
            description: vec![
                bold("Acceptance criteria"),
                paragraph(start),
                bold(title),
                entry,
            ],
            criteria: criteria.iter().map(|&text| text.into()).collect(),
            ..whole(142)
        })
    };
    let named = "Not read as a criterion: “Refunds”.";
    // Whether the criteria are shown a second time or not.
    for criteria in [["Visa works"], ["Amex works"]] {
        let text = shown("Visa works", "Refunds", &criteria);
        assert!(text.contains(named), "{text}");
    }
    // One that stops no story too.
    let text = shown("Visa works", "Notes", &["Visa works"]);
    assert!(text.contains("Not read as a criterion: “Notes”."), "{text}");
    let text = shown("Visa works", "Out of scope", &["Visa works"]);
    assert!(!text.contains("Not read"), "{text}");
    let text = shown("TBD", "Questions", &[]);
    assert!(text.contains("None could be read."), "{text}");
    assert!(text.contains("Not read as a criterion: “Questions”."));
}

#[test]
fn the_agent_tab_shows_the_recorded_output() {
    let ui = tab(snapshot(), story(151), "3");

    assert!(ui.shows("claude   ● working   12m   billing-api"));
    assert!(ui.shows("Recorded output. Live terminals are in :agents."));
    // The space at the start of a line is kept.
    assert!(ui.shows("  +     per_minute: u32,"), "{}", ui.text());
    assert!(cursor(&ui).contains("running 6 tests..."));
}

#[test]
fn new_output_is_followed_until_you_move() {
    let more = |text: &str| {
        let text = text.to_string();
        with(move |s| session_in(s, 151).output.push_str(&text))
    };
    let mut ui = detail(more(&"line\n".repeat(40)), story(151));
    show(&mut ui, more(&format!("{}last", "line\n".repeat(50))));
    assert!(cursor(&ui).contains("last"), "{}", ui.text());

    ui.keys("k");
    let before = ui.text();
    let longer = format!("{}last\nnewer", "line\n".repeat(50));
    show(&mut ui, more(&longer));
    assert!(!cursor(&ui).contains("newer"), "{}", ui.text());
    assert_eq!(cursor(&ui), "▌line", "{before}");
    ui.keys("G");
    show(&mut ui, more(&format!("{longer}\nnewest")));
    assert!(cursor(&ui).contains("newest"));
}

#[test]
fn moving_down_at_the_end_keeps_following() {
    let more = |text: &str| {
        let text = text.to_string();
        with(move |s| session_in(s, 151).output.push_str(&text))
    };
    for is_half in [false, true] {
        let mut ui = detail(more("last"), story(151));
        if is_half {
            ui.ctrl('d');
        } else {
            ui.keys("j");
        }
        show(&mut ui, more("last\nnewer"));
        assert!(cursor(&ui).contains("newer"), "{}", ui.text());
    }
}

#[test]
fn a_waiting_deployment_says_what_it_waits_for() {
    let ui = detail(snapshot(), ItemRef::Run(3));

    assert!(body(&ui)[0].contains("Deploy production  shop/billing-api  v2.14.0"));
    assert!(body(&ui)[0].ends_with("! waiting for approval"));
    assert!(cursor(&ui).contains("! Deploy production"), "{}", ui.text());
    assert!(ui.shows("Waits for your approval to run deploy production."));
    let text = ui.text();
    let at = |part: &str| text.find(part).unwrap_or_else(|| panic!("{part}\n{text}"));
    assert!(at("! deploy production") < at("✓ build image"));
    assert!(!detail(snapshot(), ItemRef::Run(2)).shows("Waits for"));
}

#[test]
fn a_waiting_deployment_of_a_pull_request_is_clear_too() {
    let s = with(|s| {
        let mut runs = s.runs.iter_mut();
        let run = runs.find(|run| run.id == 3).expect("a deployment");
        run.pr = Some(pr_id(90));
        let jobs = run.jobs.as_mut().expect("jobs");
        jobs.retain(|job| job.state == RunState::Passed);
    });
    let ui = detail(s, ItemRef::Run(3));

    assert_eq!(open_tab(&ui), "6 Checks");
    assert!(cursor(&ui).contains("! Deploy production"), "{}", ui.text());
    assert!(ui.shows("Waits for your approval."), "{}", ui.text());
}

#[test]
fn what_to_know_about_a_session_is_shown_with_it() {
    let note = "The agent didn't get the variable NPM_TOKEN.";
    let s = with(|s| session_in(s, 151).notes = vec![note.into()]);

    assert!(tab(s, story(151), "3").shows(note));
}

#[test]
fn a_question_and_a_reason_are_shown_with_the_agent() {
    for (state, text) in [
        (
            SessionState::Waiting(Why::asks("Which alert?")),
            "Which alert?",
        ),
        (SessionState::Failed("No network.".into()), "No network."),
        (waiting(Wants::Permission), "? claude needs permission"),
        (waiting(Wants::Login), "? claude needs a login"),
        (waiting(Wants::Turn), "? claude is done with its turn"),
        (SessionState::Ended(How::Stopped), "You stopped it."),
        (
            SessionState::Ended(How::EngineStopped),
            "It was stopped with the engine.",
        ),
        (
            SessionState::Ended(How::EngineLost),
            "The engine ended unexpectedly",
        ),
    ] {
        let s = with(|s| session_in(s, 151).state = state);
        assert!(tab(s, story(151), "3").shows(text));
    }
}

#[test]
fn earlier_sessions_come_before_the_newest() {
    let s = with(|s| {
        let newest = session_in(s, 151).clone();
        s.sessions.push(Session {
            id: uuid::Uuid::from_u128(1),
            agent: "copilot".into(),
            state: SessionState::Finished,
            since: ago(300),
            output: "I made a plan.".into(),
            ..newest
        });
    });
    let text = tab(s, story(151), "3").text();

    let at = |part: &str| text.find(part).unwrap_or_else(|| panic!("{part}\n{text}"));
    assert!(at("copilot") < at("I made a plan."));
    assert!(at("I made a plan.") < at("I'll add the limiter"));
}

#[test]
fn empty_tabs_say_what_is_missing() {
    for (number, text) in [
        ("3", "No agent has worked on this story yet."),
        ("4", "No pull request yet."),
        ("5", "No pull request yet."),
        ("6", "No pull request yet."),
    ] {
        let ui = tab(snapshot(), story(155), number);
        assert!(ui.shows(text), "{}", ui.text());
    }
    assert!(tab(snapshot(), story(133), "6").shows("No checks ran yet."));
    assert!(tab(snapshot(), story(133), "5").shows("No comments."));
    let without_files = tab_with(snapshot(), story(142), "4", files(Vec::clear));
    assert!(without_files.shows("No changed files."));
}

#[test]
fn changes_have_signs_and_line_numbers() {
    let ui = tab(snapshot(), story(142), "4");

    for line in [
        "3 files   +17 -2",
        "@@ -38,3 +38,10 @@ impl Sender {",
        "  38   38       async fn deliver(&self, hook: Hook) -> Result<()> {",
        "  39      -         self.send(&hook).await",
        "       39 +         for attempt in 0..self.max_retries {",
        "       46 +         Err(Error::RetriesExhausted)",
        "  40   47       }",
        "        5 + max_retries = 5",
    ] {
        assert!(ui.shows(line), "{line}\n{}", ui.text());
    }
}

#[test]
fn long_lines_of_code_are_cut() {
    let ui = tab(snapshot(), story(133), "4");
    let long = body(&ui).into_iter().find(|line| line.contains("Path(id)"));

    let long = long.expect("the long line");
    assert!(long.ends_with('…'), "{long}");
    assert!(long.chars().count() <= 79, "{long}");
}

#[test]
fn odd_patches_are_shown_as_far_as_possible() {
    let odd = files(|files| {
        files[0].body = ChangeBody::NoPatch;
        let end = "\\ No newline at end of file";
        files[1].body = rows(&[
            (RowKind::Added, None, "new"),
            (RowKind::NoNewline, None, end),
        ]);
        files[2].body = rows(&[(RowKind::Added, Some(1), "\tkey\u{1b}[31m = 1")]);
    });
    let ui = tab_with(snapshot(), story(142), "4", odd);

    assert!(ui.shows("No preview. The file is binary or too large, or only"));
    assert!(ui.shows("          + new"), "{}", ui.text());
    assert!(ui.shows("\\ No newline at end of file"));
    assert!(ui.shows("        1 +     key[31m = 1"), "{}", ui.text());
}

#[test]
fn a_file_without_rows_says_why() {
    let reasons = [
        (
            ChangeBody::OnlyRenamed,
            "The name changed, but no line of text.",
        ),
        (ChangeBody::TooLarge, "The change is too large."),
        (ChangeBody::Binary, "The file is binary."),
        (
            ChangeBody::Unreadable,
            "The answer of GitHub can't be read.",
        ),
    ];
    for (body, why) in reasons {
        let change = files(|files| {
            files[0].body = body.clone();
            files[0].old_path = Some("src/old.rs".into());
        });
        let ui = tab_with(snapshot(), story(142), "4", change);
        assert!(ui.shows(why), "{}", ui.text());
        assert!(ui.shows("Before: src/old.rs"), "{}", ui.text());
    }
}

#[test]
fn a_list_that_is_cut_says_so() {
    let cut = |content: &mut Content| match content {
        Content::Changes(changes) => changes.is_cut = true,
        Content::Talk(talk) => talk.is_cut = true,
        _ => {}
    };

    let changes = tab_with(snapshot(), story(142), "4", cut);
    assert!(changes.shows("There are more files."), "{}", changes.text());
    let review = tab_with(snapshot(), story(142), "5", cut);
    assert!(review.shows("There are more comments"), "{}", review.text());
}

/// An AI can want changes without a word about them.
#[test]
fn a_comment_without_words_says_so() {
    for text in ["", "\u{200b}\n"] {
        for index in [0, 2] {
            let silent = threads(|threads| threads[index].remarks[0].text = text.into());
            let ui = tab_with(snapshot(), story(139), "5", silent);
            assert!(ui.shows("Without a text."), "{}", ui.text());
        }
    }
}

#[test]
fn the_review_groups_comments() {
    let resolved = threads(|threads| {
        threads[3].is_resolved = true;
        threads[3].remarks[0].open = false;
    });
    let ui = tab_with(snapshot(), story(139), "5", resolved);
    let text = ui.text();

    let at = |part: &str| text.find(part).unwrap_or_else(|| panic!("{part}\n{text}"));
    assert!(ui.shows("● Jonas   waiting   50m"), "{text}");
    assert!(at("Open  1") < at("▾ src/export.rs:52"));
    assert!(at("Finance imports the old name.") < at("Resolved  1"));
    assert!(at("Resolved  1") < at("▸ tests/export.rs:12   Lena   5m"));
}

#[test]
fn comments_of_ai_are_marked() {
    let ui = tab(snapshot(), story(142), "5");

    assert!(
        ui.shows("src/webhook/retry.rs:43   Copilot (AI)   52m"),
        "{}",
        ui.text()
    );
    assert!(ui.shows("No open comments."));
}

#[test]
fn failed_runs_and_jobs_come_first_with_their_log() {
    let s = with(|s| {
        let failed = s.runs[0].clone();
        let other = |id, workflow: &str, state, minutes| Run {
            id,
            workflow: workflow.into(),
            series: match workflow {
                "CI" => failed.series.clone(),
                other => other.into(),
            },
            state,
            at: ago(minutes),
            ..failed.clone()
        };
        s.runs.insert(0, other(50, "Docs", RunState::Passed, 1));
        // Newer runs have higher IDs.
        s.runs.insert(0, other(0, "CI", RunState::Passed, 90));
    });
    let text = tab(s, story(148), "6").text();

    let at = |part: &str| text.find(part).unwrap_or_else(|| panic!("{part}\n{text}"));
    assert!(at("✗ CI") < at("✗ unit tests"));
    assert!(at("✗ unit tests") < at("parse_date_utc FAILED"));
    assert!(at("parse_date_utc FAILED") < at("✓ build"));
    assert!(at("✓ build") < at("✓ Docs"));
    assert!(at("✓ Docs") < at("Earlier runs"));
    assert!(text.contains("3m 2s"));
    assert!(text.contains("    expected 2026-03-29T01:00"), "{text}");
}

#[test]
fn only_the_end_of_a_long_log_is_shown() {
    let lines = (1..=100).map(|line| format!("log line {line}"));
    let ui = tab_with(snapshot(), story(148), "6", log_of(lines.collect()));

    assert!(ui.shows("log line 100") && ui.shows("log line 81"));
    assert!(!ui.shows("log line 80"), "{}", ui.text());
    assert!(ui.shows("80 lines before"));
}

#[test]
fn texts_from_outside_are_cleaned_everywhere() {
    let bad = "a\u{1b}]0;title\u{7}b\u{202e}c";
    let s = with(|s| {
        for story in &mut s.stories {
            story.title = bad.into();
            story.status.name = bad.into();
            story.description = bad.into();
            story.criteria = vec![bad.into()];
            story.readiness = Readiness::Unclear(bad.into());
        }
        for pr in &mut s.prs {
            pr.title = bad.into();
            pr.author.name = bad.into();
        }
        for session in &mut s.sessions {
            session.agent = bad.into();
            session.output = bad.into();
            session.state = SessionState::Waiting(Why::asks(bad));
        }
        for run in &mut s.runs {
            run.workflow = bad.into();
            run.jobs.as_mut().expect("jobs")[0].name = bad.into();
        }
    });
    let dirty = |content: &mut Content| match content {
        Content::Changes(changes) => changes.files[0].path = bad.into(),
        Content::Talk(talk) => {
            let remarks = talk.threads.iter_mut().flat_map(|x| &mut x.remarks);
            for remark in remarks {
                remark.author.name = bad.into();
                remark.text = bad.into();
            }
        }
        other => log_of(vec![bad.into()])(other),
    };
    for number in [142, 148] {
        for key in ["1", "2", "3", "4", "5", "6"] {
            let text = tab_with(s.clone(), story(number), key, dirty).text();
            assert!(!text.contains(['\u{1b}', '\u{7}', '\u{202e}']), "{text}");
            assert!(text.contains("a]0;titlebc"), "{key}: {text}");
        }
    }
}

#[test]
fn the_checks_tab_says_if_nobody_has_read_the_jobs() {
    let mut data = snapshot();
    data.runs.iter_mut().for_each(|run| run.jobs = None);

    let ui = tab(data, story(148), "6");

    assert!(ui.shows("Jobs not read yet."), "{}", ui.text());
}

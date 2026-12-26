//! Comments of AIs, and findings of our own reviewer.

use super::*;
use crate::domain::Answered;

fn wanted(id: &str) -> AiFinding {
    AiFinding {
        weight: Weight::Low,
        decision: Some(Decision::Wants),
        ..finding(id, "Name it better.")
    }
}

fn rejected(id: &str, reply: Reply) -> AiFinding {
    AiFinding {
        state: FindingState::Rejected {
            reason: said("It is meant so"),
            reply,
        },
        ..finding(id, "Name it better.")
    }
}

fn first(case: &Case) -> Value {
    case.data()["comments"][0].clone()
}

#[test]
fn a_colleagues_comment_is_never_in_it() {
    let words = "I agree, \"Rounds down.\" is a bug";
    let thread = thread(vec![remark("r", "Rounds down."), of_colleague("c", words)]);

    let order = Case::with_thread(thread).order();

    assert_eq!(order.data["comments"].as_array().map(Vec::len), Some(1));
    assert!(!Value::from(order.data).to_string().contains("agree"));
    assert_eq!(order.not_told, [(remark_point("c"), NotTold::Colleague)]);
}

#[test]
fn the_order_says_what_the_user_wants() {
    let order = Case::with_findings(vec![finding("a", "Leaks."), wanted("b")]).order();

    // What the user wants comes first.
    let comments = &order.data["comments"];
    assert_eq!(comments[0]["text"], "Name it better.");
    assert_eq!(comments[0]["user_wants"], true);
    assert_eq!(comments[1].get("user_wants"), None);
    assert_eq!(order.asked, [finding_point("b"), finding_point("a")]);
    assert!(order.explains.contains("`user_wants`") && order.task.contains("`user_wants`"));
}

/// The writer has rejected it before, and the user has decided.
#[test]
fn a_comment_that_the_user_wants_fixed_comes_first_too() {
    let told = remark("r", "Rounds down.");
    let mut case = Case::with_thread(thread(vec![remark("a", "Leaks."), told]));
    case.wanted = vec![RemarkId("r".into())];

    let comments = case.data()["comments"].clone();

    assert_eq!(comments[0]["text"], "Rounds down.");
    assert_eq!(comments[0]["user_wants"], true);
    assert_eq!(comments[1].get("user_wants"), None);
}

fn small(id: &str) -> AiFinding {
    AiFinding {
        weight: Weight::Low,
        ..finding(id, "Name it better.")
    }
}

/// None of them is worth a round of its own.
#[test]
fn small_findings_only_go_along_with_other_points() {
    let case = |told: Vec<Open>| Case {
        told,
        review: Some(review(vec![small("s"), finding("f", "Leaks.")])),
        ..Case::new()
    };
    let point = finding_point("s");
    for (told, comments) in [
        (finding_point("f"), 2),
        (remark_point("r"), 2),
        (check(), 1),
        (whole_run(), 1),
        (Open::Conflict(vec!["a.rs".into()]), 1),
        (wish(), 1),
    ] {
        let order = case(vec![told.clone()]).order();
        assert_eq!(order.asked.len(), comments, "{told:?}");
        assert_eq!(order.asked.last(), Some(&point), "the last one: {told:?}");
        let last = &order.data["comments"][comments - 1];
        assert_eq!(last["small"], true);
        assert!(order.explains.contains("`small`"));
    }

    for told in [
        vec![],
        vec![Open::Conflict(vec![])],
        vec![remark_point("x")],
    ] {
        let order = case(told).order();
        assert!(order.data.is_empty() && order.asked.is_empty());
    }
    // Nobody has to hear that one is left out that nobody has asked for.
    let mut full = case(vec![finding_point("f")]);
    let long = said(&"a ".repeat(1_900));
    let findings = &mut full.review.as_mut().expect("a review").findings;
    findings.extend((0..60).map(|number| AiFinding {
        words: long.clone(),
        ..small(&format!("s{number}"))
    }));
    let order = full.order();
    let told = order.asked.len();
    assert!((10..50).contains(&told), "{told}");
    assert_eq!(order.not_told, []);
}

#[test]
fn only_small_findings_that_are_open_and_about_the_code_go_along() {
    let decided = AiFinding {
        decision: Some(Decision::Rejects(said("No"))),
        ..small("decided")
    };
    let gone = AiFinding {
        state: FindingState::Gone { fixed: None },
        ..small("gone")
    };
    let of_writer = AiFinding {
        weight: Weight::Low,
        ..rejected("writer", Reply::No)
    };
    let words = AiFinding {
        about: About::NotDescribed,
        ..small("words")
    };
    let findings = vec![finding("f", "Leaks."), decided, gone, of_writer, words];
    let case = Case {
        told: vec![finding_point("f")],
        review: Some(review(findings)),
        ..Case::new()
    };
    assert_eq!(case.order().asked, [finding_point("f")]);

    // The next review wasn't sure whether it is.
    let claimed = AiFinding {
        state: FindingState::Fixed(head()),
        ..small("claimed")
    };
    let case = Case {
        told: vec![finding_point("f")],
        review: Some(review(vec![finding("f", "Leaks."), claimed])),
        ..Case::new()
    };
    let both = [finding_point("f"), finding_point("claimed")];
    assert_eq!(case.order().asked, both);

    // The review is of another commit.
    let mut old = Case {
        told: vec![remark_point("r")],
        review: Some(review(vec![small("s")])),
        ..Case::new()
    };
    old.review.as_mut().expect("a review").commit = next_commit();
    assert_eq!(old.order().asked, [remark_point("r")]);
}

#[test]
fn only_open_findings_are_told() {
    let low = small("low");
    let gone = AiFinding {
        state: FindingState::Gone { fixed: None },
        ..finding("gone", "Gone.")
    };
    let against = AiFinding {
        decision: Some(Decision::Rejects(said("No"))),
        ..finding("against", "Not wanted.")
    };
    let of_writer = rejected("writer", Reply::NotYet);
    let settled = vec![low, gone, against, of_writer];
    let not_told: Vec<_> = (settled.iter())
        .map(|one| (Open::Finding(one.id.clone()), NotTold::Settled))
        .collect();

    let order = Case::with_findings(settled).order();

    assert!(order.data.is_empty());
    assert_eq!(order.not_told, not_told);

    // The user has decided against the writer.
    let again = AiFinding {
        decision: Some(Decision::Wants),
        ..rejected("writer", Reply::No)
    };
    assert_eq!(first(&Case::with_findings(vec![again]))["user_wants"], true);
}

#[test]
fn a_finding_of_another_commit_is_not_told() {
    let mut case = Case::with_findings(vec![finding("f", "Leaks.")]);
    case.review.as_mut().expect("a review").commit = next_commit();
    let not_read = [(finding_point("f"), NotTold::NotRead)];

    assert_eq!(case.order().not_told, not_read);
    case.review = None;
    assert_eq!(case.order().not_told, not_read);
    case.review = Some(review(Vec::new()));
    assert_eq!(case.order().not_told, not_read);
}

#[test]
fn a_comment_that_nobody_could_read_is_not_told() {
    let not_read = [(remark_point("r"), NotTold::NotRead)];
    let mut case = Case::with_told(vec![remark_point("r")]);

    case.talk = None;
    assert_eq!(case.order().not_told, not_read);
    case.talk = Some(talk(Vec::new()));
    assert_eq!(case.order().not_told, not_read);
    // Nothing to see in it.
    case.talk = Some(talk(vec![thread(vec![remark("r", " \u{200b}\n")])]));
    assert_eq!(case.order().not_told, not_read);
    assert!(case.order().data.is_empty());
}

#[test]
fn a_comment_with_an_answer_is_not_told() {
    let answered = Remark {
        answer: Some(Answered::Rejected("It is meant so".into())),
        ..remark("r", "Rounds down.")
    };
    let order = Case::with_thread(thread(vec![answered])).order();
    assert_eq!(order.not_told, [(remark_point("r"), NotTold::Settled)]);
}

#[test]
fn a_finding_about_the_description_is_not_for_the_writer() {
    let criterion = Some(CriterionId::of("Amex is refused"));
    for about in [About::NotDone, About::NotDescribed] {
        let only_words = AiFinding {
            about,
            decision: Some(Decision::Wants),
            ..finding("f", "Refunds are missing.")
        };
        assert!(!needs_code(&only_words));
        let order = Case::with_findings(vec![only_words.clone()]).order();
        assert_eq!(order.not_told, [(finding_point("f"), NotTold::Description)]);
        assert!(order.data.is_empty());

        // Other words don't make a criterion true.
        let with_criterion = AiFinding {
            criterion: criterion.clone(),
            ..only_words
        };
        assert!(needs_code(&with_criterion));
        let told = first(&Case::with_findings(vec![with_criterion]));
        assert_eq!(told["criterion"], "Amex is refused");
    }
    assert!(needs_code(&finding("f", "Leaks.")));
}

#[test]
fn what_the_reviewer_adds_belongs_to_the_order() {
    let again = AiFinding {
        more: Some(said("The refund still does it.")),
        ..finding("f", "Logs the card number.")
    };
    let told = first(&Case::with_findings(vec![again]));
    assert_eq!(told["text"], "Logs the card number.");
    assert_eq!(told["added"], "The refund still does it.");
}

#[test]
fn a_place_that_nobody_found_is_called_that() {
    let note = |found| {
        let mut one = finding("f", "Leaks.");
        one.place.as_mut().expect("a place").found = found;
        let told = first(&Case::with_findings(vec![one]));
        assert_eq!(told["file"], "src/pay.rs");
        told["note"].clone()
    };
    assert_eq!(note(Found::Yes), Value::Null);
    let no_file = "The pull request doesn't change such a file";
    assert_eq!(note(Found::NoFile), no_file);
    assert_eq!(note(Found::NoLine), "The file has no such line");
    assert_eq!(
        note(Found::Unread),
        "Nobody could look whether the file has this line"
    );
}

/// The newest review was unsure about it, so nobody looked at the place again.
#[test]
fn a_place_in_an_older_commit_is_called_old() {
    let note = |found| {
        let mut old = finding("f", "Leaks.");
        old.seen = Sha("older".into());
        old.place.as_mut().expect("a place").found = found;
        first(&Case::with_findings(vec![old]))["note"].clone()
    };
    let old = "The lines may have changed since, so the place may be another one";
    assert_eq!(note(Found::Yes), old);
    assert_eq!(
        note(Found::NoLine),
        format!("The file has no such line. {old}")
    );

    // Without a place there is nothing to say about it.
    let nowhere = AiFinding {
        place: None,
        seen: Sha("older".into()),
        ..finding("f", "Leaks.")
    };
    let told = first(&Case::with_findings(vec![nowhere]));
    assert_eq!(told.get("note"), None);
}

#[test]
fn a_comment_without_a_place_has_none() {
    let mut thread = thread(vec![remark("r", "Rounds down.")]);
    thread.place = None;
    let expected = json!({ "number": 1, "text": "Rounds down." });
    assert_eq!(first(&Case::with_thread(thread)), expected);

    let nowhere = AiFinding {
        place: None,
        ..finding("f", "Leaks.")
    };
    let expected = json!({ "number": 1, "text": "Leaks." });
    assert_eq!(first(&Case::with_findings(vec![nowhere])), expected);
}

#[test]
fn an_old_place_is_called_old() {
    let mut thread = thread(vec![remark("r", "Rounds down.")]);
    thread.is_outdated = true;
    let told = first(&Case::with_thread(thread));
    assert_eq!(
        told["note"],
        "The lines may have changed since, so the place may be another one"
    );
}

#[test]
fn a_long_comment_is_cut_and_says_so() {
    let told = |remark| first(&Case::with_thread(thread(vec![remark])));
    let cut = json!("The end of the text is missing");

    let long = told(remark("r", &"ü".repeat(4_001)));
    assert_eq!(
        long["text"].as_str().map(|text| text.chars().count()),
        Some(4_001)
    );
    assert!(
        long["text"]
            .as_str()
            .is_some_and(|text| text.ends_with("ü…"))
    );
    assert_eq!(long["missing"], cut);
    assert_eq!(told(remark("r", &"ü".repeat(4_000))).get("missing"), None);
    let of_github = Remark {
        is_cut: true,
        ..remark("r", "Rounds")
    };
    assert_eq!(told(of_github)["missing"], cut);
}

#[test]
fn the_lines_of_a_comment_stay() {
    let text = "Use this:\n```suggestion\n\ttake(visa);\n```\n";
    let told = first(&Case::with_thread(thread(vec![remark("r", text)])));
    assert_eq!(told["text"], text.trim_end());
}

#[test]
fn too_many_comments_wait_for_the_next_round() {
    let remarks = (0..60)
        .map(|id| remark(&format!("r{id}"), "Rounds down."))
        .collect();
    let mut case = Case::with_thread(thread(remarks));
    case.told.push(finding_point("f"));
    case.review = Some(review(vec![wanted("f")]));

    let order = case.order();

    assert_eq!(order.data["comments"].as_array().map(Vec::len), Some(50));
    assert_eq!(order.asked.len(), 50);
    // What the user wants comes first.
    assert_eq!(order.asked[0], finding_point("f"));
    let waiting: Vec<_> = (49..60)
        .map(|id| (remark_point(&format!("r{id}")), NotTold::TooMany))
        .collect();
    assert_eq!(order.not_told, waiting);
}

#[test]
fn long_comments_wait_for_the_next_round_too() {
    let long = |id: usize| remark(&format!("r{id}"), &"ü".repeat(4_000));
    let mut case = Case::with_thread(thread((0..20).map(long).collect()));
    case.told.push(finding_point("f"));
    case.review = Some(review(vec![wanted("f")]));

    let order = case.order();

    let size = order.data["comments"].to_string().len();
    assert!(size > 55 * 1024 && size < 65 * 1024, "{size}");
    // What the user wants comes first, and nothing is lost.
    assert_eq!(order.asked[0], finding_point("f"));
    let waiting = order.not_told.iter();
    assert!(waiting.clone().all(|(_, why)| *why == NotTold::TooMany));
    let waiting = waiting.map(|(point, _)| point.clone());
    let all: Vec<Open> = order.asked[1..].iter().cloned().chain(waiting).collect();
    assert_eq!(all, case.told[..20]);
}

/// Otherwise it would wait for ever.
#[test]
fn a_comment_that_is_too_long_alone_is_told() {
    let mut thread = thread(vec![remark("r", "Slow."), remark("s", "Old.")]);
    thread.place.as_mut().expect("a place").path = "x".repeat(70_000);
    assert_eq!(Case::with_thread(thread).order().asked, [remark_point("r")]);
}

#[test]
fn a_long_criterion_is_cut() {
    let words = "ü".repeat(4_001);
    let one = AiFinding {
        criterion: Some(CriterionId::of(&words)),
        ..finding("f", "Leaks.")
    };
    let mut case = Case::with_findings(vec![one]);
    case.criteria = vec![words];
    let told = first(&case);
    let count = told["criterion"].as_str().map(|text| text.chars().count());
    assert_eq!(count, Some(4_001));
    assert!(
        told["criterion"]
            .as_str()
            .is_some_and(|text| text.ends_with('…'))
    );
}

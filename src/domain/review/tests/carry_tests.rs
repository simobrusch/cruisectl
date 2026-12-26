//! What the next review does to the findings that are known.

use super::*;

const REASON: &str = "The log is only for tests.";

fn rejected(reply: Reply) -> FindingState {
    FindingState::Rejected {
        reason: said(REASON),
        reply,
    }
}

fn fixed() -> FindingState {
    FindingState::Fixed(Sha("d4e5f6".into()))
}

fn gone(fixed: Option<&str>) -> FindingState {
    FindingState::Gone {
        fixed: fixed.map(|commit| Sha(commit.into())),
    }
}

fn no() -> Decision {
    Decision::Rejects(said(REASON))
}

/// A review with one finding, which has this state since.
fn before(state: FindingState) -> ReviewAnswer {
    let mut review = Case::new().review(&found(vec![finding(2, LEAK)]));
    review.findings[0].state = state;
    review
}

fn decided(state: FindingState, decision: Decision) -> ReviewAnswer {
    let mut review = before(state);
    review.findings[0].decision = Some(decision);
    review
}

fn lower(mut review: ReviewAnswer) -> ReviewAnswer {
    review.findings[0].weight = Weight::Low;
    review
}

/// What the next review makes of this one, if its answer is this.
fn after(review: &ReviewAnswer, answer: &Value) -> ReviewAnswer {
    let next = Case::after(review, CODE).review(answer);
    assert_eq!(next.findings[0].id, review.findings[0].id);
    next
}

fn next(state: FindingState, answer: &Value) -> ReviewAnswer {
    after(&before(state), answer)
}

fn only(review: &ReviewAnswer) -> &AiFinding {
    let [finding] = &review.findings[..] else {
        panic!("{review:?}");
    };
    finding
}

/// How many findings wait for the writer, for the user and for a review.
fn left(review: &ReviewAnswer) -> [usize; 3] {
    let open = review.open_for(&review.commit).expect("a review");
    let left = [
        open.len(),
        review.disputes().len(),
        review.unanswered().len(),
    ];
    assert_eq!(review.is_settled(&review.commit), left == [0, 0, 0]);
    left
}

#[test]
fn an_answer_carries_over_to_the_same_finding() {
    let again = found(vec![finding(2, LEAK)]);
    for state in [FindingState::Open, fixed(), rejected(Reply::NotYet)] {
        let review = decided(state, no());
        assert_eq!(left(&review), [0, 0, 0]);
        for answer in [&again, &earlier("still_there"), &nothing_found()] {
            let next = after(&review, answer);

            assert_eq!(only(&next).decision, Some(no()));
            assert_eq!(left(&next), [0, 0, 0]);
        }
    }
}

#[test]
fn a_dispute_goes_to_the_user() {
    let again = found(vec![finding(2, LEAK)]);
    for answer in [&again, &earlier("still_there")] {
        let review = next(rejected(Reply::NotYet), answer);

        assert_eq!(only(&review).state, rejected(Reply::No));
        assert_eq!(review.disputes(), [&review.findings[0]]);
        // The writer has said what it thinks.
        assert_eq!(left(&review), [0, 1, 0]);
    }
}

/// Otherwise an agent could approve its own work.
#[test]
fn only_a_word_of_the_reviewer_settles_a_rejection() {
    let review = before(rejected(Reply::NotYet));
    assert_eq!(left(&review), [0, 0, 1], "nobody has seen it");
    assert_eq!(review.unanswered(), [&review.findings[0]]);

    for answer in [nothing_found(), earlier("unsure")] {
        assert_eq!(left(&after(&review, &answer)), [0, 1, 0]);
    }
    let agreed = after(&review, &earlier("gone"));
    assert_eq!(only(&agreed).state, rejected(Reply::Agrees));
    assert_eq!(left(&agreed), [0, 0, 0]);
}

#[test]
fn a_low_finding_is_never_disputed() {
    let review = lower(before(rejected(Reply::NotYet)));
    assert_eq!(left(&review), [0, 0, 0]);

    let next = after(&review, &earlier("still_there"));

    assert_eq!(left(&next), [0, 0, 0]);
}

/// Neither a claim nor a review takes the word of the user away.
#[test]
fn what_the_user_wants_stays_wanted() {
    let states = [
        (FindingState::Open, 1),
        (fixed(), 1),
        (rejected(Reply::NotYet), 1),
        (rejected(Reply::Agrees), 1),
        (gone(Some("d4e5f6")), 0),
    ];
    for (state, open) in states {
        let review = lower(decided(state.clone(), Decision::Wants));
        assert_eq!(left(&review), [open, 0, 0], "{state:?}");

        let next = after(&review, &earlier("still_there"));

        assert_eq!(only(&next).decision, Some(Decision::Wants));
        assert_eq!(left(&next), [1, 0, 0], "{state:?} and still there");
        let next = after(&review, &earlier("gone"));
        let is_open = matches!(state, FindingState::Rejected { .. });
        assert_eq!(left(&next), [usize::from(is_open), 0, 0], "{state:?}");
    }
}

/// Otherwise it would be enough to say it once more, but lower.
#[test]
fn a_finding_never_becomes_a_smaller_one() {
    let mut low = finding(2, LEAK);
    low["weight"] = json!("low");

    let review = next(FindingState::Open, &found(vec![low]));

    assert!(review.findings[0].starts_round());
}

#[test]
fn each_state_has_its_next_one() {
    let open = FindingState::Open;
    let (not_yet, not_agreed, agreed) = (
        rejected(Reply::NotYet),
        rejected(Reply::No),
        rejected(Reply::Agrees),
    );
    // The state, and what it becomes if it is still there, unsure and gone.
    let table = [
        (open.clone(), [&open, &open, &gone(None)]),
        // The claim stays until a review has looked.
        (fixed(), [&open, &fixed(), &gone(Some("d4e5f6"))]),
        (not_yet, [&not_agreed, &not_agreed, &agreed]),
        (not_agreed.clone(), [&not_agreed, &not_agreed, &agreed]),
        (agreed.clone(), [&not_agreed, &agreed, &agreed]),
        // It has come back.
        (gone(None), [&open, &gone(None), &gone(None)]),
        (gone(Some("a")), [&open, &gone(Some("a")), &gone(Some("a"))]),
    ];
    for (state, expected) in table {
        for (now, expected) in ["still_there", "unsure", "gone"].iter().zip(expected) {
            let review = next(state.clone(), &earlier(now));
            assert_eq!(&only(&review).state, expected, "{state:?}, {now}");
        }
        let silent = next(state.clone(), &nothing_found());
        assert_eq!(&only(&silent).state, expected[1], "{state:?}, no word");
    }
}

/// Silence is no word that it is gone.
#[test]
fn a_finding_that_nobody_mentions_stays_open() {
    let review = next(FindingState::Open, &nothing_found());

    let id = review.findings[0].id.clone();
    assert_eq!(review.open_for(&review.commit), Some(vec![id]));
}

/// The commit that was reviewed still has it.
#[test]
fn a_claim_to_have_fixed_it_closes_nothing() {
    let review = before(fixed());

    assert_eq!(
        review.open_for(&review.commit).map(|open| open.len()),
        Some(1)
    );
}

/// Lines move with every commit.
#[test]
fn a_finding_is_known_by_its_code_and_not_by_its_number() {
    let review = decided(FindingState::Open, no());
    let moved = format!("// New\n\n{}", CODE.replace("    take", "\ttake"));

    let case = Case::after(&review, &moved);
    let next = case.review(&found(vec![finding(4, LEAK)]));

    assert_eq!(only(&next).decision, Some(no()));
    let place = next.findings[0].place.as_ref().expect("place");
    assert_eq!(place.line, Some(4));
    assert_eq!(next.findings[0].seen, case.commit);
}

/// The user has rejected one place and not all others that look like it.
#[test]
fn an_answer_never_covers_another_place() {
    let review = decided(FindingState::Open, no());
    let answers = |answer: &Value| -> Vec<Option<Decision>> {
        let next = Case::after(&review, CODE).review(answer);
        next.findings.into_iter().map(|one| one.decision).collect()
    };

    // Line 4 has the same code as line 2.
    for line in [3, 4] {
        let other = found(vec![finding(line, LEAK)]);
        assert_eq!(answers(&other), [Some(no()), None], "{line}");
    }
    let both = found(vec![finding(2, LEAK), finding(4, LEAK)]);
    assert_eq!(answers(&both), [Some(no()), None]);
}

/// Nobody can tell which one of the lines it was.
#[test]
fn an_answer_is_lost_if_one_of_the_same_lines_goes() {
    let review = decided(FindingState::Open, no());
    let one_less = CODE.replacen("    take(visa);\n", "", 1);

    let case = Case::after(&review, &one_less);
    let next = case.review(&found(vec![finding(3, LEAK)]));

    assert_eq!(next.findings.len(), 2);
    assert!(next.findings[1].starts_round());
}

/// Without its lines, only the same file has the same line.
#[test]
fn an_answer_about_a_file_that_nobody_could_read_ends_with_its_change() {
    let kinds = [Text::TooLarge, Text::NotText, Text::Link, Text::Submodule];
    for (kind, line) in kinds
        .iter()
        .flat_map(|kind| [(kind, Some(1)), (kind, None)])
    {
        let changes = |content: &str| vec![file(PAY, Some(kind(content.into())))];
        let mut case = Case {
            changes: changes("1a2b"),
            ..Case::new()
        };
        let answer = found(vec![finding(line, LEAK)]);
        case.earlier = case.review(&answer).findings;
        assert_eq!(case.review(&answer).findings.len(), 1);

        case.changes = changes("3c4d");

        let next = case.review(&answer);
        assert_eq!(next.findings.len(), 2, "{:?}, {line:?}", case.changes);
    }
}

#[test]
fn a_finding_that_is_gone_and_found_again_is_there() {
    let answer = changed(earlier("gone"), "/findings", json!([finding(2, LEAK)]));

    let review = next(FindingState::Open, &answer);

    assert_eq!(only(&review).state, FindingState::Open);
}

#[test]
fn an_unknown_number_is_no_review() {
    for number in [0, 2] {
        let answer = changed(earlier("gone"), "/earlier/0/number", json!(number));
        let review = before(FindingState::Open);
        let read = Case::after(&review, CODE).read(&answer);
        assert_eq!(read, Err(NoReview::UnknownFinding));
    }
}

#[test]
fn what_the_reviewer_adds_is_kept() {
    let answer = changed(
        earlier("still_there"),
        "/earlier/0/words",
        json!("Only Visa\nis hidden now."),
    );

    let review = next(FindingState::Open, &answer);
    let silent = Case::after(&review, CODE).review(&nothing_found());

    assert_eq!(
        review.findings[0].more,
        Some(said("Only Visa is hidden now."))
    );
    assert_eq!(words(&review), [LEAK], "the words that the user knows");
    assert_eq!(silent.findings[0].more, None, "of the newest review only");
}

#[test]
fn a_new_line_is_looked_up_and_an_old_one_is_not_repeated() {
    let at = |line: Value| changed(earlier("still_there"), "/earlier/0/line", line);
    let cases = [
        (at(json!(3)), Some(3), Found::Yes),
        (at(json!(99)), Some(99), Found::NoLine),
        // The old number may be another line by now.
        (at(json!(null)), None, Found::Yes),
    ];
    for (answer, line, found) in cases {
        let review = next(FindingState::Open, &answer);
        let finding = &review.findings[0];
        let place = finding.place.as_ref().expect("place");
        assert_eq!((place.line, place.found), (line, found));
        assert_eq!(finding.seen, review.commit);
    }
    // Nobody has seen it in the new commit, so it is still about the old one.
    let review = next(FindingState::Open, &earlier("unsure"));
    let finding = &review.findings[0];
    assert_eq!(finding.place.as_ref().and_then(|it| it.line), Some(2));
    assert_ne!(finding.seen, review.commit);
}

#[test]
fn a_criterion_that_is_still_not_met_is_no_second_finding() {
    let not_met = |words: &str| {
        let answer = with("/criteria/1/answer", json!("not_met"));
        changed(answer, "/criteria/1/words", json!(words))
    };
    let review = Case::new().review(&not_met("Amex is taken too."));
    let case = Case::after(&review, CODE);
    let still = earlier("still_there")["earlier"].clone();

    let next = case.review(&changed(not_met("It takes Amex."), "/earlier", still));
    assert_eq!(words(&next), ["Amex is taken too."]);

    // One that is gone doesn't explain why the criterion isn't met.
    let gone = earlier("gone")["earlier"].clone();
    let next = case.review(&changed(not_met("Now it crashes."), "/earlier", gone));
    assert_eq!(words(&next), ["Amex is taken too.", "Now it crashes."]);
    assert!(next.findings[1].starts_round());
}

/// It was about what was wrong then.
#[test]
fn a_rejection_never_covers_what_else_is_wrong_with_a_criterion() {
    let not_met = with("/criteria/1/answer", json!("not_met"));
    let not_met = |words: &str| changed(not_met.clone(), "/criteria/1/words", json!(words));
    let mut review = Case::new().review(&not_met("Nothing tells about Amex."));
    review.findings[0].decision = Some(no());
    let case = Case::after(&review, CODE);

    let crash = not_met("It crashes.");
    assert_eq!(left(&case.review(&crash)), [1, 0, 0]);
    // The reviewer says that it is the same.
    let still = earlier("still_there")["earlier"].clone();
    let same = case.review(&changed(crash, "/earlier", still));
    assert_eq!(left(&same), [0, 0, 0]);
}

/// It was about what differed then.
#[test]
fn a_rejection_never_covers_another_difference() {
    let mut differs = finding(json!(null), "Refunds are missing.");
    differs["about"] = json!("not_described");
    let review = Case::new().review(&found(vec![differs]));
    let with_answer = |state: FindingState, decision: Option<Decision>| {
        let mut review = review.clone();
        review.findings[0].state = state;
        review.findings[0].decision = decision;
        Case::after(&review, CODE)
    };
    let differs = |answer: Value| changed(answer, "/description", json!("differs"));

    let by_user = with_answer(FindingState::Open, Some(no()));
    for answer in [nothing_found(), earlier("unsure"), earlier("gone")] {
        let read = by_user.read(&differs(answer));
        assert_eq!(read, Err(NoReview::NoWords));
    }
    let same = by_user.review(&differs(earlier("still_there")));
    assert_eq!(same.description, Some(Described::Differs));

    let by_writer = with_answer(rejected(Reply::NotYet), None);
    let read = by_writer.read(&differs(earlier("gone")));
    assert_eq!(read, Err(NoReview::NoWords));
    let silent = by_writer.review(&differs(nothing_found()));
    assert_eq!(left(&silent), [0, 1, 0]);
}

#[test]
fn a_low_finding_never_hides_a_criterion_that_is_not_met() {
    let mut low = finding(2, "It could be shorter.");
    low["criterion"] = json!(2);
    low["weight"] = json!("low");
    let review = Case::new().review(&found(vec![low]));
    let answer = changed(
        earlier("still_there"),
        "/criteria/1/answer",
        json!("not_met"),
    );
    let answer = changed(answer, "/criteria/1/words", json!("Amex is taken."));

    let next = Case::after(&review, CODE).review(&answer);

    assert!(!next.open_for(&next.commit).expect("a review").is_empty());
}

#[test]
fn an_earlier_finding_explains_a_description_that_still_differs() {
    let mut differs = finding(json!(null), "Refunds are missing.");
    differs["about"] = json!("not_described");
    let review = Case::new().review(&found(vec![differs]));
    let case = Case::after(&review, CODE);

    let answer = changed(earlier("still_there"), "/description", json!("differs"));
    let next = case.review(&answer);
    assert_eq!(next.description, Some(Described::Differs));

    let answer = changed(earlier("gone"), "/description", json!("differs"));
    assert_eq!(case.read(&answer), Err(NoReview::NoWords));
    let next = case.review(&earlier("gone"));
    assert_eq!(next.description, Some(Described::Fits));
}

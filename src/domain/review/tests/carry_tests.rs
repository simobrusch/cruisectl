//! What the next review does to the findings that are known.

use super::*;

const REASON: &str = "The log is only for tests.";

fn rejected(by: By) -> FindingState {
    FindingState::Rejected {
        reason: said(REASON),
        by,
    }
}

fn disputed() -> FindingState {
    FindingState::Disputed {
        reason: said(REASON),
    }
}

/// A review with one finding, which has this state since.
fn before(state: FindingState) -> ReviewAnswer {
    let mut review = Case::new().review(&found(vec![finding(2, LEAK)]));
    review.findings[0].state = state;
    review
}

/// What the next review makes of it, if its answer is this one.
fn next(state: FindingState, answer: &Value) -> ReviewAnswer {
    let review = before(state);
    let next = Case::after(&review, CODE).review(answer);
    assert_eq!(next.findings[0].id, review.findings[0].id);
    next
}

fn only_state(review: &ReviewAnswer) -> FindingState {
    let [finding] = &review.findings[..] else {
        panic!("{review:?}");
    };
    finding.state.clone()
}

#[test]
fn an_answer_carries_over_to_the_same_finding() {
    let again = found(vec![finding(2, LEAK)]);
    for answer in [&again, &earlier("still_there")] {
        let review = next(rejected(By::User), answer);

        assert_eq!(only_state(&review), rejected(By::User));
        assert_eq!(review.open_for(&review.commit), Some(Vec::new()));
        assert_eq!(review.disputes(), Vec::<&AiFinding>::new());
    }
}

#[test]
fn a_dispute_goes_to_the_user() {
    let again = found(vec![finding(2, LEAK)]);
    for state in [rejected(By::Writer), disputed()] {
        for answer in [&again, &earlier("still_there")] {
            let review = next(state.clone(), answer);

            assert_eq!(only_state(&review), disputed());
            assert_eq!(review.disputes(), [&review.findings[0]]);
            // The writer has said what it thinks.
            assert_eq!(review.open_for(&review.commit), Some(Vec::new()));
        }
    }
}

#[test]
fn a_low_finding_is_never_disputed() {
    let mut review = before(rejected(By::Writer));
    review.findings[0].weight = Weight::Low;

    let next = Case::after(&review, CODE).review(&earlier("still_there"));

    assert_eq!(only_state(&next), rejected(By::Writer));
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
    let fixed = || FindingState::Fixed(Sha("d4e5f6".into()));
    let (open, wanted, gone) = (FindingState::Open, FindingState::Wanted, FindingState::Gone);
    let (writer, user) = (rejected(By::Writer), rejected(By::User));
    // The state, and what it becomes if it is still there, unsure and gone.
    let table = [
        (open.clone(), [&open, &open, &gone]),
        // Only a claim.
        (fixed(), [&open, &open, &gone]),
        (wanted.clone(), [&wanted, &wanted, &gone]),
        (writer.clone(), [&disputed(), &writer, &writer]),
        (user.clone(), [&user, &user, &user]),
        // The reviewer has given in.
        (disputed(), [&disputed(), &disputed(), &writer]),
        // It has come back.
        (gone.clone(), [&open, &gone, &gone]),
    ];
    for (state, expected) in table {
        for (now, expected) in ["still_there", "unsure", "gone"].iter().zip(expected) {
            let review = next(state.clone(), &earlier(now));
            assert_eq!(&only_state(&review), expected, "{state:?}, {now}");
        }
        let silent = next(state.clone(), &nothing_found());
        assert_eq!(&only_state(&silent), expected[1], "{state:?}, no word");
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
    let review = before(FindingState::Fixed(Sha("d4e5f6".into())));

    assert_eq!(
        review.open_for(&review.commit).map(|open| open.len()),
        Some(1)
    );
}

#[test]
fn what_the_user_wants_starts_a_round_however_small() {
    let mut review = before(FindingState::Wanted);
    review.findings[0].weight = Weight::Low;

    assert!(review.findings[0].starts_round());
}

/// Lines move with every commit.
#[test]
fn a_finding_is_known_by_its_code_and_not_by_its_number() {
    let review = before(rejected(By::User));
    let moved = format!("// New\n\n{}", CODE.replace("    take", "\ttake"));

    let case = Case::after(&review, &moved);
    let next = case.review(&found(vec![finding(4, LEAK)]));

    assert_eq!(only_state(&next), rejected(By::User));
    let place = next.findings[0].place.as_ref().expect("place");
    assert_eq!(place.line, Some(4));
    assert_eq!(next.findings[0].seen, case.commit);
}

/// The user has rejected one place and not all others that look like it.
#[test]
fn an_answer_never_covers_another_place() {
    let review = before(rejected(By::User));
    let other = found(vec![finding(3, LEAK)]);
    let both = found(vec![finding(2, LEAK), finding(4, LEAK)]);

    let states = |answer: &Value| -> Vec<FindingState> {
        let next = Case::after(&review, CODE).review(answer);
        next.findings.into_iter().map(|one| one.state).collect()
    };

    let open = FindingState::Open;
    assert_eq!(states(&other), [rejected(By::User), open.clone()]);
    // Nobody can tell which of the two was meant, so both are asked about.
    assert_eq!(states(&both), [rejected(By::User), open.clone(), open]);
}

#[test]
fn the_worst_word_about_an_earlier_finding_counts() {
    let word = |now: &str| json!({"number": 1, "now": now, "line": null, "words": now});
    for (words, state) in [
        (["gone", "still_there"], FindingState::Open),
        (["still_there", "gone"], FindingState::Open),
        (["unsure", "gone"], FindingState::Open),
        (["gone", "gone"], FindingState::Gone),
    ] {
        let answer = with("/earlier", json!([word(words[0]), word(words[1])]));
        let review = next(FindingState::Open, &answer);
        assert_eq!(only_state(&review), state, "{words:?}");
    }
    // It is gone and there at once.
    let answer = changed(earlier("gone"), "/findings", json!([finding(2, LEAK)]));
    let review = next(FindingState::Open, &answer);
    assert_eq!(only_state(&review), FindingState::Open);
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
    assert_eq!(next.findings[1].state, FindingState::Open);
}

/// The user has rejected what was wrong then.
#[test]
fn a_rejection_never_covers_what_else_is_wrong_with_a_criterion() {
    let not_met = with("/criteria/1/answer", json!("not_met"));
    let not_met = |words: &str| changed(not_met.clone(), "/criteria/1/words", json!(words));
    let mut review = Case::new().review(&not_met("Nothing tells about Amex."));
    review.findings[0].state = rejected(By::User);
    let case = Case::after(&review, CODE);
    let states = |answer: &Value| -> Vec<FindingState> {
        let next = case.review(answer);
        next.findings.into_iter().map(|one| one.state).collect()
    };

    let crash = not_met("It crashes.");
    let still = earlier("still_there")["earlier"].clone();
    assert_eq!(states(&crash), [rejected(By::User), FindingState::Open]);
    // The reviewer says that it is the same.
    let same = changed(crash, "/earlier", still);
    assert_eq!(states(&same), [rejected(By::User)]);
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

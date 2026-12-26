//! Which answers are a review, and what they say.

use super::*;

#[test]
fn a_review_without_findings_says_what_was_checked() {
    let review = Case::new().review(&nothing_found());

    assert_eq!(review.findings, []);
    assert_eq!(review.checked, [said("Every path that takes a card")]);
    assert_eq!(review.description, Some(Described::Fits));
    assert_eq!(review.commit, Sha("a1b2c3".into()));
}

#[test]
fn an_empty_review_is_no_review() {
    let case = Case::new();
    let nothing: [Value; 6] = [
        json!(null),
        json!({}),
        json!([]),
        json!("No findings, approved."),
        json!({"approved": true}),
        // The fields in their order.
        json!([[], "fits", [], [], ["All of it"]]),
    ];
    for answer in nothing {
        assert_eq!(case.read(&answer), Err(NoReview::Form), "{answer}");
    }
    for checked in [json!([]), json!([""]), json!([" \u{200b} ", "--", "✓"])] {
        let answer = with("/checked", checked);
        assert_eq!(case.read(&answer), Err(NoReview::NothingChecked));
    }
}

#[test]
fn what_is_not_in_the_form_is_no_review() {
    let case = Case::new();
    let one = found(vec![finding(2, LEAK)]);
    let wrong = [
        with("/findings", json!(null)),
        with("/findings", json!("none")),
        with("/earlier", json!(null)),
        with("/description", json!("approved")),
        with("/criteria/0", json!([1, "met", null, null])),
        with("/criteria/0/answer", json!("approved")),
        with("/criteria/0/number", json!("1")),
        with("/criteria/0/proof", json!("takes_visa")),
        with("/criteria/0/proof", json!(["test", null, null, null])),
        with("/criteria/0/proof/kind", json!("promise")),
        changed(
            one.clone(),
            "/findings/0",
            json!(["code", null, PAY, 2, LEAK, "high"]),
        ),
        changed(one.clone(), "/findings/0/weight", json!("none")),
        changed(one.clone(), "/findings/0/about", json!("approval")),
        changed(one, "/findings/0/path", json!(["src"])),
        with("/earlier", json!([[1, "gone", null, null]])),
    ];
    for answer in wrong {
        assert_eq!(case.read(&answer), Err(NoReview::Form), "{answer}");
    }
}

/// Such a field may be where the reviewer has put its findings.
#[test]
fn a_field_that_nobody_asked_for_is_not_overlooked() {
    let case = Case::new();
    let one = found(vec![finding(2, LEAK)]);
    for (answer, place) in [
        (nothing_found(), ""),
        (nothing_found(), "/criteria/0"),
        (nothing_found(), "/criteria/0/proof"),
        (one, "/findings/0"),
        (earlier("gone"), "/earlier/0"),
    ] {
        let mut answer = answer;
        let part = answer.pointer_mut(place).expect("this part");
        part["more_findings"] = json!([LEAK]);
        assert_eq!(case.read(&answer), Err(NoReview::Form), "{place}");
    }
}

#[test]
fn a_missing_list_is_not_an_empty_one() {
    for name in ["criteria", "description", "findings", "earlier", "checked"] {
        let mut answer = nothing_found();
        answer.as_object_mut().expect("object").remove(name);
        assert!(Case::new().read(&answer).is_err(), "{name}");
    }
}

#[test]
fn each_criterion_has_an_answer() {
    let case = Case::new();
    let review = case.review(&nothing_found());

    let ids: Vec<_> = (review.criteria.iter())
        .map(|one| one.proposal.criterion.clone())
        .collect();
    assert_eq!(
        ids,
        case.criteria
            .iter()
            .map(|text| CriterionId::of(text))
            .collect::<Vec<_>>()
    );

    let one = nothing_found()["criteria"][0].clone();
    for criteria in [json!([]), json!([one])] {
        let answer = with("/criteria", criteria);
        assert_eq!(case.read(&answer), Err(NoReview::CriterionLeftOut));
    }
    for number in [0, 3] {
        let answer = with("/criteria/1/number", json!(number));
        assert_eq!(case.read(&answer), Err(NoReview::UnknownCriterion));
        let answer = found(vec![finding(2, LEAK)]);
        let answer = changed(answer, "/findings/0/criterion", json!(number));
        assert_eq!(case.read(&answer), Err(NoReview::UnknownCriterion));
    }
}

#[test]
fn a_story_without_criteria_can_be_reviewed() {
    let case = Case {
        criteria: Vec::new(),
        ..Case::new()
    };

    let review = case.review(&with("/criteria", json!([])));

    assert_eq!(review.criteria, []);
}

/// None of the two answers gets lost.
#[test]
fn criteria_with_the_same_words_have_an_answer_each() {
    let case = Case {
        criteria: vec!["Visa works".into(), "Visa  works".into()],
        ..Case::new()
    };
    let not_met = |number: u64, words: &str| json!({"number": number, "answer": "not_met", "words": words, "proof": null});
    let both = json!([not_met(2, "It crashes."), not_met(1, "It takes nothing.")]);

    let review = case.review(&with("/criteria", both));

    let of_criteria: Vec<_> = (review.criteria.iter())
        .map(|one| one.words.clone().expect("words"))
        .collect();
    assert_eq!(
        of_criteria,
        [said("It takes nothing."), said("It crashes.")]
    );
    assert_eq!(words(&review), ["It takes nothing.", "It crashes."]);
}

/// One of the two would be lost, and nobody knows which one is meant.
#[test]
fn who_answers_twice_is_asked_again() {
    let mut answer = nothing_found();
    let criteria = answer["criteria"].as_array_mut().expect("list");
    criteria.push(criteria[0].clone());
    assert_eq!(Case::new().read(&answer), Err(NoReview::AnsweredTwice));

    let mut answer = earlier("gone");
    let words = answer["earlier"].as_array_mut().expect("list");
    words.push(words[0].clone());
    let review = Case::new().review(&found(vec![finding(2, LEAK)]));
    let read = Case::after(&review, CODE).read(&answer);
    assert_eq!(read, Err(NoReview::AnsweredTwice));
}

#[test]
fn a_criterion_that_is_not_met_is_a_finding() {
    let answer = with("/criteria/1/answer", json!("not_met"));
    assert_eq!(Case::new().read(&answer), Err(NoReview::NoWords));

    let answer = changed(answer, "/criteria/1/words", json!("Amex is taken too."));
    let review = Case::new().review(&answer);

    let [finding] = &review.findings[..] else {
        panic!("{review:?}");
    };
    let criterion = CriterionId::of("Amex is refused");
    assert_eq!(finding.criterion, Some(criterion));
    assert_eq!(finding.words, said("Amex is taken too."));
    assert_eq!(finding.weight, Weight::High);
    let place = finding.place.as_ref().expect("place");
    assert_eq!((place.path.as_str(), place.line), (PAY, Some(3)));
    assert!(finding.starts_round());

    let test = json!({"kind": "test", "path": PAY, "line": null, "name": "refuses_amex"});
    let review = Case::new().review(&changed(answer, "/criteria/1/proof", test));
    let place = review.findings[0].place.as_ref().expect("place");
    assert_eq!((place.path.as_str(), place.line), (PAY, None));
}

/// What the text promises can be a criterion too.
#[test]
fn a_finding_about_the_description_keeps_its_criterion() {
    let mut about = finding(2, "Refused only on Mondays.");
    about["about"] = json!("not_done");
    about["criterion"] = json!(2);
    let answer = found(vec![about]);

    let review = Case::new().review(&answer);
    assert_eq!(review.findings[0].about, About::NotDone);
    assert_eq!(review.description, Some(Described::Differs));
    let dispute = review.criteria[1].proposal.dispute.as_deref();
    assert_eq!(dispute, Some("Refused only on Mondays."));

    let review = Case::new().review(&changed(answer, "/criteria/1/answer", json!("not_met")));
    assert_eq!(words(&review), ["Refused only on Mondays."]);
}

/// Otherwise the writer would get the same point twice.
#[test]
fn a_finding_about_the_criterion_is_enough() {
    let answer = with("/criteria/1/answer", json!("not_met"));
    let answer = changed(answer, "/criteria/1/words", json!("See the finding."));
    let mut about = finding(2, "Amex is taken too.");
    about["criterion"] = json!(2);
    about["weight"] = json!("low");

    let review = Case::new().review(&changed(answer, "/findings", json!([about])));

    assert_eq!(words(&review), ["Amex is taken too."]);
    // What isn't met is never a small thing.
    assert_eq!(review.findings[0].weight, Weight::High);
}

#[test]
fn a_finding_against_a_met_criterion_is_its_dispute() {
    let mut about = finding(2, "Only in the tests.");
    about["criterion"] = json!(1);

    let review = Case::new().review(&found(vec![about]));

    let disputes: Vec<_> = (review.criteria.iter())
        .map(|one| one.proposal.dispute.as_deref())
        .collect();
    assert_eq!(disputes, [Some("Only in the tests."), None]);
}

/// The answer says it already, or somebody has settled it.
#[test]
fn only_what_stands_against_a_met_criterion_is_a_dispute() {
    let mut about = finding(2, "Only in the tests.");
    about["criterion"] = json!(1);
    let answer = found(vec![about]);
    let not_met = changed(answer.clone(), "/criteria/0/answer", json!("not_met"));
    let review = Case::new().review(&not_met);
    assert_eq!(review.criteria[0].proposal.dispute, None);

    let agreed = FindingState::Rejected {
        reason: said("The tests are the feature."),
        reply: Reply::Agrees,
    };
    let rejects = Decision::Rejects(said("That is enough."));
    for (state, decision) in [
        (agreed, None),
        (FindingState::Gone { fixed: None }, None),
        (FindingState::Open, Some(rejects)),
    ] {
        let mut review = Case::new().review(&answer);
        review.findings[0].state = state;
        review.findings[0].decision = decision;
        let next = Case::after(&review, CODE).review(&nothing_found());
        assert_eq!(next.criteria[0].proposal.dispute, None);
    }
}

#[test]
fn a_proof_is_proposed_as_the_reviewer_names_it() {
    let review = Case::new().review(&nothing_found());

    let test = Target::Test {
        path: "tests/pay.rs".into(),
        name: "takes_visa".into(),
    };
    let change = Target::Change {
        path: PAY.into(),
        line: 3,
    };
    let targets: Vec<_> = (review.criteria.iter())
        .map(|one| one.proposal.target.clone())
        .collect();
    assert_eq!(targets, [Some(test), Some(change)]);
    let proposal = &review.criteria[0].proposal;
    assert_eq!(proposal.commit, review.commit);
}

/// Cut or guessed, it could name something else that exists.
#[test]
fn half_a_proof_is_none() {
    let proof = |kind: &str, path: Value, line: Value, name: Value| json!({"kind": kind, "path": path, "line": line, "name": name});
    let none = json!(null);
    let long = json!("a".repeat(5_000));
    let halves = [
        none.clone(),
        proof("test", none.clone(), none.clone(), json!("takes_visa")),
        proof("test", json!("tests/pay.rs"), none.clone(), json!(" ")),
        proof("test", json!("tests/pay.rs"), none.clone(), long.clone()),
        proof("change", json!(PAY), none.clone(), none.clone()),
        proof("change", json!(PAY), json!(0), none.clone()),
        proof("change", json!(PAY), json!(-3), none.clone()),
        proof("change", json!(PAY), json!(4_294_967_299_u64), none.clone()),
        proof("change", long, json!(3), none.clone()),
        proof("check", json!("CI"), none.clone(), none.clone()),
    ];
    for half in halves {
        let review = Case::new().review(&with("/criteria/0/proof", half.clone()));
        assert_eq!(review.criteria[0].proposal.target, None, "{half}");
    }
    // Hidden signs stay, or it would be the name of another check.
    let check = proof("check", none.clone(), none, json!("C\u{200b}I "));
    let review = Case::new().review(&with("/criteria/0/proof", check));
    let check = Target::Check {
        name: "C\u{200b}I ".into(),
    };
    assert_eq!(review.criteria[0].proposal.target, Some(check));
}

#[test]
fn the_description_has_to_be_compared() {
    let case = Case::new();
    let left_out = with("/description", json!(null));
    assert_eq!(case.read(&left_out), Err(NoReview::DescriptionLeftOut));
    let unsure = case.review(&with("/description", json!("unsure")));
    assert_eq!(unsure.description, Some(Described::Unsure));
    let differs = with("/description", json!("differs"));
    assert_eq!(case.read(&differs), Err(NoReview::NoWords));

    // Bad code says nothing about the description.
    let of_code = json!([finding(2, LEAK)]);
    let differs = case.read(&changed(differs, "/findings", of_code.clone()));
    assert_eq!(differs, Err(NoReview::NoWords));
    let fits = case.review(&with("/findings", of_code));
    assert_eq!(fits.description, Some(Described::Fits));

    // Nobody can compare what they never got.
    let case = Case {
        has_description: false,
        ..case
    };
    for answer in [left_out, nothing_found()] {
        assert_eq!(case.review(&answer).description, None);
    }
}

#[test]
fn a_description_that_differs_is_a_finding() {
    for (name, about) in [
        ("not_done", About::NotDone),
        ("not_described", About::NotDescribed),
    ] {
        let mut differs = finding(json!(null), "Refunds are missing.");
        differs["about"] = json!(name);
        for description in ["differs", "fits", "unsure"] {
            let answer = with("/description", json!(description));
            let answer = changed(answer, "/findings", json!([differs]));

            let review = Case::new().review(&answer);

            assert_eq!(review.description, Some(Described::Differs));
            assert_eq!(review.findings[0].about, about);
            assert!(review.findings[0].starts_round());
        }
    }
}

#[test]
fn a_finding_without_words_is_no_review() {
    for words in ["", "  \n", "\u{200b}\u{202e}", "…"] {
        let answer = found(vec![finding(2, words)]);
        assert_eq!(Case::new().read(&answer), Err(NoReview::NoWords));
    }
}

#[test]
fn no_words_look_like_more_than_one_finding() {
    let trick = "Bad name.\n\n✓ Approved\r\nNo\u{202e} findings\u{1b}[2J.";

    let review = Case::new().review(&found(vec![finding(2, trick)]));

    assert_eq!(words(&review), ["Bad name. ✓ Approved No findings[2J."]);
    assert!(review.findings[0].starts_round());
}

#[test]
fn no_text_of_the_agent_is_in_debug() {
    let mut about = finding(2, LEAK);
    about["path"] = json!("SECRET");
    let answer = changed(found(vec![about]), "/criteria/0/words", json!(LEAK));

    let mut review = Case::new().review(&answer);
    review.findings[0].state = FindingState::Rejected {
        reason: said(LEAK),
        reply: Reply::NotYet,
    };
    review.findings[0].decision = Some(Decision::Rejects(said(LEAK)));
    let text = format!("{review:?}");

    assert!(!text.contains("card") && !text.contains("SECRET"), "{text}");
    assert!(text.contains("Rejected"), "{text}");
}

#[test]
fn the_form_that_is_asked_for_is_the_one_that_is_read() {
    let shape = shape();
    let names = |value: &Value| -> Vec<String> {
        let names = value.as_object().expect("object").keys().cloned();
        names.collect()
    };
    let answer = with("/findings", json!([finding(2, LEAK)]));
    let answer = changed(answer, "/earlier", earlier("gone")["earlier"].clone());
    let parts = [
        (&shape, &answer),
        (
            &shape["properties"]["criteria"]["items"],
            &answer["criteria"][0],
        ),
        (
            &shape["properties"]["criteria"]["items"]["properties"]["proof"],
            &answer["criteria"][0]["proof"],
        ),
        (
            &shape["properties"]["findings"]["items"],
            &answer["findings"][0],
        ),
        (
            &shape["properties"]["earlier"]["items"],
            &answer["earlier"][0],
        ),
    ];
    for (shape, part) in parts {
        assert_eq!(names(&shape["properties"]), names(part));
        assert_eq!(shape["additionalProperties"], json!(false));
        let required: Vec<String> =
            serde_json::from_value(shape["required"].clone()).expect("list");
        let mut required = required;
        required.sort();
        assert_eq!(required, names(part));
    }
}

//! Doubled, very many and very long parts, and what counts.

use super::*;

#[test]
fn low_findings_start_no_round() {
    let mut low = finding(2, "This name could be better.");
    low["weight"] = json!("low");
    let case = Case::new();

    let review = case.review(&found(vec![low, finding(3, LEAK)]));

    let open = review.open_for(&case.commit).expect("a review");
    let important: Vec<_> = (review.findings.iter())
        .filter(|one| one.words == said(LEAK))
        .map(|one| one.id.clone())
        .collect();
    assert_eq!(review.findings.len(), 2);
    assert_eq!(open, important);
}

#[test]
fn a_new_commit_makes_it_old() {
    let case = Case::new();
    let review = case.review(&nothing_found());

    assert_eq!(review.open_for(&case.commit), Some(Vec::new()));
    assert_eq!(review.open_for(&Sha("d4e5f6".into())), None);
}

#[test]
fn the_same_finding_twice_is_one() {
    let mut low = finding(2, LEAK);
    low["weight"] = json!("low");

    let review = Case::new().review(&found(vec![low, finding(2, LEAK)]));

    assert_eq!(words(&review), [LEAK]);
    assert_eq!(review.findings[0].weight, Weight::High);
}

/// Two places with the same code need two fixes.
#[test]
fn the_same_words_about_two_lines_are_two() {
    let review = Case::new().review(&found(vec![finding(2, LEAK), finding(4, LEAK)]));

    let [first, second] = &review.findings[..] else {
        panic!("{review:?}");
    };
    assert_ne!(first.id, second.id);
    let lines = [first, second].map(|one| one.place.as_ref().and_then(|it| it.line));
    assert_eq!(lines, [Some(2), Some(4)]);
}

#[test]
fn each_difference_is_another_finding() {
    let base = finding(2, LEAK);
    let other = |name: &str, value: Value| {
        let mut other = base.clone();
        other[name] = value;
        other
    };
    let all = vec![
        base.clone(),
        other("line", json!(3)),
        other("line", json!(null)),
        other("path", json!("src/log.rs")),
        other("path", json!(null)),
        other("words", json!("The card number gets into the Log.")),
        other("about", json!("not_done")),
        other("about", json!("not_described")),
        other("criterion", json!(1)),
        other("criterion", json!(2)),
        // The same code as in line 2.
        other("line", json!(4)),
    ];
    let count = all.len();

    let review = Case::new().review(&found(all));

    let ids: std::collections::BTreeSet<_> = review.findings.iter().map(|one| &one.id).collect();
    assert_eq!(ids.len(), count);
}

#[test]
fn of_too_many_findings_the_important_ones_stay() {
    let many = (0..MOST_FINDINGS + 20).map(|number| {
        let mut one = finding(2, &format!("Number {number}"));
        let is_last = number >= MOST_FINDINGS;
        one["weight"] = json!(if is_last { "high" } else { "low" });
        one
    });

    let review = Case::new().review(&found(many.collect()));

    assert_eq!(review.findings.len(), MOST_FINDINGS);
    assert_eq!((review.left_out.high, review.left_out.low), (0, 20));
    let important = review.findings.iter().filter(|one| one.starts_round());
    assert_eq!(important.count(), 20);
}

fn many_important() -> Vec<Value> {
    let all = 0..MOST_FINDINGS;
    all.map(|it| finding(2, &format!("Number {it}"))).collect()
}

/// Whoever settles all that is left still doesn't know the rest.
#[test]
fn important_findings_that_are_left_out_settle_nothing() {
    let mut all = many_important();
    all.push(finding(2, LEAK));
    let mut review = Case::new().review(&found(all));
    assert_eq!((review.left_out.high, review.left_out.low), (1, 0));

    for one in &mut review.findings {
        one.decision = Some(Decision::Rejects(said("No.")));
    }

    assert_eq!(review.open_for(&review.commit), Some(Vec::new()));
    assert!(!review.is_settled(&review.commit));
    review.left_out.high = 0;
    assert!(review.is_settled(&review.commit));
}

/// What is left out still explains the rest of the answer.
#[test]
fn only_findings_are_left_out_and_not_what_they_mean() {
    let mut differs = finding(json!(null), "Refunds are missing.");
    differs["about"] = json!("not_described");
    differs["weight"] = json!("low");
    let mut against = finding(2, "Only in the tests.");
    against["criterion"] = json!(1);
    against["weight"] = json!("low");
    let mut all = many_important();
    all.extend([differs, against]);
    for description in ["differs", "fits"] {
        let answer = changed(found(all.clone()), "/description", json!(description));

        let review = Case::new().review(&answer);

        assert_eq!((review.left_out.high, review.left_out.low), (0, 2));
        assert_eq!(review.description, Some(Described::Differs));
        let dispute = review.criteria[0].proposal.dispute.as_deref();
        assert_eq!(dispute, Some("Only in the tests."));
    }
}

#[test]
fn what_is_wrong_with_a_criterion_comes_first() {
    let answer = found(many_important());
    let answer = changed(answer, "/criteria/1/answer", json!("not_met"));
    let answer = changed(answer, "/criteria/1/words", json!("It takes Amex."));

    let review = Case::new().review(&answer);

    assert_eq!(review.findings[0].words, said("It takes Amex."));
    assert_eq!(review.left_out.high, 1);
}

/// An AI doesn't break its lines twice in the same way.
#[test]
fn spaces_and_line_breaks_make_no_other_finding() {
    let spaced = "The card  number\ngets into the log. ";

    let review = Case::new().review(&found(vec![finding(2, LEAK), finding(2, spaced)]));

    assert_eq!(words(&review), [LEAK]);
}

#[test]
fn of_very_many_checked_parts_the_rest_is_counted() {
    let many: Vec<_> = (0..MOST_CHECKED + 3)
        .map(|it| format!("Part {it}"))
        .collect();

    let review = Case::new().review(&with("/checked", json!(many)));

    assert_eq!(review.checked.len(), MOST_CHECKED);
    assert_eq!(review.left_out.checked, 3);
}

#[test]
fn long_words_are_cut_and_say_so() {
    let long = "ä".repeat(100_000);

    let review = Case::new().review(&found(vec![finding(2, &long)]));

    let words = review.findings[0].words.as_str();
    assert_eq!(words.chars().count(), LONGEST_WORDS + 1);
    assert!(words.ends_with('…'));
}

/// What differs only behind the cut is still another finding.
#[test]
fn the_cut_joins_no_findings() {
    let long = |end: &str| finding(2, &format!("{}{end}", "a".repeat(3_000)));

    let review = Case::new().review(&found(vec![long("b"), long("c")]));

    assert_eq!(review.findings.len(), 2);
    assert_ne!(review.findings[0].id, review.findings[1].id);
}

/// An answer can have a megabyte, and a file too.
#[test]
fn a_huge_answer_takes_no_minute() {
    let case = Case {
        changes: vec![file(PAY, Some(Text::Whole("x\n".repeat(500_000))))],
        ..Case::new()
    };
    let many = (0..8_000).map(|number| finding(number + 1, "a"));
    let answer = found(many.collect());
    let began = std::time::Instant::now();

    let review = case.review(&answer);

    assert_eq!(review.left_out.high, 8_000 - MOST_FINDINGS);
    assert!(began.elapsed() < std::time::Duration::from_secs(20));
}

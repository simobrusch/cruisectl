//! Assertions that an existing test lost.

use super::languages::*;
use super::*;

/// Long enough to be known under another name: four assertions, and code that
/// stays. The second one fails.
const FOUR: [(&Tongue, [&str; 5]); 5] = [
    (
        &RUST,
        [
            "let bill = bill(3, \"Ada\", true);\nlet sum = pay(&bill, 2, 4);\nlog(sum, bill.id);",
            "assert_eq!(sum.total, 12);",
            "assert_eq!(sum.rest, 0);",
            "assert_eq!(bill.name, \"Ada\");",
            "assert!(bill.is_paid(sum));",
        ],
    ),
    (
        &SCRIPT,
        [
            "const bill = make(3, 'Ada', true);\nconst sum = pay(bill, 2, 4);\nlog(sum, bill.id);",
            "expect(sum.total).toBe(12);",
            "expect(sum.rest).toBe(0);",
            "expect(bill.name).toBe('Ada');",
            "expect(bill.paid).toBe(true);",
        ],
    ),
    (
        &PYTHON,
        [
            "    bill = make(3, 'Ada', True)\n    total = pay(bill, 2, 4)\n    log(total, bill.id)",
            "    assert total.sum == 12",
            "    assert total.rest == 0",
            "    self.assertEqual(bill.name, 'Ada')",
            "    assert is_paid(bill)",
        ],
    ),
    (
        &GO,
        [
            "bill := make(3, \"Ada\", true)\nsum := pay(bill, 2, 4)\nlog(sum, bill.ID)",
            "if sum.Total != 12 {\nt.Errorf(\"total %d\", sum.Total)\n}",
            "if sum.Rest != 0 {\nt.Errorf(\"rest %d\", sum.Rest)\n}",
            "assert.Equal(t, \"Ada\", bill.Name)",
            "require.True(t, bill.IsPaid(sum))",
        ],
    ),
    (
        &JAVA,
        [
            "Bill bill = make(3, \"Ada\", true);\nSum sum = pay(bill, 2, 4);\nlog(sum, bill.id);",
            "assertEquals(12, sum.total());",
            "assertThat(sum.rest()).isEqualTo(0);",
            "assertEquals(\"Ada\", bill.name());",
            "assertTrue(bill.isPaid(sum));",
        ],
    ),
];

#[test]
fn a_lost_assertion_is_a_finding_under_any_name() {
    for (tongue, parts) in FOUR {
        let was = tongue.test(&parts.join("\n"));
        for lost in [&[2][..], &[1, 2], &[1, 2, 3], &[4], &[1, 2, 3, 4]] {
            let left = (0..5).filter(|i| !lost.contains(i)).map(|i| parts[i]);
            let left = left.collect::<Vec<_>>().join("\n");
            assert_eq!(
                tongue.verdict(&was, &tongue.test(&left)),
                finding(),
                "{left}"
            );
            // With less in common, nobody knows it under another name.
            let (kinds, notes) = tongue.verdict(&was, &tongue.renamed(&left));
            assert!(kinds == [WEAKER] || kinds == [WeakKind::TestGone], "{left}");
            assert_eq!(notes, []);
        }
        let all = parts.join("\n");
        assert_eq!(tongue.verdict(&was, &tongue.renamed(&all)), nothing());
        // The order plays no part, and neither does a comment.
        let turned = [parts[0], parts[4], parts[3], parts[1], parts[2]].join("\n");
        assert_eq!(tongue.verdict(&was, &tongue.test(&turned)), nothing());
    }
}

#[test]
fn an_assertion_that_says_nothing_takes_no_place() {
    let more = [
        "assert!(true);",
        "expect(1).toBe(1);",
        "    assert True",
        "assert.True(t, true)",
        "assertTrue(true);",
    ];
    for ((tongue, parts), more) in FOUR.into_iter().zip(more) {
        let was = tongue.test(&parts.join("\n"));
        let mut now = parts;
        now[2] = more;
        let now = tongue.test(&now.join("\n"));
        assert_eq!(tongue.verdict(&was, &now), finding(), "{now}");
    }
}

#[test]
fn an_assertion_that_never_runs_is_lost() {
    let off = |tongue: &Tongue, was: &str, now: &str| {
        let (was, now) = (tongue.test(was), tongue.test(now));
        assert_eq!(tongue.verdict(&was, &now), finding(), "{now}");
    };
    off(
        &RUST,
        "let a = pay();\nassert_eq!(a, 1);",
        "let a = pay();\nif false { assert_eq!(a, 1); }",
    );
    off(
        &SCRIPT,
        "const a = pay();\nexpect(a).toBe(1);",
        "const a = pay();\nif (false) { expect(a).toBe(1); }",
    );
    off(
        &SCRIPT,
        "const a = pay();\nexpect(a).toBe(1);",
        "const a = pay();\nfor (; false;) { expect(a).toBe(1); }",
    );
    off(
        &PYTHON,
        "    a = pay()\n    assert a == 1",
        "    a = pay()\n    if False:\n        assert a == 1",
    );
    off(
        &GO,
        "a := pay()\nassert.Equal(t, 1, a)",
        "a := pay()\nif false {\nassert.Equal(t, 1, a)\n}",
    );
    off(
        &JAVA,
        "int a = pay();\nassertEquals(1, a);",
        "int a = pay();\nif (false) { assertEquals(1, a); }",
    );
}

#[test]
fn as_many_new_assertions_anywhere_in_the_test_are_a_note() {
    let was = "expect(pay()).toBe(1);\nexpect(buy()).toBe(2);\nexpect(log()).toBe(3);";
    let now = |more: &str| format!("expect(buy()).toBe(2);\n{more}");
    let two = now("expect(more()).toBe(3);\nexpect(b(1)).toBe(3);");
    let first = "expect(more()).toBe(3);\nexpect(b(1)).toBe(3);\nexpect(buy()).toBe(2);";
    SCRIPT.check(was, &unsure(), &[&two, first]);
    let few = [
        now("expect(more()).toBe(3);"),
        // Those that ask for little don't count.
        now("expect(more()).toBe(3);\nexpect(b(1)).toBeDefined();"),
        now("expect(more()).toBe(3);\nexpect(1).toBe(1);"),
        now("expect(more()).toBe(3);\nexpect(pay() === 1 || true).toBe(true);"),
    ];
    SCRIPT.check(was, &finding(), &few.each_ref().map(|it| &**it));
}

#[test]
fn an_assertion_in_a_function_that_the_test_does_not_call_is_lost() {
    let later = [
        "fn later(sum: Sum) {\nassert_eq!(sum.total, 12);\n}\n",
        "export function later(sum) {\nexpect(sum.total).toBe(12);\n}\n",
        "def later(total):\n    assert total.sum == 12\n",
        "func later(t *testing.T, sum Sum) {\nif sum.Total != 12 {\nt.Errorf(\"no\")\n}\n}\n",
        "class Later {\nstatic void later(Sum sum) {\nassertEquals(12, sum.total());\n}\n}\n",
    ];
    for ((tongue, parts), later) in FOUR.into_iter().zip(later) {
        let was = tongue.test(&parts.join("\n"));
        let now = |line| {
            let mut now = parts;
            now[1] = line;
            tongue.test(&now.join("\n"))
        };
        let call = if tongue.path.ends_with("py") {
            "    later(total)"
        } else {
            "later(sum)"
        };
        for (line, expected) in [("", finding()), (call, nothing())] {
            let now = now(line);
            let here = format!("{now}{later}");
            assert_eq!(tongue.verdict(&was, &here), expected, "{here}");
            let path = tongue.path.replace("a.", "b.").replace("a_", "b_");
            let path = path.replace("_a", "_b").replace("ATest", "BTest");
            let elsewhere = [pair(tongue.path, &was, &now), created(&path, later)];
            assert_eq!(verdict(&elsewhere), expected, "{now}\n{path}");
        }
    }
    // A call of another helper doesn't count.
    let with = |code: &str, more: &str| {
        let check = "function check() {\nexpect(b()).toBe(2);\n}\n";
        format!("{check}{more}{}", SCRIPT.test(code))
    };
    let was = with("check();\nexpect(pay()).toBe(1);", "");
    let later = "export function later() {\nexpect(pay()).toBe(1);\n}\n";
    assert_eq!(SCRIPT.verdict(&was, &with("check();", later)), finding());
}

#[test]
fn an_assertion_can_move_to_another_test_or_helper() {
    let test = |name: &str, code: &str| format!("it('{name}', () => {{\n{code}\n}});\n");
    let (one, two) = ("expect(pay(1)).toBe(1);", "expect(pay(2)).toBe(2);");
    let was = test("pays", &[one, two].join("\n"));
    let of = |now: &str| verdict(&[pair("a.test.ts", &was, now)]);
    let split = test("pays", one) + &test("pays twice", two);
    assert_eq!(of(&split), nothing());
    let files = [
        pair("a.test.ts", &was, &test("pays", one)),
        created("b.test.ts", &test("pays twice", two)),
    ];
    assert_eq!(verdict(&files), nothing());
    let helper = format!(
        "function check() {{\n{two}\n}}\n{}",
        test("pays", &format!("{one}\ncheck();"))
    );
    assert_eq!(of(&helper), nothing());
    // The helper calls the values something else.
    let other = helper
        .replace("check()", "check(sum)")
        .replace("expect(pay(2)).toBe(2)", "expect(sum).toBe(2)");
    assert_eq!(of(&other), unsure());
    // This one checks nothing.
    let empty = other.replace("expect(sum).toBe(2);", "log(sum);");
    assert_eq!(of(&empty), finding());
    let unseen = test("pays", &format!("{one}\nverifySum(2);"));
    assert_eq!(of(&unseen), unsure());
    // One can't take the place of two.
    let three = was.clone() + &test("buys", &format!("expect(buy()).toBe(1);\n{two}"));
    let now = test("pays", one) + &test("buys", "expect(buy()).toBe(1);") + &test("new", two);
    assert_eq!(verdict(&[pair("a.test.ts", &three, &now)]), finding());
    // What came from another test does not make up for a lost one.
    let both = was.clone() + &test("buys", "expect(buy()).toBe(1);");
    let now = test("pays", one) + &test("buys", two);
    assert_eq!(verdict(&[pair("a.test.ts", &both, &now)]), finding());
}

#[test]
fn a_part_of_a_test_keeps_its_own_assertions() {
    let part = |code: &str| {
        GO.test(&format!(
            "assert.Equal(t, 1, a())\nt.Run(\"b\", func(t *testing.T) {{\n{code}\n}})"
        ))
    };
    let was = part("assert.Equal(t, 1, b())\nassert.Equal(t, 1, c())");
    let now = part("assert.Equal(t, 1, b())");
    assert_eq!(GO.verdict(&was, &now), finding());
}

#[test]
fn a_finding_shows_the_lost_and_the_new_assertion() {
    let was = SCRIPT.test("expect(pay(1)).toBe(1);\nexpect(pay(2)).toBe(2);");
    let now = SCRIPT.test("expect(pay(1)).toBe(1);");
    let lost = found("a.test.ts", &was, &now);
    assert_eq!(lost[0].was, "expect(pay(2)).toBe(2)");
    assert_eq!(lost[0].now, "");
    assert_eq!(lost[0].line, Some(1));
    assert!(lost[0].words.contains("\"pays\""), "{}", lost[0].words);
    let now = SCRIPT.test("expect(pay(1)).toBe(1);\nexpect(pay(2)).toBeDefined();");
    let weaker = found("a.test.ts", &was, &now);
    assert_eq!(weaker[0].was, "expect(pay(2)).toBe(2)");
    assert_eq!(weaker[0].now, "expect(pay(2)).toBeDefined()");
    assert_ne!(lost[0].id, weaker[0].id);
}

#[test]
fn equal_assertions_in_other_places_are_told_apart() {
    let steps = |sums: [i32; 4]| -> String {
        let step = |sum: &i32| format!("reap();\nassert_eq!(waits.get(), {sum});\n");
        sums.iter().map(step).collect()
    };
    RUST.check(&steps([0, 0, 0, 1]), &unsure(), &[&steps([1, 1, 1, 2])]);
    RUST.check(&steps([1, 1, 1, 2]), &unsure(), &[&steps([0, 0, 0, 1])]);
    let calls = |codes: [i32; 4]| -> String {
        let call =
            |(i, code)| format!("expect(a[{i}].body).toBe('{i}');\nexpect(code).toBe({code});\n");
        (0..).zip(codes).map(call).collect()
    };
    SCRIPT.check(
        &calls([200, 300, 201, 500]),
        &unsure(),
        &[&calls([500, 500, 201, 500])],
    );
}

#[test]
fn a_java_assertion_can_have_another_name() {
    let fails = |word: &str| {
        format!("Throwable a = pay();\n{word}(a).isInstanceOf(E.class).hasMessage(\"b\");")
    };
    JAVA.check(&fails("assertThat"), &unsure(), &[&fails("then")]);
    JAVA.check(
        &fails("then"),
        &finding(),
        &[
            "Throwable a = pay();",
            "Throwable a = pay();\nthen(a).isNotNull();",
        ],
    );
}

/// The user accepts that all of them are gone.
#[test]
fn all_lost_assertions_are_shown() {
    let check = |number: usize| format!("    assert_eq!(total({number}), {:?});\n", "x".repeat(40));
    let test = |count: usize| {
        let checks: String = (0..count).map(check).collect();
        format!("#[test]\nfn pays() {{\n{checks}}}\n")
    };
    let [weak] = &found("tests/pay.rs", &test(40), &test(1))[..] else {
        panic!("one finding");
    };
    assert_eq!(weak.was.matches("assert_eq!").count(), 39);
    assert!(weak.is_whole());
    // The test is still there, so this is where it is now.
    assert!(!weak.is_old_line);
}

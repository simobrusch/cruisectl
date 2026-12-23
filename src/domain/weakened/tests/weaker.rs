//! Assertions that ask for less than the ones in whose place they stand.

use super::languages::*;

#[test]
fn an_assertion_that_only_asks_for_something_is_weaker_in_rust() {
    let was = "let sum = pay(2);\nassert_eq!(sum, Some(2));";
    let to = |now: &str| format!("let sum = pay(2);\n{now}");
    let weak = [
        "assert!(sum.is_some());",
        "assert!(!sum.is_none());",
        "assert_ne!(sum, None);",
        "assert!(matches!(sum, Some(_)));",
        "assert!(sum.is_some(), \"no sum {}\", 1);",
        "assert_eq!(sum.is_some(), true);",
        "assert!(sum.is_ok() || sum.is_ok());",
        "sum.unwrap();",
        "assert!(matches!(sum, _));",
        "assert!(sum == Some(2) || true);",
        "assert!(!(sum != Some(2) && false));",
    ];
    RUST.check(was, &finding(), &weak.map(to).each_ref().map(|it| &**it));
    let other = [
        "assert_eq!(sum, Some(3));",
        "assert!(is_fine(&sum));",
        "assert!(sum > Some(1));",
    ];
    RUST.check(was, &unsure(), &other.map(to).each_ref().map(|it| &**it));
}

#[test]
fn an_assertion_that_only_asks_for_something_is_weaker_in_script() {
    let was = "const sum = pay(2);\nexpect(sum).toBe(2);";
    let to = |now: &str| format!("const sum = pay(2);\n{now}");
    let weak = [
        "expect(sum).toBeDefined();",
        "expect(sum).toBeTruthy();",
        "expect(sum).not.toBeNull();",
        "expect(sum).not.toBeUndefined();",
        "expect(sum).not.toBe(null);",
        "expect(sum).not.toBe(undefined);",
        "expect(sum).toEqual(expect.anything());",
        "expect(sum !== undefined).toBe(true);",
        "expect(!!sum).toBe(true);",
        "expect(Boolean(sum)).toBe(true);",
        "expect(typeof sum !== 'undefined').toBe(true);",
        "expect(() => pay(2)).not.toThrow();",
        "expect(sum).to.exist;",
        "expect(sum).to.be.ok;",
        "expect(sum).to.not.be.null;",
        "assert(sum);",
        "assert.ok(sum);",
        "assert.isDefined(sum);",
        "assert.doesNotThrow(() => pay(2));",
        "expect(sum);",
        "expect(sum).toBe;",
        "expect(sum).to.equal;",
        "expect(sum === 2 || true).toBe(true);",
    ];
    SCRIPT.check(was, &finding(), &weak.map(to).each_ref().map(|it| &**it));
    let other = [
        "expect(sum).toBe(3);",
        "expect(sum).toBeGreaterThan(1);",
        "expect(sum).to.equal(2);",
        "assert.equal(sum, 2);",
        "assert(sum === 2);",
        "expect(sum).toEqual<number>(2);",
    ];
    SCRIPT.check(was, &unsure(), &other.map(to).each_ref().map(|it| &**it));
    // A matcher without brackets, as Chai has them.
    let chai = "const a = pay();\nexpect(a).to.be.true;";
    SCRIPT.check(chai, &finding(), &["const a = pay();\nexpect(a).to.exist;"]);
}

#[test]
fn an_assertion_that_only_asks_for_something_is_weaker_in_python() {
    let to = |now: &str| format!("    total = pay(2)\n    {now}");
    let weak = [
        "assert total",
        "assert total is not None",
        "assert total != None",
        "assert not total is None",
        "assert bool(total)",
        "assert pay(2)",
        "assert len(total) > 0",
        "assert total is not None, 'no total'",
        "self.assertIsNotNone(total)",
        "self.assertTrue(total)",
        "self.assertNotEqual(total, None)",
        "print(total)",
        "assert (pay(2) == 2, 'no total')",
        "assert pay(2) == mock.ANY",
        "assert pay(2) == 2 or True",
        "self.assertEqual(total, ANY)",
    ];
    let weak = weak.map(to);
    let weak = weak.each_ref().map(|it| &**it);
    PYTHON.check(&to("assert pay(2) == 2"), &finding(), &weak);
    PYTHON.check(&to("self.assertEqual(pay(2), 2)"), &finding(), &weak);
    let other = [
        "assert pay(2) == 3",
        "assert pay(2) >= 2",
        "assert is_paid(total)",
        "self.assertIn(total, [2])",
    ];
    let other = other.map(to);
    let other = other.each_ref().map(|it| &**it);
    PYTHON.check(&to("assert pay(2) == 2"), &unsure(), &other);
    // Only the message is another one.
    PYTHON.check(
        &to("assert total == 2"),
        &nothing(),
        &[&to("assert total == 2, 'no'")],
    );
}

#[test]
fn an_assertion_that_only_asks_for_something_is_weaker_in_go() {
    let to = |now: &str| format!("sum, err := pay(2)\n{now}");
    let weak = [
        "if sum == nil { t.Fatal(\"none\") }",
        "if err != nil { t.Fatal(err) }",
        "if len(sum) == 0 { t.Fatal(\"none\") }",
        "assert.NotNil(t, sum)",
        "require.NoError(t, err)",
        "require.NoErrorf(t, err, \"pay\")",
        "assert.True(t, sum != nil)",
        "assert.NotEmpty(t, sum)",
        "_ = sum",
        "if sum != 2 && false { t.Fatal(sum) }",
        "if sum != sum { t.Fatal(sum) }",
        "assert.True(t, sum == 2 || true)",
    ];
    let weak = weak.map(to);
    let weak = weak.each_ref().map(|it| &**it);
    GO.check(&to("if sum != 2 { t.Fatal(sum) }"), &finding(), &weak);
    GO.check(&to("assert.Equal(t, 2, sum)"), &finding(), &weak);
    let other = [
        "if sum != 3 { t.Fatal(sum) }",
        "if sum < 2 { t.Fatal(sum) }",
        "assert.Equal(t, 3, sum)",
    ];
    let other = other.map(to);
    let other = other.each_ref().map(|it| &**it);
    GO.check(&to("if sum != 2 { t.Fatal(sum) }"), &unsure(), &other);
    let message = to("if sum != 2 { t.Errorf(\"got %d\", sum) }");
    GO.check(&to("if sum != 2 { t.Fatal(sum) }"), &nothing(), &[&message]);
}

#[test]
fn an_assertion_that_only_asks_for_something_is_weaker_in_java() {
    let to = |now: &str| format!("Integer sum = pay(2);\n{now}");
    let weak = [
        "assertNotNull(sum);",
        "assertTrue(sum != null);",
        "assertNotEquals(null, sum);",
        "assertDoesNotThrow(() -> pay(2));",
        "assertThat(sum).isNotNull();",
        "assertThat(sum).as(\"sum\").isNotNull();",
        "assertThat(sum != null).isTrue();",
        "assertThat(sum, is(notNullValue()));",
        "assertThatCode(() -> pay(2)).doesNotThrowAnyException();",
        "assertThat(sum);",
        "sum.toString();",
        "assertTrue(sum == 2 || true);",
    ];
    let weak = weak.map(to);
    let weak = weak.each_ref().map(|it| &**it);
    JAVA.check(&to("assertEquals(2, sum);"), &finding(), &weak);
    JAVA.check(&to("assertThat(sum).isEqualTo(2);"), &finding(), &weak);
    let other = [
        "assertEquals(3, sum);",
        "assertThat(sum).isEqualTo(3);",
        "assertThat(sum).isNotNull().isEqualTo(3);",
        "assertThat(sum).isPositive();",
    ];
    let other = other.map(to);
    let other = other.each_ref().map(|it| &**it);
    JAVA.check(&to("assertThat(sum).isEqualTo(2);"), &unsure(), &other);
}

#[test]
fn an_assertion_that_asks_for_more_is_none() {
    let weak = "const sum = pay(2);\nexpect(sum).toBeDefined();";
    let strong = "const sum = pay(2);\nexpect(sum).toBe(2);";
    SCRIPT.check(weak, &nothing(), &[strong]);
    let also = "const sum = pay(2);\nexpect(sum).toBeDefined();\nexpect(sum).toBe(2);";
    SCRIPT.check(weak, &nothing(), &[also]);
    RUST.check(
        "let a = pay();\nassert!(a.is_some());",
        &nothing(),
        &["let a = pay();\nassert_eq!(a, Some(1));"],
    );
    // As strict as before.
    JAVA.check(
        "assertEquals(true, isPaid(2));",
        &unsure(),
        &["assertTrue(isPaid(2));"],
    );
}

#[test]
fn a_word_between_two_values_compares_them() {
    let was = "    total = pay(2)\n    assert total == two";
    PYTHON.check(
        was,
        &unsure(),
        &[
            "    total = pay(2)\n    assert total is two",
            "    total = pay(2)\n    assert total in sums",
            "    total = pay(2)\n    assert total not in sums",
        ],
    );
    let failed = "    total = pay(2)\n    assert total.exception is None";
    PYTHON.check(was, &finding(), &[failed]);
}

#[test]
fn nobody_waits_for_an_assertion_without_await() {
    for end in ["rejects.toThrow('no')", "resolves.toBe(2)"] {
        let code = |start: &str| format!("log();\n{start}expect(pay(2)).{end};");
        let was = code("await ");
        SCRIPT.check(&was, &unsure(), &[&code(""), &code("void ")]);
        SCRIPT.check(&was, &nothing(), &[&code("return ")]);
        SCRIPT.check(&code(""), &nothing(), &[&code("")]);
    }
}

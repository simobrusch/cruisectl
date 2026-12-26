use super::*;

const FILE: &str = "src/test/PTest.java";
const A: &str = "a";

#[test]
fn the_plain_tests_of_java_are_sure() {
    check(
        FILE,
        A,
        &[
            (Runs, "class PTest { @Test void a() { fail(); } }"),
            (
                Runs,
                "public final class PTest extends Base {\n @Test\n public void a() throws E { assertTrue(b()); }\n}",
            ),
            (
                Runs,
                "class PTest { @Nested class X { @Test void a() { assertTrue(b()); } } }",
            ),
            (
                Runs,
                "@SpringBootTest\n@ActiveProfiles(\"x\")\nclass PTest { @Test void a() { assertTrue(b()); } }",
            ),
            (
                Runs,
                "class PTest { @ParameterizedTest @ValueSource(ints = {1}) void a(int b) { assertTrue(b); } }",
            ),
            (
                Runs,
                "class PTest { @Test @DisplayName(\"b\") @Timeout(5) void a() { assertTrue(b()); } }",
            ),
            (
                Runs,
                "class PTest { @org.junit.jupiter.api.Test void a() { assertTrue(b()); } }",
            ),
            (
                Runs,
                "class PTest { @Test @Disabled void b() {} @Test void a() { assertTrue(b()); } }",
            ),
            (
                Runs,
                "class PTest extends TestCase { public void testB() {} @Test void a() { assertTrue(b()); } }",
            ),
            (
                Runs,
                "class PTest { @BeforeEach void b() { c(); } @Test void a() { assertTrue(b()); } }",
            ),
            (
                Runs,
                "class PTest { enum X { B } @Test void a() { assertTrue(b()); } }",
            ),
        ],
    );
    let old = "public class PTest extends TestCase { public void testA() { assertTrue(b()); } }";
    check(FILE, "testA", &[(Runs, old)]);
}

#[test]
fn a_test_of_java_in_other_code_is_a_doubt() {
    check(
        FILE,
        A,
        &[
            (
                Unsure,
                "class PTest { Object x = new Object() { @Test void a() { assertTrue(b()); } }; }",
            ),
            (
                Unsure,
                "class PTest { X x = new X() { @Test void a() { assertTrue(b()); } }; }",
            ),
            (
                Nothing,
                "class PTest { void b() { new X() { @Test void a() { assertTrue(b()); } }; } }",
            ),
            (
                Unsure,
                "class PTest { static class X { @Test void a() { assertTrue(b()); } } }",
            ),
            (
                Unsure,
                "interface PTest { @Test default void a() { assertTrue(b()); } }",
            ),
            (
                Unsure,
                "enum PTest { B; @Test void a() { assertTrue(b()); } }",
            ),
            // Only the classes made from it run.
            (
                Unsure,
                "abstract class PTest { @Test void a() { assertTrue(b()); } }",
            ),
            (Unsure, "class PTest { @Test int a() { return 1; } }"),
            (
                Unsure,
                "class PTest { @Test List<String> a() { return b(); } }",
            ),
            (
                Unsure,
                "class PTest { @TestFactory Object a() { return b(); } }",
            ),
            (
                Unsure,
                "@Test public class PTest { public void a() { assertTrue(b()); } }",
            ),
            (
                Unsure,
                "class X { public void testA() {} }\n@Later class PTest { @Test void a() { assertTrue(b()); } }",
            ),
            (
                Nothing,
                "class PTest { void b() { class X { @Test void a() { assertTrue(b()); } } } }",
            ),
            (
                Nothing,
                "class PTest { @Test private void a() { assertTrue(b()); } }",
            ),
            (
                Nothing,
                "class PTest { @Test static void a() { assertTrue(b()); } }",
            ),
            (
                Nothing,
                "class PTest { void a() { assertTrue(b()); } @Test void b() { a(); } }",
            ),
            (
                Nothing,
                "class PTest { @BeforeEach void a() { assertTrue(b()); } @Test void b() { c(); } }",
            ),
            (
                Nothing,
                "class PTest { @Override public void a() { assertTrue(b()); } }",
            ),
            (
                Nothing,
                "class PTest { /* @Test void a() {} */ String b = \"\"\"\n@Test void a() {}\n\"\"\"; }",
            ),
        ],
    );
}

#[test]
fn an_annotation_that_nobody_knows_is_a_doubt() {
    check(
        FILE,
        A,
        &[
            (
                Unsure,
                "class PTest { @IntegrationTest void a() { assertTrue(b()); } }",
            ),
            (
                Unsure,
                "class PTest { @FastCheck void a() { assertTrue(b()); } }",
            ),
            (
                Unsure,
                "class PTest { @Test @Later void a() { assertTrue(b()); } }",
            ),
        ],
    );
    let source = "class PTest { @Test @DisplayName(\"takes visa\") void a() { assertTrue(b()); } }";
    check(FILE, "takes visa", &[(Unsure, source)]);
    check(FILE, A, &[(Runs, source)]);
    let source = "class PTest { @ParameterizedTest(name = \"takes {0}\") @ValueSource(strings = \
        \"visa\") void a() { assertTrue(b()); } }";
    check(FILE, "takes visa", &[(Unsure, source)]);
    let source = "@DisplayName(\"takes visa\") class PTest { @Test void a() { assertTrue(b()); } }";
    check(FILE, "takes visa", &[(Nothing, source)]);
}

#[test]
fn a_test_of_java_that_never_runs_is_skipped() {
    check(
        FILE,
        A,
        &[
            (
                Skipped,
                "class PTest { @Test(enabled=false) void a() { assertTrue(b()); } }",
            ),
            (
                Skipped,
                "@Disabled class PTest { @Nested class X { @Test void a() { assertTrue(b()); } } }",
            ),
            (
                Skipped,
                "class PTest { @Test @org.junit.jupiter.api.Disabled(\"x\") void a() { assertTrue(b()); } }",
            ),
            (
                Skipped,
                "class PTest { @ParameterizedTest @ValueSource(ints = {}) void a(int b) {} }",
            ),
            (
                Runs,
                "class PTest { @Test(enabled = true) void a() { assertTrue(b()); } }",
            ),
            (
                Runs,
                "class PTest { @Test(timeout = 5) public void a() { assertTrue(b()); } }",
            ),
            (
                Unsure,
                "class PTest { @Test(expected = E.class) public void a() { assertTrue(b()); } }",
            ),
            (
                Unsure,
                "class PTest { @Test(enabled = ON) public void a() { assertTrue(b()); } }",
            ),
            (
                Runs,
                "class PTest { @Test @EnabledOnOs(LINUX) void a() { assertTrue(b()); } }",
            ),
            (
                Runs,
                "class PTest { @Test @EnabledIf(\"isLinux\") void a() { assertTrue(b()); } }",
            ),
        ],
    );
}

#[test]
fn an_assumption_of_java_counts_by_its_condition() {
    let cases = [
        (Skipped, "assumeTrue(false); assertTrue(b());"),
        (Skipped, "assumeTrue(false, \"later\"); assertTrue(b());"),
        (
            Skipped,
            "Assumptions.assumeTrue(false, \"later\"); assertTrue(b());",
        ),
        (Skipped, "assumeFalse(true, \"later\"); assertTrue(b());"),
        (Skipped, "Assumptions.abort(\"later\"); assertTrue(b());"),
        (Skipped, "abort(); assertTrue(b());"),
        (Skipped, "throw new TestAbortedException(\"later\");"),
        (
            Skipped,
            "if (true) { throw new SkipException(\"later\"); } assertTrue(b());",
        ),
        (Skipped, "if (true) return; assertTrue(b());"),
        (Runs, "assumeTrue(true, \"later\"); assertTrue(b());"),
        (Runs, "assumeFalse(false); assertTrue(b());"),
        (Runs, "assumeTrue(isLinux()); assertTrue(b());"),
        (Runs, "assumeTrue(isLinux(), \"later\"); assertTrue(b());"),
        (Runs, "assumeThat(c, is(1)); assertTrue(b());"),
        (Runs, "if (old) { abort(); } assertTrue(b());"),
        (Runs, "if (old) abort(); assertTrue(b());"),
        (Runs, "connection.abort(); assertTrue(b());"),
        (Runs, "assertThrows(TestAbortedException.class, () -> b());"),
        (Unsure, "for (C c : d) { abort(); } assertTrue(b());"),
        (Unsure, "run(() -> { abort(); }); assertTrue(b());"),
        (Unsure, "assumeTrue(1 == 2); assertTrue(b());"),
    ];
    for (expected, code) in cases {
        let source = format!("class PTest {{ @Test void a() {{ {code} }} }}");
        check(FILE, A, &[(expected, &source)]);
    }
}

#[test]
fn a_file_of_java_that_no_runner_looks_into_is_a_doubt() {
    let source = "class Pay { @Test void a() { assertTrue(b()); } }";
    for path in ["src/main/Pay.java", "src/Pay.java"] {
        check(
            path,
            A,
            &[
                (Unsure, source),
                (Nothing, "class Pay { void a() { assertTrue(b()); } }"),
            ],
        );
    }
    for path in ["src/test/Pay.java", "PayTest.java"] {
        check(path, A, &[(Runs, source)]);
    }
}

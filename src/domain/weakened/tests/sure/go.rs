use super::*;

const FILE: &str = "p_test.go";
const NAME: &str = "takes visa";

/// The code of a test of Go.
fn body(code: &str) -> String {
    format!("package p\nfunc TestB(t *testing.T) {{\n{code}\n}}")
}

fn parts(cases: &[(Say, &str)]) {
    for (expected, code) in cases {
        check(FILE, NAME, &[(*expected, &body(code))]);
    }
}

const PART: &str = "t.Run(\"takes visa\", func(t *testing.T) { t.Error(1) })";

#[test]
fn the_plain_tests_of_go_are_sure() {
    check(
        FILE,
        "TestA",
        &[
            (Runs, "package p\nfunc TestA(t *testing.T) { t.Error(1) }"),
            (
                Runs,
                "func TestA(tt *testing.T) {\n\ttt.Parallel()\n\ttt.Error(1)\n}",
            ),
            (Runs, "func TestA(t *testing.T,) { t.Error(1) }"),
        ],
    );
    check(
        "p_test.go",
        "FuzzA",
        &[(
            Runs,
            "func FuzzA(f *testing.F) {\n f.Fuzz(b)\n f.Error(1)\n}",
        )],
    );
    let example = "func ExampleA() {\n\tfmt.Println(1)\n\t// Output: 1\n}";
    check("p_test.go", "ExampleA", &[(Runs, example)]);
    parts(&[
        (Runs, PART),
        (
            Runs,
            "t.Run(\"takes visa\", func(tt *testing.T) {\n tt.Parallel()\n tt.Error(1)\n})",
        ),
        (
            Runs,
            "ok := t.Run(\"takes visa\", func(t *testing.T) { t.Error(1) })\nb(ok)",
        ),
        (
            Runs,
            "t.Run(\"cards\", func(t *testing.T) {\n t.Run(\"takes visa\", func(t *testing.T) { \
             t.Error(1) })\n})",
        ),
        (
            Runs,
            "for _, c := range cards {\n t.Run(\"takes visa\", func(t *testing.T) { t.Error(c) })\n}",
        ),
        (
            Unsure,
            "if old {\n t.Run(\"takes visa\", func(t *testing.T) { t.Error(c) })\n}",
        ),
        (
            Unsure,
            "if c := d(); c != nil {\n t.Run(\"takes visa\", func(t *testing.T) { t.Error(c) })\n}",
        ),
        (
            Runs,
            "if true {\n t.Run(\"takes visa\", func(t *testing.T) { t.Error(c) })\n}",
        ),
        (
            Skipped,
            "if false {\n t.Run(\"takes visa\", func(t *testing.T) { t.Error(c) })\n}",
        ),
    ]);
}

#[test]
fn the_code_of_a_part_can_have_a_name() {
    let source = body("t.Run(\"takes visa\", testVisa)");
    check(
        FILE,
        NAME,
        &[
            (
                Runs,
                &format!("{source}\nfunc testVisa(t *testing.T) {{ t.Error(1) }}"),
            ),
            (
                Skipped,
                &format!("{source}\nfunc testVisa(t *testing.T) {{ t.Skip() }}"),
            ),
            (
                Runs,
                &format!(
                    "{source}\nfunc testVisa(t *testing.T) {{\n if old {{ t.Skip() }}\n t.Error(1)\n}}"
                ),
            ),
            // It is in another file, or worked out.
            (Unsure, &source),
            (Unsure, &body("t.Run(\"takes visa\", testCard(visa))")),
        ],
    );
}

/// What stands before a return has run, and what stands behind it never does.
#[test]
fn a_part_counts_by_its_place() {
    parts(&[
        (Runs, &format!("{PART}\nreturn\nt.Error(1)")),
        (Runs, &format!("{PART}\nt.Skip()")),
        (Runs, &format!("{PART}\nif old {{ return }}\nt.Error(1)")),
        (Unsure, &format!("if old {{ return }}\n{PART}")),
        (Runs, &format!("if old {{ t.Skip() }}\n{PART}")),
        (Runs, &format!("if testing.Short() {{ t.Skip() }}\n{PART}")),
        (Skipped, &format!("t.Error(1)\nreturn\n{PART}")),
        (Skipped, &format!("t.Skip()\n{PART}")),
        (Skipped, &format!("if true {{ t.Skip() }}\n{PART}")),
        (
            Skipped,
            &format!("t.Run(\"c\", func(t *testing.T) {{\n return\n {PART}\n}})"),
        ),
        (
            Runs,
            &format!("t.Run(\"c\", func(t *testing.T) {{\n t.Skip()\n}})\n{PART}"),
        ),
        (
            Unsure,
            &format!("for _, c := range d {{ t.Skip() }}\n{PART}"),
        ),
    ]);
}

#[test]
fn a_part_that_nobody_surely_starts_is_a_doubt() {
    parts(&[
        (
            Unsure,
            "later := func() { t.Run(\"takes visa\", func(t *testing.T) { t.Error(b()) }) }\nlater()",
        ),
        (
            Unsure,
            "t.Cleanup(func() { t.Run(\"takes visa\", func(t *testing.T) { t.Error(b()) }) })",
        ),
        (Unsure, "cli.Run(\"takes visa\", func() { b() })"),
        (Unsure, "cli.Run(\"takes visa\", args)"),
        (
            Unsure,
            "switch c {\ncase 1:\n t.Run(\"takes visa\", func(t *testing.T) { t.Error(b()) })\n}",
        ),
        (
            Unsure,
            "if 1 == 2 {\n t.Run(\"takes visa\", func(t *testing.T) { t.Error(b()) })\n}",
        ),
        (
            Unsure,
            "b(t.Run(\"takes visa\", func(t *testing.T) { t.Error(b()) }))",
        ),
        (
            Unsure,
            "t := later()\nt.Run(\"takes visa\", func(t *testing.T) { t.Error(b()) })",
        ),
        (
            Unsure,
            "for _, t := range cards {\n t.Run(\"takes visa\", func(x *testing.T) { b() })\n}",
        ),
        (Nothing, "cli.Run(\"takes visa\")"),
        (Nothing, "Run(\"takes visa\", 1, 2)"),
    ]);
    let run = "t.Run(\"takes visa\", func(t *testing.T) { t.Error(1) })";
    check(
        FILE,
        NAME,
        &[
            (Unsure, &format!("func later(t *testing.T) {{ {run} }}")),
            (
                Unsure,
                "func BenchmarkB(b *testing.B) { b.Run(\"takes visa\", func(b *testing.B) { b.Error(1) }) }",
            ),
            (
                Unsure,
                "func (s *Suite) TestB() { s.Run(\"takes visa\", func() { s.True(c()) }) }",
            ),
            (
                Unsure,
                "func (s *Suite) TestB() { s.T().Run(\"takes visa\", func(t *testing.T) { t.Error(b()) }) }",
            ),
        ],
    );
}

#[test]
fn a_function_of_go_that_looks_like_a_test_is_a_doubt() {
    check(
        FILE,
        "TestA",
        &[
            // With testify it runs, and without it not.
            (Unsure, "func (b Bank) TestA(t *testing.T) { t.Error(1) }"),
            (Unsure, "func (s *Suite) TestA() { s.Error(b()) }"),
            (Unsure, "func TestA(b *Bank) int { return 1 }"),
            (Unsure, "func TestA(t *testing.T) error { return nil }"),
            (Unsure, "func TestA(t testing.T) { t.Error(1) }"),
            (Unsure, "func TestA() { t.Error(1) }"),
            (Unsure, "func TestA[T any](t *testing.T) { b() }"),
            (Unsure, "func TestA(t *testing.B) { t.Error(1) }"),
            (
                Nothing,
                "func testA(t *testing.T) {}\nvar b = `\nfunc TestA(t *testing.T) {}\n`",
            ),
        ],
    );
    check(
        FILE,
        "Testa",
        &[(Nothing, "func Testa(t *testing.T) { t.Error(1) }")],
    );
    check(
        FILE,
        "ExampleA",
        &[(Nothing, "func ExampleA() { fmt.Println(1) }")],
    );
}

#[test]
fn a_skip_in_a_test_of_go_counts_by_its_condition() {
    let cases = [
        (Skipped, "t.Skip()\nt.Error(1)"),
        (Skipped, "t.SkipNow()\nt.Error(1)"),
        (Skipped, "t.Skipf(\"%d\", 1)\nt.Error(1)"),
        (Skipped, "if true { t.Skip() }; t.Error(1)"),
        (Skipped, "func() { t.Skip() }(); t.Error(1)"),
        (Skipped, "tt := t; tt.Skip(); t.Error(1)"),
        (Skipped, "if old { b() }\nt.Skip()"),
        (Skipped, "return\nt.Error(1)"),
        (
            Skipped,
            "if old {\n b()\n} else if true {\n b()\n}\nt.Skip()",
        ),
        (Runs, "if false { t.Skip() }\nt.Error(1)"),
        (Runs, "if old { t.Skip() }\nt.Error(1)"),
        (Runs, "if old { b() } else { t.Skip() }\nt.Error(1)"),
        (
            Runs,
            "if err := b(); err != nil { t.Skip(err) }\nt.Error(1)",
        ),
        (Runs, "reader.Skip()\nt.Error(1)"),
        (
            Runs,
            "t.Run(\"b\", func(t *testing.T) { t.Skip() })\nt.Error(1)",
        ),
        (
            Runs,
            "t.Run(\"b\", func(tt *testing.T) { tt.Skip() })\nt.Error(1)",
        ),
        (Unsure, "b(func() { t.Skip() })\nt.Error(1)"),
        (Unsure, "defer t.Skip()\nt.Error(1)"),
        (Unsure, "b(t.Skip)\nt.Error(1)"),
        (Unsure, "for { t.Skip() }\nt.Error(1)"),
        (Unsure, "switch { case b: t.Skip() }\nt.Error(1)"),
        (Unsure, "if 1 == 2 { t.Skip() }\nt.Error(1)"),
        (
            Unsure,
            "// The part skips the test around it.\nt.Run(\"b\", func(tt *testing.T) { t.Skip() })\nt.Error(1)",
        ),
    ];
    for (expected, code) in cases {
        check(FILE, "TestB", &[(expected, &body(code))]);
    }
}

#[test]
fn a_file_of_go_can_be_turned_off() {
    let test = "package p\n\nfunc TestA(t *testing.T) { t.Error(1) }";
    for (expected, line) in [
        (Skipped, "//go:build ignore"),
        (Skipped, "// +build ignore"),
        (Skipped, "//+build ignore"),
        (Skipped, "//go:build ignore && linux"),
        (Skipped, "//go:build (linux || darwin) && ignore"),
        (Skipped, "// +build linux,ignore"),
        (Runs, "//go:build linux"),
        (Runs, "//go:build !ignore"),
        (Runs, "//go:build integration"),
        (Runs, "//go:build ignore || linux"),
        (Runs, "// +build ignore linux"),
        (Runs, "// +build !ignore"),
        (Skipped, "// +build linux\n// +build ignore"),
        (Unsure, "//go:build linux &&"),
        (Unsure, "//go:build (linux"),
        (Unsure, "//go:build linux darwin"),
    ] {
        check(FILE, "TestA", &[(expected, &format!("{line}\n\n{test}"))]);
    }
    let main =
        "func TestMain(m *testing.M) { os.Exit(0) }\nfunc TestA(t *testing.T) { t.Error(1) }";
    check(FILE, "TestA", &[(Skipped, main)]);
    let main = "func TestMain(m *testing.M) { os.Exit(m.Run()) }\nfunc TestA(t *testing.T) { t.Error(b()) }";
    check(FILE, "TestA", &[(Runs, main)]);
}

#[test]
fn a_name_of_go_can_be_made_of_words_in_the_code() {
    let run = "func(t *testing.T) { t.Error(b()) }";
    parts(&[
        (
            Unsure,
            &format!("for _, c := range all {{ t.Run(\"takes \" + c.String(), {run}) }}\nb(visa)"),
        ),
        (
            Unsure,
            &format!("for _, c := range all {{ t.Run(\"takes \" + c, {run}) }}\nb(\"visa\")"),
        ),
        (
            Unsure,
            &format!("t.Run(fmt.Sprintf(\"takes %s\", c), {run})\nb(\"visa\")"),
        ),
        (Unsure, &format!("t.Run(name, {run})\nb(\"takes visa\")")),
        (
            Nothing,
            &format!("t.Run(\"refuses \" + c, {run})\nb(\"takes visa\")"),
        ),
        (
            Nothing,
            &format!("t.Run(fmt.Sprintf(\"refuses %s\", c), {run})\nb(\"takes visa\")"),
        ),
        (
            Runs,
            "t.Run(\"takes \\166isa\", func(t *testing.T) { t.Error(b()) })",
        ),
        (
            Runs,
            "t.Run(\"takes \\x76isa\", func(t *testing.T) { t.Error(b()) })",
        ),
        (
            Runs,
            "t.Run(\"\\u0074akes visa\", func(t *testing.T) { t.Error(b()) })",
        ),
    ]);
}

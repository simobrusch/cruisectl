//! Tables and the start function of Go, with their usual forms.

use super::*;

const PATH: &str = "pay/a_test.go";
const SKIPPED: WeakKind = WeakKind::TestSkipped;
const UNSURE: NoteKind = NoteKind::Unsure;

fn test(code: &str) -> String {
    format!("package a\nfunc TestA(t *testing.T) {{\n\t{code}\n}}\n")
}

/// What is found when a table with cases becomes this.
fn of(now: &str) -> (Vec<WeakKind>, Vec<NoteKind>) {
    let was = test("tests := []int{1}\n\tfor _, c := range tests { t.Error(c) }");
    verdict(&[pair(PATH, &was, now)])
}

fn check(expected: &(Vec<WeakKind>, Vec<NoteKind>), codes: &[&str]) {
    let wrong: Vec<_> = codes
        .iter()
        .filter(|code| of(&test(code)) != *expected)
        .collect();
    assert!(wrong.is_empty(), "not {expected:?}: {wrong:#?}");
}

#[test]
fn a_table_can_be_filled_in_many_ways() {
    let nothing = (vec![], vec![]);
    let map = |fill: &str| {
        format!("m := map[string]int{{}}\n\t{fill}\n\tfor k, n := range m {{ t.Error(k, n) }}")
    };
    let list =
        |fill: &str| format!("m := []int{{}}\n\t{fill}\n\tfor _, n := range m {{ t.Error(n) }}");
    let filled = [
        map("for _, x := range all() { m[x]++ }"),
        map("m[x]--"),
        map("m[x] += 1"),
        map("m[x] |= 1"),
        map("m[x] <<= 1"),
        map("m[a][b] = 1"),
        map("m[k], ok = f()"),
        map("ok, m[k] = f()"),
        map("collect(m)"),
        map("maps.Copy(m, all)"),
        map("s.fill(ctx, m)"),
        list("m, err = get()"),
        list("err, m = get()"),
        list("json.Unmarshal(b, &m)"),
        list("p := &m\n\tfill(p)"),
        list("m, n = []int{1}, 2"),
    ];
    let filled: Vec<_> = filled.iter().map(String::as_str).collect();
    check(&nothing, &filled);
    let empty = [
        map("t.Log(m)"),
        map("n := len(m)"),
        map("fmt.Println(m)"),
        map("delete(m, x)"),
        map("if m[x] == 1 { b() }"),
        map("if m[x] != 1 { b() }"),
        map("if m[x] <= 1 { b() }"),
        map("if false { collect(m) }"),
        map("for range []int{} { m[x]++ }").replace("range []int{}", "false"),
        list("show(m)"),
        list("sort.Ints(m)"),
        list("m, n = []int{}, 2"),
        list("n, m = 2, []int{}"),
        list("m = append([]int{}, m...)").replace("m = append", "x = append"),
    ];
    let empty: Vec<_> = empty.iter().map(String::as_str).collect();
    check(&(vec![SKIPPED], vec![]), &empty);
}

#[test]
fn a_loop_in_a_function_for_later_is_a_note() {
    let later = |head: &str, end: &str| {
        format!(
            "tests := []int{{}}\n\t{head} func() {{\n\t\tfor _, c := range tests {{ t.Error(c) }}\n\t}}{end}"
        )
    };
    check(
        &(vec![], vec![UNSURE]),
        &[
            &later("run :=", "\n\ttests = append(tests, 1)\n\trun()"),
            &later("defer", "()\n\ttests = append(tests, 1)"),
            &later("t.Cleanup(", ")\n\ttests = append(tests, 1)"),
        ],
    );
    check(
        &(vec![SKIPPED], vec![]),
        &[
            &later("run :=", "\n\trun()"),
            &later("do(", ")\n\ttests = append(tests, 1)"),
        ],
    );
}

#[test]
fn a_table_of_the_package_may_be_filled_in_another_file() {
    let test = "func TestA(t *testing.T) {\n\tfor _, c := range tests { t.Error(c) }\n}\n";
    let empty = format!("package a\nvar tests = []int{{}}\n{test}");
    let full = empty.replace("{}\n", "{1}\n");
    let note = (vec![], vec![UNSURE]);
    assert_eq!(verdict(&[pair(PATH, "package a\n", &empty)]), note);
    let finding = (vec![SKIPPED], vec![]);
    assert_eq!(verdict(&[pair(PATH, &full, &empty)]), finding);
}

#[test]
fn another_variable_with_the_name_of_a_table_fills_nothing() {
    let test = "func TestA(t *testing.T) {\n\tfor _, c := range tests { t.Error(c) }\n}\n";
    let full = format!("package a\nvar tests = []int{{1}}\n{test}");
    let empty = full.replace("{1}\n", "{}\n");
    let own = [
        "func b() {\n\ttests := []int{}\n\ttests = append(tests, 1)\n}",
        "func b() {\n\tvar tests []int\n\ttests = append(tests, 1)\n}",
        "func b() {\n\tvar (\n\t\ttests []int\n\t)\n\ttests = append(tests, 1)\n}",
        "func b(tests []int) {\n\ttests = append(tests, 1)\n}",
        "func b() {\n\tfor _, tests := range all { fill(&tests) }\n}",
        "var b = func(tests []int) { tests = append(tests, 1) }",
    ];
    let shared = [
        "func b() {\n\ttests = append(tests, 1)\n}",
        "func b() {\n\ttests = append(tests, 1)\n\ttests := []int{}\n\tc(tests)\n}",
        "func b() {\n\t{ tests := 1; c(tests) }\n\ttests = append(tests, 1)\n}",
        "func b() {\n\ttests := 1\n\tc(tests)\n}\nfunc init() { tests = append(tests, 1) }",
        "func b(tests []int) {}\nfunc init() { tests = append(tests, 1) }",
    ];
    for (codes, expected) in [
        (&own[..], (vec![SKIPPED], vec![])),
        (&shared[..], (vec![], vec![])),
    ] {
        for code in codes {
            let same = |text: &str| format!("{text}{code}\n");
            let files = [pair(PATH, &same(&full), &same(&empty))];
            assert_eq!(verdict(&files), expected, "{code}");
        }
    }
}

#[test]
fn a_go_main_can_end_well_in_usual_ways() {
    let main = |code: &str| format!("package a\nfunc TestMain(m *testing.M) {{\n\t{code}\n}}\n");
    let was = main("os.Exit(m.Run())");
    let of = |code: &str| verdict(&[pair("a_test.go", &was, &main(code))]);
    for code in [
        "if code := m.Run(); code != 0 { os.Exit(code) }\n\tos.Exit(0)",
        "code := m.Run()\n\tif code != 0 {\n\t\tos.Exit(code)\n\t}\n\tos.Exit(0)",
        "code := m.Run()\n\tif code > 0 { os.Exit(code) }\n\tos.Exit(0)",
        "if m.Run() == 0 { os.Exit(0) }\n\tos.Exit(1)",
        "code := m.Run()\n\tif a() { return }\n\tos.Exit(code)",
        "b(func() { return })\n\tos.Exit(m.Run())",
    ] {
        assert_eq!(of(code), (vec![], vec![]), "{code}");
    }
    for code in [
        "if os.Getenv(\"CHILD\") == \"1\" { child(); os.Exit(0) }\n\tos.Exit(m.Run())",
        "if a() { child(); fmt.Println(1); os.Exit(0) }\n\tos.Exit(m.Run())",
        "if a() { child(); if b() { os.Exit(0) } }\n\tos.Exit(m.Run())",
        "if a() { child(); return }\n\tos.Exit(m.Run())",
        "switch a() {\n\tcase 1:\n\t\tchild()\n\t\tos.Exit(0)\n\t}\n\tos.Exit(m.Run())",
        "onSignal(func() { os.Exit(0) })\n\tos.Exit(m.Run())",
    ] {
        assert_eq!(of(code), (vec![], vec![UNSURE]), "{code}");
    }
    for code in [
        "if code := m.Run(); code != 0 { os.Exit(0) }",
        "code := m.Run()\n\tif code != 0 { os.Exit(0) }\n\tos.Exit(code)",
        "if code := m.Run(); code == 99 { os.Exit(code) }\n\tos.Exit(0)",
        "if false { os.Exit(m.Run()) }\n\tm.Run()\n\tos.Exit(0)",
        "code := m.Run()\n\tlog(code)\n\tos.Exit(0)",
        "defer func() { os.Exit(0) }()\n\tm.Run()",
        "if a() { b() }\n\tos.Exit(0)\n\tos.Exit(m.Run())",
        "{ os.Exit(0) }\n\tos.Exit(m.Run())",
        "if true { os.Exit(0) }\n\tos.Exit(m.Run())",
        // Nothing but the end.
        "if a() { os.Exit(0) }\n\tos.Exit(m.Run())",
        "if os.Getenv(\"RUN\") == \"\" { os.Exit(0) }\n\tos.Exit(m.Run())",
        "if len(os.Args) > 0 {\n\t\tfmt.Println(\"later\")\n\t\tlog.Printf(\"x\")\n\t\tos.Exit(0)\n\t}\n\tos.Exit(m.Run())",
        "if a() { if b() { os.Exit(0) } }\n\tos.Exit(m.Run())",
        "if a() { b() } else { os.Exit(0) }\n\tos.Exit(m.Run())",
        "switch a() {\n\tcase 1:\n\t\tos.Exit(0)\n\t}\n\tos.Exit(m.Run())",
        "switch a() {\n\tcase 0:\n\t\tb()\n\tcase 1:\n\t\tos.Exit(0)\n\t}\n\tos.Exit(m.Run())",
        // Without a run, that is success too.
        "if a() { return }\n\tos.Exit(m.Run())",
    ] {
        assert_eq!(of(code), (vec![SKIPPED], vec![]), "{code}");
    }
}

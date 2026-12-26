use super::*;

const PATH: &str = "pay/pay_test.go";

#[test]
fn a_name_that_go_does_not_run_is_gone() {
    let was = "package pay\nfunc TestPays(t *testing.T) { pay() }\n";
    for name in ["testPays", "Testpays", "CheckPays"] {
        let now = was.replace("TestPays", name);
        assert_eq!(kinds(PATH, was, &now), [WeakKind::TestGone], "{name}");
    }
    let suite = was.replace("func Test", "func (s *Suite) Test");
    assert_eq!(kinds(PATH, &suite, "package pay\n"), [WeakKind::TestGone]);
    assert_eq!(kinds("pay/pay.go", was, "package pay\n"), []);
}

#[test]
fn a_part_of_a_test_counts() {
    let was = "package pay\nfunc TestPays(t *testing.T) {\n\tt.Run(\"twice\", func(t *testing.T) { pay() })\n\tpay()\n}\n";
    let now = "package pay\nfunc TestPays(t *testing.T) {\n\tpay()\n}\n";
    let findings = found(PATH, was, now);
    assert_eq!(findings.len(), 1);
    assert_eq!(
        findings[0].was,
        "t.Run(\"twice\", func(t *testing.T) { pay() })\n\tpay()\n}"
    );
}

#[test]
fn another_condition_for_the_same_skip_is_found() {
    let was = "package pay\nfunc TestPays(t *testing.T) {\n\tif windows {\n\t\tt.Skip()\n\t}\n\tpay()\n}\n";
    assert_eq!(kinds(PATH, was, was), []);
    let with_error = was.replace("if windows", "if err := link(); err != nil");
    assert_eq!(weakened(&[pair(PATH, "", &with_error)]).weakened, []);
    let now = was.replace("if windows", "if true");
    assert_eq!(kinds(PATH, was, &now), [WeakKind::TestSkipped]);
}

#[test]
fn a_main_that_runs_nothing_is_found() {
    let main = |code: &str| format!("package pay\nfunc TestMain(m *testing.M) {{ {code} }}\n");
    assert_eq!(kinds(PATH, "package pay\n", &main("os.Exit(m.Run())")), []);
    assert_eq!(
        kinds(PATH, "package pay\n", &main("os.Exit(0)")),
        [WeakKind::TestSkipped]
    );
}

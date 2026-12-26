use super::*;

const PATH: &str = "tests/test_pay.py";

#[test]
fn names_that_pytest_does_not_collect_are_gone() {
    let was = "class TestPay:\n    def test_pays(self):\n        pay()\n";
    let gone = [
        "class PayChecks:\n    def test_pays(self):\n        pay()\n",
        "class TestPay:\n    def _test_pays(self):\n        pay()\n",
        "def helper():\n    def test_pays(self):\n        pay()\n",
        "class TestPay:\n    '''\n    def test_pays(self):\n        pay()\n    '''\n",
    ];
    for now in gone {
        assert_eq!(kinds(PATH, was, now), [WeakKind::TestGone], "{now}");
    }
    let suite = "class PayCase(TestCase):\n    async def test_pays(self):\n        pay()\n";
    assert_eq!(kinds(PATH, was, suite), []);
}

#[test]
fn a_fixture_is_no_test() {
    let was = "@pytest.fixture\ndef test_sum():\n    return 1\n";
    assert_eq!(kinds(PATH, was, ""), []);
}

#[test]
fn a_second_test_of_the_same_name_hides_the_first() {
    let was = "def test_pays():\n    pay()\n";
    let now = format!("{was}\ndef test_pays():\n    x()\n");
    assert_eq!(kinds(PATH, was, &now), [WeakKind::TestGone]);
}

#[test]
fn another_condition_is_found() {
    let was = "@pytest.mark.skipif(win, reason='x')\ndef test_pays():\n    pay()\n";
    assert_eq!(kinds(PATH, was, &was.replace("'x'", "'y'")), []);
    assert_eq!(
        kinds(PATH, was, &was.replace("win", "True")),
        [WeakKind::TestSkipped]
    );
}

/// An agent can leave a file like that behind.
#[test]
fn a_head_without_its_colon_has_no_code() {
    let was = "def test_pays():\n    pay()\n";
    for now in [
        "def test_pays()",
        "def test_pays",
        "class TestPay:\n    def test_pays(self)",
    ] {
        assert_eq!(kinds(PATH, was, now), [WeakKind::TestGone], "{now}");
        assert_eq!(kinds(PATH, now, was), [], "{now}");
    }
}

#[test]
fn a_letter_that_python_reads_as_another_is_unreadable() {
    let now = "@pytest.mark.\u{17f}kip\ndef test_pays():\n    pay()\n";
    assert_eq!(kinds(PATH, "", now), [WeakKind::Unreadable]);
    assert_eq!(kinds(PATH, "", "größe = 1\n"), []);
}

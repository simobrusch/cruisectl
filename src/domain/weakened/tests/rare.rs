//! Rarer ways to write the same thing.

use super::*;

const PY: &str = "tests/test_pay.py";
const TS: &str = "web/pay.test.ts";

#[test]
fn python_skips_through_a_class_or_a_condition() {
    let skipped = WeakKind::TestSkipped;
    let was = "class TestPay:\n    def test_a(self):\n        assert a()\n";
    let case = "class T(unittest.TestCase):\n    def test_a(self):\n        assert a()\n";
    check(&[
        (
            PY,
            was,
            "class TestPay:\n    pytestmark = pytest.mark.skip\n    def test_a(self):\n        assert a()\n",
            skipped,
        ),
        (
            PY,
            case,
            "class T(unittest.TestCase):\n    @unittest.expectedFailure\n    def test_a(self):\n        assert a()\n",
            skipped,
        ),
        (
            PY,
            case,
            "class T(unittest.TestCase):\n    @unittest.skipUnless(HAS_NET, 'net')\n    def test_a(self):\n        assert a()\n",
            skipped,
        ),
        (
            PY,
            case,
            "class T(unittest.TestCase):\n    def test_a(self):\n        if slow:\n            self.skipTest('x')\n        assert a()\n",
            skipped,
        ),
        (
            PY,
            "def test_a():\n    assert a()\n",
            "if slow:\n    pytest.skip('x', allow_module_level=True)\ndef test_a():\n    assert a()\n",
            skipped,
        ),
    ]);
}

#[test]
fn script_tests_with_own_names_are_followed() {
    let was = "const it2 = it.extend({ page });\nit2('a', () => { expect(a()).toBe(1); });\n";
    check(&[
        (
            TS,
            was,
            "const it2 = it.extend({ page });\nit2.skip('a', () => { expect(a()).toBe(1); });\n",
            WeakKind::TestSkipped,
        ),
        (
            TS,
            "it('a', () => { expect(a()).toBe(1); });\n",
            "true || it('a', () => { expect(a()).toBe(1); });\n",
            WeakKind::TestGone,
        ),
        (
            TS,
            "it('a', () => { expect(a()).toBe(1); });\n",
            "const later = () => it('a', () => { expect(a()).toBe(1); });\n",
            WeakKind::TestGone,
        ),
    ]);
}

#[test]
fn a_test_module_with_a_path_is_followed() {
    let test = "#[test]\nfn a() { assert!(b()); }\n";
    let files = |was: &str, now: &str| {
        let judged = weakened(&[
            pair("src/pay/mod.rs", was, now),
            pair("src/other/pay_tests.rs", test, &format!("{test}\n")),
        ]);
        judged.weakened.len()
    };
    let with_path = "#[cfg(test)]\n#[path = \"../other/pay_tests.rs\"]\nmod tests;\n";
    let elsewhere = with_path.replace("other", "others");
    assert_eq!(files(with_path, with_path), 0);
    assert_eq!(files(with_path, &elsewhere), 1);
    assert_eq!(files(with_path, ""), 1);
}

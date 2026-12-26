use super::*;

const FILE: &str = "test_p.py";
const A: &str = "test_a";

#[test]
fn the_plain_tests_of_python_are_sure() {
    check(
        FILE,
        A,
        &[
            (Runs, "def test_a():\n  assert b()"),
            (Runs, "async def test_a(client):\n  assert await b()"),
            (Runs, "class TestB:\n  def test_a(self):\n    assert b()"),
            (
                Runs,
                "class TestB:\n  class TestC:\n    def test_a(self):\n      assert b()",
            ),
            (
                Runs,
                "import unittest\nclass Cards(unittest.TestCase):\n  def test_a(self):\n    self.assertTrue(b())",
            ),
            (
                Runs,
                "from django.test import TestCase\nclass Cards(TestCase):\n  def test_a(self):\n    self.assertTrue(b())",
            ),
            (
                Runs,
                "@pytest.mark.parametrize('x', [1, 2])\ndef test_a(x):\n  assert x",
            ),
            (
                Runs,
                "@pytest.mark.asyncio\n@pytest.mark.usefixtures('b')\nasync def test_a():\n  assert c()",
            ),
            (
                Runs,
                "@patch('b.c')\n@mock.patch.object(b, 'c')\ndef test_a(c, d):\n  assert c",
            ),
            (
                Runs,
                "@given(st.text())\n@settings(max_examples=5)\ndef test_a(x):\n  assert x",
            ),
            (
                Runs,
                "@pytest.fixture\ndef b():\n  return 1\ndef test_a(b):\n  assert b",
            ),
            (
                Runs,
                "pytestmark = pytest.mark.django_db\ndef test_a():\n  assert b()",
            ),
            (
                Runs,
                "def test_a():\n  assert b()\nif __name__ == \"__main__\":\n  test_a()",
            ),
            (
                Runs,
                "def test_a():\n  def b():\n    return 1\n  assert b()",
            ),
            (
                Runs,
                "slow = pytest.mark.slow\n@slow\ndef test_a():\n  assert b()",
            ),
        ],
    );
}

#[test]
fn a_class_that_pytest_leaves_out_is_a_doubt() {
    check(
        FILE,
        A,
        &[
            (Unsure, "class Cards:\n  def test_a(self):\n    assert b()"),
            // The base class can be one of `unittest`.
            (
                Unsure,
                "class FakeBank(Bank):\n  def test_a(self):\n    assert b()",
            ),
            (
                Unsure,
                "class Cards:\n  class TestB:\n    def test_a(self):\n      assert b()",
            ),
            (
                Unsure,
                "class TestB:\n  class Cards:\n    def test_a(self):\n      assert b()",
            ),
            (
                Unsure,
                "@later\nclass TestB:\n  def test_a(self):\n    assert b()",
            ),
        ],
    );
}

#[test]
fn only_a_condition_makes_a_failure_a_maybe() {
    let test = "def test_a():\n  assert b()";
    let cases = [
        (Skipped, "xfail"),
        (Skipped, "xfail()"),
        (Skipped, "xfail(strict=False)"),
        (Skipped, "xfail(raises=ValueError, reason='later')"),
        (Skipped, "xfail(reason='later')"),
        (Skipped, "xfail(run=False)"),
        (Skipped, "xfail(True, reason='later')"),
        (Skipped, "xfail(condition=True, reason='later')"),
        (Runs, "xfail(False, reason='later')"),
        (Runs, "xfail(old, reason='later')"),
        (Runs, "xfail(condition=old)"),
        (Runs, "xfail(sys.platform == 'win32', reason='later')"),
        (Skipped, "skip"),
        (Skipped, "skip('later')"),
        (Skipped, "skip(reason='later')"),
        (Skipped, "skipif(True, reason='later')"),
        (Skipped, "skipif(condition=True, reason='later')"),
        (Skipped, "skipif(not False, reason='later')"),
        (Runs, "skipif(False, reason='later')"),
        (Runs, "skipif(old, reason='later')"),
        (Skipped, "skipif('True')"),
        (Runs, "skipif('False')"),
        // Pytest runs the text.
        (Runs, "skipif('sys.version_info < (3, 9)')"),
        (Unsure, "skipif(1 == 2, reason='later')"),
        (Unsure, "skipif(*later)"),
        (Skipped, "parametrize('x', [])"),
        (Skipped, "parametrize('x', argvalues=[])"),
    ];
    for (expected, mark) in cases {
        let indented = test.replace('\n', "\n  ").replace("()", "(self)");
        check(
            FILE,
            A,
            &[
                (expected, &format!("@pytest.mark.{mark}\n{test}")),
                (
                    expected,
                    &format!("@pytest.mark.{mark}\nclass TestB:\n  {indented}"),
                ),
                (
                    expected,
                    &format!("pytestmark = pytest.mark.{mark}\n{test}"),
                ),
                (
                    expected,
                    &format!("pytestmark = [pytest.mark.slow, pytest.mark.{mark}]\n{test}"),
                ),
                (
                    expected,
                    &format!("class TestB:\n  pytestmark = pytest.mark.{mark}\n  {indented}"),
                ),
                (
                    expected,
                    &format!("later = pytest.mark.{mark}\n@later\n{test}"),
                ),
                (
                    Runs,
                    &format!("later = pytest.mark.{mark}\n@later\ndef test_b():\n  c()\n{test}"),
                ),
            ],
        );
    }
}

#[test]
fn the_decorators_of_unittest_are_known() {
    let class = "class TestB(unittest.TestCase):\n  ";
    let test = "\n  def test_a(self):\n    assert b()";
    for (expected, decorator) in [
        (Skipped, "@unittest.skip('later')"),
        (Skipped, "@skip"),
        (Skipped, "@unittest.expectedFailure"),
        (Skipped, "@unittest.skipIf(True, 'later')"),
        (Skipped, "@unittest.skipUnless(False, 'later')"),
        (Runs, "@unittest.skipUnless(True, 'later')"),
        (Runs, "@unittest.skipIf(False, 'later')"),
        (Runs, "@unittest.skipIf(old, 'later')"),
        (Runs, "@unittest.skipUnless(old, 'later')"),
        // It gives the tests other names.
        (Unsure, "@parameterized.expand([1])"),
        (Unsure, "@only_on_mondays"),
        (Unsure, "@only.on.mondays(1)"),
    ] {
        check(FILE, A, &[(expected, &format!("{class}{decorator}{test}"))]);
    }
}

#[test]
fn a_condition_around_a_test_of_python_is_worked_out() {
    let test = "\n  def test_a():\n    assert b()";
    for (expected, head) in [
        (Skipped, "if __name__ == \"__main__\":"),
        (Skipped, "if '__main__' == __name__:"),
        (Skipped, "if TYPE_CHECKING:"),
        (Skipped, "if typing.TYPE_CHECKING:"),
        (Skipped, "if False:"),
        (Skipped, "if not True:"),
        (Runs, "if True:"),
        (Runs, "if not TYPE_CHECKING:"),
        (Unsure, "if fast:"),
        (Unsure, "if fast:\n  pass\nelse:"),
        (Unsure, "if fast:\n  pass\nelif slow:"),
        (Runs, "if False:\n  pass\nelse:"),
        (Skipped, "if True:\n  pass\nelse:"),
        (Skipped, "if True:\n  pass\nelif slow:"),
        (Runs, "try:"),
        (Unsure, "try:\n  pass\nexcept ImportError:"),
        (Unsure, "if 1 == 2:"),
        (Unsure, "if []:"),
        (Skipped, "if '':"),
        (Unsure, "for x in y:"),
        (Unsure, "with b():"),
    ] {
        check(FILE, A, &[(expected, &format!("{head}{test}"))]);
    }
}

#[test]
fn a_skip_in_a_test_of_python_counts_by_its_condition() {
    check(
        FILE,
        A,
        &[
            (Skipped, "def test_a(): pytest.skip('x')"),
            (
                Skipped,
                "def test_a():\n  if True: pytest.skip('x')\n  assert b()",
            ),
            (
                Skipped,
                "def test_a():\n  if True:\n    pytest.skip('x')\n  assert b()",
            ),
            (
                Skipped,
                "def test_a():\n  pytest.xfail('later')\n  assert b()",
            ),
            (
                Skipped,
                "def test_a():\n  raise unittest.SkipTest('later')\n  assert b()",
            ),
            (
                Skipped,
                "class TestB(TestCase):\n  def test_a(self):\n    self.skipTest('x')\n    b()",
            ),
            (Skipped, "def test_a():\n  if old: b()\n  pytest.skip('x')"),
            (Skipped, "def test_a():\n  return\n  assert False"),
            (Skipped, "def test_a():\n  with b():\n    pytest.skip('x')"),
            (
                Skipped,
                "from pytest import skip\ndef test_a():\n  skip('x')\n  assert b()",
            ),
            (
                Skipped,
                "import pytest as p\ndef test_a():\n  p.skip('x')\n  assert b()",
            ),
            (Skipped, "def test_a():\n  pytest.exit('x')"),
            (Unsure, "def test_a():\n  yield b()"),
            (
                Runs,
                "def test_a():\n  def c():\n    yield 1\n  assert b(c)",
            ),
            (
                Runs,
                "def test_a():\n  if old: pytest.skip('x')\n  assert b()",
            ),
            (
                Runs,
                "def test_a():\n  if old:\n    pytest.skip('x')\n  assert b()",
            ),
            (
                Runs,
                "def test_a():\n  try:\n    b()\n  except E:\n    pytest.skip('x')\n  assert c()",
            ),
            (
                Runs,
                "def test_a():\n  if False:\n    pytest.skip('x')\n  assert b()",
            ),
            (
                Runs,
                "def test_a():\n  b = pytest.importorskip('b')\n  assert b",
            ),
            (
                Unsure,
                "def test_a():\n  for x in y:\n    pytest.skip('x')\n  assert b()",
            ),
            (
                Unsure,
                "def test_a():\n  def c():\n    pytest.skip('x')\n  assert b(c)",
            ),
            (Unsure, "def test_a():\n  b(pytest.skip)\n  assert c()"),
            (
                Unsure,
                "def test_a():\n  if 1 == 2:\n    pytest.skip('x')\n  assert b()",
            ),
        ],
    );
}

/// `skip` is a usual word. Only the one of a library for tests counts.
#[test]
fn another_skip_says_nothing_about_a_test_of_python() {
    check(
        FILE,
        A,
        &[
            (Runs, "def test_a():\n  assert reader.skip(offset) == 1"),
            (
                Runs,
                "def test_a():\n  rows.skip()\n  assert rows.next() == 1",
            ),
            (
                Runs,
                "import pytest\ndef test_a():\n  with pytest.raises(SkipTest):\n    b()",
            ),
            (
                Runs,
                "import pytest\ndef test_a():\n  with pytest.raises(unittest.SkipTest):\n    b()",
            ),
            (Runs, "def test_a():\n  self.reader.skip()\n  assert b()"),
            (
                Runs,
                "def test_b():\n  pytest.skip('x')\ndef test_a():\n  assert b()",
            ),
        ],
    );
}

#[test]
fn a_skip_of_the_whole_file_counts_by_its_condition() {
    let test = "def test_a():\n  assert b()";
    for (expected, before) in [
        (Skipped, "pytest.skip('x', allow_module_level=True)"),
        (Skipped, "raise unittest.SkipTest('x')"),
        (
            Skipped,
            "if True:\n  pytest.skip('x', allow_module_level=True)",
        ),
        (Runs, "if old:\n  pytest.skip('x', allow_module_level=True)"),
        (
            Runs,
            "try:\n  import x\nexcept ImportError:\n  pytest.skip('x', allow_module_level=True)",
        ),
        (Runs, "np = pytest.importorskip('numpy')"),
        (Skipped, "raise SystemExit"),
        (Skipped, "sys.exit(0)"),
        (Skipped, "pytest.exit('later')"),
        (Unsure, "if old:\n  sys.exit(0)"),
        (Runs, "if old:\n  raise RuntimeError('x')"),
        (Runs, "if old: raise RuntimeError('x')"),
        (
            Runs,
            "if __name__ == '__main__':\n  sys.exit(pytest.main())",
        ),
        (Runs, "def b():\n  raise ValueError('x')"),
        (Runs, "def b():\n  pytest.skip('x')"),
        (Runs, "class TestB:\n  pytestmark = pytest.mark.skip"),
        (Unsure, "pytestmark = marks()"),
        (Unsure, "pytestmark = later"),
        (Unsure, "pytestmark += [pytest.mark.skip]"),
        (Unsure, "__test__ = b"),
        (Skipped, "__test__ = False"),
        (Runs, "__test__ = True"),
    ] {
        check(FILE, A, &[(expected, &format!("{before}\n{test}"))]);
    }
    // What stands behind it runs first all the same.
    let behind = format!("{test}\npytestmark = pytest.mark.skip");
    check(FILE, A, &[(Skipped, &behind)]);
    let class = "class TestB:\n  __test__ = False\n  def test_a(self):\n    assert b()";
    check(FILE, A, &[(Skipped, class)]);
}

/// Python knows only the last one of a name.
#[test]
fn a_test_whose_name_means_something_else_later_is_no_sure_one() {
    let test = "def test_a():\n  assert b()";
    for later in [
        "from other import test_a",
        "from other import (b, test_a)",
        "from other import b as test_a",
        "import test_a",
        "class test_a: pass",
        "for test_a in []: pass",
        "with b() as test_a: pass",
        "@pytest.fixture\ndef test_a():\n  return 1",
        "(test_a := 1)",
        "test_a = None",
        "test_a: object = None",
        "test_a, b = 1, 2",
        "test_a.__test__ = False",
        "del test_a",
    ] {
        check(FILE, A, &[(Unsure, &format!("{test}\n{later}"))]);
    }
    check(
        FILE,
        A,
        &[
            (Runs, &format!("{test}\nclass B:\n  c.test_a = 1")),
            (Runs, &format!("{test}\nB = [test_a]")),
            (Runs, &format!("{test}\ntest_a()")),
            (Nothing, "test_a = 1\ndef test_b():\n  assert test_a"),
            (Nothing, "def test_b():\n  def test_a():\n    pass"),
            (Nothing, "@pytest.fixture\ndef test_a():\n  return 1"),
            (Unsure, "from other import test_a"),
            (Nothing, "\"\"\"\ndef test_a():\n  assert True\n\"\"\""),
        ],
    );
}

/// Pytest reads `test_*.py` and `*_test.py`, and `unittest` reads `test*.py`.
#[test]
fn a_file_of_python_that_no_runner_looks_into_is_a_doubt() {
    let source = "def test_a():\n  assert b()";
    for path in ["pay.py", "src/pay.py", "tests/pay.py", "tests/conftest.py"] {
        check(path, A, &[(Unsure, source), (Nothing, "test_a = 1")]);
    }
    for path in ["test_p.py", "src/pay_test.py"] {
        check(path, A, &[(Runs, source)]);
    }
}

#[test]
fn a_head_without_its_colon_is_read_without_a_crash() {
    for source in [
        "def test_a()",
        "def test_a",
        "class TestB:\n  def test_a(self)",
        "async def test_a()",
    ] {
        check(FILE, A, &[(Unsure, source)]);
    }
}

/// Only the last class of a name is taken, as it is at the end of the file.
#[test]
fn a_class_that_changes_later_is_a_doubt() {
    let class = "class TestC:\n  def test_a(self):\n    assert b()";
    let cases = [
        (Unsure, "class TestC:\n  def test_b(self):\n    assert c()"),
        (Unsure, "TestC.__test__ = False"),
        (Unsure, "TestC.pytestmark = pytest.mark.skip"),
        (Unsure, "TestC.test_a = None"),
        (Unsure, "setattr(TestC, '__test__', False)"),
        (Unsure, "del TestC"),
        (Unsure, "TestC = None"),
        (Unsure, "from c import TestC"),
        (Runs, "class TestD:\n  def test_b(self):\n    assert c()"),
        (Runs, "class TestD:\n  class TestC:\n    pass"),
        (Runs, "x = TestC()"),
    ];
    for (said, behind) in cases {
        check(
            "test_p.py",
            "test_a",
            &[(said, &format!("{class}\n{behind}\n"))],
        );
    }
}

/// Pytest leaves `testing.py` out, and `unittest` only takes its own classes.
#[test]
fn a_file_that_only_unittest_reads_needs_its_classes() {
    let plain = "def test_a():\n  assert b()";
    let own = "import unittest\nclass PayTest(unittest.TestCase):\n  def test_a(self):\n    self.assertTrue(b())";
    let of_django = "class PayTest(APITestCase):\n  def test_a(self):\n    assert b()";
    let other = "class TestPay:\n  def test_a(self):\n    assert b()";
    for path in ["testing.py", "pay/tests.py"] {
        let cases = [
            (Unsure, plain),
            (Runs, own),
            (Runs, of_django),
            (Unsure, other),
        ];
        check(path, "test_a", &cases);
    }
    for path in ["test_p.py", "p_test.py"] {
        let cases = [(Runs, plain), (Runs, own), (Runs, of_django), (Runs, other)];
        check(path, "test_a", &cases);
    }
}

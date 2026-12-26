//! A loop over a list that is written in its head runs at least once. Any other loop may
//! have nothing to go through.

use super::*;

/// Loops as the only code of a test.
fn loops(path: &str, name: &str, around: (&str, &str), sure: &[&str], unsure: &[&str]) {
    let test = |code: &&str| format!("{}{code}{}", around.0, around.1);
    for (expected, codes) in [(Runs, sure), (Unsure, unsure)] {
        let tests: Vec<_> = codes.iter().map(test).collect();
        let cases: Vec<_> = tests.iter().map(|it| (expected, it.as_str())).collect();
        check(path, name, &cases);
    }
}

#[test]
fn a_loop_over_a_written_list_of_rust_is_sure() {
    loops(
        "p.rs",
        "a",
        ("#[test]\nfn a() {\n b();\n ", "\n}"),
        &[
            "for x in [1, 2] { assert_eq!(b(x), 1); }",
            "for x in [1] { let y = x; assert!(y); c(y) }",
            "for (x, [y]) in &[(1, [2]), (2, [3])] { assert_eq!(x, y); }",
            "for x in vec![1, 2] { assert!(x); }",
            "for x in [c(|| { return 1; })] { assert!(x); }",
            "for x in [1, 2] { let y = c(|y| { return y; }); assert!(y); }",
        ],
        &[
            "for x in cards { assert!(x); }",
            "for x in &cards { assert!(x); }",
            "for x in [] { assert!(x); }",
            "for x in [1; 0] { assert!(x); }",
            "for x in [1; N] { assert!(x); }",
            "for x in cards[0] { assert!(x); }",
            "for x in [1, 2][2..] { assert!(x); }",
            "for x in [1, 2].iter().skip(2) { assert!(x); }",
            "for x in cards![1, 2] { assert!(x); }",
            "for x in 1..3 { assert!(x); }",
            "while x { assert!(x); }",
            "for x in [1, 2] { if x { return; } assert!(x); }",
            "for x in [1, 2] { assert!(x); if x { return; } }",
            "for x in [1, 2] { if x { break; } assert!(x); }",
            "for x in [1, 2] { if x { continue; } assert!(x); }",
            "for x in [1, 2] { assert!(x); continue; }",
            "for x in [1, 2] { if x { assert!(x); } }",
            "for x in [1, 2] { for y in [1, 2] { assert!(y); } }",
            "for x in [1, 2] { c(|| assert!(x)); }",
            "for x in [1, 2] { check_card(x); }",
            "for x in [if c() { return } else { 1 }] { assert!(x); }",
            "if c() { for x in [1, 2] { assert!(x); } }",
        ],
    );
}

#[test]
fn a_loop_over_a_written_list_of_go_is_sure() {
    loops(
        "p_test.go",
        "TestA",
        ("package p\nfunc TestA(t *testing.T) {\n\t", "\n}"),
        &[
            "for _, x := range []int{1, 2} {\n\t\tif x != 1 { t.Error(1) }\n\t}",
            "for _, x := range []struct{ a int }{{1}, {2}} {\n\t\tif x.a != 1 { t.Error(1) }\n\t}",
            "for _, x := range [...]string{\n\t\t\"a\",\n\t} {\n\t\tt.Error(x)\n\t}",
        ],
        &[
            "for _, x := range cards {\n\t\tt.Error(x)\n\t}",
            "for _, x := range []int{1, 2} {\n\t\tb(x)\n\t}\n\t{\n\t\tt.Error(1)\n\t}",
            "for _, x := range []int{} {\n\t\tt.Error(x)\n\t}",
            "for _, x := range [0]int{} {\n\t\tt.Error(x)\n\t}",
            "for _, x := range []int{1, 2}[2:] {\n\t\tt.Error(x)\n\t}",
            "for _, x := range cards([]int{1, 2}) {\n\t\tt.Error(x)\n\t}",
            "for _, x := range Cards{1, 2} {\n\t\tt.Error(x)\n\t}",
            "for i := 0; i < 2; i++ {\n\t\tt.Error(i)\n\t}",
            "for {\n\t\tt.Error(1)\n\t}",
            "for _, x := range []int{1, 2} {\n\t\tif x == 1 { continue }\n\t\tt.Error(x)\n\t}",
            "for _, x := range []int{1, 2} {\n\t\tif x == 1 { return }\n\t\tt.Error(x)\n\t}",
            "for _, x := range []int{1, 2} {\n\t\tt.Run(x, func(t *testing.T) { t.Error(1) })\n\t}",
            // Another `t` than the one of the test.
            "for _, t := range []C{a, b} {\n\t\tt.Error(1)\n\t}",
        ],
    );
}

#[test]
fn a_loop_over_a_written_list_of_javascript_is_sure() {
    loops(
        "p.test.js",
        "a",
        ("it('a', async () => {\n  ", "\n});"),
        &[
            "for (const x of [1, 2]) { expect(x).toBe(1); }",
            "for (let [x, y] of [[1, 2]]) {\n    expect(x).toBe(y);\n  }",
            "for (const x of [...cards, 1]) { expect(x).toBe(1); }",
        ],
        &[
            "for (const x of cards) { expect(x).toBe(1); }",
            "for (const x of []) { expect(x).toBe(1); }",
            "for (const x of [...cards]) { expect(x).toBe(1); }",
            "for (const x of [1, 2].slice(2)) { expect(x).toBe(1); }",
            "for (const x in [1, 2]) { expect(x).toBe(1); }",
            "for (let i = 0; i < 2; i++) { expect(i).toBe(1); }",
            "for await (const x of [1, 2]) { expect(x).toBe(1); }",
            "for (const x of [1, 2]) { if (x) continue; expect(x).toBe(1); }",
            "for (const x of [1, 2]) { if (x) return; expect(x).toBe(1); }",
            "for (const x of [1, 2]) { try { expect(x).toBe(1); } catch {} }",
            "for (const x of [1, 2]) { expect(x).resolves.toBe(1); }",
            "for (const expect of [a, b]) { expect(1).toBe(1); }",
            "[1, 2].forEach(x => { expect(x).toBe(1); });",
        ],
    );
}

#[test]
fn a_loop_over_a_written_list_of_python_is_sure() {
    loops(
        "test_p.py",
        "test_a",
        ("def test_a():\n    ", "\n"),
        &[
            "for x in [1, 2]:\n        assert x",
            "for x, y in [(1, 2)]:\n        assert x == y",
            "for x in (1, 2):\n        assert x",
            "for x in [1, 2]: assert x",
            "for x in [1, 2]:\n        assert x\n    b()",
            "for x in [*cards, 1]:\n        assert x",
            "for x in [1, 2]:\n        assert x\n    else:\n        b()",
        ],
        &[
            "for x in cards:\n        assert x",
            "for x in []:\n        assert x",
            "for x in ():\n        assert x",
            "for x in (cards):\n        assert x",
            "for x in [*cards]:\n        assert x",
            "for x in [y for y in cards]:\n        assert x",
            "for x in (y for y in zip(a, b)):\n        assert x",
            "for x in [1, 2][2:]:\n        assert x",
            "for x in [1, 2] if up else []:\n        assert x",
            "for x in up and [1, 2]:\n        assert x",
            "if x in [1, 2]:\n        assert x",
            "while x in [1, 2]:\n        assert x",
            "for x in [1, 2]:\n        if x:\n            continue\n        assert x",
            "for x in [1, 2]:\n        if x:\n            return\n        assert x",
            "for x in [1, 2]:\n        b(x)\n    else:\n        assert c",
        ],
    );
}

#[test]
fn a_loop_over_a_written_list_of_java_is_sure() {
    loops(
        "src/test/PTest.java",
        "a",
        ("class PTest {\n @Test void a() {\n  ", "\n }\n}"),
        &[
            "for (int x : new int[] {1, 2}) { assertEquals(1, x); }",
            "for (final String x : new String[]{\"b\"}) { assertEquals(\"b\", x); }",
            "for (int[] x : new int[][] {{1}, {2}}) { assertEquals(1, x[0]); }",
        ],
        &[
            "for (int x : cards) { assertEquals(1, x); }",
            "for (int x : new int[] {}) { assertEquals(1, x); }",
            "for (int x : new int[2]) { assertEquals(1, x); }",
            "for (int x : new Cards(1, 2)) { assertEquals(1, x); }",
            "for (int x : new Cards() { { b(); } }) { assertEquals(1, x); }",
            "for (int i = 0; i < 2; i++) { assertEquals(1, i); }",
            "for (int x : new int[] {1, 2}) { if (x > 1) continue; assertEquals(1, x); }",
        ],
    );
}

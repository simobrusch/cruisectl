//! What a finding tells the user.

use super::*;

#[test]
fn a_text_shows_the_code_as_it_is_written() {
    let cases = [
        (
            "src/a.rs",
            "pub use util::simplex;\n",
            "#[allow(unused_imports)]\npub use util::simplex;\n",
            "\"pub use util::simplex;\"",
        ),
        (
            "a.py",
            "a(b.c, 'd')\n",
            "a(b.c, 'd')  # noqa: E501\n",
            "\"a(b.c, 'd')\"",
        ),
        (
            "a_test.go",
            "package a\nfunc run() {\n\ta()\n}\n",
            "package a\nfunc run() {\n\tif testing.Short() {\n\t\ta()\n\t}\n}\n",
            "\"func run\"",
        ),
        (
            "A.java",
            "class A {\n  List<String>  a(\n    int b);\n}\n",
            "class A {\n  @SuppressWarnings(\"x\")\n  List<String>  a(\n    int b);\n}\n",
            "\"List<String> a( int b)\"",
        ),
    ];
    for (path, was, now, text) in cases {
        let findings = found(path, was, now);
        assert_eq!(findings.len(), 1, "{now}");
        assert!(findings[0].words.contains(text), "{}", findings[0].words);
    }
}

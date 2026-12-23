//! Exemptions that are easy to miss, or reach further than before.

use super::*;

const RS: &str = "src/pay.rs";

#[test]
fn an_exemption_that_reaches_further_is_found() {
    const ALLOW: &str = "#[allow(clippy::unwrap_used)]\n";
    let off = WeakKind::LintOff;
    let module = "fn a() { b(); }\n#[cfg(test)]\nmod tests {\n#![allow(clippy::unwrap_used)]\nfn c() {}\n}\n";
    let top = "#![allow(clippy::unwrap_used)]\nfn a() { b(); }\n#[cfg(test)]\nmod tests {\nfn c() {}\n}\n";
    let both = format!("{ALLOW}{module}");
    assert_eq!(kinds(RS, module, top), [off]);
    assert_eq!(kinds(RS, module, &both), [off]);
    // Inside of the module it was allowed already.
    let inside = module.replace("fn c()", "#[allow(clippy::unwrap_used)]\nfn c()");
    assert_eq!(kinds(RS, module, &inside), []);
    check(&[
        (
            "a.ts",
            "/* eslint-disable x */\na();\n/* eslint-enable x */\nb();\n",
            "/* eslint-disable x */\na();\nb();\n",
            off,
        ),
        (
            "a.ts",
            "/* eslint-disable x */\na();\n/* eslint-enable x */\nb();\nc();\n",
            "/* eslint-disable x */\na();\n/* eslint-enable x */\nb();\n// eslint-disable-next-line x\nc();\n",
            off,
        ),
        (
            "a.ts",
            "a();\nb();\n/* eslint-disable x */\nc();\n",
            "/* eslint-disable x */\na();\nb();\nc();\n",
            off,
        ),
        (
            "a.ts",
            "/* eslint-disable x */\na();\n/* eslint-enable x */\nb();\nc();\n",
            "/* eslint-disable x */\na();\nb();\n/* eslint-enable x */\nc();\n",
            off,
        ),
        (
            "a.py",
            "# ruff: disable[E501]\na()\n# ruff: enable[E501]\nb()\n",
            "# ruff: disable[E501]\na()\nb()\n",
            off,
        ),
        (
            "A.java",
            "class A {\n// CHECKSTYLE:OFF\nint a;\n// CHECKSTYLE:ON\nint b;\n}\n",
            "class A {\n// CHECKSTYLE:OFF\nint a;\nint b;\n}\n",
            off,
        ),
        (
            "a.ts",
            "/* v8 ignore start */\na();\n/* v8 ignore stop */\nb();\n",
            "/* v8 ignore start */\na();\nb();\n",
            WeakKind::CoverageOut,
        ),
        (
            "a.ts",
            "// biome-ignore-start lint/x: y\na();\n// biome-ignore-end lint/x: y\nb();\n",
            "// biome-ignore-start lint/x: y\na();\nb();\n",
            off,
        ),
    ]);
    // A closed range that goes as a whole, or one with more code in it.
    let closed = "/* eslint-disable x */\na();\n/* eslint-enable x */\nb();\n";
    assert_eq!(kinds("a.ts", closed, "a();\nb();\n"), []);
    let more = closed.replace(
        "a();",
        "a();\nmore();\n// eslint-disable-next-line x\nagain();",
    );
    assert_eq!(kinds("a.ts", closed, &more), []);
    let two = format!("{closed}/* eslint-disable x */\nc();\n/* eslint-enable x */\n");
    let second = "a();\nb();\n/* eslint-disable x */\nc();\n/* eslint-enable x */\n";
    assert_eq!(kinds("a.ts", &two, second), []);
    assert_eq!(kinds("a.ts", closed, &two), [off]);
}

#[test]
fn more_exemptions_are_found() {
    let off = WeakKind::LintOff;
    let out = WeakKind::CoverageOut;
    check(&[
        ("a.py", "a()\n", "# pyright: basic\na()\n", off),
        (
            "a.py",
            "a()\n",
            "# pyright: reportMissingImports=false\na()\n",
            off,
        ),
        ("a.py", "# pyright: strict\na()\n", "a()\n", off),
        ("a.py", "a()\n", "# mypy: allow-untyped-defs\na()\n", off),
        (
            "a.py",
            "a()\n",
            "# mypy: disallow-untyped-defs=False\na()\n",
            off,
        ),
        ("a.py", "a()\n", "# mypy: ignore-errors\na()\n", off),
        ("a.py", "a()\n", "a()  # pragma: nocover\n", out),
        ("a.py", "a()\n", "a()  # pragma no cover\n", out),
        ("a.py", "a()\n", "a()  # pragma:no cover\n", out),
        (
            "a.ts",
            "a();\n",
            "/* eslint\n  no-alert: \"off\",\n  no-eval: \"error\"\n*/\na();\n",
            off,
        ),
        (
            "a.ts",
            "a();\n",
            "/*\n * eslint no-alert: 0\n */\na();\n",
            off,
        ),
        (
            "A.java",
            "class A {}\n",
            "@ExcludeFromJacocoGeneratedReport\nclass A {}\n",
            out,
        ),
    ]);
    assert_eq!(kinds("a.py", "a()\n", "# pyright: strict\na()\n"), []);
    assert_eq!(
        kinds("a.py", "a()\n", "# mypy: disallow-untyped-defs\na()\n"),
        []
    );
    let entity = "class A {\n  @GeneratedValue\n  Long id() { return 1; }\n}\n";
    assert_eq!(kinds("A.java", "class A {\n}\n", entity), []);
}

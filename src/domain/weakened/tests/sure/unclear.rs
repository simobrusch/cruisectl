//! Code that a scan takes for a text or for a function, and the other way round. Whatever
//! ends the test must not get lost in it.

use super::early::{go, java, python, rust, script};
use super::*;

/// Behind a `|`, much looks like a closure that is none.
#[test]
fn a_sign_between_two_values_starts_no_closure() {
    rust(&[
        (
            Unsure,
            "if OS == \"windows\" || !docker() { return; } assert!(a());",
        ),
        (
            Unsure,
            "match os() { \"mac\" | \"ios\" | \"tvos\" => return, _ => {} } assert!(a());",
        ),
        (
            Unsure,
            "match os() { 'a' | 'b' | 'c' => { return; } _ => {} } assert!(a());",
        ),
        (
            Unsure,
            "if os() == b\"mac\" || arm() { return; } assert!(a());",
        ),
        (
            Unsure,
            "if os() == r#\"mac\"# || arm() { return; } assert!(a());",
        ),
        (
            Unsure,
            "match x { | A | B => return, _ => {} } assert!(a());",
        ),
        (
            Unsure,
            "match x { 7 => {}, | A | B => { return; } _ => {} } assert!(a());",
        ),
        (Unsure, "let up = os == \"mac\" || return; assert!(a());"),
        (
            Unsure,
            "for x in [\"a\", \"b\"] { if x == \"a\" || x == \"b\" { continue; } assert!(x); }",
        ),
        (Unsure, "if a || { return; } { b(); } assert!(a());"),
        (Skipped, "let f: fn(u8) -> B = c; { return; } assert!(a());"),
        (
            Runs,
            "let f = a(|x| { return x; }, move || { return 1; }); assert!(f);",
        ),
        (Runs, "let f = |x| { return x; }; assert!(f(1));"),
        (Runs, "if os() == \"mac\" || arm() { b(); } assert!(a());"),
        // One value is read as any other code.
        (
            Unsure,
            "let f = a(|x| if x { return 1 } else { 2 }); assert!(f);",
        ),
        (Runs, "let f = a(|x| x + 1); assert!(f);"),
    ]);
}

#[test]
fn a_label_or_a_type_starts_no_function() {
    go(&[
        (
            Unsure,
            "switch f.(type) {\ncase func():\n\t{ return }\n}\nt.Fatal(1)",
        ),
        (
            Unsure,
            "switch f.(type) {\ncase func(): { return }\n}\nt.Fatal(1)",
        ),
        (Skipped, "for range []func(){a} { return }\nt.Fatal(1)"),
        (Unsure, "var f func()\n{ if up() { return } }\nt.Fatal(1)"),
        (
            Unsure,
            "if func() bool { return true }() { return }\nt.Fatal(1)",
        ),
        (
            Runs,
            "f := func() interface{} { return 1 }\nif f() != 1 { t.Fatal(1) }",
        ),
    ]);
    script(&[
        (
            Unsure,
            "switch (os) { case f(1): { return } default: go = () => 1 } expect(1).toBe(2);",
        ),
        (
            Unsure,
            "switch (x) { case (A): if (b) { return } default: go = y => 1 } expect(1).toBe(2);",
        ),
        (
            Unsure,
            "const f = x => 1\nif (a) { return }\nexpect(1).toBe(2);",
        ),
    ]);
    java(&[
        (
            Unsure,
            "switch (x) { case (1) -> { return; } default -> {} } assertTrue(a());",
        ),
        (
            Unsure,
            "switch (x) { case A a when b(a) -> { return; } default -> {} } assertTrue(a());",
        ),
        (Runs, "Runnable r = () -> { return; }; assertTrue(a(r));"),
        (
            Runs,
            "b(x -> { return x; }, (y, z) -> { return z; }); assertTrue(a());",
        ),
        (
            Runs,
            "b(new Runnable() { public void run() { return; } }); assertTrue(a());",
        ),
    ]);
}

/// A slash can divide or start a pattern, and only a parser knows which one it is.
#[test]
fn a_slash_that_could_be_both_is_a_doubt() {
    let last = "expect(1).toBe(2);";
    let sure = [
        "const a = /return/.test(b);",
        "a(b / 2, /x/);",
        "const a = b / c / d;",
        "const a = (b + 1) / 2;",
        "a.replace(/'/g, 'x');",
        "const a = typeof /b/;",
        "const a = !/b/.test(c);",
        "const a = b => /c/;",
    ];
    let unsure = [
        "a++ / b; if (c) return; d / e;",
        "a++ / 2; if (c) { b / 2;",
        "a! / b; if (c) return; d / e;",
        "if (a) { b() } /'/.test(c); if (d) return; e('f');",
        "a.of / b; if (c) return; d / e;",
        "a.return / b; if (c) return; d / e;",
        "{} /'/.test(a); if (b) { return; } {} /'/.test(c);",
        "a <!--b; if (c) return;\n",
    ];
    let test = |code: &&str| format!("it('a', () => {{ {code} {last} }});");
    let sure = sure.iter().map(|code| (Runs, test(code)));
    let unsure = unsure.iter().map(|code| (Unsure, test(code)));
    check_made("p.test.js", "a", &sure.chain(unsure).collect::<Vec<_>>());
}

/// `Don't` starts no text there, and what looks like code can be one.
#[test]
fn the_text_of_a_page_hides_no_return() {
    let test = |code: &str| format!("it('a', () => {{\n{code}\n}});");
    let last = "expect(1).toBe(2);";
    let cases = [
        (Runs, format!("render(<Card />); {last}")),
        (
            Runs,
            format!("render(<Card name=\"visa\"><p>Pays {{1}}</p></Card>);\n{last}"),
        ),
        (
            Unsure,
            format!("render(<p>Don't</p>); if (a) return; b('c'); {last}"),
        ),
        (
            Unsure,
            format!("render(<p>Don't</p>); if (a) {{ b('c'); {last} d('e') }} f('g');"),
        ),
        (Unsure, format!("render(<p>Don't</p>);\n{last}")),
        (
            Unsure,
            format!("render(<p>a // b</p>); if (a) return;\n{last}"),
        ),
        (Unsure, format!("const a = <p>; {last} </p>;")),
        (Unsure, format!("render(<p>); {last} (</p>);")),
        (Runs, format!("const a = '</p>'; {last}")),
    ];
    let cases = cases.iter().map(|(say, code)| (*say, test(code)));
    check_made("a.test.tsx", "a", &cases.collect::<Vec<_>>());
    // A mistake can go on over many lines.
    let before = "b(() => { c() } /`/.test(d));\nit('a', () => { expect(1).toBe(2); });";
    check("a.test.js", "a", &[(Unsure, before)]);
}

/// Python 3.12 has texts in texts with the same quotes.
#[test]
fn a_text_that_touches_another_one_is_a_doubt() {
    python(&[
        (Unsure, "    if f\"{a[\"b\"]}\": return\n    assert 1 == 2"),
        (Unsure, "    b(f\"{a[\"; assert 1 == 2; c(\"]}\")"),
        (Unsure, "    b(f\"{a}\"\"c\")\n    assert 1 == 2"),
        (Unsure, "    b(f\"{a[\"b \"]}\")\n    assert 1 == 2"),
        (Unsure, "    b(f\"{a[\" to\"]}\")\n    assert 1 == 2"),
        (
            Runs,
            "    b(f\"{a['b']}\", rb'c', \"d\" 'e')\n    assert 1 == 2",
        ),
        (
            Runs,
            "    b(a[\"b\"], F'{c}', \"\"\"d\"\"\")\n    assert 1 == 2",
        ),
    ]);
}

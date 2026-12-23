//! Assertions that are still there, but may not run, or fail unseen.

use super::languages::*;

/// The code before, what it may not become, and what is no change.
fn check(tongue: &Tongue, assertion: &str, doubtful: &[&str], fine: &[&str]) {
    let fill = |codes: &[&str]| -> Vec<String> {
        let codes = codes.iter().map(|code| code.replace("CHECK", assertion));
        codes.collect()
    };
    let (doubtful, fine) = (fill(doubtful), fill(fine));
    let was = &fine[0];
    for now in &doubtful {
        tongue.check(was, &unsure(), &[now]);
        // It was like that before.
        tongue.check(now, &nothing(), &[now, was]);
    }
    for now in &fine {
        tongue.check(was, &nothing(), &[now]);
    }
}

#[test]
fn a_kept_assertion_of_rust_can_be_in_doubt() {
    check(
        &RUST,
        "assert_eq!(a, 4)",
        &[
            "let a = pay();\nif ok() { CHECK; }",
            "let a = pay();\nif ok() { log(); } else { CHECK; }",
            "let a = pay();\nif let Some(b) = ok() {\nif b { log(); }\nCHECK;\n}",
            "let a = pay();\nmatch ok() { Some(_) => { CHECK; } _ => {} }",
            "let a = pay();\n#[cfg(windows)]\nCHECK;",
            "let a = pay();\nfor _ in 0..0 { CHECK; }",
            "let a = pay();\nwhile ok() { CHECK; }",
            "let a = pay();\nlet _ = std::panic::catch_unwind(|| { CHECK; });",
            "let a = pay();\nfn later(a: u8) { CHECK; }",
            "let a = pay();\nlet later = || { CHECK; };",
            "let a = pay();\nlet later = move || CHECK;",
        ],
        &[
            "let a = pay();\nCHECK;",
            "let a = pay();\n{ CHECK; }",
            "let a = pay();\nif ok() { log(); }\nCHECK;",
            "let a = pay();\nlet check = || { CHECK; };\ncheck();",
            "let a = pay();\nfn check(a: u8) { CHECK; }\ncheck(a);",
            "let a = pay();\nrun(|| { CHECK; });",
        ],
    );
}

#[test]
fn a_kept_assertion_of_script_can_be_in_doubt() {
    check(
        &SCRIPT,
        "expect(a).toBe(4)",
        &[
            "const a = pay();\ntry { CHECK; } catch {}",
            "const a = pay();\ntry { CHECK; } catch (e) { console.log(e); }",
            "const a = pay();\nif (process.env.X) { CHECK; }",
            "const a = pay();\nif (process.env.X) CHECK;",
            "const a = pay();\nok && CHECK;",
            "const a = pay();\nfor (let i = 0; i < 0; i++) { CHECK; }",
            "const a = pay();\n[].forEach(() => { CHECK; });",
        ],
        &[
            "const a = pay();\nCHECK;",
            "const a = pay();\ntry { CHECK; } finally { end(); }",
            "const a = pay();\nawait act(() => { CHECK; });",
            "const a = pay();\nconst check = () => { CHECK; };\ncheck();",
        ],
    );
}

#[test]
fn a_kept_assertion_of_python_can_be_in_doubt() {
    check(
        &PYTHON,
        "assert a == 4",
        &[
            "    a = pay()\n    try:\n        CHECK\n    except AssertionError:\n        pass",
            "    a = pay()\n    try:\n        log(a)\n        CHECK\n    except:\n        log(a)",
            "    a = pay()\n    try:\n        CHECK\n    except (ValueError, Exception) as e:\n        pass",
            "    a = pay()\n    with suppress(AssertionError):\n        CHECK",
            "    a = pay()\n    if os.environ.get('X'):\n        CHECK",
            "    a = pay()\n    if ok(): CHECK",
            "    a = pay()\n    if ok():\n        log(a)\n    else:\n        with b():\n            CHECK",
            "    a = pay()\n    for _ in range(0, 0):\n        CHECK",
            "    a = pay()\n    def later():\n        CHECK",
        ],
        &[
            "    a = pay()\n    CHECK",
            "    a = pay()\n    with self.subTest():\n        CHECK",
            "    a = pay()\n    if ok():\n        log(a)\n    CHECK",
            "    a = pay()\n    def check():\n        CHECK\n    check()",
        ],
    );
}

#[test]
fn a_kept_assertion_of_go_can_be_in_doubt() {
    for assertion in ["if a != 4 {\nt.Fatal(a)\n}", "assert.Equal(t, 4, a)"] {
        check(
            &GO,
            assertion,
            &[
                "a := pay()\nif ok() {\nCHECK\n}",
                "a := pay()\nif err := ok(); err == nil {\nCHECK\n}",
                "a := pay()\nfor range 0 {\nCHECK\n}",
                "a := pay()\nlater := func() {\nCHECK\n}",
            ],
            &[
                "a := pay()\nCHECK",
                "a := pay()\n{\nCHECK\n}",
                "a := pay()\ncheck := func() {\nCHECK\n}\ncheck()",
                "a := pay()\nrun(func() {\nCHECK\n})",
            ],
        );
    }
}

#[test]
fn a_kept_assertion_of_java_can_be_in_doubt() {
    check(
        &JAVA,
        "assertEquals(4, a)",
        &[
            "int a = pay();\ntry { CHECK; } catch (AssertionError e) {}",
            "int a = pay();\ntry { CHECK; } catch (IOException e) { throw e; } catch (Throwable e) { log(e); }",
            "int a = pay();\nif (ok()) { CHECK; }",
            "int a = pay();\nif (ok()) CHECK;",
            "int a = pay();\nfor (int i = 0; i < 0; i++) { CHECK; }",
            "int a = pay();\nRunnable later = () -> CHECK;",
            "int a = pay();\nRunnable later = () -> { CHECK; };",
        ],
        &[
            "int a = pay();\nCHECK;",
            "int a = pay();\ntry { CHECK; } finally { end(); }",
            "int a = pay();\nRunnable check = () -> CHECK;\ncheck.run();",
            "int a = pay();\nrun(() -> { CHECK; });",
        ],
    );
}

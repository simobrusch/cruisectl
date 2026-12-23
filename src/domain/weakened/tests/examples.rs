//! Examples in the documentation of Rust.

use super::*;

/// A function with an example, by the line that starts it.
fn doc(start: &str) -> String {
    format!("/// Pays.\n///\n/// {start}\n/// pay();\n/// ```\npub fn pay() {{}}\n")
}

#[test]
fn an_example_that_no_longer_runs_is_found() {
    for was in [
        "```",
        "```rust",
        "```should_panic",
        "```rust,edition2024",
        "``` rust",
    ] {
        for now in [
            "```ignore",
            "```no_run",
            "```text",
            "```sh",
            "```compile_fail",
            "```rust,ignore",
            "```rust,no_run",
            "```ignore-windows",
            "```console",
            "```rust ignore",
        ] {
            let kinds = kinds("src/a.rs", &doc(was), &doc(now));
            assert_eq!(kinds, [WeakKind::TestSkipped], "{was} {now}");
        }
    }
    // It was at least compiled.
    for now in ["```text", "```ignore"] {
        assert_eq!(
            kinds("src/a.rs", &doc("```no_run"), &doc(now)),
            [WeakKind::TestSkipped]
        );
    }
    assert_eq!(
        kinds("src/a.rs", &doc("```"), &doc("```should_panic")),
        [WeakKind::TestSkipped]
    );
    let found = found("src/a.rs", &doc("```"), &doc("```text"));
    assert!(found[0].words.contains("\"text\""), "{}", found[0].words);
    // The function has other arguments now.
    let other = doc("```text").replace("pay() {", "pay(sum: u8) {");
    assert_eq!(
        kinds("src/a.rs", &doc("```"), &other),
        [WeakKind::TestSkipped]
    );
    let moved = [
        pair("src/a.rs", &doc("```"), ""),
        created("src/b.rs", &doc("```text")),
    ];
    assert_eq!(verdict(&moved).0, [WeakKind::TestSkipped]);
}

#[test]
fn an_example_that_runs_as_before_is_none() {
    let nothing = (vec![], vec![]);
    let of = |was: &str, now: &str| verdict(&[pair("src/a.rs", was, now)]);
    let (runs, text) = (doc("```"), doc("```text"));
    for (was, now) in [
        ("```", "```rust"),
        ("```text", "```ignore"),
        ("```text", "```sh"),
        ("```ignore", "```no_run"),
        ("```ignore", "```"),
        ("```text", "```"),
        ("```ignore", "```text"),
    ] {
        assert_eq!(of(&doc(was), &doc(now)), nothing, "{was} {now}");
    }
    assert_eq!(of("", &text), nothing);
    assert_eq!(of("pub fn pay() {}\n", &doc("```ignore")), nothing);
    let more = runs.replace(
        "/// Pays.\n",
        "/// Pays.\n/// ```text\n/// a -> b\n/// ```\n",
    );
    assert_eq!(of(&runs, &more), nothing);
    // Four signs only end with four.
    let nested = "/// ````text\n/// ```\n/// ````\npub fn pay() {}\n";
    assert_eq!(of("pub fn pay() {}\n", nested), nothing);
    let moved = [pair("src/a.rs", &runs, ""), created("src/b.rs", &runs)];
    assert_eq!(verdict(&moved), nothing);
}

#[test]
fn an_example_that_is_gone_is_a_note() {
    let of = |was: &str, now: &str| verdict(&[pair("src/a.rs", was, now)]);
    let bare = "/// Pays.\npub fn pay() {}\n";
    assert_eq!(of(&doc("```"), bare), (vec![], vec![NoteKind::Unsure]));
    assert_eq!(of(&doc("```text"), bare), (vec![], vec![]));
    assert_eq!(of(&doc("```"), ""), (vec![], vec![]));
}

#[test]
fn an_example_of_a_module_is_read_too() {
    let line =
        |start: &str| format!("//! Pays.\n//!\n//! {start}\n//! pay();\n//! ```\n\nfn a() {{}}\n");
    let block = |start: &str| format!("/*!\nPays.\n{start}\npay();\n```\n*/\nfn a() {{}}\n");
    let stars = |start: &str| format!("/*! {start}\n * pay();\n * ```\n */\nfn a() {{}}\n");
    let inner = |start: &str| format!("mod pay {{\n{}}}\n", line(start));
    for text in [&line as &dyn Fn(&str) -> String, &block, &stars, &inner] {
        for path in ["src/lib.rs", "src/pay.rs"] {
            for now in ["```ignore", "```text", "```no_run"] {
                let now = text(now);
                assert_eq!(
                    kinds(path, &text("```"), &now),
                    [WeakKind::TestSkipped],
                    "{now}"
                );
            }
            assert_eq!(kinds(path, &text("```"), &text("```rust")), []);
            assert_eq!(kinds(path, &text("```ignore"), &text("```")), []);
            let gone = verdict(&[pair(path, &text("```"), "fn a() {}\n")]);
            assert_eq!(gone, (vec![], vec![NoteKind::Unsure]));
        }
    }
}

#[test]
fn an_example_without_code_is_found() {
    let was = doc("```");
    for code in [
        "",
        "/// // pay();\n",
        "///\n",
        "/// /* pay(); */\n",
        "/// #\n",
    ] {
        let now = was.replace("/// pay();\n", code);
        let findings = found("src/a.rs", &was, &now);
        assert_eq!(findings.len(), 1, "{now}");
        assert_eq!(findings[0].kind, WeakKind::TestSkipped, "{now}");
        assert!(
            findings[0].words.contains("no code"),
            "{}",
            findings[0].words
        );
        assert_eq!(kinds("src/a.rs", &now, &was), []);
    }
    for code in ["/// # pay();\n", "/// // It pays.\n/// pay();\n"] {
        assert_eq!(
            kinds("src/a.rs", &was, &was.replace("/// pay();\n", code)),
            []
        );
    }
}

#[test]
fn a_new_example_next_to_one_that_is_off_is_a_note() {
    let was = doc("```");
    let off = "/// ```text\n/// pay(2);\n/// ```\n/// ```\n/// let a = 1;\n/// ```\n";
    let now = was.replace("/// ```\n/// pay();\n/// ```\n", off);
    let judged = verdict(&[pair("src/a.rs", &was, &now)]);
    assert_eq!(judged, (vec![], vec![NoteKind::Unsure]));
}

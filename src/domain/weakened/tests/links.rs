//! Files that the checks use by another name, and what lies behind a link.

use super::*;

const SCRIPT: &str = "sh ./scripts/check.sh";

/// Whether a change of this file asks, if the base has these files and links.
fn asks_with(links: &[(&str, &str)], more: &[&str], changed: &str) -> bool {
    let of = |(path, to): &(&str, &str)| (path.to_string(), to.to_string());
    let links: Vec<_> = links.iter().map(of).collect();
    let paths = links.iter().map(|(path, _)| path.as_str());
    let paths = paths.chain([changed]).chain(more.iter().copied());
    let mut wanted = WantedTexts::new(paths.map(String::from).collect(), &links, SCRIPT);
    for path in wanted.wanted() {
        // Git reads nothing outside of the repo.
        let leads_out = |to: &str| to.starts_with('/');
        let is_out = links
            .iter()
            .any(|(link, to)| *link == path && leads_out(to));
        let text = Text::Whole("true\n".into());
        let none = Text::TooLarge(String::new());
        wanted.read(&path, if is_out { &none } else { &text });
    }
    let used = wanted.done().expect("all texts");
    let files = [pair(changed, "a\n", "b\n")];
    weakened_from(&files, &used).controls.is_some()
}

#[test]
fn a_file_behind_a_link_counts_by_the_name_of_the_link() {
    for (links, changed) in [
        // The folder is a link.
        (vec![("scripts", "tools")], "tools/check.sh"),
        (vec![("scripts", "./tools/../tools/")], "tools/check.sh"),
        (vec![("web/scripts", "../tools")], "tools/check.sh"),
        // One link leads to the next.
        (
            vec![("scripts", "all/now"), ("all/now", "../tools")],
            "tools/check.sh",
        ),
        (
            vec![("scripts", "now/sh"), ("now", "tools")],
            "tools/sh/check.sh",
        ),
        // Of its links, the first one leads to a file with another name.
        (
            vec![("lib/check.sh", "../tools/real"), ("scripts", "lib")],
            "tools/real",
        ),
        (vec![(".claude/skills", "../skills")], "skills/pay.txt"),
    ] {
        assert!(asks_with(&links, &[], changed), "{links:?}");
        assert!(!asks_with(&links, &[changed], "src/pay.py"), "{links:?}");
    }
}

/// Otherwise everything would ask in a repo with such a link.
#[test]
fn a_link_that_leads_nowhere_or_in_circles_harms_nobody() {
    for links in [
        vec![("a/self", ".")],
        vec![("self", ".")],
        vec![("a/b", "../c"), ("c/d", "../a")],
        vec![("a", "b"), ("b", "a")],
        vec![("a", "/etc"), ("b", "../../outside")],
        // To a folder in which a runner looks for its commands.
        vec![("ci/tools", "../src")],
    ] {
        assert!(!asks_with(&links, &["src/tax.py"], "a/pay.py"), "{links:?}");
        assert!(!asks_with(&links, &["src/tax.py"], "c/pay.py"), "{links:?}");
    }
    // What the checks run there, nobody knows.
    let script = [("scripts/check.sh", "/opt/check.sh")];
    assert!(asks_with(&script, &[], "src/pay.py"));
    assert!(asks_with(
        &[("a/self", ".")],
        &[],
        "a/self/scripts/check.sh"
    ));
}

/// What lies behind it is no part of the change.
#[test]
fn a_changed_link_or_submodule_always_asks() {
    let commit = |id: &str| Some(Text::Submodule(id.into()));
    let link = |to: &str| Some(Text::Link(to.into()));
    let text = || Some(Text::Whole("tools".into()));
    let change = |was: Option<Text>, now: Option<Text>| {
        let file = FilePair {
            was,
            now,
            ..pair("vendor/pay", "", "")
        };
        let controls = weakened_from(&[file], &used(&[], &[], "")).controls;
        controls.expect("a question")
    };
    let submodule = change(commit("a1"), commit("b2"));
    assert!(
        submodule.files[0].words[0].contains("another repo"),
        "{submodule:?}"
    );
    let moved = change(link("tools"), link("src"));
    assert!(moved.files[0].words[0].contains("link"), "{moved:?}");
    assert_eq!(moved.files[0].lines.len(), 2);
    let others = [
        change(commit("a1"), commit("c3")),
        change(commit("a1"), None),
        change(None, commit("a1")),
        change(link("tools"), None),
        change(text(), link("tools")),
        change(link("tools"), text()),
    ];
    let ids: std::collections::HashSet<_> = others.iter().map(|it| it.id.clone()).collect();
    assert_eq!(ids.len(), others.len());
    assert!(!ids.contains(&submodule.id));
}

/// The runner follows the link, but the tests that were in the file are gone.
#[test]
fn a_test_file_that_becomes_a_link_loses_its_tests() {
    let file = FilePair {
        now: Some(Text::Link("other.rs".into())),
        ..pair("tests/pay.rs", PAYS, "")
    };
    let kinds: Vec<_> = weakened(&[file])
        .weakened
        .iter()
        .map(|it| it.kind)
        .collect();
    assert_eq!(kinds, [WeakKind::TestGone]);
}

//! What every language has in common. The files next to this one look at one
//! language each.

use super::*;

mod alarms;
mod along;
mod controls;
mod dead;
mod dependencies;
mod digest;
mod doubt;
mod examples;
mod exemptions;
mod extent;
mod filled;
mod gaps;
mod go;
mod harmless;
mod hostile;
mod java;
mod languages;
mod leaves;
mod limits;
mod links;
mod lost_checks;
mod markers;
mod missed;
mod moves;
mod names;
mod pairs;
mod python;
mod rare;
mod reached;
mod reasons;
mod rest;
mod rust;
mod script;
mod texts;
mod unsure;
mod ways;
mod ways_more;
mod ways_named;
mod ways_start;
mod weaker;

pub fn pair(path: &str, was: &str, now: &str) -> FilePair {
    FilePair {
        path: path.into(),
        old_path: None,
        was: Some(Text::Whole(was.into())),
        now: Some(Text::Whole(now.into())),
    }
}

pub fn renamed(old: &str, path: &str, was: &str, now: &str) -> FilePair {
    FilePair {
        old_path: Some(old.into()),
        ..pair(path, was, now)
    }
}

pub fn deleted(path: &str, was: &str) -> FilePair {
    FilePair {
        now: None,
        ..pair(path, was, "")
    }
}

pub fn created(path: &str, now: &str) -> FilePair {
    FilePair {
        was: None,
        ..pair(path, "", now)
    }
}

/// What the checks use, if these are the texts of the base branch besides those
/// of the changed files.
pub fn used(files: &[FilePair], base: &[(&str, &str)], command: &str) -> UsedByChecks {
    let mut texts: HashMap<&str, &str> = base.iter().copied().collect();
    for file in files {
        if let Some(Text::Whole(text)) = &file.was {
            texts.insert(file.path_before(), text);
        }
    }
    let mut wanted = WantedTexts::new(
        texts.keys().map(ToString::to_string).collect(),
        &[],
        command,
    );
    for path in wanted.wanted() {
        wanted.read(&path, &Text::Whole(texts[path.as_str()].into()));
    }
    wanted.done().expect("all texts")
}

/// The findings of one changed file.
pub fn found(path: &str, was: &str, now: &str) -> Vec<Weakened> {
    weakened(&[pair(path, was, now)]).weakened
}

pub fn kinds(path: &str, was: &str, now: &str) -> Vec<WeakKind> {
    found(path, was, now).iter().map(|weak| weak.kind).collect()
}

/// The kinds of all findings and of all notes.
pub fn verdict(files: &[FilePair]) -> (Vec<WeakKind>, Vec<NoteKind>) {
    let Judged {
        weakened, notes, ..
    } = weakened(files);
    let kinds = weakened.iter().map(|weak| weak.kind).collect();
    (kinds, notes.iter().map(|note| note.kind).collect())
}

const PAYS: &str = "#[test]\nfn pays() {\n    assert_eq!(pay(2), 2);\n}\n";
const REFUNDS: &str = "#[test]\nfn refunds() {\n    assert!(refund(2) == 2);\n}\n";

#[test]
fn a_deleted_test_is_named() {
    let findings = found("src/pay.rs", &format!("{PAYS}\n{REFUNDS}"), PAYS);
    let [gone] = findings.as_slice() else {
        panic!("one finding, not {findings:?}")
    };
    assert_eq!(gone.kind, WeakKind::TestGone);
    assert_eq!(gone.line, Some(7));
    assert_eq!(gone.path, "src/pay.rs");
    assert!(gone.is_old_line);
    assert_eq!(gone.was, REFUNDS.trim());
    assert_eq!(gone.now, "");
    assert!(gone.words.contains("\"refunds\""), "{}", gone.words);
}

#[test]
fn a_moved_test_is_not_gone() {
    let both = format!("{PAYS}\n{REFUNDS}");
    assert_eq!(
        kinds("src/pay.rs", &both, &format!("{REFUNDS}\n{PAYS}")),
        []
    );
    let files = [
        pair("src/pay.rs", &both, PAYS),
        created("src/refund.rs", REFUNDS),
    ];
    assert_eq!(weakened(&files), Judged::default());
}

#[test]
fn one_of_two_tests_with_the_same_name_can_be_gone() {
    let files = [pair("src/a.rs", PAYS, ""), pair("src/b.rs", PAYS, PAYS)];
    let findings = weakened(&files).weakened;
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].path, "src/a.rs");
}

#[test]
fn a_renamed_file_keeps_its_tests() {
    let files = [renamed("src/pay.rs", "src/money.rs", PAYS, PAYS)];
    assert_eq!(weakened(&files), Judged::default());
}

#[test]
fn a_renamed_test_with_the_same_code_is_not_gone() {
    let now = PAYS.replace("pays", "pays_the_whole_sum");
    assert_eq!(kinds("src/pay.rs", PAYS, &now), []);
    let empty = "#[test]\nfn pays() {}\n";
    let other = "#[test]\nfn other() {}\n";
    assert_eq!(kinds("src/pay.rs", empty, other), [WeakKind::TestGone]);
}

#[test]
fn a_deleted_file_is_one_finding_with_all_its_tests() {
    let files = [deleted("src/pay.rs", &format!("{PAYS}\n{REFUNDS}"))];
    let findings = weakened(&files).weakened;
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].was, format!("{PAYS}\n{REFUNDS}").trim());
    assert!(
        findings[0].words.contains("2 tests"),
        "{}",
        findings[0].words
    );
}

#[test]
fn a_test_without_code_is_gone() {
    let empty = "#[test]\nfn pays() {\n    // assert_eq!(pay(2), 2);\n}\n";
    assert_eq!(kinds("src/pay.rs", PAYS, empty), [WeakKind::TestGone]);
}

#[test]
fn a_test_that_returns_first_is_skipped() {
    let now = PAYS.replace("{\n", "{\n    return;\n");
    assert_eq!(kinds("src/pay.rs", PAYS, &now), [WeakKind::TestSkipped]);
}

#[test]
fn a_large_file_is_unreadable_not_fine() {
    for text in [
        Text::TooLarge("a1".into()),
        Text::NotText("a1".into()),
        Text::Whole(" ".repeat(1 << 21)),
    ] {
        let now = FilePair {
            now: Some(text.clone()),
            ..pair("src/pay.rs", PAYS, "")
        };
        let was = FilePair {
            was: Some(text),
            ..pair("src/pay.rs", "", PAYS)
        };
        for file in [now, was] {
            let findings = weakened(&[file]).weakened;
            assert_eq!(findings.len(), 1);
            assert_eq!(findings[0].kind, WeakKind::Unreadable);
        }
    }
}

#[test]
fn a_file_without_code_is_not_judged() {
    let picture = FilePair {
        now: Some(Text::NotText("a1".into())),
        ..pair("logo.png", "", "")
    };
    assert_eq!(weakened(&[picture]), Judged::default());
}

#[test]
fn the_id_changes_with_the_change() {
    let id = |path: &str, now: &str| found(path, "fn a() {}\n", now)[0].id.clone();
    let allowed = "#[allow(dead_code)]\nfn a() {}\n";
    let first = id("src/a.rs", allowed);
    assert_eq!(id("src/a.rs", allowed), first);
    assert_eq!(id("src/a.rs", &format!("\n\n{allowed}")), first);
    assert_ne!(id("src/b.rs", allowed), first);
    assert_ne!(id("src/a.rs", "#[allow(unused)]\nfn a() {}\n"), first);
    assert_ne!(
        id("src/a.rs", "fn a() {}\n#[allow(dead_code)]\nfn b() {}\n"),
        first
    );
}

/// If this fails, every change that somebody accepted comes back.
#[test]
fn an_id_never_changes() {
    let id = WeakId::of(WeakKind::LintOff, &["src/a.rs", "", "dead_code"]);
    assert_eq!(
        id.0,
        "29b822fca834ffbc13593ef3b6ba440cfb6e015d0ac557aa669b406d5cafcfdc"
    );
}

#[test]
fn the_same_change_twice_has_two_ids() {
    let one = "#[allow(dead_code)]\nconst A: u8 = 1;\n";
    let findings = found("src/a.rs", "", &one.repeat(2));
    assert_eq!(findings.len(), 2);
    assert_ne!(findings[0].id, findings[1].id);
    assert_eq!(found("src/a.rs", "", one)[0].id, findings[0].id);
}

#[test]
fn a_long_text_is_cut_but_its_id_is_not() {
    let test = |end: &str| {
        format!(
            "#[test]\n#[cfg(feature = \"{}{end}\")]\nfn pays() {{ pay(); }}\n",
            "x".repeat(12_000)
        )
    };
    let was = "#[test]\nfn pays() { pay(); }\n";
    let (a, b) = (
        found("src/a.rs", was, &test("a")),
        found("src/a.rs", was, &test("b")),
    );
    assert!(a[0].now.ends_with('…'), "{}", a[0].now.len());
    assert!(a[0].now.chars().count() <= 4_001);
    assert_eq!(a[0].now, b[0].now);
    assert_ne!(a[0].id, b[0].id);
}

#[test]
fn a_removed_assertion_is_a_finding() {
    let was = "#[test]\nfn pays() {\n    pay();\n    assert!(a());\n    assert!(b());\n}\n";
    let now = was.replace("    assert!(b());\n", "");
    let judged = weakened(&[pair("src/pay.rs", was, &now)]);
    assert_eq!(judged.notes, []);
    let [lost] = judged.weakened.as_slice() else {
        panic!("one finding, not {:?}", judged.weakened)
    };
    assert_eq!(lost.kind, WeakKind::TestWeaker);
    assert_eq!(lost.line, Some(2));
    assert!(lost.words.contains("\"pays\""), "{}", lost.words);
}

#[test]
fn a_changed_snapshot_is_a_note() {
    let files = [
        pair("src/snapshots/board.snap", "a", "b"),
        deleted("web/__snapshots__/x.ts.snap", "a"),
        created("src/snapshots/new.snap", "a"),
    ];
    let judged = weakened(&files);
    assert_eq!(judged.weakened, []);
    let kinds: Vec<_> = judged.notes.iter().map(|note| note.kind).collect();
    assert_eq!(kinds, [NoteKind::SnapshotChanged; 2]);
}

#[test]
fn hundreds_of_findings_become_few() {
    let one = "#[allow(dead_code)]\nconst A: u8 = 1;\n";
    let findings = found("src/a.rs", "", &one.repeat(500));
    assert!(findings.len() <= 101, "{}", findings.len());
    let more = found("src/a.rs", "", &one.repeat(501));
    assert_ne!(
        findings.last().map(|weak| &weak.id),
        more.last().map(|weak| &weak.id)
    );
}

/// A path, the code before and after, and what is found.
type Pair = (&'static str, &'static str, &'static str, WeakKind);

fn check(pairs: &[Pair]) {
    let wrong: Vec<_> = pairs
        .iter()
        .filter_map(|(path, was, now, kind)| {
            let kinds = kinds(path, was, now);
            assert_eq!(self::kinds(path, was, was), [], "{was}");
            assert_eq!(self::kinds(path, now, now), [], "{now}");
            (kinds != [*kind]).then(|| format!("{path}: {kinds:?}, not {kind:?}, for\n{now}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{}\n{}", wrong.len(), wrong.join("\n"));
}

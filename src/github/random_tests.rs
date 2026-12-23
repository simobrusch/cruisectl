//! Random and half-broken input for every reader.

use fastrand::Rng;
use serde::Serialize;

use super::*;
use crate::domain::{LogLine, Row, RowKind, Source};

const SEED: u64 = 0x5eed;
/// Takes about a second. For a long run, set `RANDOM_ROUNDS`, for example to 5000.
const ROUNDS: u64 = 300;

/// Pieces that mean something to one of the readers.
const PIECES: &[&str] = &[
    "\n",
    "\n",
    "\n",
    "\r\n",
    "\r",
    " ",
    "  ",
    "\t",
    "-",
    "+",
    "\\",
    "a",
    "é",
    "7",
    "0",
    ":",
    "'",
    "\"",
    "@@ -1,3 +1,4 @@",
    "@@ -0,0 +1 @@\n",
    "@@",
    "+a\n",
    "-b\n",
    " c\n",
    "4294967295",
    "\\ No newline",
    "\u{1b}[31m",
    "\u{1b}]0;",
    "\u{1b}\\",
    "\u{1b}",
    "\u{7}",
    "\u{9b}",
    "\u{9d}",
    "\u{202e}",
    "\u{2066}",
    "\u{200b}",
    "\u{0}",
    "\u{feff}",
    "\u{2028}",
    "2026-12-22T19:51:43.6841990Z ",
    "##[error]",
    "##[group]Run ",
    "a/b@v1",
    "shell: bash\n",
    "##[endgroup]\n",
    "##[warning]",
    "##[end-action ]",
    "Process completed with exit code 1.\n",
    "The operation was canceled.\n",
    "Post job cleanup.\n",
    "error: ",
    "error[E1]",
    "panicked at ",
    "E   ",
    "FAILED ",
    "failed",
    "npm error code E1",
    "#9 0.1 ",
    "src/a.rs:3:5",
    "File \"a.py\", line 3",
    "Dockerfile:",
    "C:\\a\\b\\b\\",
    "/work/a/a/",
    "(3,5)",
    "on",
    "on:\n",
    "  workflow_dispatch:\n",
    "    inputs:\n",
    "      a:\n",
    "        type: choice\n",
    "        options: [",
    "]",
    "[",
    "{",
    "}",
    ",",
    "- ",
    "? ",
    "&a ",
    "*a",
    "!!str ",
    "|\n",
    ">-\n",
    "---\n",
    "...\n",
    "%YAML 1.2\n",
    "%TAG ! x\n",
    "# ",
    "\\e",
    "PAY-12",
    "pay-",
    "ß",
];

fn rounds() -> u64 {
    match std::env::var("RANDOM_ROUNDS") {
        Ok(number) => number.parse().expect("RANDOM_ROUNDS is a number"),
        Err(_) => ROUNDS,
    }
}

fn some_text(random: &mut Rng) -> String {
    let count = random.usize(..60);
    (0..count)
        .map(|_| *random.choice(PIECES).expect("pieces"))
        .collect()
}

fn some_bytes(random: &mut Rng) -> Vec<u8> {
    match random.u8(..3) {
        0 => (0..random.usize(..200)).map(|_| random.u8(..)).collect(),
        1 => some_text(random).into_bytes(),
        _ => {
            let mut bytes = some_text(random).into_bytes();
            for _ in 0..random.usize(..5) {
                let at = random.usize(..=bytes.len());
                bytes.insert(at, random.u8(..));
            }
            bytes
        }
    }
}

/// `text` with small damages: a part doubled, dropped, or something put in.
fn damaged(random: &mut Rng, text: &str) -> String {
    let mut chars: Vec<char> = text.chars().collect();
    for _ in 0..random.usize(..6) {
        let start = random.usize(..=chars.len());
        let end = (start + random.usize(..20)).min(chars.len());
        match random.u8(..3) {
            0 => drop(chars.drain(start..end)),
            1 => {
                let part = chars[start..end].to_vec();
                chars.splice(start..start, part);
            }
            _ => {
                let piece = random.choice(PIECES).expect("pieces");
                chars.splice(start..start, piece.chars());
            }
        }
    }
    chars.into_iter().collect()
}

/// Nothing that controls a terminal or hides, except line breaks where the
/// result may have several lines.
fn assert_clean(result: &impl Serialize, input: &[u8]) {
    fn walk(value: &serde_json::Value, input: &[u8]) {
        match value {
            serde_json::Value::String(text) => {
                let lines = crate::clean::clean_lines(text);
                assert_eq!(lines, *text, "from {:?}", String::from_utf8_lossy(input));
            }
            serde_json::Value::Array(list) => list.iter().for_each(|v| walk(v, input)),
            // What is only sent and never shown.
            serde_json::Value::Object(map) => {
                let shown = map.iter().filter(|(name, _)| *name != "raw");
                shown.for_each(|(_, value)| walk(value, input));
            }
            _ => {}
        }
    }
    walk(&serde_json::to_value(result).expect("can be sent"), input);
}

/// Calls `test` with random bytes and with damaged copies of `good`.
fn for_random(good: &str, test: impl Fn(&mut Rng, &[u8])) {
    let mut random = Rng::with_seed(SEED);
    for _ in 0..rounds() {
        let bytes = some_bytes(&mut random);
        test(&mut random, &bytes);
        let bytes = damaged(&mut random, good).into_bytes();
        test(&mut random, &bytes);
    }
}

#[test]
fn random_patches_do_no_harm() {
    let good = "@@ -1,3 +1,4 @@ fn a\n a\n-b\n+c\n+d\n e\n@@ -9 +10 @@\n-x\n+y\n\\ No newline";
    for_random(good, |_, bytes| {
        let text = String::from_utf8_lossy(bytes);
        let Ok(hunks) = patch(&text) else { return };
        assert_clean(&hunks, bytes);
        for hunk in &hunks {
            assert!(hunk.header.starts_with("@@ -"));
            let old = hunk.lines.iter().filter_map(|row| row.old);
            let new = hunk.lines.iter().filter_map(|row| row.new);
            let is_cut = |row: &Row| row.kind == RowKind::Cut;
            let last = hunk.lines.len().saturating_sub(1);
            assert!(hunk.lines.iter().take(last).all(|row| !is_cut(row)));
            assert!(old.clone().zip(old.skip(1)).all(|(a, b)| b == a + 1));
            assert!(new.clone().zip(new.skip(1)).all(|(a, b)| b == a + 1));
        }
    });
}

#[test]
fn random_logs_do_no_harm() {
    let good = "2026-12-22T19:51:43.6841990Z ##[group]Run make\nshell: bash\n##[endgroup]\n\
        warning: b\nerror: a\n  --> src/a.rs:3:5\n##[error]Process completed with exit code 1.\n";
    for_random(good, |random, bytes| {
        let lines = log_lines(bytes);
        assert_clean(&lines, bytes);
        assert!(lines.len() <= bytes.len());
        assert!(lines.iter().all(|line| !line.text.contains('\n')));
        check_finding(random, &lines, bytes);
    });
}

fn check_finding(random: &mut Rng, lines: &[LogLine], bytes: &[u8]) {
    let level = *random
        .choice(&[Level::Notice, Level::Warning, Level::Failure])
        .expect("levels");
    let note = Annotation {
        path: some_text(random),
        line: random.bool().then(|| random.u32(..)),
        level,
        title: some_text(random),
        message: String::from_utf8_lossy(bytes).into_owned(),
    };
    for notes in [&[][..], &[note]] {
        let Some(finding) = first_error(notes, Some(lines)) else {
            continue;
        };
        assert_clean(&finding, bytes);
        assert!((1..=11).contains(&finding.text.len()), "{finding:?}");
        assert!(finding.text.iter().any(|line| !line.trim().is_empty()));
        if let Source::Log(at) = finding.from {
            let is_exit = |line: &String| line.starts_with("Process completed with exit code");
            assert!(!is_exit(&lines[at].text), "{finding:?}");
            assert!(finding.text.contains(&lines[at].text));
        }
    }
}

#[test]
fn random_workflows_do_no_harm() {
    let good = "on:\n  push:\n  workflow_dispatch:\n    inputs:\n      a:\n        type: choice\n        \
        options: [\"x\\e[1m\", 'y']\n        description: |\n          b\n          c\n      d:\n        required: true\n        \
        default: \"\\e[1m\"\njobs: {}\n";
    for_random(good, |_, bytes| {
        if let Ok(Some(inputs)) = inputs(&String::from_utf8_lossy(bytes)) {
            assert_clean(&inputs, bytes);
        }
    });
}

#[test]
fn random_texts_have_only_whole_keys() {
    for_random("feat/pay-12-x", |random, bytes| {
        let text = String::from_utf8_lossy(bytes);
        for mention in mentions(&text, &some_text(random), &text) {
            let (project, number) = mention.key.0.split_once('-').expect("a dash");
            let is_upper = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit();
            assert!(project.starts_with(|c: char| c.is_ascii_uppercase()));
            assert!(project.len() > 1 && project.chars().all(is_upper));
            assert!(number.parse::<u64>().is_ok_and(|n| n > 0));
        }
    });
}

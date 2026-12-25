use super::*;
use crate::domain::{Row, RowKind};

/// The rows as `kind old new text`, with `.` for no number.
fn shown(rows: &[Row]) -> Vec<String> {
    let number = |n: Option<u32>| n.map_or(".".to_string(), |n| n.to_string());
    rows.iter()
        .map(|row| {
            let kind = match row.kind {
                RowKind::Same => ' ',
                RowKind::Added => '+',
                RowKind::Removed => '-',
                RowKind::NoNewline => '\\',
                RowKind::Cut => '!',
            };
            let (old, new) = (number(row.old), number(row.new));
            format!("{kind} {old} {new} {}", row.text)
        })
        .collect()
}

#[test]
fn line_numbers_follow_both_sides() {
    let text = "@@ -10,4 +10,5 @@ fn total() {\n a\n-b\n+c\n+d\n e\n f\n@@ -30 +31,2 @@\n g\n+h";
    let hunks = patch(text).expect("a good patch");

    assert_eq!(hunks.len(), 2);
    assert_eq!(hunks[0].header, "@@ -10,4 +10,5 @@ fn total() {");
    assert_eq!(
        shown(&hunks[0].lines),
        [
            "  10 10 a",
            "- 11 . b",
            "+ . 11 c",
            "+ . 12 d",
            "  12 13 e",
            "  13 14 f"
        ]
    );
    assert_eq!(shown(&hunks[1].lines), ["  30 31 g", "+ . 32 h"]);
}

#[test]
fn new_and_deleted_files_have_one_side() {
    let new = patch("@@ -0,0 +1,2 @@\n+a\n+b\n").expect("a new file");
    assert_eq!(shown(&new[0].lines), ["+ . 1 a", "+ . 2 b"]);
    let deleted = patch("@@ -1 +0,0 @@\n-a").expect("a deleted file");
    assert_eq!(shown(&deleted[0].lines), ["- 1 . a"]);
    assert_eq!(patch(""), Ok(Vec::new()));
}

#[test]
fn a_missing_line_break_is_a_row_of_its_own() {
    let text = "@@ -1 +1 @@\n-a\n\\ No newline at end of file\n+b\n\\ No newline at end of file";
    assert_eq!(
        shown(&patch(text).expect("a good patch")[0].lines),
        [
            "- 1 . a",
            "\\ . . No newline at end of file",
            "+ . 1 b",
            "\\ . . No newline at end of file",
        ]
    );
}

#[test]
fn lines_that_look_like_headers_are_text() {
    let text = "@@ -1,3 +1,2 @@\n--- a/x\n+++ b/x\n \n-@@ -1 +1 @@";
    assert_eq!(
        shown(&patch(text).expect("a good patch")[0].lines),
        [
            "- 1 . -- a/x",
            "+ . 1 ++ b/x",
            "  2 2 ",
            "- 3 . @@ -1 +1 @@"
        ]
    );
}

#[test]
fn an_empty_line_counts_as_kept() {
    let hunks = patch("@@ -1,3 +1,3 @@\n a\n\n b").expect("a good patch");
    assert_eq!(shown(&hunks[0].lines), ["  1 1 a", "  2 2 ", "  3 3 b"]);
}

#[test]
fn a_broken_patch_is_an_error_not_a_crash() {
    use BadPatch::*;
    for (text, error) in [
        ("hello", NoHeader(1)),
        ("\n", NoHeader(1)),
        ("diff --git a/x b/x\n@@ -1 +1 @@\n-a\n+b", NoHeader(1)),
        ("@@ -1 +1", NoHeader(1)),
        ("@@ -1 +1@@\n-a\n+b", NoHeader(1)),
        ("@@ -+1 +1 @@\n-a\n+b", NoHeader(1)),
        ("@@ -1, +1 @@\n-a\n+b", NoHeader(1)),
        ("@@ -a +1 @@\n-a\n+b", NoHeader(1)),
        ("@@@ -1 -1 +1 @@@\n--a\n++b", NoHeader(1)),
        ("@@ -99999999999 +1 @@\n-a\n+b", NoHeader(1)),
        ("@@ -4294967295,2 +1 @@\n-a\n-b\n+b", NoHeader(1)),
        ("@@ -1 +1 @@\n-a\n+b\n c", NoHeader(4)),
        ("@@ -1 +1 @@\n-a\n-b\n+c", TooMany(3)),
        ("@@ -1 +1 @@\n+a\n+b", TooMany(3)),
        ("@@ -1,2 +1 @@\n-a\n c\n d", NoHeader(4)),
        ("@@ -1 +1 @@\n?a", UnknownRow(2)),
        ("@@ -1 +1 @@\né", UnknownRow(2)),
    ] {
        assert_eq!(patch(text), Err(error), "{text:?}");
    }
}

#[test]
fn no_code_or_hidden_mark_is_left_in_a_patch() {
    let text = "@@ -1 +1 @@ \u{1b}[2Jfn\u{202e}\n-\u{1b}[31ma\u{200b}\r\n+\tif \u{2066}b\u{7}";
    let hunks = patch(text).expect("a good patch");
    assert_eq!(hunks[0].header, "@@ -1 +1 @@ fn");
    assert_eq!(shown(&hunks[0].lines), ["- 1 . a", "+ . 1 \tif b"]);
}

#[test]
fn a_huge_patch_is_cut_and_says_so() {
    let count = MAX_ROWS + 5;
    let text = format!("@@ -0,0 +1,{count} @@\n{}", "+a\n".repeat(count));
    let hunks = patch(&text).expect("a good patch");
    assert_eq!(hunks[0].lines.len(), MAX_ROWS);
    let last = hunks[0].lines.last().expect("rows");
    assert_eq!(last.kind, RowKind::Cut);
    assert!(last.text.contains("left out"), "{}", last.text);

    // Parts without rows count too.
    let many = patch(&"@@ -0,0 +0,0 @@\n".repeat(count)).expect("a good patch");
    assert_eq!(many.len(), MAX_ROWS);
    let last = many.last().and_then(|hunk| hunk.lines.last());
    assert_eq!(last.map(|row| row.kind), Some(RowKind::Cut));

    let long = patch(&format!("@@ -0,0 +1 @@\n+{}", "x".repeat(50_000))).expect("a good patch");
    let text = &long[0].lines[0].text;
    assert!(text.len() < 5_000 && text.ends_with("[cut]"));
}

/// Somebody copies them, and a Makefile without its tabs doesn't work.
#[test]
fn code_keeps_its_tabs() {
    let hunks = patch("@@ -0,0 +1 @@\n+\tgo run\t./...").expect("a good patch");
    assert_eq!(hunks[0].lines[0].text, "\tgo run\t./...");
}

#[test]
fn a_row_knows_what_of_it_is_code() {
    let code = |line: &str| {
        let hunks = patch(&format!("@@ -0,0 +1 @@\n+{line}")).expect("a good patch");
        let (code, is_cut) = hunks[0].lines[0].code();
        (code.to_string(), is_cut)
    };
    let most = "x".repeat(4_000);
    assert_eq!(code(&most), (most.clone(), false));
    assert_eq!(code(&format!("{most}y")), (most.clone(), true));
    // Codes that nobody sees don't count, however long they are.
    let title = format!("\u{1b}]{}\u{7}", "t".repeat(70_000));
    assert_eq!(code(&format!("a{title}b")), ("ab".into(), false));
    // This one says it itself.
    assert_eq!(code("a [cut]"), ("a [cut]".into(), false));
}

#[test]
fn a_patch_that_just_fits_is_whole() {
    // The header counts as one.
    let count = MAX_ROWS - 1;
    let text = format!("@@ -0,0 +1,{count} @@\n{}", "+a\n".repeat(count));
    let hunks = patch(&text).expect("a good patch");
    assert_eq!(hunks[0].lines.len(), count);
    assert!(hunks[0].lines.iter().all(|row| row.kind == RowKind::Added));
}

#[test]
fn a_patch_that_ends_early_keeps_what_is_there() {
    for (text, rows) in [
        ("@@ -1,2 +1,2 @@\n a", &["  1 1 a"][..]),
        ("@@ -1 +1 @@", &[]),
        ("@@ -1,4294967294 +1 @@\n-a", &["- 1 . a"]),
    ] {
        let hunks = patch(text).expect("a patch");
        let (last, before) = hunks[0].lines.split_last().expect("rows");
        assert_eq!(shown(before), rows, "{text}");
        assert_eq!((last.kind, last.old, last.new), (RowKind::Cut, None, None));
        assert!(last.text.contains("missing"));
    }
}

#[test]
fn many_codes_in_a_patch_take_no_long_time() {
    let start = std::time::Instant::now();
    let line = format!("+{}\n", "\u{1b}]\u{7}".repeat(20_000));
    let hunks = patch(&format!("@@ -0,0 +1,100 @@\n{}", line.repeat(100))).expect("a patch");
    assert_eq!(hunks[0].lines.len(), 100);
    assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
}

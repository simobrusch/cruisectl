//! The functions of Go that are no plain test.

use super::scan::{Comment, Scan, start_of};

/// The code of each `func BenchmarkPay(b *testing.B)`.
pub(super) fn benchmarks(scan: &Scan) -> Vec<(usize, usize)> {
    let is_named = |name: &str| {
        let rest = name.strip_prefix("Benchmark");
        rest.is_some_and(|rest| !rest.starts_with(char::is_lowercase))
    };
    (0..scan.tokens.len())
        .filter(|&i| scan.code(i) == "func" && scan.outer(i).is_none())
        .filter(|&i| is_named(scan.code(i + 1)))
        .filter(|&i| {
            let head = [2, 4, 5, 6, 7, 8, 9].map(|next| scan.code(i + next));
            head == ["(", "*", "testing", ".", "B", ")", "{"]
        })
        .map(|i| scan.inside(i + 9))
        .collect()
}

/// Go only builds an example without `// Output:`, and does not run it. Only
/// the last comment counts, together with those right above it.
pub(super) fn has_no_output(scan: &Scan, body: Option<(usize, usize)>) -> bool {
    let Some((from, to)) = body else {
        return true;
    };
    let first = scan.comments.partition_point(|it| it.next < from);
    let end = scan.comments.partition_point(|it| it.next <= to);
    let inside = &scan.comments[first..end];
    let follows = |pair: &&[Comment]| {
        let between = &scan.source[pair[0].end..pair[1].start];
        let is_close = between.trim().is_empty() && between.matches('\n').count() <= 1;
        is_close && !scan.is_behind_code(&pair[0])
    };
    let above = inside.windows(2).rev().take_while(follows).count();
    let Some(comment) = inside.len().checked_sub(above + 1).map(|at| inside[at]) else {
        return true;
    };
    let frame = |c: char| c.is_whitespace() || matches!(c, '/' | '*');
    let text = scan.source[comment.start..comment.end].trim_start_matches(frame);
    let text = start_of(text, 40).to_ascii_lowercase();
    !["output:", "unordered output:"]
        .iter()
        .any(|start| text.starts_with(start))
}

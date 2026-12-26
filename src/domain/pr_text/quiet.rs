//! Keeps foreign text from doing something on GitHub.

use crate::domain::closes_nothing;

/// GitHub starts no checks for a commit that has one of these in its message. A merge can
/// make the title and the description such a message.
const SKIPS: [&str; 5] = [
    "[skip ci]",
    "[ci skip]",
    "[no ci]",
    "[skip actions]",
    "[actions skip]",
];
/// What comes after these is taken by release-please for the message of another commit,
/// wherever they stand. So it could make a new major version.
const COMMITS: [&str; 2] = ["COMMIT_OVERRIDE", "NESTED_COMMIT"];
/// The sign before a name, as HTML can write it too.
const AT_NAMES: [&str; 2] = ["&commat;", "&COMMAT;"];

/// The same text, but it closes no issue, skips no checks and stands for no other commit.
pub(super) fn quiet(text: &str) -> String {
    let small = text.to_ascii_lowercase();
    let mut safe = String::with_capacity(text.len());
    let mut done = 0;
    for (at, _) in small.match_indices('[') {
        let skip = SKIPS.iter().find(|skip| small[at..].starts_with(**skip));
        if let Some(skip) = skip {
            let end = at + skip.len();
            let words = &text[at + 1..end - 1];
            safe.extend([&text[done..at], "(", words, ")"]);
            done = end;
        }
    }
    safe += &text[done..];
    for commit in COMMITS {
        safe = safe.replace(&format!("BEGIN_{commit}"), &format!("BEGIN_ {commit}"));
    }
    closes_nothing(&safe)
}

/// Puts a space between `@` and a name. Only what `is_shown` says of a place in the text
/// can call somebody, such as nothing that is in code.
pub(super) fn calls_nobody(text: &str, is_shown: impl Fn(usize) -> bool) -> String {
    let mut safe = String::with_capacity(text.len());
    let mut done = 0;
    for (at, _) in text.match_indices(['@', '&']) {
        let Some(sign) = at_sign(&text[at..]) else {
            continue;
        };
        let end = at + sign;
        let before = &text[..at];
        let is_name = text[end..].starts_with(|c: char| c.is_alphanumeric() || "&\\".contains(c));
        // GitHub takes letters such as `é` for the end of a word.
        let is_apart = !before.ends_with(|c: char| c.is_ascii_alphanumeric());
        if is_name && is_apart && is_shown(at) && !is_in_address(before) {
            safe += &text[done..end];
            safe.push(' ');
            done = end;
        }
    }
    safe + &text[done..]
}

/// How long the `@` at the start is, if there is one.
fn at_sign(text: &str) -> Option<usize> {
    if text.starts_with('@') {
        return Some(1);
    }
    if let Some(name) = AT_NAMES.iter().find(|name| text.starts_with(**name)) {
        return Some(name.len());
    }
    let digits = text.strip_prefix("&#")?;
    let (digits, _) = digits.split_once(';')?;
    let number = match digits.strip_prefix(['x', 'X']) {
        Some(digits) => u32::from_str_radix(digits, 16),
        None => digits.parse(),
    };
    (number == Ok(u32::from('@'))).then_some("&#;".len() + digits.len())
}

/// Whether the text ends within an address, as before the name in
/// `https://blog.example/@anna`.
fn is_in_address(text: &str) -> bool {
    let is_end = |c: char| c.is_whitespace() || ")]>\"'".contains(c);
    let word = text.rsplit(is_end).next();
    text.ends_with('/') && word.is_some_and(|word| word.contains("://"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_word_skips_the_checks() {
        for (text, expected) in [
            ("Pay by card [skip ci]", "Pay by card (skip ci)"),
            ("[CI Skip] and [no ci]", "(CI Skip) and (no ci)"),
            (
                "[skip actions][actions skip]",
                "(skip actions)(actions skip)",
            ),
            ("[skip] ci, [x]", "[skip] ci, [x]"),
            ("[[skip ci]]", "[(skip ci)]"),
            ("İ [skip ci]", "İ (skip ci)"),
        ] {
            assert_eq!(quiet(text), expected);
        }
    }

    #[test]
    fn no_number_closes_an_issue() {
        assert_eq!(quiet("Fixes #12"), "Fixes # 12");
    }

    /// A tool for releases reads another message there, also in code.
    #[test]
    fn no_text_stands_for_another_commit() {
        for (text, expected) in [
            (
                "```\nBEGIN_COMMIT_OVERRIDE\nfeat!: a\nEND_COMMIT_OVERRIDE\n```",
                "```\nBEGIN_ COMMIT_OVERRIDE\nfeat!: a\nEND_COMMIT_OVERRIDE\n```",
            ),
            ("aBEGIN_NESTED_COMMITb", "aBEGIN_ NESTED_COMMITb"),
        ] {
            assert_eq!(quiet(text), expected);
        }
    }

    #[test]
    fn an_at_sign_notifies_nobody() {
        for (text, expected) in [
            ("@anna", "@ anna"),
            (
                "Ask @anna, (@shop/pay) or @9lives",
                "Ask @ anna, (@ shop/pay) or @ 9lives",
            ),
            (
                "&#64;anna &#x40;anna &#0064;anna &COMMAT;anna",
                "&#64; anna &#x40; anna &#0064; anna &COMMAT; anna",
            ),
            ("&commat;anna", "&commat; anna"),
            ("@&#97;nna", "@ &#97;nna"),
            (r"@\anna", r"@ \anna"),
            ("x/@anna", "x/@ anna"),
            // For GitHub, only signs of ASCII belong to a word.
            ("é@anna", "é@ anna"),
            ("<https://a.example>/@anna", "<https://a.example>/@ anna"),
            ("(https://a.example)/@anna", "(https://a.example)/@ anna"),
            ("[https://a.example]/@anna", "[https://a.example]/@ anna"),
            (
                "\"https://a.example\"/@anna",
                "\"https://a.example\"/@ anna",
            ),
            ("'https://a.example'/@anna", "'https://a.example'/@ anna"),
            // The name comes after the address, so no other rule finds it.
            ("https://a.example/x,@anna", "https://a.example/x,@ anna"),
        ] {
            assert_eq!(calls_nobody(text, |_| true), expected);
        }
        for text in [
            "alex@shop.example",
            "https://blog.example/@anna/1",
            "at @ night",
            "a@",
            "https://blog.example/a,/@anna",
            "5 &#640;x",
        ] {
            assert_eq!(calls_nobody(text, |_| true), text);
        }
        assert_eq!(calls_nobody("@anna @lena", |at| at > 0), "@anna @ lena");
    }
}

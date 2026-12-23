//! Characters that make code look like other code.

/// Characters in code that nobody sees, or that change the order of what is
/// shown. Some compilers skip them, so a marker with one in it still works.
pub(super) fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{ad}'
                | '\u{61c}'
                | '\u{115f}'
                | '\u{1160}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{3164}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff0}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e0fff}'
        )
}

/// Letters that Python reads as plain ones, such as the wide `ｓ`. A marker
/// written with them works, but no search finds it.
pub(super) fn is_other_letter(c: char) -> bool {
    matches!(
        c,
        'ª'
            | 'º'
            | '\u{17f}'
            | '\u{2b0}'..='\u{2b8}'
            | '\u{2e0}'..='\u{2e4}'
            | '\u{1d2c}'..='\u{1d6a}'
            | '\u{1d78}'
            | '\u{1d9b}'..='\u{1dbf}'
            | '\u{1e9b}'
            | '\u{2070}'..='\u{209c}'
            | '\u{2100}'..='\u{218b}'
            | '\u{2c7c}'
            | '\u{2c7d}'
            | '\u{a7f2}'..='\u{a7f4}'
            | '\u{fb00}'..='\u{fb06}'
            | '\u{fe33}'
            | '\u{fe34}'
            | '\u{fe4d}'..='\u{fe4f}'
            | '\u{ff10}'..='\u{ff5a}'
            | '\u{1d400}'..='\u{1d7ff}'
    )
}

/// Java turns `\u0022` into a quote before it looks for strings and comments,
/// so such a number can end one where no reader expects it.
pub(super) fn is_syntax_in_disguise(text: &str) -> bool {
    let mut rest = text;
    while let Some(at) = rest.find('\\') {
        let after = &rest[at + 1..];
        let digits = after.trim_start_matches('u');
        if digits.len() == after.len() {
            // Two backslashes are one character, not the start of a number.
            rest = after.strip_prefix('\\').unwrap_or(after);
            continue;
        }
        let code = digits
            .get(..4)
            .and_then(|code| u32::from_str_radix(code, 16).ok());
        if matches!(code, Some(0x0a | 0x0d | 0x22 | 0x27 | 0x2a | 0x2f | 0x5c)) {
            return true;
        }
        rest = digits;
    }
    false
}

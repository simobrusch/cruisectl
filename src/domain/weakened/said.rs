//! What a string in the code says when it runs.

use super::scan::Tongue;

/// Without its quotes, and with the characters that `\n` or `\u00e9` stand for. A
/// template of JavaScript with code in it is several texts, and each is read alone.
pub(super) fn said(text: &str, tongue: Tongue) -> String {
    let quote = text.chars().next().unwrap_or_default();
    let whole = text
        .strip_prefix(quote)
        .and_then(|it| it.strip_suffix(quote));
    let whole = whole.filter(|_| quote.is_ascii_punctuation());
    let inner = whole.unwrap_or_else(|| {
        let text = text.strip_prefix('`').unwrap_or(text);
        text.strip_suffix(['`', '$']).unwrap_or(text)
    });
    if quote == '`' && tongue == Tongue::Go {
        inner.into()
    } else {
        unescaped(inner)
    }
}

/// The same for any part of some code.
pub(super) fn unescaped(text: &str) -> String {
    if !text.contains('\\') {
        return text.into();
    }
    // JavaScript writes some characters as two numbers of this kind.
    let mut units: Vec<u16> = Vec::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('\\') {
        units.extend(before.encode_utf16());
        rest = escaped(after, &mut units);
    }
    units.extend(rest.encode_utf16());
    String::from_utf16_lossy(&units)
}

/// Adds what the characters behind a `\` stand for, and gives what follows them.
fn escaped<'a>(text: &'a str, units: &mut Vec<u16>) -> &'a str {
    let Some(kind) = text.chars().next() else {
        return text;
    };
    let rest = &text[kind.len_utf8()..];
    let in_braces = rest.strip_prefix('{').and_then(|it| it.split_once('}'));
    let number = match (kind, in_braces) {
        ('u', Some(number)) => Some(number),
        ('x', _) => rest.split_at_checked(2),
        ('u', _) => rest.split_at_checked(4),
        ('U', _) => rest.split_at_checked(8),
        _ => None,
    };
    let number = number.and_then(|(digits, rest)| {
        let number = u32::from_str_radix(digits, 16).ok()?;
        Some((number, rest))
    });
    // `\166` is an octal number.
    let is_octal = |c: char| ('0'..='7').contains(&c);
    let length = text.chars().take(3).take_while(|c| is_octal(*c)).count();
    let (digits, behind) = text.split_at(length);
    let octal = u32::from_str_radix(digits, 8).ok().map(|it| (it, behind));
    let number = number.or(octal);
    if let Some((number, rest)) = number {
        match (u16::try_from(number), char::from_u32(number)) {
            (Ok(unit), _) => units.push(unit),
            (_, Some(c)) => units.extend(c.encode_utf16(&mut [0; 2]).iter()),
            _ => {}
        }
        return rest;
    }
    let c = match kind {
        'n' => '\n',
        't' => '\t',
        'r' => '\r',
        'b' => '\u{8}',
        'f' => '\u{c}',
        'v' => '\u{b}',
        // The text goes on in the next line.
        '\n' => return rest,
        '\r' => return rest.strip_prefix('\n').unwrap_or(rest),
        _ => kind,
    };
    units.extend(c.encode_utf16(&mut [0; 2]).iter());
    rest
}

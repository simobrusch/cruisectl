//! What a string in the code says when it runs.

use super::scan::Tongue;

/// Without its quotes, and with the characters that `\n` or `\u00e9` stand for.
pub(super) fn said(text: &str, tongue: Tongue) -> String {
    let quote = text.chars().next().unwrap_or_default();
    let inner = text.strip_prefix(quote);
    let inner = inner.and_then(|text| text.strip_suffix(quote));
    let mut rest = inner.unwrap_or(text);
    if !rest.contains('\\') || quote == '`' && tongue == Tongue::Go {
        return rest.into();
    }
    // JavaScript writes some characters as two numbers of this kind.
    let mut units: Vec<u16> = Vec::new();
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
        // The text goes on in the next line.
        '\n' => return rest,
        '\r' => return rest.strip_prefix('\n').unwrap_or(rest),
        _ => kind,
    };
    units.extend(c.encode_utf16(&mut [0; 2]).iter());
    rest
}

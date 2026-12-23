//! Tells what a value means that is written without quotes.
//!
//! GitHub turns such values into their type before a workflow gets them:
//! `3.10` arrives as `3.1`. The rules follow GitHub's public parser
//! (`YamlObjectReader` in actions/runner). They were not tried against the
//! real service.

/// The most digits that GitHub writes.
const DIGITS: i32 = 15;

/// What a value without quotes is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Plain {
    Null,
    Yes(bool),
    /// As GitHub writes it.
    Number(String),
    Text,
    /// A number that GitHub can't hold.
    TooLarge,
}

/// The YAML 1.2 core schema.
pub(super) fn plain(text: &str) -> Plain {
    match text {
        "" | "~" | "null" | "Null" | "NULL" => Plain::Null,
        "true" | "True" | "TRUE" => Plain::Yes(true),
        "false" | "False" | "FALSE" => Plain::Yes(false),
        ".inf" | ".Inf" | ".INF" | "+.inf" | "+.Inf" | "+.INF" => Plain::Number("Infinity".into()),
        "-.inf" | "-.Inf" | "-.INF" => Plain::Number("-Infinity".into()),
        ".nan" | ".NaN" | ".NAN" => Plain::Number("NaN".into()),
        _ => number(text),
    }
}

fn number(text: &str) -> Plain {
    let hex = text.strip_prefix("0x").map(|digits| (digits, 16));
    let based = hex.or_else(|| text.strip_prefix("0o").map(|digits| (digits, 8)));
    if let Some((digits, base)) = based {
        let is_number = !digits.is_empty() && digits.chars().all(|c| c.is_digit(base));
        // GitHub reads these as 32 bits, of which the first is the sign.
        let bits = is_number.then(|| u32::from_str_radix(digits, base));
        return bits.map_or(Plain::Text, |bits| {
            bits.map_or(Plain::TooLarge, |bits| {
                Plain::Number(bits.cast_signed().to_string())
            })
        });
    }
    match text.parse::<f64>() {
        Ok(number) if is_decimal(text) => Plain::Number(written(number)),
        _ => Plain::Text,
    }
}

/// `[-+]?(\.[0-9]+|[0-9]+(\.[0-9]*)?)([eE][-+]?[0-9]+)?`. Rust alone also takes
/// words such as `inf` for numbers, but no form of this one is unknown to it.
fn is_decimal(text: &str) -> bool {
    text.contains(|c: char| c.is_ascii_digit())
        && text
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | 'e' | 'E'))
}

/// The form `G15` of .NET: 15 digits, without zeros at the end.
fn written(number: f64) -> String {
    if number.is_infinite() {
        return if number > 0.0 {
            "Infinity"
        } else {
            "-Infinity"
        }
        .into();
    }
    let rounded = format!("{number:.*e}", 14);
    let (digits, exponent) = rounded.split_once('e').unwrap_or((&rounded, "0"));
    let exponent: i32 = exponent.parse().unwrap_or_default();
    if (-4..DIGITS).contains(&exponent) {
        let places = usize::try_from(DIGITS - 1 - exponent).unwrap_or_default();
        return without_zeros(&format!("{number:.places$}")).to_string();
    }
    let sign = if exponent < 0 { '-' } else { '+' };
    format!("{}E{sign}{:02}", without_zeros(digits), exponent.abs())
}

fn without_zeros(number: &str) -> &str {
    if number.contains('.') {
        number.trim_end_matches('0').trim_end_matches('.')
    } else {
        number
    }
}

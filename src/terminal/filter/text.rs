//! Operating system commands: `ESC ] number ; text`.

use base64::Engine;
use base64::alphabet::STANDARD;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};

use super::{Copied, Order};
use crate::clean::clean;
use crate::terminal::address;
use crate::terminal::paste::MAX_PASTE;
use crate::terminal::report;

/// Also for the text of a notification.
const MAX_TITLE: usize = 1024;
const MAX_LINK: usize = 2 * 1024;

/// Base64, whether it is filled up at the end or not.
pub(in crate::terminal) const BASE64: GeneralPurpose = GeneralPurpose::new(
    &STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Meaning {
    /// The emulator may have this text.
    Safe(String),
    Order(Order),
}

/// `None` for everything that we ignore, such as a question for the clipboard.
/// `notice` keeps the start of a notification that comes in parts.
pub(super) fn read(sequence: &[u8], notice: &mut String) -> Option<Meaning> {
    let whole = std::str::from_utf8(sequence).ok()?;
    let (number, text) = whole.split_once(';').unwrap_or((whole, ""));
    let order = match number {
        "0" | "2" => {
            let title = clean(start(text, MAX_TITLE));
            return Some(Meaning::Safe(format!("2;{title}")));
        }
        "4" | "10" | "11" | "12" | "104" | "110" | "111" | "112" => {
            return is_color(whole).then(|| Meaning::Safe(whole.to_owned()));
        }
        "8" => Order::Link(link(text)),
        // The marks of a shell around its prompt and each command.
        "133" if matches!(text.split(';').next(), Some("A" | "D")) => Order::Prompt,
        "9" => attention(&simple_notice(text)?)?,
        "52" => Order::Copy(copied(text)?),
        "99" => attention(&kitty_notice(text, notice)?)?,
        "777" => {
            let text = text.strip_prefix("notify;")?;
            attention(&text.replacen(';', ": ", 1))?
        }
        "7501" if text.trim() == "?" => Order::TellStatusSupport,
        "7501" => Order::Report(report::read(text)?),
        _ => return None,
    };
    Some(Meaning::Order(order))
}

/// At most `limit` bytes, without cutting a character.
fn start(text: &str, limit: usize) -> &str {
    let end = (0..=limit.min(text.len())).rev();
    let end = end.into_iter().find(|end| text.is_char_boundary(*end));
    &text[..end.unwrap_or(0)]
}

/// Numbers and color values, or a question for them.
fn is_color(text: &str) -> bool {
    let fits = |c: char| c.is_ascii_alphanumeric() || matches!(c, ';' | ':' | '/' | '#' | '?');
    text.len() <= MAX_TITLE && text.chars().all(fits)
}

/// The address of a link to the web. `None` also ends the link before.
fn link(text: &str) -> Option<String> {
    let (_, address) = text.split_once(';')?;
    address::web(address).filter(|address| address.len() <= MAX_LINK)
}

fn attention(text: &str) -> Option<Order> {
    let text = clean(start(text.trim(), MAX_TITLE));
    (!text.is_empty()).then_some(Order::Attention(text))
}

/// With a number in front it is something else, such as progress or a folder.
fn simple_notice(text: &str) -> Option<String> {
    let (number, _) = text.split_once(';').unwrap_or((text, ""));
    let is_number = !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit());
    let is_other = is_number && (number != text || number == "4");
    (!is_other).then(|| text.to_owned())
}

/// `keys ; text`, where `d=0` tells that more follows.
fn kitty_notice(text: &str, notice: &mut String) -> Option<String> {
    let (keys, text) = text.split_once(';')?;
    let key = |name| {
        let mut pairs = keys.split(':').filter_map(|pair| pair.split_once('='));
        pairs.find(|(key, _)| *key == name).map(|(_, value)| value)
    };
    if !matches!(key("p"), None | Some("title" | "body")) {
        return None;
    }
    let text = match key("e") {
        Some("1") => String::from_utf8(BASE64.decode(text).ok()?).ok()?,
        _ => text.to_owned(),
    };
    let before = std::mem::take(notice);
    let between = if before.is_empty() || text.is_empty() {
        ""
    } else if key("p") == Some("body") {
        ": "
    } else {
        ""
    };
    let whole = format!("{before}{between}{text}");
    if key("d") == Some("0") {
        start(&whole, MAX_TITLE).clone_into(notice);
        return None;
    }
    Some(whole)
}

/// What to put into the clipboard. Tabs and line breaks are the only control
/// characters that a text needs.
fn copied(text: &str) -> Option<Copied> {
    let (_, encoded) = text.split_once(';')?;
    if encoded == "?" {
        return None;
    }
    let text = String::from_utf8(BASE64.decode(encoded).ok()?).ok()?;
    if text.len() > MAX_PASTE {
        return Some(Copied::TooLong);
    }
    let keep = |c: &char| !c.is_control() || matches!(c, '\t' | '\n');
    let text: String = text.chars().filter(keep).collect();
    (!text.is_empty()).then_some(Copied::Text(text))
}

#[cfg(test)]
mod tests;

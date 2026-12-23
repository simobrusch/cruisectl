//! Makes text from outside safe to show.

use crate::clean::clean;
use crate::secrets::{Secret, redact, redact_cut};

const LONGEST_TEXT: usize = 300;
/// In bytes. An answer can be much larger than what anyone wants to read.
const MOST_READ: usize = 64 * 1024;

/// Text from outside, safe to show. It's cleaned first, since that can put a
/// token together, and shortened last, as half a token is harder to recognize.
/// Only a very long text loses its end before that, to save work.
pub(crate) fn presentable(text: &str, secrets: &[Secret]) -> String {
    let start = start_of(text, MOST_READ);
    let redact = if start.len() < text.len() {
        redact_cut
    } else {
        redact
    };
    let text = redact(clean(start).trim(), secrets);
    if text.chars().count() <= LONGEST_TEXT {
        return text;
    }
    text.chars().take(LONGEST_TEXT - 1).chain(['…']).collect()
}

/// At most this many bytes, but only whole characters.
fn start_of(text: &str, bytes: usize) -> &str {
    let mut end = bytes.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

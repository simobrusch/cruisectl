//! Commands of the form `ESC [ marker numbers middle end`.

use crate::terminal::keyboard::{KeyboardOrder, SetHow};

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Command<'a> {
    /// One of `<=>?`, for commands that aren't in the standard.
    pub(super) marker: Option<u8>,
    numbers: &'a [u8],
    pub(super) middle: &'a [u8],
    pub(super) end: u8,
}

impl<'a> Command<'a> {
    /// `None` if the parts are in the wrong order.
    pub(super) fn read(sequence: &'a [u8], end: u8) -> Option<Self> {
        let (marker, rest) = match sequence {
            [marker @ b'<'..=b'?', rest @ ..] => (Some(*marker), rest),
            _ => (None, sequence),
        };
        let numbers_end = rest.iter().position(|byte| !matches!(byte, b'0'..=b';'));
        let (numbers, middle) = rest.split_at(numbers_end.unwrap_or(rest.len()));
        let ordered = middle.iter().all(|byte| matches!(byte, b' '..=b'/'));
        ordered.then_some(Self {
            marker,
            numbers,
            middle,
            end,
        })
    }

    /// Without what stands behind a colon. A missing number is 0.
    pub(super) fn numbers(&self) -> impl Iterator<Item = u16> {
        self.numbers.split(|byte| *byte == b';').map(|number| {
            let digits = number.iter().take_while(|byte| byte.is_ascii_digit());
            digits.fold(0_u16, |value, digit| {
                value
                    .saturating_mul(10)
                    .saturating_add(u16::from(digit - b'0'))
            })
        })
    }

    fn number(&self, index: usize) -> u16 {
        self.numbers().nth(index).unwrap_or(0)
    }

    /// How often to do something.
    pub(super) fn count(&self) -> u16 {
        self.number(0).max(1)
    }

    pub(super) fn keyboard(&self, marker: u8) -> Option<KeyboardOrder> {
        let flags = u8::try_from(self.number(0) & 0b1_1111).unwrap_or(0);
        match marker {
            b'?' if self.numbers.is_empty() => Some(KeyboardOrder::Tell),
            b'>' => Some(KeyboardOrder::Push(flags)),
            b'<' => Some(KeyboardOrder::Pop(self.count())),
            b'=' => {
                let how = match self.number(1) {
                    2 => SetHow::Add,
                    3 => SetHow::Remove,
                    _ => SetHow::Replace,
                };
                Some(KeyboardOrder::Set(flags, how))
            }
            _ => None,
        }
    }
}

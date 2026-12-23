//! Takes the output of a program apart before the emulator sees it.
//!
//! The emulator only gets whole characters and whole, known sequences. That
//! keeps attacks away from it, and makes the screen independent of how the
//! output was split when it was read.

mod command;
mod text;

use unicode_width::UnicodeWidthChar;

use self::command::Command;
pub(super) use self::text::BASE64;
use self::text::Meaning;
use super::Size;
use super::keyboard::KeyboardOrder;
use super::paste::MAX_PASTE;
use super::report::Report;
use crate::clean::can_stay;

/// The emulator gets no more than this at once.
const MAX_PIECE: usize = 4 * 1024;
/// Longer texts of a sequence are ignored up to their end.
const MAX_TEXT: usize = 8 * 1024;
/// The same for commands, which are only a few numbers.
const MAX_COMMAND: usize = 1024;
/// A text for the clipboard, in Base64 and with its number. It may be as long
/// as a pasted text.
const MAX_COPY: usize = MAX_PASTE.div_ceil(3) * 4 + 64;
const COPY: &[u8] = b"52;";

/// The number of the mode for changes that are to be shown together.
const UPDATE: u16 = 2026;

const BELL: u8 = 0x07;
const CANCEL: u8 = 0x18;
const SUBSTITUTE: u8 = 0x1a;
const ESCAPE: u8 = 0x1b;
const DELETE: u8 = 0x7f;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Piece<'a> {
    /// For the emulator, as it is.
    Safe(&'a [u8]),
    /// An accent or another character without a width of its own.
    Accent(char),
    /// For us.
    Order(Order),
}

/// What a program wants that the emulator doesn't do, or not safely.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Order {
    Reset,
    /// The start or the end of changes that are to be shown together.
    Update(bool),
    TellUpdate,
    Keyboard(KeyboardOrder),
    Link(Option<String>),
    TellVersion,
    TellStatusSupport,
    Report(Report),
    Attention(String),
    Copy(Copied),
    /// A shell waits for the next command, so the one before has ended.
    Prompt,
    /// Print the last character so many times more. It takes `width` cells.
    Repeat {
        count: usize,
        width: usize,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Copied {
    Text(String),
    TooLong,
}

/// Gets the pieces in their order.
type Take<'a> = &'a mut dyn FnMut(Piece<'_>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Text,
    Escape,
    Command,
    /// The text of an operating system command.
    Osc,
    /// A text that we have no use for, up to its end.
    Ignored,
}

pub(super) struct Filter {
    size: Size,
    state: State,
    /// What the open sequence has after its introduction.
    sequence: Vec<u8>,
    too_long: bool,
    /// The start of a character.
    partial: Vec<u8>,
    /// Collected for the emulator.
    safe: Vec<u8>,
    /// What the emulator would repeat.
    last: Option<char>,
    /// The start of a notification that comes in parts.
    notice: String,
}

impl Filter {
    pub(super) fn new(size: Size) -> Self {
        Self {
            size,
            state: State::Text,
            sequence: Vec::new(),
            too_long: false,
            partial: Vec::new(),
            safe: Vec::with_capacity(MAX_PIECE),
            last: None,
            notice: String::new(),
        }
    }

    pub(super) fn resize(&mut self, size: Size) {
        self.size = size;
    }

    pub(super) fn feed(&mut self, bytes: &[u8], take: Take<'_>) {
        let mut rest = bytes;
        while let Some(&byte) = rest.first() {
            let plain = self.plain_start(rest);
            if plain == 0 {
                self.byte(byte, take);
                rest = &rest[1..];
            } else {
                self.plain(&rest[..plain], take);
                rest = &rest[plain..];
            }
        }
        self.flush(take);
    }

    /// How many bytes from here are plain characters.
    fn plain_start(&self, bytes: &[u8]) -> usize {
        if self.state != State::Text || !self.partial.is_empty() {
            return 0;
        }
        let end = bytes.iter().position(|byte| !matches!(byte, b' '..=b'~'));
        end.unwrap_or(bytes.len())
    }

    fn plain(&mut self, bytes: &[u8], take: Take<'_>) {
        for piece in bytes.chunks(MAX_PIECE) {
            self.safe(piece, take);
        }
        self.last = bytes.last().map(|byte| char::from(*byte));
    }

    fn byte(&mut self, byte: u8, take: Take<'_>) {
        match (byte, self.state) {
            (CANCEL | SUBSTITUTE, _) => {
                self.end_partial(take);
                self.state = State::Text;
            }
            (ESCAPE, state) => {
                self.end_partial(take);
                if state == State::Osc {
                    self.osc(false, take);
                }
                self.open(State::Escape);
            }
            (_, State::Text) => self.text_byte(byte, take),
            (_, State::Escape) => self.escape_byte(byte, take),
            (_, State::Command) => self.command_byte(byte, take),
            (BELL, State::Osc) => {
                self.osc(true, take);
                self.state = State::Text;
            }
            (..b' ' | DELETE, State::Osc) | (_, State::Ignored) => {}
            (_, State::Osc) => {
                let is_copy = self.sequence.starts_with(COPY);
                self.remember(byte, if is_copy { MAX_COPY } else { MAX_TEXT });
            }
        }
    }

    fn open(&mut self, state: State) {
        self.state = state;
        self.sequence.clear();
        self.sequence.shrink_to(MAX_TEXT);
        self.too_long = false;
    }

    fn remember(&mut self, byte: u8, limit: usize) {
        if self.sequence.len() < limit {
            self.sequence.push(byte);
        } else {
            self.too_long = true;
        }
    }

    fn text_byte(&mut self, byte: u8, take: Take<'_>) {
        if byte.is_ascii() {
            self.end_partial(take);
            match byte {
                b' '..=b'~' => self.plain(&[byte], take),
                _ => self.control(byte, take),
            }
            return;
        }
        self.partial.push(byte);
        let error = match std::str::from_utf8(&self.partial) {
            Ok(text) => {
                let character = text.chars().next();
                self.partial.clear();
                if let Some(character) = character {
                    self.character(character, take);
                }
                return;
            }
            Err(error) => error,
        };
        let Some(broken) = error.error_len() else {
            return;
        };
        let starts_new = self.partial.len() > broken;
        self.partial.truncate(broken);
        self.end_partial(take);
        if starts_new {
            self.text_byte(byte, take);
        }
    }

    /// Shows a broken character as a replacement. A single byte of the old
    /// control characters is nothing to show.
    fn end_partial(&mut self, take: Take<'_>) {
        let broken = std::mem::take(&mut self.partial);
        if !matches!(broken[..], [] | [0x80..=0x9f]) {
            self.character(char::REPLACEMENT_CHARACTER, take);
        }
    }

    fn character(&mut self, character: char, take: Take<'_>) {
        let mut bytes = [0; 4];
        let text: &str = character.encode_utf8(&mut bytes);
        // Signs that hide text or change its direction could reach beyond the
        // screen of this program. Some of them have a width.
        if !can_stay(character) {
            return;
        }
        match character.width() {
            None => return,
            Some(0) => {
                self.flush(take);
                take(Piece::Accent(character));
            }
            Some(_) => self.safe(text.as_bytes(), take),
        }
        self.last = Some(character);
    }

    fn control(&mut self, byte: u8, take: Take<'_>) {
        // From the bell to the change of the character set. The emulator does
        // nothing with the others.
        if matches!(byte, BELL..=0x0f) {
            self.safe(&[byte], take);
        }
    }

    fn escape_byte(&mut self, byte: u8, take: Take<'_>) {
        match byte {
            ..b' ' => self.control(byte, take),
            b' '..=b'/' => self.remember(byte, MAX_COMMAND),
            b'[' if self.sequence.is_empty() => self.open(State::Command),
            b']' if self.sequence.is_empty() => self.open(State::Osc),
            b'P' | b'X' | b'^' | b'_' if self.sequence.is_empty() => self.open(State::Ignored),
            b'0'..=b'~' => {
                self.state = State::Text;
                self.escape(byte, take);
            }
            _ => {}
        }
    }

    /// A short sequence, for example to save the cursor.
    fn escape(&mut self, end: u8, take: Take<'_>) {
        match (&self.sequence[..], end) {
            ([], b'c') => self.order(Order::Reset, take),
            ([], b'D' | b'E' | b'H' | b'M' | b'Z' | b'7' | b'8' | b'=' | b'>') => {
                self.safe(&[ESCAPE, end], take);
            }
            (&[set @ b'('..=b'+'], b'B' | b'0') => {
                self.safe(&[ESCAPE, set, end], take);
            }
            _ => {}
        }
    }

    fn command_byte(&mut self, byte: u8, take: Take<'_>) {
        match byte {
            ..b' ' => self.control(byte, take),
            b' '..=b'?' => self.remember(byte, MAX_COMMAND),
            b'@'..=b'~' => {
                self.state = State::Text;
                if !self.too_long {
                    let sequence = std::mem::take(&mut self.sequence);
                    self.command(&sequence, byte, take);
                    self.sequence = sequence;
                }
            }
            _ => {}
        }
    }

    fn command(&mut self, sequence: &[u8], end: u8, take: Take<'_>) {
        let Some(command) = Command::read(sequence, end) else {
            return;
        };
        match (command.marker, command.middle, end) {
            (None, b"", b'b') => self.repeat(&command, take),
            // More would only cost time.
            (None, b"", b'I' | b'Z') => {
                let count = command.count().min(self.size.columns);
                self.safe(format!("\x1b[{count}{}", char::from(end)).as_bytes(), take);
            }
            (Some(b'?'), b"", b'h' | b'l') => self.modes(&command, take),
            (Some(marker), b"", b'u') => {
                if let Some(order) = command.keyboard(marker) {
                    self.order(Order::Keyboard(order), take);
                }
            }
            (Some(b'?'), b"$", b'p') if command.count() == UPDATE => {
                self.order(Order::TellUpdate, take);
            }
            (Some(b'>'), b"", b'q') => self.order(Order::TellVersion, take),
            _ => self.safe(&[b"\x1b[", sequence, &[end]].concat(), take),
        }
    }

    /// At most one line. An accent isn't repeated: all would go to one cell.
    fn repeat(&mut self, command: &Command<'_>, take: Take<'_>) {
        let width = self.last.and_then(char::width).unwrap_or(0);
        if width > 0 {
            let count = command.count().min(self.size.columns).into();
            self.order(Order::Repeat { count, width }, take);
        }
    }

    /// One by one, because updates are ours.
    fn modes(&mut self, command: &Command<'_>, take: Take<'_>) {
        let end = char::from(command.end);
        for mode in command.numbers() {
            match mode {
                UPDATE => self.order(Order::Update(end == 'h'), take),
                _ => self.safe(format!("\x1b[?{mode}{end}").as_bytes(), take),
            }
        }
    }

    fn osc(&mut self, bell: bool, take: Take<'_>) {
        if self.too_long {
            if self.sequence.starts_with(COPY) {
                self.order(Order::Copy(Copied::TooLong), take);
            }
            return;
        }
        match text::read(&self.sequence, &mut self.notice) {
            Some(Meaning::Safe(text)) => {
                let end = if bell { "\x07" } else { "\x1b\\" };
                self.safe(format!("\x1b]{text}{end}").as_bytes(), take);
                // The answer to a question for a color has to come before the
                // next change of that color.
                self.flush(take);
            }
            Some(Meaning::Order(order)) => self.order(order, take),
            None => {}
        }
    }

    fn order(&mut self, order: Order, take: Take<'_>) {
        self.flush(take);
        take(Piece::Order(order));
    }

    fn safe(&mut self, bytes: &[u8], take: Take<'_>) {
        if self.safe.len() + bytes.len() > MAX_PIECE {
            self.flush(take);
        }
        self.safe.extend_from_slice(bytes);
    }

    fn flush(&mut self, take: Take<'_>) {
        if !self.safe.is_empty() {
            take(Piece::Safe(&self.safe));
            self.safe.clear();
        }
    }
}

#[cfg(test)]
mod tests;

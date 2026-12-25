//! Asks the terminal around us what it can do and which colors it has.
//!
//! This has to happen before crossterm reads keys: it takes answers that it
//! doesn't know for typed text. What the user types meanwhile isn't lost, and
//! [`Late`] looks for answers that come too late.

use std::io::{self, Write};
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use jiff::Timestamp;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;

use super::late::Late;
use crate::terminal::{Colors, Rgb};
use crate::ui::app::Outer;

/// How long an answer may take, also over a slow connection. Nearly every
/// terminal answers the last question at once, which ends the wait.
pub const PATIENCE: Duration = Duration::from_secs(2);
/// More than all answers together.
const MOST: usize = 16 * 1024;

const ESC: u8 = 0x1b;
const BELL: u8 = 0x07;
const PASTE: &[u8] = b"\x1b[200~";
const PASTE_END: &[u8] = b"\x1b[201~";

/// What has come from the terminal so far.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Answers {
    pub outer: Outer,
    /// Keys that the user pressed in the meantime.
    pub typed: Vec<KeyEvent>,
    /// Looks for the answers that are missing, if there are any.
    pub late: Option<Late>,
    /// Whether the answer to the last question is there.
    is_done: bool,
}

/// What the colors are called that we ask for: text, background, cursor, and
/// those with a number.
pub(super) fn color_names() -> impl Iterator<Item = String> {
    let special = ["10", "11", "12"].map(String::from);
    special.into_iter().chain((0..16).map(|i| format!("4;{i}")))
}

/// The colors, Kitty's protocol, and at last a question that each terminal
/// knows.
fn questions() -> String {
    let colors: String = color_names()
        .map(|name| format!("\x1b]{name};?\x1b\\"))
        .collect();
    format!("{colors}\x1b[?u\x1b[c")
}

/// Whether a terminal of this kind (`TERM`) answers. The console of Linux would
/// write some of the questions on the screen.
pub fn answers(term: Option<&str>) -> bool {
    !matches!(term, None | Some("" | "dumb" | "linux"))
}

/// Needs raw mode. Without an answer in time, the terminal counts as one that
/// can nothing special.
pub fn ask(out: &mut impl Write, limit: Duration) -> io::Result<Answers> {
    out.write_all(questions().as_bytes())?;
    out.flush()?;
    let stdin = rustix::stdio::stdin();
    let mut end = Instant::now() + limit;
    let mut bytes = Vec::new();
    loop {
        let answers = read(&bytes);
        let left = end.saturating_duration_since(Instant::now());
        if answers.is_done || left.is_zero() || bytes.len() > MOST {
            return Ok(answers);
        }
        let mut waiting = [PollFd::new(&stdin, PollFlags::IN)];
        let left = Timespec::try_from(left).map_err(io::Error::other)?;
        match poll(&mut waiting, Some(&left)) {
            Ok(0) | Err(Errno::INTR) => continue,
            Ok(_) => {}
            Err(error) => return Err(error.into()),
        }
        let mut chunk = [0; 1024];
        match rustix::io::read(stdin, &mut chunk) {
            // The terminal is gone, which the next reader finds out as well.
            Ok(0) => return Ok(answers),
            Ok(count) => {
                bytes.extend_from_slice(&chunk[..count]);
                // The others are on their way. Too late, they would count as keys.
                if is_answering(&chunk[..count]) {
                    end = Instant::now() + limit;
                }
            }
            Err(Errno::INTR) => {}
            Err(error) => return Err(error.into()),
        }
    }
}

/// No key starts like this, so typing doesn't make the wait longer.
fn is_answering(chunk: &[u8]) -> bool {
    let is_start = |two: &[u8]| two == b"\x1b]" || two == b"[?";
    chunk.windows(2).any(is_start)
}

/// Takes answers and keys apart. What isn't complete yet is left to [`Late`].
fn read(bytes: &[u8]) -> Answers {
    let mut answers = Answers::default();
    let mut rest = bytes;
    while let Some(first) = rest.first() {
        if let Some(pasted) = rest.strip_prefix(PASTE) {
            rest = after_paste(pasted);
            continue;
        }
        let taken = match (first, rest.get(1)) {
            (&ESC, Some(b']' | b'P' | b'_')) => read_text(rest, &mut answers.outer.colors),
            (&ESC, Some(b'[')) => read_sequence(rest, &mut answers),
            // The key, or the start of the next answer.
            (&ESC, None) if !answers.is_done => None,
            _ => read_key(rest, &mut answers.typed),
        };
        let Some(taken) = taken else {
            break;
        };
        rest = &rest[taken..];
    }
    if !answers.is_done {
        answers.late = Some(Late::new(rest, Timestamp::now()));
    }
    answers
}

/// What follows the pasted text. Without its end, that is the next answer: the
/// terminal doesn't send one in the middle of a text.
fn after_paste(bytes: &[u8]) -> &[u8] {
    let start_of = |part: &[u8]| bytes.windows(part.len()).position(|window| window == part);
    if let Some(end) = start_of(PASTE_END) {
        return &bytes[end + PASTE_END.len()..];
    }
    let answers = [b"\x1b[?".as_slice(), b"\x1b]"];
    let next = answers.into_iter().filter_map(start_of).min();
    &bytes[next.unwrap_or(bytes.len())..]
}

/// Something up to `ESC \` or a bell. Returns its length.
fn read_text(bytes: &[u8], colors: &mut Colors) -> Option<usize> {
    let end = (2..bytes.len()).find(|i| bytes[*i] == BELL || bytes[*i..].starts_with(b"\x1b\\"))?;
    if let Ok(text) = str::from_utf8(&bytes[2..end])
        && bytes[1] == b']'
    {
        take_color(text, colors);
    }
    Some(end + if bytes[end] == BELL { 1 } else { 2 })
}

/// Such as `11;rgb:1e1e/1e1e/2e2e` or `4;3;rgb:ff/ff/00`.
fn take_color(text: &str, colors: &mut Colors) {
    let Some((which, color)) = text.rsplit_once(';') else {
        return;
    };
    let Some(color) = rgb(color) else {
        return;
    };
    match which {
        "10" => colors.foreground = Some(color),
        "11" => colors.background = Some(color),
        "12" => colors.cursor = Some(color),
        _ => {
            let index = which
                .strip_prefix("4;")
                .and_then(|index| index.parse().ok());
            if let Some(index) = index {
                colors.indexed.insert(index, color);
            }
        }
    }
}

fn rgb(text: &str) -> Option<Rgb> {
    let numbers = text
        .strip_prefix("rgb:")
        .or_else(|| text.strip_prefix("rgba:"))?;
    let mut parts = numbers.split('/').map(|part| {
        // One to four digits, each time for the same range.
        let is_valid = (1..=4).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_hexdigit());
        let value = u32::from_str_radix(part, 16).ok().filter(|_| is_valid)?;
        let most = (1_u32 << (4 * part.len())) - 1;
        u8::try_from((value * 255 + most / 2) / most).ok()
    });
    let mut next = || parts.next().flatten();
    Some(Rgb(next()?, next()?, next()?))
}

/// `ESC [`, its numbers and a last letter. Returns its length.
fn read_sequence(bytes: &[u8], answers: &mut Answers) -> Option<usize> {
    let end = (2..bytes.len()).find(|i| (0x40..=0x7e).contains(&bytes[*i]))?;
    let is_answer = bytes[2] == b'?';
    match bytes[end] {
        b'c' if is_answer => answers.is_done = true,
        b'u' if is_answer => answers.outer.has_exact_keys = true,
        last if end == 2 => {
            let code = match last {
                b'A' => Some(KeyCode::Up),
                b'B' => Some(KeyCode::Down),
                b'C' => Some(KeyCode::Right),
                b'D' => Some(KeyCode::Left),
                _ => None,
            };
            answers.typed.extend(code.map(KeyEvent::from));
        }
        _ => {}
    }
    Some(end + 1)
}

/// One typed character. Returns its length.
fn read_key(bytes: &[u8], typed: &mut Vec<KeyEvent>) -> Option<usize> {
    let first = *bytes.first()?;
    let ctrl = |key: u8| KeyEvent::new(KeyCode::Char(key.into()), KeyModifiers::CONTROL);
    let event = match first {
        b'\r' => KeyCode::Enter.into(),
        b'\t' => KeyCode::Tab.into(),
        0x7f => KeyCode::Backspace.into(),
        // Alone or before a key, which then counts for itself.
        ESC => KeyCode::Esc.into(),
        0 => ctrl(b' '),
        1..=0x1a => ctrl(first - 1 + b'a'),
        // As crossterm calls them.
        0x1c..=0x1f => ctrl(first - 0x1c + b'4'),
        _ => {
            let length = match first {
                0..0x80 => 1,
                0xc0..0xe0 => 2,
                0xe0..0xf0 => 3,
                0xf0..0xf8 => 4,
                _ => return Some(1),
            };
            let text = str::from_utf8(bytes.get(..length)?);
            let character = text.ok().and_then(|text| text.chars().next());
            typed.extend(character.map(|c| KeyEvent::from(KeyCode::Char(c))));
            return Some(length);
        }
    };
    typed.push(event);
    Some(1)
}

#[cfg(test)]
mod tests {
    use crossterm::event::Event;

    use super::*;

    #[test]
    fn colors_and_exact_keys_are_read() {
        let answers = read(
            b"\x1b]10;rgb:ffff/0000/8080\x1b\\\x1b]11;rgb:1e/1e/2e\x07\
              \x1b]4;3;rgb:f/f/0\x1b\\\x1b]12;what\x07\x1b[?0u\x1b[?62;22c",
        );

        let colors = &answers.outer.colors;
        assert_eq!(colors.foreground, Some(Rgb(255, 0, 128)));
        assert_eq!(colors.background, Some(Rgb(0x1e, 0x1e, 0x2e)));
        assert_eq!(colors.cursor, None);
        assert_eq!(colors.indexed.get(&3), Some(&Rgb(255, 255, 0)));
        assert!(answers.outer.has_exact_keys && answers.is_done);
        assert!(answers.typed.is_empty());
    }

    #[test]
    fn a_simple_terminal_ends_the_wait_too() {
        let answers = read(b"\x1b[?1;2c");
        assert!(answers.is_done && !answers.outer.has_exact_keys);
        assert_eq!(answers.outer.colors, Colors::default());
    }

    #[test]
    fn an_answer_that_is_cut_waits_for_its_rest() {
        let all = b"\x1b]11;rgb:00/00/00\x1b\\\x1b[?1;2c";
        for end in 0..all.len() {
            assert!(!read(&all[..end]).is_done, "{end}");
        }
        assert!(read(all).is_done);
    }

    #[test]
    fn missing_answers_are_looked_for_later() {
        assert_eq!(read(b"j\x1b[?1c").late, None);
        let now = Timestamp::now();
        for cut in ["", "\x1b]11;rgb:1e", "\x1b[?62;"] {
            let answers = read(format!("j\x1b[?0u{cut}").as_bytes());
            assert_eq!(answers.late, Some(Late::new(cut.as_bytes(), now)));
        }
    }

    /// Nobody can say yet whether it starts an answer.
    #[test]
    fn a_last_escape_is_not_lost() {
        let mut answers = read(b"j\x1b");
        assert_eq!(answers.typed, [KeyEvent::from(KeyCode::Char('j'))]);
        let held = answers.late.as_mut().expect("no answer came");
        let keys = held.on_silence(Timestamp::now());
        assert!(matches!(keys[..], [(Event::Key(key), _)] if key == KeyCode::Esc.into()));

        // After the last answer, it's only a key.
        assert_eq!(read(b"\x1b[?1c\x1b").typed, [KeyCode::Esc.into()]);
    }

    #[test]
    fn keys_between_the_answers_are_kept() {
        let answers = read("j\x1b]11;rgb:0/0/0\x07ü\x1b[A\r\x11\x1c\x1b[?1c".as_bytes());

        let ctrl = |key| KeyEvent::new(KeyCode::Char(key), KeyModifiers::CONTROL);
        let expected = [
            KeyEvent::from(KeyCode::Char('j')),
            KeyEvent::from(KeyCode::Char('ü')),
            KeyEvent::from(KeyCode::Up),
            KeyEvent::from(KeyCode::Enter),
            ctrl('q'),
            ctrl('4'),
        ];
        assert_eq!(answers.typed, expected);
    }

    /// Nobody can say yet whom a pasted text is for, and its lines are no keys.
    #[test]
    fn a_text_that_is_pasted_meanwhile_is_dropped() {
        let answers = read(b"a\x1b[200~:q\r\x1b[A\x1b[201~b\x1b[?1c");
        let keys = ['a', 'b'].map(|key| KeyEvent::from(KeyCode::Char(key)));
        assert_eq!(answers.typed, keys);
        assert!(answers.is_done);

        // The rest is still on its way.
        let answers = read(b"a\x1b[200~:q\r\x1b[?1c");
        assert_eq!(answers.typed, keys[..1]);
    }

    #[test]
    fn simple_terminals_are_not_asked() {
        assert!(answers(Some("xterm-256color")));
        for term in [None, Some("dumb"), Some("linux")] {
            assert!(!answers(term), "{term:?}");
        }
    }

    #[test]
    fn only_answers_make_the_wait_longer() {
        assert!(is_answering(b"j\x1b]11;rgb:0/0"));
        assert!(is_answering(b"\x1b[?0u"));
        assert!(!is_answering("jü\x1b[A".as_bytes()));
    }

    /// A terminal with bad answers must not hold us up or crash us.
    #[test]
    fn odd_answers_are_left_out() {
        for odd in [
            "\x1b]4;999;rgb:0/0/0\x07",
            "\x1b]11;rgb:00000/0/0\x07",
            "\x1b]11;rgb:\x07",
            "\x1b]\x07",
            "\x1bPabc\x1b\\",
            "\x1b[<0;3;4M",
        ] {
            let answers = read(format!("{odd}\x1b[?1c").as_bytes());
            assert!(answers.is_done, "{odd:?}");
            assert_eq!(answers.outer, Outer::default(), "{odd:?}");
            assert!(answers.typed.is_empty(), "{odd:?}");
        }
        assert!(read(&[0xff, 0x80, b'\x1b', b'[', b'?', b'1', b'c']).is_done);
    }
}

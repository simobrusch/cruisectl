//! Reads which host an encrypted connection is meant for.
//!
//! One address can belong to many hosts, and the first message of a connection says
//! which one is meant. So without this, whoever may reach one of them would reach
//! all, also some that belong to anybody.

/// What the beginning of a connection says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hello {
    /// The first message isn't complete.
    More,
    /// It names this host and no other. It ends after this many bytes.
    Right(usize),
    /// It names another one, none, or hides a name.
    Wrong,
}

/// No real first message is longer, in bytes.
pub(super) const MOST: usize = 32 * 1024;

/// The largest piece of a message, in bytes.
const MOST_PIECE: usize = 16 * 1024;
/// How long the head of a piece is, in bytes.
const PIECE_HEAD: usize = 5;
/// The kinds of messages and extensions, as the standard numbers them.
const CHANGE: u8 = 20;
const ALERT: u8 = 21;
const HANDSHAKE: u8 = 22;
const DATA: u8 = 23;
const CLIENT_HELLO: u8 = 1;
const SERVER_HELLO: u8 = 2;
const SERVER_NAME: u16 = 0;
const HOST_NAME: u8 = 0;
/// Both hold a second, encrypted message with the real name in it.
const HIDDEN: [u16; 2] = [0xfe0d, 0xffce];
/// A server that wants another first message has this in the place of its random
/// number. It is the digest of `HelloRetryRequest`.
const ASKS_AGAIN: [u8; 32] = [
    0xcf, 0x21, 0xad, 0x74, 0xe5, 0x9a, 0x61, 0x11, 0xbe, 0x1d, 0x8c, 0x02, 0x1e, 0x65, 0xb8, 0x91,
    0xc2, 0xa2, 0x11, 0x16, 0x7a, 0xbb, 0x8c, 0x5e, 0x07, 0x9e, 0x09, 0xe2, 0xc8, 0xa8, 0x33, 0x9c,
];

/// Reads the first message of a program that wants to reach this host.
pub(super) fn read(bytes: &[u8], host: &str) -> Hello {
    // A message can come in several pieces, each with a head of its own.
    let mut message = Vec::new();
    let mut rest = Parts(bytes);
    while let Some(kind) = rest.number(1) {
        if kind != u32::from(HANDSHAKE) {
            return Hello::Wrong;
        }
        let (Some(_version), Some(size)) = (rest.number(2), rest.number(2)) else {
            break;
        };
        let size = usize::try_from(size).unwrap_or(usize::MAX);
        if size == 0 || size > MOST_PIECE {
            return Hello::Wrong;
        }
        let there = size.min(rest.0.len());
        message.extend(rest.take(there).unwrap_or_default());
        if there < size {
            break;
        }
        match complete(&message, host) {
            None => {}
            Some(true) => return Hello::Right(bytes.len() - rest.0.len()),
            Some(false) => return Hello::Wrong,
        }
    }
    Hello::More
}

/// Whether the server wants another first message, which then counts in place of the
/// one before. `None` as long as its answer isn't complete.
pub(super) fn asks_again(answer: &[u8]) -> Option<bool> {
    let mut rest = Parts(answer);
    if rest.number(1)? != u32::from(HANDSHAKE) {
        return Some(false);
    }
    let (_version, size) = (rest.number(2)?, rest.number(2)?);
    // A piece can end before the part that counts, but no server does that.
    if size < 4 + 2 + 32 {
        return Some(false);
    }
    let (kind, _size, _version) = (rest.number(1)?, rest.number(3)?, rest.number(2)?);
    Some(kind == u32::from(SERVER_HELLO) && rest.take(32)? == ASKS_AGAIN)
}

/// How long the piece at the beginning is, if it can come before the second first
/// message: one without a meaning, a warning, or data that was sent too early.
pub(super) fn passes(bytes: &[u8]) -> Option<usize> {
    let mut rest = Parts(bytes);
    let kind = u8::try_from(rest.number(1)?).ok()?;
    let _version = rest.number(2)?;
    let text = rest.sized(2)?;
    [CHANGE, ALERT, DATA]
        .contains(&kind)
        .then_some(PIECE_HEAD + text.len())
}

/// Whether a piece of that kind is only there in part.
pub(super) fn may_pass(bytes: &[u8]) -> bool {
    let kind = bytes.first();
    kind.is_some_and(|kind| [CHANGE, ALERT, DATA].contains(kind))
}

/// Whether this is a first message for this host and nothing else. `None` as long as
/// something is missing.
fn complete(message: &[u8], host: &str) -> Option<bool> {
    let mut rest = Parts(message);
    if rest.number(1)? != u32::from(CLIENT_HELLO) {
        return Some(false);
    }
    let size = usize::try_from(rest.number(3)?).unwrap_or(usize::MAX);
    if size > MOST {
        return Some(false);
    }
    let body = rest.take(size)?;
    let is_right = names(body).is_some_and(|name| name.eq_ignore_ascii_case(host.as_bytes()));
    Some(is_right && rest.0.is_empty())
}

/// The host that this message names. `None` if that isn't exactly one, if there can
/// be a hidden one, or if the message is broken.
fn names(body: &[u8]) -> Option<&[u8]> {
    let mut rest = Parts(body);
    let (_version, _random) = (rest.take(2)?, rest.take(32)?);
    let (_session, _ciphers, _compression) = (rest.sized(1)?, rest.sized(2)?, rest.sized(1)?);
    let mut extensions = Parts(rest.sized(2)?);
    let mut found = None;
    while !extensions.0.is_empty() {
        let kind = u16::try_from(extensions.number(2)?).ok()?;
        let text = extensions.sized(2)?;
        if HIDDEN.contains(&kind) || (kind == SERVER_NAME && found.is_some()) {
            return None;
        }
        if kind == SERVER_NAME {
            found = Some(only_name(text)?);
        }
    }
    found.filter(|_| rest.0.is_empty())
}

fn only_name(text: &[u8]) -> Option<&[u8]> {
    let mut all = Parts(text);
    let mut list = Parts(all.sized(2)?);
    let is_host = list.number(1)? == u32::from(HOST_NAME);
    let name = list.sized(2)?;
    (is_host && list.0.is_empty() && all.0.is_empty()).then_some(name)
}

/// What is still to be read.
struct Parts<'a>(&'a [u8]);

impl<'a> Parts<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (part, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(part)
    }

    /// A number of this many bytes, at most four.
    fn number(&mut self, width: usize) -> Option<u32> {
        let bytes = self.take(width)?.iter();
        Some(bytes.fold(0, |all, byte| (all << 8) | u32::from(*byte)))
    }

    /// A text with its size before it.
    fn sized(&mut self, width: usize) -> Option<&'a [u8]> {
        let size = usize::try_from(self.number(width)?).ok()?;
        self.take(size)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use sha2::{Digest, Sha256};

    use super::*;

    const NAME: u16 = 0;
    const VERSIONS: u16 = 43;
    const HIDDEN: u16 = 0xfe0d;

    fn sized(width: usize, text: &[u8]) -> Vec<u8> {
        let size = u32::try_from(text.len()).expect("short").to_be_bytes();
        [&size[4 - width..], text].concat()
    }

    fn part(kind: u16, text: &[u8]) -> Vec<u8> {
        [&kind.to_be_bytes()[..], &sized(2, text)].concat()
    }

    fn name(host: &str) -> Vec<u8> {
        let entry = [&[0][..], &sized(2, host.as_bytes())].concat();
        part(NAME, &sized(2, &entry))
    }

    fn message(parts: &[Vec<u8>]) -> Vec<u8> {
        let body = [
            &[3, 3][..],
            &[7; 32],
            &sized(1, &[9; 32]),
            &sized(2, &[0x13, 1]),
            &sized(1, &[0]),
            &sized(2, &parts.concat()),
        ];
        [&[1][..], &sized(3, &body.concat())].concat()
    }

    fn record(text: &[u8]) -> Vec<u8> {
        [&[22, 3, 1][..], &sized(2, text)].concat()
    }

    /// The first message of a connection to this host.
    pub(crate) fn hello(host: &str) -> Vec<u8> {
        record(&message(&[part(VERSIONS, &[2, 3, 4]), name(host)]))
    }

    #[test]
    fn the_right_host_is_recognized() {
        let hello = hello("api.example.com");
        assert_eq!(read(&hello, "api.example.com"), Hello::Right(hello.len()));
        let more = [&hello[..], b"more"].concat();
        assert_eq!(read(&more, "api.example.com"), Hello::Right(hello.len()));
        let large = super::tests::hello("API.example.com");
        assert_eq!(read(&large, "api.example.com"), Hello::Right(large.len()));
    }

    #[test]
    fn a_message_can_come_in_pieces() {
        let hello = hello("api.example.com");
        for end in 0..hello.len() {
            assert_eq!(read(&hello[..end], "api.example.com"), Hello::More, "{end}");
        }
        let message = message(&[name("api.example.com")]);
        let (one, two) = message.split_at(50);
        let both = [record(one), record(two)].concat();
        assert_eq!(read(&both, "api.example.com"), Hello::Right(both.len()));
        assert_eq!(read(&record(one), "api.example.com"), Hello::More);
    }

    /// The first message of a server, which can ask for another one of the program.
    pub(crate) fn answer(asks_again: bool) -> Vec<u8> {
        let random = if asks_again { ASKS_AGAIN } else { [7; 32] };
        let body = [&[3, 3][..], &random, &[0, 0x13, 1, 0, 0, 0]].concat();
        record(&[&[2][..], &sized(3, &body)].concat())
    }

    #[test]
    fn a_server_that_asks_again_is_recognized() {
        for asks_again in [true, false] {
            let answer = answer(asks_again);
            for end in 0..answer.len() {
                let early = super::asks_again(&answer[..end]);
                assert!(early.is_none() || early == Some(asks_again), "{end}");
            }
            let more = [&answer[..], b"more"].concat();
            assert_eq!(super::asks_again(&more), Some(asks_again));
        }
        assert_eq!(ASKS_AGAIN[..], Sha256::digest("HelloRetryRequest")[..]);
        for other in [&b"welcome"[..], &[21, 3, 3, 0, 2, 2, 40]] {
            assert_eq!(super::asks_again(other), Some(false));
        }
        assert_eq!(super::asks_again(&[]), None);
    }

    /// Otherwise the second one could be sent before anybody looks for it.
    #[test]
    fn two_messages_in_one_piece_are_refused() {
        let ours = message(&[name("api.example.com")]);
        let both = record(&[&ours[..], &message(&[name("evil.example")])].concat());
        assert_eq!(read(&both, "api.example.com"), Hello::Wrong);
    }

    #[test]
    fn another_host_is_not_the_right_one() {
        for other in [
            "evil.example",
            "api.example.com.evil.example",
            "",
            "api.example.com\0",
        ] {
            assert_eq!(
                read(&hello(other), "api.example.com"),
                Hello::Wrong,
                "{other}"
            );
        }
    }

    #[test]
    fn what_hides_the_name_is_not_the_right_one() {
        let ours = || name("api.example.com");
        let two = [
            &[0][..],
            &sized(2, b"api.example.com"),
            &[0],
            &sized(2, b"evil.example"),
        ];
        for parts in [
            vec![],
            vec![ours(), part(HIDDEN, &[0; 40])],
            vec![part(HIDDEN, &[]), ours()],
            vec![ours(), name("evil.example")],
            vec![name("evil.example"), ours()],
            vec![part(NAME, &sized(2, &two.concat()))],
        ] {
            let hello = record(&message(&parts));
            assert_eq!(read(&hello, "api.example.com"), Hello::Wrong, "{parts:?}");
        }
    }

    #[test]
    fn what_is_no_first_message_is_refused_at_once() {
        for text in [
            &b"GET / HTTP/1.1\r\n\r\n"[..],
            b"\x80\x2e\x01\x03\x01\x00\x15",
            // An empty piece could be repeated without an end.
            &[22, 3, 1, 0, 0],
            &[22, 3, 1, 0xff, 0xff],
            // A message of the server.
            &[22, 3, 1, 0, 4, 2, 0, 0, 0],
            // It would be too long.
            &[22, 3, 1, 0, 4, 1, 0xff, 0, 0],
        ] {
            assert_eq!(read(text, "api.example.com"), Hello::Wrong, "{text:?}");
        }
    }

    /// Whatever is cut or changed, nothing panics.
    #[test]
    fn a_broken_message_never_counts_as_the_right_one() {
        let good = hello("api.example.com");
        for at in 0..good.len() {
            for value in [0, 1, 0x7f, 0xff] {
                let mut broken = good.clone();
                broken[at] = value;
                let _ = read(&broken, "api.example.com");
            }
        }
        let mut short = good;
        // The inner sizes no longer fit into the outer one.
        short[8] -= 1;
        assert_eq!(read(&short, "api.example.com"), Hello::Wrong);
    }
}

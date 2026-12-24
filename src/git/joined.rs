//! A line that both sides have changed can't be in the solution as main has it.
//!
//! Then it has to be as if Git had merged the words of the line instead of the
//! lines of the file. Whatever that doesn't settle is no such line.

use std::time::Instant;

use super::text_lines::{Gap, aligned, token_places};

/// Nobody writes a longer line, and it would take long to compare it.
const MOST: usize = 2000;
pub(super) const LONGEST: usize = 10_000;

/// The words and signs of a line, each with the space before it.
struct Tokens<'a> {
    all: Vec<&'a [u8]>,
    spaces: Vec<&'a [u8]>,
}

impl<'a> Tokens<'a> {
    /// `None` if there are too many.
    fn of(line: &'a [u8]) -> Option<Self> {
        if line.len() > LONGEST {
            return None;
        }
        let mut end = 0;
        let mut tokens = Self {
            all: Vec::new(),
            spaces: Vec::new(),
        };
        for place in token_places(line) {
            tokens.spaces.push(&line[end..place.start]);
            end = place.end;
            tokens.all.push(&line[place]);
        }
        (tokens.all.len() <= MOST).then_some(tokens)
    }
}

/// Which token of each version one of the joined line is.
#[derive(Clone, Copy, Debug)]
struct Token<'a> {
    text: &'a [u8],
    base: Option<usize>,
    main: Option<usize>,
    ours: Option<usize>,
}

/// The changes of both sides to one line.
pub(super) struct Both<'a> {
    base: Tokens<'a>,
    main: Tokens<'a>,
    ours: Tokens<'a>,
    by_main: Vec<Gap>,
    by_us: Vec<Gap>,
    /// The space that the joined line has at its start.
    start: &'a [u8],
}

impl<'a> Both<'a> {
    /// `None` if the lines are too long, or if it would take too long.
    pub fn of(base: &'a [u8], main: &'a [u8], ours: &'a [u8], until: Instant) -> Option<Self> {
        let is_by_main = space(main) != space(base);
        let start = space(if is_by_main { main } else { ours });
        let [base, main, ours] = [base, main, ours].map(Tokens::of);
        let (base, main, ours) = (base?, main?, ours?);
        let to_main = aligned(&base.all, &main.all, until)?;
        // Main has changed the space between two old words. Nobody can tell where
        // that belongs in a line with other words.
        let follows = to_main.new.windows(2).enumerate().filter_map(|(at, new)| {
            let (one, other) = (new[0]?, new[1]?);
            (one + 1 == other).then_some((at + 1, other))
        });
        for (old, new) in follows {
            if base.spaces[old] != main.spaces[new] {
                return None;
            }
        }
        Some(Self {
            by_main: to_main.gaps(),
            by_us: aligned(&base.all, &ours.all, until)?.gaps(),
            base,
            main,
            ours,
            start,
        })
    }

    /// Whether the line has both changes and nothing else.
    pub fn are_in(&self, now: &[u8]) -> bool {
        if space(now) != self.start {
            return false;
        }
        let Some(now) = Tokens::of(now) else {
            return false;
        };
        let joined = Line::new(self).joined(&now.all);
        joined.is_some_and(|joined| {
            let texts = joined.iter().map(|token| token.text);
            texts.eq(now.all.iter().copied()) && self.has_spaces(&joined, &now)
        })
    }

    /// The space between two tokens is as main has it, or as we have it if only we
    /// have changed it. If no side has them next to each other, it is free.
    fn has_spaces(&self, joined: &[Token<'a>], now: &Tokens<'_>) -> bool {
        let follows = |one: Option<usize>, other: Option<usize>| {
            other.filter(|other| one.is_some_and(|one| one + 1 == *other))
        };
        let mut pairs = joined.windows(2).zip(&now.spaces[1..]);
        pairs.all(|(pair, now)| {
            let (one, other) = (pair[0], pair[1]);
            let base = follows(one.base, other.base).map(|at| self.base.spaces[at]);
            let main = follows(one.main, other.main).map(|at| self.main.spaces[at]);
            let ours = follows(one.ours, other.ours).map(|at| self.ours.spaces[at]);
            let expected = if main.is_none() || (ours.is_some() && main == base) {
                ours
            } else {
                main
            };
            expected.is_none_or(|expected| expected == *now)
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Main,
    Ours,
}

/// What was changed since the last token that both sides have kept.
#[derive(Clone, Copy)]
struct Last {
    side: Side,
    has_added: bool,
    /// Whatever comes next belongs to another entry of a list.
    ends_entry: bool,
    /// It has no comment or string, and each bracket or entry in it is whole.
    is_plain: bool,
}

/// The joined line as far as it is known.
#[derive(Clone)]
struct Line<'a, 'b> {
    both: &'b Both<'a>,
    tokens: Vec<Token<'a>>,
    last: Option<Last>,
    /// We have begun or ended a comment or a string. What comes after it can mean
    /// something else.
    has_our_sign: bool,
}

impl<'a, 'b> Line<'a, 'b> {
    fn new(both: &'b Both<'a>) -> Self {
        Self {
            both,
            tokens: Vec::new(),
            last: None,
            has_our_sign: false,
        }
    }

    /// `now` only says which of two additions at the same place comes first.
    fn joined(mut self, now: &[&[u8]]) -> Option<Vec<Token<'a>>> {
        let both = self.both;
        let mut by_main = both.by_main.iter().peekable();
        let mut by_us = both.by_us.iter().peekable();
        let (mut at, mut main, mut ours) = (0, 0, 0);
        loop {
            let one = by_main.next_if(|(old, _)| old.start == at);
            let other = by_us.next_if(|(old, _)| old.start == at);
            let mut end = at;
            for (old, _) in one.iter().chain(&other) {
                end = end.max(old.end);
            }
            match (one, other) {
                (None, None) if at == both.base.all.len() => return Some(self.tokens),
                (None, None) => {
                    self.tokens.push(Token {
                        text: both.base.all[at],
                        base: Some(at),
                        main: Some(main),
                        ours: Some(ours),
                    });
                    self.last = None;
                    end = at + 1;
                }
                (Some(one), Some(other)) if both.is_same(one, other) => self.add_same(one, other),
                (Some(one), Some(other)) => match (one.0.is_empty(), other.0.is_empty()) {
                    (true, true) => self = self.with_both(one, other, now)?,
                    (true, false) => {
                        self.add(Side::Main, one)?;
                        self.add(Side::Ours, other)?;
                    }
                    (false, true) => {
                        self.add(Side::Ours, other)?;
                        self.add(Side::Main, one)?;
                    }
                    (false, false) => return None,
                },
                (Some(one), None) => self.add(Side::Main, one)?,
                (None, Some(other)) => self.add(Side::Ours, other)?,
            }
            let mut next = by_main.peek().into_iter().chain(by_us.peek());
            if next.any(|(old, _)| old.start < end) {
                return None;
            }
            // Whatever a side hasn't changed here is there too.
            let after = |gap: Option<&Gap>, side: usize| match gap {
                Some((old, new)) => new.end + (end - at - old.len()),
                None => side + (end - at),
            };
            (main, ours) = (after(one, main), after(other, ours));
            at = end;
        }
    }

    /// Both have added something at the same place. In a list, it doesn't matter
    /// which one comes first.
    fn with_both(&self, one: &Gap, other: &Gap, now: &[&[u8]]) -> Option<Self> {
        let orders = [
            [(Side::Main, one), (Side::Ours, other)],
            [(Side::Ours, other), (Side::Main, one)],
        ];
        let mut lines = orders.into_iter().filter_map(|[first, second]| {
            let mut line = self.clone();
            line.add(first.0, first.1)?;
            let mut next = line.clone();
            if next.add(second.0, second.1).is_none() {
                // Two that were added to an empty list need a new comma.
                let place = one.0.start;
                let base = &self.both.base.all;
                let is_empty = place > 0
                    && is_one_of(base[place - 1], b"([{")
                    && base.get(place).is_some_and(|next| is_one_of(next, b")]}"));
                if !is_empty {
                    return None;
                }
                line.tokens.push(Token {
                    text: b",",
                    base: None,
                    main: None,
                    ours: None,
                });
                if let Some(last) = &mut line.last {
                    last.ends_entry = true;
                }
                line.add(second.0, second.1)?;
                next = line;
            }
            Some(next)
        });
        lines.find(|line| {
            let new = &line.tokens[self.tokens.len()..];
            let now = now.iter().skip(self.tokens.len()).take(new.len());
            new.iter().map(|token| token.text).eq(now.copied())
        })
    }

    fn add_same(&mut self, one: &Gap, other: &Gap) {
        for (main, ours) in one.1.clone().zip(other.1.clone()) {
            self.tokens.push(Token {
                text: self.both.main.all[main],
                base: None,
                main: Some(main),
                ours: Some(ours),
            });
        }
        self.last = None;
    }

    /// `None` if nobody can tell what the two changes are together.
    fn add(&mut self, side: Side, (old, new): &Gap) -> Option<()> {
        let from = match side {
            Side::Main => &self.both.main,
            Side::Ours => &self.both.ours,
        };
        let added = &from.all[new.clone()];
        let deleted = &self.both.base.all[old.clone()];
        let has_sign = has_sign(added) || has_sign(deleted);
        // Without its comma, an entry is a part of the one next to it.
        let is_plain = !has_sign && is_balanced(deleted) && *deleted != [b","];
        let edits = || [deleted, added].into_iter().filter(|edit| !edit.is_empty());
        if side == Side::Main && self.has_our_sign {
            return None;
        }
        if let Some(last) = self.last.filter(|last| last.side != side) {
            // What one side has added belongs to a word next to it, and the other
            // side may have taken that word out.
            let are_deletions = !last.has_added && added.is_empty();
            let begins_entry = edits().all(|edit| edit.first() == Some(&&b","[..]));
            let is_list = last.is_plain && is_plain && (last.ends_entry || begins_entry);
            if are_deletions || !is_list {
                return None;
            }
        }
        self.has_our_sign |= side == Side::Ours && has_sign;
        for at in new.clone() {
            let (main, ours) = match side {
                Side::Main => (Some(at), None),
                Side::Ours => (None, Some(at)),
            };
            self.tokens.push(Token {
                text: from.all[at],
                base: None,
                main,
                ours,
            });
        }
        self.last = Some(Last {
            side,
            has_added: !added.is_empty(),
            ends_entry: edits().all(|edit| edit.last() == Some(&&b","[..])),
            is_plain,
        });
        Some(())
    }
}

impl Both<'_> {
    fn is_same(&self, one: &Gap, other: &Gap) -> bool {
        let (main, ours) = (one.1.clone(), other.1.clone());
        one.0 == other.0 && self.main.all[main] == self.ours.all[ours]
    }
}

fn space(line: &[u8]) -> &[u8] {
    &line[..line.len() - line.trim_ascii_start().len()]
}

fn is_one_of(token: &[u8], signs: &[u8]) -> bool {
    token.len() == 1 && signs.contains(&token[0])
}

/// Whether each bracket is there together with its other half.
fn is_balanced(tokens: &[&[u8]]) -> bool {
    let mut open = Vec::new();
    tokens.iter().all(|token| match token {
        [sign @ (b'(' | b'[' | b'{')] => {
            open.push(*sign);
            true
        }
        [b')'] => open.pop() == Some(b'('),
        [b']'] => open.pop() == Some(b'['),
        [b'}'] => open.pop() == Some(b'{'),
        _ => true,
    }) && open.is_empty()
}

/// Whether a comment or a string can begin or end here, in whatever language.
fn has_sign(tokens: &[&[u8]]) -> bool {
    tokens.iter().any(|token| is_one_of(token, b"#%/\"'`;"))
        || tokens.windows(2).any(|pair| pair == [b"-", b"-"])
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn joined([base, main, ours, now]: [&str; 4]) -> bool {
        let [base, main, ours] = [base, main, ours].map(str::as_bytes);
        let soon = Instant::now() + Duration::from_secs(60);
        let both = Both::of(base, main, ours, soon);
        both.is_some_and(|both| both.are_in(now.as_bytes()))
    }

    #[test]
    fn a_line_with_both_changes_is_right() {
        for versions in [
            ["f(a)", "f(a, m)", "f(a, o)", "f(a, o, m)"],
            ["f(a)", "f(a, m)", "f(a, o)", "f(a, m, o)"],
            ["f()", "f(m)", "f(o)", "f(o, m)"],
            ["f(a, b)", "f(a)", "f(a, b, c)", "f(a, c)"],
            ["log(a).at(b)", "at(b)", "log(a).at(s(b))", "at(s(b))"],
            ["use .a(b)", "use ..a(b)", "use .a(b, o)", "use ..a(b, o)"],
            [" f(a)", " f(a, m)", "  f(a)", "  f(a, m)"],
            [" f(a)", "  f(a, m)", "f(a)", "  f(a, m)"],
            // At two places of the line, or the same at one.
            ["if (a)", "if (!a)", "if (!a && b)", "if (!a && b)"],
            ["f(a)", "f(a, m)", "f(o, a)", "f(o, a, m)"],
            ["c = 3;", "c = 30;", "c = 3; # why", "c = 30; # why"],
            ["f(a)", "f(a, m)", "f(a + o)", "f(a + o, m)"],
            // One side has taken out something of a list, right next to it.
            ["f(a, b, c)", "f(a, b, -c)", "f(a, c)", "f(a, -c)"],
            ["f(a, b)", "f(a.s(), b)", "f(a)", "f(a.s())"],
            ["f(a, b)", "f(a, b, m)", "f(a, o)", "f(a, o, m)"],
        ] {
            assert!(joined(versions), "{versions:?}");
        }
    }

    #[test]
    fn any_other_line_is_not() {
        for versions in [
            // Main's words, but as a comment or in another sense.
            ["c = 3", "c = 30", "c = 3 + x", "c = 3 + x # 30"],
            ["c = 3", "c = 30", "c = 3 + x", "c = 3 + 30"],
            ["f(a)", "f(a, m)", "f(a) // o", "// f(a, m) o"],
            ["f(a)", "f(a, m)", "f(a) // o", "f(a) // o, m"],
            ["f(a)", "f(a, m)", "f(a, o)", "!f(a, m, o)"],
            ["f(a)", "f(a, m, n)", "f(a, o)", "f(a, o, n, m)"],
            ["f(a)", "f(a, m)", "f(a, o)", "f(a, m, m, o)"],
            [" f(a)", " f(a, m)", " f(a, o)", "f(a, m, o)"],
            // Each has taken out something else, and nobody can tell which comma.
            ["f(a, b, c)", "f(a, b)", "f(a, c)", "f(a)"],
            ["f(a, b, c, d)", "f(a, c, d)", "f(a, b, d)", "f(a, d)"],
            // One change is missing.
            ["f(a)", "f(a, m)", "f(a, o)", "f(a,o)"],
            ["f(a, b)", "f(a)", "f(a, b, o)", "f(a, b,o)"],
            ["f(a)", "f(a, m)", "f(a, o)", "f(a,m)"],
            // Main has taken out a comma.
            ["x = (1,)", "x = (1)  # one", "y = (1,)", "y = (1,)  # one"],
            [
                r#"x = ["a", "b"]"#,
                r#"x = ["a" "b"] + z"#,
                r#"y = ["a", "b"]"#,
                r#"y = ["a", "b"] + z"#,
            ],
            ["p = {1,}", "p = {1}$", "q = {1,}", "q = {1,}$"],
            // A comma of nobody.
            ["x = 1", "x = 1 * m", "x = 1 + o", "x = 1 + o * m,"],
            ["x = 1", "x = 1 - m", "x = 1 + o", "x = 1 + o, - m"],
            ["x = f(1)", "x = f(1, m)", "x = f(1, o)", "x = f(1, o, m),"],
            // Both have put something in the same place.
            ["c = 1", "c = 5", "c = 3", "c = 3, 5"],
            ["f(a)", "f(m)", "f(o)", "f(o, m)"],
            ["f(a)", "f(m)", "f(o,)", "f(o, m)"],
            ["a b c", "x c", "a y", "x c"],
            // Each has taken out one of two words, and nobody can tell what is left.
            ["x a b y", "x b y", "x a y", "x y"],
            // Main's text can end somewhere else.
            ["f(a)", "f(a, 'm')", "f(a, o)", "f(a, o, 'm')"],
            // Both have added something at one place, without a comma.
            ["r = 3", "r = 3 * m", "r = 3  # o", "r = 3  # o * m"],
            ["u = h", "u = h + p", "u = h + \"/a\"", "u = h + \"/a + p\""],
            ["if a:", "if not a:", "if b or a:", "if not b or a:"],
            ["f(a)", "f(-a)", "f(b + a)", "f(-b + a)"],
            ["f(a)", "f(a, m)", "f(a + o)", "f(a, m + o)"],
            ["c = 3", "c = 30", "c = 3  # why", "c = 30  # why"],
            // Main's change is in our comment, or in our text.
            [
                "x = a + b",
                "x = a + b + m",
                "x = a # + b",
                "x = a # + b + m",
            ],
            ["f(a, b)", "f(a, b, m)", "f(a, 'b)", "f(a, 'b, m)"],
            // Main's change belongs to a word that we have taken out.
            ["if a and b:", "if not a and b:", "if b:", "if not b:"],
            ["x = b + c", "x = -b + c", "x = c", "x = -c"],
            ["if a and b:", "if a and b(m):", "if a:", "if a(m):"],
            ["f(a, b)", "f(a, b.m())", "f(a)", "f(a.m())"],
            ["f(a, b)", "f(a, b * 2)", "f(a)", "f(a * 2)"],
            ["f(a, b)", "f(a, b(m))", "f(a, )", "f(a, (m))"],
            ["f(a, b)", "f(a, b(m))", "f(a, o,)", "f(a, o,(m))"],
            ["g(f(a), b)", "g(f(a, m), b)", "g(a, b)", "g(a, m, b)"],
            ["g(f(a, b), c)", "g(f(a, m, b), c)", "g(a, c)", "g(a, m, c)"],
            ["g(f(a, b), c)", "g(f(a, m, b), c)", "g(b, c)", "g(m, b, c)"],
            ["f(a, b)", "f(a, -b)", "f(a b)", "f(a -b)"],
            // The same with the sides the other way round.
            ["if a and b:", "if b:", "if not a and b:", "if not b:"],
            ["f(a, b)", "f(a)", "f(a, b * 2)", "f(a * 2)"],
            // A comment of TeX.
            ["a b", "a b m", "a % b", "a % b m"],
            // Twice.
            ["if (a)", "if (!a)", "if (!a && b)", "if (!!a && b)"],
            // Main's space is gone.
            ["X = 1", "X=1 # m", "Y = 1", "Y = 1 # m"],
            ["X = 1", "X=1 # m", "Y = 1", "Y =1 # m"],
            ["a:1", "a: 1 # m", "b:1", "b:1 # m"],
            ["s = 'a b'", "s = 'a  b' + m", "t = 'a b'", "t = 'a b' + m"],
            [
                "f(a, b)",
                "f(a, 'm  n', b)",
                "f(a, b, o)",
                "f(a, 'm n', b, o)",
            ],
        ] {
            assert!(!joined(versions), "{versions:?}");
        }
        let long = "a ".repeat(MOST + 1);
        assert!(!joined(["a", &long, "a o", &(long.clone() + "o")]));
    }

    #[test]
    fn long_lines_and_those_that_take_long_are_not_compared() {
        let soon = Instant::now() + Duration::from_secs(60);
        let of = |base: &str, until| {
            let main = format!("{base}, m");
            let ours = format!("{base}, o");
            Both::of(base.as_bytes(), main.as_bytes(), ours.as_bytes(), until).is_some()
        };
        assert!(of("a", soon) && of(&"a".repeat(LONGEST - 3), soon));
        assert!(!of("a", Instant::now()) && !of(&"a".repeat(LONGEST), soon));
    }
}

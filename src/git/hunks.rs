//! Reads a text that Git has merged with both sides and the old lines of each
//! conflict in it.

/// Hardly any text has such long marks by itself. For one that does, they are
/// made longer.
pub(super) const MARK: usize = 64;

/// The lines of a text, without their ends.
pub(super) type Lines<'a> = Vec<&'a [u8]>;

/// A part of a merged text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Part<'a> {
    /// Both sides agree, or only one has changed it.
    Clean(Lines<'a>),
    Conflict(Hunk<'a>),
}

/// The lines of one conflict.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Hunk<'a> {
    pub ours: Lines<'a>,
    pub base: Lines<'a>,
    pub main: Lines<'a>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum At {
    Clean,
    Ours,
    Base,
    Main,
}

pub(super) fn lines(text: &[u8]) -> Lines<'_> {
    if text.is_empty() {
        return Vec::new();
    }
    let text = text.strip_suffix(b"\n").unwrap_or(text);
    text.split(|byte| *byte == b'\n').collect()
}

/// Whether each line that looks like a mark of this length is one. `ours` is the
/// name that Git was given for our side, so no text has it by itself.
pub(super) fn is_clear(text: &[u8], length: usize, ours: &str) -> bool {
    let marks = lines(text)
        .into_iter()
        .filter(|line| mark(line, length).is_some());
    let marks: Vec<&[u8]> = marks.collect();
    let begin = [&b"<".repeat(length), &b" "[..], ours.as_bytes()].concat();
    let conflicts = marks.iter().filter(|line| line.starts_with(&begin));
    marks.len() == 4 * conflicts.count()
}

/// How many signs the longest line has that could be a mark.
pub(super) fn longest_mark(text: &[u8]) -> usize {
    let marks = lines(text).into_iter().filter_map(|line| {
        let sign = line.first().filter(|sign| b"<|=>".contains(sign))?;
        Some(line.iter().take_while(|byte| *byte == sign).count())
    });
    marks.max().unwrap_or(0)
}

/// `length` is that of the marks.
pub(super) fn parts(text: &[u8], length: usize) -> Vec<Part<'_>> {
    let mut parts = Vec::new();
    let (mut clean, mut hunk, mut at) = (Vec::new(), Hunk::default(), At::Clean);
    for line in lines(text) {
        at = match (at, mark(line, length)) {
            (At::Clean, Some(b'<')) => {
                parts.push(Part::Clean(std::mem::take(&mut clean)));
                At::Ours
            }
            (At::Ours, Some(b'|')) => At::Base,
            (At::Ours | At::Base, Some(b'=')) => At::Main,
            (At::Main, Some(b'>')) => {
                parts.push(Part::Conflict(std::mem::take(&mut hunk)));
                At::Clean
            }
            _ => {
                match at {
                    At::Clean => clean.push(line),
                    At::Ours => hunk.ours.push(line),
                    At::Base => hunk.base.push(line),
                    At::Main => hunk.main.push(line),
                }
                at
            }
        };
    }
    parts.push(Part::Clean(clean));
    parts
}

pub(super) fn has_conflict(parts: &[Part<'_>]) -> bool {
    parts.iter().any(|part| matches!(part, Part::Conflict(_)))
}

/// All lines, with one side of each conflict.
pub(super) fn with_side<'a>(
    parts: &[Part<'a>],
    side: impl for<'b> Fn(&'b Hunk<'a>) -> &'b Lines<'a>,
) -> Lines<'a> {
    let lines = parts.iter().flat_map(|part| match part {
        Part::Clean(lines) => lines,
        Part::Conflict(hunk) => side(hunk),
    });
    lines.copied().collect()
}

/// The sign that this mark is made of. After it comes a name, but not after the
/// one in the middle.
fn mark(line: &[u8], length: usize) -> Option<u8> {
    let sign = *line.first()?;
    let signs = line.iter().take_while(|byte| **byte == sign).count();
    let rest = &line[signs..];
    let rest = rest.strip_suffix(b"\r").unwrap_or(rest);
    let is_named = rest.first() == Some(&b' ');
    let fits = match sign {
        b'<' | b'>' => is_named,
        b'|' => is_named || rest.is_empty(),
        b'=' => rest.is_empty(),
        _ => false,
    };
    (fits && signs == length).then_some(sign)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conflict_has_two_sides_and_the_old_lines() {
        let mark = |sign: &str| sign.repeat(MARK);
        let text = [
            "1\r",
            &(mark("<") + " aa:x.rs\r"),
            "<<<<<<< one",
            "ours",
            &(mark("|") + " cc"),
            &(mark("|") + "|||| a virtual one"),
            &(mark("=") + "\r"),
            "=======",
            &(mark(">") + " bb"),
            "",
        ];
        let text = text.join("\n");

        let parts = parts(text.as_bytes(), MARK);

        let nested = mark("|") + "|||| a virtual one";
        let hunk = Hunk {
            ours: vec![b"<<<<<<< one", b"ours"],
            base: vec![nested.as_bytes()],
            main: vec![b"======="],
        };
        let expected = [
            Part::Clean(vec![b"1\r"]),
            Part::Conflict(hunk),
            Part::Clean(Vec::new()),
        ];
        assert_eq!(parts, expected);
        assert!(has_conflict(&parts));
        let all = with_side(&parts, |hunk| &hunk.main);
        assert_eq!(all, [&b"1\r"[..], b"======="]);
    }

    #[test]
    fn a_text_can_have_long_marks_by_itself() {
        let marks = ["< aa", "| cc", "=", "> bb"].map(|mark| {
            let (sign, name) = mark.split_at(1);
            sign.repeat(MARK) + name
        });
        let text = marks.join("\n");
        assert!(is_clear(text.as_bytes(), MARK, "aa"));
        assert!(!is_clear(text.as_bytes(), MARK, "ab"));
        let title = format!("{text}\nTitle\n{}\n", "=".repeat(MARK));
        assert!(!is_clear(title.as_bytes(), MARK, "aa"));
        let text = format!("Title\n{}\n<<<< {}\n", "=".repeat(70), ">".repeat(90));
        assert_eq!(longest_mark(text.as_bytes()), 70);
        assert_eq!(longest_mark(b"\n"), 0);
    }

    #[test]
    fn the_end_of_the_last_line_counts_for_nothing() {
        assert_eq!(lines(b"a\n\nb"), lines(b"a\n\nb\n"));
        assert_eq!(lines(b"a\n\n"), [&b"a"[..], b""]);
        assert!(lines(b"").is_empty());
    }
}

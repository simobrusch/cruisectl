//! Takes one side of each conflict that a merge has left in a text.

const BEGIN: &[u8] = b"<<<<<<< ";
const MIDDLE: &[u8] = b"=======";
const END: &[u8] = b">>>>>>> ";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    First,
    Second,
}

/// The text with only this side of each conflict between two commits. Other
/// marks are left alone.
pub(super) fn side_of(text: &[u8], [first, second]: [&str; 2], side: Side) -> Vec<u8> {
    // `None` outside of a conflict.
    let mut at = None;
    let mut taken = Vec::new();
    for line in text.split_inclusive(|byte| *byte == b'\n') {
        let words = line.strip_suffix(b"\n").unwrap_or(line);
        let words = words.strip_suffix(b"\r").unwrap_or(words);
        at = match at {
            None if names(words, BEGIN, first) => Some(Side::First),
            Some(Side::First) if words == MIDDLE => Some(Side::Second),
            Some(Side::Second) if names(words, END, second) => None,
            at => {
                if at.is_none_or(|at| at == side) {
                    taken.extend(line);
                }
                at
            }
        };
    }
    taken
}

/// After the commit comes the name of the file, if the sides call it by
/// different ones.
fn names(line: &[u8], mark: &[u8], commit: &str) -> bool {
    let rest = line.strip_prefix(mark);
    let rest = rest.and_then(|name| name.strip_prefix(commit.as_bytes()));
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(b":"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_conflict_of_these_commits_has_two_sides() {
        let text = "1\n<<<<<<< aa\none\n=======\ntwo\n>>>>>>> bb:x.rs\n2\n\
                    <<<<<<< cc\n3\n=======\n>>>>>>> bb\n\
                    <<<<<<< aa\r\n=======\r\n4\r\n>>>>>>> bb\r\n5";
        let side = |side| {
            let text = side_of(text.as_bytes(), ["aa", "bb"], side);
            String::from_utf8(text).expect("text")
        };
        let rest = "2\n<<<<<<< cc\n3\n=======\n>>>>>>> bb\n";
        assert_eq!(side(Side::First), format!("1\none\n{rest}5"));
        assert_eq!(side(Side::Second), format!("1\ntwo\n{rest}4\r\n5"));
    }
}

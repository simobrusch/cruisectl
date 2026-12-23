//! What names say: whether they belong to tests, and what a line declares.

/// Folders of helpers whose names start with `test` in one word.
const HELPERS: [&str; 5] = ["testing", "testutil", "testhelper", "testlib", "testkit"];

/// Words before the name of a function or a type.
const DECLARES: [&str; 13] = [
    "fn",
    "struct",
    "enum",
    "trait",
    "mod",
    "union",
    "class",
    "interface",
    "record",
    "def",
    "function",
    "type",
    "func",
];
/// Words before a bracket that name nothing new.
const NO_TYPE: [&str; 12] = [
    "return", "await", "new", "throw", "else", "yield", "in", "of", "not", "and", "or", "if",
];

/// The parts of `pay_test`, `payTest`, `PayIT` or `pay-test`.
pub(super) fn parts(name: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut before = ' ';
    let mut chars = name.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let next = chars.peek().map_or(' ', |(_, c)| *c);
        let is_capital = c.is_uppercase() && (before.is_lowercase() || next.is_lowercase());
        if !c.is_alphanumeric() {
            parts.push(&name[start..at]);
            start = at + c.len_utf8();
        } else if is_capital && at > start {
            parts.push(&name[start..at]);
            start = at;
        }
        before = c;
    }
    parts.push(&name[start..]);
    parts.retain(|part| !part.is_empty());
    parts
}

/// Whether one part of a name is `test`, so `latest` is none.
pub(super) fn is_of_tests(name: &str) -> bool {
    parts(name).iter().any(|part| is_test(part))
}

pub(super) fn is_test(part: &str) -> bool {
    part.eq_ignore_ascii_case("test") || part.eq_ignore_ascii_case("tests")
}

/// The same for a folder, which can also be one like `testutil`.
pub(super) fn is_folder_of_tests(name: &str) -> bool {
    is_of_tests(name) || HELPERS.iter().any(|start| name.starts_with(start))
}

/// What a line declares: a function, a type or a module. The words of the line
/// have spaces between them.
pub(super) fn declared(line: &str) -> Option<&str> {
    let words: Vec<&str> = line.split(' ').collect();
    let is_name = |word: &&str| word.starts_with(|c: char| c.is_alphanumeric() || c == '_');
    if let Some(at) = words.iter().position(|word| DECLARES.contains(word)) {
        let mut next = at + 1;
        if words[at] == "func" && words.get(next) == Some(&"(") {
            // `func (s *Suite) pay()`
            next = words.iter().position(|word| *word == ")")? + 1;
        }
        return words.get(next).copied().filter(is_name);
    }
    // `public void pay()` of Java: a type, and then the name.
    let open = words.iter().position(|word| *word == "(")?;
    let name = words.get(open.checked_sub(1)?).copied().filter(is_name)?;
    let kind = words.get(open.checked_sub(2)?)?;
    let is_type = (is_name(kind) || matches!(*kind, ">" | "]")) && !NO_TYPE.contains(kind);
    is_type.then_some(name)
}

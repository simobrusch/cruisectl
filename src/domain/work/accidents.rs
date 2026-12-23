//! The parts of an error that differ in each run and say nothing about it.

/// What the folder comes after that is another one in each run.
const TEMPORARY: [&str; 6] = [
    "/var/folders/",
    "/var/tmp/",
    "/tmp/",
    "/_temp/",
    "\\temp\\",
    "\\tmp\\",
];
const UNITS: [&str; 10] = ["ns", "us", "µs", "ms", "sec", "secs", "min", "s", "m", "h"];
/// Files with lines but without a dot.
const PLAIN_FILES: [&str; 5] = ["Makefile", "Dockerfile", "Justfile", "justfile", "Rakefile"];
/// Endings of files that have lines. After anything else, a number is a port or
/// a value.
const ENDINGS: [&str; 48] = [
    "bash", "c", "cc", "clj", "cpp", "cs", "css", "cxx", "dart", "ex", "exs", "go", "gradle", "h",
    "hpp", "hs", "html", "java", "js", "json", "jsx", "kt", "kts", "less", "lua", "m", "md", "mjs",
    "ml", "mm", "php", "pl", "proto", "py", "rb", "rs", "sass", "scala", "scss", "sh", "sql",
    "svelte", "swift", "tf", "toml", "ts", "tsx", "vue",
];
/// The same, written in more than one way or for data.
const MORE_ENDINGS: [&str; 7] = ["cjs", "cts", "mts", "txt", "xml", "yaml", "yml"];
/// What comes before `in` where a program says how long it took itself.
const ENDS: [&str; 11] = [
    "finished",
    "done",
    "ran",
    "completed",
    "failed",
    "passed",
    "built",
    "compiled",
    "tests",
    "test",
    "suites",
];

/// This word, with `#` for each part that is an accident.
pub(super) fn without_accidents(words: &[&str], nth: usize) -> String {
    let word = words[nth];
    let core = core(word);
    let is_timestamp = is_moment(core) || nth < 2 && (is_date(core) || is_time(core));
    if is_timestamp || is_own_duration(words, nth) || is_counted(words, nth) {
        return word.replacen(core, "#", 1);
    }
    let before = nth.checked_sub(1).map_or("", |nth| words[nth]);
    let word = without_address(&without_uuids(word), before);
    without_place(&without_temporary(&word))
}

/// After one of these, a number is what the error is about.
const VALUES: [&str; 18] = [
    "actual",
    "code",
    "error",
    "errno",
    "exit",
    "expected",
    "exception",
    "found",
    "got",
    "hresult",
    "left",
    "result",
    "returned",
    "right",
    "signal",
    "status",
    "value",
    "with",
];

fn core(word: &str) -> &str {
    word.trim_matches(|c: char| c.is_ascii_punctuation() && c != '-')
}

fn plain(word: &str) -> String {
    core(word).to_ascii_lowercase()
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

fn shape(text: &str) -> String {
    let digit = |c: char| if c.is_ascii_digit() { '0' } else { c };
    text.chars().map(digit).collect()
}

/// Such as `2026-12-23`.
fn is_date(core: &str) -> bool {
    shape(core) == "0000-00-00"
}

/// Such as `12:01:59` or `12:01:59.123`.
fn is_time(core: &str) -> bool {
    let is_time_char = |b: u8| b.is_ascii_digit() || b":.,Z+-".contains(&b);
    shape(core).starts_with("00:00:00") && core.bytes().all(is_time_char)
}

/// Such as `2026-12-23T12:01:59Z`.
fn is_moment(core: &str) -> bool {
    let halves = core.split_once('T');
    halves.is_some_and(|(date, time)| is_date(date) && is_time(time))
}

/// How long the program itself took, such as `finished in 1m30s` or `(0.35s)`.
/// A duration in a message is what the error is about.
fn is_own_duration(words: &[&str], nth: usize) -> bool {
    let word = words[nth];
    let before = |back: usize| nth.checked_sub(back).map(|nth| plain(words[nth]));
    let is_unit = |word: &&str| {
        let word = plain(word);
        UNITS.contains(&word.as_str()) || word == "seconds"
    };
    let is_bare = is_decimal(core(word)) && words.get(nth + 1).is_some_and(is_unit);
    if !is_duration(core(word)) && !is_bare {
        return false;
    }
    // `(0.35s)` or `(5.1 s)` at the end of the line.
    let last = words.len() - 1;
    let closes = words[last].ends_with([')', ']']);
    let is_whole = nth == last || is_bare && nth + 1 == last;
    let is_at_end = word.starts_with(['(', '[']) && closes && is_whole;
    let is_said = match before(1).as_deref() {
        Some("in") => before(2).is_some_and(|word| ENDS.contains(&word.as_str())),
        Some("took" | "duration" | "elapsed") => true,
        _ => false,
    };
    is_said || is_at_end
}

fn is_decimal(text: &str) -> bool {
    text.split('.').count() <= 2 && text.split('.').all(is_number)
}

/// Such as `0.35s` or `1m30s`.
fn is_duration(text: &str) -> bool {
    let number = |c: char| c.is_ascii_digit() || c == '.';
    let mut rest = text;
    while !rest.is_empty() {
        let unit = rest.trim_start_matches(number);
        let amount = &rest[..rest.len() - unit.len()];
        let end = unit.find(number).unwrap_or(unit.len());
        if !is_decimal(amount) || !UNITS.contains(&&unit[..end]) {
            return false;
        }
        rest = &unit[end..];
    }
    !text.is_empty()
}

/// The number of a line, a column or a thread, if the words around say so.
fn is_counted(words: &[&str], nth: usize) -> bool {
    let core = core(words[nth]);
    let before = nth.checked_sub(1).map(|nth| plain(words[nth]));
    let after = words.get(nth + 1).map(|word| plain(word));
    let names_it = ["line", "lines", "column", "col", "thread"];
    let is_named = before.is_some_and(|word| names_it.contains(&word.as_str()));
    let is_thread = words[nth].starts_with('(') && after.as_deref() == Some("panicked");
    if is_number(core) {
        return is_named || is_thread;
    }
    let is_place = core
        .split_once(':')
        .is_some_and(|(a, b)| is_number(a) && is_number(b));
    is_place && matches!(after.as_deref(), Some("error" | "warning"))
}

/// Replaces each UUID.
fn without_uuids(word: &str) -> String {
    const LENGTH: usize = 36;
    let is_uuid = |text: &str| {
        let parts: Vec<usize> = text.split('-').map(str::len).collect();
        let is_hex = |b: u8| b.is_ascii_hexdigit() || b == b'-';
        parts == [8, 4, 4, 4, 12] && text.bytes().all(is_hex)
    };
    let found = word.char_indices().find_map(|(at, _)| {
        let text = word.get(at..at + LENGTH)?;
        is_uuid(text).then_some(at)
    });
    match found {
        Some(at) => format!("{}#{}", &word[..at], without_uuids(&word[at + LENGTH..])),
        None => word.to_owned(),
    }
}

/// Replaces an address in the memory, such as `0x7ffee1`, but no value.
fn without_address(word: &str, before: &str) -> String {
    let Some(at) = word.find("0x") else {
        return word.to_owned();
    };
    let rest = word[at + 2..].trim_start_matches(|c: char| c.is_ascii_hexdigit());
    let length = word.len() - at - 2 - rest.len();
    // It may be named in the same word, as in `code=0x80070005`.
    let name = Some(plain(&word[..at])).filter(|name| !name.is_empty());
    let name = name.unwrap_or_else(|| plain(before));
    let is_value = length <= 8 && VALUES.contains(&name.as_str());
    if is_value || length < 6 {
        return word.to_owned();
    }
    format!("{}#{rest}", &word[..at])
}

/// Replaces the folder that is new in each run, but not the file in it.
fn without_temporary(word: &str) -> String {
    let lower = word.to_ascii_lowercase();
    let found = TEMPORARY.iter().find_map(|folder| {
        let known = lower.find(folder)? + folder.len();
        // Here, two more folders and a `T` come before the new one.
        let more = (*folder == TEMPORARY[0]).then(|| lower[known..].find("/t/"));
        Some((known, known + more.flatten().map_or(0, |more| more + 3)))
    });
    let Some((known, start)) = found else {
        return word.to_owned();
    };
    let (known, rest) = (&word[..known], &word[start..]);
    match rest.find(['/', '\\']) {
        Some(end) => format!("{known}#{}", &rest[end..]),
        None => {
            let end = rest
                .find([':', '(', '\'', '"', ',', ')'])
                .unwrap_or(rest.len());
            let (name, after) = rest.split_at(end);
            let is_made_up = !name.contains('.') || name.trim_start_matches('.').starts_with("tmp");
            let name = if is_made_up { "#" } else { name };
            format!("{known}{name}{after}")
        }
    }
}

/// Replaces the line and the column right after a file, such as `a.rs:10:5` or
/// `a.ts(10,5)`.
fn without_place(word: &str) -> String {
    let opens = |(at, c): &(usize, char)| {
        let next = word[at + c.len_utf8()..].chars().next();
        matches!(c, ':' | '(')
            && next.is_some_and(|next| next.is_ascii_digit())
            && is_file(&word[..*at])
    };
    let Some((end, _)) = word.char_indices().find(opens) else {
        return word.to_owned();
    };
    let (file, place) = word.split_at(end);
    let is_place = |c: char| c.is_ascii_digit() || matches!(c, ':' | '(' | ',' | '-');
    let after = place.trim_start_matches(is_place);
    let numbers = &place[..place.len() - after.len()];
    let kept = numbers.chars().fold(file.to_owned(), |kept, c| match c {
        c if !c.is_ascii_digit() => kept + &c.to_string(),
        _ if kept.ends_with('#') => kept,
        _ => kept + "#",
    });
    kept + after
}

fn is_file(text: &str) -> bool {
    let name = text.rsplit(['/', '\\']).next().unwrap_or_default();
    let name = name.trim_start_matches(|c: char| c.is_ascii_punctuation() && c != '.');
    let ending = name
        .rsplit_once('.')
        .map(|(_, ending)| ending.to_ascii_lowercase());
    let is_known = |ending: &str| ENDINGS.contains(&ending) || MORE_ENDINGS.contains(&ending);
    !text.contains("://")
        && (ending.as_deref().is_some_and(is_known) || PLAIN_FILES.contains(&name))
}

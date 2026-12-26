//! Leaves out what looks like a secret, and the names in the paths of a home folder.
//!
//! This is for accidents, such as an agent that quotes its settings. Whoever wants to get a
//! secret past this can. The logins that cruisectl itself has are known, so the engine can
//! look for exactly those.

/// Stands where one was. It does nothing in Markdown.
const HIDDEN: &str = "(hidden)";
/// How tokens of known services begin that no other word has in it.
const CLEAR_TOKENS: [(&str, usize); 12] = [
    ("github_pat_", 20),
    ("ghp_", 20),
    ("ghr_", 20),
    ("glpat-", 16),
    ("xoxa-", 16),
    ("xoxb-", 16),
    ("xoxp-", 16),
    ("xoxr-", 16),
    ("xoxs-", 16),
    ("ATATT", 20),
    ("ATCTT", 20),
    ("AGE-SECRET-KEY-1", 50),
];
/// Others, which count only at the start of a word. Both have the number of characters that
/// come after that at least.
const TOKENS: [(&str, usize); 15] = [
    ("gho_", 20),
    ("ghu_", 20),
    ("ghs_", 20),
    ("xapp-", 16),
    ("sk-", 20),
    ("sk_live_", 16),
    ("rk_live_", 16),
    ("AKIA", 16),
    ("ASIA", 16),
    ("AIza", 30),
    ("npm_", 30),
    ("pypi-", 30),
    ("hf_", 30),
    ("eyJ", 20),
    ("Bearer ", 20),
];
const KEY_START: &str = "-----BEGIN ";
const KEY_NAMES: [&str; 2] = ["PRIVATE KEY-----", "PRIVATE KEY BLOCK-----"];
const KEY_END: &str = "-----END ";
const DASHES: &str = "-----";
/// Where the folders of the users are.
const HOMES: [&str; 4] = ["/home/", "/var/home/", "/Users/", "/mnt/c/Users/"];

/// For a text as somebody wrote it.
pub(super) fn without_secrets(text: &str) -> String {
    without_homes(&without_tokens(&without_keys(text)))
}

/// Also for a text of ours that has foreign parts: it takes nothing but the tokens and
/// passwords themselves.
pub(super) fn without_tokens(text: &str) -> String {
    let mut token_run = Run::default();
    let mut address = Run::default();
    replaced(text, HIDDEN, |at| {
        token(text, at, &mut token_run)
            .or_else(|| password(text, at, &mut address))
            .or_else(|| basic_login(text, at))
    })
}

/// The same text with `~/` for the folder of a user, since its name is often the login.
pub(super) fn without_homes(text: &str) -> String {
    replaced(text, "~/", |at| {
        let before = &text[..at];
        // The path goes on there, or it is a host.
        let is_inside = before.ends_with(['.', '_', '-', '~']) || before.ends_with(":/");
        (is_word_start(before) && !is_inside)
            .then(|| home(&text[at..]))
            .flatten()
    })
}

/// `found` says how much is replaced from a place on.
fn replaced(text: &str, with: &str, mut found: impl FnMut(usize) -> Option<usize>) -> String {
    let mut safe = String::with_capacity(text.len());
    let mut done = 0;
    for (at, _) in text.char_indices() {
        if at < done {
            continue;
        }
        if let Some(size) = found(at) {
            safe += &text[done..at];
            safe += with;
            done = at + size;
        }
    }
    safe + &text[done..]
}

/// Signs that belong together. It is kept, because a long word would otherwise be read again
/// from each place in it. Whoever uses it only goes forward.
#[derive(Default)]
struct Run {
    end: usize,
    /// The last of those that were looked for.
    last: Option<usize>,
}

impl Run {
    fn reach(
        &mut self,
        text: &str,
        at: usize,
        is_part: impl Fn(char) -> bool,
        is_wanted: impl Fn(char) -> bool,
    ) {
        if at < self.end {
            return;
        }
        let rest = &text[at..];
        let end = rest.find(|c| !is_part(c)).unwrap_or(rest.len());
        *self = Self {
            end: at + end,
            last: rest[..end].rfind(is_wanted).map(|last| at + last),
        };
    }
}

/// Whether a word can start after this. Quoted text and addresses have letters there that
/// belong to another sign, such as `\n` and `%3D`.
fn is_word_start(before: &str) -> bool {
    let is_sign = match before.as_bytes() {
        [.., b'\\', b'n' | b'r' | b't'] => true,
        [.., b'%', a, b] => a.is_ascii_hexdigit() && b.is_ascii_hexdigit(),
        _ => false,
    };
    is_sign || !before.ends_with(|c: char| c.is_ascii_alphanumeric())
}

/// How long the token is that starts here.
fn token(text: &str, at: usize, run: &mut Run) -> Option<usize> {
    let of = |tokens: &[(&str, usize)]| {
        let found = tokens
            .iter()
            .find(|(start, _)| text[at..].starts_with(start));
        found.map(|(start, least)| (at + start.len(), *least))
    };
    let known = of(&CLEAR_TOKENS);
    let (from, least) = known.or_else(|| {
        let other = of(&TOKENS);
        other.filter(|_| is_word_start(&text[..at]))
    })?;
    let is_part = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
    run.reach(text, from, is_part, |c| c.is_ascii_digit());
    // A full stop ends the sentence.
    let end = from + text[from..run.end].trim_end_matches('.').len();
    // Words with hyphens have no numbers in most cases.
    let has_number = run.last.is_some_and(|last| last >= from);
    (has_number && end - from >= least).then_some(end - at)
}

/// How long the login of an address is that begins before this.
fn password(text: &str, at: usize, run: &mut Run) -> Option<usize> {
    if !text[..at].ends_with("://") {
        return None;
    }
    let is_part = |c: char| !c.is_whitespace() && !"\"'`<>".contains(c);
    run.reach(text, at, is_part, |c| c == '@');
    // A password can have this sign too, so the last one counts.
    let end = run.last.filter(|last| *last > at)?;
    let host = text[at..run.end].split(['/', '?', '#']).next()?;
    let is_login = match host.split_once('@') {
        // Everybody has this one.
        Some((user, _)) => user != "git",
        // Either a port, or a password that goes on after the slash.
        None => host
            .rsplit_once(':')
            .is_some_and(|(_, port)| port.contains(|c: char| !c.is_ascii_digit())),
    };
    is_login.then_some(end - at)
}

/// How long the login of a request is, as in `Authorization: Basic YTpi`.
fn basic_login(text: &str, at: usize) -> Option<usize> {
    const KIND: &[u8] = b"basic ";
    const HEADER: &[u8] = b"authorization";
    let before = &text.as_bytes()[..at];
    let start = before.len().checked_sub(KIND.len())?;
    if !before[start..].eq_ignore_ascii_case(KIND) {
        return None;
    }
    // Quotes and a colon can stand between them.
    let near = &before[start.saturating_sub(HEADER.len() + 5)..start];
    let mut words = near.windows(HEADER.len());
    if !words.any(|word| word.eq_ignore_ascii_case(HEADER)) {
        return None;
    }
    let end = text[at..].find(|c: char| c.is_whitespace() || "\"'`".contains(c));
    let login = &text[at..end.map_or(text.len(), |end| at + end)];
    let is_word = login.chars().all(|c| c.is_ascii_lowercase());
    (!is_word).then_some(login.len())
}

/// How long the start of a path is that leads to the folder of a user.
fn home(text: &str) -> Option<usize> {
    const ROOT: &str = "/root/";
    if text.starts_with(ROOT) {
        return Some(ROOT.len());
    }
    let named = |start: &str, end: char| {
        let name = text.strip_prefix(start)?;
        let size = name.find(|c: char| !c.is_alphanumeric() && !"._-".contains(c))?;
        let is_folder = size > 0 && name[size..].starts_with(end);
        is_folder.then_some(start.len() + size + 1)
    };
    let drive = text.chars().next().filter(char::is_ascii_alphabetic);
    let folder = HOMES.iter().find_map(|start| named(start, '/'));
    folder.or_else(|| named(&format!(r"{}:\Users\", drive?), '\\'))
}

/// Leaves out private keys, each up to its end or else all that follows.
fn without_keys(text: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(KEY_START) {
        let (before, key) = rest.split_at(at);
        let line = key.lines().next().unwrap_or_default();
        let name = &line[KEY_START.len()..];
        let is_private = name.find(DASHES).is_some_and(|end| {
            let name = &name[..end + DASHES.len()];
            KEY_NAMES.iter().any(|end| name.ends_with(end))
        });
        safe += before;
        if !is_private {
            safe += KEY_START;
            rest = &key[KEY_START.len()..];
            continue;
        }
        safe += HIDDEN;
        let end = key.find(KEY_END).map(|at| &key[at + KEY_END.len()..]);
        rest = end
            .and_then(|end| end.split_once(DASHES))
            .map_or("", |(_, rest)| rest);
    }
    safe + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No scanner for secrets should find one in this file.
    fn made_up(start: &str) -> String {
        format!("{start}{}", "a1B2".repeat(10))
    }

    #[test]
    fn what_looks_like_a_token_is_hidden() {
        for start in [
            "ghp_",
            "gho_",
            "github_pat_",
            "glpat-",
            "sk-ant-",
            "sk-",
            "xoxb-",
            "AKIA",
            "AIza",
            "ATATT3",
            "npm_",
            "hf_",
            "eyJ",
        ] {
            let token = made_up(start);
            assert_eq!(
                without_tokens(&format!("a `{token}`, b")),
                "a `(hidden)`, b",
                "{start}"
            );
            assert_eq!(without_tokens(&format!("KEY={token}")), "KEY=(hidden)");
            assert_eq!(without_tokens(&format!("{token}. B")), "(hidden). B");
        }
        let three = format!("{}.{}.x-_1", made_up("eyJ"), made_up(""));
        assert_eq!(
            without_tokens(&format!("{three} {three}")),
            "(hidden) (hidden)"
        );
        let header = format!("Bearer {}", made_up(""));
        assert_eq!(without_tokens(&header), "(hidden)");
        let age = format!("AGE-SECRET-KEY-1{}", "QQ7".repeat(19));
        assert_eq!(without_tokens(&age), "(hidden)");
    }

    #[test]
    fn a_token_is_found_behind_other_signs() {
        for (start, before) in [
            ("ghp_", "x"),
            ("ghs_", r"\n"),
            ("glpat-", "m"),
            ("sk-", r"\n"),
            ("sk-", r"\t"),
            ("sk-", r"\r"),
            ("hf_", "%3D"),
            ("sk-", "sk-learn, "),
        ] {
            let text = format!("{before}{}", made_up(start));
            assert_eq!(without_tokens(&text), format!("{before}(hidden)"));
        }
        for before in ["%zz", "%3", "n"] {
            let text = format!("{before}{}", made_up("hf_"));
            assert_eq!(without_tokens(&text), text);
        }
    }

    /// Reading each word again from every place in it would take minutes.
    #[test]
    fn a_long_word_is_read_once() {
        for piece in ["sk-", "://a:", "Bearer ", "basic "] {
            let text = piece.repeat(400_000 / piece.len());
            assert_eq!(without_tokens(&text), text, "{piece}");
        }
    }

    #[test]
    fn a_login_in_a_header_is_hidden() {
        for (text, expected) in [
            (
                "'Authorization: Basic YWxleDpwYXNz' b",
                "'Authorization: Basic (hidden)' b",
            ),
            (
                r#"{"authorization": "basic YTpiCg=="}"#,
                r#"{"authorization": "basic (hidden)"}"#,
            ),
        ] {
            assert_eq!(without_tokens(text), expected);
        }
    }

    #[test]
    fn a_home_folder_has_no_name() {
        for (text, expected) in [
            ("/home/alex/a /Users/a.b-c_d/e", "~/a ~/e"),
            ("(/root/a) file:///home/alex/a", "(~/a) file://~/a"),
            (r"C:\Users\alex\a", "~/a"),
            ("/mnt/c/Users/alex/a", "~/a"),
            ("/var/home/alex/a", "~/a"),
            (r"a\n/home/alex/b", r"a\n~/b"),
        ] {
            assert_eq!(without_homes(text), expected);
        }
        for text in [
            "https://a.example/home/alex/a",
            "https://home/alex/a",
            "src/home/page/a",
            "./home/page/a",
            "/home/<name>/a /home//a",
            "the page /home/settings, and /home/",
            "/homes/a/b",
            r"C:\Users",
        ] {
            assert_eq!(without_homes(text), text);
        }
    }

    #[test]
    fn a_password_in_an_address_is_hidden() {
        for (text, expected) in [
            (
                "postgres://shop:pa55@db.example/pay",
                "postgres://(hidden)@db.example/pay",
            ),
            (
                "postgres://shop:p@55/w@db.example/pay",
                "postgres://(hidden)@db.example/pay",
            ),
            (
                "\"redis://:p/w1@a.example\", b@c",
                "\"redis://(hidden)@a.example\", b@c",
            ),
            (
                "https://a1B2@git.example/x",
                "https://(hidden)@git.example/x",
            ),
            (
                "http://a.example:80/@b/c http://a.example/@b",
                "http://a.example:80/@b/c http://a.example/@b",
            ),
            ("x://a:b@c x://d:e@f", "x://(hidden)@c x://(hidden)@f"),
            ("https://:x@a.example", "https://(hidden)@a.example"),
            ("https://a.example/x:y@z", "https://a.example/x:y@z"),
            ("ssh://git@a.example", "ssh://git@a.example"),
            ("<x://a:b@c>d@e", "<x://(hidden)@c>d@e"),
            ("x://a:b@c'd@e", "x://(hidden)@c'd@e"),
            ("http://a:1 b@c", "http://a:1 b@c"),
        ] {
            assert_eq!(without_tokens(text), expected);
        }
    }

    #[test]
    fn a_private_key_is_hidden_up_to_its_end() {
        let dashes = "-----";
        let start = format!("{dashes}BEGIN RSA PRIVATE KEY{dashes}\nabc\n");
        let end = format!("{dashes}END RSA PRIVATE KEY{dashes}");
        assert_eq!(
            without_secrets(&format!("a {start}{end} b")),
            "a (hidden) b"
        );
        assert_eq!(without_secrets(&format!("a {start}")), "a (hidden)");
        assert_eq!(
            without_secrets(&format!("{start}{end}{start}{end}")),
            "(hidden)(hidden)"
        );
        let whole = format!(
            "{dashes}BEGIN PGP PRIVATE KEY BLOCK{dashes}\nabc\n{dashes}END PGP PRIVATE KEY BLOCK{dashes}"
        );
        assert_eq!(without_secrets(&whole), "(hidden)");
        let public = format!("{dashes}BEGIN PUBLIC KEY{dashes} the PRIVATE KEY{dashes}");
        assert_eq!(without_secrets(&public), public);
    }

    #[test]
    fn other_words_stay() {
        for text in [
            "",
            "risk-free-and-very-long-name-1",
            "sk-learn-with-a-very-long-name",
            "ghp_short1",
            "AKIAx",
            "risk-a1B2a1B2a1B2a1B2a1B2",
            "hf_1-sk-learnwithaverylongname",
            // Words and names can end like the start of a token.
            "weighs_correctly_in_2_different_units",
            "raghu_and_anna_pay_with_2_cards",
            "sorgho_and_other_grain_in_2_sizes",
            "linuxapp-with-cards-version-2",
            "Authorization: Basic authentication",
            "Basic a1B2a1B2a1B2",
            "authorization: a, b, c, d, e, f, g, and Basic A1",
            "a -----BEGIN b",
            "Bearer of good news, 1",
        ] {
            assert_eq!(without_secrets(text), text);
        }
    }
}

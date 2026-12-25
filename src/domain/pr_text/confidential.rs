//! Leaves out what looks like a secret.
//!
//! This is for accidents, such as an agent that quotes its settings. Whoever wants to get a
//! secret past this can. The logins that cruisectl itself has are known, so the engine can
//! look for exactly those.

/// Stands where one was. It does nothing in Markdown.
const HIDDEN: &str = "(hidden)";
/// How tokens of known services begin, and how many characters come after that at least.
const TOKENS: [(&str, usize); 26] = [
    ("github_pat_", 20),
    ("ghp_", 20),
    ("gho_", 20),
    ("ghu_", 20),
    ("ghs_", 20),
    ("ghr_", 20),
    ("glpat-", 16),
    ("sk-", 20),
    ("sk_live_", 16),
    ("rk_live_", 16),
    ("xoxa-", 16),
    ("xoxb-", 16),
    ("xoxp-", 16),
    ("xoxr-", 16),
    ("xoxs-", 16),
    ("xapp-", 16),
    ("AKIA", 16),
    ("ASIA", 16),
    ("AIza", 30),
    ("ATATT", 20),
    ("ATCTT", 20),
    ("npm_", 30),
    ("pypi-", 30),
    ("hf_", 30),
    ("eyJ", 20),
    ("Bearer ", 20),
];
const KEY_START: &str = "-----BEGIN ";
const KEY_NAME: &str = "PRIVATE KEY-----";
const KEY_END: &str = "-----END ";
const DASHES: &str = "-----";

/// For a text as somebody wrote it.
pub(super) fn without_secrets(text: &str) -> String {
    without_tokens(&without_keys(text))
}

/// Also for a text of ours that has foreign parts: it takes nothing but the tokens and
/// passwords themselves.
pub(super) fn without_tokens(text: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    let mut done = 0;
    for (at, _) in text.char_indices() {
        if at < done {
            continue;
        }
        let is_start = !text[..at].ends_with(|c: char| c.is_ascii_alphanumeric());
        let found = is_start.then(|| token(&text[at..])).flatten();
        let found = found.or_else(|| password(&text[..at], &text[at..]));
        if let Some(size) = found {
            safe += &text[done..at];
            safe += HIDDEN;
            done = at + size;
        }
    }
    safe + &text[done..]
}

/// How long the token at the start is.
fn token(text: &str) -> Option<usize> {
    TOKENS.iter().find_map(|(start, least)| {
        let rest = text.strip_prefix(start)?;
        let is_part = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
        let end = rest.find(|c| !is_part(c)).unwrap_or(rest.len());
        // A full stop ends the sentence.
        let part = rest[..end].trim_end_matches('.');
        // Words with hyphens have no numbers in most cases.
        let is_token = part.len() >= *least && part.contains(|c: char| c.is_ascii_digit());
        is_token.then_some(start.len() + part.len())
    })
}

/// How long the user and the password of an address are that begins before this.
fn password(before: &str, text: &str) -> Option<usize> {
    if !before.ends_with("://") {
        return None;
    }
    let end = text.find(|c: char| c.is_whitespace() || "@/".contains(c))?;
    let is_password = text[end..].starts_with('@') && text[..end].contains(':');
    is_password.then_some(end)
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
            name.ends_with(KEY_NAME)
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
    }

    #[test]
    fn a_password_in_an_address_is_hidden() {
        for (text, expected) in [
            (
                "postgres://shop:pa55@db.example/pay",
                "postgres://(hidden)@db.example/pay",
            ),
            ("https://:x@a.example", "https://(hidden)@a.example"),
            ("https://a.example/x:y@z", "https://a.example/x:y@z"),
            ("ssh://git@a.example", "ssh://git@a.example"),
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
            "xghp_a1B2a1B2a1B2a1B2a1B2",
            "a -----BEGIN b",
            "Bearer of good news, 1",
        ] {
            assert_eq!(without_secrets(text), text);
        }
    }
}

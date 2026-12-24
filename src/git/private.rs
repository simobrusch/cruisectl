//! Files that look like a key or a login. They never get into a commit by
//! themselves. This finds what lies there by mistake, not what someone hides.

use std::ffi::OsStr;
use std::path::Path;

use super::aside::original;

const NAMES: [&str; 9] = [
    ".env",
    ".git-credentials",
    ".htpasswd",
    ".netrc",
    ".pypirc",
    "id_dsa",
    "id_ecdsa",
    "id_ed25519",
    "id_rsa",
];
const ENDS: [&str; 7] = ["jks", "kdbx", "key", "keystore", "p12", "pfx", "ppk"];
/// After `.env.`: these show others what to fill in.
const EXAMPLES: [&str; 5] = ["defaults", "dist", "example", "sample", "template"];

/// `start` is the beginning of the content. The name of a rescued file counts as
/// it was before.
pub(super) fn is_private(path: &Path, start: &[u8]) -> bool {
    let name = original(path.file_name().unwrap_or_default());
    let name = name.to_string_lossy().to_lowercase();
    let end = Path::new(&name).extension().and_then(OsStr::to_str);
    let is_example = end.is_some_and(|end| EXAMPLES.contains(&end));
    NAMES.contains(&name.as_str())
        || end.is_some_and(|end| ENDS.contains(&end))
        || (name.starts_with(".env.") && !is_example)
        || has_key(start)
}

/// Looks for the line that such a file begins with, for any kind of key.
fn has_key(text: &[u8]) -> bool {
    text.split(|byte| *byte == b'\n').any(|line| {
        let line = line.trim_ascii();
        line.starts_with(b"-----BEGIN ")
            && (line.ends_with(b"PRIVATE KEY-----") || line.ends_with(b"PRIVATE KEY BLOCK-----"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_content_of_keys_are_known() {
        let is = |path: &str| is_private(Path::new(path), b"");
        for path in [
            ".env",
            "a/.ENV",
            ".env.production",
            ".env.example.local",
            "keys/id_rsa",
            "a.P12",
            "server.key",
            "server.key.cruisectl-1",
            "ID_RSA.cruisectl-12.cruisectl-3",
        ] {
            assert!(is(path), "{path}");
        }
        for path in [
            ".env.example",
            ".env.sample",
            ".env.example.cruisectl-1",
            "server.key.cruisectl-",
            "server.key.cruisectl-x",
            "env",
            "env.rs",
            ".envrc",
            "id_rsa.pub",
            "key",
            "key.rs",
            "a.pem",
        ] {
            assert!(!is(path), "{path}");
        }
        // Put together, or scanners take this file for one with keys.
        let line = |kind: &str| format!("-----BEGIN {kind}-----");
        let has = |text: &str| is_private(Path::new("a.pem"), text.as_bytes());
        assert!(has(&(line("PRIVATE KEY") + "\r\nabc")));
        assert!(has(&(line("PGP PRIVATE KEY BLOCK") + "\n")));
        assert!(has(&format!("x\n{}\n", line("RSA PRIVATE KEY"))));
        assert!(!has(&line("PUBLIC KEY")));
        assert!(!has(&format!("find(\"{}\")", line("PRIVATE KEY"))));
    }
}

//! What a program gets to see of the user's environment: only what is named
//! here. The variables of the outer terminal are not, since they would make
//! programs talk to the wrong one.

use std::env::{join_paths, split_paths};
use std::path::{Path, PathBuf};

/// Where things are, the language, and the way to the network.
const COMMON: [&str; 27] = [
    "HOME",
    "USER",
    "LOGNAME",
    "PATH",
    "SHELL",
    "LANG",
    "LANGUAGE",
    "TZ",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "NODE_EXTRA_CA_CERTS",
    "NODE_USE_SYSTEM_CA",
    "CLAUDE_CONFIG_DIR",
    "COPILOT_CACHE_HOME",
    "COPILOT_HOME",
];
/// All that a system knows. Others that only begin like these are used to bring
/// values through SSH, and those can be secret.
const LANGUAGE: [&str; 13] = [
    "LC_ADDRESS",
    "LC_ALL",
    "LC_COLLATE",
    "LC_CTYPE",
    "LC_IDENTIFICATION",
    "LC_MEASUREMENT",
    "LC_MESSAGES",
    "LC_MONETARY",
    "LC_NAME",
    "LC_NUMERIC",
    "LC_PAPER",
    "LC_TELEPHONE",
    "LC_TIME",
];
/// Who commits.
const NAMES: [&str; 4] = [
    "GIT_AUTHOR_NAME",
    "GIT_AUTHOR_EMAIL",
    "GIT_COMMITTER_NAME",
    "GIT_COMMITTER_EMAIL",
];
/// The way to the desktop, to keys and to logins. Only for the user's own shell.
const SHELL: [&str; 22] = [
    "TMPDIR",
    "EDITOR",
    "VISUAL",
    "PAGER",
    "BROWSER",
    "MANPATH",
    "INFOPATH",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XAUTHORITY",
    "DBUS_SESSION_BUS_ADDRESS",
    "SSH_AUTH_SOCK",
    "XDG_RUNTIME_DIR",
    "XDG_CONFIG_DIRS",
    "XDG_DATA_DIRS",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_CLASS",
    "XDG_SESSION_DESKTOP",
    "XDG_SESSION_ID",
    "XDG_SESSION_TYPE",
    "XDG_SEAT",
    "XDG_VTNR",
];
/// What our own terminal is.
const OURS: [(&str, &str); 3] = [
    ("TERM", "xterm-256color"),
    ("COLORTERM", "truecolor"),
    ("TERM_PROGRAM", "cruisectl"),
];

/// Settings of Git for a shell in a folder where an agent worked. A repo that the
/// agent left in there can't name a monitor then, and a bare one isn't used by
/// accident. That is all: Git still runs what such a repo names as `filter.*`,
/// `diff.external` or `core.pager`.
pub(super) const CAREFUL_GIT: [(&str, &str); 5] = [
    ("GIT_CONFIG_COUNT", "2"),
    ("GIT_CONFIG_KEY_0", "safe.bareRepository"),
    ("GIT_CONFIG_VALUE_0", "explicit"),
    ("GIT_CONFIG_KEY_1", "core.fsmonitor"),
    ("GIT_CONFIG_VALUE_1", "false"),
];

pub(super) type Variables = Vec<(String, String)>;

/// What of these a program gets.
pub(super) fn passed(all: Variables, is_agent: bool) -> Variables {
    let more: &[&str] = if is_agent { &NAMES } else { &SHELL };
    let may_pass =
        |name: &str| LANGUAGE.contains(&name) || COMMON.contains(&name) || more.contains(&name);
    let passed = all.into_iter().filter(|(name, _)| may_pass(name));
    let ours = OURS.map(|(name, value)| (name.into(), value.into()));
    passed.chain(ours).collect()
}

/// Takes the folders out of `PATH` that are in one of these, where an agent could
/// leave a program for the next one, and those that aren't full paths.
pub(super) fn keep_path_out_of(written: &[&Path], variables: &mut Variables) {
    let real = |path: &Path| path.ancestors().find_map(|part| part.canonicalize().ok());
    let written: Vec<_> = written.iter().filter_map(|path| real(path)).collect();
    let is_safe = |folder: &PathBuf| {
        let place = real(folder);
        let is_inside = |written: &PathBuf| {
            folder.starts_with(written)
                || place.as_ref().is_some_and(|one| one.starts_with(written))
        };
        folder.is_absolute() && !written.iter().any(is_inside)
    };
    for (_, value) in variables.iter_mut().filter(|(name, _)| name == "PATH") {
        let safe = join_paths(split_paths(value.as_str()).filter(is_safe));
        *value = safe
            .ok()
            .and_then(|path| path.into_string().ok())
            .unwrap_or_default();
    }
}

/// The names of the user's proxies. A sandbox can't reach them, and their address
/// can hold a login.
pub(super) fn proxies(all: &[(String, String)]) -> Vec<String> {
    let is_proxy = |name: &str| {
        let name = name.to_ascii_lowercase();
        ["http_proxy", "https_proxy", "all_proxy"].contains(&name.as_str())
    };
    let found = all.iter();
    let found = found.filter(|(name, value)| is_proxy(name) && !value.is_empty());
    found.map(|(name, _)| name.clone()).collect()
}

pub(super) fn get<'a>(variables: &'a [(String, String)], name: &str) -> Option<&'a str> {
    let found = variables.iter().find(|(key, _)| key == name);
    found.map(|(_, value)| value.as_str())
}

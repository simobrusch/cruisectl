//! What a program gets to see of the user's environment: only what is named here.

use std::ffi::{OsStr, OsString};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use super::Program;

/// Where things are, the language, and the way to the network.
const COMMON: [&str; 27] = [
    "HOME",
    "USER",
    "LOGNAME",
    "PATH",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TZ",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
    "XDG_RUNTIME_DIR",
    // The way to the keyring, where programs keep their logins.
    "DBUS_SESSION_BUS_ADDRESS",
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
    "TMPDIR",
];

/// Where a program keeps its own settings and its login.
fn own(program: Program) -> &'static [&'static str] {
    match program {
        Program::Claude => &["CLAUDE_CONFIG_DIR"],
        Program::Copilot => &[
            "COPILOT_CACHE_HOME",
            // It can use the login of the GitHub CLI.
            "GH_CONFIG_DIR",
        ],
        Program::OpenCode => &[],
    }
}

/// Variables with another login, another service or fewer safeguards. No
/// program gets them, but the user may wonder why they have no effect.
fn risky(program: Program) -> &'static [&'static str] {
    match program {
        Program::Claude => &[
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "ANTHROPIC_BASE_URL",
            "ANTHROPIC_MODEL",
            "CLAUDE_CODE_OAUTH_TOKEN",
            "CLAUDE_CODE_USE_BEDROCK",
            "CLAUDE_CODE_USE_VERTEX",
            "CLAUDE_CODE_USE_FOUNDRY",
        ],
        Program::Copilot => &[
            "COPILOT_GITHUB_TOKEN",
            "GH_TOKEN",
            "GITHUB_TOKEN",
            "COPILOT_ALLOW_ALL",
            "COPILOT_HOME",
            "COPILOT_ASSISTED_APPROVAL",
            "COPILOT_MODEL",
            "COPILOT_PROVIDER_BASE_URL",
            "COPILOT_PROVIDER_API_KEY",
        ],
        Program::OpenCode => &[
            "ANTHROPIC_API_KEY",
            "OPENAI_API_KEY",
            "OPENROUTER_API_KEY",
            "GEMINI_API_KEY",
            "GOOGLE_GENERATIVE_AI_API_KEY",
            "MISTRAL_API_KEY",
            "GROQ_API_KEY",
            "XAI_API_KEY",
            "DEEPSEEK_API_KEY",
            "GITHUB_TOKEN",
            "AWS_ACCESS_KEY_ID",
            "OPENCODE_API_KEY",
            "OPENCODE_CONFIG",
            "OPENCODE_CONFIG_DIR",
            "OPENCODE_CONFIG_CONTENT",
            "OPENCODE_PERMISSION",
        ],
    }
}

/// Only these of a program's own variables may be passed on because the user
/// says so. Others would take safeguards away.
const LOGINS: [&str; 6] = [
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_SKIP_",
    "CLAUDE_CODE_USE_",
    "COPILOT_GITHUB_TOKEN",
    "COPILOT_PROVIDER_",
    "OPENCODE_API_KEY",
];
/// The start of names that change how a program or its helpers run.
const NEVER: [&str; 13] = [
    "CRUISECTL_",
    "BASH_",
    "BUN_",
    "CLAUDE_",
    "COPILOT_",
    "DYLD_",
    "ENV",
    "GIT_",
    "GITHUB_COPILOT_",
    "LD_",
    "NODE_",
    "OPENCODE_",
    "OTEL_",
];

/// Whether the user may choose to pass this variable on. Our own tokens never
/// are, and neither is a command that would be run.
pub(super) fn may_pass(name: &str) -> bool {
    let name = name.to_uppercase();
    let is_name = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let starts = |list: &[&str]| list.iter().any(|start| name.starts_with(start));
    let is_safe = starts(&LOGINS) || !starts(&NEVER);
    !name.is_empty() && name.chars().all(is_name) && is_safe && !name.ends_with("_COMMAND")
}

/// The variables of the user, by name.
#[derive(Clone, Default)]
pub struct Environment(Vec<(OsString, OsString)>);

impl Environment {
    pub fn of_this_process() -> Self {
        std::env::vars_os().collect()
    }

    pub(super) fn get(&self, name: &str) -> Option<&OsStr> {
        let mut all = self.0.iter();
        all.find(|(key, _)| key == name)
            .map(|(_, value)| value.as_os_str())
    }

    /// The folder that a variable names, or else this one in the home folder.
    pub(super) fn folder(&self, variable: &str, or: &str) -> PathBuf {
        let path = |name| self.get(name).map(PathBuf::from);
        let named = path(variable).filter(|path| path.is_absolute());
        named.unwrap_or_else(|| path("HOME").unwrap_or_default().join(or))
    }

    /// What the program gets. `more` are names that the user agreed to.
    pub(super) fn passed(&self, program: Program, more: &[String]) -> Vec<(OsString, OsString)> {
        let names = COMMON.iter().chain(own(program)).copied();
        let names = names.chain(more.iter().map(String::as_str));
        let values = names.filter_map(|name| Some((name.into(), self.get(name)?.into())));
        values.collect()
    }

    /// What is set and would change the login or the safeguards of the program.
    pub(super) fn left_out(&self, program: Program, passed: &[String]) -> Vec<&'static str> {
        let is_set = |name: &str| self.get(name).is_some_and(|value| !value.is_empty());
        let is_passed = |name: &str| passed.iter().any(|other| other == name);
        let names = risky(program).iter().copied();
        names
            .filter(|name| is_set(name) && !is_passed(name))
            .collect()
    }

    pub(super) fn has_proxy(&self) -> bool {
        let names = [
            "http_proxy",
            "HTTP_PROXY",
            "all_proxy",
            "ALL_PROXY",
            "https_proxy",
            "HTTPS_PROXY",
        ];
        let mut values = names.iter().filter_map(|name| self.get(name));
        values.any(|value| !value.is_empty())
    }

    /// The full path of the program. Relative folders in `PATH` don't count.
    pub(super) fn find(&self, program: Program) -> Option<PathBuf> {
        let folders = std::env::split_paths(self.get("PATH")?);
        let files = folders.map(|folder| folder.join(program.command()));
        let mut files = files.filter(|file| file.is_absolute());
        files.find(|file| {
            let metadata = file.metadata();
            metadata.is_ok_and(|data| data.is_file() && data.permissions().mode() & 0o111 != 0)
        })
    }
}

impl FromIterator<(OsString, OsString)> for Environment {
    fn from_iter<T: IntoIterator<Item = (OsString, OsString)>>(variables: T) -> Self {
        Self(variables.into_iter().collect())
    }
}

/// Tells the user which login is used, if they may expect another one.
pub fn note(program: Program, left_out: &[&'static str]) -> Option<String> {
    if left_out.is_empty() {
        return None;
    }
    let name = program.name();
    let variables = left_out.join(", ");
    Some(format!(
        "{name} only uses its own login. cruisectl doesn't hand on what you set in {variables}."
    ))
}

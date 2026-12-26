//! What a company says about `OpenCode` on this computer. It counts after our settings,
//! so it can take back what we forbid.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use serde_json::Value;

use super::NAME;
use crate::agent::plain;
use crate::clean::clean;

/// The only ones that `OpenCode` reads as settings there.
const FILES: [&str; 2] = ["opencode.json", "opencode.jsonc"];
/// What our rules forbid the agent, at least in part. A question about it would be more.
pub(in crate::agent) const FORBIDDEN: [&str; 3] = ["execute", "read", "edit"];

/// Whether this rule allows no more than ours, if it counts after them.
pub(super) fn is_stricter(rule: &Value) -> bool {
    let action = rule["action"].as_str().unwrap_or("*");
    let is_plain = !action.contains(['*', '?']) && !FORBIDDEN.contains(&action);
    rule["effect"] == "deny" || rule["effect"] == "ask" && is_plain
}

/// Why an agent can't start with the settings in this folder. It reads the files, because
/// `OpenCode` already starts plugins and servers when it is only asked about them. So
/// all that isn't known to be harmless counts as more.
pub(super) fn allows_more(folder: &Path) -> Option<String> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return None,
        Err(_) => return Some(unread(folder)),
    };
    let mut names = Vec::new();
    for entry in entries {
        let Ok(entry) = entry else {
            return Some(unread(folder));
        };
        names.push(entry.file_name());
    }
    names.sort_unstable();
    names.into_iter().find_map(|name| {
        let path = folder.join(&name);
        if !FILES.iter().any(|file| name == *file) {
            return Some(more(&path, None));
        }
        let text = plain::read(&path).ok();
        // Comments aren't understood here, so a file with them isn't read either.
        let settings = text.and_then(|text| serde_json::from_slice::<Value>(&text).ok());
        let Some(Value::Object(settings)) = settings else {
            return Some(unread(&path));
        };
        let mut settings = settings.iter();
        let (key, _) = settings.find(|(key, value)| !is_harmless(key, value))?;
        Some(more(&path, Some(key)))
    })
}

fn is_harmless(key: &str, value: &Value) -> bool {
    let all = |fits: fn(&Value) -> bool| value.as_array().is_some_and(|all| all.iter().all(fits));
    match key {
        "$schema" => true,
        "permissions" => all(is_stricter),
        "policies" => all(|rule| rule["effect"] == "deny"),
        // The same as in our settings.
        "share" => value == "disabled",
        "update" => value == "disable",
        "automations" | "formatter" | "lsp" => value == false,
        _ => false,
    }
}

fn more(path: &Path, key: Option<&str>) -> String {
    let path = clean(&path.display().to_string());
    let what = key.map_or_else(String::new, |key| format!("{:?} in ", clean(key)));
    format!(
        "Your company has settings for {NAME} on this computer, and {what}{path} can allow more \
         than cruisectl does. So the agent didn't start. Choose another AI program."
    )
}

fn unread(path: &Path) -> String {
    let path = clean(&path.display().to_string());
    format!(
        "Your company has settings for {NAME} on this computer, but cruisectl can't read {path}. \
         Nobody knows what they allow, so the agent didn't start. Choose another AI program."
    )
}

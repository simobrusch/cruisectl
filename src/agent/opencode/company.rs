//! What a company may say about `OpenCode` without allowing an agent more than we do.

use serde_json::Value;

use crate::agent::company::Company;

pub(in crate::agent) const COMPANY: Company = Company {
    folder: "opencode",
    files: &["opencode.json", "opencode.jsonc"],
    more_files: None,
    harmless_files: &[],
    placeholders: &["{env:", "{file:"],
    is_harmless,
};
/// What our rules forbid the agent, at least in part. A question about it would be more.
pub(in crate::agent) const FORBIDDEN: [&str; 3] = ["execute", "read", "edit"];

/// Whether this rule allows no more than ours, if it counts after them.
pub(super) fn is_stricter(rule: &Value) -> bool {
    let action = rule["action"].as_str().unwrap_or("*");
    let is_plain = !action.contains(['*', '?']) && !FORBIDDEN.contains(&action);
    rule["effect"] == "deny" || rule["effect"] == "ask" && is_plain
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

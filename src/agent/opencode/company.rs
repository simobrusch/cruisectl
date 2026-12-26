//! What a company may say about `OpenCode` without allowing an agent more than we do.

use serde_json::{Value, json};

use crate::agent::company::{Company, Stop};

pub(in crate::agent) const COMPANY: Company = Company {
    folder: "opencode",
    files: &["opencode.json", "opencode.jsonc"],
    more_files: None,
    harmless_files: &[],
    unfit_files: &[],
    placeholders: &["{env:", "{file:"],
    stop: |key, value| (!is_harmless(key, value)).then(|| Stop::More(key.into())),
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
        "$schema" | "disabled_providers" => true,
        "permissions" => all(is_stricter),
        "policies" => all(|rule| rule["effect"] == "deny"),
        // The same as in our settings, or as without any.
        "share" => value == "disabled",
        "update" => value == "disable",
        "automations" | "formatter" | "lsp" | "snapshots" | "warming"
        // These and the next two have the names of version 1, and still count.
        | "autoshare" | "autoupdate" | "snapshot" => value == false,
        "permission" => is_stricter_in_version_1(value),
        "tools" => value
            .as_object()
            .is_some_and(|tools| tools.values().all(|is_on| is_on == false)),
        _ => false,
    }
}

/// There, the rules are one effect for everything, or one or more for each tool.
fn is_stricter_in_version_1(rules: &Value) -> bool {
    let fits = |action: &str, effect: &Value| {
        // All of them are the right to edit now.
        let is_edit = ["write", "patch", "apply_patch"].contains(&action);
        let action = if is_edit { "edit" } else { action };
        is_stricter(&json!({ "action": action, "effect": effect }))
    };
    match rules {
        Value::Object(rules) => rules.iter().all(|(action, effect)| match effect {
            Value::Object(effects) => effects.values().all(|effect| fits(action, effect)),
            effect => fits(action, effect),
        }),
        effect => fits("*", effect),
    }
}

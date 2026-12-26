//! Takes the key for one service out of the logins of the user for agents.

use serde_json::Value;

/// `logins` is what `opencode auth export` wrote. A login with an account is no key: it
/// is renewed while an agent works, and nobody could say whose the new one is.
pub(super) fn find(logins: &[u8], service: &str) -> Option<String> {
    let logins = read(logins)?;
    let mut keys = logins.iter().filter(|login| {
        login["integrationID"] == service
            && login["value"]["type"] == "key"
            && login["value"]["key"].is_string()
    });
    let last = keys.clone().next_back();
    let chosen = keys.find(|login| login["active"] == true).or(last)?;
    chosen["value"]["key"].as_str().map(String::from)
}

/// Whether all of it was written, and there is a login in it.
pub(super) fn is_complete(logins: &[u8]) -> bool {
    read(logins).is_some_and(|logins| !logins.is_empty())
}

fn read(logins: &[u8]) -> Option<Vec<Value>> {
    serde_json::from_slice(logins).ok()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn login(service: &str, key: &str, is_active: bool) -> Value {
        let value = json!({"type": "key", "key": key});
        json!({"id": "x", "integrationID": service, "active": is_active, "value": value})
    }

    fn found(logins: &Value, service: &str) -> Option<String> {
        find(logins.to_string().as_bytes(), service)
    }

    #[test]
    fn only_the_key_for_this_service_is_found() {
        let account = json!({"integrationID": "openai", "active": true, "value": {
            "type": "oauth", "refresh": "r", "access": "a", "expires": 1,
        }});
        let logins = json!([
            login("anthropic", "old", false),
            login("anthropic", "chosen", true),
            login("anthropic", "new", false),
            account,
            login("openrouter", "first", false),
            login("openrouter", "last", false),
        ]);

        assert_eq!(found(&logins, "anthropic").as_deref(), Some("chosen"));
        assert_eq!(found(&logins, "openrouter").as_deref(), Some("last"));
        for without in ["openai", "opencode", ""] {
            assert_eq!(found(&logins, without), None, "{without}");
        }
    }

    #[test]
    fn a_file_that_is_still_written_is_no_login() {
        let logins = json!([login("openai", "key", true)]).to_string();

        assert!(is_complete(logins.as_bytes()));
        for part in [&logins[..logins.len() - 1], "", "[]", "{}", "null"] {
            assert!(!is_complete(part.as_bytes()), "{part}");
        }
    }
}

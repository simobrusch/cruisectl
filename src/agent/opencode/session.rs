//! What `OpenCode` has saved about a conversation. A run prints neither the rights in
//! there nor what its summaries cost.

use serde_json::Value;

use super::events::tokens;

/// What a conversation has used up.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::agent) struct Total {
    pub dollars: f64,
    pub tokens: u64,
}

impl Total {
    /// `None` if there is less than before, since then one of the two is wrong.
    pub fn since(self, before: Self) -> Option<Self> {
        let dollars = self.dollars - before.dollars;
        let tokens = self.tokens.checked_sub(before.tokens)?;
        (dollars >= 0.0).then_some(Self { dollars, tokens })
    }
}

#[derive(Debug, PartialEq)]
pub(super) enum Session {
    Missing,
    Known {
        total: Total,
        /// We never give a conversation rights of its own. They would win over ours.
        has_rights: bool,
    },
}

/// Reads the answer about the conversation with this ID. `None` if it isn't one.
pub(super) fn read(answer: &str, id: &str) -> Option<Session> {
    let answer: Value = serde_json::from_str(answer.trim()).ok()?;
    if answer["_tag"] == "SessionNotFoundError" {
        return Some(Session::Missing);
    }
    let session = &answer["data"];
    let dollars = session["cost"].as_f64().filter(|cost| *cost >= 0.0)?;
    let has_rights = match &session["permissions"] {
        Value::Null => false,
        Value::Array(rules) => !rules.is_empty(),
        _ => true,
    };
    let tokens = tokens(&session["tokens"])?;
    let total = Total { dollars, tokens };
    (session["id"] == id).then_some(Session::Known { total, has_rights })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const ID: &str = "ses_1";

    fn session() -> Value {
        json!({"data": {
            "id": ID,
            "cost": 0.5,
            "tokens": {"input": 1, "output": 2, "reasoning": 3, "cache": {"read": 4, "write": 5}},
        }})
    }

    fn known(has_rights: bool) -> Session {
        let total = Total {
            dollars: 0.5,
            tokens: 15,
        };
        Session::Known { total, has_rights }
    }

    #[test]
    fn rights_in_a_conversation_are_found() {
        assert_eq!(read(&session().to_string(), ID), Some(known(false)));
        let rule = json!([{"action": "*", "resource": "*", "effect": "allow"}]);
        for (rights, has_rights) in [
            (json!(null), false),
            (json!([]), false),
            (rule, true),
            (json!({"*": "allow"}), true),
        ] {
            let mut session = session();
            session["data"]["permissions"] = rights;
            assert_eq!(read(&session.to_string(), ID), Some(known(has_rights)));
        }
        let missing = "{\"_tag\": \"SessionNotFoundError\"}\n";
        assert_eq!(read(missing, ID), Some(Session::Missing));
    }

    #[test]
    fn what_is_no_answer_is_never_taken_for_one() {
        for (field, value) in [
            ("id", json!("ses_2")),
            ("cost", json!(null)),
            ("cost", json!(-1)),
            ("tokens", json!({})),
        ] {
            let mut session = session();
            session["data"][field] = value;
            assert_eq!(read(&session.to_string(), ID), None, "{session}");
        }
        for text in ["", "[]", "{}", "{\"_tag\": \"ServiceUnavailableError\"}"] {
            assert_eq!(read(text, ID), None, "{text}");
        }
    }

    #[test]
    fn a_total_that_shrinks_is_wrong() {
        let total = |dollars, tokens| Total { dollars, tokens };
        assert_eq!(total(0.5, 9).since(total(0.25, 4)), Some(total(0.25, 5)));
        assert_eq!(total(0.5, 9).since(total(0.75, 9)), None);
        assert_eq!(total(0.5, 9).since(total(0.5, 10)), None);
    }
}

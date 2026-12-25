//! What is in the file of a login, and what of it may be taken back from a step.

use serde_json::Value;

/// All of this lies in here.
const PART: &str = "claudeAiOauth";
/// What comes back when the program has renewed its login. The second token isn't
/// here: nobody can say whose it is without using it up, and with the one of a stranger
/// all later steps would work in the account of that one.
const RENEWED: [&str; 3] = ["accessToken", "expiresAt", "scopes"];
/// No real value is longer, in bytes.
const MOST: usize = 8 * 1024;

/// What a program shows its service. It has no `Debug`, since that is confidential.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Tokens {
    pub access: String,
    pub refresh: String,
}

impl Tokens {
    /// `None` if the file is broken or only half there.
    pub fn read(file: &[u8]) -> Option<Self> {
        let file: Value = serde_json::from_slice(file).ok()?;
        let text = |name: &str| {
            let text = file[PART][name].as_str()?;
            let is_right = (1..=MOST).contains(&text.len())
                && text.bytes().all(|byte| byte.is_ascii_graphic());
            is_right.then(|| text.to_string())
        };
        Some(Self {
            access: text("accessToken")?,
            refresh: text("refreshToken")?,
        })
    }

    /// Whether only the second one is another. No renewal does that, and nobody could
    /// ask whose it is.
    pub fn is_half_of(&self, other: &Self) -> bool {
        self.access == other.access && self.refresh != other.refresh
    }
}

/// The old login with what of the new one may come back. All else stays as it was,
/// also the second token, though the service may not take it any more.
pub(super) fn renewed(old: &[u8], new: &[u8]) -> Option<Vec<u8>> {
    let mut file: Value = serde_json::from_slice(old).ok()?;
    let new: Value = serde_json::from_slice(new).ok()?;
    let part = file.get_mut(PART)?.as_object_mut()?;
    for name in RENEWED {
        let value = &new[PART][name];
        let is_right = match name {
            "scopes" => value
                .as_array()
                .is_some_and(|all| all.iter().all(Value::is_string)),
            "expiresAt" => value.is_u64(),
            _ => value.is_string(),
        };
        if is_right {
            part.insert(name.into(), value.clone());
        }
    }
    let file = serde_json::to_vec(&file).ok()?;
    Tokens::read(&file).map(|_| file)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn file(access: &str, refresh: &str) -> Value {
        json!({
            "claudeAiOauth": {
                "accessToken": access, "refreshToken": refresh, "expiresAt": 1, "scopes": ["one"],
                "subscriptionType": "max",
            },
            "organizationUuid": "shop",
        })
    }

    fn bytes(file: &Value) -> Vec<u8> {
        file.to_string().into_bytes()
    }

    #[test]
    fn only_what_can_be_checked_is_taken_over() {
        let old = file("a", "b");
        let mut new = file("c", "d");
        new["claudeAiOauth"]["expiresAt"] = 2.into();
        let mut expected = new.clone();
        expected["claudeAiOauth"]["refreshToken"] = "b".into();
        new["claudeAiOauth"]["refreshTokenExpiresAt"] = 3.into();
        new["claudeAiOauth"]["subscriptionType"] = "other".into();
        new["claudeAiOauth"]["more"] = "more".into();
        new["organizationUuid"] = "elsewhere".into();
        new["primaryApiKey"] = "made-up".into();
        new["mcpOAuth"] = json!({"server": {"accessToken": "made-up"}});
        let result = renewed(&bytes(&old), &bytes(&new)).expect("a login");
        let result: Value = serde_json::from_slice(&result).expect("JSON");
        assert_eq!(result, expected);

        // Something of another kind stays as it was.
        new["claudeAiOauth"]["expiresAt"] = "soon".into();
        new["claudeAiOauth"]["scopes"] = json!([1]);
        expected["claudeAiOauth"]["expiresAt"] = 1.into();
        let result = renewed(&bytes(&old), &bytes(&new)).expect("a login");
        let result: Value = serde_json::from_slice(&result).expect("JSON");
        assert_eq!(result, expected);
    }

    #[test]
    fn a_broken_login_has_no_tokens() {
        let good = bytes(&file("a", "b"));
        assert!(Tokens::read(&good).is_some());
        for end in 0..good.len() {
            assert!(Tokens::read(&good[..end]).is_none(), "{end}");
        }
        for (access, refresh) in [("", "b"), ("a", ""), ("a b", "c"), ("a\n", "c"), ("ä", "c")] {
            assert!(Tokens::read(&bytes(&file(access, refresh))).is_none());
        }
        let long = "a".repeat(MOST + 1);
        assert!(Tokens::read(&bytes(&file(&long, "b"))).is_none());
    }

    #[test]
    fn a_change_of_only_one_token_is_noticed() {
        let read = |access, refresh| Tokens::read(&bytes(&file(access, refresh))).expect("both");
        let ours = read("a", "b");
        assert!(read("a", "c").is_half_of(&ours));
        assert!(!read("a", "b").is_half_of(&ours) && !read("c", "d").is_half_of(&ours));
    }
}

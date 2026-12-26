//! Reads what is beside a work part by part, so that one damaged part takes no
//! other with it.

use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use super::{Beside, works};

/// How many works have lost something. The user has to hear what that changes.
#[derive(Default)]
pub(super) struct Lost {
    logins: usize,
    others: usize,
}

impl Lost {
    pub fn problems(&self) -> impl Iterator<Item = String> {
        let logins = (self.logins > 0).then(|| {
            format!(
                "Could not read for which GitHub login {} may act. Nothing is sent to GitHub \
                 there until you go on as the login that you have now. A work asks you for that \
                 when it needs it.",
                works(self.logins)
            )
        });
        let others = (self.others > 0).then(|| {
            format!(
                "Could not read some notes about {}, such as what its agent has cost. \
                 What is lost counts as unknown from now on.",
                works(self.others)
            )
        });
        [logins, others].into_iter().flatten()
    }
}

/// Takes the parts out one by one and notes whether it couldn't read one.
struct Reader {
    saved: Map<String, Value>,
    is_damaged: bool,
}

impl Reader {
    /// An older version may not have saved the part, which is no damage.
    fn part<T: DeserializeOwned + Default>(&mut self, name: &str) -> T {
        let Some(value) = self.saved.remove(name) else {
            return T::default();
        };
        serde_json::from_value(value).unwrap_or_else(|_| {
            self.is_damaged = true;
            T::default()
        })
    }
}

impl Beside {
    pub(super) fn read(text: &str, lost: &mut Lost) -> Self {
        let saved = serde_json::from_str(text).ok();
        let is_damaged = saved.is_none();
        let mut reader = Reader {
            saved: saved.unwrap_or_default(),
            is_damaged,
        };
        let me = reader.part("me");
        let is_login_lost = std::mem::replace(&mut reader.is_damaged, is_damaged);
        let beside = Self {
            account: reader.part("account"),
            agent: reader.part("agent"),
            me,
            earlier: reader.part("earlier"),
            prices: reader.part("prices"),
            sent: reader.part("sent"),
            last_run: reader.part("last_run"),
            told: reader.part("told"),
            weakened: reader.part("weakened"),
            check: reader.part("check"),
        };
        lost.logins += usize::from(is_login_lost);
        lost.others += usize::from(reader.is_damaged);
        beside
    }
}

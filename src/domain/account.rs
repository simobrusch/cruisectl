use serde::{Deserialize, Serialize};

/// The account and the board in the settings. What was read from one must not
/// be shown for another.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JiraAccount {
    /// The host name.
    pub site: String,
    pub email: String,
    /// Jira's number of the board.
    pub board: u64,
}

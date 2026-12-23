//! What to do when Jira doesn't let us in.

use crate::ports::{LoginProblem, PortError};

/// The error for this problem, with Jira's own way out of it.
pub(crate) fn refused(problem: LoginProblem) -> PortError {
    let text = match problem {
        LoginProblem::Rejected => {
            "Jira didn't accept this login. The token may be wrong or expired. \
             Create a new one at \
             https://id.atlassian.com/manage-profile/security/api-tokens, \
             then run: cruisectl login jira"
        }
        LoginProblem::MissingScope => {
            "Your Jira token lacks a scope. Create one without scopes at \
             https://id.atlassian.com/manage-profile/security/api-tokens, \
             then run: cruisectl login jira"
        }
        LoginProblem::Blocked => {
            "Jira blocked this login after too many wrong ones. \
             Log in to Jira in your browser once, then try again."
        }
        LoginProblem::NoLicense => {
            "Your account can't use Jira Software. \
             Ask your Jira administrator for access to it."
        }
        LoginProblem::Sso => {
            "Jira wants you to log in through your company first. \
             Do that in your browser once, then try again."
        }
    };
    PortError::Login {
        problem,
        text: text.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_problem_with_the_login_says_what_to_do() {
        for (problem, advice) in [
            (
                LoginProblem::Rejected,
                "Create a new one at https://id.atlassian.com/manage-profile/security/api-tokens, \
             then run: cruisectl login jira",
            ),
            (LoginProblem::MissingScope, "then run: cruisectl login jira"),
            (LoginProblem::Blocked, "in your browser"),
            (LoginProblem::NoLicense, "Ask your Jira administrator"),
            (LoginProblem::Sso, "in your browser"),
        ] {
            let text = refused(problem).to_string();
            assert!(text.contains(advice), "{text}");
        }
    }
}

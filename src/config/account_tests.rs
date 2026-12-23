//! The checks of the Jira account in the settings.

use super::*;

/// The settings of an account, with `rest` on line 4.
fn account(rest: &str) -> String {
    format!("[jira]\nsite = \"example.atlassian.net\"\nemail = \"alex@example.com\"\n{rest}\n")
}

fn board(rest: &str) -> Option<u64> {
    let config = Config::parse(&account(rest), None).expect("should load");
    config.jira.expect("jira").board
}

fn mistake(text: &str) -> (usize, String) {
    let mut problems = Config::parse(text, None).expect_err("should have a mistake");
    assert_eq!(problems.len(), 1, "{problems:?}");
    let problem = problems.remove(0);
    (problem.line, problem.message)
}

#[test]
fn the_board_is_a_number_and_may_be_missing() {
    assert_eq!(board("board = 42"), Some(42));
    assert_eq!(board(""), None);
}

#[test]
fn a_wrong_board_is_explained() {
    for wrong in ["0", "-3", "\"42\"", "4.2", "[42]"] {
        let (line, message) = mistake(&account(&format!("board = {wrong}")));

        assert_eq!(line, 4, "{wrong}");
        assert_eq!(
            message,
            "\"board\" must be the number of a board, like 42. To pick one from a list, \
             remove this line and run: cruisectl setup"
        );
    }
}

#[test]
fn a_wrong_email_is_explained() {
    for wrong in [
        "",
        "alex",
        "@example.com",
        "alex@",
        "a@b@example.com",
        "alex @example.com",
        "alex:x@example.com",
        "alex@example.com\\n",
    ] {
        let text = format!("[jira]\nsite = \"example.atlassian.net\"\nemail = \"{wrong}\"\n");

        assert_eq!(
            mistake(&text),
            (
                3,
                "Write the email of your Jira account, like alex@example.com.".to_string()
            ),
            "{wrong}"
        );
    }
}

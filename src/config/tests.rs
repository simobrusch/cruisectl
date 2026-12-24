use std::fs;
use std::path::Path;

use tempfile::TempDir;

use super::*;

const EXAMPLE: &str = r#"[jira]
site = "example.atlassian.net"
email = "alex@example.com"

[[repos]]
path = "~/work/billing-api"
jira_projects = ["PAY"]
agents = ["claude", "opencode: ollama/*"]   # empty: no agent may see this code
agent = "claude"
reviewer = "copilot"
branch = "{type}/{key}-{title}"
test = "cargo test"
ask_before_push = false

[keys]
move_down = ["j", "down"]
"#;

pub fn home() -> TempDir {
    let home = TempDir::new().expect("temp dir");
    for repo in ["work/billing-api", "work/web"] {
        fs::create_dir_all(home.path().join(repo)).expect("create");
    }
    home
}

pub fn parse(text: &str) -> Result<Config, Vec<ConfigProblem>> {
    Config::parse(text, Some(home().path()))
}

pub fn problems(text: &str) -> Vec<(usize, String)> {
    let problems = parse(text).expect_err("should have mistakes");
    problems.into_iter().map(|p| (p.line, p.message)).collect()
}

/// A valid repo entry on lines 1 and 2, followed by `rest` from line 3.
pub fn repo(rest: &str) -> String {
    format!("[[repos]]\npath = \"~/work/web\"\n{rest}\n")
}

pub fn one(line: usize, message: &str) -> Vec<(usize, String)> {
    vec![(line, message.to_string())]
}

#[test]
fn the_example_loads() {
    let home = home();

    let config = Config::parse(EXAMPLE, Some(home.path())).expect("should load");

    let jira = config.jira.expect("jira");
    assert_eq!(jira.site, "example.atlassian.net");
    assert_eq!(jira.email, "alex@example.com");
    let repo = &config.repos[0];
    assert_eq!(repo.path, home.path().join("work/billing-api"));
    assert_eq!(repo.jira_projects, ["PAY"]);
    assert_eq!(repo.agents[0].name, "claude");
    assert_eq!(repo.agents[0].model, None);
    assert_eq!(repo.agents[1].name, "opencode");
    assert_eq!(repo.agents[1].model.as_deref(), Some("ollama/*"));
    assert_eq!(repo.agent.as_deref(), Some("claude"));
    assert_eq!(repo.reviewer.as_deref(), Some("copilot"));
    assert_eq!(repo.branch, "{type}/{key}-{title}");
    assert_eq!(repo.test.as_deref(), Some("cargo test"));
    assert!(!repo.ask_before_push);
    assert_eq!(config.keys["move_down"], ["j", "down"]);
    assert_eq!(config.key_lines["move_down"], 16);
}

#[test]
fn a_file_is_loaded_from_disk() {
    let folder = TempDir::new().expect("temp dir");
    let file = folder.path().join("default.toml");
    let repo = folder.path().display();
    fs::write(&file, format!("[[repos]]\npath = \"{repo}\"\n")).expect("write");

    let config = Config::load(&file).expect("should load");

    assert_eq!(config.repos[0].path, folder.path());
}

#[test]
fn a_file_that_cannot_be_read_is_a_problem() {
    let problems = Config::load(Path::new("/nonexistent/x.toml")).expect_err("should fail");

    assert_eq!(problems[0].line, 0);
    assert!(problems[0].message.starts_with("Could not read"));
}

#[test]
fn an_empty_file_and_optional_fields_have_defaults() {
    assert_eq!(parse("").expect("loads"), Config::default());

    let config = parse(&repo("")).expect("loads");

    let repo = &config.repos[0];
    assert!(repo.agents.is_empty() && repo.jira_projects.is_empty());
    assert_eq!(repo.branch, DEFAULT_BRANCH);
    assert!(!repo.ask_before_push);
    assert_eq!(
        (&repo.agent, &repo.reviewer, &repo.test),
        (&None, &None, &None)
    );
}

#[test]
fn a_missing_agents_list_equals_an_empty_one() {
    let missing = parse(&repo("")).expect("loads");
    let empty = parse(&repo("agents = []")).expect("loads");

    assert_eq!(missing.repos[0].agents, empty.repos[0].agents);
}

#[test]
fn an_unknown_field_is_named_with_a_suggestion() {
    assert_eq!(
        problems(&repo("agent_list = []")),
        one(
            3,
            "\"agent_list\" is not a setting. Did you mean \"agents\"?"
        )
    );
    assert_eq!(
        problems("[jira]\nsite = \"a.atlassian.net\"\nemail = \"a@example.com\"\nzzz = 1\n"),
        one(4, "\"zzz\" is not a setting. Remove it.")
    );
    assert_eq!(
        problems("\n[jirra]\n"),
        one(2, "\"jirra\" is not a setting. Did you mean \"jira\"?")
    );
}

/// It may be on a disk that is not plugged in.
#[test]
fn a_missing_folder_only_leaves_out_its_repo() {
    let text = format!("[[repos]]\npath = \"~/nope\"\n{}", repo(""));

    let config = parse(&text).expect("loads");

    assert_eq!(config.repos.len(), 1);
    assert!(config.repos[0].path.ends_with("work/web"));
    let warning = "The repo folder \"~/nope\" is missing, so it is left out.";
    assert_eq!(config.warnings, [warning]);
}

#[test]
fn a_repo_with_a_missing_folder_is_still_checked() {
    assert_eq!(
        problems("[[repos]]\npath = \"~/nope\"\ntest = 1\n"),
        one(3, "\"test\" must be text in quotes.")
    );
}

#[test]
fn a_relative_folder_is_refused() {
    assert_eq!(
        problems("[[repos]]\npath = \"work/web\"\n"),
        one(2, "\"path\" must start with / or ~/.")
    );
}

#[test]
fn the_agent_must_be_listed() {
    assert_eq!(
        problems(&repo("agents = [\"claude\"]\nagent = \"gemini\"")),
        one(
            4,
            "\"gemini\" is not in \"agents\". Add it there or pick a listed one."
        )
    );
    assert_eq!(
        problems(&repo("agent = \"claude\"")),
        one(
            3,
            "\"claude\" is not in \"agents\". Add it there or pick a listed one."
        )
    );
}

#[test]
fn the_reviewer_must_be_listed_unless_it_is_copilot() {
    assert!(parse(&repo("reviewer = \"copilot\"")).is_ok());
    assert!(parse(&repo("agents = [\"gemini\"]\nreviewer = \"gemini\"")).is_ok());
    assert_eq!(
        problems(&repo("reviewer = \"claude\"")),
        one(
            3,
            "\"claude\" is not in \"agents\". Add it there or pick a listed one."
        )
    );
    assert_eq!(
        problems(&repo("agent = \"copilot\"")),
        one(
            3,
            "\"copilot\" is not in \"agents\". Add it there or pick a listed one."
        )
    );
}

#[test]
fn an_unknown_agent_gets_a_suggestion() {
    assert_eq!(
        problems(&repo("agents = [\n  \"claud\",\n]")),
        one(
            4,
            "\"claud\" is not a known agent. Did you mean \"claude\"?"
        )
    );
    assert_eq!(
        problems(&repo("agents = [\"xyz: m\"]")),
        one(
            3,
            "\"xyz\" is not a known agent. Use claude, copilot, gemini or opencode."
        )
    );
    assert_eq!(
        problems(&repo("agents = [\"opencode:\"]")),
        one(3, "An agent is a name, or \"name: model-pattern\".")
    );
}

#[test]
fn the_same_repo_twice_is_reported() {
    let home = home();
    let full = home.path().join("work/web").display().to_string();
    let text = format!("{}\n[[repos]]\npath = \"{full}/\"\n", repo(""));

    let found = Config::parse(&text, Some(home.path())).expect_err("should fail");

    assert_eq!(found.len(), 1);
    assert_eq!(found[0].line, 6);
    assert_eq!(
        found[0].message,
        "This repo is already listed on line 2. Remove one of the two."
    );
}

fn with_site(site: &str) -> String {
    format!("[jira]\nsite = \"{site}\"\nemail = \"a@example.com\"\n")
}

/// The token goes there, so it can only be a site of Jira Cloud.
#[test]
fn a_site_is_one_of_jira_cloud() {
    for site in [
        "https://a.atlassian.net",
        "a.atlassian.net/jira",
        "alex@a.atlassian.net",
        "a.atlassian.net:443",
        "a.atlassian.net?x",
        "a.atlassian.net.",
        " a.atlassian.net",
        "10.0.0.1",
        "zürich.atlassian.net",
        "xn--zrich-kva.atlassian.net",
        "XN--zrich-kva.atlassian.net",
        "a.b.atlassian.net",
        "-a.atlassian.net",
        "a-.atlassian.net",
        ".atlassian.net",
        "atlassian.net",
        "aatlassian.net",
        "a.atlassian.net.example.com",
        "a.atlassian.com",
        "jira.example.com",
        "",
    ] {
        assert_eq!(
            problems(&with_site(site)),
            one(
                2,
                "Write the address of your site in Jira Cloud, like example.atlassian.net. \
                 It's what your browser shows after https:// when Jira is open."
            ),
            "{site}"
        );
    }
}

#[test]
fn a_site_is_kept_in_small_letters() {
    let config = Config::parse(&with_site("My-Site2.Atlassian.NET"), None).expect("fine");

    assert_eq!(config.jira.expect("jira").site, "my-site2.atlassian.net");
}

#[test]
fn jira_needs_a_site_and_an_email() {
    assert_eq!(
        problems("[jira]\n"),
        vec![
            (1, "\"site\" is missing. Add it.".to_string()),
            (1, "\"email\" is missing. Add it.".to_string()),
        ]
    );
    assert_eq!(
        problems("[[repos]]\n"),
        one(1, "\"path\" is missing. Add it.")
    );
}

#[test]
fn tokens_are_refused_and_never_echoed() {
    let message = "Tokens don't belong in this file. Run: cruisectl login jira";
    let cases = [
        ("token = \"s3cret\"\n", 1),
        (
            "[jira]\nsite = \"a.atlassian.net\"\nemail = \"a@example.com\"\npassword = \"s3cret\"\n",
            4,
        ),
        (
            "[[repos]]\npath = \"~/work/web\"\napi_token = \"s3cret\"\n",
            3,
        ),
        ("[github]\nToken = \"s3cret\"\n", 2),
    ];

    for (text, line) in cases {
        let found = problems(text);

        assert!(found.contains(&(line, message.to_string())), "{found:?}");
        assert!(!format!("{found:?}").contains("s3cret"), "{found:?}");
    }
}

#[test]
fn several_mistakes_are_reported_together_in_order() {
    let text =
        "[[repos]]\npath = \"nope\"\nagent = \"claude\"\ntoken = \"x\"\n\n[jira]\nsite = 3\n";

    let lines: Vec<usize> = problems(text).iter().map(|(line, _)| *line).collect();

    assert_eq!(lines, [2, 3, 4, 6, 7]);
}

#[test]
fn wrong_types_are_reported() {
    let cases = [
        ("jira = 1", "\"jira\" must be a table, like [jira]."),
        (
            "repos = 1",
            "\"repos\" must be a list of tables, like [[repos]].",
        ),
        (
            "repos = [1]",
            "\"repos\" must be a list of tables, like [[repos]].",
        ),
        ("keys = 1", "\"keys\" must be a table, like [keys]."),
        (
            "[keys]\nup = \"k\"",
            "\"up\" must be a list of texts, like [\"a\", \"b\"].",
        ),
        ("[[repos]]\npath = 1", "\"path\" must be text in quotes."),
    ];

    for (text, message) in cases {
        let found = problems(text);

        assert_eq!(found[0].1, message, "{text}");
    }
    assert_eq!(
        problems(&repo("agents = [1]\nask_before_push = \"no\"")),
        vec![
            (
                3,
                "\"agents\" must be a list of texts, like [\"a\", \"b\"].".to_string()
            ),
            (4, "\"ask_before_push\" must be true or false.".to_string()),
        ]
    );
}

#[test]
fn broken_toml_gives_the_line_without_quoting_it() {
    let found = problems("[jira]\ntoken = s3cret\n");

    assert_eq!(found[0].0, 2);
    assert!(
        found[0].1.starts_with("This is not valid TOML"),
        "{found:?}"
    );
    assert!(!found[0].1.contains("s3cret"), "{found:?}");
}

#[test]
fn a_problem_reads_well() {
    let problem = ConfigProblem {
        line: 3,
        message: "Oops.".to_string(),
    };

    assert_eq!(problem.to_string(), "line 3: Oops.");
}

#[test]
fn the_mouse_can_be_turned_off() {
    let mouse = |text: &str| parse(text).expect("valid").mouse;
    assert!(mouse(""));
    assert!(mouse(EXAMPLE));
    assert!(mouse("mouse = true"));
    assert!(!mouse(&format!("mouse = false\n{EXAMPLE}")));
    assert_eq!(
        problems("\nmouse = \"off\""),
        [(2, "\"mouse\" must be true or false.".to_string())]
    );
}

/// A wrong one is explained later, and doesn't keep the program from starting.
#[test]
fn the_way_out_of_terminals_is_taken_as_written() {
    let way_out = |text: &str| parse(text).expect("valid").leave_terminal;
    assert_eq!(way_out(""), None);
    assert_eq!(way_out("leave_terminal = \"f12\"").as_deref(), Some("f12"));
    assert_eq!(way_out("leave_terminal = 12").as_deref(), Some("12"));
}

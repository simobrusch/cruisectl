use std::fs;

use tempfile::TempDir;

use super::*;

/// Loads the template of a story from a file with this content.
fn load_file(content: &str) -> (Template, Vec<TemplateProblem>) {
    let repo = TempDir::new().expect("temp dir");
    fs::write(repo.path().join("story.md"), content).expect("write");
    load(&repo, "story.md", Some("from Jira"))
}

fn load(repo: &TempDir, path: &str, jira: Option<&str>) -> (Template, Vec<TemplateProblem>) {
    let file = TemplateFile {
        path: path.into(),
        repo: repo.path().to_path_buf(),
    };
    let file = Some(&file);
    Template::load("Story", &Sources { file, jira })
}

fn included(kind: &str) -> Template {
    let (template, problem) = Template::load(kind, &Sources::default());
    assert_eq!(problem, []);
    template
}

fn titles(template: &Template) -> Vec<&str> {
    template.sections.iter().map(|s| s.title.as_str()).collect()
}

#[test]
fn a_file_wins_over_jira_and_the_included_one() {
    let (template, problem) = load_file("# From a file\n");

    assert_eq!(
        (template.text.as_str(), problem),
        ("# From a file\n", vec![])
    );
    assert_eq!(titles(&template), ["From a file"]);
}

#[test]
fn jira_wins_over_the_included_one() {
    let jira = |jira| {
        let sources = Sources { file: None, jira };
        Template::load("Story", &sources).0.text
    };

    assert_eq!(jira(Some("## From\r\n\u{202e}Jira")), "## From\nJira");
    assert_eq!(jira(Some(" \n")), jira(None), "an empty one counts as none");
    // Only files have a head.
    assert_eq!(jira(Some("---\ntitle: a\n---\n")), "---\ntitle: a\n---\n");
}

#[test]
fn a_missing_file_is_named_and_writing_goes_on() {
    let repo = TempDir::new().expect("temp dir");

    let (template, problem) = load(&repo, "docs/story.md", Some("from Jira"));
    let (last, _) = load(&repo, "docs/story.md", None);

    let path = repo.path().join("docs/story.md");
    let reason = "There is no such file.".to_string();
    let missing = TemplateProblem {
        path,
        line: None,
        reason,
        serious: false,
    };
    assert_eq!(problem, [missing]);
    assert_eq!(template.text, "from Jira");
    assert_eq!(last, included("Story"));
}

#[test]
fn the_head_sets_the_other_fields() {
    let (template, problem) =
        load_file("---\r\ntitle: \"[Billing] \"\r\nlabels: api\r\nepic: PAY-7\r\n---\r\n# A\r\n");

    assert_eq!(problem, []);
    assert_eq!(template.title_prefix, "[Billing] ");
    assert_eq!(template.labels, ["api"]);
    assert_eq!(template.epic, Some(StoryKey("PAY-7".into())));
    assert_eq!(template.text, "# A\n");
}

#[test]
fn all_mistakes_in_the_file_are_named_and_the_file_is_still_used() {
    let (template, problems) = load_file("---\ntitle: a\nsize: 3\nepic: 7\n---\n# A\n\n<!-- b\n");

    assert_eq!(template.text, "# A\n\n<!-- b\n");
    assert_eq!(template.title_prefix, "a");
    let found: Vec<_> = problems.iter().map(|p| (p.line, p.serious)).collect();
    // The last one hides what follows.
    let expected = [(Some(3), false), (Some(4), false), (Some(8), true)];
    assert_eq!(found, expected);
    assert!(problems.iter().all(|p| p.path.ends_with("story.md")));
    assert!(problems[0].reason.contains("\"size\""), "{problems:?}");
}

/// The user wants to start with nothing.
#[test]
fn an_empty_file_is_a_template_too() {
    assert_eq!(load_file(""), (Template::default(), vec![]));
}

#[test]
fn a_hint_in_the_title_is_never_sent() {
    let (template, _) = load_file("---\ntitle: \"[Billing] <!-- team -->\"\n---\n");

    assert_eq!(template.title_prefix, "[Billing]");
}

#[test]
fn the_included_template_fits_the_work_type() {
    let story = ["User story", "Acceptance criteria", "Notes"];
    let bug = ["What happens", "What should happen", "How to reproduce"];
    let task = ["What needs to be done", "Why", "Done when"];

    for kind in ["Story", "user story", "Feature"] {
        assert_eq!(titles(&included(kind)), story, "{kind}");
    }
    for kind in ["Bug", "BUG", "Production bug", "Defect"] {
        assert_eq!(titles(&included(kind)), bug, "{kind}");
    }
    for kind in ["Task", "Sub-task", "Spike", "Debugging", ""] {
        assert_eq!(titles(&included(kind)), task, "{kind}");
    }
}

#[test]
fn an_included_template_starts_empty_and_explains_itself() {
    for kind in ["Story", "Bug", "Task"] {
        let template = included(kind);
        let draft = crate::story_draft::Draft::new("PAY", kind, &template);

        assert_eq!(draft.empty_sections(), titles(&template), "{kind}");
        assert_eq!(draft.problems(), []);
        let hints = template.text.matches("<!-- ").count();
        assert_eq!(hints, template.sections.len(), "{kind}");
        assert!(!draft.text_to_send().expect("ready").contains("<!--"));
    }
}

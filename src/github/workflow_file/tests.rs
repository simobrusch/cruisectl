use super::*;
use crate::domain::{Given, InputKind};

const ALL_KINDS: &str = "
name: Release
on:
  push:
    branches: [main]
  workflow_dispatch:
    inputs:
      version:
        description: >
          The version
          to release
        required: true
        type: string
      dry_run:
        description: Only try
        type: boolean
        default: true
      parts:
        type: number
        default: 3
      level:
        type: choice
        options: [patch, 'minor', \"major\", 1.0]
        default: patch
      target:
        type: environment
        required: True
      note:
      plain:
        description:
        default: ''
        required: false
jobs:
  build:
    runs-on: ubuntu-latest
";

/// A value that is safe to show as it is.
fn given(value: &str) -> Given {
    Given {
        raw: value.into(),
        shown: value.into(),
    }
}

/// The definition of the input `x`.
fn read(definition: &str) -> Result<Input, BadWorkflow> {
    let yaml = format!("on: {{workflow_dispatch: {{inputs: {{x: {{{definition}}}}}}}}}");
    inputs(&yaml).map(|found| found.expect("can be started").remove(0))
}

fn input(name: &str, kind: InputKind) -> Input {
    Input {
        name: name.into(),
        about: String::new(),
        kind,
        required: false,
        default: None,
    }
}

#[test]
fn all_input_kinds_are_read() {
    let options = ["patch", "minor", "major", "1"].map(given).to_vec();
    let expected = vec![
        Input {
            about: "The version to release".into(),
            required: true,
            ..input("version", InputKind::Text)
        },
        Input {
            about: "Only try".into(),
            default: Some(given("true")),
            ..input("dry_run", InputKind::Yes)
        },
        Input {
            default: Some(given("3")),
            ..input("parts", InputKind::Number)
        },
        Input {
            default: Some(given("patch")),
            ..input("level", InputKind::Choice(options))
        },
        Input {
            required: true,
            ..input("target", InputKind::Environment)
        },
        input("note", InputKind::Text),
        Input {
            default: Some(given("")),
            ..input("plain", InputKind::Text)
        },
    ];
    assert_eq!(inputs(ALL_KINDS), Ok(Some(expected)));
}

#[test]
fn a_workflow_without_inputs_can_be_started() {
    for yaml in [
        "on: workflow_dispatch",
        "on: [push, workflow_dispatch]",
        "on:\n  - workflow_dispatch",
        "on:\n  workflow_dispatch:",
        "on:\n  workflow_dispatch: {}",
        "on:\n  workflow_dispatch:\n    inputs:",
        "'on': workflow_dispatch",
        "\"on\": workflow_dispatch",
        "\u{feff}---\non: workflow_dispatch\n",
        // What is left of `on` when a YAML 1.1 tool has rewritten the file.
        "true: workflow_dispatch",
    ] {
        assert_eq!(inputs(yaml), Ok(Some(Vec::new())), "{yaml}");
    }
}

#[test]
fn other_workflows_cannot_be_started_by_hand() {
    for yaml in [
        "on: push",
        "on: [push, pull_request]",
        "on:\n  push:\n  workflow_call:\n    inputs:\n      a:\n        type: string",
        "on:",
        "name: x\njobs: {}",
        "on: push\nenv:\n  workflow_dispatch: 1",
    ] {
        assert_eq!(inputs(yaml), Ok(None), "{yaml}");
    }
}

const BOMB: &str = "a: &a [x, x, x, x, x, x, x, x, x]
b: &b [*a, *a, *a, *a, *a, *a, *a, *a, *a]
c: &c [*b, *b, *b, *b, *b, *b, *b, *b, *b]
d: &d [*c, *c, *c, *c, *c, *c, *c, *c, *c]
";

#[test]
fn an_alias_bomb_is_refused() {
    let in_inputs = format!("{BOMB}on: {{workflow_dispatch: {{inputs: *d}}}}");
    assert_eq!(inputs(&in_inputs), Err(BadWorkflow::Alias));
    // Outside of the inputs it is never expanded and does no harm.
    let outside = format!("{BOMB}on: workflow_dispatch");
    assert_eq!(inputs(&outside), Ok(Some(Vec::new())));
}

#[test]
fn an_alias_on_the_way_to_the_inputs_is_an_error() {
    for on in [
        "*a",
        "[push, *a]",
        "{workflow_dispatch: *a}",
        "{*a : {}, push: {}}",
        "{workflow_dispatch: {inputs: *a}}",
        "{workflow_dispatch: {inputs: {x: *a}}}",
        "{workflow_dispatch: {inputs: {x: {default: *a}}}}",
        "{workflow_dispatch: {inputs: {x: {required: *a}}}}",
        "{workflow_dispatch: {inputs: {x: {type: choice, options: *a}}}}",
        "{workflow_dispatch: {inputs: {x: {type: choice, options: [b, *a]}}}}",
    ] {
        assert_eq!(
            inputs(&format!("a: &a x\non: {on}")),
            Err(BadWorkflow::Alias),
            "{on}"
        );
    }
    for on in [
        "[*a, workflow_dispatch]",
        "{push: *a, workflow_dispatch: {}}",
    ] {
        let yaml = format!("a: &a x\non: {on}\njobs: *a");
        assert_eq!(inputs(&yaml), Ok(Some(Vec::new())), "{on}");
    }
}

#[test]
fn a_broken_file_is_an_error() {
    use BadWorkflow::*;
    for (yaml, error) in [
        ("", NoWorkflow),
        ("# nothing", NoWorkflow),
        ("hello", NoWorkflow),
        ("- on", NoWorkflow),
        ("on: [push", Broken(1)),
        ("on: push\njobs: 'a' b", Broken(2)),
        ("on: 'push", Broken(1)),
        ("on:\n  workflow_dispatch: 5", BadInputs),
        ("on:\n  workflow_dispatch:\n    inputs: [a]", BadInputs),
        (
            "on:\n  workflow_dispatch:\n    inputs:\n      a: 5",
            BadInputs,
        ),
        (
            "on:\n  workflow_dispatch:\n    inputs:\n      [a]: {}",
            BadInputs,
        ),
        (
            "on:\n  workflow_dispatch:\n    inputs:\n      \"a\\e[1m\": {}",
            BadInputs,
        ),
        (
            "on:\n  workflow_dispatch:\n    inputs:\n      '': {}",
            BadInputs,
        ),
    ] {
        assert_eq!(inputs(yaml), Err(error), "{yaml}");
    }
}

#[test]
fn size_and_depth_have_a_limit() {
    let start = "on: workflow_dispatch\n#";
    let fits = start.to_string() + &"x".repeat(MAX_BYTES - start.len());
    assert_eq!(inputs(&fits), Ok(Some(Vec::new())));
    assert_eq!(inputs(&(fits + "x")), Err(BadWorkflow::TooLarge));

    let nested = |depth: usize| {
        let lists = depth - 1;
        let (open, close) = ("[".repeat(lists), "]".repeat(lists));
        inputs(&format!("on: workflow_dispatch\nx: {open}{close}"))
    };
    assert_eq!(nested(MAX_DEPTH), Ok(Some(Vec::new())));
    assert_eq!(nested(MAX_DEPTH + 1), Err(BadWorkflow::TooDeep));
}

#[test]
fn hostile_files_take_no_long_time() {
    for part in [
        "[", "{", "- ", "? ", "[a,", "{a: ", "a: ", "'", "\"", "\"\\n", "|\n", "&a ", "!a ",
        "%a\n", "a\n", "\n", " ", "- a\n", "a: b\n", "[]\n", "---\n", "...\n", "#", "\t", ": ",
        ",", "&a [*a,", "? a\n: ",
    ] {
        let start = std::time::Instant::now();
        let _ = inputs(&part.repeat(MAX_BYTES / part.len()));
        let _ = inputs(&format!("x: [{}", part.repeat(MAX_BYTES / part.len() - 4)));
        assert!(
            start.elapsed().as_secs() < 10,
            "{part:?} {:?}",
            start.elapsed()
        );
    }
}

#[test]
fn many_codes_in_a_value_take_no_long_time() {
    let start = std::time::Instant::now();
    for code in [r"\e]\a", r"\e]", r"\e]\e\\"] {
        let text = code.repeat(120_000 / code.len());
        read(&format!("default: \"{text}\", description: \"{text}\"")).expect("readable");
    }
    assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
}

#[test]
fn what_is_shown_is_clean_and_what_is_sent_is_unchanged() {
    let bad = r#""a\e[31m\a\u202eb\nc""#;
    let raw = "a\u{1b}[31m\u{7}\u{202e}b\nc";
    let found = read(&format!(
        "description: {bad}, default: {bad}, type: choice, options: [{bad}]"
    ));
    let found = found.expect("readable");
    assert_eq!(found.about, "ab c");
    let given = |shown: &str| Given {
        raw: raw.into(),
        shown: shown.into(),
    };
    assert_eq!(found.default, Some(given("ab\nc")));
    assert_eq!(found.kind, InputKind::Choice(vec![given("ab c")]));
}

#[test]
fn a_long_default_is_cut_only_where_it_is_shown() {
    let raw = "x\n".repeat(500);
    let yaml = format!("default: \"{}\"", raw.replace('\n', "\\n"));
    let default = read(&yaml).expect("readable").default.expect("a default");
    assert_eq!(default.raw, raw);
    assert_eq!(default.shown.lines().count(), 100);
    assert!(default.shown.ends_with("[cut]"));
}

#[test]
fn a_name_may_stand_only_once() {
    for yaml in [
        "on: workflow_dispatch\non: push",
        "on: {workflow_dispatch: {}, Workflow_Dispatch: {}}",
        "on: {workflow_dispatch: {inputs: {a: {}, a: {}}}}",
        "on: {workflow_dispatch: {inputs: {a: {}, A: {}}}}",
        "on: {workflow_dispatch: {inputs: {1: {}, 1.0: {}}}}",
        "on: {workflow_dispatch: {inputs: {a: {type: string, type: number}}}}",
    ] {
        assert_eq!(inputs(yaml), Err(BadWorkflow::BadInputs), "{yaml}");
    }
}

#[test]
fn a_second_document_is_an_error() {
    let first = "on: workflow_dispatch\n";
    for rest in ["---\non: push", "---\n", "...\n---\na: b"] {
        let found = inputs(&format!("{first}{rest}"));
        assert_eq!(found, Err(BadWorkflow::ManyDocuments), "{rest}");
    }
    assert_eq!(inputs(&format!("{first}...\n")), Ok(Some(Vec::new())));
    let broken = format!("{first}...\n'a");
    assert!(inputs(&broken).is_err());
}

#[test]
fn a_definition_that_cannot_work_is_an_error() {
    for definition in [
        "default: [1, 2]",
        "default: {a: b}",
        "description: [a]",
        "options: [a, [b]], type: choice",
        "options: [a, ~], type: choice",
        "options: x, type: choice",
        "options: x",
        "options: [], type: choice",
        "type: choice",
        "type: Boolean",
        "type: color",
        "type: [string]",
        "required: yes",
        "required: 'true'",
        "required: 1",
        "default: !!int a",
        "default: !own a",
        "default: 0xfffffffff",
    ] {
        assert_eq!(
            read(definition),
            Err(BadWorkflow::BadInputs),
            "{definition}"
        );
    }
    let nothing = read("description: , required: , default: , type: , options: ");
    assert_eq!(nothing, Ok(input("x", InputKind::Text)));
}

#[test]
fn values_without_quotes_are_read_like_github_does() {
    for (written, value) in [
        ("3.10", "3.1"),
        ("'3.10'", "3.10"),
        ("!!str 3.10", "3.10"),
        ("!!float 3.10", "3.1"),
        ("!!int 010", "10"),
        ("True", "true"),
        ("\"True\"", "True"),
        ("yes", "yes"),
        ("2026-12-22", "2026-12-22"),
    ] {
        let found = read(&format!(
            "default: {written}, type: choice, options: [{written}]"
        ));
        let found = found.expect(written);
        assert_eq!(found.default, Some(given(value)), "{written}");
        assert_eq!(
            found.kind,
            InputKind::Choice(vec![given(value)]),
            "{written}"
        );
    }
    for nothing in ["NULL", "~", "", "!!null null"] {
        assert_eq!(
            read(&format!("default: {nothing}")).expect(nothing).default,
            None
        );
    }
    let named = inputs("on: {workflow_dispatch: {inputs: {010: {}}}}").expect("readable");
    assert_eq!(named, Some(vec![input("10", InputKind::Text)]));
}

#[test]
fn a_merge_key_on_the_way_to_the_inputs_is_an_error() {
    for yaml in [
        "<<: *a\nname: b",
        "on: {<<: *a, push: {}}",
        "on: {workflow_dispatch: {<<: *a}}",
        "on: {workflow_dispatch: {inputs: {<<: *a}}}",
        "on: {workflow_dispatch: {inputs: {x: {<<: *a}}}}",
        "on: {workflow_dispatch: {inputs: {x: {<<: {type: number}}}}}",
    ] {
        let yaml = format!("a: &a {{type: number}}\n{yaml}");
        assert_eq!(inputs(&yaml), Err(BadWorkflow::Alias), "{yaml}");
    }
    let elsewhere = "env: &a {b: c}\non: {push: {<<: *a}, workflow_dispatch: {}}\njobs: {<<: *a}";
    assert_eq!(inputs(elsewhere), Ok(Some(Vec::new())));
}

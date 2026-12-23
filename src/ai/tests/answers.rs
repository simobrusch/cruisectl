//! What counts as an answer, and what as an error.

use std::time::{Duration, Instant};

use super::*;

#[tokio::test]
async fn a_good_answer_is_checked_and_returned() {
    for kind in Kind::ALL {
        let fake = Fake::new(kind);

        let reply = ask(&fake).await.expect("should answer");

        assert_eq!(reply.answer, Answer::Checked(answer()), "{kind:?}");
        assert!(reply.left_out.is_empty());
        assert!(!fake.has("args-2"), "asked once");
    }
}

#[tokio::test]
async fn a_login_error_with_exit_0_is_an_error() {
    for kind in Kind::ALL {
        let program = kind.program();
        let fake = Fake::new(kind);
        fake.set("output", &fake.fails(fake.login_error()));

        let error = ask(&fake).await.expect_err("not logged in");

        assert_eq!(error, fake.not_logged_in(Vec::new()));
        assert!(error.to_string().contains(program.login_command()));
        assert!(!fake.has("args-2"), "another try would not help");
    }
}

#[tokio::test]
async fn an_answer_with_an_error_code_is_an_error() {
    for kind in Kind::ALL {
        let program = kind.program();
        let fake = Fake::new(kind);
        fake.set("code", "3");

        let error = ask(&fake).await.expect_err("failed");

        let code = Some(3);
        assert_eq!(error, AiError::Failed { program, code });
        assert!(error.to_string().contains("exit code 3"));
    }
}

#[tokio::test]
async fn what_a_program_reports_is_put_into_plain_words() {
    for kind in Kind::ALL {
        let program = kind.program();
        let old = AiError::WrongVersion {
            program,
            version: None,
            advice: "Update it and try again.",
        };
        let cases = [
            ("error: unknown option '--safe-mode'", Some(old)),
            ("Request failed with status code 401", None),
            (
                "Error: Model not found: secret-model",
                Some(AiError::UnknownModel(program)),
            ),
        ];
        for (message, expected) in cases {
            let fake = Fake::new(kind);
            fake.set("output", "");
            fake.set("errors", message);
            fake.set("code", "1");

            let error = ask(&fake).await.expect_err("failed");

            let expected = match expected {
                Some(expected) => expected,
                None => fake.not_logged_in(Vec::new()),
            };
            assert_eq!(error, expected, "{kind:?}");
            assert!(!error.to_string().contains("secret-model"));
        }
    }
}

#[tokio::test]
async fn an_answer_beside_the_schema_is_tried_once_more() {
    for kind in Kind::ALL {
        let fake = Fake::new(kind);
        fake.set("output-1", &fake.says(r#"{"title": ["strange"]}"#));

        let reply = ask(&fake).await.expect("should answer");

        assert_eq!(reply.answer, Answer::Checked(answer()), "{kind:?}");
        assert!(!fake.get("input-1").contains("`title` must be a text"));
        let second = fake.get("input-2");
        assert!(second.contains("`title` must be a text"), "{second}");
        assert!(second.contains(PRIVATE));
        assert!(
            !second.contains("strange"),
            "the model's text isn't repeated"
        );
    }
}

#[tokio::test]
async fn a_good_answer_is_found_among_other_messages() {
    let good = answer().to_string();
    let good = format!("Here it is: {good}. Fine {{?}}");
    for kind in Kind::ALL {
        let fake = Fake::new(kind);
        let messages = [r#"{"title": 1}"#, &good, r#"{"done": true}"#, "Bye"];
        fake.set("output", &fake.says_all(&messages));

        let reply = ask(&fake).await.expect("should answer");

        assert_eq!(reply.answer, Answer::Checked(answer()), "{kind:?}");
        assert!(!fake.has("args-2"), "{kind:?}: asked once");
    }
}

#[tokio::test]
async fn a_draft_has_all_messages() {
    for kind in Kind::ALL {
        let fake = Fake::new(kind);
        fake.set("output", &fake.says_all(&["First,", "then."]));

        let reply = ask(&fake).await.expect("should answer");

        let draft = Answer::Raw("First,\nthen.".into());
        assert_eq!(reply.answer, draft, "{kind:?}");
    }
}

/// What Claude Code says if its own tries for the schema were in vain.
const GAVE_UP: &str = r#"{"type": "result", "subtype": "error_max_structured_output_retries",
    "is_error": true, "errors": ["x"], "result": "A story"}"#;

#[tokio::test]
async fn claude_may_give_up_on_the_schema_once() {
    let fake = Fake::new(Kind::Claude);
    fake.set("output-1", GAVE_UP);
    fake.set("code-1", "1");
    let reply = ask(&fake).await.expect("should answer");
    assert_eq!(reply.answer, Answer::Checked(answer()));

    let fake = Fake::new(Kind::Claude);
    fake.set("output", GAVE_UP);
    fake.set("code", "1");
    let reply = ask(&fake).await.expect("should answer");
    assert_eq!(reply.answer, Answer::Raw("A story".into()));
    assert!(fake.has("args-2") && !fake.has("args-3"));
}

/// One megabyte that looks like the start of fifty answers.
fn hostile() -> String {
    let start = r#"{"a":"#.repeat(50);
    format!("{start}[{}", "1,".repeat(490_000))
}

#[tokio::test]
async fn a_hostile_answer_does_not_hold_up_the_engine() {
    for kind in Kind::ALL {
        let fake = Fake::new(kind);
        fake.set("output", &fake.says_all(&[&hostile()]));
        let mut longest = Duration::ZERO;
        let ticking = async {
            loop {
                let start = Instant::now();
                tokio::time::sleep(Duration::from_millis(5)).await;
                longest = longest.max(start.elapsed());
            }
        };

        let start = Instant::now();
        tokio::select! {
            reply = ask(&fake) => assert!(matches!(reply.expect("a draft").answer, Answer::Raw(_))),
            () = ticking => {}
        }

        assert!(longest < Duration::from_secs(1), "{kind:?}: {longest:?}");
        assert!(start.elapsed() < Duration::from_secs(10), "{kind:?}");
    }
}

#[tokio::test]
async fn after_two_tries_the_text_is_a_draft() {
    for kind in Kind::ALL {
        let fake = Fake::new(kind);
        fake.set("output", &fake.says("A story\u{1b}[2J about cards"));

        let reply = ask(&fake).await.expect("should answer");

        let draft = Answer::Raw("A story[2J about cards".into());
        assert_eq!(reply.answer, draft, "{kind:?}");
        assert!(fake.has("args-2") && !fake.has("args-3"));
    }
}

#[tokio::test]
async fn nothing_at_all_is_no_draft() {
    for kind in Kind::ALL {
        let program = kind.program();
        for output in ["", "no JSON", "[]", "{}"] {
            let fake = Fake::new(kind);
            fake.set("output", output);

            let error = ask(&fake).await.expect_err("nothing");

            assert_eq!(error, AiError::Unusable(program), "{output}");
        }
    }
}

#[tokio::test]
async fn only_an_allowed_and_installed_program_is_started() {
    for kind in Kind::ALL {
        let program = kind.program();
        let fake = Fake::new(kind);
        let cancel = CancellationToken::new();
        let mut choice = fake.choice();
        choice.allowed.retain(|allowed| *allowed != program);
        let result = run(&fake.host(), &choice, &job(), &cancel).await;
        assert_eq!(result.expect_err("refused"), AiError::NotAllowed(program));

        for path in ["/nowhere", "", "bin"] {
            let mut host = fake.host();
            let path = ("PATH".into(), path.into());
            host.environment = [path].into_iter().collect();
            let result = run(&host, &fake.choice(), &job(), &cancel).await;
            assert_eq!(result.expect_err("missing"), AiError::NotInstalled(program));
        }
        assert!(!fake.has("args-1"));
    }
}

#[tokio::test]
async fn the_model_is_handed_on_but_no_option_can_hide_in_it() {
    for kind in Kind::ALL {
        let fake = Fake::new(kind);
        let cancel = CancellationToken::new();
        let mut choice = fake.choice();
        choice.model = Some("vendor/some-model:4b".into());
        let result = run(&fake.host(), &choice, &job(), &cancel).await;
        result.expect("should answer");
        let arguments = fake.get("args-1");
        assert!(
            arguments.contains("\n--model=vendor/some-model:4b\n"),
            "{arguments}"
        );

        for model in ["", "--auto", "a/b c", "a/{file:x}", "a/b\n"] {
            choice.model = Some(model.into());
            let result = run(&fake.host(), &choice, &job(), &cancel).await;
            assert_eq!(
                result.expect_err("refused"),
                AiError::BadModel(model.into())
            );
        }
    }
}

#[tokio::test]
async fn an_unknown_version_of_open_code_gets_nothing() {
    for kind in [Kind::OpenCode1, Kind::OpenCode2] {
        for version in ["3.0.0", "0.9.1", "2.2.5", "1.2.6", "dev", "none"] {
            let fake = Fake::new(kind);
            fake.reply("--version", version);

            let error = ask(&fake).await.expect_err("refused");
            let status = crate::ai::status(&fake.host(), &fake.choice()).await;

            assert!(matches!(error, AiError::WrongVersion { .. }), "{error:?}");
            let is_number = version.contains('.');
            assert_eq!(is_number, error.to_string().contains(version), "{error}");
            assert_eq!(status.problem, Some(error));
            assert!(!fake.has("args-1"));
        }
    }
}

#[tokio::test]
async fn open_code_needs_a_model_with_its_provider() {
    let fake = Fake::new(Kind::OpenCode2);
    let cancel = CancellationToken::new();
    let mut choice = fake.choice();
    for model in [None, Some("qwen3"), Some("ollama/")] {
        choice.model = model.map(String::from);

        let error = run(&fake.host(), &choice, &job(), &cancel).await;

        let expected = match model {
            None => AiError::NoModel(Program::OpenCode),
            Some(name) => AiError::BadModel(name.into()),
        };
        assert_eq!(error.expect_err("refused"), expected);
        assert!(!fake.has("questions"));
    }
}

#[tokio::test]
async fn nothing_is_sent_while_the_servers_are_unknown() {
    for (kind, question) in [
        (Kind::Copilot, "mcp-list"),
        (Kind::OpenCode1, "debug-config"),
    ] {
        for (list, code) in [("oops", "0"), ("[]", "0"), ("{}", "1")] {
            let fake = Fake::new(kind);
            fake.reply(question, list);
            fake.reply(&format!("{question}.code"), code);

            let error = ask(&fake).await.expect_err("refused");

            let is_expected = match code {
                "0" => matches!(error, AiError::WrongVersion { .. }),
                _ => matches!(error, AiError::Failed { code: Some(1), .. }),
            };
            assert!(is_expected, "{kind:?} {list}: {error:?}");
            assert!(!fake.has("args-1"));
        }
    }
}

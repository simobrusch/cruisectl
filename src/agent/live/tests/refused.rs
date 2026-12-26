//! What never starts, and what the user is told.

use super::*;

#[test]
fn a_model_that_agents_can_not_use_is_refused() {
    let mut job = job(Program::OpenCode);
    job.choice.model = Some("ollama/qwen3:8b".into());

    let error = error(&job, "");

    assert_eq!(
        error.to_string(),
        "OpenCode can't use ollama for agents, only anthropic, openai, opencode, openrouter. \
         Choose another model in your settings."
    );
    // The same before the start.
    let check = |model| check_model(Program::OpenCode, model);
    assert_eq!(check(Some("ollama/qwen3:8b")), Err(error));
    assert_eq!(check(Some("anthropic/claude-x")), Ok(()));
    assert_eq!(check(None), Err(LiveError::NoModel(Program::OpenCode)));
    assert_eq!(check_model(Program::Claude, None), Ok(()));
}

/// The token of its login could do more on GitHub than use the model.
#[test]
fn copilot_can_not_start_before_the_rights_of_its_login_are_known() {
    for job in [job(Program::Copilot), resumed(Program::Copilot)] {
        let result = live_start(&job, &places(), COPILOT);

        let text = result.err().expect("should be refused").to_string();
        assert_eq!(
            text,
            "GitHub Copilot CLI can't work in a terminal of cruisectl yet: an agent could use its \
             login on GitHub, and it isn't known for what. Choose another AI program."
        );
    }
    for (program, version) in [(Program::Claude, CLAUDE), (Program::OpenCode, "")] {
        assert!(live_start(&job(program), &places(), version).is_ok());
    }
}

#[test]
fn versions_that_nobody_looked_at_are_refused() {
    for (program, version, is_known) in [
        (Program::Copilot, "1.0.116", true),
        (Program::Copilot, "1.0.115", false),
        (Program::Copilot, "", false),
    ] {
        let start = describe(&job(program), &places(), version);
        match start {
            Ok(_) => assert!(is_known, "{version}"),
            Err(LiveError::Choice(AiError::WrongVersion { version: found, .. })) => {
                assert!(!is_known, "{version}");
                assert!(found.is_none_or(|found| found == version));
            }
            Err(error) => panic!("{version}: {error}"),
        }
    }
}

#[test]
fn only_what_the_user_chose_and_allowed_starts() {
    let mut forbidden = job(Program::Copilot);
    forbidden.choice.allowed = vec![Program::Claude];
    let expected = AiError::NotAllowed(Program::Copilot);
    assert_eq!(error(&forbidden, COPILOT), expected.into());

    let mut unnamed = job(Program::OpenCode);
    unnamed.choice.model = None;
    let expected = LiveError::NoModel(Program::OpenCode);
    assert_eq!(error(&unnamed, ""), expected);

    for (program, name) in [
        (Program::Claude, "a b"),
        (Program::Copilot, "-x"),
        (Program::OpenCode, "{env:HOME}/x"),
    ] {
        let mut job = job(program);
        job.choice.model = Some(name.into());
        let expected = AiError::BadModel(name.into());
        assert_eq!(error(&job, ""), expected.into());
    }
    for name in ["claude-x", "anthropic/"] {
        unnamed.choice.model = Some(name.into());
        let text = error(&unnamed, "").to_string();
        assert!(text.contains("has no service before it"), "{text}");
    }
}

/// Otherwise the story would go to the program's own service, although the user
/// wanted another one.
#[test]
fn another_service_is_refused() {
    let mut job = job(Program::Claude);
    job.choice.services = vec![Service {
        setting: "ANTHROPIC_BASE_URL".into(),
        address: Some("https://ai.example.com".into()),
    }];

    let text = error(&job, CLAUDE).to_string();

    assert!(text.contains("Claude Code is set to use another service, in ANTHROPIC_BASE_URL."));
    assert!(!text.contains("ai.example.com"), "{text}");
}

/// They are a part of rules, settings and the first words.
#[test]
fn folders_that_a_program_could_misread_are_refused() {
    let all = "`\"\\{}[]()*?,\n\u{7f}\u{202e}\u{200b}\u{2028}\u{2029}";
    for odd in all.chars() {
        let name = Path::new("/a").join(format!("a{odd}b"));
        let folder = |usual: PathBuf, is_odd| if is_odd { name.clone() } else { usual };
        for which in 0..3 {
            let places = Places {
                folder: folder(places().folder, which == 0),
                home: folder(places().home, which == 1),
                temp: folder(places().temp, which == 2),
            };

            let result = live_start(&job(Program::Claude), &places, CLAUDE);

            let expected = LiveError::OddFolder {
                folder: name.clone(),
                odd,
            };
            let text = expected.to_string();
            assert_eq!(result.err(), Some(expected));
            let is_hidden = |c: char| c.is_control() || "\u{202e}\u{200b}\u{2028}".contains(c);
            assert!(!text.contains(is_hidden), "{text:?}");
        }
    }
    let mut places = places();
    places.home = "/home/zoë@example/it's mine".into();
    assert!(live_start(&job(Program::Claude), &places, CLAUDE).is_ok());
}

#[test]
fn a_folder_that_is_not_named_in_full_is_refused() {
    for name in ["t", "", "./t", "/t/../h", "/t/.."] {
        let mut places = places();
        places.temp = name.into();

        let result = live_start(&job(Program::Claude), &places, CLAUDE);

        let expected = LiveError::PartOfPath {
            folder: name.into(),
        };
        assert_eq!(result.err(), Some(expected), "{name}");
    }
    let error = LiveError::PartOfPath { folder: "t".into() };
    assert_eq!(
        error.to_string(),
        "The folder \"t\" can't be used for an agent. Set it to a full path that begins with / \
         and has no .. in it."
    );
}

#[test]
fn a_slash_too_many_in_a_folder_does_no_harm() {
    let usual = start(&job(Program::OpenCode), "");
    let places = Places {
        folder: "//w/".into(),
        home: "/h/".into(),
        temp: "/./t//".into(),
    };

    let start = live_start(&job(Program::OpenCode), &places, "");

    let start = start.unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(start.arguments, usual.arguments);
    assert_eq!(start.environment, usual.environment);
    let path = |start: LiveStart| start.task.expect("a task").path.into_os_string();
    assert_eq!(path(start), path(usual));
}

#[test]
fn a_folder_that_is_no_text_is_refused() {
    use std::os::unix::ffi::OsStringExt;

    let mut places = places();
    places.temp = OsString::from_vec(b"/t/\xff".into()).into();

    let result = live_start(&job(Program::Claude), &places, CLAUDE);

    assert!(matches!(
        result,
        Err(LiveError::OddFolder {
            odd: '\u{fffd}',
            ..
        })
    ));
}

#[test]
fn a_task_that_is_too_long_is_refused() {
    let mut job = job(Program::Claude);
    let long = "ä".repeat(200 * 1024);
    job.brief = Some(Brief::new(long, &details()));

    let error = error(&job, CLAUDE);

    // The rules and the story are the rest.
    let LiveError::LargeTask { size, most: 256 } = error else {
        panic!("{error}");
    };
    assert!((401..410).contains(&size), "{error}");
}

//! What never starts, and what the user is told.

use super::*;

#[test]
fn a_provider_with_unknown_servers_is_refused() {
    let mut job = job(Program::OpenCode);
    job.choice.model = Some("ollama/qwen3:8b".into());

    let text = error(&job, OPEN_CODE_2).to_string();

    assert_eq!(
        text,
        "cruisectl doesn't know which servers OpenCode needs for ollama, so an agent could not \
         reach them. Choose a model of anthropic, github-copilot, openai, opencode or openrouter."
    );
}

#[test]
fn versions_that_nobody_looked_at_are_refused() {
    for (program, version, is_known) in [
        (Program::Copilot, "1.0.116", true),
        (Program::Copilot, "1.0.115", false),
        (Program::Copilot, "", false),
        (Program::OpenCode, "1.2.7", true),
        (Program::OpenCode, "1.2.6", false),
        (Program::OpenCode, "2.2.6", true),
        (Program::OpenCode, "2.2.5", false),
        (Program::OpenCode, "3.0.0", false),
        (Program::OpenCode, "local", false),
    ] {
        let start = live_start(&job(program), &places(), version);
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
    let expected = AiError::NoModel(Program::OpenCode);
    assert_eq!(error(&unnamed, OPEN_CODE_1), expected.into());

    for (program, name) in [
        (Program::Claude, "a b"),
        (Program::Copilot, "-x"),
        (Program::OpenCode, "claude-x"),
        (Program::OpenCode, "anthropic/"),
        (Program::OpenCode, "{env:HOME}/x"),
    ] {
        let mut job = job(program);
        job.choice.model = Some(name.into());
        let expected = AiError::BadModel(name.into());
        assert_eq!(error(&job, OPEN_CODE_1), expected.into());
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
    for odd in ['`', '"', '{', '*', ')', '\n', '\u{202e}'] {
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
            assert!(!text.contains(['\n', '\u{202e}']), "{text:?}");
        }
    }
    let mut places = places();
    places.home = "/home/zoë@example/it's mine".into();
    assert!(live_start(&job(Program::Copilot), &places, COPILOT).is_ok());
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

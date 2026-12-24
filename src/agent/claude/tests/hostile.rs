use std::time::Instant;

use super::*;
use crate::agent::lines::MOST_LINE;
use crate::agent::words::MOST_WORDS;

/// The start of a run, then this line, then its end.
fn within(line: &[u8]) -> Vec<u8> {
    let (first, rest) = BUILD.split_once('\n').expect("lines");
    [first.as_bytes(), b"\n", line, b"\n", rest.as_bytes()].concat()
}

#[test]
fn no_line_can_break_it() {
    let deep = |open: &str, close: &str| {
        let (open, close) = (open.repeat(100_000), close.repeat(100_000));
        format!("{{\"type\":\"assistant\",\"message\":{open}1{close}}}")
    };
    let lines: Vec<Vec<u8>> = vec![
        b"\xff\xfe\x00{".to_vec(),
        b"\r".to_vec(),
        b"null".to_vec(),
        b"[]".to_vec(),
        b"{}".to_vec(),
        b"{\"type\":\"assistant\"}".to_vec(),
        b"{\"type\":\"assistant\",\"message\":{\"content\":\"text\"}}".to_vec(),
        b"{\"type\":\"assistant\",\"message\":{\"content\":[null,1,{},{\"type\":\"text\"}]}}"
            .to_vec(),
        b"{\"type\":\"rate_limit_event\",\"rate_limit_info\":7}".to_vec(),
        b"{\"type\":\"system\",\"subtype\":\"permission_denied\",\"tool_name\":[]}".to_vec(),
        b"{\"type\":\"result\"}".to_vec(),
        deep("[", "]").into_bytes(),
        deep("{\"a\":", "}").into_bytes(),
    ];
    for line in lines {
        let shown = String::from_utf8_lossy(&line[..line.len().min(60)]).into_owned();
        // In the middle it doesn't matter, since a clean result follows.
        let (_, end) = read(&job(), &within(&line), Some(0));
        assert!(matches!(end.end, StepEnd::Done(_)), "{shown}: {end:?}");
        // Alone it is never a success.
        let (_, end) = read(&job(), &line, Some(0));
        assert!(
            matches!(end.end, StepEnd::Failed { .. }),
            "{shown}: {end:?}"
        );
    }
}

#[test]
fn any_cut_of_a_run_is_a_failure() {
    let run = BUILD.trim_end().as_bytes();
    for most in (0..run.len()).step_by(7).chain([run.len() - 1]) {
        let (_, end) = read(&job(), &run[..most], Some(0));

        assert!(matches!(end.end, StepEnd::Failed { .. }), "{most}: {end:?}");
    }
}

#[test]
fn random_bytes_do_no_harm() {
    let mut random = fastrand::Rng::with_seed(4);
    for _ in 0..500 {
        let mut run = BUILD.as_bytes().to_vec();
        for _ in 0..random.usize(1..20) {
            let place = random.usize(..run.len());
            run[place] = random.u8(..);
        }
        let (_, end) = read(&job(), &run, Some(0));
        assert!(end.words.len() <= MOST_WORDS + 100);
    }
}

#[test]
fn a_huge_result_is_no_success() {
    let huge = result(&json!({"result": "a".repeat(MOST_LINE)}));
    let last = huge.lines().last().expect("a result");

    // Not even if an earlier one was fine.
    let (_, end) = read(&job(), format!("{BUILD}{last}\n").as_bytes(), Some(0));

    assert!(failure(&end).0);
}

#[test]
fn a_cut_line_is_not_taken_for_a_whole_one() {
    // Its start alone would be a clean result.
    let last = BUILD.lines().last().expect("a result");
    let long = format!("{last}{}{{\"is_error\":true}}\n", " ".repeat(MOST_LINE));
    let (start, _) = BUILD.split_once('\n').expect("lines");

    let (_, end) = read(&job(), format!("{start}\n{long}").as_bytes(), Some(0));

    assert!(failure(&end).0);
}

#[test]
fn a_flood_stays_small_and_quick() {
    let words = "ä\u{1b}[1m ".repeat(20_000);
    let said = json!({
        "type": "assistant", "message": {"content": [
            {"type": "text", "text": words},
            {"type": "tool_use", "name": words},
        ]},
    });
    let refused = json!({"type": "system", "subtype": "permission_denied", "tool_name": words});
    let mut claude = Claude::new(&job());
    let begun = Instant::now();
    for number in 0..100 {
        for sign in claude.read(said.to_string().as_bytes()) {
            let (Sign::Words(text) | Sign::Tool(text)) = sign else {
                panic!("{sign:?}");
            };
            assert!(text.len() <= MOST_WORDS && !text.contains('\u{1b}'));
        }
        let mut refused = refused.clone();
        refused["tool_name"] = json!(format!("{number} {words}"));
        claude.read(refused.to_string().as_bytes());
    }

    let end = claude.end(Some(0), TOOK);

    assert!(begun.elapsed() < Duration::from_secs(20));
    assert!(end.words.len() <= MOST_WORDS + 100);
    assert!(end.words.ends_with("more bytes left out]"));
    assert_eq!(end.refused.len(), 50);
    assert!(end.refused.iter().all(|name| name.len() < 300));
}

#[test]
fn all_that_is_shown_is_clean() {
    let evil = "a\u{1b}]52;c;x\u{7}\u{202e}\u{200b}b";
    let output = with(PLAN, "result", |result| {
        result["result"] = json!(evil);
        result["structured_output"] = json!({"steps": [evil], evil: 1});
        let denied = json!({"tool_name": evil, "tool_input": {"command": evil}});
        result["permission_denials"] = json!([denied]);
    });

    let (_, end) = read(&reader(), output.as_bytes(), Some(0));

    let clean = "a]52;c;xb";
    assert_eq!(end.words, clean);
    assert_eq!(end.answer, Some(json!({"steps": [clean], clean: 1})));
    assert_eq!(end.refused, [format!("{clean}: {clean}")]);
}

#[test]
fn what_the_agent_said_is_not_logged() {
    let end = end(&result(&json!({"result": "private words"})), 0);

    assert!(end.words.contains("private"));
    assert!(!format!("{end:?}").contains("private"));
    assert!(!format!("{end:?}").contains("git push"));
}

#[test]
fn a_line_that_cannot_be_read_has_a_reason_of_its_own() {
    // Half an emoji, which some programs write.
    let last = BUILD.replace("The total now has the discount.", "\\ud83d");
    let (_, end) = read(&job(), last.as_bytes(), Some(0));

    let (again, why) = failure(&end);
    assert!(again && why.contains("can't read"), "{why}");
}

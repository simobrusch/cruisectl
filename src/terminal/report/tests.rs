use super::*;

fn status_of(text: &str) -> Option<Status> {
    read(text).map(|report| report.status)
}

#[test]
fn every_state_is_known() {
    let states = [
        ("idle", Status::Idle),
        ("working", Status::Working),
        ("done", Status::Done),
        ("error", Status::Error),
        ("clear", Status::Clear),
        ("blocked", Status::Blocked(Blocked::Unknown)),
        (
            "blocked:kind=permission",
            Status::Blocked(Blocked::Permission),
        ),
        ("blocked:kind=question", Status::Blocked(Blocked::Question)),
        ("blocked:kind=auth", Status::Blocked(Blocked::Login)),
        ("blocked:kind=lunch", Status::Blocked(Blocked::Unknown)),
        ("working:kind=auth", Status::Working),
    ];
    for (text, status) in states {
        assert_eq!(status_of(&format!("state={text}")), Some(status), "{text}");
    }
}

#[test]
fn an_unknown_state_is_no_report() {
    for text in [
        "",
        "state",
        "state=",
        "state=sleeping",
        "kind=auth",
        "app=x",
    ] {
        assert_eq!(read(text), None, "{text}");
    }
}

#[test]
fn the_message_is_one_clean_line() {
    let message = |encoded: &str| Some(read(&format!("state=done:msg={encoded}"))?.message);

    assert_eq!(message("SGVsbG8=").as_deref(), Some("Hello"));
    assert_eq!(message("SGVsbG8").as_deref(), Some("Hello"));
    // `a`, a sign that turns the text around, `b`
    assert_eq!(message("YeKArmI=").as_deref(), Some("ab"));
    // `a`, a line break, `b`
    assert_eq!(message("YQpi"), None);
    assert_eq!(message("="), None);
    assert_eq!(message("/w=="), None);
}

#[test]
fn broken_and_unknown_pairs_are_skipped() {
    let text = "nonsense:=1:APP=x:new=1:note=a b: state = working :state=idle";

    assert_eq!(status_of(text), Some(Status::Idle));
}

#[test]
fn a_part_of_a_program_has_an_id() {
    let id = |id: &str| Some(read(&format!("state=done:id={id}"))?.id);

    assert_eq!(id("build/test_1").as_deref(), Some("build/test_1"));
    for bad in [
        "",
        "/a",
        "a//b",
        "a,b",
        &"x".repeat(33),
        "1/2/3/4/5/6/7/8/9",
    ] {
        assert_eq!(id(bad), None, "{bad}");
    }
}

#[test]
fn a_report_beyond_a_limit_is_none() {
    let filled = |length: usize| {
        let start = "state=idle:x=";
        let rest = length - "\x1b]7501;".len() - "\x1b\\".len() - start.len();
        read(&format!("{start}{}", "1".repeat(rest)))
    };

    assert!(filled(4_096).is_some());
    assert_eq!(filled(4_097), None);
    assert!(read(&format!("state=idle:msg={}", "YWFh".repeat(683))).is_some());
    assert_eq!(
        read(&format!("state=idle:msg={}", "YWFh".repeat(684))),
        None
    );
    assert_eq!(
        read(&format!("state=idle:title={}", "YWFh".repeat(65))),
        None
    );
    assert_eq!(read(&format!("state=idle:{}=1", "x".repeat(17))), None);
}

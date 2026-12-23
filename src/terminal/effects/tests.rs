use super::*;

fn report(id: &str, status: Status) -> Report {
    Report {
        id: id.to_owned(),
        status,
        message: String::new(),
    }
}

#[test]
fn a_flood_leaves_only_the_newest() {
    let mut effects = Effects::default();
    for index in 0..10_000 {
        effects.bell();
        effects.attention(index.to_string());
        effects.copy(Copied::Text(index.to_string()));
        effects.answer("\x1b[0n");
        effects.report(report("", Status::Working));
    }
    effects.report(report("", Status::Done));

    let list = effects.into_list();

    let [Effect::Answer(answers), rest @ ..] = &list[..] else {
        panic!("{list:?}");
    };
    assert_eq!(answers.len(), MAX_ANSWERS);
    let expected = [
        Effect::Bell,
        Effect::Attention("9999".into()),
        Effect::Report(report("", Status::Done)),
        Effect::CopyRequest("9999".into()),
    ];
    assert_eq!(rest, expected);
}

#[test]
fn reports_of_different_parts_are_all_kept() {
    let mut effects = Effects::default();
    effects.report(report("a", Status::Working));
    effects.report(report("b", Status::Working));
    effects.report(report("a", Status::Done));

    let expected = [report("b", Status::Working), report("a", Status::Done)];
    assert_eq!(effects.into_list(), expected.map(Effect::Report));
}

#[test]
fn the_number_of_reports_is_limited() {
    let mut effects = Effects::default();
    for index in 0..1_000 {
        effects.report(report(&index.to_string(), Status::Working));
    }

    assert_eq!(effects.reports.len(), MAX_REPORTS);
    effects.report(report("", Status::Clear));
    assert_eq!(effects.reports, [report("", Status::Clear)]);
}

#[test]
fn a_report_that_clears_something_is_never_dropped() {
    let mut effects = Effects::default();
    effects.report(report("first", Status::Clear));
    for index in 0..100 {
        effects.report(report(&format!("clear{index}"), Status::Clear));
        effects.report(report(&index.to_string(), Status::Working));
    }

    let clears = |report: &&Report| report.status == Status::Clear;
    assert_eq!(effects.reports.iter().filter(clears).count(), 101);
    assert_eq!(effects.reports.len(), 101 + MAX_REPORTS);
    assert_eq!(effects.reports[0], report("first", Status::Clear));
}

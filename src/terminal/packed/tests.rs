use super::*;

fn assert_same(run: &Run) -> String {
    let json = serde_json::to_string(run).expect("json");
    assert_eq!(&serde_json::from_str::<Run>(&json).expect("a run"), run);
    json
}

#[test]
fn a_run_comes_back_as_it_was() {
    let colors = [
        Color::Default,
        Color::Indexed(0),
        Color::Indexed(255),
        Color::Rgb(Rgb(0, 0, 0)),
        Color::Rgb(Rgb(0, 0, 200)),
        Color::Rgb(Rgb(255, 255, 255)),
    ];
    for (index, color) in colors.into_iter().enumerate() {
        assert_same(&Run {
            text: "a".into(),
            width: 1,
            style: Style {
                foreground: color,
                background: colors[5 - index],
                underline: UNDERLINES[index],
                underline_color: color,
                marks: Marks::BOLD.with(Marks::STRUCK),
            },
            link: Some(u32::MAX),
        });
    }
}

#[test]
fn a_plain_run_is_short() {
    let run = Run {
        text: "a".into(),
        width: 1,
        ..Run::default()
    };

    assert_eq!(assert_same(&run), r#"["a",1,null,null]"#);
}

#[test]
fn numbers_that_mean_nothing_do_no_harm() {
    let run: Run =
        serde_json::from_str(r#"["a",1,[4294967295,300,0,99,255],null]"#).expect("a run");

    assert_eq!(run.style.underline, Underline::None);
    assert_eq!(run.style.background, Color::Rgb(Rgb(0, 1, 44)));
}

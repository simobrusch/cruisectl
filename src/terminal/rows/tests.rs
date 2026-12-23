use super::*;

fn cell(character: char, width: u16) -> Cell<'static> {
    Cell {
        character,
        accents: "",
        width,
        style: Style::default(),
        link: None,
    }
}

const RED: Style = Style {
    foreground: Color::Indexed(1),
    background: Color::Default,
    underline: Underline::None,
    underline_color: Color::Default,
    marks: Marks(0),
};

#[test]
fn cells_that_look_the_same_are_one_run() {
    let mut row = Row::default();
    row.push(&cell('a', 1));
    row.push(&cell('世', 2));
    row.push(&Cell {
        style: RED,
        ..cell('b', 1)
    });
    row.push(&Cell {
        link: Some(7),
        ..cell('c', 1)
    });

    let runs: Vec<_> = row
        .runs
        .iter()
        .map(|run| (run.text.as_str(), run.width))
        .collect();
    assert_eq!(runs, [("a世", 3), ("b", 1), ("c", 1)]);
    assert_eq!((row.text().as_str(), row.width()), ("a世bc", 5));
    assert_eq!(row.runs[2].link, Some(7));
}

#[test]
fn blank_cells_at_the_end_are_left_out() {
    let row = |cells: &[Cell<'_>]| {
        let mut row = Row::default();
        for cell in cells {
            row.push(cell);
        }
        row.trimmed()
    };

    assert_eq!(row(&[cell(' ', 1), cell(' ', 1)]), Row::default());
    let text = row(&[cell(' ', 1), cell('a', 1), cell(' ', 1)]);
    assert_eq!((text.text().as_str(), text.width()), (" a", 2));
    let red = Cell {
        style: RED,
        ..cell(' ', 1)
    };
    assert_eq!(row(&[cell('a', 1), red, cell(' ', 1)]).width(), 2);
}

#[test]
fn a_run_tells_the_width_of_each_cell() {
    let run = Run {
        text: "ae\u{301}世👩\u{200d}👧".into(),
        ..Run::default()
    };

    let cells: Vec<_> = run.cells().collect();

    assert_eq!(
        cells,
        [
            ("a", 1),
            ("e\u{301}", 1),
            ("世", 2),
            ("👩\u{200d}", 2),
            ("👧", 2)
        ]
    );
}

#[test]
fn a_plain_row_is_short_as_json() {
    let mut row = Row::default();
    row.push(&cell('a', 1));
    let json = serde_json::to_string(&row).expect("json");

    assert_eq!(json, r#"{"runs":[["a",1,null,null]]}"#);
    assert_eq!(serde_json::from_str::<Row>(&json).expect("a row"), row);
}

#[test]
fn marks_add_up() {
    let marks = Marks::BOLD.with(Marks::HIDDEN);

    assert!(marks.has(Marks::BOLD) && marks.has(Marks::HIDDEN) && !marks.has(Marks::DIM));
}

#[test]
fn the_size_of_a_row_is_never_too_small() {
    let rgb = Color::Rgb(Rgb(255, 255, 255));
    let style = Style {
        foreground: rgb,
        background: rgb,
        underline: Underline::Dashed,
        underline_color: rgb,
        marks: Marks(63),
    };
    let run = |text: &str| Run {
        text: text.into(),
        width: 1_000,
        style,
        link: Some(u32::MAX),
    };
    let row = Row {
        runs: vec![run("\"\\\"\\"), run("世界"), run("")],
        wraps: true,
    };

    let json = serde_json::to_string(&row).expect("json").len();
    assert!(
        (json..json + 40).contains(&row.size()),
        "{json} {}",
        row.size()
    );
}

#[test]
fn a_plain_row_keeps_only_the_text() {
    let mut row = Row::default();
    row.push(&Cell {
        style: RED,
        ..cell('a', 1)
    });
    row.push(&Cell {
        link: Some(1),
        ..cell('世', 2)
    });
    row.push(&Cell {
        style: RED,
        ..cell(' ', 1)
    });

    let plain = row.plain();

    assert_eq!(
        (plain.text().as_str(), plain.width(), plain.runs.len()),
        ("a世", 3, 1)
    );
    assert_eq!(
        (plain.runs[0].style, plain.runs[0].link),
        (Style::default(), None)
    );
}

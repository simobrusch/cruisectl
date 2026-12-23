use super::*;

#[test]
fn only_numbers_in_the_form_of_a_command_are_harmless() {
    for answer in [
        "\x1b[0n",
        "\x1b[12;80R",
        "\x1b[?2026;2$y",
        "\x1b[>0;2600;1c",
    ] {
        assert!(is_harmless(answer), "{answer:?}");
    }
    for answer in [
        "",
        "\x1b[",
        "ls\n",
        "\x1b[0n\n",
        "\x1b]lls\x1b\\",
        "\x1b[ls\r",
        "\x1b[1ä",
    ] {
        assert!(!is_harmless(answer), "{answer:?}");
    }
}

#[test]
fn every_color_has_its_place() {
    let colors = Colors {
        foreground: Some(Rgb(1, 1, 1)),
        background: Some(Rgb(2, 2, 2)),
        cursor: Some(Rgb(3, 3, 3)),
        indexed: [(7, Rgb(4, 4, 4))].into(),
    };

    let known = [256, 257, 258, 7].map(|index| colors.get(index));
    assert_eq!(
        known,
        [1, 2, 3, 4].map(|value| Some(Rgb(value, value, value)))
    );
    assert_eq!(colors.get(8), None);
    assert_eq!(colors.get(300), None);
}

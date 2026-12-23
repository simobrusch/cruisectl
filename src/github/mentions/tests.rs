use super::*;

fn keys(text: &str) -> Vec<String> {
    mentions("", text, "")
        .into_iter()
        .map(|mention| mention.key.0)
        .collect()
}

#[test]
fn pay_1_is_not_in_pay_12() {
    assert_eq!(keys("PAY-12"), ["PAY-12"]);
    assert_eq!(keys("PAY-12 and PAY-1"), ["PAY-12", "PAY-1"]);
    for none in [
        "PAY-12a",
        "PAY-12é",
        "éPAY-12",
        "9PAY-12",
        "PAY-",
        "PAY-0",
        "PAY-012",
        "P-12",
        "-12",
        "2026-12-22",
        "PAY 12",
        "PAY--12",
        "PAY-x12",
        "PAY-12345678901",
    ] {
        assert_eq!(keys(none), [] as [&str; 0], "{none}");
    }
}

#[test]
fn lower_case_branches_count() {
    for branch in [
        "pay-12",
        "feat/pay-12-round-totals",
        "feat/Pay-12_round",
        "anna_pay-12",
        "fix-pay-12",
    ] {
        let found = mentions(branch, "", "");
        let key = StoryKey("PAY-12".into());
        let place = Place::Branch;
        assert_eq!(found, [Mention { key, place }], "{branch}");
    }
}

#[test]
fn each_place_names_a_key_once_and_in_order() {
    let found = mentions(
        "pay-12",
        "PAY-12: totals (pay-7, PAY-7)",
        "See https://shop.test/browse/PAY-9.\r\nFollow-up of (PAY-12).",
    );
    let found: Vec<_> = found.iter().map(|m| (m.key.0.as_str(), m.place)).collect();
    assert_eq!(
        found,
        [
            ("PAY-12", Place::Branch),
            ("PAY-12", Place::Title),
            ("PAY-7", Place::Title),
            ("PAY-9", Place::Body),
            ("PAY-12", Place::Body),
        ]
    );
}

#[test]
fn whatever_looks_like_a_key_is_found() {
    assert_eq!(
        keys("UTF-8, sha-256, CVE-2026-1234, A1-5"),
        ["UTF-8", "SHA-256", "CVE-2026", "A1-5"]
    );
}

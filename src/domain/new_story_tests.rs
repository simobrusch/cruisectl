use super::*;

fn field(kind: FormKind) -> FormField {
    FormField {
        id: "x".into(),
        name: "Team".into(),
        kind,
        is_required: true,
    }
}

fn options() -> Vec<Choice> {
    [("1", "Cards"), ("2", "Refunds")]
        .map(|(via, label)| Choice {
            via: via.into(),
            label: label.into(),
        })
        .into()
}

#[test]
fn values_have_the_form_that_jira_wants_and_can_be_read_again() {
    let cases = [
        (FormKind::Text, " a b ", json!("a b"), "a b"),
        (
            FormKind::LongText,
            "# A\n\nb",
            json!("# A\n\nb"),
            "# A\n\nb",
        ),
        (FormKind::Number, "2.5", json!(2.5), "2.5"),
        (
            FormKind::Date,
            "2026-12-31",
            json!("2026-12-31"),
            "2026-12-31",
        ),
        (FormKind::One(options()), "2", json!({"id": "2"}), "Refunds"),
        (
            FormKind::Many(options()),
            "1",
            json!([{"id": "1"}]),
            "Cards",
        ),
        (
            FormKind::Person(options()),
            "1",
            json!({"accountId": "1"}),
            "Cards",
        ),
        (FormKind::Labels, "a  b", json!(["a", "b"]), "a b"),
        (
            FormKind::Parent,
            "pay-12",
            json!({"key": "PAY-12"}),
            "PAY-12",
        ),
    ];
    for (kind, typed, value, shown) in cases {
        let field = field(kind);
        assert_eq!(field.value(typed), Ok(Some(value.clone())), "{typed}");
        assert_eq!(field.shown(&value), shown, "{typed}");
    }
}

#[test]
fn a_wrong_value_is_explained() {
    let cases = [
        (
            FormKind::Number,
            "many",
            "Team has to be a number, such as 2.5.",
        ),
        (
            FormKind::Number,
            "NaN",
            "Team has to be a number, such as 2.5.",
        ),
        (
            FormKind::Date,
            "31.12.",
            "Team has to be a date, such as 2026-12-31.",
        ),
        (
            FormKind::One(options()),
            "3",
            "Team has to be one of the options.",
        ),
        (
            FormKind::Parent,
            "epic",
            "Team has to be the key of an epic, such as PAY-12.",
        ),
    ];
    for (kind, typed, text) in cases {
        assert_eq!(field(kind).value(typed), Err(text.into()));
    }
}

#[test]
fn an_empty_text_is_no_value() {
    assert_eq!(field(FormKind::Number).value("  "), Ok(None));
    for value in [json!(null), json!(" "), json!([])] {
        assert!(is_empty(&value), "{value}");
    }
    assert!(!is_empty(&json!({"id": "1"})));
}

#[test]
fn only_required_fields_are_missing() {
    let optional = FormField {
        id: "labels".into(),
        is_required: false,
        ..field(FormKind::Labels)
    };
    let form = StoryForm {
        project: "PAY".into(),
        kinds: vec!["Story".into()],
        kind: "Story".into(),
        fields: vec![field(FormKind::Text), optional],
        cannot: Vec::new(),
        text: None,
        has_estimate: true,
    };

    assert_eq!(form.missing(&BTreeMap::new()), ["Team"]);
    let filled = BTreeMap::from([("x".to_string(), json!("a"))]);
    assert_eq!(form.missing(&filled), [] as [&str; 0]);
    assert_eq!(form.refusal(), None);
}

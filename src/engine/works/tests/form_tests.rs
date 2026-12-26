//! The forms of the answers, with the check that we do for `OpenCode`. It knows only some
//! words of JSON Schema, so a new one in a form has to be added there.

use serde_json::{Value, json};

use crate::agent::opencode_answer;
use crate::engine::works::outside::Reading;
use crate::engine::works::{build, plan};

fn find(answer: &Value, shape: &Value) -> Option<Value> {
    opencode_answer(&format!("Done.\n```json\n{answer:#}\n```"), shape)
}

#[test]
fn a_plan_of_opencode_is_read() {
    let shape = plan::shape();
    let good = json!({"steps": ["a"], "tests": ["b"], "risks": [], "cannot": null});
    let stuck = json!({"steps": [], "tests": [], "risks": [], "cannot": "No."});
    for answer in [&good, &stuck] {
        assert_eq!(find(answer, &shape).as_ref(), Some(answer));
    }
    assert!(matches!(plan::read(&good), Reading::Plan(_)));
    assert!(matches!(plan::read(&stuck), Reading::GaveUp(_)));

    for bad in [
        json!({"steps": ["a"], "tests": ["b"], "cannot": null}),
        json!({"steps": "a", "tests": [], "risks": [], "cannot": null}),
        json!({"steps": [1], "tests": [], "risks": [], "cannot": null}),
        json!({"steps": [], "tests": [], "risks": [], "cannot": false}),
        json!({"steps": [], "tests": [], "risks": [], "cannot": null, "more": 1}),
        json!({"cannot": null}),
    ] {
        assert_eq!(find(&bad, &shape), None, "{bad}");
    }
}

#[test]
fn what_opencode_says_after_building_is_read() {
    let shape = build::shape();
    let text = json!({"title": "Add a form", "summary": "It has one.", "sections": []});
    let built = json!({"pull_request": text, "cannot": null});
    let stuck = json!({"pull_request": text, "cannot": "The tests need a server."});
    for answer in [&built, &stuck] {
        assert_eq!(find(answer, &shape).as_ref(), Some(answer));
    }
    assert!(matches!(build::read(&built), Reading::Built(_)));
    assert!(matches!(build::read(&stuck), Reading::GaveUp(_)));

    for bad in [
        json!({}),
        json!({"cannot": null}),
        json!({"pull_request": {"title": "Add a form"}, "cannot": null}),
        json!({"pull_request": text, "cannot": 1}),
        json!({"pull_request": text, "cannot": null, "steps": []}),
    ] {
        assert_eq!(find(&bad, &shape), None, "{bad}");
    }
}

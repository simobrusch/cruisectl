//! The forms of the answers, with the check that we do for `OpenCode`. It knows only some
//! words of JSON Schema, so a new one in a form has to be added there.

use serde_json::{Value, json};

use crate::agent::opencode_answer;
use crate::domain::Sha;
use crate::domain::review::{Asked, read_review, shape as review_shape};
use crate::engine::works::outside::Reading;
use crate::engine::works::tests::team::story;
use crate::engine::works::{build, plan};
use crate::ready::{read_answer, ready_job};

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
    let built = json!({"cannot": null});
    let stuck = json!({"cannot": "The tests need a server."});
    for answer in [&built, &stuck] {
        assert_eq!(find(answer, &shape).as_ref(), Some(answer));
    }
    assert!(matches!(build::read(&built), Reading::Built(_)));
    assert!(matches!(build::read(&stuck), Reading::GaveUp(_)));

    for bad in [
        json!({}),
        json!({"cannot": 1}),
        json!({"cannot": null, "steps": []}),
    ] {
        assert_eq!(find(&bad, &shape), None, "{bad}");
    }
}

#[test]
fn what_opencode_says_about_a_story_is_read() {
    let job = ready_job(&story(), None);
    let shape = job.shape.schema();
    let ready = json!({"readiness": "ready", "reason": "", "parts": [], "questions": []});
    let unclear = json!({
        "readiness": "unclear", "reason": "Who?", "parts": ["a"], "questions": ["Who pays?"],
    });
    for answer in [&ready, &unclear] {
        assert_eq!(find(answer, &shape).as_ref(), Some(answer));
        assert!(read_answer(answer).is_ok());
    }

    for bad in [
        json!({}),
        json!({"readiness": "ready"}),
        json!({"readiness": 1, "reason": "", "parts": [], "questions": []}),
        json!({"readiness": "ready", "reason": null, "parts": [], "questions": []}),
        json!({"readiness": "ready", "reason": "", "parts": "a", "questions": []}),
        json!({"readiness": "ready", "reason": "", "parts": [], "questions": [], "more": 1}),
    ] {
        assert_eq!(find(&bad, &shape), None, "{bad}");
    }
}

#[test]
fn a_review_of_opencode_is_read() {
    let shape = review_shape();
    let commit = Sha("a1".into());
    let asked = Asked {
        commit: &commit,
        criteria: &["Visa works".into()],
        has_description: true,
        changes: &[],
        earlier: &[],
    };
    let proof = json!({ "kind": "test", "path": "src/pay.rs", "line": null, "name": "pays" });
    let good = json!({
        "criteria": [
            { "number": 1, "answer": "met", "words": "The form takes one", "proof": proof },
        ],
        "description": "fits",
        "findings": [{
            "about": "code",
            "criterion": null,
            "path": "src/pay.rs",
            "line": 2,
            "words": "It forgets yen",
            "weight": "high",
        }],
        "earlier": [{ "number": 1, "now": "gone", "line": null, "words": "Yen work" }],
        "checked": ["The form"],
    });
    let with = |part: &str, value: Value| {
        let mut answer = good.clone();
        answer[part] = value;
        answer
    };
    let empty = with("findings", json!([]));
    let first = with("earlier", json!([]));
    for answer in [&good, &empty, &first] {
        assert_eq!(find(answer, &shape).as_ref(), Some(answer));
    }
    let review = read_review(&first, &asked).expect("a review");
    assert_eq!(review.findings.len(), 1);

    for bad in [
        with("checked", json!("The form")),
        with("description", json!("maybe")),
        with("findings", json!([{ "words": "It forgets yen" }])),
        with("more", json!(1)),
        json!({ "findings": [] }),
    ] {
        assert_eq!(find(&bad, &shape), None, "{bad}");
    }
}

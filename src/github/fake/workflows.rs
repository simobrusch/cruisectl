//! What the fake GitHub says about workflows and their files.

use serde_json::{Value, json};

use super::Reply;

/// A workflow in the list of its repo.
pub(crate) fn workflow(id: u64, name: &str, path: &str, state: &str) -> Value {
    json!({"id": id, "name": name, "path": path, "state": state})
}

fn blob(text: Option<&str>) -> Value {
    json!({"text": text, "isTruncated": false})
}

/// The folder with the workflows on the default branch: each path with its text.
pub(crate) fn files(files: &[(&str, &str)]) -> Reply {
    let entry = |(path, text): &(&str, &str)| json!({"path": path, "object": blob(Some(text))});
    let entries: Vec<Value> = files.iter().map(entry).collect();
    let folder = (!files.is_empty()).then(|| json!({ "entries": entries }));
    Reply::graph(&json!({"repository": {"object": folder}}), &[])
}

/// Where a question about one workflow file looks.
#[derive(Clone, Copy)]
pub(crate) enum Place<'a> {
    /// There is no such branch or tag.
    Nowhere,
    /// It has no such file.
    Without,
    /// A branch, or a tag that is only a name.
    With(&'a str),
    /// A tag with a text of its own.
    TagWith(&'a str),
}

impl Place<'_> {
    fn json(self) -> Value {
        let file = |text| json!({"file": {"object": blob(Some(text))}});
        match self {
            Self::Nowhere => Value::Null,
            Self::Without => json!({"target": {"file": null}}),
            Self::With(text) => json!({ "target": file(text) }),
            Self::TagWith(text) => json!({"target": {"target": file(text)}}),
        }
    }
}

/// The same file on `main`, which is the default branch, and where the user wants
/// to start it.
pub(crate) fn file(is_on_default: bool, there: Place) -> Reply {
    let on_default = is_on_default.then(|| json!({"path": ".github/workflows/ci.yml"}));
    let repo = json!({
        "defaultBranchRef": {"name": "main", "target": {"file": on_default}},
        "ref": there.json(),
    });
    Reply::graph(&json!({ "repository": repo }), &[])
}

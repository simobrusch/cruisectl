//! Which block of the edited text is which block of the original.

use serde_json::json;

use super::*;

fn table(layout: &str, id: &str, words: &str) -> Value {
    let row = |kind: &str, words: &str| node("tableRow", &[node(kind, &[para(words)])]);
    json!({"type":"table","attrs":{"layout":layout,"localId":id},
        "content":[row("tableHeader", "Head"), row("tableCell", words)]})
}

fn without_id(words: &str) -> Value {
    para(words)
}

#[test]
fn of_equal_blocks_the_edited_one_changes() {
    let blocks = [known("same", "1"), known("x", "2"), known("same", "3")];
    assert_eq!(
        edited(&blocks, "same", "new"),
        json!([without_id("new"), blocks[1], blocks[2]])
    );
    // Both around it, and one in the middle of many.
    let story = opened(&blocks);
    assert_eq!(
        closed(&story, "same\n\nnew\n\nsame\n"),
        json!([blocks[0], without_id("new"), blocks[2]])
    );
    let many: Vec<_> = (0..5).map(|id| known("same", &id.to_string())).collect();
    assert_eq!(
        closed(&opened(&many), "a\n\nsame\n\nb\n\nsame\n\nsame\n"),
        json!([without_id("a"), many[1], without_id("b"), many[3], many[4]])
    );
    let lists = [
        tasks("l1", &[task("1", "TODO", "a")]),
        para("x"),
        tasks("l2", &[task("2", "TODO", "a")]),
    ];
    let after = edited(&lists, "- [ ] a", "- [x] a");
    assert_eq!(after[0], tasks("l1", &[task("1", "DONE", "a")]));
    assert_eq!(after[2], lists[2]);
    let tables = [
        table("center", "1", "a"),
        para("x"),
        table("default", "2", "a"),
    ];
    let after = edited(&tables, "| a |", "| b |");
    assert_eq!(
        after,
        json!([table("center", "1", "b"), tables[1], tables[2]])
    );
}

#[test]
fn a_moved_block_is_found_among_equal_ones() {
    let blocks = [
        known("a", "1"),
        known("same", "2"),
        known("b", "3"),
        known("same", "4"),
    ];
    let story = opened(&blocks);
    assert_eq!(
        closed(&story, "b\n\na\n\nsame\n\nsame\n"),
        json!([blocks[2], blocks[0], blocks[1], blocks[3]])
    );
}

#[test]
fn thousands_of_blocks_are_matched_quickly() {
    let blocks: Vec<_> = (0..6_000)
        .map(|at| known(&format!("text {}", at % 1_500), &at.to_string()))
        .collect();
    let story = opened(&blocks);
    let mut lines: Vec<_> = story.text().split("\n\n").collect();
    lines.insert(1, "first");
    lines.insert(3_000, "middle");
    lines.push("last");
    let start = std::time::Instant::now();
    let after = closed(&story, &lines.join("\n\n"));
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
    let same = after.as_array().expect("a list").iter();
    let kept = same.filter(|block| block.get("attrs").is_some());
    assert_eq!(kept.cloned().collect::<Vec<_>>(), blocks);
}

#[test]
fn spaces_that_an_editor_strips_are_no_edit() {
    let code = |words: &str, id: &str| json!({"type":"codeBlock","attrs":{"localId":id},"content":[text(words)]});
    let blocks = [
        code("a  \n\t\nb\t", "1"),
        node(
            "bulletList",
            &[node("listItem", &[para("x"), code("in \n  \nlist", "2")])],
        ),
        node("blockquote", &[code("in \n \nquote", "3")]),
        code("a\n\nb", "4"),
        para("end"),
    ];
    let story = opened(&blocks);
    let lines: Vec<_> = story.text().split('\n').map(str::trim_end).collect();
    let stripped = lines.join("\n");
    assert_ne!(stripped, story.text());
    assert_eq!(closed(&story, &stripped), json!(blocks));
    let after = closed(&story, &stripped.replace("end", "new"));
    assert_eq!(
        after,
        json!([blocks[0], blocks[1], blocks[2], blocks[3], para("new")])
    );
    // Two that differ only in such spaces are still told apart.
    let near = [code("a ", "1"), code("a", "2")];
    let story = opened(&near);
    assert_eq!(closed(&story, "```\na\n```"), json!([near[1]]));
}

#[test]
fn an_empty_story_saved_as_one_empty_line_is_unchanged() {
    let story = opened(&[]);
    assert_eq!(story.close("\n"), Ok(doc(&[])));
    assert_eq!(story.close(""), Ok(doc(&[])));
    let blank = [json!({"type":"paragraph","attrs":{"localId":"1"}})];
    assert_eq!(opened(&blank).close(""), Ok(doc(&blank)));
}

#[test]
fn tasks_keep_their_ids_beside_new_ones() {
    let list = tasks(
        "list",
        &[
            task("1", "TODO", "a"),
            task("2", "TODO", "b"),
            task("3", "DONE", "c"),
        ],
    );
    let ids = |text: &str| -> (Value, Vec<Value>) {
        let after = closed(&opened(std::slice::from_ref(&list)), text);
        let items = after[0]["content"].as_array().expect("a list");
        let ids = items.iter().map(|item| item["attrs"]["localId"].clone());
        (after[0]["attrs"]["localId"].clone(), ids.collect())
    };
    let (list_id, all) = ids("- [ ] a\n- [ ] b, better\n- [x] c\n- [ ] new");
    assert_eq!(list_id, "list");
    assert_eq!(all[..3], [json!("1"), json!("2"), json!("3")]);
    assert_ne!(all[3], json!(""));
    // A new one in front, and one that is reworded.
    let (list_id, all) = ids("- [ ] new\n- [ ] a\n- [ ] b\n- [x] c, better");
    assert_eq!(list_id, "list");
    assert_eq!(all[1..], [json!("1"), json!("2"), json!("3")]);
}

#[test]
fn an_edited_table_keeps_its_layout() {
    let blocks = [table("center", "1", "a"), table("default", "2", "b")];
    let after = edited(&blocks, "| b |", "| c |");
    assert_eq!(after, json!([blocks[0], table("default", "2", "c")]));
    // Moved and edited, and beside one that is new.
    let story = opened(&[para("x"), blocks[0].clone()]);
    let after = closed(&story, "| Head |\n| --- |\n| z |\n\nx\n");
    assert_eq!(after, json!([table("center", "1", "z"), para("x")]));
}

#[test]
fn a_no_break_space_at_the_end_is_kept() {
    let blocks = [
        known("a\u{a0}", "1"),
        json!({"type":"heading","attrs":{"level":1},"content":[text("b\u{a0}")]}),
        node("bulletList", &[node("listItem", &[para("c\u{a0}")])]),
        known("\u{a0}", "2"),
        json!({"type":"codeBlock","content":[text("d\n\u{a0}\n\u{a0}")]}),
        para("end"),
    ];
    let after = edited(&blocks, "end", "new");
    assert_eq!(
        after,
        json!([
            blocks[0],
            blocks[1],
            blocks[2],
            blocks[3],
            blocks[4],
            para("new")
        ])
    );
}

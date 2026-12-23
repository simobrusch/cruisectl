//! What Markdown can't express, and what the user does with it.

use serde_json::json;

use super::*;

#[test]
fn what_markdown_lacks_becomes_a_short_placeholder() {
    let underlined = json!({"type":"text","text":"must","marks":[{"type":"underline"}]});
    let centered = json!({"type":"paragraph","marks":[{"type":"alignment","attrs":{"align":"center"}}],
        "content":[text("in the middle")]});
    let long = "Only for customers *with* {{a contract}} that is older than two years";
    let story = opened(&[
        node(
            "paragraph",
            &[
                text("Ask "),
                anna(),
                text(" "),
                json!({"type":"status","attrs":{"text":"In_Progress *now*","color":"blue"}}),
                text(" "),
                json!({"type":"date","attrs":{"timestamp":"1735689600000"}}),
                text(" "),
                json!({"type":"inlineCard","attrs":{"url":"https://example.com/browse/PAY-1"}}),
                text(" "),
                underlined,
            ],
        ),
        panel(long),
        json!({"type":"mediaSingle","content":[{"type":"media","attrs":{"id":"m","type":"file","collection":""}}]}),
        centered,
        json!({"type":"hologram","content":[para("odd")]}),
        json!(null),
    ]);
    assert_eq!(
        story.text(),
        "Ask {{mention 1: @Anna}} {{status 2: In_Progress now}} {{date 3: 2025-01-01}} \
         {{card 4: https://example.com/browse/PAY-1}} {{text 5: \"must\"}}\n\n\
         {{panel 6: \"Only for customers with a contra…\"}}\n\n\
         {{image 7}}\n\n\
         {{paragraph 8: \"in the middle\"}}\n\n\
         {{block 9: \"odd\"}}\n\n\
         {{block 10}}\n"
    );
}

#[test]
fn a_mention_survives_an_edit_beside_it() {
    let ask = node("paragraph", &[text("Ask "), anna(), text(" first")]);
    assert_eq!(
        edited(&[ask], "first", "**again**"),
        json!([node(
            "paragraph",
            &[
                text("Ask "),
                anna(),
                text(" "),
                json!({"type":"text","text":"again","marks":[{"type":"strong"}]})
            ]
        )])
    );
}

#[test]
fn a_placeholder_can_be_moved() {
    let story = opened(&[node("paragraph", &[text("Ask "), anna()]), para("end")]);
    // In bold, and wrapped by the editor.
    let after = closed(&story, "end\n\n- **Who: {{mention\n  1: @Anna}}**\n");
    let who = json!({"type":"text","text":"Who:","marks":[{"type":"strong"}]});
    let line = node("paragraph", &[who, text(" "), anna()]);
    assert_eq!(
        after,
        json!([
            para("end"),
            node("bulletList", &[node("listItem", &[line])])
        ])
    );
}

#[test]
fn a_missing_placeholder_is_named() {
    let story = opened(&[
        node("paragraph", &[text("Ask "), anna()]),
        panel("p"),
        para("end"),
    ]);
    let problem = story.close("Ask\n\nend\n").expect_err("two are missing");
    let names: Vec<_> = problem.missing.iter().map(ToString::to_string).collect();
    assert_eq!(names, ["{{mention 1: @Anna}}", "{{panel 2: \"p\"}}"]);
    assert!(problem.can_be_confirmed());
    assert_eq!(
        problem.to_string(),
        "Missing: {{mention 1: @Anna}}, {{panel 2: \"p\"}}."
    );
    // Only what was confirmed may go.
    let left = story
        .close_without("Ask\n\nend\n", &problem.missing[..1])
        .expect_err("one is missing");
    assert_eq!(left.missing, problem.missing[1..]);
    let document = story.close_without("Ask\n\nend\n", &problem.missing);
    assert_eq!(document, Ok(doc(&[para("Ask"), para("end")])));
}

#[test]
fn a_doubled_placeholder_is_refused() {
    let story = opened(&[node("paragraph", &[text("Ask "), anna()])]);
    let twice = "Ask {{mention 1: @Anna}} and {{mention 1: @Anna}}";
    let problem = story.close(twice).expect_err("it is doubled");
    assert_eq!(problem.doubled.len(), 1);
    assert!(!problem.can_be_confirmed());
    assert_eq!(problem.to_string(), "More than once: {{mention 1: @Anna}}.");
    let same = story.close_without(twice, &problem.doubled);
    assert_eq!(same, Err(problem));
}

#[test]
fn an_unknown_placeholder_is_refused() {
    let story = opened(&[node("paragraph", &[text("Ask "), anna()])]);
    let problem = story
        .close("Ask {{mention 1: @Bob}} {{panel 0}} {{panel 99999999999999999999999: \"x\"}}")
        .expect_err("nobody knows them");
    assert_eq!(
        problem.unknown,
        [
            "{{mention 1: @Bob}}",
            "{{panel 0}}",
            "{{panel 99999999999999999999999: \"x\"}}"
        ]
    );
    assert_eq!(problem.missing.len(), 1);
    assert!(!problem.can_be_confirmed());
    assert!(
        problem
            .to_string()
            .ends_with("To keep one as text, put a backslash in front: \\{{mention 1: @Bob}}."),
        "{problem}"
    );
    let kept = "Ask {{mention 1: @Anna}} \\{{mention 1: @Bob}}";
    assert_eq!(
        closed(&story, kept)[0]["content"][2],
        text(" {{mention 1: @Bob}}")
    );
    // Other braces are only text.
    let free = opened(&[para("a")]);
    let content = closed(&free, "{{ name }} {{item 1}} {{mention}} {{{x}}}");
    assert_eq!(
        content,
        json!([para("{{ name }} {{item 1}} {{mention}} {{{x}}}")])
    );
}

#[test]
fn text_that_looks_like_a_placeholder_stays_text() {
    let lookalike = "{{mention 1: @Anna}} {{{panel 2}} {{ name }}";
    let blocks = [
        // In two pieces, and with something invisible in it.
        node(
            "paragraph",
            &[text("Say {{men"), text("tion\u{200b} 1: @Anna}} a")],
        ),
        node("paragraph", &[anna(), text(lookalike)]),
        node(
            "paragraph",
            &[json!({"type":"text","text":lookalike,"marks":[{"type":"code"}]})],
        ),
        json!({"type":"codeBlock","content":[text(lookalike)]}),
    ];
    let story = opened(&blocks);
    assert!(
        story.text().starts_with("Say \\{{mention 1: @Anna}} a\n"),
        "{}",
        story.text()
    );
    assert!(story.text().contains("{{ name }}"));
    let after = edited(&blocks, "Say", "Tell");
    assert_eq!(after[0], para("Tell {{mention 1: @Anna}} a"));
    let after = edited(&blocks, "}}\\", "}} b \\");
    assert_eq!(
        after[1],
        node("paragraph", &[anna(), text(&format!(" b {lookalike}"))])
    );
}

#[test]
fn a_block_placeholder_goes_only_where_jira_allows() {
    let story = opened(&[panel("p")]);
    let hold = "{{panel 1: \"p\"}}";
    let item = |words: &str| node("bulletList", &[node("listItem", &[para(words)])]);
    let with = |text: &str| closed(&story, &text.replace('@', hold));
    assert_eq!(with("a @ b"), json!([para("a"), panel("p"), para("b")]));
    assert_eq!(
        with("- a @ b\n- c"),
        json!([item("a"), panel("p"), para("b"), item("c")])
    );
    assert_eq!(
        with("> a\n>\n> @"),
        json!([node("blockquote", &[para("a")]), panel("p")])
    );
    assert_eq!(with("# a @")[1], panel("p"));
    assert_eq!(with("- [ ] a @")[1], panel("p"));
    let table = with("| @ |\n| --- |");
    assert_eq!(
        table[0]["content"][0]["content"][0]["content"],
        json!([panel("p")])
    );
}

#[test]
fn an_expand_changes_its_type_with_its_place() {
    let expand = |kind: &str| json!({"type":kind,"attrs":{"title":"t"},"content":[para("i")]});
    let table = |inner: Value| {
        node(
            "table",
            &[node("tableRow", &[node("tableHeader", &[inner])])],
        )
    };
    let hold = "{{expand 1: \"t\"}}";
    let story = opened(&[table(expand("nestedExpand"))]);
    assert_eq!(story.text(), format!("| {hold} |\n| --- |\n"));
    assert_eq!(closed(&story, hold), json!([expand("expand")]));
    let story = opened(&[expand("expand")]);
    let after = closed(&story, &format!("| {hold} |\n| --- |\n"));
    assert_eq!(after, json!([table(expand("nestedExpand"))]));
    // It needs attributes there, even without a title.
    let plain = json!({"type":"expand","content":[para("i")]});
    let story = opened(&[plain]);
    let after = closed(&story, "| {{expand 1: \"i\"}} |\n| --- |\n");
    let inner = json!({"type":"nestedExpand","attrs":{},"content":[para("i")]});
    assert_eq!(after, json!([table(inner)]));
}

#[test]
fn an_expand_that_no_cell_can_hold_goes_behind_the_table() {
    let inner = node(
        "table",
        &[node("tableRow", &[node("tableHeader", &[para("deep")])])],
    );
    let wide = json!([{"type":"breakout","attrs":{"mode":"wide"}}]);
    for expand in [
        json!({"type":"expand","attrs":{"title":"t"},"content":[inner]}),
        json!({"type":"expand","attrs":{"title":"t"},"marks":wide,"content":[para("i")]}),
        json!({"type":"expand","attrs":{"title":"t"},"content":[]}),
    ] {
        let story = opened(std::slice::from_ref(&expand));
        let after = story.close("| {{expand 1: \"t\"}} |\n| --- |\n");
        let after = after.expect("can be closed");
        assert_eq!(after["content"][1], expand);
        let cell = &after["content"][0]["content"][0]["content"][0];
        assert_eq!(cell["content"], json!([{"type":"paragraph"}]));
    }
}

#[test]
fn a_cell_that_is_put_away_puts_away_all_of_it() {
    let list = node(
        "bulletList",
        &[node("listItem", &[node("paragraph", &[anna()])])],
    );
    let tasks = tasks("t", &[task("1", "TODO", "a")]);
    let row =
        |kind: &str, inner: &Value| node("tableRow", &[node(kind, std::slice::from_ref(inner))]);
    let table = node(
        "table",
        &[row("tableHeader", &list), row("tableCell", &tasks)],
    );
    let story = opened(&[table.clone(), para("end")]);
    assert_eq!(
        story.text(),
        "| {{list 1: \"@Anna\"}} |\n| --- |\n| {{list 2: \"a\"}} |\n\nend\n"
    );
    let after = closed(&story, &story.text().replace("end", "new"));
    assert_eq!(after, json!([table, para("new")]));
}

#[test]
fn small_text_may_stand_in_a_cell() {
    let marks = json!([{"type":"fontSize","attrs":{"fontSize":"small"}}]);
    let small = json!({"type":"paragraph","marks":marks,"content":[text("fine print")]});
    let story = opened(std::slice::from_ref(&small));
    let after = closed(&story, "| {{paragraph 1: \"fine print\"}} |\n| --- |\n");
    assert_eq!(
        after[0]["content"][0]["content"][0]["content"],
        json!([small])
    );
}

#[test]
fn nothing_invisible_reaches_the_editor() {
    let bad = "a\u{1b}[31m\u{7}\u{202e}b";
    let blocks = [
        para(bad),
        panel(bad),
        json!({"type":"codeBlock","attrs":{"language":bad},"content":[text(bad)]}),
        json!({"type":"codeBlock","content":[text(bad)]}),
        node(
            "paragraph",
            &[json!({"type":"mention","attrs":{"id":"1","text":bad}})],
        ),
        json!({"type":bad}),
    ];
    let story = opened(&blocks);
    let odd = |c: char| (c.is_control() && c != '\n') || c == '\u{202e}';
    assert!(!story.text().contains(odd), "{:?}", story.text());
    let after = story.close(&format!("new\n\n{}", story.text()));
    let after = after.expect("can be closed");
    assert_eq!(after["content"][0], para("new"));
    for (at, block) in blocks.iter().enumerate() {
        assert_eq!(after["content"][at + 1], *block);
    }
}

#[test]
fn a_link_jira_may_have_but_we_do_not_write_is_kept() {
    let link = json!({"type":"text","text":"here","marks":[
        {"type":"link","attrs":{"href":"/browse/PAY-1"}}]});
    let blocks = [node("paragraph", &[text("See "), link.clone()])];
    let story = opened(&blocks);
    assert_eq!(story.text(), "See {{text 1: \"here\"}}\n");
    let after = story.close(&story.text().replace("See", "Look"));
    assert_eq!(after, Ok(doc(&[node("paragraph", &[text("Look "), link])])));
}

#[test]
fn a_link_around_a_placeholder_shows_its_address() {
    let story = opened(&[node("paragraph", &[anna()])]);
    let href = "https://example.com/a";
    let link = json!({"type":"text","text":href,"marks":[{"type":"link","attrs":{"href":href}}]});
    assert_eq!(
        closed(&story, &format!("[{{{{mention 1: @Anna}}}}]({href})")),
        json!([node("paragraph", &[anna(), link])])
    );
}

#[test]
fn a_table_with_widths_is_not_flattened() {
    let cell = |attrs: Value| {
        node(
            "table",
            &[node(
                "tableRow",
                &[json!({"type":"tableHeader","attrs":attrs,"content":[para("A")]})],
            )],
        )
    };
    assert_eq!(
        opened(&[cell(json!({"colwidth":[120]}))]).text(),
        "{{table 1: \"A\"}}\n"
    );
    assert_eq!(
        opened(&[cell(json!({"colspan":2}))]).text(),
        "{{table 1: \"A\"}}\n"
    );
    let plain = json!({"colspan":1,"rowspan":1,"background":null});
    assert_eq!(opened(&[cell(plain)]).text(), "| A |\n| --- |\n");
}

#[test]
fn an_aligned_paragraph_stays_out_of_lists_but_not_of_cells() {
    let marks = json!([{"type":"alignment","attrs":{"align":"end"}}]);
    let aligned = json!({"type":"paragraph","marks":marks,"content":[text("right")]});
    let cell = |inner: &Value| {
        let head = node("tableHeader", std::slice::from_ref(inner));
        node("table", &[node("tableRow", &[head])])
    };
    let hold = "{{paragraph 1: \"right\"}}";
    let story = opened(&[cell(&aligned)]);
    assert_eq!(story.text(), format!("| {hold} |\n| --- |\n"));
    assert_eq!(
        closed(&story, &format!("- a {hold}")),
        json!([
            node("bulletList", &[node("listItem", &[para("a")])]),
            aligned
        ])
    );
    let story = opened(std::slice::from_ref(&aligned));
    assert_eq!(
        closed(&story, &format!("| {hold} |\n| --- |")),
        json!([cell(&aligned)])
    );
}

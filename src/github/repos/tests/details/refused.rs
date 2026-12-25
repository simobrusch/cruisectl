//! Parts that GitHub refuses or fails to give, and how long that is remembered.

use super::*;

/// A comment by an AI about a line. Without its author, it looks like one of a
/// person, which nobody has to answer before a merge.
fn comment_of_an_ai() -> Value {
    json!({
        "id": "T1",
        "isResolved": false,
        "isOutdated": false,
        "path": "src/webhook.rs",
        "line": 42,
        "originalLine": 42,
        "originalStartLine": null,
        "diffSide": "RIGHT",
        "startDiffSide": null,
        "subjectType": "LINE",
        "viewerCanReply": true,
        "viewerCanResolve": true,
        "viewerCanUnresolve": false,
        "comments": {"totalCount": 1, "nodes": [{
            "id": "C1",
            "body": "This never ends.",
            "author": robot(),
            "createdAt": "2026-12-23T09:00:00Z",
            "isCopilotCodeReview": false,
            "state": "SUBMITTED",
        }]},
    })
}

fn not_all() -> Gap {
    Gap::SourceFailed("all of the pull request".into())
}

#[tokio::test(start_paused = true)]
async fn a_refused_part_stays_a_doubt_until_it_is_read() {
    let author = "threads.nodes.0.comments.nodes.0.author";
    let author = format!("repository.pullRequest.{author}");
    // GitHub doesn't always say what an error is about.
    for path in [&*author, "repository.pullRequest", "repository", ""] {
        let world = world(with(&json!({"threads": [comment_of_an_ai()]}))).await;
        let mut answer = world.edit(|shop| shop.answer_in_full(7));
        let at = format!("/{}", author.replace('.', "/"));
        *answer.pointer_mut(&at).expect("an author") = Value::Null;
        let reply = Reply::graph(&answer, &[("FORBIDDEN", path)]);
        world.edit(|shop| shop.whole = Some(reply));

        let first = only(world.fetch(&whole()).await);
        assert_eq!(unproven(&first), [not_all()], "{path:?}");
        for _ in 0..2 {
            after(65).await;
            let later = only(world.fetch(&next()).await);
            assert_eq!(unproven(&later), [not_all()], "{path:?}");
        }
        assert_eq!(world.asked("WholePr").len(), 2, "not every minute");

        world.edit(|shop| shop.whole = None);
        after(65).await;
        let read = only(world.fetch(&next()).await);
        let open = Flaw::OpenAiRemark(RemarkId("C1".into()));
        assert_eq!(flaws(&read), [open], "{path:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_error_above_a_list_concerns_all_in_it() {
    for (path, is_about_it) in [
        ("", true),
        ("repository", true),
        ("repository.pullRequests", true),
        ("repository.pullRequests.nodes", true),
        ("repository.pullRequests.nodes.0.author", true),
        ("repository.pullRequests.nodes.1", false),
        ("repository.defaultBranchRef", false),
    ] {
        let world = world(fine()).await;
        assert!(is_clean(&only(world.fetch(&whole()).await)));
        let mut listed = fine();
        listed.as_object_mut().expect("an object").remove("whole");
        let data = json!({"repository": {
            "viewerPermission": "WRITE",
            "defaultBranchRef": null,
            "pullRequests": {
                "pageInfo": {"hasNextPage": false, "endCursor": null},
                "nodes": [listed],
            },
        }});
        world.breaks(PAY, Reply::graph(&data, &[("FORBIDDEN", path)]));
        after(65).await;

        let pr = only(world.fetch(&next()).await);

        assert_eq!(is_clean(&pr), !is_about_it, "{path:?}");
        if is_about_it {
            assert_eq!(unproven(&pr), [not_all()], "{path:?}");
        }
    }
}

/// Only another question has it, and that one can fail alone.
#[tokio::test(start_paused = true)]
async fn files_that_failed_once_are_read_again() {
    let file = json!({"path": "src/new.rs", "changeType": "RENAMED"});
    let world = world(with(&json!({"files": [file]}))).await;
    let path = "/repos/shop/pay/pulls/7/files";
    world.fake.on("GET", API, path, Reply::says(500, "Oops"));
    let files = json!([{"filename": "src/new.rs", "previous_filename": "src/old.rs"}]);
    world.fake.on("GET", API, path, Reply::json(200, &files));

    let first = only(world.fetch(&whole()).await);
    let failed = Gap::SourceFailed("changed files".into());
    assert_eq!(unproven(&first), [failed]);

    after(65).await;
    let second = only(world.fetch(&next()).await);

    assert!(is_clean(&second), "{:?}", second.clean);
}

//! A change can wait behind another one. What was read before it is old by then, so it
//! must not go out any more.

use std::time::Duration;

use reqwest::Method;
use serde_json::{Value, json};

use super::fixture::{about, changes, github, head, now, pr, send, with};
use crate::domain::{Deed, Effort, MergeMethod, PartHash};
use crate::github::error::Failed;
use crate::github::fake::{API, Data, Reply};

const ALEX: &str = "101";
const OTHER: &str = "/repos/shop/pay/actions/runs/8/cancel";

fn repo(of: &Value) -> Reply {
    Reply::graph(&json!({"repository": of}), &[]).after(Duration::from_secs(2))
}

fn before_merge() -> Reply {
    repo(&json!({
        "mergeCommitAllowed": true,
        "squashMergeAllowed": true,
        "rebaseMergeAllowed": true,
        "pullRequest": {
            "state": "OPEN",
            "isDraft": false,
            "headRefOid": "a1",
            "baseRefName": "main",
            "isInMergeQueue": false,
            "isMergeQueueEnabled": false,
            "stack": null,
        },
    }))
}

fn before_description() -> Reply {
    let edits = json!({"totalCount": 0, "nodes": []});
    let pr = json!({
        "id": "PR_7",
        "state": "OPEN",
        "body": "They got lost.",
        "viewerCanUpdate": true,
        "userContentEdits": edits,
    });
    about(&pr).after(Duration::from_secs(2))
}

fn before_deletion() -> Reply {
    repo(&json!({
        "id": "R_1",
        "defaultBranchRef": {"name": "main"},
        "ref": {"target": {"oid": "a1"}},
        "into": {"totalCount": 0},
        "from": {"totalCount": 0},
        "pullRequest": {
            "state": "MERGED",
            "headRefOid": "a1",
            "headRefName": "feat/7",
            "isCrossRepository": false,
        },
    }))
}

#[tokio::test(start_paused = true)]
async fn nothing_goes_out_on_an_old_reading() {
    let (pr, head) = (pr(), head());
    let slow = |of: Value| about(&of).after(Duration::from_secs(2));
    let ready = Deed::SetDraft {
        pr: pr.clone(),
        head: head.clone(),
        draft: false,
    };
    let people = Deed::AskReviewers {
        pr: pr.clone(),
        head: head.clone(),
        people: vec!["lena".into()],
    };
    let copilot = Deed::AskCopilot {
        pr: pr.clone(),
        head: head.clone(),
        effort: Effort::Lite,
    };
    let merge = Deed::Merge {
        pr: pr.clone(),
        head: head.clone(),
        base: "main".into(),
        method: Some(MergeMethod::Rebase),
        title: String::new(),
        body: String::new(),
    };
    let describe = Deed::Describe {
        pr: pr.clone(),
        part: "Written by an agent.".into(),
        was: PartHash(None),
    };
    let delete = Deed::DeleteBranch {
        pr,
        branch: "feat/7".into(),
        head,
    };
    for (deed, name, reply) in [
        (ready, "PrNow", slow(with(now(), "isDraft", true))),
        (people, "PrNow", slow(now())),
        (copilot, "PrNow", slow(now())),
        (merge, "MergeNow", before_merge()),
        (describe, "Description", before_description()),
        (delete, "BranchNow", before_deletion()),
    ] {
        let (fake, client) = github(Data::default().query(name, reply)).await;
        let slow = Reply::json(202, &json!({})).after(Duration::from_secs(9));
        fake.on("POST", API, OTHER, slow);
        let other = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let at = ["repos", "shop", "pay", "actions", "runs", "8", "cancel"];
            client.send(ALEX, Method::POST, &at, &json!({})).await
        };

        let (made, other) = tokio::join!(send(&client, &deed), other);

        assert!(other.is_ok(), "{other:?}");
        let why = "The last look at GitHub is too old by now. Try again.";
        assert_eq!(made, Err(Failed::NotSent(why.into())), "{deed:?}");
        let sent = changes(&fake);
        assert!(sent.iter().all(|seen| seen.url.path() == OTHER), "{sent:?}");
    }
}

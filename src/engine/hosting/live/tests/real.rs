//! All real parts together. Only Jira and the program of the agent are made up.

use std::ffi::OsString;
use std::sync::Arc;

use super::stage::*;
use crate::agent::tests::with_login;
use crate::domain::{AgentAnswer, SessionState};
use crate::engine::hosting::folders::tests::Site;
use crate::engine::hosting::live::Live;
use crate::engine::sessions::tests::support::Looker;
use crate::git::tests::world::{environment, has_sandbox};

/// Commits a file and leaves another one, once the user has answered.
const AGENT: &str = "#!/bin/sh
grep -q 'Build it with care' \"$TMPDIR/cruisectl-task.md\" || exit 3
echo 'May I?'
read -r answer
echo \"$answer\" >answer.txt
git add answer.txt && git commit --quiet -m 'Answer' || exit 4
echo half >half.txt
";

/// From the look at the story to the commits on the branch of the user.
#[tokio::test]
async fn an_agent_works_with_the_user_and_its_commits_get_onto_the_branch() {
    let site = Site::with("agents = [\"claude\"]").await;
    if !has_sandbox(&site.world.git) {
        return;
    }
    std::fs::create_dir_all(site.world.path("bin")).expect("folder");
    site.world.script("bin/claude", AGENT);
    let mut stage = Stage::without_agents().await;
    let text = site.settings.lock().expect("no panic").clone();
    *stage.settings.lock().expect("no panic") = text;
    let word = |part: OsString| part.into_string().expect("text");
    let env = environment(&site.world.root, &[]);
    let env = env.into_iter().map(|(name, value)| match word(name) {
        path if path == "PATH" => {
            let bin = site.world.path("bin").display().to_string();
            (path, format!("{bin}:{}", word(value)))
        }
        name => (name, word(value)),
    });
    let data = site.world.path("works");
    let runner = with_login(&data, env.collect());
    let folders = Arc::new(site.next());
    stage.begin_with_live(Live::new(folders, Arc::new(runner), &data));

    let mut yes = stage.seen().await;
    yes.instructions = "Build it with care.".into();
    let branch = yes.branch.clone();
    let session = match stage.begin_with(yes).await {
        AgentAnswer::Started(session) => session,
        other => panic!("{other:?}"),
    };
    let mut looker = Looker::of(stage.engine.terminals().clone(), session);
    let opened = looker.terminals.open(session, looker.client.clone(), SIZE);
    opened.expect("it runs");
    looker.until("May I?").await;
    looker.enter("Yes").await;
    let over = stage.until_put_away(session).await;

    assert_eq!(over.state, SessionState::Finished, "{over:?}");
    let on_branch = format!("Its commits are on the branch {branch}.");
    assert!(over.notes.contains(&on_branch), "{:?}", over.notes);
    let folder = site.folder_of(&branch).await;
    let git = |words: &[&str]| site.world.git_in(&folder, words);
    assert_eq!(git(&["show", "HEAD:answer.txt"]), "Yes");
    assert_eq!(git(&["branch", "--show-current"]), branch);
    assert_eq!(git(&["status", "--porcelain"]), "?? half.txt");
    assert!(
        !site.world.has_branch("remote", &branch),
        "nothing is pushed"
    );
    // Neither a copy of the login nor a temporary folder is left.
    let is_empty = |path: &str| {
        let mut all = std::fs::read_dir(data.join(path)).expect("a folder");
        all.next().is_none()
    };
    assert!(is_empty("agent-homes/claude/steps"));
    assert!(is_empty("agent-temp"));
}

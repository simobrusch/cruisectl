//! How `OpenCode` is started for a step.

use std::ffi::OsString;
use std::path::Path;

use serde_json::{Value, json};

use super::home::{CONVERSATION, KEY};
use super::{OpenCode, Service};
use crate::agent::live::open_code::ALONE;
use crate::agent::program::Call;
use crate::agent::task::task;
use crate::agent::{Rights, StepJob};
use crate::ai;

/// An agent of ours, so that none of the user or a repo is used. If it is missing, that
/// is an error.
const AGENT: &str = "cruisectl";
const SYSTEM: &str = "You are a coding agent that works on its own, in a sandbox. Do what the \
    instructions say, with the tools that you have.";
/// Only for a step without a form. With one, the answer has to be all that it says last.
const SAY_WHAT: &str = " Then say in a few words what you did.";
/// It waits for all that still runs before it ends, and has no setting against that.
const LEAVE_NOTHING: &str = " Before you finish, end every program that you have left running.";

/// The tools that exist in a step, by the names that it gives them.
pub(super) fn tools(rights: Rights) -> &'static [&'static str] {
    match rights {
        Rights::Read => &["read", "glob", "grep"],
        // Which of `edit`, `write` and `patch` there are depends on the model.
        Rights::Write => &["read", "glob", "grep", "edit", "write", "patch", "shell"],
    }
}

pub(super) fn command(program: &OpenCode, job: &StepJob, home: &Path) -> Call {
    let arguments = vec![
        "run".into(),
        // Otherwise a server that already runs is used, with its settings and login.
        "--standalone".into(),
        "--format=json".into(),
        // Without one, a model would get the text to find a title.
        format!("--title={AGENT}"),
        format!("--agent={AGENT}"),
        // In one argument, so that no name can become an option.
        format!("--model={}", program.model),
        // Goes on with it, or begins it under this ID.
        format!("--session={}", session_of(job)),
    ];
    Call {
        program: ai::Program::OpenCode.command(),
        arguments,
        environment: environment(program, home),
        input: task(job, form(job).as_deref()),
        hosts: program.service.hosts,
    }
}

/// The conversation, by the name that it has there.
pub(super) fn session_of(job: &StepJob) -> String {
    format!("ses_{}", job.conversation.id.simple())
}

/// It has no option for the form of an answer.
fn form(job: &StepJob) -> Option<String> {
    let shape = job.shape.as_ref()?;
    Some(format!(
        "# Answer\n\nYour last message has to be one JSON object that fits this JSON Schema, and \
         nothing else:\n{shape}"
    ))
}

/// The same for each start in this home. The key isn't in it, only its place.
pub(super) fn environment(program: &OpenCode, home: &Path) -> Vec<(&'static str, OsString)> {
    let folder = |name: &str| home.join(name).into_os_string();
    let mut environment = vec![
        // It looks for its settings in `opencode` in there, which stays empty.
        ("XDG_CONFIG_HOME", home.into()),
        ("XDG_DATA_HOME", folder("data")),
        ("XDG_STATE_HOME", folder("state")),
        ("XDG_CACHE_HOME", folder("cache")),
        // Has the conversations. All else in the home is gone after the step.
        (
            "OPENCODE_DB",
            home.join(CONVERSATION).join("opencode.db").into(),
        ),
        (
            "OPENCODE_CONFIG_CONTENT",
            settings(program, home).to_string().into(),
        ),
    ];
    environment.extend(ALONE.map(|name| (name, "1".into())));
    environment
}

/// These win over all others but those of a company on this computer.
fn settings(program: &OpenCode, home: &Path) -> Value {
    let Service { name: provider, .. } = program.service;
    let rule = |action, resource: &str, effect| json!({ "action": action, "resource": resource, "effect": effect });
    let leave_nothing = match program.rights {
        Rights::Read => "",
        Rights::Write => LEAVE_NOTHING,
    };
    let say_what = match program.shape {
        Some(_) => "",
        None => SAY_WHAT,
    };
    json!({
        "share": "disabled",
        "default_agent": AGENT,
        "update": "disable",
        "snapshots": false,
        "automations": false,
        "formatter": false,
        "lsp": false,
        // A summary that is written ahead costs money also if nobody needs it. The first
        // one is for newer versions, the other for 2.2.6.
        "compaction": { "background": false },
        "experimental": { "background_compaction": false },
        "model": program.model,
        "policies": [
            rule("provider.use", "*", "deny"),
            rule("provider.use", provider, "allow"),
            rule("mcp.use", "*", "deny"),
            rule("plugin.use", "*", "deny"),
            rule("skill.use", "*", "deny"),
            rule("websearch.use", "*", "deny"),
        ],
        "providers": { provider: { "settings": {
            "apiKey": format!("{{file:{}}}", home.join(KEY).display()),
        }}},
        "agents": { AGENT: {
            "mode": "primary",
            "system": format!("{SYSTEM}{leave_nothing}{say_what}"),
            // On the last one it would only sum up, as if it was done. We count ourselves
            // and end it there.
            "steps": program.most_turns.saturating_add(1),
            "permissions": permissions(program.rights, home),
        }},
    })
}

/// The last rule that fits counts, and those of `OpenCode` come before these. Nobody can
/// answer a question, so nothing is asked.
fn permissions(rights: Rights, home: &Path) -> Vec<Value> {
    let rule = |action, resource: &str, effect| json!({ "action": action, "resource": resource, "effect": effect });
    let mut rules = vec![rule("*", "*", "deny")];
    let allowed: &[_] = match rights {
        Rights::Read => &["read", "glob", "grep"],
        // `edit` is also the right for `write` and `patch`. A command can read all that the
        // sandbox shows, so it would help nobody to refuse other folders.
        Rights::Write => &[
            "read",
            "glob",
            "grep",
            "edit",
            "shell",
            "external_directory",
        ],
    };
    rules.extend(allowed.iter().map(|action| rule(*action, "*", "allow")));
    // The whole of what a tool gave, if it was too long for the model.
    let long = home.join("data/opencode/tool-output/*");
    rules.push(rule(
        "external_directory",
        &long.display().to_string(),
        "allow",
    ));
    // So that it can't get into a result by accident. A command can still read it.
    let key = home.join(KEY).display().to_string();
    rules.extend(["read", "edit"].map(|action| rule(action, &key, "deny")));
    rules
}

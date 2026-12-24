//! The lines that Claude Code writes, one event as JSON in each. New kinds of
//! events come with new versions, so those that we don't know are skipped.

use jiff::{SignedDuration, Timestamp};
use serde_json::Value;

use super::command::tools;
use super::fault::{Fault, Limit, is_known};
use super::result::Outcome;
use super::{Claude, NAME, Rest};
use crate::agent::lines::MOST_LINE;
use crate::agent::words::{identifier, name};
use crate::agent::{Rights, Sign};
use crate::ai::Version;

/// The tool with which it gives an answer in the form that we asked for.
const ANSWER_TOOL: &str = "StructuredOutput";
/// These are there without being asked for, and change nothing.
const OWN_TOOLS: [&str; 2] = [ANSWER_TOOL, "EndConversation"];
/// In bytes.
const MOST_VERSION: usize = 12;
const MOST_NAME: usize = 40;
const MOST_WAIT: SignedDuration = SignedDuration::from_hours(8 * 24);

pub(super) fn read(claude: &mut Claude, line: &[u8]) -> Vec<Sign> {
    if line.trim_ascii().is_empty() {
        return Vec::new();
    }
    // The start of a longer line could look like a whole one.
    let event = (line.len() <= MOST_LINE).then(|| serde_json::from_slice(line).ok());
    let Some(event @ Value::Object(_)) = event.flatten() else {
        claude.rest = Rest::Unreadable;
        return vec![Sign::Alive];
    };
    take(claude, &event)
}

fn take(claude: &mut Claude, event: &Value) -> Vec<Sign> {
    let text = |field: &str| event[field].as_str().unwrap_or_default();
    claude.has_gone_on |= matches!(
        (text("type"), text("subtype")),
        ("system", "init") | ("assistant" | "user", _)
    );
    match (text("type"), text("subtype")) {
        ("system", "init") => {
            claude.counts_on = counts_on(&event["claude_code_version"]);
            return vec![begin(claude, event)];
        }
        ("system", "api_retry") => {
            let at = retry_time(event, (claude.now)());
            return vec![Sign::Retry { at }];
        }
        ("system", "permission_denied") => claude.refused.add_name(&event["tool_name"]),
        ("rate_limit_event", _) => return vec![limit(claude, &event["rate_limit_info"])],
        ("assistant", _) => {
            claude.rest = claude.rest.max(Rest::Work);
            let signs = said(claude, &event["message"]["content"]);
            let text = texts(&signs);
            let is_answer = event["error"].is_null() && !is_known(&text);
            claude.fault = event["error"].as_str().map(|kind| Fault {
                kind: name(kind),
                text,
            });
            if is_answer {
                claude.has_answered = true;
                // So the limit is over.
                claude.limit = None;
            }
            return signs;
        }
        ("user", _) => claude.rest = claude.rest.max(Rest::Work),
        ("result", _) => {
            claude.refused.add_calls(&event["permission_denials"]);
            let outcome = Outcome::read(event, claude.fault.take());
            let tokens = claude.tokens.into_iter().chain(outcome.tokens);
            claude.tokens = tokens.reduce(u64::saturating_add);
            claude.outcome = Some(outcome);
            claude.rest = Rest::Nothing;
        }
        _ => {}
    }
    vec![Sign::Alive]
}

/// Whether the total of this version has what earlier runs of the conversation
/// cost.
fn counts_on(version: &Value) -> bool {
    let version = Version::find(version.as_str().unwrap_or_default());
    version.is_some_and(|version| version >= Version(2, 1, 277))
}

/// Checks that it runs as we asked for.
fn begin(claude: &mut Claude, event: &Value) -> Sign {
    match strange(claude.rights, event) {
        None => {
            claude.has_begun = true;
            Sign::Alive
        }
        Some(why) => {
            let sign = Sign::Strange(advice(&why));
            claude.strange.get_or_insert(why);
            sign
        }
    }
}

/// What is wrong with the start, short enough for a question to the user.
fn strange(rights: Rights, event: &Value) -> Option<String> {
    let is_known = |tool: &Value| {
        let known = tools(rights).iter().chain(&OWN_TOOLS);
        known.into_iter().any(|known| tool == known)
    };
    let never = |_: &Value| false;
    let mode = &event["permissionMode"];
    let problem = unexpected("MCP server", &event["mcp_servers"], never)
        .or_else(|| unexpected("plugin", &event["plugins"], never))
        .or_else(|| unexpected("tool", &event["tools"], is_known))
        .or_else(|| {
            let is_right = mode == "dontAsk";
            (!is_right).then(|| format!("started with the rights \"{}\"", named(mode, MOST_NAME)))
        })?;
    let version = named(&event["claude_code_version"], MOST_VERSION);
    Some(format!("{NAME} {version} {problem}"))
}

/// The same with what the user can do. A question of the work has no room for
/// that.
pub(super) fn advice(why: &str) -> String {
    format!(
        "{why}, and cruisectl doesn't allow that in this step. Update cruisectl. If that doesn't \
         help, ask whoever manages {NAME} on this computer."
    )
}

/// What is wrong with this list if it has something that we don't know.
fn unexpected(kind: &str, list: &Value, is_known: impl Fn(&Value) -> bool) -> Option<String> {
    let Some(list) = list.as_array() else {
        return Some(format!("didn't say with which {kind}s it started"));
    };
    let other = list.iter().find(|one| !is_known(one))?;
    let text = if other.is_object() {
        &other["name"]
    } else {
        other
    };
    Some(format!(
        "started with the {kind} \"{}\"",
        named(text, MOST_NAME)
    ))
}

/// A name that a repo may have chosen, so it can't become a sentence.
fn named(value: &Value, most: usize) -> String {
    let name = identifier(value.as_str().unwrap_or_default(), most);
    if name.is_empty() { "?".into() } else { name }
}

/// What the agent says in these signs.
fn texts(signs: &[Sign]) -> String {
    let texts = signs.iter().filter_map(|sign| match sign {
        Sign::Words(text) => Some(text.as_str()),
        _ => None,
    });
    texts.collect::<Vec<_>>().join("\n")
}

/// When it tries again. A limit names a moment, other faults a delay.
fn retry_time(event: &Value, now: Timestamp) -> Option<Timestamp> {
    let limit = moment(&event["usage_limit"]["resets_at"], now);
    limit.or_else(|| {
        let delay = event["retry_delay_ms"].as_u64()?;
        let delay = SignedDuration::from_millis(delay.try_into().ok()?);
        now.checked_add(delay).ok().filter(|at| is_soon(*at, now))
    })
}

/// In whole seconds since 1970. One that can't be the end of a limit is unknown.
fn moment(value: &Value, now: Timestamp) -> Option<Timestamp> {
    let moment = Timestamp::from_second(value.as_i64()?).ok();
    moment.filter(|at| is_soon(*at, now))
}

/// No limit lasts longer than a week. An agent can write lines like those of its
/// program, and that may not stop a work for years.
fn is_soon(at: Timestamp, now: Timestamp) -> bool {
    at.duration_since(now) <= MOST_WAIT
}

fn limit(claude: &mut Claude, info: &Value) -> Sign {
    match info["status"].as_str() {
        Some("rejected") => {
            // Without credits, no time ends it: somebody has to buy some.
            let is_paid = info["errorCode"] != "credits_required";
            let until = moment(&info["resetsAt"], (claude.now)()).filter(|_| is_paid);
            claude.limit = Some(Limit { until });
            return Sign::Limit { until };
        }
        Some("allowed" | "allowed_warning") => claude.limit = None,
        _ => {}
    }
    Sign::Alive
}

/// The words and tools in a message of the agent.
fn said(claude: &mut Claude, content: &Value) -> Vec<Sign> {
    let parts = content.as_array().map(Vec::as_slice).unwrap_or_default();
    let mut signs = Vec::new();
    for part in parts {
        let field = |field: &str| part[field].as_str().unwrap_or_default();
        match field("type") {
            "text" => {
                let shown = claude.words.add(field("text"));
                signs.extend((!shown.is_empty()).then_some(Sign::Words(shown)));
            }
            "tool_use" if field("name") != ANSWER_TOOL => {
                signs.push(Sign::Tool(name(field("name"))));
            }
            _ => {}
        }
    }
    if signs.is_empty() {
        signs.push(Sign::Alive);
    }
    signs
}

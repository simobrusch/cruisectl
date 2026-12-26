//! Starting an agent for a story: the form, and what follows.

use crossterm::event::KeyCode;
use cruisectl::domain::{
    AgentAnswer, AgentKind, AgentOffer, AgentRepo, AgentRequest, AgentStart, Alone, Reviewer,
};
use cruisectl::domain::{Session, SessionState, Snapshot, StoryKey};
use cruisectl::protocol::{ActionOutcome, ToEngine, ToUi};
use cruisectl::ui::app::Effect;
use cruisectl::ui::editor::Edited;
use insta::assert_snapshot;
use uuid::Uuid;

use super::support::*;

pub const SESSION: Uuid = Uuid::from_u128(77);

pub fn agent(id: &str, name: &str, why_not: Option<&str>) -> AgentKind {
    AgentKind {
        id: id.into(),
        name: name.into(),
        model: None,
        why_not: why_not.map(Into::into),
        by_itself: why_not.map_or_else(|| Ok(alone(None)), |why| Err(why.into())),
    }
}

/// It works by itself with this model, and another one reviews that.
pub fn alone(model: Option<&str>) -> Alone {
    Alone {
        model: model.map(Into::into),
        reviewer: Reviewer {
            id: "opencode".into(),
            name: "OpenCode".into(),
            model: Some("openai/gpt-5".into()),
        },
    }
}

/// Two repos, of which the second one has two agents.
pub fn offer(story: &str) -> AgentOffer {
    let branch = format!("feat/{story}-cache-customer-lookup");
    let claude = agent("claude", "Claude Code", None);
    let copilot = agent("copilot", "GitHub Copilot CLI", Some("It can't start yet."));
    let with_model = AgentKind {
        model: Some("opus".into()),
        ..claude.clone()
    };
    let lines = (1..=30).map(|line| format!("Line {line} of the story"));
    AgentOffer {
        story: StoryKey(story.into()),
        title: "Cache customer lookup".into(),
        repos: vec![
            AgentRepo {
                name: "shop/billing-api".into(),
                branch: Ok(branch.clone()),
                agents: vec![claude],
                has_tests: true,
            },
            AgentRepo {
                name: "shop/web-shop".into(),
                branch: Ok(branch),
                agents: vec![with_model, copilot],
                has_tests: false,
            },
        ],
        instructions: "Work on the story.\nDon't push.".into(),
        task: lines.collect::<Vec<_>>().join("\n"),
        by_itself: None,
    }
}

/// Of the demo, in "To Do".
pub const STORY: &str = "PAY-155";

/// The only question to the engine, with its number.
#[track_caller]
pub fn asked(effects: &[Effect]) -> (u64, AgentRequest) {
    match effects {
        [Effect::Send(ToEngine::Agent { ask, request, .. })] => (*ask, (**request).clone()),
        other => panic!("one question, not {other:?}"),
    }
}

pub fn answer(ui: &mut Ui, ask: u64, answer: AgentAnswer) {
    let answer = Box::new(answer);
    ui.app.on_message(ToUi::Agent { ask, answer });
}

/// The cursor is on the story.
pub fn on_story() -> Ui {
    on_story_of(snapshot())
}

pub fn on_story_of(snapshot: Snapshot) -> Ui {
    let mut ui = Ui::showing(snapshot);
    ui.command(":board");
    ui.click(STORY);
    ui
}

pub fn with_form(offer: AgentOffer) -> Ui {
    let mut ui = on_story();
    let (ask, request) = asked(&ui.keys("s"));
    assert_eq!(request, AgentRequest::Look(StoryKey(STORY.into())));
    answer(&mut ui, ask, AgentAnswer::Offer(Box::new(offer)));
    ui
}

pub fn form() -> Ui {
    with_form(offer(STORY))
}

#[track_caller]
pub fn starts(effects: &[Effect]) -> (u64, AgentStart) {
    match asked(effects) {
        (ask, AgentRequest::Start(start)) => (ask, *start),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_user_sees_all_that_the_agent_is_told_before_it_starts() {
    for size in [(80, 24), (160, 45)] {
        let mut ui = form();
        ui.size = size;
        let name = format!("starting_{}x{}", size.0, size.1);
        assert_snapshot!(name, ui.text());
    }
}

#[test]
fn an_agent_can_also_start_from_the_open_story() {
    let mut ui = on_story();
    ui.size = (160, 45);
    ui.key(ENTER);
    assert!(ui.shows("Every invoice line"), "{}", ui.text());
    let (_, request) = asked(&ui.click("Start an agent"));
    assert_eq!(request, AgentRequest::Look(StoryKey(STORY.into())));
}

#[test]
fn an_agent_starts_as_the_user_has_chosen_and_written() {
    let mut ui = form();
    ui.key(TAB);
    ui.key(TAB);
    ui.keys(" Plan first.");
    let (_, start) = starts(&ui.ctrl('s'));
    let seen = offer(STORY);
    let wanted = AgentStart {
        story: seen.story,
        repo: "shop/billing-api".into(),
        agent: "claude".into(),
        model: None,
        branch: seen.repos[0].branch.clone().expect("a branch"),
        instructions: "Work on the story.\nDon't push. Plan first.".into(),
        task: seen.task,
    };
    assert_eq!(start, wanted);
    assert!(ui.shows("Starting."), "{}", ui.text());
    assert!(ui.ctrl('s').is_empty(), "it starts only once");
}

#[test]
fn another_repo_and_another_agent_can_be_chosen_with_keys_and_the_mouse() {
    let mut ui = form();
    ui.key(KeyCode::Right);
    assert!(ui.shows("shop/web-shop (2 of 2)"), "{}", ui.text());
    assert!(
        ui.shows("Claude Code, model opus (1 of 2)"),
        "{}",
        ui.text()
    );
    let (_, start) = starts(&ui.ctrl('s'));
    assert_eq!(start.repo, "shop/web-shop");
    assert_eq!(start.model.as_deref(), Some("opus"));

    let mut ui = form();
    ui.click("shop/billing-api");
    assert!(ui.shows("shop/web-shop (2 of 2)"), "{}", ui.text());
    ui.click("Claude Code, model");
    assert!(ui.shows("GitHub Copilot CLI (2 of 2)"), "{}", ui.text());
    assert!(ui.shows("It can't start yet."), "{}", ui.text());
    assert!(!ui.shows("Ctrl+s"), "{}", ui.text());
    assert!(ui.ctrl('s').is_empty());
}

#[test]
fn the_whole_story_can_be_read() {
    let mut ui = form();
    assert!(ui.shows("Line 1 of the story"));
    assert!(!ui.shows("Line 30 of the story"));
    ui.click("Line 1 of the story");
    ui.key(KeyCode::End);
    assert!(ui.shows("Line 30 of the story"), "{}", ui.text());
    assert!(ui.shows("to 30 of 30"), "{}", ui.text());
    ui.keys("x");
    assert!(ui.shows("Line 30 of the story"), "it can't be changed");
}

/// What isn't visible is sent too.
#[test]
fn long_instructions_say_that_there_is_more() {
    let mut long = offer(STORY);
    let lines = (1..=9).map(|line| format!("Order {line}"));
    long.instructions = lines.collect::<Vec<_>>().join("\n");
    let mut ui = with_form(long);
    // The cursor is at the end, where most users add something.
    assert!(ui.shows("Order 9") && !ui.shows("Order 1"), "{}", ui.text());
    assert!(ui.shows("You tell the agent (rows 5 to 9 of 9):"));
    ui.click("Order 5");
    for _ in 0..4 {
        ui.key(KeyCode::Up);
    }
    assert!(ui.shows("Order 1"), "{}", ui.text());
    assert!(ui.shows("You tell the agent (rows 1 to "), "{}", ui.text());
}

#[test]
fn the_text_can_be_written_in_the_users_editor() {
    let mut ui = form();
    let text = "Work on the story.\nDon't push.";
    assert_eq!(ui.ctrl('e'), [Effect::EditText(text.into())]);
    ui.app.on_edited_text(Edited {
        text: Some("Only read it.".into()),
        ..Edited::default()
    });
    let (_, start) = starts(&ui.ctrl('s'));
    assert_eq!(start.instructions, "Only read it.");
}

/// The user sees it on the form, and can undo it as every move.
#[test]
fn the_story_moves_to_where_the_work_is_once_the_agent_has_started() {
    let mut ui = form();
    assert!(ui.shows("goes from To Do to In Progress"), "{}", ui.text());
    let (ask, _) = starts(&ui.ctrl('s'));
    assert!(ui.app.on_tick(now()).iter().all(|x| !is_act(x)));

    answer(&mut ui, ask, AgentAnswer::Started(SESSION));

    let acts: Vec<_> = ui.app.on_tick(now()).into_iter().filter(is_act).collect();
    let to = status("In Progress").id;
    let moved = cruisectl::domain::Action::move_story(StoryKey(STORY.into()), to);
    assert_eq!(acts, [act(1, moved, false)]);
    assert!(!ui.shows("You tell the agent"), "{}", ui.text());
    assert!(
        ui.app.on_tick(now()).iter().all(|x| !is_act(x)),
        "only once"
    );
}

#[test]
fn the_story_stays_if_the_user_wants_that() {
    let mut ui = form();
    ui.click("goes from To Do to In Progress");
    assert!(ui.shows("stays in To Do"), "{}", ui.text());
    let (ask, _) = starts(&ui.ctrl('s'));
    answer(&mut ui, ask, AgentAnswer::Started(SESSION));
    assert!(ui.app.on_tick(now()).iter().all(|x| !is_act(x)));
}

pub fn is_act(effect: &Effect) -> bool {
    matches!(effect, Effect::Send(ToEngine::Act { .. }))
}

const UNDO: &str = "PAY-155 to In Progress";

/// Moves the card to "In Progress", after which the engine has this data.
pub fn after_a_move(change: impl FnOnce(&mut Snapshot)) -> Ui {
    after_a_move_with(change, None)
}

fn after_a_move_with(change: impl FnOnce(&mut Snapshot), undo: Option<&str>) -> Ui {
    after_a_move_told_as(&format!("Moved {STORY} to In Progress."), change, undo)
}

fn after_a_move_told_as(done: &str, change: impl FnOnce(&mut Snapshot), undo: Option<&str>) -> Ui {
    let mut data = real_snapshot();
    let story = data.stories.iter_mut().find(|story| story.key.0 == STORY);
    story.expect("a story").status = status("In Progress");
    change(&mut data);
    let mut ui = on_story_of(real_snapshot());
    let effects = ui.keys("L");
    let [Effect::Send(ToEngine::Act { id, .. })] = effects[..] else {
        panic!("{effects:?}");
    };
    ui.app.on_message(ToUi::Snapshot(Box::new(data)));
    if let Some(undo) = undo {
        ui.app.on_message(can_undo(id, undo));
    }
    let done = ActionOutcome::Done(done.to_string());
    ui.app.on_message(outcome(id, done));
    ui
}

/// Whether the message offers an agent.
pub fn offers_agent(ui: &Ui) -> bool {
    let text = ui.text();
    let message = text.lines().last().expect("a row");
    assert!(message.contains("In Progress"), "{text}");
    message.contains("s Start an agent")
}

#[test]
fn a_move_to_in_progress_offers_an_agent_and_starts_none() {
    let mut ui = after_a_move(|_| {});
    assert!(offers_agent(&ui), "{}", ui.text());
    let sent = ui.app.on_tick(now());
    let agents = |x: &Effect| matches!(x, Effect::Send(ToEngine::Agent { .. }));
    assert!(!sent.iter().any(agents), "{sent:?}");
    let (_, request) = asked(&ui.keys("s"));
    assert_eq!(request, AgentRequest::Look(StoryKey(STORY.into())));
}

#[test]
fn beside_the_offer_to_undo_an_agent_can_be_started_with_a_click() {
    for columns in [80, 100, 160] {
        let mut ui = after_a_move_with(|_| {}, Some(UNDO));
        ui.size = (columns, 24);
        let text = ui.text();
        let message = text.lines().last().expect("a row");
        for part in ["Moved PAY-155 to In Progress.", "u Undo: PAY-155 to In Pro"] {
            assert!(message.contains(part), "{message}");
        }
        assert!(offers_agent(&ui), "{message}");
        let at = message.find("Start an agent").expect("just seen");
        let column = message[..at].chars().count();
        let sent = ui.mouse(LEFT, (u16::try_from(column).expect("small"), 23));
        let (_, request) = asked(&sent);
        assert_eq!(request, AgentRequest::Look(StoryKey(STORY.into())));
    }
}

/// The key and a click would be about the story under the cursor.
#[test]
fn an_agent_is_offered_only_as_long_as_the_key_means_that_story() {
    let mut ui = after_a_move_with(|_| {}, Some(UNDO));
    assert!(offers_agent(&ui), "{}", ui.text());
    let mut data = snapshot();
    data.stories.retain(|story| story.key.0 != STORY);
    ui.app.on_message(ToUi::Snapshot(Box::new(data)));
    assert!(!offers_agent(&ui), "{}", ui.text());
}

#[test]
fn a_long_change_that_can_be_undone_leaves_room_for_the_message_and_the_offer() {
    let mut ui = after_a_move_with(|_| {}, Some(&"PAY-155 to In Progress ".repeat(9)));
    ui.size = (100, 24);
    assert!(offers_agent(&ui), "{}", ui.text());
    assert!(ui.shows("Moved PAY-155 to In Progress."), "{}", ui.text());
}

/// Also if it would fit into the row alone.
#[test]
fn a_message_of_any_length_is_whole_beside_both_offers() {
    let words = "Moved PAY-155 to In Progress. Jira also set 3 fields that this step asks for, \
                 and the team of the story is told about it by email.";
    let words: Vec<&str> = words.split(' ').collect();
    let long = "PAY-155 to In Progress ".repeat(9);
    for (columns, undo) in [(80, UNDO), (100, UNDO), (80, &long), (100, &long)] {
        for count in 5..=words.len() {
            let done = words[..count].join(" ");
            let mut ui = after_a_move_told_as(&done, |_| {}, Some(undo));
            ui.size = (columns, 24);
            let text = ui.text();
            let squeezed = text.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(squeezed.contains(&done), "{text}");
            let last = text.lines().last().expect("a row").to_string();
            let click = |ui: &mut Ui, label: &str| {
                let at = last.find(label).unwrap_or_else(|| panic!("{text}"));
                let column = last[..at].chars().count();
                ui.mouse(LEFT, (u16::try_from(column).expect("small"), 23))
            };
            let (_, request) = asked(&click(&mut ui, "Start an agent"));
            assert_eq!(request, AgentRequest::Look(StoryKey(STORY.into())));

            let mut ui = after_a_move_told_as(&done, |_| {}, Some(undo));
            ui.size = (columns, 24);
            let sent = click(&mut ui, "Undo: PAY-155 to In Pro");
            let is_undo = matches!(sent[..], [Effect::Send(ToEngine::Act { .. })]);
            assert!(is_undo, "{sent:?}");
            if done.len() > usize::from(columns) {
                assert!(last.contains("Undo: PAY-155 to In Progress"), "{last}");
                let is_cut = last.trim_end().ends_with('…');
                assert_eq!(is_cut, undo == long, "{last}");
            }
        }
    }
}

#[test]
fn no_agent_is_offered_where_none_makes_sense() {
    let ui = after_a_move(|s| s.repos.clear());
    assert!(!offers_agent(&ui), "{}", ui.text());
    let mut session = real_snapshot().sessions[0].clone();
    session.story = StoryKey(STORY.into());
    session.state = SessionState::Working;
    let ui = after_a_move(|s| s.sessions.push(session.clone()));
    assert!(!offers_agent(&ui), "{}", ui.text());
    session.state = SessionState::Finished;
    let ui = after_a_move(|s| s.sessions.push(session));
    assert!(offers_agent(&ui), "{}", ui.text());
    // Somebody has moved it on.
    let ui = after_a_move(|s| {
        let story = s.stories.iter_mut().find(|story| story.key.0 == STORY);
        story.expect("a story").status = status("Done");
    });
    assert!(!offers_agent(&ui), "{}", ui.text());
}

/// `s` would then be about another story.
#[test]
fn no_agent_is_offered_for_a_story_that_the_user_has_left() {
    let mut ui = on_story_of(real_snapshot());
    let effects = ui.keys("L");
    let [Effect::Send(ToEngine::Act { id, .. })] = effects[..] else {
        panic!("{effects:?}");
    };
    let mut data = real_snapshot();
    let story = data.stories.iter_mut().find(|story| story.key.0 == STORY);
    story.expect("a story").status = status("In Progress");
    ui.app.on_message(ToUi::Snapshot(Box::new(data)));
    ui.command(":log");
    let done = ActionOutcome::Done(format!("{STORY} is in In Progress."));
    ui.app.on_message(outcome(id, done));
    assert!(ui.shows("is in In Progress."), "{}", ui.text());
    assert!(!offers_agent(&ui), "{}", ui.text());
}

/// Keys that were meant for the form never get to the agent.
#[test]
fn the_agent_is_shown_and_gets_only_what_the_user_types_there() {
    let mut ui = form();
    let (ask, _) = starts(&ui.ctrl('s'));
    let mut data = snapshot();
    let session = Session {
        id: SESSION,
        story: StoryKey(STORY.into()),
        state: SessionState::Working,
        ..data.sessions[0].clone()
    };
    data.sessions.push(session);
    ui.app.on_message(ToUi::Snapshot(Box::new(data)));

    answer(&mut ui, ask, AgentAnswer::Started(SESSION));

    assert!(ui.shows("NAVIGATION"), "{}", ui.text());
    let to_agent = |x: &Effect| matches!(x, Effect::Send(ToEngine::Input { .. }));
    assert!(!ui.keys("x").iter().any(to_agent));
}

/// Nobody works on it before it is in the sprint.
#[test]
fn a_story_of_the_backlog_stays_there() {
    let mut ui = Ui::showing(snapshot());
    ui.command(":backlog");
    ui.click("PAY-160");
    let (ask, _) = asked(&ui.keys("s"));
    answer(&mut ui, ask, AgentAnswer::Offer(Box::new(offer("PAY-160"))));
    assert!(ui.shows("Start an agent for PAY-160"), "{}", ui.text());
    assert!(!ui.shows("goes from"), "{}", ui.text());
}

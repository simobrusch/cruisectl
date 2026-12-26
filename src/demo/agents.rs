//! The programs that play the agents of the demo. They are small shell scripts:
//! a demo never starts a real agent.

use std::path::Path;

use crate::domain::{Session, SessionState};
use crate::ports::DemoAgent;
use crate::pty::{Launch, Limits, Size};

/// Shows what the agent has done so far, says that it works, and repeats what the
/// user types. Now and then it goes on, or it would count as stalled.
const PLAY: &str = r#"
printf '\033]7501;state=working\033\\'
printf '%s' "$1"
(while sleep 240; do echo '● Run   cargo test'; done) &
while read -r line; do echo "You said: $line"; done
"#;

const INTRO: &str = "This is the demo: no AI program runs here, and nothing was sent.";

/// One for each session that is at work.
pub fn agents(sessions: &[Session], folder: &Path) -> Vec<DemoAgent> {
    let at_work = |session: &&Session| session.state == SessionState::Working;
    let agent = |session: &Session| DemoAgent {
        session: session.clone(),
        launch: play(&session.output, folder),
    };
    sessions.iter().filter(at_work).map(agent).collect()
}

/// One that the user has just started and told this.
pub fn started(instructions: &str, folder: &Path) -> Launch {
    let text = format!("{INTRO}\n\n> {instructions}\n\n");
    play(&text, folder)
}

fn play(output: &str, folder: &Path) -> Launch {
    Launch {
        program: "/bin/sh".into(),
        args: ["-c", PLAY, "agent", output].map(Into::into).into(),
        folder: folder.into(),
        env: vec![("PATH".into(), "/usr/bin:/bin".into())],
        // The engine knows better.
        size: Size {
            rows: 24,
            columns: 80,
        },
        // It is no real agent, so it needs no sandbox.
        limits: Limits::CleanUpOnly {
            in_work_folder: false,
        },
    }
}

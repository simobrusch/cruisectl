//! With a made-up program in a real sandbox and a real terminal.

use super::*;
use crate::pty::tests::fake::{Fake, finish, has_sandbox, script};
use crate::pty::{self, Launch, Limits};

/// The program is made up: it writes what it got, and then its task.
#[tokio::test]
async fn an_agent_in_the_sandbox_finds_its_task_and_its_variables() {
    if !has_sandbox() {
        return;
    }
    for (program, version, home) in [
        (Program::Claude, CLAUDE, "CLAUDE_CONFIG_DIR"),
        (Program::Copilot, COPILOT, "COPILOT_HOME"),
        (Program::OpenCode, OPEN_CODE_1, "XDG_DATA_HOME"),
        (Program::OpenCode, OPEN_CODE_2, "XDG_DATA_HOME"),
    ] {
        let fake = Fake::new();
        let places = Places {
            folder: fake.folder.clone(),
            home: fake.login.clone(),
            temp: fake.temp.clone(),
        };
        let live = live_start(&job(program), &places, version);
        let live = live.unwrap_or_else(|error| panic!("{error}"));
        let task = live.task.as_ref().expect("a task");
        task.save().expect("should save");
        let bin = fake.root.join("bin");
        script(
            &bin.join(live.program),
            &format!(
                "#!/bin/sh\necho \"home: ${home}\"\necho \"options: $#\"\n\
                 for last; do :; done\nfile=${{last#*\\`}}\ncat \"${{file%%\\`*}}\"\n"
            ),
        );
        let mut limits = fake.agent();
        if let Limits::Agent { home, network, .. } = &mut limits {
            let variables = variables(&live).into_iter();
            let variables = variables.map(|(name, value)| (name.into(), value.into()));
            home.as_mut().expect("a home").variables = variables.collect();
            *network = live.network.clone();
        }
        let launch = Launch {
            program: live.program.into(),
            args: live.arguments.iter().map(Into::into).collect(),
            env: vec![
                ("PATH".into(), format!("{}:/usr/bin:/bin", bin.display())),
                ("HOME".into(), fake.home.display().to_string()),
            ],
            ..fake.launch("", limits)
        };

        let running = pty::start(launch).expect("should start");
        let (text, _) = finish(&running).await;

        let text = text.replace("\r\n", "\n");
        let folder = fake.login.display();
        assert!(text.contains(&format!("home: {folder}")), "{text}");
        let count = live.arguments.len();
        assert!(text.contains(&format!("options: {count}\n")), "{text}");
        assert!(text.contains(task.text.trim()), "{text}");
    }
}

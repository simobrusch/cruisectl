//! Which programs are there.

use std::time::Duration;

use super::*;

/// Takes the login away, and returns what the status should then say.
fn log_out(fake: &Fake) -> Login {
    match fake.kind {
        Kind::Claude => {
            fake.reply("auth-status", r#"{"loggedIn": false}"#);
            fake.reply("auth-status.code", "1");
            return Login::No;
        }
        Kind::Copilot => {}
        // A local model needs no login.
        Kind::OpenCode1 => fake.reply("auth-list", "└  0 credentials\n"),
        Kind::OpenCode2 => fake.reply("auth-list", "[]"),
    }
    Login::Unknown
}

fn version(kind: Kind) -> &'static str {
    match kind {
        Kind::Claude => "2.1.356",
        Kind::Copilot => "1.0.129",
        Kind::OpenCode1 => "1.19.6",
        Kind::OpenCode2 => "2.6.7",
    }
}

#[tokio::test]
async fn an_installed_program_shows_its_version_and_login() {
    for kind in Kind::ALL {
        let fake = Fake::new(kind);

        let status = crate::ai::status(&fake.host(), &fake.choice()).await;

        assert_eq!(status.version.as_deref(), Some(version(kind)));
        assert_eq!(status.problem, None);
        let login = match kind {
            Kind::Copilot => Login::Unknown,
            _ => Login::Yes,
        };
        assert_eq!(status.login, login, "{kind:?}");
        assert!(!fake.has("args-1"), "no prompt: {}", fake.get("questions"));
        assert_eq!(fake.folders(), 0);
    }
}

#[tokio::test]
async fn a_missing_login_shows() {
    for kind in Kind::ALL {
        let fake = Fake::new(kind);
        let login = log_out(&fake);

        let status = crate::ai::status(&fake.host(), &fake.choice()).await;

        assert_eq!(status.login, login, "{kind:?}");
        assert_eq!(status.problem, None);
    }
}

#[tokio::test]
async fn a_missing_program_shows() {
    for kind in Kind::ALL {
        let fake = Fake::new(kind);
        let mut host = fake.host();
        host.environment = Environment::default();

        let status = crate::ai::status(&host, &fake.choice()).await;

        assert_eq!(status.problem, Some(AiError::NotInstalled(kind.program())));
        assert_eq!((status.version, status.login), (None, Login::Unknown));
    }
}

#[tokio::test]
async fn a_program_that_hangs_does_not_hold_up_the_status() {
    for kind in Kind::ALL {
        let program = kind.program();
        let mut fake = Fake::new(kind);
        fake.set("slow-questions", "");
        fake.limits.status = Duration::from_millis(300);

        let status = crate::ai::status(&fake.host(), &fake.choice()).await;

        assert_eq!(status.problem, Some(AiError::TooSlow(program)));
        assert_eq!(status.login, Login::Unknown);
    }
}

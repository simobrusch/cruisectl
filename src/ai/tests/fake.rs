//! A folder with a fake program in it, and what the program wrote down.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rustix::process::{Pid, test_kill_process};
use serde_json::{Value, json};
use tempfile::TempDir;

use super::super::*;

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/ai/tests/fake.sh");
/// In the settings of an MCP server of the user.
pub const SERVER_TOKEN: &str = "Bearer server-token";
pub const PATIENCE: Duration = Duration::from_secs(20);

/// The programs, and versions of them that have to be treated differently.
#[derive(Clone, Copy, Debug)]
pub enum Kind {
    Claude,
    Copilot,
    OpenCode1,
    OpenCode2,
}

impl Kind {
    pub const ALL: [Self; 4] = [
        Self::Claude,
        Self::Copilot,
        Self::OpenCode1,
        Self::OpenCode2,
    ];

    pub fn program(self) -> Program {
        match self {
            Self::Claude => Program::Claude,
            Self::Copilot => Program::Copilot,
            Self::OpenCode1 | Self::OpenCode2 => Program::OpenCode,
        }
    }
}

pub struct Fake {
    pub kind: Kind,
    home: PathBuf,
    /// Removes the folder in the end.
    _folder: Option<TempDir>,
    variables: Vec<(String, String)>,
    pub limits: Limits,
}

impl Fake {
    /// A program that is installed, logged in, and gives a good answer.
    pub fn new(kind: Kind) -> Self {
        let folder = TempDir::new().expect("temp dir");
        let fake = Self::at(folder.path().to_path_buf(), Some(folder), kind);
        for name in ["bin", "runs", kind.program().command()] {
            fs::create_dir(fake.path(name)).expect("create");
        }
        // A copy could still be open for writing when another test starts it.
        let link = fake.path("bin").join(kind.program().command());
        symlink(SCRIPT, link).expect("link");
        fake.answers_questions();
        fake.set("output", &fake.says(&super::answer().to_string()));
        fake
    }

    /// One that another process has made.
    pub fn at(home: PathBuf, folder: Option<TempDir>, kind: Kind) -> Self {
        Self {
            kind,
            home,
            _folder: folder,
            variables: Vec::new(),
            limits: Limits {
                answer: PATIENCE,
                status: PATIENCE,
                interrupt: Duration::from_millis(200),
                terminate: Duration::from_millis(200),
            },
        }
    }

    fn answers_questions(&self) {
        match self.kind {
            Kind::Claude => {
                self.reply("--version", "2.1.356 (Claude Code)\n");
                self.reply("auth-status", r#"{"loggedIn": true}"#);
            }
            Kind::Copilot => {
                self.reply("--version", "GitHub Copilot CLI 1.0.129.\n");
                let server = json!({"enabled": true, "headers": {"Authorization": SERVER_TOKEN}});
                let list = json!({ "mcpServers": { "tracker": server } });
                self.reply("mcp-list", &list.to_string());
            }
            Kind::OpenCode1 => {
                self.reply("--version", "1.19.6\n");
                let server = json!({"type": "remote", "headers": {"Authorization": SERVER_TOKEN}});
                let settings = json!({ "mcp": { "tracker": server } });
                self.reply("debug-config", &settings.to_string());
                self.reply(
                    "auth-list",
                    "┌  Credentials ~/auth.json\n●  A oauth\n└  1 credentials\n",
                );
            }
            Kind::OpenCode2 => {
                self.reply("--version", "opencode v2.6.7\n");
                self.reply("auth-list", r#"[{"id": "a", "connections": [{}]}]"#);
            }
        }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.home.join(name)
    }

    pub fn set(&self, name: &str, text: &str) {
        fs::write(self.path(name), text).expect("write");
    }

    /// What it answers to a question about itself.
    pub fn reply(&self, words: &str, text: &str) {
        self.set(&format!("{}/{words}", self.kind.program().command()), text);
    }

    pub fn get(&self, name: &str) -> String {
        let file = self.path(name);
        fs::read_to_string(&file).unwrap_or_else(|error| panic!("{}: {error}", file.display()))
    }

    pub fn has(&self, name: &str) -> bool {
        self.path(name).exists()
    }

    pub fn set_variable(&mut self, name: &str, value: &str) {
        self.variables.push((name.into(), value.into()));
    }

    pub fn host(&self) -> Host {
        let path = format!("{}:/usr/bin:/bin", self.path("bin").display());
        let home = self.path("").display().to_string();
        let basics = [("PATH".to_string(), path), ("HOME".to_string(), home)];
        let all = self.variables.iter().cloned().chain(basics);
        Host {
            environment: all
                .map(|(name, value)| (name.into(), value.into()))
                .collect(),
            folder: self.path("runs"),
            limits: self.limits,
        }
    }

    pub fn choice(&self) -> Choice {
        let model = match self.kind {
            Kind::Claude | Kind::Copilot => None,
            Kind::OpenCode1 | Kind::OpenCode2 => Some("ollama/qwen3:8b".into()),
        };
        Choice {
            program: self.kind.program(),
            model,
            allowed: Program::ALL.to_vec(),
            services: Vec::new(),
            variables: Vec::new(),
        }
    }

    /// How the program writes several messages. Claude Code only has one.
    pub fn says_all(&self, texts: &[&str]) -> String {
        match self.kind {
            Kind::Claude => json!({
                "type": "result", "subtype": "success", "is_error": false, "result": texts.join("\n"),
            })
            .to_string(),
            _ => texts.iter().map(|text| self.says(text)).collect(),
        }
    }

    /// How the program writes this answer.
    pub fn says(&self, text: &str) -> String {
        match self.kind {
            Kind::Claude => {
                let mut result = json!({
                    "type": "result", "subtype": "success", "is_error": false, "result": text,
                });
                if let Ok(value) = serde_json::from_str::<Value>(text) {
                    result["structured_output"] = value;
                }
                result.to_string()
            }
            Kind::Copilot => lines(&[
                json!({"type": "assistant.message", "data": {"content": text}}),
                json!({"type": "assistant.message", "data": {"content": ""}}),
                json!({"type": "result", "exitCode": 0}),
            ]),
            Kind::OpenCode1 | Kind::OpenCode2 => lines(&[
                json!({"type": "step_start", "part": {}}),
                json!({"type": "text", "part": {"type": "text", "text": text}}),
                json!({"type": "step_finish", "part": {"reason": "stop"}}),
            ]),
        }
    }

    /// How it reports an error, perhaps with exit code 0.
    pub fn fails(&self, message: &str) -> String {
        match self.kind {
            Kind::Claude => json!({
                "type": "result", "subtype": "success", "is_error": true, "result": message,
            })
            .to_string(),
            Kind::Copilot => lines(&[
                json!({"type": "session.error", "data": {"message": message}}),
                json!({"type": "result", "exitCode": 1}),
            ]),
            Kind::OpenCode1 => {
                let error = json!({"name": "UnknownError", "data": {"message": message}});
                lines(&[json!({ "type": "error", "error": error })])
            }
            Kind::OpenCode2 => {
                let error = json!({"type": "unknown", "message": message});
                lines(&[json!({ "type": "error", "error": error })])
            }
        }
    }

    pub fn not_logged_in(&self, left_out: Vec<&'static str>) -> AiError {
        let program = self.kind.program();
        match self.kind {
            Kind::Copilot => AiError::LogInOnce {
                program,
                command: format!(
                    "COPILOT_HOME='{}' copilot login",
                    self.path("runs/copilot").display()
                ),
                left_out,
            },
            _ => AiError::NotLoggedIn { program, left_out },
        }
    }

    /// Writes a file with the folders it needs.
    pub fn put(&self, name: &str, text: &str) {
        let folder = self.path(name);
        fs::create_dir_all(folder.parent().expect("a folder")).expect("create");
        self.set(name, text);
    }

    pub fn login_error(&self) -> &'static str {
        match self.kind {
            Kind::Claude => "Not logged in · Please run /login",
            Kind::Copilot => "No authentication information found.",
            Kind::OpenCode1 => "Invalid API key",
            Kind::OpenCode2 => "Unauthorized",
        }
    }

    /// The folders of runs that are still there.
    pub fn folders(&self) -> usize {
        let entries = fs::read_dir(self.path("runs")).expect("list");
        let names = entries.map(|entry| entry.expect("an entry").file_name());
        names
            .filter(|name| name.to_string_lossy().starts_with("run-"))
            .count()
    }

    /// Waits until the program has written this file.
    pub async fn wait_for(&self, name: &str) {
        let file = self.path(name);
        wait_until(|| fs::read_to_string(&file).is_ok_and(|text| text.ends_with('\n'))).await;
    }

    /// How many of the processes it started are still there.
    pub fn running(&self) -> usize {
        let pids = self.get("pids");
        let pids = pids
            .split_whitespace()
            .map(|pid| pid.parse().expect("a number"));
        pids.filter(|pid| is_running(*pid)).count()
    }
}

fn lines(events: &[Value]) -> String {
    let lines = events.iter().map(|event| format!("{event}\n"));
    format!("A notice, not an event\n{}", lines.collect::<String>())
}

/// A process that has ended but that nobody asked about doesn't count.
fn is_running(pid: i32) -> bool {
    let exists = test_kill_process(Pid::from_raw(pid).expect("a pid")).is_ok();
    let status = fs::read_to_string(Path::new("/proc").join(pid.to_string()).join("status"));
    exists && status.is_ok_and(|text| !text.contains("State:\tZ"))
}

pub async fn wait_until(is_done: impl Fn() -> bool) {
    let waiting = async {
        while !is_done() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let result = tokio::time::timeout(PATIENCE, waiting).await;
    result.expect("should happen in time");
}

//! GitHub Copilot CLI. It runs with a home folder of ours, so that no hook,
//! extension or plugin of the user gets the text.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::error::explain;
use super::events::{candidate, events};
use super::prompt::prompt;
use super::services::in_settings;
use super::user_settings::read_file;
use super::version::Version;
use super::{
    AiError, Candidate, Environment, Host, Job, Launch, Login, Output, Program, RunFile, Service,
    Writer,
};
use crate::paths::create_private_dir;

const PROGRAM: Program = Program::Copilot;
/// There must be no `-p`: with it, the text on the standard input is ignored.
const OPTIONS: [&str; 11] = [
    "--output-format=json",
    "--stream=off",
    // No tool has this name. Without a name, all of them could be meant.
    "--available-tools=none",
    "--disable-builtin-mcps",
    // The option before leaves this one out.
    "--disable-mcp-server=computer-use",
    "--no-ask-user",
    "--no-custom-instructions",
    "--no-auto-update",
    // Neither the cloud nor a log gets a copy.
    "--sync-session=off",
    "--log-level=none",
    "--no-color",
];
/// Before it, extensions could not be switched off like this.
const FIRST: Version = Version(1, 0, 116);
/// Names a file with services of the user.
const PROVIDERS: &str = "COPILOT_PROVIDERS_CONFIG";
/// Used if no other file is named.
const OWN_PROVIDERS: &str = "providers.json";
/// Where it keeps what was said. The login is somewhere else.
const TRACES: [&str; 8] = [
    "command-history-state",
    "history-session-state",
    "logs",
    OWN_PROVIDERS,
    "session-state",
    "session-store.db",
    "session-store.db-shm",
    "session-store.db-wal",
];

pub(super) struct Copilot {
    model: Option<String>,
    home: PathBuf,
    /// What is in the user's file of providers. It is only read once, so that
    /// Copilot gets what was checked.
    providers: Option<Value>,
}

impl Copilot {
    /// Without a home folder of ours, it isn't started at all.
    pub fn new(host: &Host, model: Option<String>) -> Result<Self, AiError> {
        let home = home(host);
        prepare(&home).map_err(|error| AiError::Folder {
            program: PROGRAM,
            kind: error.kind(),
        })?;
        let providers = providers(&host.environment)?;
        Ok(Self {
            model,
            home,
            providers,
        })
    }
}

/// It stays, since the login is in there.
fn home(host: &Host) -> PathBuf {
    host.folder.join("copilot")
}

fn prepare(home: &Path) -> io::Result<()> {
    create_private_dir(home)?;
    let settings = json!({
        "disableAllHooks": true,
        "extensions": { "enabled": false },
        "autoUpdate": false,
        "experimental": false,
    });
    // Written anew each time, so that nothing else can be in there.
    let file = tempfile::NamedTempFile::new_in(home)?;
    fs::write(file.path(), settings.to_string())?;
    file.persist(home.join("settings.json"))?;
    // Copilot would use it, and nobody has seen the addresses in it.
    fs::remove_file(home.join(OWN_PROVIDERS)).or_else(|error| match error.kind() {
        io::ErrorKind::NotFound => Ok(()),
        _ => Err(error),
    })
}

/// The file that the user has named, if any.
fn providers(environment: &Environment) -> Result<Option<Value>, AiError> {
    let Some(file) = environment.get(PROVIDERS).filter(|name| !name.is_empty()) else {
        return Ok(None);
    };
    let file = PathBuf::from(file);
    let text = read_file(PROGRAM, &file)?;
    let settings = serde_json::from_str(&text).ok().filter(Value::is_object);
    let settings: Value = settings.ok_or_else(|| AiError::Settings {
        program: PROGRAM,
        file: file.clone(),
    })?;
    let mut all = settings["providers"].as_array().into_iter().flatten();
    if all.any(|provider| provider.get("apiKeyCommand").is_some()) {
        return Err(AiError::KeyCommand { file });
    }
    Ok(Some(settings))
}

/// The user has to log in for our home folder, and not for the usual one.
pub(super) fn login_command(host: &Host) -> String {
    let home = home(host).display().to_string().replace('\'', r"'\''");
    format!("COPILOT_HOME='{home}' {}", PROGRAM.login_command())
}

impl Copilot {
    fn launch<const N: usize>(&self, arguments: [&str; N]) -> Launch {
        let arguments = OPTIONS.into_iter().chain(arguments);
        Launch {
            arguments: arguments.map(String::from).collect(),
            variables: vec![("COPILOT_HOME", self.home.clone().into())],
            ..Launch::default()
        }
    }
}

impl Writer for Copilot {
    fn version(&self) -> Launch {
        self.launch(["--version"])
    }

    /// Servers can only be switched off by name.
    fn question(&self, answers: &[Output]) -> Result<Option<Launch>, AiError> {
        let [version] = answers else {
            return Ok(None);
        };
        let version = Version::find(&version.text);
        if version.is_none_or(|version| version < FIRST) {
            return Err(AiError::WrongVersion {
                program: PROGRAM,
                version: version.map(|version| version.to_string()),
                advice: "Update it and try again.",
            });
        }
        Ok(Some(self.launch(["mcp", "list", "--json"])))
    }

    fn services(&self) -> Result<Vec<Service>, AiError> {
        let settings = self.providers.as_ref();
        settings.map_or(Ok(Vec::new()), |all| in_settings(PROGRAM, PROVIDERS, all))
    }

    fn command(
        &self,
        job: &Job,
        answers: &[Output],
        problem: Option<&str>,
    ) -> Result<Launch, AiError> {
        let mut launch = self.launch([]);
        let servers = servers(answers.get(1))?.into_iter();
        let servers = servers.map(|name| format!("--disable-mcp-server={name}"));
        launch.arguments.extend(servers);
        let model = self.model.as_ref().map(|model| format!("--model={model}"));
        launch.arguments.extend(model);
        launch.input = prompt(job, true, problem);
        let providers = self.providers.as_ref().map(Value::to_string);
        let providers = providers.map(|text| (PROVIDERS, OWN_PROVIDERS, RunFile::Text(text)));
        launch.run_files.extend(providers);
        launch.lock = Some(self.home.with_extension("lock"));
        launch.traces = TRACES.map(|name| self.home.join(name)).to_vec();
        Ok(launch)
    }

    fn read(&self, output: &Output) -> Result<Candidate, AiError> {
        let mut texts = Vec::new();
        let mut errors = output.errors.clone();
        let mut is_error = !output.is_success;
        for event in events(&output.text) {
            let data = &event["data"];
            match event["type"].as_str() {
                Some("assistant.message") => {
                    texts.extend(data["content"].as_str().map(String::from));
                }
                Some("session.error") => {
                    is_error = true;
                    errors.extend(["\n", data["message"].as_str().unwrap_or_default()]);
                }
                Some("result") => is_error |= event["exitCode"].as_i64().unwrap_or(0) != 0,
                _ => {}
            }
        }
        if is_error {
            return Err(explain(PROGRAM, &errors, output.code));
        }
        Ok(candidate(&texts))
    }

    fn check(&self, answers: &[Output]) -> Result<(), AiError> {
        servers(answers.get(1)).map(|_| ())
    }

    /// It has no command for that, and we don't look into its files.
    fn login(&self, _: &[Output]) -> Option<Launch> {
        None
    }

    fn read_login(&self, _: &Output) -> Login {
        Login::Unknown
    }

    fn notes(&self, host: &Host) -> Vec<String> {
        let mut notes = vec![
            format!(
                "It runs with settings of its own in {}. Your login for cruisectl stays there. \
                 What was said is removed after each answer.",
                self.home.display()
            ),
            "Hooks that your organization demands still run, and can see your text.".into(),
        ];
        let users = host.environment.folder("COPILOT_HOME", ".copilot");
        if users.join(OWN_PROVIDERS).exists() {
            notes.push(format!(
                "cruisectl doesn't use the services in {}, unless {PROVIDERS} names this file.",
                users.join(OWN_PROVIDERS).display()
            ));
        }
        notes
    }
}

/// The names of all servers that would start. Their settings can hold tokens,
/// so nothing else of the list is kept.
fn servers(list: Option<&Output>) -> Result<Vec<String>, AiError> {
    let unknown = AiError::WrongVersion {
        program: PROGRAM,
        version: None,
        advice: "It doesn't say which MCP servers it would start, so it got nothing. Update it \
                 and try again.",
    };
    let Some(list) = list else {
        return Err(unknown);
    };
    if !list.is_success {
        return Err(explain(PROGRAM, &list.errors, list.code));
    }
    let list: Value = serde_json::from_str(list.text.trim()).unwrap_or_default();
    let servers = list["mcpServers"].as_object().ok_or(unknown)?;
    let names = servers.keys().filter(|name| *name != "computer-use");
    Ok(names.cloned().collect())
}

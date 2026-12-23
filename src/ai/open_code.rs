//! `OpenCode`, whose versions 1 and 2 have other options and settings.

use std::ffi::OsString;

use serde_json::Value;

use super::error::explain;
use super::events::{candidate, events};
use super::open_code_settings::{AGENT, of_version_1, of_version_2};
use super::prompt::prompt;
use super::user_settings::Provider;
use super::version::Version;
use super::{
    AiError, Candidate, Choice, Environment, Host, Job, Launch, Login, Output, Program, RunFile,
    Writer,
};
use super::{services, user_settings};

const PROGRAM: Program = Program::OpenCode;
const FALLBACK: &str = "Falling back to default agent";
/// Version 1 finds no settings of the user in there. The login is not in this
/// folder.
const NO_SETTINGS_OF_1: (&str, &str, RunFile) = ("XDG_CONFIG_HOME", "config", RunFile::EmptyFolder);
/// The same for version 2.
const NO_SETTINGS_OF_2: (&str, &str, RunFile) =
    ("OPENCODE_CONFIG_DIR", "settings", RunFile::EmptyFolder);
/// Before it, `{env:NAME}` and `{file:NAME}` stayed as they are in the settings
/// that we hand over, so it would have used them as the key.
const FIRST_OF_1: Version = Version(1, 2, 7);
/// Before it, `websearch.use` was not a policy, and so ignored. `tool.use` and
/// `mcp.use` are older.
const FIRST_OF_2: Version = Version(2, 2, 6);

/// Linux takes at most 128 KiB for one variable.
const MOST: usize = 120 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Release {
    One,
    Two,
}

/// Refuses versions that nobody has looked at, since safeguards may be missing.
pub(super) fn release(output: &Output) -> Result<Release, AiError> {
    let version = Version::find(&output.text);
    let refuse = |advice| AiError::WrongVersion {
        program: PROGRAM,
        version: version.map(|version| version.to_string()),
        advice,
    };
    match version {
        Some(version @ Version(1, ..)) if version >= FIRST_OF_1 => Ok(Release::One),
        Some(version @ Version(2, ..)) if version >= FIRST_OF_2 => Ok(Release::Two),
        Some(Version(1 | 2, ..)) => Err(refuse("Update it and try again.")),
        _ => Err(refuse("cruisectl knows OpenCode 1 and 2.")),
    }
}

pub(super) struct OpenCode {
    /// Always named, or a text could go to another service by accident.
    model: String,
    provider: String,
    choice: Choice,
    environment: Environment,
}

impl OpenCode {
    pub fn new(host: &Host, choice: &Choice) -> Result<Self, AiError> {
        let model = choice.model.clone().ok_or(AiError::NoModel(PROGRAM))?;
        let provider = match model.split_once('/') {
            Some((provider, name)) if !name.is_empty() => provider.to_string(),
            _ => return Err(AiError::BadModel(model)),
        };
        Ok(Self {
            model,
            provider,
            choice: choice.clone(),
            environment: host.environment.clone(),
        })
    }

    /// The settings for a run. Those of the user are not seen by `OpenCode`, so
    /// it gets the chosen provider from us. Nothing of it is in an argument.
    /// Fails if the user hasn't agreed to an address in it.
    fn settings(&self, answers: &[Output]) -> Result<(Release, Provider), AiError> {
        let version = answers.first().ok_or(AiError::Unusable(PROGRAM))?;
        let release = release(version)?;
        let model = self.model.split_once('/').map_or("", |(_, model)| model);
        let chosen = (self.provider.as_str(), model);
        let mut provider = user_settings::provider(&self.environment, chosen, release)?;
        let mut all = vec![provider.settings.clone().into()];
        let ours = match release {
            Release::One => {
                // What an organization adds comes from here.
                let resolved = resolved(answers.get(1))?;
                let ours = of_version_1(&self.model, &self.provider, &servers(&resolved));
                all.push(resolved);
                ours
            }
            Release::Two => of_version_2(&self.provider),
        };
        self.check_addresses(&all)?;
        if let Value::Object(ours) = ours {
            provider.settings.extend(ours);
        }
        if Value::from(provider.settings.clone()).to_string().len() > MOST {
            let provider = self.provider.clone();
            return Err(AiError::LargeSettings { provider });
        }
        Ok((release, provider))
    }

    /// For questions, which don't need to know the user's provider.
    fn without_provider(&self, release: Release) -> Value {
        match release {
            Release::One => of_version_1(&self.model, &self.provider, &[]),
            Release::Two => of_version_2(&self.provider),
        }
    }

    fn check_addresses(&self, all: &[Value]) -> Result<(), AiError> {
        let place = format!("provider.{}", self.provider);
        let mut found = Vec::new();
        for settings in all {
            for name in ["provider", "providers"] {
                let provider = &settings[name][&self.provider];
                found.extend(services::in_settings(PROGRAM, &place, provider)?);
            }
        }
        found.dedup();
        services::check(&found, &self.choice)
    }

    fn arguments(&self, release: Release) -> Vec<String> {
        let own = match release {
            // Without plugins from outside.
            Release::One => "--pure",
            // Otherwise a server that already runs is used, with its settings.
            Release::Two => "--standalone",
        };
        vec![
            "run".into(),
            own.into(),
            "--format=json".into(),
            // Without one, a model would get the text to find a title.
            "--title=cruisectl".into(),
            format!("--agent={AGENT}"),
            format!("--model={}", self.model),
        ]
    }
}

impl Writer for OpenCode {
    /// Without options, since nobody knows yet which ones it has.
    fn version(&self) -> Launch {
        let mut launch = Launch::question(["--version"]);
        launch.variables = alone();
        launch
            .run_files
            .extend([NO_SETTINGS_OF_1, NO_SETTINGS_OF_2]);
        launch
    }

    fn question(&self, answers: &[Output]) -> Result<Option<Launch>, AiError> {
        let [version] = answers else {
            return Ok(None);
        };
        let release = release(version)?;
        if release == Release::Two {
            return Ok(None);
        }
        user_settings::refuse_tool_files(&self.environment)?;
        user_settings::refuse_home_settings(&self.environment)?;
        Ok(Some(Launch {
            arguments: ["--pure", "debug", "config"].map(String::from).to_vec(),
            ..launch(release, &self.without_provider(release))
        }))
    }

    fn command(
        &self,
        job: &Job,
        answers: &[Output],
        problem: Option<&str>,
    ) -> Result<Launch, AiError> {
        let (release, provider) = self.settings(answers)?;
        Ok(Launch {
            arguments: self.arguments(release),
            input: prompt(job, true, problem),
            keys: provider.keys,
            ..launch(release, &provider.settings.into())
        })
    }

    fn read(&self, output: &Output) -> Result<Candidate, AiError> {
        let mut texts = Vec::new();
        let mut errors = output.errors.clone();
        let mut is_error = !output.is_success;
        for event in events(&output.text) {
            match event["type"].as_str() {
                Some("text") => texts.extend(event["part"]["text"].as_str().map(String::from)),
                Some("error") => {
                    is_error = true;
                    let error = &event["error"];
                    let parts = [&error["name"], &error["message"], &error["data"]["message"]];
                    let words = parts.into_iter().filter_map(Value::as_str);
                    errors.extend(words.flat_map(|word| ["\n", word]));
                }
                _ => {}
            }
        }
        // It only warns if it can't use our agent, and then has tools. A model
        // may write these words, but only inside of an event.
        let lines = output.errors.lines().chain(output.text.lines());
        let mut lines = lines.filter(|line| !line.starts_with('{'));
        if lines.any(|line| line.contains(FALLBACK)) {
            return Err(AiError::WrongVersion {
                program: PROGRAM,
                version: None,
                advice: "It didn't use the agent without tools. Update it and try again.",
            });
        }
        if is_error {
            return Err(explain(PROGRAM, &errors, output.code));
        }
        Ok(candidate(&texts))
    }

    fn check(&self, answers: &[Output]) -> Result<(), AiError> {
        self.settings(answers).map(|_| ())
    }

    fn login(&self, answers: &[Output]) -> Option<Launch> {
        let release = release(answers.first()?).ok()?;
        let arguments: &[&str] = match release {
            Release::One => &["--pure", "auth", "list"],
            // Without `--standalone`, a server would start and stay.
            Release::Two => &["auth", "list", "--format=json", "--standalone"],
        };
        Some(Launch {
            arguments: arguments.iter().map(ToString::to_string).collect(),
            ..launch(release, &self.without_provider(release))
        })
    }

    /// Without a login, a local model may still work.
    fn read_login(&self, output: &Output) -> Login {
        let logins = serde_json::from_str::<Value>(&output.text).ok();
        let has_login = match logins.as_ref().and_then(Value::as_array) {
            Some(logins) => !logins.is_empty(),
            None => has_credentials(&output.text) || has_credentials(&output.errors),
        };
        if output.is_success && has_login {
            Login::Yes
        } else {
            Login::Unknown
        }
    }

    fn notes(&self, host: &Host) -> Vec<String> {
        let data = host.environment.folder("XDG_DATA_HOME", ".local/share");
        vec![
            format!(
                "OpenCode 2 keeps what was said, with your text, in {}. OpenCode 1 keeps nothing \
                 there but its login and its logs.",
                data.join("opencode").display()
            ),
            "Settings and policies of your organization win over those of cruisectl.".into(),
        ]
    }
}

/// The last line is such as `2 credentials`.
fn has_credentials(text: &str) -> bool {
    let words: Vec<_> = text.split_whitespace().collect();
    let is_some =
        |pair: &[&str]| pair[1] == "credentials" && pair[0].parse().is_ok_and(|n: u32| n > 0);
    words.windows(2).any(is_some)
}

/// Everything but the arguments that every start has.
fn launch(release: Release, settings: &Value) -> Launch {
    let mut launch = Launch {
        variables: alone(),
        ..Launch::default()
    };
    let settings = settings.to_string().into();
    launch.variables.push(("OPENCODE_CONFIG_CONTENT", settings));
    match release {
        // Its sessions go with the folder of the run. The login is not in it.
        Release::One => launch.run_files.extend([
            ("OPENCODE_DB", "opencode.db", RunFile::New),
            NO_SETTINGS_OF_1,
        ]),
        Release::Two => launch.run_files.push(NO_SETTINGS_OF_2),
    }
    launch
}

/// Leaves out what folders and Claude Code add.
fn alone() -> Vec<(&'static str, OsString)> {
    let names = [
        "OPENCODE_DISABLE_PROJECT_CONFIG",
        "OPENCODE_DISABLE_CLAUDE_CODE",
        "OPENCODE_DISABLE_AUTOUPDATE",
    ];
    names.map(|name| (name, "1".into())).to_vec()
}

/// All settings that version 1 would use, with the secrets replaced.
fn resolved(output: Option<&Output>) -> Result<Value, AiError> {
    let unknown = AiError::WrongVersion {
        program: PROGRAM,
        version: None,
        advice: "It doesn't say which MCP servers it would start, so it got nothing. Update it \
                 and try again.",
    };
    let Some(output) = output else {
        return Err(unknown);
    };
    if !output.is_success {
        return Err(explain(PROGRAM, &output.errors, output.code));
    }
    let settings: Value = serde_json::from_str(output.text.trim()).unwrap_or_default();
    settings.is_object().then_some(settings).ok_or(unknown)
}

fn servers(settings: &Value) -> Vec<String> {
    let servers = settings["mcp"].as_object();
    servers
        .map(|all| all.keys().cloned().collect())
        .unwrap_or_default()
}

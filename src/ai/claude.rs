//! Claude Code.

use std::fs;

use serde_json::Value;

use super::error::explain;
use super::events::candidate;
use super::prompt::{RULES, prompt};
use super::services::in_claude_settings;
use super::{AiError, Candidate, Host, Job, Launch, Login, Output, Program, Writer};

/// Leaves out everything that the user or a folder adds, but keeps the login.
/// `--bare` would leave out more, but only takes an API key.
const WITHOUT_EXTRAS: [&str; 7] = [
    "--safe-mode",
    "--restricted",
    "--tools",
    "",
    "--strict-mcp-config",
    "--permission-prompts",
    "none",
];
const OPTIONS: [&str; 5] = [
    "--no-chrome",
    "--disable-slash-commands",
    "--no-session-persistence",
    "--output-format",
    "json",
];

pub(super) struct Claude {
    pub model: Option<String>,
}

impl Claude {
    fn launch<const N: usize>(arguments: [&str; N]) -> Launch {
        Launch {
            variables: vec![("DISABLE_AUTOUPDATER", "1".into())],
            ..Launch::question(arguments)
        }
    }

    /// With everything left out as in a real run.
    fn question<const N: usize>(words: [&str; N]) -> Launch {
        let mut launch = Self::launch([]);
        let arguments = WITHOUT_EXTRAS.into_iter().chain(words);
        launch.arguments = arguments.map(String::from).collect();
        launch
    }
}

impl Writer for Claude {
    fn version(&self) -> Launch {
        Self::question(["--version"])
    }

    fn command(&self, job: &Job, _: &[Output], problem: Option<&str>) -> Result<Launch, AiError> {
        let schema = job.shape.schema().to_string();
        let model = self.model.as_ref().map(|model| format!("--model={model}"));
        let ours = ["--json-schema", &schema, "--system-prompt", RULES];
        let arguments = [&["-p"], WITHOUT_EXTRAS.as_slice(), &OPTIONS, &ours].concat();
        Ok(Launch {
            arguments: arguments
                .into_iter()
                .map(String::from)
                .chain(model)
                .collect(),
            input: prompt(job, false, problem),
            ..Self::launch([])
        })
    }

    /// A failed login can come with exit code 0 and `"subtype": "success"`.
    fn read(&self, output: &Output) -> Result<Candidate, AiError> {
        // Its own tries for the schema were in vain. That is an answer beside
        // it, whatever the exit code says.
        const GAVE_UP: &str = "error_max_structured_output_retries";
        let result: Value = serde_json::from_str(output.text.trim()).unwrap_or_default();
        let text = result["result"].as_str().unwrap_or_default();
        let is_error = result["is_error"].as_bool();
        if result["subtype"] == GAVE_UP {
            return Ok(candidate(&[text.into()]));
        }
        if !output.is_success || is_error == Some(true) {
            let said = format!("{text}\n{}", output.errors);
            return Err(explain(Program::Claude, &said, output.code));
        }
        if is_error.is_none() {
            return Err(AiError::Unusable(Program::Claude));
        }
        let mut candidate = candidate(&[text.into()]);
        let structured = result.get("structured_output").cloned();
        candidate.values.extend(structured);
        Ok(candidate)
    }

    fn login(&self, _: &[Output]) -> Option<Launch> {
        Some(Self::question(["auth", "status"]))
    }

    fn read_login(&self, output: &Output) -> Login {
        match output.code {
            Some(0) => Login::Yes,
            Some(1) => Login::No,
            _ => Login::Unknown,
        }
    }

    /// Only the names of settings are read, never what is in them.
    fn notes(&self, host: &Host) -> Vec<String> {
        let folder = host.environment.folder("CLAUDE_CONFIG_DIR", ".claude");
        let file = folder.join("settings.json");
        let mut notes = vec![format!(
            "cruisectl doesn't use your settings in {}.",
            file.display()
        )];
        let settings = fs::read_to_string(&file).unwrap_or_default();
        let settings: Value = serde_json::from_str(&settings).unwrap_or_default();
        let names = in_claude_settings(&settings);
        if !names.is_empty() {
            notes.push(format!(
                "They name another service in {}. Your text would not go there, but to the \
                 service of your login.",
                names.join(", ")
            ));
        }
        notes
    }
}

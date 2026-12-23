//! What can go wrong, in plain words. None of these may hold the prompt, the
//! answer or the value of a variable, since errors are shown and logged.

use std::io;
use std::path::PathBuf;

use super::Program;
use super::environment::note;
use super::services::Service;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AiError {
    #[error("Your settings don't allow {}. Choose another AI program.", .0.name())]
    NotAllowed(Program),
    #[error(
        "{} isn't installed, or its folder isn't in PATH. Install it, or choose another AI program.",
        .0.name()
    )]
    NotInstalled(Program),
    #[error(
        "{} isn't logged in. Run this in a terminal: {}{}",
        program.name(),
        program.login_command(),
        note(*program, left_out).map(|text| format!("\n{text}")).unwrap_or_default()
    )]
    NotLoggedIn {
        program: Program,
        left_out: Vec<&'static str>,
    },
    #[error(
        "{} has to log in once for cruisectl, because it runs here with settings of its own. Run \
         this in a terminal: {command}{}",
        program.name(),
        note(*program, left_out).map(|text| format!("\n{text}")).unwrap_or_default()
    )]
    LogInOnce {
        program: Program,
        /// With the folder in which the login has to be.
        command: String,
        left_out: Vec<&'static str>,
    },
    /// The caller can ask the user, and then name the services in the choice.
    #[error(
        "{} is set to use another service, in {}. Nothing was sent. If your text may go there, \
         allow it in the settings of cruisectl. Otherwise remove that setting.",
        program.name(),
        places(services)
    )]
    OtherService {
        program: Program,
        services: Vec<Service>,
    },
    #[error(
        "It isn't clear where {} would send your text, because of {setting}. Nothing was sent. \
         Write addresses there in full, such as https://ai.example.com, and names of accounts and \
         regions only with letters, digits, - and dots.",
        program.name()
    )]
    UnclearAddress { program: Program, setting: String },
    #[error(
        "{} has a command that prints a key, and cruisectl runs no such commands. Nothing was \
         sent. Use apiKey there instead of apiKeyCommand.",
        file.display()
    )]
    KeyCommand { file: PathBuf },
    #[error(
        "OpenCode 1 would also use the settings in {}, whatever cruisectl says. Nothing was \
         sent. Move them to your other settings of OpenCode, or update to OpenCode 2.",
        file.display()
    )]
    HomeSettings { file: PathBuf },
    #[error(
        "OpenCode's settings use the variable {0:?}, but it holds a character that could change \
         these settings: a quote, a backslash, a brace or a line break. Nothing was sent. Change \
         its value, or put it into a file and use {{file:...}}."
    )]
    OddVariable(String),
    #[error(
        "OpenCode's settings for {provider} are too large to hand them over. Nothing was sent. \
         Remove what you don't need there."
    )]
    LargeSettings { provider: String },
    #[error(
        "The variable {0:?} can't be passed on to an AI program. Remove it from your settings."
    )]
    BadVariable(String),
    #[error(
        "OpenCode 1 would run the tools in {}, whatever cruisectl says. Nothing was sent. Move \
         them away, or update to OpenCode 2.",
        folder.display()
    )]
    ToolFiles { folder: PathBuf },
    #[error("{} is needed for {}, but can't be read. Check it and try again.", file.display(), program.name())]
    Settings { program: Program, file: PathBuf },
    #[error("This version of {} doesn't work with cruisectl{}. {advice}", program.name(), found(version.as_deref()))]
    WrongVersion {
        program: Program,
        version: Option<String>,
        advice: &'static str,
    },
    #[error(
        "{} needs the name of a model in your settings, such as ollama/qwen3:8b. Otherwise your \
         text could go to a service you didn't choose.",
        .0.name()
    )]
    NoModel(Program),
    #[error("{0:?} is not the name of a model. Check it in your settings.")]
    BadModel(String),
    #[error("{} doesn't know the model in your settings. Check its name.", .0.name())]
    UnknownModel(Program),
    #[error("{} took too long and was stopped. Try again, or choose a faster model.", .0.name())]
    TooSlow(Program),
    #[error(
        "Another answer of Copilot is still being written. Try again when it is done, also in \
         another cruisectl."
    )]
    Busy,
    #[error("Cancelled.")]
    Cancelled,
    #[error("{} wrote far too much and was stopped. Try again.", .0.name())]
    TooLarge(Program),
    #[error("{} gave no usable answer. Try again.", .0.name())]
    Unusable(Program),
    #[error(
        "{} stopped with an error{}. To see why, run it in a terminal: {}",
        program.name(),
        code.map(|code| format!(" (exit code {code})")).unwrap_or_default(),
        program.command()
    )]
    Failed { program: Program, code: Option<i32> },
    #[error("Could not start {}: {kind}. Try again.", program.name())]
    Start {
        program: Program,
        kind: io::ErrorKind,
    },
    #[error("Could not prepare a folder for {}: {kind}. Check your disk space.", program.name())]
    Folder {
        program: Program,
        kind: io::ErrorKind,
    },
}

fn places(services: &[Service]) -> String {
    let places: Vec<_> = services.iter().map(|one| one.setting.as_str()).collect();
    places.join(", ")
}

fn found(version: Option<&str>) -> String {
    version.map(|text| format!(" ({text})")).unwrap_or_default()
}

/// Words that the programs use, in lowercase. They are only looked for where a
/// program reports an error, never in an answer.
const LOGIN: [&str; 12] = [
    "not logged in",
    "/login",
    "no authentication information",
    "could not be validated",
    "failed to authenticate",
    "authentication_error",
    "providerautherror",
    "unauthorized",
    "invalid api key",
    "api key is missing",
    "oauth token",
    "status code 401",
];
const OLD: [&str; 4] = [
    "unknown option",
    "unknown argument",
    "unrecognized flag",
    "unrecognized option",
];
const MODEL: [&str; 4] = [
    "model not found",
    "modelnotfound",
    "unknown model",
    "issue with the selected model",
];

/// What a program means with its error. `text` is only looked at, not kept.
pub(super) fn explain(program: Program, text: &str, code: Option<i32>) -> AiError {
    let text = text.to_lowercase();
    let says = |words: &[&str]| words.iter().any(|word| text.contains(word));
    if says(&LOGIN) {
        AiError::NotLoggedIn {
            program,
            left_out: Vec::new(),
        }
    } else if says(&OLD) {
        AiError::WrongVersion {
            program,
            version: None,
            advice: "Update it and try again.",
        }
    } else if says(&MODEL) {
        AiError::UnknownModel(program)
    } else {
        AiError::Failed { program, code }
    }
}

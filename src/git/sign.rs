//! Signs a commit with the key of the user, if nobody has to answer for it.
//!
//! Git can't be told to go on without a signature, and would leave the user with
//! a question in the middle of our screen. So the program that signs is called
//! here, as Git would do it, and may take a few seconds. Only the user's general
//! settings name it.

use std::time::Duration;

use super::create_commit::{Author, commit_in};
use super::error::GitError;
use super::fresh::SAVED;
use super::program::failure;
use super::repo::Commit;
use super::run::{Limits, Pipes, run};
use super::stand_in::StandIn;
use super::user::UserSettings;
use super::work_folder::{WorkFolder, WorkFolders};

const PATIENCE: Limits = Limits {
    time: Duration::from_secs(10),
    output: 1024 * 1024,
};
const BEGIN: &[u8] = b"-----BEGIN ";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Pgp,
    X509,
    Ssh,
}

struct Signer {
    kind: Kind,
    program: String,
    key: Option<String>,
}

impl WorkFolders {
    /// The same commit with a signature, or this one if that isn't possible.
    pub(super) async fn signed(
        &self,
        own: &StandIn<'_>,
        folder: &WorkFolder,
        commit: Commit,
        who: &Author,
    ) -> Result<Commit, GitError> {
        let settings = self.store.user_settings().await?;
        if !wants_signature(&settings) {
            return Ok(commit);
        }
        let text = read(own, &commit).await?;
        let signature = match Signer::read(&settings) {
            Some(signer) => self.sign(own, &signer, &text, who).await,
            None => Err(GitError::Failed("this kind of key isn't known".to_string())),
        };
        let signature = match signature {
            Ok(signature) => signature,
            Err(error) => {
                let branch = &folder.branch;
                tracing::warn!("a commit on {branch} has no signature: {error}");
                return Ok(commit);
            }
        };
        let words = ["hash-object", "-t", "commit", "-w", "--stdin"];
        let call = own.words(&[&SAVED[..], &words].concat());
        let input = own.list(&with_signature(&text, &signature, &commit))?;
        commit_in(&own.ask(&call.input(input)).await?)
    }

    /// Whether the user wants a signature that this commit doesn't have.
    pub(super) async fn lacks_signature(
        &self,
        own: &StandIn<'_>,
        commit: &Commit,
    ) -> Result<bool, GitError> {
        let settings = self.store.user_settings().await?;
        if !wants_signature(&settings) {
            return Ok(false);
        }
        let text = read(own, commit).await?;
        let mut head = text.split(|byte| *byte == b'\n');
        let mut head = head.by_ref().take_while(|line| !line.is_empty());
        Ok(!head.any(|line| line.starts_with(b"gpgsig")))
    }

    async fn sign(
        &self,
        own: &StandIn<'_>,
        signer: &Signer,
        text: &[u8],
        who: &Author,
    ) -> Result<Vec<u8>, GitError> {
        let mut command = self.store.git.helper(&signer.program);
        let input = own.list(text)?;
        if signer.kind == Kind::Ssh {
            let key = signer.key.as_deref().unwrap_or_default();
            command.args(["-Y", "sign", "-n", "git", "-f"]);
            match written_key(key) {
                Some(key) => {
                    let file = own.name("key.pub");
                    std::fs::write(&file, format!("{key}\n"))
                        .map_err(|error| GitError::file(&file, &error))?;
                    command.arg(file).arg("-U");
                }
                None => drop(command.arg(self.store.git.whole(key))),
            }
        } else {
            let (name, email) = &who.committer;
            let key = signer.key.clone();
            let key = key.unwrap_or_else(|| format!("{name} <{email}>"));
            command.args(["--batch", "--no-tty", "--pinentry-mode", "error"]);
            command.args(["-bsau", &key]);
        }
        let pipes = Pipes {
            input: Some(input),
            ..Pipes::default()
        };
        let answer = run(&mut command, PATIENCE, pipes).await?;
        if answer.code == Some(0) && answer.text.starts_with(BEGIN) {
            return Ok(answer.text);
        }
        Err(failure(&answer))
    }
}

impl Signer {
    fn read(settings: &UserSettings) -> Option<Self> {
        let (kind, name, usual) = match settings.get("gpg.format").unwrap_or("openpgp") {
            "openpgp" => (Kind::Pgp, "gpg.openpgp.program", "gpg"),
            "x509" => (Kind::X509, "gpg.x509.program", "gpgsm"),
            "ssh" => (Kind::Ssh, "gpg.ssh.program", "ssh-keygen"),
            _ => return None,
        };
        let program = settings.get(name);
        let program = program.or_else(|| settings.get("gpg.program").filter(|_| kind == Kind::Pgp));
        let key = settings.get("user.signingkey").map(str::to_string);
        if kind == Kind::Ssh && key.is_none() {
            return None;
        }
        Some(Self {
            kind,
            program: program.unwrap_or(usual).to_string(),
            key,
        })
    }
}

fn wants_signature(settings: &UserSettings) -> bool {
    let value = settings.get("commit.gpgsign").unwrap_or("false");
    let no = ["", "0", "false", "no", "off"];
    !no.iter().any(|no| value.eq_ignore_ascii_case(no))
}

/// A public key that is in the settings itself, for one that an SSH agent has.
fn written_key(key: &str) -> Option<&str> {
    let named = key.strip_prefix("key::");
    named.or_else(|| key.starts_with("ssh-").then_some(key))
}

async fn read(own: &StandIn<'_>, commit: &Commit) -> Result<Vec<u8>, GitError> {
    own.ask(&own.call(["cat-file", "commit", commit.as_str()]))
        .await
}

/// Git puts it at the end of the head, with a space before each further line.
fn with_signature(text: &[u8], signature: &[u8], commit: &Commit) -> Vec<u8> {
    let end = text.windows(2).position(|two| two == b"\n\n");
    let (head, rest) = text.split_at(end.map_or(text.len(), |end| end + 1));
    let name = if commit.as_str().len() == 64 {
        "gpgsig-sha256"
    } else {
        "gpgsig"
    };
    let lines = signature.trim_ascii_end().split(|byte| *byte == b'\n');
    let lines: Vec<&[u8]> = lines.map(<[u8]>::trim_ascii_end).collect();
    let signature = lines.join(&b"\n "[..]);
    [head, name.as_bytes(), b" ", &signature, b"\n", rest].concat()
}

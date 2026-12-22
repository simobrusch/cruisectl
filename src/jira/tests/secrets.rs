//! The login stays out of everything that people can see.

use std::io::Write;
use std::sync::{Arc, Mutex};

use tracing::Level;
use tracing::instrument::WithSubscriber;

use super::*;
use crate::jira::error::presentable;
use crate::jira::secret_forms;

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("lock").write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Everything that is logged during the work, before the engine blacks it out.
pub(super) async fn log_of(work: impl Future<Output = ()>) -> String {
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_max_level(Level::TRACE)
        .with_writer(move || writer.clone())
        .finish();
    work.with_subscriber(subscriber).await;
    let bytes = log.0.lock().expect("lock").clone();
    String::from_utf8(bytes).expect("text")
}

#[tokio::test(start_paused = true)]
async fn neither_token_nor_its_base64_form_is_in_any_error_or_log() {
    let basic = LOGIN.trim_start_matches("Basic ");
    // The second one only becomes the token once it is cleaned, and the third
    // one is where a long text is cut.
    let hidden = TOKEN.replace("up", "u\u{200b}p");
    let far = format!("{}{TOKEN}", "x".repeat(290));
    let echo = |text: &str| json!({"errorMessages": [text], "errors": {TOKEN: text}});
    let said = format!("{LOGIN} {TOKEN} {hidden}");
    let mut shown = Vec::new();

    let log = log_of(async {
        for text in [&said, &far] {
            for status in [200, 307, 400, 401, 403, 404, 409, 410, 413, 429, 500, 503] {
                let reply = || {
                    Reply::json(status, &echo(text))
                        .header("Deprecation", text)
                        .header("Sunset", TOKEN)
                        .header("Retry-After", TOKEN)
                        .header("Location", "http://elsewhere.example.com/")
                };
                let (read, _fake) = read(STORY, vec![reply()]).await;
                let (written, _fake) = write(vec![reply()]).await;
                let errors = [read.err(), written.err()];
                for error in errors.into_iter().flatten() {
                    shown.push(format!("{error}\n{error:?}"));
                }
            }
        }
    })
    .await;

    let shown = shown.join("\n");
    assert!(shown.contains("***"), "{shown}");
    assert!(log.contains("***"), "{log}");
    for text in [shown, log] {
        for part in [TOKEN, basic, "made-up", "YWxleE"] {
            assert!(!text.contains(part), "{part} is in {text}");
        }
    }
}

/// The cut comes at 64 KB. What is before it disappears when it's cleaned or
/// blacked out, so that a part of the token would be left to see.
#[test]
fn a_token_that_is_cut_stays_hidden() {
    const CUT: usize = 64 * 1024;
    let invisible = |length: usize| "\u{1}".repeat(length);
    let repeated = TOKEN.repeat(CUT / TOKEN.len() + 2);
    let mut texts = vec![repeated];
    for seen in 1..TOKEN.len() {
        texts.push(invisible(CUT - seen) + TOKEN + " end");
    }

    for text in texts {
        let secrets = [Secret::new(TOKEN)];
        let shown = presentable(&text, &secrets);
        assert_eq!(shown, "***");
    }
}

#[test]
fn the_forms_of_a_secret_cover_every_way_to_send_it() {
    // Its Base64 form differs between the two alphabets.
    let forms = secret_forms(EMAIL, &Secret::new("a>?b-token"));

    let forms: Vec<&str> = forms.iter().map(Secret::expose).collect();
    for form in [
        "a>?b-token",
        "a%3E%3Fb-token",
        "YT4/Yi10b2tlbg",
        "YT4_Yi10b2tlbg",
        "YT4%2FYi10b2tlbg",
        "YWxleEBleGFtcGxlLmNvbTphPj9iLXRva2Vu",
        "alex%40example.com%3Aa%3E%3Fb-token",
    ] {
        assert!(forms.contains(&form), "{form} is not in {forms:?}");
    }
}

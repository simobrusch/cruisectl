//! Two people write the same story, while answers get lost, parts are refused and
//! the engine is killed. No word may vanish that nobody was shown.

use std::collections::BTreeSet;
use std::fmt::Write;

use fastrand::Rng;
use serde_json::{Value, json};

use super::real::{Office, document, office};
use super::*;
use crate::domain::{StoryPage, StoryRequest, TEXT};
use crate::jira::fake::Reply as Answer;
use crate::jira::fake::data::Data;
use crate::jira::fake::writes::Loss;

const POINTS: &str = "customfield_10016";
const STEPS: usize = 14;

/// Each word has a number of its own: `L3` is Lena's, `M4` the user's.
struct Play {
    rng: Rng,
    office: Option<Office>,
    page: Option<StoryPage>,
    words: u32,
    /// The user's words that count.
    mine: BTreeSet<String>,
    /// All that the user has read.
    shown: String,
    story: Vec<String>,
}

fn paragraphs(data: &mut Data) -> Vec<String> {
    let document = data.issue(1).fields[TEXT].clone();
    let blocks = document["content"].as_array().into_iter().flatten();
    let text = |block: &Value| block["content"][0]["text"].as_str().map(String::from);
    blocks.filter_map(text).collect()
}

/// Lena adds a word to the first paragraph.
fn lena_in_the_first(data: &mut Data) {
    lena(data, Some(0));
}

fn lena_adds_one(data: &mut Data) {
    lena(data, None);
}

fn lena(data: &mut Data, at: Option<usize>) {
    let mut texts = paragraphs(data);
    let word = format!("L{}", data.issue(1).history.len());
    match at.and_then(|at| texts.get_mut(at)) {
        Some(text) => *text = format!("{text} {word}"),
        None => texts.push(word),
    }
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    data.lena_writes(1, TEXT, document(&texts));
}

fn words(text: &str, who: char) -> BTreeSet<String> {
    let words = text.split(|x: char| !x.is_ascii_alphanumeric());
    let is_it = |x: &&str| {
        x.strip_prefix(who)
            .is_some_and(|x| x.parse::<u32>().is_ok())
    };
    words.filter(is_it).map(String::from).collect()
}

impl Play {
    fn office(&self) -> &Office {
        self.office.as_ref().expect("an office")
    }

    fn note(&mut self, what: impl Into<String>) {
        self.story.push(what.into());
    }

    async fn open(&mut self) {
        let answer = self
            .office()
            .e
            .ask(StoryRequest::Edit { key: key("PAY-1") });
        let answer = answer.await;
        self.take(answer);
    }

    /// The user reads the answer, and the form goes on with it.
    fn take(&mut self, answer: StoryAnswer) -> bool {
        self.note(format!(
            "  -> {}",
            format!("{answer:?}").chars().take(700).collect::<String>()
        ));
        match answer {
            StoryAnswer::Page(page) => self.page = Some(*page),
            StoryAnswer::Partly { page, replaced } => {
                self.shown += &replaced.unwrap_or_default();
                self.page = Some(*page);
            }
            StoryAnswer::NotSent { id, .. } | StoryAnswer::Kept { id, .. } => {
                let page = self.page.take();
                self.page = page.map(|page| StoryPage { id, ..page });
            }
            StoryAnswer::NeedsConfirmation(text) => {
                self.shown += &text;
                return true;
            }
            StoryAnswer::Replaced(text) => {
                self.shown += &text;
                self.page = None;
            }
            StoryAnswer::Done(_) => self.page = None,
            other => panic!("{other:?} after {:#?}", self.story),
        }
        false
    }

    async fn types(&mut self) {
        if self.page.is_none() {
            self.open().await;
        }
        self.words += 1;
        let word = format!("M{}", self.words);
        let (at, is_new) = (self.rng.usize(..4), self.rng.bool());
        let points = self.rng.bool().then(|| f32::from(self.rng.u8(1..9)));
        let Some(page) = &mut self.page else {
            return;
        };
        let mut texts: Vec<String> = page
            .input
            .text
            .trim()
            .split("\n\n")
            .map(String::from)
            .collect();
        match texts.get_mut(at).filter(|_| !is_new) {
            Some(text) => *text = format!("{text} {word}"),
            None => texts.push(word.clone()),
        }
        page.input.text = texts.join("\n\n") + "\n";
        page.input.estimate = points.or(page.input.estimate);
        let request = keep(page);
        self.mine.insert(word.clone());
        self.note(format!("types {word} at {at}, new: {is_new}"));
        let answer = self.office().ask(request).await;
        self.take(answer);
    }

    fn hazards(&mut self) {
        let gap = [
            None,
            Some(lena_in_the_first as fn(&mut Data)),
            Some(lena_adds_one),
        ];
        let gap = gap[self.rng.usize(..3)];
        let loss = [None, None, Some(Loss::BeforeIt), Some(Loss::AfterIt)][self.rng.usize(..4)];
        let (is_refused, is_late) = (self.rng.bool(), self.rng.bool());
        self.note(format!(
            "gap: {}, before: {}, after: {}, refused: {is_refused}, late: {is_late}",
            gap.is_some(),
            loss == Some(Loss::BeforeIt),
            loss == Some(Loss::AfterIt)
        ));
        self.office().server.edit(|data| {
            (data.writes.just_before, data.writes.loss) = (gap, loss);
            if is_late {
                data.writes.meanwhile = Some(|data| data.forms.old_history.set(1));
            }
            if is_refused {
                let path = "/rest/agile/1.0/issue/10001/estimation";
                data.once(path, Answer::error(400, "No."));
            }
        });
    }

    fn calm(&self) {
        self.office().server.edit(|data| {
            (data.writes.just_before, data.writes.loss) = (None, None);
            data.writes.meanwhile = None;
            data.forms.old_history.set(0);
        });
    }

    async fn sends(&mut self) {
        let mut confirmed = false;
        for _ in 0..4 {
            let Some(page) = &self.page else {
                return;
            };
            let request = send(page, confirmed);
            self.note(format!("sends, confirmed: {confirmed}"));
            let answer = self.office().ask(request).await;
            self.calm();
            confirmed = self.take(answer);
            if !confirmed {
                return;
            }
        }
    }

    async fn undoes(&mut self) {
        self.note("undoes");
        let outcome = self.office().e.t.undo().await;
        self.calm();
        write!(self.shown, "{outcome:?}").expect("a text takes it");
        self.note(format!("  -> {outcome:?}"));
        // The user's last words are gone on purpose.
        let there = self.office().texts().join(" ");
        let page = self.page.as_ref().map(|page| page.input.text.clone());
        let left = there + " " + &page.unwrap_or_default();
        let left = words(&left, 'M');
        if self.office().e.on_disk().is_empty() {
            self.mine.retain(|word| left.contains(word));
        }
    }

    async fn step(&mut self) {
        match self.rng.usize(..10) {
            0 => self.office().server.edit(lena_in_the_first),
            1 => self.office().server.edit(lena_adds_one),
            2..=4 => self.types().await,
            5..=7 => {
                self.hazards();
                self.sends().await;
                self.calm();
            }
            8 => {
                self.note("killed");
                self.page = None;
                let office = self.office.take().expect("an office");
                self.office = Some(office.restarted().await);
            }
            _ if self.page.is_none() && self.office().e.on_disk().is_empty() => {
                self.hazards();
                self.undoes().await;
            }
            _ => self.page = None,
        }
    }

    async fn end(&mut self) {
        for _ in 0..6 {
            self.page = None;
            self.open().await;
            let page = self.page.as_ref();
            if page.is_some_and(|page| page.edit.as_ref().is_some_and(|edit| !edit.is_changed)) {
                break;
            }
            self.sends().await;
        }
        let there = self.office().texts().join(" ");
        let mine = words(&there, 'M');
        let lost: Vec<_> = self.mine.difference(&mine).collect();
        assert!(lost.is_empty(), "{lost:?} in {there}: {:#?}", self.story);
        let history = self
            .office()
            .server
            .edit(|data| data.issue(1).history.clone());
        let all = words(&json!(history).to_string(), 'L');
        let known = words(&(there.clone() + " " + &self.shown), 'L');
        let lost: Vec<_> = all.difference(&known).collect();
        assert!(lost.is_empty(), "{lost:?} in {there}: {:#?}", self.story);
    }
}

#[tokio::test(start_paused = true)]
async fn no_word_of_two_people_vanishes_unseen() {
    for seed in 0..60 {
        let office = office(&["One", "Two", "Three", "Four"]).await;
        office.server.edit(|data| data.hide(POINTS));
        let mut play = Play {
            rng: Rng::with_seed(seed),
            office: Some(office),
            page: None,
            words: 0,
            mine: BTreeSet::new(),
            shown: String::new(),
            story: vec![format!("seed {seed}")],
        };
        for _ in 0..STEPS {
            play.step().await;
        }
        play.end().await;
    }
}

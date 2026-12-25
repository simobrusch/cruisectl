//! The unsent comments and times in memory.

use std::collections::HashSet;
use std::sync::Arc;

use jiff::{SignedDuration, Timestamp, ZonedDateTime};
use tokio::sync::Mutex;
use tokio::time::Instant;
use uuid::Uuid;

use super::Account;
use super::check::Why;
use crate::domain::{
    Audience, KnownText, PostForm, PostInput, PostKind, PostStage, StoryKey, UnsentPost,
};
use crate::ports::OpenPost;
use crate::story_draft::{PostDraft, PostState, PostTry};

/// Nobody has more windows with old texts than that.
const MOST_GONE: usize = 50;

/// A request is over by then, so what Jira doesn't show now was never sent.
const PROOF: SignedDuration = SignedDuration::from_secs(45);

/// How the day and time of logged work are typed.
pub(super) const DAY_AND_TIME: &str = "%Y-%m-%d %H:%M";

/// Held by whoever saves or sends one.
type Turn = Arc<Mutex<()>>;

/// The last question, and what a yes to it means.
#[derive(Clone)]
pub struct Asked {
    pub number: Uuid,
    /// The yes only counts for this text.
    pub input: PostInput,
    pub audience: Option<Audience>,
    /// What the user was told. The yes counts for nothing else.
    pub question: String,
    /// Why it was asked. It can name another version of the comment, which the
    /// text may replace then.
    pub why: Why,
}

pub struct PostEntry {
    pub draft: PostDraft,
    /// What Jira said when it was opened last.
    pub form: Option<PostForm>,
    /// The text of the editor that it began with. Its words come from there, so
    /// nobody needs that one any more.
    pub made_from: Option<KnownText>,
    /// Whether the user typed something, so that it has to be on disk.
    pub is_kept: bool,
    pub is_on_disk: bool,
    pub is_sending: bool,
    pub asked: Option<Asked>,
    /// When the last try left, or when this engine heard of it.
    pub sent_at: Instant,
    /// Why Jira doesn't say what became of a try that should be there by now.
    pub trouble: Option<String>,
    /// For a notice that the disk didn't take: the draft whose file still has this
    /// try, so that the next start looks for it and warns again.
    pub kept_in: Option<(Uuid, PostTry)>,
    turn: Turn,
}

impl PostEntry {
    pub fn new(draft: PostDraft) -> Self {
        Self {
            draft,
            form: None,
            made_from: None,
            is_kept: false,
            is_on_disk: false,
            is_sending: false,
            asked: None,
            sent_at: Instant::now(),
            trouble: None,
            kept_in: None,
            turn: Turn::default(),
        }
    }

    /// One that is on disk.
    pub fn kept(draft: PostDraft) -> Self {
        Self {
            is_kept: true,
            is_on_disk: true,
            ..Self::new(draft)
        }
    }

    pub fn turn(&self) -> Turn {
        self.turn.clone()
    }

    /// Whether the user, or whoever saves it now, still needs it.
    pub fn stays(&self) -> bool {
        self.is_kept || self.is_sending || self.turn.try_lock().is_err()
    }

    /// Whether the disk has exactly these words. During a save, nobody knows.
    pub fn is_surely_on_disk(&self) -> bool {
        self.is_on_disk && (self.is_sending || self.turn.try_lock().is_ok())
    }

    /// Whether every try has arrived by now, if it ever does. The clock of the
    /// day goes on while the computer sleeps, but somebody can turn it.
    pub fn had_time(&self) -> bool {
        let last = self.draft.tries.iter().map(|one| one.last).max();
        let by_day = last.map(|last| Timestamp::now().duration_since(last));
        let by_engine = SignedDuration::try_from(self.sent_at.elapsed());
        let ages = [by_day, by_engine.ok()];
        ages.into_iter().flatten().any(|age| age >= PROOF)
    }

    fn stage(&self) -> PostStage {
        match &self.draft.state {
            _ if self.is_sending => PostStage::Sending,
            PostState::Writing => PostStage::Writing,
            PostState::Sent => match &self.trouble {
                Some(why) => PostStage::Unknown(why.clone()),
                None => PostStage::Unclear,
            },
            PostState::Missing => PostStage::Missing,
            PostState::Refused(why) => PostStage::Refused(why.clone()),
            PostState::Arrived(_) => PostStage::Arrived,
        }
    }
}

/// Those of all accounts.
#[derive(Default)]
pub struct Posts {
    pub open: Vec<PostEntry>,
    /// Those that Jira has or that were thrown away, for a window that still has
    /// one of them open, and the text of the editor that each began with.
    gone: Vec<(PostDraft, Option<KnownText>)>,
    /// Those that someone looks for in Jira.
    pub sought: HashSet<Uuid>,
}

impl Posts {
    pub fn find(&self, id: Uuid, account: &Account) -> Option<&PostEntry> {
        let mut open = self.open.iter();
        open.find(|entry| entry.draft.id == id && entry.draft.account == *account)
    }

    pub fn find_mut(&mut self, id: Uuid, account: &Account) -> Option<&mut PostEntry> {
        let mut open = self.open.iter_mut();
        open.find(|entry| entry.draft.id == id && entry.draft.account == *account)
    }

    pub fn draft(&self, id: Uuid, account: &Account) -> Option<PostDraft> {
        self.find(id, account).map(|entry| entry.draft.clone())
    }

    pub fn turn(&self, id: Uuid, account: &Account) -> Option<Turn> {
        self.find(id, account).map(PostEntry::turn)
    }

    pub fn is_sending(&self, id: Uuid) -> bool {
        let mut open = self.open.iter();
        open.any(|entry| entry.draft.id == id && entry.is_sending)
    }

    pub fn remove(&mut self, id: Uuid) {
        let gone = self.open.extract_if(.., |entry| entry.draft.id == id);
        self.gone
            .extend(gone.map(|entry| (entry.draft, entry.made_from)));
        let too_many = self.gone.len().saturating_sub(MOST_GONE);
        self.gone.drain(..too_many);
    }

    pub fn find_gone(&self, id: Uuid, account: &Account) -> Option<&PostDraft> {
        let mut gone = self.gone.iter().map(|(draft, _)| draft);
        gone.find(|draft| draft.id == id && draft.account == *account)
    }

    /// Whether Jira has this from one of these drafts, or the user threw it away.
    /// `text` is the one of the editor.
    pub fn has_gone(
        &self,
        ids: [Uuid; 2],
        account: &Account,
        (input, text): (&PostInput, KnownText),
    ) -> bool {
        self.gone.iter().any(|(draft, made_from)| {
            let is_same = || *made_from == Some(text) || draft.input.says_the_same(input);
            ids.contains(&draft.id) && draft.account == *account && is_same()
        })
    }

    /// Nobody knows whether the disk still has it.
    pub fn not_on_disk(&mut self, id: Uuid) {
        for entry in self.open.iter_mut().filter(|entry| entry.draft.id == id) {
            entry.is_on_disk = false;
        }
    }

    /// The tries that the file of this draft has to keep for a notice.
    fn kept_for_notices(&self, id: Uuid) -> impl Iterator<Item = &PostTry> {
        let kept = self.open.iter().filter_map(|entry| entry.kept_in.as_ref());
        kept.filter(move |(draft, _)| *draft == id)
            .map(|(_, one)| one)
    }

    /// What has to stay on disk once this draft is gone.
    pub fn rest_of(&self, id: Uuid) -> Option<PostDraft> {
        let is_kept_here = |entry: &&PostEntry| {
            let kept_in = entry.kept_in.as_ref();
            kept_in.is_some_and(|(draft, _)| *draft == id)
        };
        // It has the words that Jira has.
        let notice = self.open.iter().find(is_kept_here)?;
        Some(PostDraft {
            id,
            // A look settles the try with this mark, which is the ID of its notice.
            mark: notice.draft.id,
            state: PostState::Sent,
            tries: self.kept_for_notices(id).cloned().collect(),
            ..notice.draft.clone()
        })
    }

    /// The draft as the disk gets it.
    pub fn for_disk(&self, draft: &PostDraft) -> PostDraft {
        let mut draft = draft.clone();
        for one in self.kept_for_notices(draft.id) {
            if draft.tries.iter().all(|known| known.mark != one.mark) {
                draft.tries.push(one.clone());
            }
        }
        draft
    }

    /// The oldest one of this kind that the user can go on with.
    pub fn left(&self, key: &StoryKey, kind: &PostKind, account: &Account) -> Option<Uuid> {
        let is_it = |entry: &&PostEntry| {
            let draft = &entry.draft;
            let is_here = draft.key == *key && draft.kind == *kind && draft.account == *account;
            // One that is on its way doesn't keep anybody from writing another one.
            let is_past = draft.state == PostState::Sent || draft.notice().is_some();
            let is_open = !entry.is_sending && !is_past;
            is_here && is_open && entry.is_kept
        };
        self.open.iter().find(is_it).map(|entry| entry.draft.id)
    }

    /// Those to look for, because Jira's answer got lost.
    pub fn unclear(&self, account: Option<&Account>) -> Vec<(Uuid, Account)> {
        let is_open = |entry: &&PostEntry| {
            let is_mine = account.is_none_or(|account| entry.draft.account == *account);
            is_mine
                && entry.draft.is_unclear()
                && !entry.is_sending
                && !self.sought.contains(&entry.draft.id)
        };
        let open = self.open.iter().filter(is_open);
        open.map(|entry| (entry.draft.id, entry.draft.account.clone()))
            .collect()
    }

    pub fn shown(&self, account: &Account) -> Vec<UnsentPost> {
        let mine = self
            .open
            .iter()
            .filter(|entry| entry.draft.account == *account && (entry.is_kept || entry.is_sending));
        let shown = mine.map(|entry| UnsentPost {
            id: entry.draft.id,
            key: entry.draft.key.clone(),
            kind: entry.draft.kind.clone(),
            start: entry.draft.input.start(),
            stage: entry.stage(),
            since: entry.draft.since,
            is_on_disk: entry.is_on_disk,
        });
        shown.collect()
    }
}

/// An answer begins with the name of the person that it is for.
pub(super) fn new_draft(
    account: &Account,
    key: &StoryKey,
    kind: &PostKind,
    open: &OpenPost,
) -> PostDraft {
    let mut input = PostInput::default();
    if let Some(opened) = &open.opened {
        input.text.clone_from(&opened.text);
    }
    let author = open.form.answered.as_ref().map(|x| &x.author);
    if let Some(author) = author.and_then(|x| open.form.people.iter().find(|y| y.id == x.id)) {
        input.text = format!("@{} ", author.name);
        input.people.push(author.clone());
    }
    if *kind == PostKind::Time {
        input.started = ZonedDateTime::now().strftime(DAY_AND_TIME).to_string();
    }
    PostDraft {
        id: Uuid::new_v4(),
        account: account.clone(),
        key: key.clone(),
        kind: kind.clone(),
        audience: open.form.audience.clone(),
        knows_readers: true,
        opened: open.opened.clone(),
        input,
        version: Uuid::new_v4(),
        mark: Uuid::new_v4(),
        state: PostState::Writing,
        tries: Vec::new(),
        is_from_before: false,
        since: Timestamp::now(),
    }
}

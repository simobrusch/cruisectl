//! The whole way of stories, played at random: two windows that write, send and
//! search, crashes at every step, and a Jira whose search is late and whose
//! answers get lost.

mod world;

use world::{
    CLOCK, Crashed, SEARCH_IS_LATE, Story, Window, Work, World, all_readable, now, on_disk,
};

use super::*;

/// In seconds.
const SLOWEST_REQUEST: i64 = 30;
const WAYS: u64 = 60;
const STEPS: usize = 250;

impl World {
    fn write_on(&mut self, at: usize, draft: &Draft) -> Result<(), Crashed> {
        self.typed += 1;
        let text = format!("{}[{}]", draft.text, self.typed);
        let typed = with_text(draft, &text);
        if self.random.bool() {
            self.replace(at, draft.id, [Some(typed), None]);
            return Ok(());
        }
        self.save(at, &typed).map(drop)
    }

    /// The steps for a draft whose result is unknown.
    fn settle(&mut self, at: usize, draft: &Draft) -> Result<(), Crashed> {
        // Before the search, since only a late search proves something.
        let is_late = draft.may_be_missing(now());
        match self.search(draft) {
            Some(mark) => self.created(at, draft, mark),
            None if is_late => self
                .save(at, &super::at(DraftStage::Missing, draft))
                .map(drop),
            // The clock was wrong. A save makes that good.
            None if draft.sent_at() > Some(now()) => self.save(at, draft).map(drop),
            None => Ok(()),
        }
    }

    /// The steps to send a draft, one at a time.
    fn send(&mut self, at: usize) -> Result<(), Crashed> {
        match std::mem::replace(&mut self.windows[at].work, Work::Nothing) {
            Work::Nothing => {
                let Some(draft) = self.pick(at).filter(Draft::can_be_sent) else {
                    return Ok(());
                };
                if let Some(mark) = self.search(&draft) {
                    return self.created(at, &draft, mark);
                }
                self.windows[at].work = Work::Searched(draft);
            }
            Work::Searched(draft) => {
                let marks = draft.marks();
                let current = self.current(at, &draft).filter(Draft::can_be_sent);
                let Some(draft) = current.filter(|draft| draft.marks() == marks) else {
                    return Ok(());
                };
                let Some(saved) = self.save(at, &sent(&draft))? else {
                    return Ok(());
                };
                self.last_try = self.time;
                if saved.may_be_sent() {
                    self.again += usize::from(!draft.marks().is_empty());
                    self.windows[at].work = Work::Sending(draft.after(&saved), self.time);
                }
            }
            Work::Sending(draft, since) if self.time - since <= SLOWEST_REQUEST => {
                return self.request(at, &draft);
            }
            // Too late: another window may believe soon that it is missing.
            Work::Sending(..) => {}
        }
        Ok(())
    }

    fn request(&mut self, at: usize, draft: &Draft) -> Result<(), Crashed> {
        let (mark, text) = (draft.mark, draft.text_to_send().expect("ready"));
        let outcome = self.random.u8(..6);
        if outcome == 0 {
            return self.refuse(at, draft);
        }
        if outcome > 1 {
            let at = self.time;
            self.stories.push(Story { mark, text, at });
        }
        match outcome {
            // The answer got lost, with or without a story, or the window did.
            1 | 2 => Ok(()),
            3 => Err(Crashed),
            _ => self.created(at, draft, mark),
        }
    }

    fn refuse(&mut self, at: usize, draft: &Draft) -> Result<(), Crashed> {
        // The user may have typed on, here or in the other window.
        for _ in 0..2 {
            let mut drafts = self.windows[at].drafts.iter();
            let same = drafts.find(|other| other.id == draft.id && other.mark == draft.mark);
            let Some(same) = same.filter(|same| same.stage == DraftStage::Sent) else {
                break;
            };
            if self.save(at, &refused(&same.clone()))?.is_some() {
                break;
            }
        }
        Ok(())
    }

    fn step(&mut self, at: usize) -> Result<(), Crashed> {
        // A request takes less time than what a user does.
        if !matches!(self.windows[at].work, Work::Nothing) && self.random.bool() {
            return self.send(at);
        }
        match self.random.u8(..12) {
            0 if self.windows[at].drafts.len() > 3 => Ok(()),
            0 => self.write_on(at, &draft("")),
            1 => {
                let found = self.run(DraftStore::all)?;
                self.windows[at].drafts = found.expect("lists").drafts;
                Ok(())
            }
            2 | 3 => match self.pick(at) {
                Some(draft) => self.write_on(at, &draft),
                None => Ok(()),
            },
            // Nothing new, such as an automatic save.
            4 => match self.pick(at) {
                Some(draft) => self.save(at, &draft).map(drop),
                None => Ok(()),
            },
            5 | 6 => match self
                .pick(at)
                .filter(|draft| draft.stage == DraftStage::Sent)
            {
                Some(draft) => self.settle(at, &draft),
                None => Ok(()),
            },
            7 => {
                let most = [15, 40, 200][self.random.usize(..3)];
                let passed = self.random.i64(0..most);
                self.time += passed;
                // Sometimes the clock is set back.
                let back = i64::from(self.random.u8(..10) == 0) * self.random.i64(0..600);
                CLOCK.set(CLOCK.get() + passed - back);
                Ok(())
            }
            8 if self.random.u8(..4) == 0 => {
                self.set_clock();
                Ok(())
            }
            _ => self.send(at),
        }
    }

    /// Sets the clock years ahead, or right again. While a story may still be on
    /// its way to the search, a jump ahead makes it look missing; nothing can be
    /// done about that, so it waits here.
    fn set_clock(&mut self) {
        let is_quiet = self.time - self.last_try > SEARCH_IS_LATE + SLOWEST_REQUEST;
        let jump = match self.ahead {
            0 if is_quiet => 400_000_000,
            ahead => -ahead,
        };
        self.ahead += jump;
        CLOCK.set(CLOCK.get() + jump);
    }

    fn check(&self, seed: u64) {
        let mut marks: Vec<_> = self.stories.iter().map(|story| story.mark).collect();
        let mut sent: Vec<_> = self.stories.iter().map(|story| &story.text).collect();
        let count = marks.len();
        marks.sort();
        marks.dedup();
        assert_eq!(marks.len(), count, "a mark for two stories, seed {seed}");
        sent.sort();
        sent.dedup();
        assert_eq!(sent.len(), count, "a story twice, seed {seed}");
        let known = on_disk(&self.store);
        for text in &self.texts {
            // What was typed later stands behind it.
            let mut all = known.iter().chain(sent.iter().copied());
            assert!(
                all.any(|now| now.starts_with(text)),
                "{text} is lost, seed {seed}"
            );
        }
    }

    /// The window starts again with what is on disk.
    fn restart(&mut self, at: usize) {
        self.windows[at] = Window::new();
    }

    /// In the end every draft can be settled, and what is left can be sent.
    fn finish(&mut self, seed: u64) {
        self.restart(0);
        // Some of these crash.
        for _ in 0..10 {
            self.time += 1_000;
            CLOCK.set(CLOCK.get() + 1_000);
            for draft in all_readable(&self.store) {
                let done = match self.search(&draft) {
                    Some(mark) => self.created(0, &draft, mark),
                    None if draft.stage == DraftStage::Sent => self.settle(0, &draft),
                    None => Ok(()),
                };
                if done.is_err() {
                    self.restart(0);
                }
            }
        }
        for draft in all_readable(&self.store) {
            let saved = self.store.save(&sent(&draft)).expect("saves");
            assert!(saved.may_be_sent(), "{draft:?}, seed {seed}");
            let (mark, text, at) = (draft.after(&saved).mark, draft.text, self.time);
            self.stories.push(Story { mark, text, at });
        }
        self.check(seed);
    }
}

#[test]
fn no_story_is_sent_twice_and_no_text_is_lost() {
    // The crashes would fill the output.
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if !info.to_string().contains("on purpose") {
            hook(info);
        }
    }));
    let (mut stories, mut again) = (0, 0);
    for seed in 0..WAYS {
        let mut world = World::new(seed);
        for _ in 0..STEPS {
            let at = world.random.usize(..2);
            if world.step(at).is_err() {
                world.restart(at);
            }
            world.check(seed);
        }
        world.finish(seed);
        stories += world.stories.len();
        again += world.again;
        drop(world.home);
    }
    // Else this would test little.
    assert!(
        stories > 200 && again > 40,
        "{stories} stories, {again} sent again"
    );
}
